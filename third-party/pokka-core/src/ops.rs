use crate::pool;
use crate::safetensors::SafeTensors;

#[cfg(target_arch = "aarch64")]
mod simd_arm;
#[cfg(target_arch = "x86_64")]
mod simd_x86;

#[cfg(target_os = "macos")]
#[link(name = "Accelerate", kind = "framework")]
extern "C" {
    fn cblas_sgemm(
        order: i32,
        transa: i32,
        transb: i32,
        m: i32,
        n: i32,
        k: i32,
        alpha: f32,
        a: *const f32,
        lda: i32,
        b: *const f32,
        ldb: i32,
        beta: f32,
        c: *mut f32,
        ldc: i32,
    );
}

/// Compute `out[:, r0..r0+nb] = x[t, in_dim] @ w[nb, in_dim]^T` into a column stripe of `out[t, out_dim]`.
#[cfg(not(target_arch = "wasm32"))]
#[inline]
#[allow(clippy::too_many_arguments)]
unsafe fn sgemm_nt_stripe(
    t: usize,
    nb: usize,
    in_dim: usize,
    x: &[f32],
    w: &[f32],
    out_ptr: *mut f32,
    r0: usize,
    out_dim: usize,
) {
    #[cfg(target_os = "macos")]
    {
        cblas_sgemm(
            101,
            111,
            112,
            t as i32,
            nb as i32,
            in_dim as i32,
            1.0,
            x.as_ptr(),
            in_dim as i32,
            w.as_ptr(),
            in_dim as i32,
            0.0,
            out_ptr.add(r0),
            out_dim as i32,
        );
    }
    #[cfg(not(target_os = "macos"))]
    {
        use ndarray::{ArrayView2, ArrayViewMut2, ShapeBuilder};
        let x_view = ArrayView2::from_shape((t, in_dim), x).unwrap();
        let w_view = ArrayView2::from_shape((nb, in_dim), w).unwrap();
        let mut c_view =
            ArrayViewMut2::from_shape_ptr((t, nb).strides((out_dim, 1)), out_ptr.add(r0));
        ndarray::linalg::general_mat_mul(1.0, &x_view, &w_view.t(), 0.0, &mut c_view);
    }
}

/// Row-major `C[m, n] = alpha * A[m, k] @ B[n, k]^T` (used by prefill SDPA `Q @ K^T`).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn sgemm_nt(m: usize, n: usize, k: usize, alpha: f32, a: &[f32], b: &[f32], c: &mut [f32]) {
    debug_assert_eq!(a.len(), m * k);
    debug_assert_eq!(b.len(), n * k);
    debug_assert_eq!(c.len(), m * n);
    #[cfg(target_os = "macos")]
    {
        unsafe {
            cblas_sgemm(
                101,
                111,
                112,
                m as i32,
                n as i32,
                k as i32,
                alpha,
                a.as_ptr(),
                k as i32,
                b.as_ptr(),
                k as i32,
                0.0,
                c.as_mut_ptr(),
                n as i32,
            );
        }
        return;
    }
    #[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
    {
        use ndarray::{ArrayView2, ArrayViewMut2};
        let av = ArrayView2::from_shape((m, k), a).unwrap();
        let bv = ArrayView2::from_shape((n, k), b).unwrap();
        let mut cv = ArrayViewMut2::from_shape((m, n), c).unwrap();
        ndarray::linalg::general_mat_mul(alpha, &av, &bv.t(), 0.0, &mut cv);
        return;
    }
    #[allow(unreachable_code)]
    for i in 0..m {
        let ar = &a[i * k..(i + 1) * k];
        for j in 0..n {
            c[i * n + j] = dot_f32(ar, &b[j * k..(j + 1) * k]) * alpha;
        }
    }
}

/// Row-major `C[m, n] = A[m, k] @ B[k, n]` (used by prefill SDPA `P @ V`).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn sgemm_nn(m: usize, n: usize, k: usize, a: &[f32], b: &[f32], c: &mut [f32]) {
    debug_assert_eq!(a.len(), m * k);
    debug_assert_eq!(b.len(), k * n);
    debug_assert_eq!(c.len(), m * n);
    #[cfg(target_os = "macos")]
    {
        unsafe {
            cblas_sgemm(
                101,
                111,
                111,
                m as i32,
                n as i32,
                k as i32,
                1.0,
                a.as_ptr(),
                k as i32,
                b.as_ptr(),
                n as i32,
                0.0,
                c.as_mut_ptr(),
                n as i32,
            );
        }
        return;
    }
    #[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
    {
        use ndarray::{ArrayView2, ArrayViewMut2};
        let av = ArrayView2::from_shape((m, k), a).unwrap();
        let bv = ArrayView2::from_shape((k, n), b).unwrap();
        let mut cv = ArrayViewMut2::from_shape((m, n), c).unwrap();
        ndarray::linalg::general_mat_mul(1.0, &av, &bv, 0.0, &mut cv);
        return;
    }
    #[allow(unreachable_code)]
    {
        c.fill(0.0);
        for i in 0..m {
            let co = &mut c[i * n..(i + 1) * n];
            for p in 0..k {
                axpy_f32(co, &b[p * n..(p + 1) * n], a[i * k + p]);
            }
        }
    }
}

/// Quantized or dense linear layer (`y = x @ W^T + bias`), loading directly from MLX safetensors.
#[derive(Clone)]
pub enum LinearWeights {
    /// MLX 4-bit affine quantization (`group_size=64`, 8 nibbles packed per u32 little-endian).
    /// Dequant: `w = q * scale + bias`.
    Q4 {
        /// Packed nibbles as bytes (`out_dim * in_dim / 2` bytes; 2 nibbles/byte, low nibble first).
        packed: Vec<u8>,
        /// Pre-converted f32 scales (`out_dim * n_groups`).
        scales: Vec<f32>,
        /// Pre-converted f32 biases (`out_dim * n_groups`).
        qbiases: Vec<f32>,
        group_size: usize,
    },
    /// MLX 8-bit affine quantization (`group_size=64`, 4 bytes packed per u32 little-endian).
    Q8 {
        /// Packed u8 codes (`out_dim * in_dim` bytes).
        packed: Vec<u8>,
        scales: Vec<f32>,
        qbiases: Vec<f32>,
        group_size: usize,
    },
    /// Dense F32 row-major `[out_dim, in_dim]`.
    F32 { weight: Vec<f32> },
}

#[derive(Clone)]
pub struct QLinear {
    pub in_dim: usize,
    pub out_dim: usize,
    pub weights: LinearWeights,
    pub bias: Option<Vec<f32>>,
}

impl QLinear {
    /// Load a linear layer from safetensors at `prefix` (detects Q4, Q8, or dense F32/F16 automatically).
    pub fn load(st: &SafeTensors, prefix: &str, expect_bias: bool) -> Result<Self, String> {
        let w_key = format!("{prefix}.weight");
        let s_key = format!("{prefix}.scales");
        let qb_key = format!("{prefix}.biases");
        let b_key = format!("{prefix}.bias");

        let bias = if st.contains(&b_key) {
            let (_, b) = st.load_f32(&b_key)?;
            Some(b)
        } else if expect_bias {
            return Err(format!("Missing expected bias '{b_key}'"));
        } else {
            None
        };

        if st.contains(&s_key) && st.contains(&qb_key) {
            let (w_shape, packed) = st.load_u8_packed(&w_key)?;
            let (s_shape, scales) = st.load_f32(&s_key)?;
            let (_, qbiases) = st.load_f32(&qb_key)?;
            if w_shape.len() != 2 || s_shape.len() != 2 {
                return Err(format!(
                    "Unexpected shapes for '{prefix}': {w_shape:?} / {s_shape:?}"
                ));
            }
            let out_dim = w_shape[0];
            let words_per_row = w_shape[1];
            let n_groups = s_shape[1];
            let bytes_per_group = (words_per_row * 4) / n_groups;
            let (weights, in_dim) = match bytes_per_group {
                32 => (
                    LinearWeights::Q4 {
                        packed,
                        scales,
                        qbiases,
                        group_size: 64,
                    },
                    n_groups * 64,
                ),
                64 => (
                    LinearWeights::Q8 {
                        packed,
                        scales,
                        qbiases,
                        group_size: 64,
                    },
                    n_groups * 64,
                ),
                16 => (
                    LinearWeights::Q4 {
                        packed,
                        scales,
                        qbiases,
                        group_size: 32,
                    },
                    n_groups * 32,
                ),
                _ => {
                    return Err(format!(
                        "Unsupported quantized layout for '{prefix}': w_shape={w_shape:?}, s_shape={s_shape:?}"
                    ));
                }
            };
            Ok(Self {
                in_dim,
                out_dim,
                weights,
                bias,
            })
        } else {
            let (w_shape, weight) = st.load_f32(&w_key)?;
            if w_shape.len() != 2 {
                return Err(format!("Expected 2D weight for '{w_key}', got {w_shape:?}"));
            }
            Ok(Self {
                in_dim: w_shape[1],
                out_dim: w_shape[0],
                weights: LinearWeights::F32 { weight },
                bias,
            })
        }
    }

    /// Construct a dense F32 linear directly (e.g. for fused 7-in-1 adaLN).
    pub fn from_dense(
        in_dim: usize,
        out_dim: usize,
        weight: Vec<f32>,
        bias: Option<Vec<f32>>,
    ) -> Self {
        debug_assert_eq!(weight.len(), in_dim * out_dim);
        Self {
            in_dim,
            out_dim,
            weights: LinearWeights::F32 { weight },
            bias,
        }
    }

    /// Quantize dense F32 weights into Q8 (group_size=64) in-memory (optional speedup / web export).
    pub fn from_dense_as_q8(
        in_dim: usize,
        out_dim: usize,
        weight: &[f32],
        bias: Option<Vec<f32>>,
    ) -> Self {
        assert_eq!(in_dim % 64, 0);
        let gs = 64;
        let ng = in_dim / gs;
        let mut packed = vec![0u8; out_dim * in_dim];
        let mut scales = vec![0.0f32; out_dim * ng];
        let mut qbiases = vec![0.0f32; out_dim * ng];
        for r in 0..out_dim {
            let row = &weight[r * in_dim..(r + 1) * in_dim];
            for g in 0..ng {
                let grp = &row[g * gs..(g + 1) * gs];
                let mut vmin = f32::INFINITY;
                let mut vmax = f32::NEG_INFINITY;
                for &v in grp {
                    vmin = vmin.min(v);
                    vmax = vmax.max(v);
                }
                let scale = if (vmax - vmin) > 1e-12 {
                    (vmax - vmin) / 255.0
                } else {
                    1.0
                };
                let inv = 1.0 / scale;
                scales[r * ng + g] = scale;
                qbiases[r * ng + g] = vmin;
                let dst = &mut packed[r * in_dim + g * gs..r * in_dim + (g + 1) * gs];
                for k in 0..gs {
                    dst[k] = ((grp[k] - vmin) * inv).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        Self {
            in_dim,
            out_dim,
            weights: LinearWeights::Q8 {
                packed,
                scales,
                qbiases,
                group_size: gs,
            },
            bias,
        }
    }

    /// Quantize dense F32 weights to Q8_64 in-place when `in_dim` is a multiple of 64.
    pub fn into_q8_if_dense(self) -> Self {
        match self.weights {
            LinearWeights::F32 { ref weight } if self.in_dim.is_multiple_of(64) => {
                Self::from_dense_as_q8(self.in_dim, self.out_dim, weight, self.bias)
            }
            _ => self,
        }
    }

    /// Single-vector matrix-vector multiply: `out[out_dim] = x[in_dim] @ W^T + bias`.
    #[inline]
    pub fn matvec(&self, x: &[f32], out: &mut [f32]) {
        debug_assert_eq!(x.len(), self.in_dim);
        debug_assert_eq!(out.len(), self.out_dim);
        let bias = self.bias.as_deref();
        match &self.weights {
            LinearWeights::Q4 {
                packed,
                scales,
                qbiases,
                group_size,
            } => self.matvec_q4(x, packed, scales, qbiases, *group_size, bias, out),
            LinearWeights::Q8 {
                packed,
                scales,
                qbiases,
                group_size,
            } => self.matvec_q8(x, packed, scales, qbiases, *group_size, bias, out),
            LinearWeights::F32 { weight } => self.matvec_f32(x, weight, bias, out),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn matvec_q4(
        &self,
        x: &[f32],
        packed: &[u8],
        scales: &[f32],
        qbiases: &[f32],
        gs: usize,
        bias: Option<&[f32]>,
        out: &mut [f32],
    ) {
        let ng = self.in_dim / gs;
        let mut x_gsums = [0.0f32; 128];
        debug_assert!(ng <= 128);
        compute_group_sums(x, gs, &mut x_gsums[..ng]);
        let x_gsums = &x_gsums[..ng];
        let row_bytes = self.in_dim / 2;
        let min_rows = (32768 / self.in_dim.max(64)).clamp(32, 128);

        #[cfg(target_arch = "aarch64")]
        if gs == 64 && self.in_dim <= 4096 {
            let half_d = self.in_dim / 2;
            let mut x_even = [0.0f32; 2048];
            let mut x_odd = [0.0f32; 2048];
            unsafe {
                simd_arm::deinterleave_x_neon(x, &mut x_even[..half_d], &mut x_odd[..half_d]);
            }
            let (xe, xo) = (&x_even[..half_d], &x_odd[..half_d]);
            pool::parallel_chunks_mut(out, 4, min_rows, |r0, chunk| {
                simd_arm::matvec_q4_64_neon_range(
                    xe, xo, x_gsums, packed, scales, qbiases, bias, row_bytes, ng, r0, chunk,
                );
            });
            return;
        }

        #[cfg(target_arch = "x86_64")]
        if gs == 64 && simd_x86::has_avx2_fma() {
            pool::parallel_chunks_mut(out, 4, min_rows, |r0, chunk| unsafe {
                simd_x86::matvec_q4_64_avx2_range(
                    x, x_gsums, packed, scales, qbiases, bias, row_bytes, ng, r0, chunk,
                );
            });
            return;
        }

        pool::parallel_chunks_mut(out, 4, min_rows, |r0, chunk| {
            for (j, y) in chunk.iter_mut().enumerate() {
                let r = r0 + j;
                let pr = &packed[r * row_bytes..(r + 1) * row_bytes];
                let sr = &scales[r * ng..(r + 1) * ng];
                let br = &qbiases[r * ng..(r + 1) * ng];
                *y = dot_q4_row(x, x_gsums, pr, sr, br, gs) + bias.map_or(0.0, |b| b[r]);
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn matvec_q8(
        &self,
        x: &[f32],
        packed: &[u8],
        scales: &[f32],
        qbiases: &[f32],
        gs: usize,
        bias: Option<&[f32]>,
        out: &mut [f32],
    ) {
        let ng = self.in_dim / gs;
        debug_assert!(ng <= 128);
        let row_bytes = self.in_dim;
        let min_rows = (32768 / self.in_dim.max(64)).clamp(32, 128);

        #[cfg(target_arch = "aarch64")]
        if gs == 64
            && self.in_dim <= 8192
            && self.out_dim >= 64
            && std::arch::is_aarch64_feature_detected!("dotprod")
        {
            let mut xq = std::mem::MaybeUninit::<[i8; 8192]>::uninit();
            let mut x_scales = std::mem::MaybeUninit::<[f32; 128]>::uninit();
            let mut x_gsums_u = std::mem::MaybeUninit::<[f32; 128]>::uninit();
            let (xq_s, xs_s, xg_s) = unsafe {
                let xq_ptr = xq.as_mut_ptr().cast::<i8>();
                let xs_ptr = x_scales.as_mut_ptr().cast::<f32>();
                let xg_ptr = x_gsums_u.as_mut_ptr().cast::<f32>();
                simd_arm::quantize_x_q8_64_neon_raw(x, xq_ptr, xs_ptr, xg_ptr, ng);
                (
                    std::slice::from_raw_parts(xq_ptr, self.in_dim),
                    std::slice::from_raw_parts(xs_ptr, ng),
                    std::slice::from_raw_parts(xg_ptr, ng),
                )
            };
            pool::parallel_chunks_mut(out, 4, min_rows, |r0, chunk| unsafe {
                simd_arm::matvec_q8_64_sdot_range(
                    xq_s, xs_s, xg_s, packed, scales, qbiases, bias, row_bytes, ng, r0, chunk,
                );
            });
            return;
        }

        #[cfg(target_arch = "x86_64")]
        if gs == 64 && self.in_dim <= 8192 && self.out_dim >= 64 {
            let has_vnni = simd_x86::has_avx512_vnni();
            if has_vnni || simd_x86::has_avx2_fma() {
                let mut xq = std::mem::MaybeUninit::<[i8; 8192]>::uninit();
                let mut x_scales = std::mem::MaybeUninit::<[f32; 128]>::uninit();
                let mut x_gsums_u = std::mem::MaybeUninit::<[f32; 128]>::uninit();
                let (xq_s, xs_s, xg_s) = unsafe {
                    let xq_ptr = xq.as_mut_ptr().cast::<i8>();
                    let xs_ptr = x_scales.as_mut_ptr().cast::<f32>();
                    let xg_ptr = x_gsums_u.as_mut_ptr().cast::<f32>();
                    simd_x86::quantize_x_q8_64_avx2_raw(x, xq_ptr, xs_ptr, xg_ptr, ng);
                    (
                        std::slice::from_raw_parts(xq_ptr, self.in_dim),
                        std::slice::from_raw_parts(xs_ptr, ng),
                        std::slice::from_raw_parts(xg_ptr, ng),
                    )
                };
                pool::parallel_chunks_mut(out, 4, min_rows, |r0, chunk| unsafe {
                    if has_vnni {
                        simd_x86::matvec_q8_64_avx512vnni_range(
                            xq_s, xs_s, xg_s, packed, scales, qbiases, bias, row_bytes, ng, r0,
                            chunk,
                        );
                    } else {
                        simd_x86::matvec_q8_64_avx2_i8_range(
                            xq_s, xs_s, xg_s, packed, scales, qbiases, bias, row_bytes, ng, r0,
                            chunk,
                        );
                    }
                });
                return;
            }
        }

        let mut x_gsums = [0.0f32; 128];
        compute_group_sums(x, gs, &mut x_gsums[..ng]);
        let x_gsums = &x_gsums[..ng];

        #[cfg(target_arch = "aarch64")]
        if gs == 64 {
            pool::parallel_chunks_mut(out, 4, min_rows, |r0, chunk| {
                simd_arm::matvec_q8_64_neon_range(
                    x, x_gsums, packed, scales, qbiases, bias, row_bytes, ng, r0, chunk,
                );
            });
            return;
        }

        #[cfg(target_arch = "x86_64")]
        if gs == 64 && simd_x86::has_avx2_fma() {
            pool::parallel_chunks_mut(out, 4, min_rows, |r0, chunk| unsafe {
                simd_x86::matvec_q8_64_avx2_range(
                    x, x_gsums, packed, scales, qbiases, bias, row_bytes, ng, r0, chunk,
                );
            });
            return;
        }

        pool::parallel_chunks_mut(out, 4, min_rows, |r0, chunk| {
            for (j, y) in chunk.iter_mut().enumerate() {
                let r = r0 + j;
                let pr = &packed[r * row_bytes..(r + 1) * row_bytes];
                let sr = &scales[r * ng..(r + 1) * ng];
                let br = &qbiases[r * ng..(r + 1) * ng];
                *y = dot_q8_row(x, x_gsums, pr, sr, br, gs) + bias.map_or(0.0, |b| b[r]);
            }
        });
    }

    fn matvec_f32(&self, x: &[f32], weight: &[f32], bias: Option<&[f32]>, out: &mut [f32]) {
        let in_dim = self.in_dim;
        let min_rows = (131072 / in_dim.max(64)).clamp(64, 512);
        pool::parallel_chunks_mut(out, 4, min_rows, |r0, chunk| {
            let n = chunk.len();
            let mut j = 0;
            while j + 4 <= n {
                let r = r0 + j;
                let [mut d0, mut d1, mut d2, mut d3] = dot4_f32(
                    x,
                    &weight[r * in_dim..(r + 1) * in_dim],
                    &weight[(r + 1) * in_dim..(r + 2) * in_dim],
                    &weight[(r + 2) * in_dim..(r + 3) * in_dim],
                    &weight[(r + 3) * in_dim..(r + 4) * in_dim],
                );
                if let Some(b) = bias {
                    d0 += b[r];
                    d1 += b[r + 1];
                    d2 += b[r + 2];
                    d3 += b[r + 3];
                }
                chunk[j] = d0;
                chunk[j + 1] = d1;
                chunk[j + 2] = d2;
                chunk[j + 3] = d3;
                j += 4;
            }
            while j < n {
                let r = r0 + j;
                let wr = &weight[r * in_dim..(r + 1) * in_dim];
                chunk[j] = dot_f32(x, wr) + bias.map_or(0.0, |b| b[r]);
                j += 1;
            }
        });
    }

    /// Batched matrix-matrix multiply over `T` rows: `x [T, in_dim]` -> `out [T, out_dim]`.
    pub fn matmul_rows(&self, x: &[f32], t: usize, out: &mut [f32]) {
        debug_assert_eq!(x.len(), t * self.in_dim);
        debug_assert_eq!(out.len(), t * self.out_dim);
        if t == 1 {
            self.matvec(x, out);
            return;
        }
        self.matmul_rows_range(x, t, 0, self.out_dim, out);
    }

    /// Batched matrix-matrix multiply computing only output rows `row_start..row_start+row_count`:
    /// `x [T, in_dim]` -> `out [T, row_count]` (used to skip discarded Q/gate on last Prefix-LM layer).
    pub fn matmul_rows_range(
        &self,
        x: &[f32],
        t: usize,
        row_start: usize,
        row_count: usize,
        out: &mut [f32],
    ) {
        debug_assert_eq!(x.len(), t * self.in_dim);
        debug_assert_eq!(out.len(), t * row_count);
        debug_assert!(row_start + row_count <= self.out_dim);
        if row_count == 0 || t == 0 {
            return;
        }
        if t == 1 && row_start == 0 && row_count == self.out_dim {
            self.matvec(x, out);
            return;
        }
        let in_dim = self.in_dim;
        let out_dim = row_count;
        let bias = self
            .bias
            .as_deref()
            .map(|b| &b[row_start..row_start + row_count]);

        if self.try_matmul_q8_i8(x, t, row_start, out_dim, bias, out) {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if t >= 8 && self.try_matmul_sgemm_tiled(x, t, row_start, out_dim, bias, out) {
            return;
        }
        if self.try_matmul_q_dequant_dot4(x, t, row_start, out_dim, bias, out) {
            return;
        }

        if row_start == 0 && out_dim == self.out_dim {
            if t >= 4 {
                pool::parallel_chunks_mut(out, out_dim, out_dim, |elem_off, chunk| {
                    let t0 = elem_off / out_dim;
                    for j in 0..(chunk.len() / out_dim) {
                        let ti = t0 + j;
                        self.matvec_seq(
                            &x[ti * in_dim..(ti + 1) * in_dim],
                            &mut chunk[j * out_dim..(j + 1) * out_dim],
                        );
                    }
                });
                return;
            }
            for ti in 0..t {
                self.matvec(
                    &x[ti * in_dim..(ti + 1) * in_dim],
                    &mut out[ti * out_dim..(ti + 1) * out_dim],
                );
            }
            return;
        }

        for ti in 0..t {
            self.matvec_seq_range(
                &x[ti * in_dim..(ti + 1) * in_dim],
                row_start,
                out_dim,
                &mut out[ti * out_dim..(ti + 1) * out_dim],
            );
        }
    }

    /// Integer-quantized Q8_64 GEMM (`ARM64 SDOT` for `2..8`, `x86_64 AVX-512 VNNI` for `t >= 2`).
    #[allow(clippy::too_many_arguments, unused_variables)]
    fn try_matmul_q8_i8(
        &self,
        x: &[f32],
        t: usize,
        row_start: usize,
        out_dim: usize,
        bias: Option<&[f32]>,
        out: &mut [f32],
    ) -> bool {
        let in_dim = self.in_dim;
        if in_dim > 8192 || out_dim < 64 {
            return false;
        }
        let LinearWeights::Q8 {
            packed,
            scales,
            qbiases,
            group_size: 64,
        } = &self.weights
        else {
            return false;
        };

        #[cfg(target_arch = "aarch64")]
        if (2..8).contains(&t) && std::arch::is_aarch64_feature_detected!("dotprod") {
            let ng = in_dim / 64;
            thread_local! {
                static Q8_SCRATCH: std::cell::RefCell<(Vec<i8>, Vec<f32>, Vec<f32>)> =
                    const { std::cell::RefCell::new((Vec::new(), Vec::new(), Vec::new())) };
            }
            Q8_SCRATCH.with(|cell| {
                let mut sc = cell.borrow_mut();
                let (ref mut xq_buf, ref mut xs_buf, ref mut xg_buf) = *sc;
                if xq_buf.len() < t * in_dim {
                    xq_buf.resize(t * in_dim, 0);
                }
                if xs_buf.len() < t * ng {
                    xs_buf.resize(t * ng, 0.0);
                }
                if xg_buf.len() < t * ng {
                    xg_buf.resize(t * ng, 0.0);
                }
                let xq_all = &mut xq_buf[..t * in_dim];
                let xs_all = &mut xs_buf[..t * ng];
                let xg_all = &mut xg_buf[..t * ng];
                for ti in 0..t {
                    unsafe {
                        simd_arm::quantize_x_q8_64_neon(
                            &x[ti * in_dim..(ti + 1) * in_dim],
                            &mut xq_all[ti * in_dim..(ti + 1) * in_dim],
                            &mut xs_all[ti * ng..(ti + 1) * ng],
                            &mut xg_all[ti * ng..(ti + 1) * ng],
                        );
                    }
                }
                let out_ptr = out.as_mut_ptr() as usize;
                let min_rows = (32768 / in_dim.max(64)).clamp(32, 128);
                pool::parallel_for(
                    out_dim.div_ceil(4),
                    (min_rows / 4).max(8),
                    |b0, b1| unsafe {
                        simd_arm::matmul_small_t_q8_64_sdot_range(
                            xq_all,
                            xs_all,
                            xg_all,
                            t,
                            in_dim,
                            ng,
                            packed,
                            scales,
                            qbiases,
                            bias,
                            row_start,
                            b0 * 4,
                            (b1 * 4).min(out_dim),
                            out_ptr as *mut f32,
                            out_dim,
                        );
                    },
                );
            });
            return true;
        }

        #[cfg(target_arch = "x86_64")]
        if t >= 2 && simd_x86::has_avx512_vnni() {
            let ng = in_dim / 64;
            thread_local! {
                static Q8_SCRATCH: std::cell::RefCell<(Vec<i8>, Vec<f32>, Vec<f32>)> =
                    const { std::cell::RefCell::new((Vec::new(), Vec::new(), Vec::new())) };
            }
            Q8_SCRATCH.with(|cell| {
                let mut sc = cell.borrow_mut();
                let (ref mut xq_buf, ref mut xs_buf, ref mut xg_buf) = *sc;
                if xq_buf.len() < t * in_dim {
                    xq_buf.resize(t * in_dim, 0);
                }
                if xs_buf.len() < t * ng {
                    xs_buf.resize(t * ng, 0.0);
                }
                if xg_buf.len() < t * ng {
                    xg_buf.resize(t * ng, 0.0);
                }
                let xq_all = &mut xq_buf[..t * in_dim];
                let xs_all = &mut xs_buf[..t * ng];
                let xg_all = &mut xg_buf[..t * ng];
                for ti in 0..t {
                    unsafe {
                        simd_x86::quantize_x_q8_64_avx2(
                            &x[ti * in_dim..(ti + 1) * in_dim],
                            &mut xq_all[ti * in_dim..(ti + 1) * in_dim],
                            &mut xs_all[ti * ng..(ti + 1) * ng],
                            &mut xg_all[ti * ng..(ti + 1) * ng],
                        );
                    }
                }
                let out_ptr = out.as_mut_ptr() as usize;
                let min_rows = (32768 / in_dim.max(64)).clamp(32, 128);
                pool::parallel_for(
                    out_dim.div_ceil(4),
                    (min_rows / 4).max(4),
                    |b0, b1| unsafe {
                        simd_x86::matmul_q8_64_avx512vnni_range(
                            xq_all,
                            xs_all,
                            xg_all,
                            t,
                            in_dim,
                            ng,
                            packed,
                            scales,
                            qbiases,
                            bias,
                            row_start,
                            b0 * 4,
                            (b1 * 4).min(out_dim),
                            out_ptr as *mut f32,
                            out_dim,
                        );
                    },
                );
            });
            return true;
        }

        false
    }

    /// Native CPU SGEMM path (`t >= 8`): Accelerate AMX/SME on macOS, `matrixmultiply` on Linux/Windows.
    /// Tiles 64 output rows per L2-hot thread-local buffer directly into disjoint column stripes of `out`.
    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::too_many_arguments)]
    fn try_matmul_sgemm_tiled(
        &self,
        x: &[f32],
        t: usize,
        row_start: usize,
        out_dim: usize,
        bias: Option<&[f32]>,
        out: &mut [f32],
    ) -> bool {
        let in_dim = self.in_dim;
        const BN: usize = 64;
        match &self.weights {
            LinearWeights::F32 { weight } => {
                let w_sub = &weight[row_start * in_dim..(row_start + out_dim) * in_dim];
                #[cfg(target_os = "macos")]
                {
                    unsafe {
                        cblas_sgemm(
                            101,
                            111,
                            112,
                            t as i32,
                            out_dim as i32,
                            in_dim as i32,
                            1.0,
                            x.as_ptr(),
                            in_dim as i32,
                            w_sub.as_ptr(),
                            in_dim as i32,
                            0.0,
                            out.as_mut_ptr(),
                            out_dim as i32,
                        );
                    }
                    if let Some(b) = bias {
                        add_bias_rows(out, t, out_dim, 0, out_dim, b);
                    }
                }
                #[cfg(not(target_os = "macos"))]
                {
                    let out_ptr = out.as_mut_ptr() as usize;
                    pool::parallel_for(out_dim.div_ceil(BN), 1, |t0, t1| {
                        for tile in t0..t1 {
                            let r0 = tile * BN;
                            let nb = (out_dim - r0).min(BN);
                            unsafe {
                                sgemm_nt_stripe(
                                    t,
                                    nb,
                                    in_dim,
                                    x,
                                    &w_sub[r0 * in_dim..(r0 + nb) * in_dim],
                                    out_ptr as *mut f32,
                                    r0,
                                    out_dim,
                                );
                                if let Some(b) = bias {
                                    let out_mut = std::slice::from_raw_parts_mut(
                                        out_ptr as *mut f32,
                                        t * out_dim,
                                    );
                                    add_bias_rows(out_mut, t, out_dim, r0, nb, b);
                                }
                            }
                        }
                    });
                }
                true
            }
            LinearWeights::Q4 {
                packed,
                scales,
                qbiases,
                group_size: 64,
            }
            | LinearWeights::Q8 {
                packed,
                scales,
                qbiases,
                group_size: 64,
            } => {
                let is_q4 = matches!(&self.weights, LinearWeights::Q4 { .. });
                let ng = in_dim / 64;
                let row_bytes = if is_q4 { in_dim / 2 } else { in_dim };
                let out_ptr = out.as_mut_ptr() as usize;
                pool::parallel_for(out_dim.div_ceil(BN), 1, |t0, t1| {
                    thread_local! {
                        static TILE_W: std::cell::RefCell<Vec<f32>> =
                            const { std::cell::RefCell::new(Vec::new()) };
                    }
                    TILE_W.with(|cell| {
                        let mut wbuf = cell.borrow_mut();
                        if wbuf.len() < BN * in_dim {
                            wbuf.resize(BN * in_dim, 0.0);
                        }
                        for tile in t0..t1 {
                            let r0 = tile * BN;
                            let nb = (out_dim - r0).min(BN);
                            let wslice = &mut wbuf[..nb * in_dim];
                            for j in 0..nb {
                                let r = row_start + r0 + j;
                                let dst = &mut wslice[j * in_dim..(j + 1) * in_dim];
                                let pr = &packed[r * row_bytes..(r + 1) * row_bytes];
                                let sr = &scales[r * ng..(r + 1) * ng];
                                let br = &qbiases[r * ng..(r + 1) * ng];
                                if is_q4 {
                                    dequant_q4_64_row(pr, sr, br, dst);
                                } else {
                                    dequant_q8_64_row(pr, sr, br, dst);
                                }
                            }
                            unsafe {
                                sgemm_nt_stripe(
                                    t,
                                    nb,
                                    in_dim,
                                    x,
                                    wslice,
                                    out_ptr as *mut f32,
                                    r0,
                                    out_dim,
                                );
                                if let Some(b) = bias {
                                    let out_mut = std::slice::from_raw_parts_mut(
                                        out_ptr as *mut f32,
                                        t * out_dim,
                                    );
                                    add_bias_rows(out_mut, t, out_dim, r0, nb, b);
                                }
                            }
                        }
                    });
                });
                true
            }
            _ => false,
        }
    }

    /// Dequantize 4 quantized weight rows at a time and accumulate directly into `out[t, out_dim]`
    /// via `dot4_f32` (covers small-T native fallbacks and WASM batched matmul with zero transpose).
    #[allow(clippy::too_many_arguments)]
    fn try_matmul_q_dequant_dot4(
        &self,
        x: &[f32],
        t: usize,
        row_start: usize,
        out_dim: usize,
        bias: Option<&[f32]>,
        out: &mut [f32],
    ) -> bool {
        let in_dim = self.in_dim;
        let (is_q4, packed, scales, qbiases) = match &self.weights {
            LinearWeights::Q4 {
                packed,
                scales,
                qbiases,
                group_size: 64,
            } if t >= 4 && in_dim <= 4096 => (true, packed, scales, qbiases),
            LinearWeights::Q8 {
                packed,
                scales,
                qbiases,
                group_size: 64,
            } if (cfg!(any(target_arch = "aarch64", target_arch = "x86_64")) && t >= 2)
                || (t >= 4 && in_dim <= 4096) =>
            {
                (false, packed, scales, qbiases)
            }
            _ => return false,
        };

        let ng = in_dim / 64;
        let row_bytes = if is_q4 { in_dim / 2 } else { in_dim };
        let out_ptr = out.as_mut_ptr() as usize;
        let min_rows = (32768 / in_dim.max(64)).clamp(32, 128);
        let dequant_row = |rr: usize, dst: &mut [f32]| {
            let pr = &packed[rr * row_bytes..(rr + 1) * row_bytes];
            let sr = &scales[rr * ng..(rr + 1) * ng];
            let br = &qbiases[rr * ng..(rr + 1) * ng];
            if is_q4 {
                dequant_q4_64_row(pr, sr, br, dst);
            } else {
                dequant_q8_64_row(pr, sr, br, dst);
            }
        };

        pool::parallel_for(out_dim.div_ceil(4), (min_rows / 4).max(8), |b0, b1| {
            let r_start = b0 * 4;
            let r_end = (b1 * 4).min(out_dim);
            let mut stack_w = [0.0f32; 4 * 1024];
            let mut heap_w;
            let wbuf: &mut [f32] = if in_dim <= 1024 {
                &mut stack_w[..4 * in_dim]
            } else {
                heap_w = vec![0.0f32; 4 * in_dim];
                &mut heap_w[..]
            };
            let mut r = r_start;
            while r + 4 <= r_end {
                for j in 0..4 {
                    dequant_row(row_start + r + j, &mut wbuf[j * in_dim..(j + 1) * in_dim]);
                }
                let (w0, w1, w2, w3) = (
                    &wbuf[0..in_dim],
                    &wbuf[in_dim..2 * in_dim],
                    &wbuf[2 * in_dim..3 * in_dim],
                    &wbuf[3 * in_dim..4 * in_dim],
                );
                let b0v = bias.map_or(0.0, |bs| bs[r]);
                let b1v = bias.map_or(0.0, |bs| bs[r + 1]);
                let b2v = bias.map_or(0.0, |bs| bs[r + 2]);
                let b3v = bias.map_or(0.0, |bs| bs[r + 3]);
                for ti in 0..t {
                    let xr = &x[ti * in_dim..(ti + 1) * in_dim];
                    let [d0, d1, d2, d3] = dot4_f32(xr, w0, w1, w2, w3);
                    unsafe {
                        let dst = (out_ptr as *mut f32).add(ti * out_dim + r);
                        *dst = d0 + b0v;
                        *dst.add(1) = d1 + b1v;
                        *dst.add(2) = d2 + b2v;
                        *dst.add(3) = d3 + b3v;
                    }
                }
                r += 4;
            }
            while r < r_end {
                dequant_row(row_start + r, &mut wbuf[0..in_dim]);
                let bv = bias.map_or(0.0, |bs| bs[r]);
                for ti in 0..t {
                    let xr = &x[ti * in_dim..(ti + 1) * in_dim];
                    let d = dot_f32(xr, &wbuf[0..in_dim]) + bv;
                    unsafe {
                        *(out_ptr as *mut f32).add(ti * out_dim + r) = d;
                    }
                }
                r += 1;
            }
        });
        true
    }

    #[inline]
    fn matvec_seq_range(&self, x: &[f32], row_start: usize, row_count: usize, out: &mut [f32]) {
        let bias = self
            .bias
            .as_deref()
            .map(|b| &b[row_start..row_start + row_count]);
        match &self.weights {
            LinearWeights::Q4 {
                packed,
                scales,
                qbiases,
                group_size,
            } => {
                let gs = *group_size;
                let ng = self.in_dim / gs;
                let mut x_gsums = [0.0f32; 128];
                compute_group_sums(x, gs, &mut x_gsums[..ng]);
                let x_gsums = &x_gsums[..ng];
                let row_bytes = self.in_dim / 2;
                for (j, y) in out.iter_mut().enumerate().take(row_count) {
                    let r = row_start + j;
                    let pr = &packed[r * row_bytes..(r + 1) * row_bytes];
                    let sr = &scales[r * ng..(r + 1) * ng];
                    let br = &qbiases[r * ng..(r + 1) * ng];
                    *y = dot_q4_row(x, x_gsums, pr, sr, br, gs) + bias.map_or(0.0, |b| b[j]);
                }
            }
            LinearWeights::Q8 {
                packed,
                scales,
                qbiases,
                group_size,
            } => {
                let gs = *group_size;
                let ng = self.in_dim / gs;
                let mut x_gsums = [0.0f32; 128];
                compute_group_sums(x, gs, &mut x_gsums[..ng]);
                let x_gsums = &x_gsums[..ng];
                let row_bytes = self.in_dim;
                for (j, y) in out.iter_mut().enumerate().take(row_count) {
                    let r = row_start + j;
                    let pr = &packed[r * row_bytes..(r + 1) * row_bytes];
                    let sr = &scales[r * ng..(r + 1) * ng];
                    let br = &qbiases[r * ng..(r + 1) * ng];
                    *y = dot_q8_row(x, x_gsums, pr, sr, br, gs) + bias.map_or(0.0, |b| b[j]);
                }
            }
            LinearWeights::F32 { weight } => {
                let in_dim = self.in_dim;
                for (j, y) in out.iter_mut().enumerate().take(row_count) {
                    let r = row_start + j;
                    *y = dot_f32(x, &weight[r * in_dim..(r + 1) * in_dim])
                        + bias.map_or(0.0, |b| b[j]);
                }
            }
        }
    }

    /// Single-threaded matvec (used inside outer parallel loops over tokens/frames).
    #[inline]
    pub fn matvec_seq(&self, x: &[f32], out: &mut [f32]) {
        self.matvec_seq_range(x, 0, self.out_dim, out);
    }
}

// ============================================================================
// Architecture-dispatched dot products (ARM64 NEON, x86_64 AVX2, WASM SIMD128, scalar)
// ============================================================================

#[inline]
pub fn dot_f32(a: &[f32], b: &[f32]) -> f32 {
    debug_assert_eq!(a.len(), b.len());
    #[cfg(target_arch = "aarch64")]
    {
        return unsafe { simd_arm::dot_f32_neon(a, b) };
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        return dot_f32_wasm(a, b);
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        return unsafe { simd_x86::dot_f32_avx2(a, b) };
    }
    #[allow(unreachable_code)]
    dot_f32_scalar(a, b)
}

#[inline]
fn dot_f32_scalar(a: &[f32], b: &[f32]) -> f32 {
    let mut s0 = 0.0f32;
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    let mut s3 = 0.0f32;
    let n = a.len();
    let chunks = n / 4;
    for i in 0..chunks {
        let j = i * 4;
        s0 += a[j] * b[j];
        s1 += a[j + 1] * b[j + 1];
        s2 += a[j + 2] * b[j + 2];
        s3 += a[j + 3] * b[j + 3];
    }
    let mut s = (s0 + s1) + (s2 + s3);
    for j in (chunks * 4)..n {
        s += a[j] * b[j];
    }
    s
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[inline(always)]
fn hsum_f32x4(v: std::arch::wasm32::v128) -> f32 {
    use std::arch::wasm32::*;
    f32x4_extract_lane::<0>(v)
        + f32x4_extract_lane::<1>(v)
        + f32x4_extract_lane::<2>(v)
        + f32x4_extract_lane::<3>(v)
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[inline]
fn dot_f32_wasm(a: &[f32], b: &[f32]) -> f32 {
    use std::arch::wasm32::*;
    let n = a.len();
    let pa = a.as_ptr();
    let pb = b.as_ptr();
    let mut acc0 = f32x4_splat(0.0);
    let mut acc1 = f32x4_splat(0.0);
    let mut i = 0;
    unsafe {
        while i + 8 <= n {
            let va0 = v128_load(pa.add(i) as *const v128);
            let vb0 = v128_load(pb.add(i) as *const v128);
            let va1 = v128_load(pa.add(i + 4) as *const v128);
            let vb1 = v128_load(pb.add(i + 4) as *const v128);
            acc0 = f32x4_add(acc0, f32x4_mul(va0, vb0));
            acc1 = f32x4_add(acc1, f32x4_mul(va1, vb1));
            i += 8;
        }
        let mut sum = hsum_f32x4(f32x4_add(acc0, acc1));
        while i < n {
            sum += *pa.add(i) * *pb.add(i);
            i += 1;
        }
        sum
    }
}

#[inline]
fn dot_q4_row(
    x: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
    group_size: usize,
) -> f32 {
    #[cfg(target_arch = "aarch64")]
    if group_size == 64 {
        return unsafe { simd_arm::dot_q4_64_neon(x, x_gsums, packed, scales, qbiases) };
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    if group_size == 64 {
        return dot_q4_64_wasm(x, x_gsums, packed, scales, qbiases);
    }
    #[cfg(target_arch = "x86_64")]
    if group_size == 64 && simd_x86::has_avx2_fma() {
        return unsafe { simd_x86::dot_q4_64_avx2(x, x_gsums, packed, scales, qbiases) };
    }
    #[allow(unreachable_code)]
    dot_q4_scalar(x, x_gsums, packed, scales, qbiases, group_size)
}

#[inline]
fn dot_q4_scalar(
    x: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
    group_size: usize,
) -> f32 {
    let ng = scales.len();
    let half_gs = group_size / 2;
    let mut total = 0.0f32;
    for g in 0..ng {
        let xp = &x[g * group_size..(g + 1) * group_size];
        let pp = &packed[g * half_gs..(g + 1) * half_gs];
        let mut s0 = 0.0f32;
        let mut s1 = 0.0f32;
        for j in 0..half_gs {
            let byte = pp[j];
            s0 += (byte & 0x0F) as f32 * xp[2 * j];
            s1 += (byte >> 4) as f32 * xp[2 * j + 1];
        }
        total += scales[g] * (s0 + s1) + qbiases[g] * x_gsums[g];
    }
    total
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[inline]
fn dot_q4_64_wasm(
    x: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
) -> f32 {
    use std::arch::wasm32::*;
    let ng = scales.len();
    let px = x.as_ptr();
    let pp = packed.as_ptr();
    let mask_lo = u8x16_splat(0x0F);
    let mut total = 0.0f32;
    unsafe {
        for g in 0..ng {
            let mut acc0 = f32x4_splat(0.0);
            let mut acc1 = f32x4_splat(0.0);
            let gpx = px.add(g * 64);
            let gpp = pp.add(g * 32);
            for c in 0..2 {
                let bytes = v128_load(gpp.add(c * 16) as *const v128);
                let lo = v128_and(bytes, mask_lo);
                let hi = u8x16_shr(bytes, 4);
                let q_0_15 =
                    u8x16_shuffle::<0, 16, 1, 17, 2, 18, 3, 19, 4, 20, 5, 21, 6, 22, 7, 23>(lo, hi);
                let q_16_31 =
                    u8x16_shuffle::<8, 24, 9, 25, 10, 26, 11, 27, 12, 28, 13, 29, 14, 30, 15, 31>(
                        lo, hi,
                    );
                let xbase = gpx.add(c * 32);
                let u16_a = u16x8_extend_low_u8x16(q_0_15);
                let u16_b = u16x8_extend_high_u8x16(q_0_15);
                let f0 = f32x4_convert_u32x4(u32x4_extend_low_u16x8(u16_a));
                let f1 = f32x4_convert_u32x4(u32x4_extend_high_u16x8(u16_a));
                let f2 = f32x4_convert_u32x4(u32x4_extend_low_u16x8(u16_b));
                let f3 = f32x4_convert_u32x4(u32x4_extend_high_u16x8(u16_b));
                acc0 = f32x4_add(acc0, f32x4_mul(f0, v128_load(xbase as *const v128)));
                acc1 = f32x4_add(acc1, f32x4_mul(f1, v128_load(xbase.add(4) as *const v128)));
                acc0 = f32x4_add(acc0, f32x4_mul(f2, v128_load(xbase.add(8) as *const v128)));
                acc1 = f32x4_add(acc1, f32x4_mul(f3, v128_load(xbase.add(12) as *const v128)));

                let u16_c = u16x8_extend_low_u8x16(q_16_31);
                let u16_d = u16x8_extend_high_u8x16(q_16_31);
                let f4 = f32x4_convert_u32x4(u32x4_extend_low_u16x8(u16_c));
                let f5 = f32x4_convert_u32x4(u32x4_extend_high_u16x8(u16_c));
                let f6 = f32x4_convert_u32x4(u32x4_extend_low_u16x8(u16_d));
                let f7 = f32x4_convert_u32x4(u32x4_extend_high_u16x8(u16_d));
                acc0 = f32x4_add(acc0, f32x4_mul(f4, v128_load(xbase.add(16) as *const v128)));
                acc1 = f32x4_add(acc1, f32x4_mul(f5, v128_load(xbase.add(20) as *const v128)));
                acc0 = f32x4_add(acc0, f32x4_mul(f6, v128_load(xbase.add(24) as *const v128)));
                acc1 = f32x4_add(acc1, f32x4_mul(f7, v128_load(xbase.add(28) as *const v128)));
            }
            let gdot = hsum_f32x4(f32x4_add(acc0, acc1));
            total += *scales.get_unchecked(g) * gdot
                + *qbiases.get_unchecked(g) * *x_gsums.get_unchecked(g);
        }
    }
    total
}

#[inline]
fn dot_q8_row(
    x: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
    group_size: usize,
) -> f32 {
    #[cfg(target_arch = "aarch64")]
    if group_size == 64 {
        return unsafe { simd_arm::dot_q8_64_neon(x, x_gsums, packed, scales, qbiases) };
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    if group_size == 64 {
        return dot_q8_64_wasm(x, x_gsums, packed, scales, qbiases);
    }
    #[cfg(target_arch = "x86_64")]
    if group_size == 64 && simd_x86::has_avx2_fma() {
        return unsafe { simd_x86::dot_q8_64_avx2(x, x_gsums, packed, scales, qbiases) };
    }
    #[allow(unreachable_code)]
    dot_q8_scalar(x, x_gsums, packed, scales, qbiases, group_size)
}

#[inline]
fn dot_q8_scalar(
    x: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
    group_size: usize,
) -> f32 {
    let ng = scales.len();
    let mut total = 0.0f32;
    for g in 0..ng {
        let xp = &x[g * group_size..(g + 1) * group_size];
        let pp = &packed[g * group_size..(g + 1) * group_size];
        let mut s = 0.0f32;
        for k in 0..group_size {
            s += (pp[k] as f32) * xp[k];
        }
        total += scales[g] * s + qbiases[g] * x_gsums[g];
    }
    total
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[inline]
fn dot_q8_64_wasm(
    x: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
) -> f32 {
    use std::arch::wasm32::*;
    let ng = scales.len();
    let px = x.as_ptr();
    let pp = packed.as_ptr();
    let mut total = 0.0f32;
    unsafe {
        for g in 0..ng {
            let mut acc0 = f32x4_splat(0.0);
            let mut acc1 = f32x4_splat(0.0);
            let gpx = px.add(g * 64);
            let gpp = pp.add(g * 64);
            for c in 0..4 {
                let b = v128_load(gpp.add(c * 16) as *const v128);
                let u16_lo = u16x8_extend_low_u8x16(b);
                let u16_hi = u16x8_extend_high_u8x16(b);
                let xb = gpx.add(c * 16);
                acc0 = f32x4_add(
                    acc0,
                    f32x4_mul(
                        f32x4_convert_u32x4(u32x4_extend_low_u16x8(u16_lo)),
                        v128_load(xb as *const v128),
                    ),
                );
                acc1 = f32x4_add(
                    acc1,
                    f32x4_mul(
                        f32x4_convert_u32x4(u32x4_extend_high_u16x8(u16_lo)),
                        v128_load(xb.add(4) as *const v128),
                    ),
                );
                acc0 = f32x4_add(
                    acc0,
                    f32x4_mul(
                        f32x4_convert_u32x4(u32x4_extend_low_u16x8(u16_hi)),
                        v128_load(xb.add(8) as *const v128),
                    ),
                );
                acc1 = f32x4_add(
                    acc1,
                    f32x4_mul(
                        f32x4_convert_u32x4(u32x4_extend_high_u16x8(u16_hi)),
                        v128_load(xb.add(12) as *const v128),
                    ),
                );
            }
            let gdot = hsum_f32x4(f32x4_add(acc0, acc1));
            total += *scales.get_unchecked(g) * gdot
                + *qbiases.get_unchecked(g) * *x_gsums.get_unchecked(g);
        }
    }
    total
}

/// Compute 4 simultaneous dot products `[x·w0, x·w1, x·w2, x·w3]` reading `x` only ONCE!
#[inline]
pub fn dot4_f32(x: &[f32], w0: &[f32], w1: &[f32], w2: &[f32], w3: &[f32]) -> [f32; 4] {
    #[cfg(target_arch = "aarch64")]
    {
        return unsafe { simd_arm::dot4_f32_neon(x, w0, w1, w2, w3) };
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        return unsafe { simd_x86::dot4_f32_avx2(x, w0, w1, w2, w3) };
    }
    #[allow(unreachable_code)]
    [
        dot_f32(x, w0),
        dot_f32(x, w1),
        dot_f32(x, w2),
        dot_f32(x, w3),
    ]
}

#[inline]
fn compute_group_sums(x: &[f32], gs: usize, out: &mut [f32]) {
    #[cfg(target_arch = "aarch64")]
    if gs == 64 {
        unsafe { simd_arm::compute_group_sums_64_neon(x, out) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if gs == 64 && simd_x86::has_avx2() {
        unsafe { simd_x86::compute_group_sums_64_avx2(x, out) };
        return;
    }
    for (g, dst) in out.iter_mut().enumerate() {
        let base = g * gs;
        let mut s = 0.0f32;
        for k in 0..gs {
            s += x[base + k];
        }
        *dst = s;
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[inline]
fn add_bias_rows(out: &mut [f32], t: usize, out_dim: usize, r0: usize, nb: usize, bias: &[f32]) {
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::add_bias_rows_neon(out, t, out_dim, r0, nb, bias) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2() {
        unsafe { simd_x86::add_bias_rows_avx2(out, t, out_dim, r0, nb, bias) };
        return;
    }
    #[allow(unreachable_code)]
    for ti in 0..t {
        let row = &mut out[ti * out_dim + r0..ti * out_dim + r0 + nb];
        for c in 0..nb {
            row[c] += bias[r0 + c];
        }
    }
}

/// Vectorized `dst[i] += alpha * src[i]` (used in SDPA value accumulation & depthwise conv).
#[inline]
pub fn axpy_f32(dst: &mut [f32], src: &[f32], alpha: f32) {
    debug_assert_eq!(dst.len(), src.len());
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::axpy_f32_neon(dst, src, alpha) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        unsafe { simd_x86::axpy_f32_avx2(dst, src, alpha) };
        return;
    }
    #[allow(unreachable_code)]
    for i in 0..dst.len() {
        dst[i] += alpha * src[i];
    }
}

/// Vectorized `dst[i] += src[i] * w[i]` (used in Vocos depthwise conv with transposed `[K, C]` weights).
#[inline]
pub fn fma_slice_f32(dst: &mut [f32], src: &[f32], w: &[f32]) {
    debug_assert_eq!(dst.len(), src.len());
    debug_assert_eq!(dst.len(), w.len());
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::fma_slice_f32_neon(dst, src, w) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        unsafe { simd_x86::fma_slice_f32_avx2(dst, src, w) };
        return;
    }
    #[allow(unreachable_code)]
    for i in 0..dst.len() {
        dst[i] += src[i] * w[i];
    }
}

/// Vectorized `out[i] = res[i] + out[i] * gamma[i]` (used in Vocos ConvNeXt residual).
#[inline]
pub fn fma_residual_inplace(out: &mut [f32], res: &[f32], gamma: &[f32]) {
    debug_assert_eq!(out.len(), res.len());
    debug_assert_eq!(out.len(), gamma.len());
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::fma_residual_inplace_neon(out, res, gamma) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        unsafe { simd_x86::fma_residual_inplace_avx2(out, res, gamma) };
        return;
    }
    #[allow(unreachable_code)]
    for i in 0..out.len() {
        out[i] = res[i] + out[i] * gamma[i];
    }
}

#[inline]
fn dequant_q4_64_row(packed: &[u8], scales: &[f32], qbiases: &[f32], out: &mut [f32]) {
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::dequant_q4_64_row_neon(packed, scales, qbiases, out) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        unsafe { simd_x86::dequant_q4_64_row_avx2(packed, scales, qbiases, out) };
        return;
    }
    #[allow(unreachable_code)]
    for g in 0..scales.len() {
        let s = scales[g];
        let b = qbiases[g];
        let pp = &packed[g * 32..(g + 1) * 32];
        let dst = &mut out[g * 64..(g + 1) * 64];
        for j in 0..32 {
            let byte = pp[j];
            dst[2 * j] = (byte & 0x0F) as f32 * s + b;
            dst[2 * j + 1] = (byte >> 4) as f32 * s + b;
        }
    }
}

#[inline]
fn dequant_q8_64_row(packed: &[u8], scales: &[f32], qbiases: &[f32], out: &mut [f32]) {
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::dequant_q8_64_row_neon(packed, scales, qbiases, out) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        unsafe { simd_x86::dequant_q8_64_row_avx2(packed, scales, qbiases, out) };
        return;
    }
    #[allow(unreachable_code)]
    for g in 0..scales.len() {
        let s = scales[g];
        let b = qbiases[g];
        let pp = &packed[g * 64..(g + 1) * 64];
        let dst = &mut out[g * 64..(g + 1) * 64];
        for k in 0..64 {
            dst[k] = (pp[k] as f32) * s + b;
        }
    }
}

// ============================================================================
// Elementwise ops: RMSNorm, LayerNorm, SiLU, GELU, Sigmoid, Softmax, Partial RoPE
// ============================================================================

#[inline]
pub fn rms_norm(x: &[f32], weight: &[f32], eps: f32, out: &mut [f32]) {
    let n = x.len();
    let inv = 1.0 / (dot_f32(x, x) / (n as f32) + eps).sqrt();
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::rms_norm_scale_neon(x, weight, inv, out) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2() {
        unsafe { simd_x86::rms_norm_scale_avx2(x, weight, inv, out) };
        return;
    }
    #[allow(unreachable_code)]
    for i in 0..n {
        out[i] = x[i] * inv * weight[i];
    }
}

#[inline]
pub fn rms_norm_inplace(x: &mut [f32], weight: &[f32], eps: f32) {
    let n = x.len();
    let inv = 1.0 / (dot_f32(x, x) / (n as f32) + eps).sqrt();
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::rms_norm_inplace_scale_neon(x, weight, inv) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2() {
        unsafe { simd_x86::rms_norm_inplace_scale_avx2(x, weight, inv) };
        return;
    }
    #[allow(unreachable_code)]
    for i in 0..n {
        x[i] = x[i] * inv * weight[i];
    }
}

#[inline(always)]
fn mean_and_inv_std(x: &[f32], eps: f32) -> (f32, f32) {
    #[cfg(target_arch = "aarch64")]
    {
        return unsafe { simd_arm::mean_and_inv_std_neon(x, eps) };
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        return unsafe { simd_x86::mean_and_inv_std_avx2(x, eps) };
    }
    #[allow(unreachable_code)]
    {
        let n = x.len() as f32;
        let mean = x.iter().sum::<f32>() / n;
        let var = x.iter().map(|&v| (v - mean) * (v - mean)).sum::<f32>();
        (mean, 1.0 / (var / n + eps).sqrt())
    }
}

#[inline]
pub fn layer_norm(x: &[f32], weight: &[f32], bias: &[f32], eps: f32, out: &mut [f32]) {
    let (mean, inv) = mean_and_inv_std(x, eps);
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::layer_norm_neon(x, weight, bias, mean, inv, out) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        unsafe { simd_x86::layer_norm_avx2(x, weight, bias, mean, inv, out) };
        return;
    }
    #[allow(unreachable_code)]
    for i in 0..x.len() {
        out[i] = (x[i] - mean) * inv * weight[i] + bias[i];
    }
}

#[inline]
pub fn layer_norm_no_affine(x: &[f32], eps: f32, out: &mut [f32]) {
    let (mean, inv) = mean_and_inv_std(x, eps);
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::layer_norm_no_affine_neon(x, mean, inv, out) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2() {
        unsafe { simd_x86::layer_norm_no_affine_avx2(x, mean, inv, out) };
        return;
    }
    #[allow(unreachable_code)]
    for i in 0..x.len() {
        out[i] = (x[i] - mean) * inv;
    }
}

#[inline]
pub fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

#[inline]
pub fn silu(x: f32) -> f32 {
    x / (1.0 + (-x).exp())
}

/// Exact GELU (`0.5 * x * (1 + erf(x / sqrt(2)))`), matching PyTorch & MLX `nn.gelu`.
#[inline]
pub fn gelu_exact(x: f32) -> f32 {
    0.5 * x * (1.0 + erf_approx(x * std::f32::consts::FRAC_1_SQRT_2))
}

/// High-accuracy Abramowitz & Stegun 7.1.26 erf(x) (max error < 1.5e-7).
#[inline]
#[allow(clippy::excessive_precision)]
fn erf_approx(x: f32) -> f32 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let ax = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t
            * (-ax * ax).exp();
    sign * y
}

/// Parallel + SIMD exact GELU in-place over a slice (huge speedup for Vocos `mid`).
#[inline]
pub fn gelu_slice_inplace(x: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    let has_avx2_fma = simd_x86::has_avx2_fma();
    pool::parallel_chunks_mut(x, 64, 4096, |_, sub| {
        #[cfg(target_arch = "aarch64")]
        unsafe {
            simd_arm::gelu_exact_neon_slice(sub);
            return;
        }
        #[cfg(target_arch = "x86_64")]
        if has_avx2_fma {
            unsafe { simd_x86::gelu_exact_avx2_slice(sub) };
            return;
        }
        #[allow(unreachable_code)]
        for v in sub.iter_mut() {
            *v = gelu_exact(*v);
        }
    });
}

/// Vectorized `x[i] = silu(x[i])` in-place.
#[inline]
pub fn silu_inplace(x: &mut [f32]) {
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::silu_inplace_neon(x) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        unsafe { simd_x86::silu_inplace_avx2(x) };
        return;
    }
    #[allow(unreachable_code)]
    for v in x.iter_mut() {
        *v = silu(*v);
    }
}

/// Vectorized `out[i] = silu(gate[i]) * up[i]`.
#[inline]
pub fn silu_mul_slice(gate: &[f32], up: &[f32], out: &mut [f32]) {
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::silu_mul_slice_neon(gate, up, out) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        unsafe { simd_x86::silu_mul_slice_avx2(gate, up, out) };
        return;
    }
    #[allow(unreachable_code)]
    for i in 0..out.len() {
        out[i] = silu(gate[i]) * up[i];
    }
}

/// Vectorized `out[i] *= sigmoid(gate[i])`.
#[inline]
pub fn sigmoid_mul_inplace(out: &mut [f32], gate: &[f32]) {
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::sigmoid_mul_inplace_neon(out, gate) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        unsafe { simd_x86::sigmoid_mul_inplace_avx2(out, gate) };
        return;
    }
    #[allow(unreachable_code)]
    for i in 0..out.len() {
        out[i] *= sigmoid(gate[i]);
    }
}

/// Vectorized `dst[i] += src[i]`.
#[inline]
pub fn add_slice_inplace(dst: &mut [f32], src: &[f32]) {
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::add_slice_inplace_neon(dst, src) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2() {
        unsafe { simd_x86::add_slice_inplace_avx2(dst, src) };
        return;
    }
    #[allow(unreachable_code)]
    for i in 0..dst.len() {
        dst[i] += src[i];
    }
}

/// Precompute `(cos, sin)` tables for position `pos` once, to reuse across all heads & layers.
#[inline]
pub fn precompute_rope(pos: usize, inv_freq: &[f32], cos_out: &mut [f32], sin_out: &mut [f32]) {
    let p = pos as f32;
    for (k, &freq) in inv_freq.iter().enumerate() {
        let (s, c) = (p * freq).sin_cos();
        cos_out[k] = c;
        sin_out[k] = s;
    }
}

/// Apply interleaved partial RoPE in-place using precomputed `(cos, sin)`.
#[inline]
pub fn apply_partial_rope_precomputed(vec: &mut [f32], cos: &[f32], sin: &[f32]) {
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::apply_partial_rope_precomputed_neon(vec, cos, sin) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        unsafe { simd_x86::apply_partial_rope_precomputed_avx2(vec, cos, sin) };
        return;
    }
    #[allow(unreachable_code)]
    for k in 0..cos.len() {
        let c = cos[k];
        let s = sin[k];
        let x0 = vec[2 * k];
        let x1 = vec[2 * k + 1];
        vec[2 * k] = x0 * c - x1 * s;
        vec[2 * k + 1] = x0 * s + x1 * c;
    }
}

/// Apply traditional interleaved partial RoPE in-place on a single head vector `[head_dim]` at position `pos`.
#[inline]
pub fn apply_partial_rope_inplace(vec: &mut [f32], pos: usize, inv_freq: &[f32]) {
    let p = pos as f32;
    for (k, &freq) in inv_freq.iter().enumerate() {
        let (s, c) = (p * freq).sin_cos();
        let x0 = vec[2 * k];
        let x1 = vec[2 * k + 1];
        vec[2 * k] = x0 * c - x1 * s;
        vec[2 * k + 1] = x0 * s + x1 * c;
    }
}

/// Vectorized Vocos polar-to-complex conversion:
/// `out_re[k] = exp(clamp(log_mag[k], log_min, log_max)) * cos(phase[k])`,
/// `out_im[k] = exp(clamp(log_mag[k], log_min, log_max)) * sin(phase[k])`.
/// Writes interleaved `(re, im)` pairs into `out_re_im` (`len == 2 * log_mag.len()`).
#[inline]
pub fn vocos_polar_to_complex(
    log_mag: &[f32],
    phase: &[f32],
    log_min: f32,
    log_max: f32,
    out_re_im: &mut [f32],
) {
    let n = log_mag.len();
    debug_assert_eq!(phase.len(), n);
    debug_assert_eq!(out_re_im.len(), 2 * n);
    #[cfg(target_arch = "aarch64")]
    {
        unsafe {
            simd_arm::vocos_polar_to_complex_neon(log_mag, phase, log_min, log_max, out_re_im)
        };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        unsafe {
            simd_x86::vocos_polar_to_complex_avx2(log_mag, phase, log_min, log_max, out_re_im)
        };
        return;
    }
    #[allow(unreachable_code)]
    for k in 0..n {
        let mag = log_mag[k].clamp(log_min, log_max).exp();
        let (sin_p, cos_p) = phase[k].sin_cos();
        out_re_im[2 * k] = mag * cos_p;
        out_re_im[2 * k + 1] = mag * sin_p;
    }
}

/// In-place numerically stable softmax over `scores` with SIMD `exp`.
#[inline]
pub fn softmax_inplace(scores: &mut [f32]) {
    if scores.is_empty() {
        return;
    }
    #[cfg(target_arch = "aarch64")]
    {
        unsafe { simd_arm::softmax_inplace_neon(scores) };
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd_x86::has_avx2_fma() {
        unsafe { simd_x86::softmax_inplace_avx2(scores) };
        return;
    }
    #[allow(unreachable_code)]
    {
        let mut max_v = f32::NEG_INFINITY;
        for &s in scores.iter() {
            if s > max_v {
                max_v = s;
            }
        }
        let mut sum = 0.0f32;
        for s in scores.iter_mut() {
            *s = (*s - max_v).exp();
            sum += *s;
        }
        let inv = 1.0 / sum;
        for s in scores.iter_mut() {
            *s *= inv;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg_vec(seed: &mut u64, n: usize, scale: f32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                *seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let u = ((*seed >> 33) as f32) / (u32::MAX as f32 * 0.5) - 1.0;
                u * scale
            })
            .collect()
    }

    fn make_q4_linear(
        seed: &mut u64,
        in_dim: usize,
        out_dim: usize,
        with_bias: bool,
    ) -> (QLinear, Vec<f32>) {
        let ng = in_dim / 64;
        let mut packed = vec![0u8; out_dim * in_dim / 2];
        let scales = lcg_vec(seed, out_dim * ng, 0.05)
            .into_iter()
            .map(|v| v.abs() + 0.01)
            .collect::<Vec<_>>();
        let qbiases = lcg_vec(seed, out_dim * ng, 0.2);
        for b in &mut packed {
            *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            *b = (*seed >> 56) as u8;
        }
        let bias = with_bias.then(|| lcg_vec(seed, out_dim, 0.3));
        let mut dense = vec![0.0f32; out_dim * in_dim];
        for r in 0..out_dim {
            for g in 0..ng {
                let s = scales[r * ng + g];
                let qb = qbiases[r * ng + g];
                for j in 0..32 {
                    let byte = packed[r * (in_dim / 2) + g * 32 + j];
                    dense[r * in_dim + g * 64 + 2 * j] = (byte & 0x0F) as f32 * s + qb;
                    dense[r * in_dim + g * 64 + 2 * j + 1] = (byte >> 4) as f32 * s + qb;
                }
            }
        }
        let ql = QLinear {
            in_dim,
            out_dim,
            weights: LinearWeights::Q4 {
                packed,
                scales,
                qbiases,
                group_size: 64,
            },
            bias,
        };
        (ql, dense)
    }

    fn ref_matmul(
        x: &[f32],
        w: &[f32],
        bias: Option<&[f32]>,
        t: usize,
        in_dim: usize,
        out_dim: usize,
    ) -> Vec<f32> {
        let mut out = vec![0.0f32; t * out_dim];
        for ti in 0..t {
            for r in 0..out_dim {
                let mut acc = bias.map_or(0.0, |b| b[r]);
                for k in 0..in_dim {
                    acc += x[ti * in_dim + k] * w[r * in_dim + k];
                }
                out[ti * out_dim + r] = acc;
            }
        }
        out
    }

    #[test]
    fn linear_matvec_and_matmul_rows_match_reference() {
        let mut seed = 0x1234_5678_9abc_def0u64;
        let in_dim = 128;
        let out_dim = 70; // non-multiple of 4 and 64 to exercise tails

        // F32
        let w_f32 = lcg_vec(&mut seed, out_dim * in_dim, 0.5);
        let b_f32 = lcg_vec(&mut seed, out_dim, 0.2);
        let lin_f32 = QLinear::from_dense(in_dim, out_dim, w_f32.clone(), Some(b_f32.clone()));

        // Q8_64
        let lin_q8 = QLinear::from_dense_as_q8(in_dim, out_dim, &w_f32, Some(b_f32));
        let mut w_q8_ref = vec![0.0f32; out_dim * in_dim];
        if let LinearWeights::Q8 {
            packed,
            scales,
            qbiases,
            ..
        } = &lin_q8.weights
        {
            let ng = in_dim / 64;
            for r in 0..out_dim {
                for g in 0..ng {
                    for k in 0..64 {
                        w_q8_ref[r * in_dim + g * 64 + k] = packed[r * in_dim + g * 64 + k] as f32
                            * scales[r * ng + g]
                            + qbiases[r * ng + g];
                    }
                }
            }
        }

        // Q4_64
        let (lin_q4, w_q4_ref) = make_q4_linear(&mut seed, in_dim, out_dim, true);

        for &t in &[1usize, 3, 8, 17] {
            let x = lcg_vec(&mut seed, t * in_dim, 1.0);
            for (name, lin, w_ref, bias) in [
                ("f32", &lin_f32, &w_f32, lin_f32.bias.as_deref()),
                ("q8", &lin_q8, &w_q8_ref, lin_q8.bias.as_deref()),
                ("q4", &lin_q4, &w_q4_ref, lin_q4.bias.as_deref()),
            ] {
                let expected = ref_matmul(&x, w_ref, bias, t, in_dim, out_dim);
                let mut got = vec![0.0f32; t * out_dim];
                lin.matmul_rows(&x, t, &mut got);
                let max_err = got
                    .iter()
                    .zip(&expected)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0f32, f32::max);
                let is_i8_q8 = name == "q8" && (t <= 7 || cfg!(target_arch = "x86_64"));
                let tol = if is_i8_q8 { 0.05 } else { 1e-4 };
                assert!(max_err < tol, "{name} t={t} max_err={max_err} (tol={tol})");
                if is_i8_q8 {
                    let dot: f32 = got.iter().zip(&expected).map(|(a, b)| a * b).sum();
                    let ngot: f32 = got.iter().map(|a| a * a).sum::<f32>().sqrt();
                    let nexp: f32 = expected.iter().map(|b| b * b).sum::<f32>().sqrt();
                    let cos = dot / (ngot * nexp).max(1e-8);
                    assert!(cos > 0.9995, "q8 t={t} cos={cos}");
                }
            }
        }

        // Verify matmul_rows_range matches slice of full matmul_rows
        let t_rng = 12;
        let x_rng = lcg_vec(&mut seed, t_rng * in_dim, 1.0);
        let mut full = vec![0.0f32; t_rng * out_dim];
        lin_q8.matmul_rows(&x_rng, t_rng, &mut full);
        let (rs, rc) = (17, 35);
        let mut sub = vec![0.0f32; t_rng * rc];
        lin_q8.matmul_rows_range(&x_rng, t_rng, rs, rc, &mut sub);
        for ti in 0..t_rng {
            for c in 0..rc {
                assert!((sub[ti * rc + c] - full[ti * out_dim + rs + c]).abs() < 1e-4);
            }
        }

        // Verify sgemm_nt & sgemm_nn
        let (m, n, k) = (13, 19, 64);
        let a = lcg_vec(&mut seed, m * k, 0.5);
        let b_nt = lcg_vec(&mut seed, n * k, 0.5);
        let mut c_nt = vec![0.0f32; m * n];
        sgemm_nt(m, n, k, 0.125, &a, &b_nt, &mut c_nt);
        for i in 0..m {
            for j in 0..n {
                let mut ref_v = 0.0f32;
                for p in 0..k {
                    ref_v += a[i * k + p] * b_nt[j * k + p];
                }
                assert!((c_nt[i * n + j] - ref_v * 0.125).abs() < 1e-4);
            }
        }
        let b_nn = lcg_vec(&mut seed, k * n, 0.5);
        let mut c_nn = vec![0.0f32; m * n];
        sgemm_nn(m, n, k, &a, &b_nn, &mut c_nn);
        for i in 0..m {
            for j in 0..n {
                let mut ref_v = 0.0f32;
                for p in 0..k {
                    ref_v += a[i * k + p] * b_nn[p * n + j];
                }
                assert!((c_nn[i * n + j] - ref_v).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn simd_elementwise_ops_match_scalar() {
        let mut seed = 0xdead_beef_cafe_0001u64;
        let n = 139; // exercises 16, 8, 4, and scalar tails
        let x = lcg_vec(&mut seed, n, 4.0);
        let y = lcg_vec(&mut seed, n, 2.0);
        let w = lcg_vec(&mut seed, n, 1.5);
        let b = lcg_vec(&mut seed, n, 0.5);

        let mut dst = y.clone();
        axpy_f32(&mut dst, &x, 0.37);
        for i in 0..n {
            assert!((dst[i] - (y[i] + 0.37 * x[i])).abs() < 1e-5);
        }

        let mut dst = y.clone();
        fma_slice_f32(&mut dst, &x, &w);
        for i in 0..n {
            assert!((dst[i] - (y[i] + x[i] * w[i])).abs() < 1e-5);
        }

        let mut dst = y.clone();
        fma_residual_inplace(&mut dst, &x, &w);
        for i in 0..n {
            assert!((dst[i] - (x[i] + y[i] * w[i])).abs() < 1e-5);
        }

        let mut out_rms = vec![0.0f32; n];
        rms_norm(&x, &w, 1e-6, &mut out_rms);
        let inv = 1.0 / (x.iter().map(|v| v * v).sum::<f32>() / n as f32 + 1e-6).sqrt();
        for i in 0..n {
            assert!((out_rms[i] - x[i] * inv * w[i]).abs() < 1e-5);
        }

        let mut out_ln = vec![0.0f32; n];
        layer_norm(&x, &w, &b, 1e-6, &mut out_ln);
        let mean = x.iter().sum::<f32>() / n as f32;
        let inv_std =
            1.0 / (x.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / n as f32 + 1e-6).sqrt();
        for i in 0..n {
            assert!((out_ln[i] - ((x[i] - mean) * inv_std * w[i] + b[i])).abs() < 1e-5);
        }

        let mut g = x.clone();
        gelu_slice_inplace(&mut g);
        for i in 0..n {
            assert!(
                (g[i] - gelu_exact(x[i])).abs() < 1e-5,
                "gelu i={i}: {} vs {}",
                g[i],
                gelu_exact(x[i])
            );
        }

        let mut s = x.clone();
        silu_inplace(&mut s);
        for i in 0..n {
            assert!((s[i] - silu(x[i])).abs() < 1e-5);
        }

        let mut sm = vec![0.0f32; n];
        silu_mul_slice(&x, &y, &mut sm);
        for i in 0..n {
            assert!((sm[i] - silu(x[i]) * y[i]).abs() < 1e-5);
        }

        let mut sig = y.clone();
        sigmoid_mul_inplace(&mut sig, &x);
        for i in 0..n {
            assert!((sig[i] - y[i] * sigmoid(x[i])).abs() < 1e-5);
        }

        let mut add = y.clone();
        add_slice_inplace(&mut add, &x);
        for i in 0..n {
            assert!((add[i] - (y[i] + x[i])).abs() < 1e-5);
        }

        let lm = lcg_vec(&mut seed, n, 8.0);
        let ph = lcg_vec(&mut seed, n, 20.0);
        let mut polar = vec![0.0f32; 2 * n];
        vocos_polar_to_complex(&lm, &ph, -10.0, 5.0, &mut polar);
        for i in 0..n {
            let mag = lm[i].clamp(-10.0, 5.0).exp();
            let (s, c) = ph[i].sin_cos();
            let ere = mag * c;
            let eim = mag * s;
            let scale = mag.max(1.0);
            assert!(
                (polar[2 * i] - ere).abs() < 2e-5 * scale,
                "polar re i={i}: {} vs {} (ph={})",
                polar[2 * i],
                ere,
                ph[i]
            );
            assert!(
                (polar[2 * i + 1] - eim).abs() < 2e-5 * scale,
                "polar im i={i}: {} vs {} (ph={})",
                polar[2 * i + 1],
                eim,
                ph[i]
            );
        }

        // RoPE precomputed
        let mut rope_v = lcg_vec(&mut seed, 64, 2.0);
        let rope_ref = rope_v.clone();
        let inv_freq: Vec<f32> = (0..32)
            .map(|k| 10000.0f32.powf(-(2 * k) as f32 / 64.0))
            .collect();
        let mut cos = vec![0.0f32; 32];
        let mut sin = vec![0.0f32; 32];
        precompute_rope(17, &inv_freq, &mut cos, &mut sin);
        apply_partial_rope_precomputed(&mut rope_v, &cos, &sin);
        for k in 0..32 {
            let e0 = rope_ref[2 * k] * cos[k] - rope_ref[2 * k + 1] * sin[k];
            let e1 = rope_ref[2 * k] * sin[k] + rope_ref[2 * k + 1] * cos[k];
            assert!((rope_v[2 * k] - e0).abs() < 1e-5);
            assert!((rope_v[2 * k + 1] - e1).abs() < 1e-5);
        }

        // SIMD softmax
        let mut sm_v = lcg_vec(&mut seed, 139, 5.0);
        let sm_in = sm_v.clone();
        softmax_inplace(&mut sm_v);
        let max_v = sm_in.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let exps: Vec<f32> = sm_in.iter().map(|&v| (v - max_v).exp()).collect();
        let sum: f32 = exps.iter().sum();
        for i in 0..139 {
            assert!((sm_v[i] - exps[i] / sum).abs() < 1e-6);
        }
    }
}
