//! Ultra-low-latency spin-before-park P-core thread pool with dynamic work-stealing.
//!
//! Rayon's work-stealing pool has ~30–50 µs dispatch/wake overhead on small matrices
//! (640×640, 768×768) and defaults to spawning threads onto slow Efficiency cores on
//! Apple Silicon. This pool sizes to Performance cores, uses `QOS_CLASS_USER_INITIATED`
//! on macOS to prefer P-cores without starving OS/Accelerate threads, uses atomic chunk
//! stealing so any transient preemption or E-core placement never causes straggler stalls,
//! spins briefly between back-to-back layer calls, and parks cleanly when idle.

#[cfg(feature = "parallel")]
mod imp {
    use std::cell::UnsafeCell;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex, OnceLock};

    struct Job {
        data: *const (),
        trampoline: unsafe fn(*const (), &AtomicUsize),
    }

    struct PoolState {
        /// Packed `(epoch << 16) | active_workers` so workers observe `epoch` and
        /// `active_workers` atomically together.
        epoch_and_n: AtomicU64,
        next_chunk: AtomicUsize,
        done: AtomicUsize,
        parked: AtomicUsize,
        job: UnsafeCell<Option<Job>>,
        park_mu: Mutex<()>,
        park_cv: Condvar,
    }

    // SAFETY: `job` is written only by the caller holding `SpinPool::call_lock` before
    // advancing `epoch_and_n` (SeqCst) and read only by workers with `id < active_workers`
    // for that exact epoch before incrementing `done` (Release); caller waits until
    // `done == active_workers` before returning and releasing `call_lock`.
    unsafe impl Sync for PoolState {}
    unsafe impl Send for PoolState {}

    struct SpinPool {
        workers: usize,
        call_lock: Mutex<()>,
        state: Arc<PoolState>,
    }

    #[cfg(target_os = "macos")]
    fn detect_p_cores() -> Option<usize> {
        extern "C" {
            fn sysctlbyname(
                name: *const std::ffi::c_char,
                oldp: *mut std::ffi::c_void,
                oldlenp: *mut usize,
                newp: *const std::ffi::c_void,
                newlen: usize,
            ) -> i32;
        }
        let mut val: u32 = 0;
        let mut len = std::mem::size_of::<u32>();
        let key = b"hw.perflevel0.physicalcpu\0";
        let rc = unsafe {
            sysctlbyname(
                key.as_ptr().cast(),
                (&mut val as *mut u32).cast(),
                &mut len,
                std::ptr::null(),
                0,
            )
        };
        if rc == 0 && val > 0 {
            Some(val as usize)
        } else {
            None
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn detect_p_cores() -> Option<usize> {
        None
    }

    #[cfg(target_os = "macos")]
    fn set_worker_qos() {
        extern "C" {
            fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        }
        // QOS_CLASS_USER_INITIATED = 0x19: schedules on P-cores without starving system tasks.
        unsafe {
            let _ = pthread_set_qos_class_self_np(0x19, 0);
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn set_worker_qos() {}

    fn desired_workers() -> usize {
        if let Ok(s) = std::env::var("RAYON_NUM_THREADS") {
            if let Ok(n) = s.trim().parse::<usize>() {
                if n >= 1 {
                    return n.min(64);
                }
            }
        }
        if let Some(p) = detect_p_cores() {
            return if p >= 8 { p - 1 } else { p.max(1) };
        }
        std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 8))
            .unwrap_or(4)
    }

    fn worker_loop(id: usize, state: Arc<PoolState>) {
        set_worker_qos();
        let mut seen_epoch = 0u64;
        const SPIN_ITERS: usize = 32000;
        loop {
            let mut packed = state.epoch_and_n.load(Ordering::Acquire);
            if (packed >> 16) == seen_epoch {
                for _ in 0..SPIN_ITERS {
                    std::hint::spin_loop();
                    packed = state.epoch_and_n.load(Ordering::Acquire);
                    if (packed >> 16) != seen_epoch {
                        break;
                    }
                }
            }
            if (packed >> 16) == seen_epoch {
                let mut guard = state.park_mu.lock().unwrap();
                state.parked.fetch_add(1, Ordering::SeqCst);
                loop {
                    packed = state.epoch_and_n.load(Ordering::SeqCst);
                    if (packed >> 16) != seen_epoch {
                        break;
                    }
                    guard = state.park_cv.wait(guard).unwrap();
                }
                state.parked.fetch_sub(1, Ordering::SeqCst);
                drop(guard);
            }
            seen_epoch = packed >> 16;
            let n = (packed & 0xFFFF) as usize;
            if id < n {
                // SAFETY: caller holds `call_lock` and keeps `job` valid until `done == n`.
                unsafe {
                    if let Some(ref j) = *state.job.get() {
                        (j.trampoline)(j.data, &state.next_chunk);
                    }
                }
                state.done.fetch_add(1, Ordering::Release);
            }
        }
    }

    fn global_pool() -> &'static SpinPool {
        static POOL: OnceLock<SpinPool> = OnceLock::new();
        POOL.get_or_init(|| {
            let workers = desired_workers();
            let state = Arc::new(PoolState {
                epoch_and_n: AtomicU64::new(0),
                next_chunk: AtomicUsize::new(0),
                done: AtomicUsize::new(0),
                parked: AtomicUsize::new(0),
                job: UnsafeCell::new(None),
                park_mu: Mutex::new(()),
                park_cv: Condvar::new(),
            });
            for id in 1..workers {
                let st = Arc::clone(&state);
                let _ = std::thread::Builder::new()
                    .name(format!("pokka-cpu-{id}"))
                    .spawn(move || worker_loop(id, st));
            }
            SpinPool {
                workers,
                call_lock: Mutex::new(()),
                state,
            }
        })
    }

    #[inline]
    pub fn max_workers() -> usize {
        global_pool().workers
    }

    #[inline]
    pub fn parallel_for<F>(n_items: usize, min_per_worker: usize, f: F)
    where
        F: Fn(usize, usize) + Sync,
    {
        if n_items == 0 {
            return;
        }
        let pool = global_pool();
        let n_workers = (n_items / min_per_worker.max(1)).clamp(1, pool.workers);
        if n_workers <= 1 {
            f(0, n_items);
            return;
        }
        let Ok(_guard) = pool.call_lock.try_lock() else {
            f(0, n_items);
            return;
        };

        // Partition into ~3*n_workers dynamic chunks for low-contention load balancing.
        let target_chunks = (n_workers * 3).min(n_items);
        let chunk_size = n_items.div_ceil(target_chunks).max(1);
        let n_chunks = n_items.div_ceil(chunk_size);

        struct Ctx<'a, F> {
            n_items: usize,
            chunk_size: usize,
            n_chunks: usize,
            f: &'a F,
        }
        unsafe fn trampoline<F: Fn(usize, usize) + Sync>(
            data: *const (),
            next_chunk: &AtomicUsize,
        ) {
            let ctx = &*(data as *const Ctx<'_, F>);
            loop {
                let c = next_chunk.fetch_add(1, Ordering::Relaxed);
                if c >= ctx.n_chunks {
                    break;
                }
                let start = c * ctx.chunk_size;
                let end = (start + ctx.chunk_size).min(ctx.n_items);
                (ctx.f)(start, end);
            }
        }

        let ctx = Ctx {
            n_items,
            chunk_size,
            n_chunks,
            f: &f,
        };
        let st = &pool.state;
        // SAFETY: we hold `call_lock`, all participating workers from previous jobs have finished.
        unsafe {
            *st.job.get() = Some(Job {
                data: (&ctx as *const Ctx<'_, F>).cast(),
                trampoline: trampoline::<F>,
            });
        }
        st.next_chunk.store(0, Ordering::Relaxed);
        st.done.store(0, Ordering::Relaxed);
        let next_epoch = (st.epoch_and_n.load(Ordering::Relaxed) >> 16).wrapping_add(1);
        let packed = (next_epoch << 16) | (n_workers as u64);
        st.epoch_and_n.store(packed, Ordering::SeqCst);
        if st.parked.load(Ordering::SeqCst) > 0 {
            let _pg = st.park_mu.lock().unwrap();
            st.park_cv.notify_all();
        }

        // Caller executes as worker 0 inline.
        unsafe {
            trampoline::<F>((&ctx as *const Ctx<'_, F>).cast(), &st.next_chunk);
        }
        st.done.fetch_add(1, Ordering::Release);
        let mut spins = 0u32;
        while st.done.load(Ordering::Acquire) < n_workers {
            if spins < 32000 {
                std::hint::spin_loop();
                spins += 1;
            } else {
                std::thread::yield_now();
            }
        }
        unsafe {
            *st.job.get() = None;
        }
    }
}

#[cfg(not(feature = "parallel"))]
mod imp {
    #[inline]
    pub fn max_workers() -> usize {
        1
    }
    #[inline]
    pub fn parallel_for<F>(n_items: usize, _min_per_worker: usize, f: F)
    where
        F: Fn(usize, usize) + Sync,
    {
        if n_items > 0 {
            f(0, n_items);
        }
    }
}

pub(crate) use imp::{max_workers, parallel_for};

/// Parallelize over disjoint mutable slices of `slice`, rounded to multiples of `granularity`.
#[inline]
pub(crate) fn parallel_chunks_mut<T: Send, F>(
    slice: &mut [T],
    granularity: usize,
    min_elems_per_worker: usize,
    f: F,
) where
    F: Fn(usize, &mut [T]) + Sync,
{
    let total = slice.len();
    if total == 0 {
        return;
    }
    let g = granularity.max(1);
    let n_blocks = total / g;
    if n_blocks == 0 || total < min_elems_per_worker * 2 || max_workers() <= 1 {
        f(0, slice);
        return;
    }
    let ptr = slice.as_mut_ptr() as usize;
    let min_blocks = (min_elems_per_worker / g).max(1);
    parallel_for(n_blocks, min_blocks, |b0, b1| {
        let start = b0 * g;
        let end = if b1 == n_blocks { total } else { b1 * g };
        // SAFETY: workers receive strictly disjoint `[start..end)` ranges within `slice`.
        let sub =
            unsafe { std::slice::from_raw_parts_mut((ptr as *mut T).add(start), end - start) };
        f(start, sub);
    });
}
