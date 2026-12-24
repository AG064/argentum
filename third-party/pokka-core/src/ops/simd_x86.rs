//! x86_64 AVX2 / FMA / AVX-512 VNNI SIMD kernels for `ops`.

use super::{gelu_exact, sigmoid, silu};

#[inline]
pub(super) fn has_avx2() -> bool {
    is_x86_feature_detected!("avx2")
}

#[inline]
pub(super) fn has_avx2_fma() -> bool {
    is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma")
}

#[inline]
pub(super) fn has_avx512_vnni() -> bool {
    is_x86_feature_detected!("avx512f")
        && is_x86_feature_detected!("avx512bw")
        && is_x86_feature_detected!("avx512vl")
        && is_x86_feature_detected!("avx512vnni")
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn hsum256_ps(acc: std::arch::x86_64::__m256) -> f32 {
    use std::arch::x86_64::*;
    let hi = _mm256_extractf128_ps(acc, 1);
    let lo = _mm256_castps256_ps128(acc);
    let s128 = _mm_add_ps(lo, hi);
    let shuf = _mm_movehdup_ps(s128);
    let sums = _mm_add_ps(s128, shuf);
    let shuf2 = _mm_movehl_ps(sums, sums);
    _mm_cvtss_f32(_mm_add_ss(sums, shuf2))
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn dot_f32_avx2(a: &[f32], b: &[f32]) -> f32 {
    use std::arch::x86_64::*;
    let n = a.len();
    let pa = a.as_ptr();
    let pb = b.as_ptr();
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut i = 0;
    while i + 16 <= n {
        acc0 = _mm256_fmadd_ps(_mm256_loadu_ps(pa.add(i)), _mm256_loadu_ps(pb.add(i)), acc0);
        acc1 = _mm256_fmadd_ps(
            _mm256_loadu_ps(pa.add(i + 8)),
            _mm256_loadu_ps(pb.add(i + 8)),
            acc1,
        );
        i += 16;
    }
    let mut sum = hsum256_ps(_mm256_add_ps(acc0, acc1));
    while i < n {
        sum += *pa.add(i) * *pb.add(i);
        i += 1;
    }
    sum
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn dot_q4_64_avx2(
    x: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
) -> f32 {
    use std::arch::x86_64::*;
    let ng = scales.len();
    let px = x.as_ptr();
    let pp = packed.as_ptr();
    let mask_lo = _mm_set1_epi8(0x0F);
    let mut total = 0.0f32;

    for g in 0..ng {
        let mut acc = _mm256_setzero_ps();
        let gpx = px.add(g * 64);
        let gpp = pp.add(g * 32);
        // 8 iterations of 4 bytes = 8 nibbles -> 8 floats
        for c in 0..8 {
            let raw = std::ptr::read_unaligned(gpp.add(c * 4) as *const u32);
            let v = _mm_cvtsi32_si128(raw as i32);
            let lo = _mm_and_si128(v, mask_lo);
            let hi = _mm_and_si128(_mm_srli_epi16(v, 4), mask_lo);
            let interleaved = _mm_unpacklo_epi8(lo, hi); // 8 bytes in exact [q0..q7] order
            let q32 = _mm256_cvtepu8_epi32(interleaved);
            let qf = _mm256_cvtepi32_ps(q32);
            let xf = _mm256_loadu_ps(gpx.add(c * 8));
            acc = _mm256_fmadd_ps(qf, xf, acc);
        }
        let gdot = hsum256_ps(acc);
        total +=
            *scales.get_unchecked(g) * gdot + *qbiases.get_unchecked(g) * *x_gsums.get_unchecked(g);
    }
    total
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn dot_q8_64_avx2(
    x: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
) -> f32 {
    use std::arch::x86_64::*;
    let ng = scales.len();
    let px = x.as_ptr();
    let pp = packed.as_ptr();
    let mut total = 0.0f32;
    for g in 0..ng {
        let mut acc0 = _mm256_setzero_ps();
        let mut acc1 = _mm256_setzero_ps();
        let gpx = px.add(g * 64);
        let gpp = pp.add(g * 64);
        for c in 0..4 {
            let b0 = _mm_loadl_epi64(gpp.add(c * 16) as *const __m128i);
            let b1 = _mm_loadl_epi64(gpp.add(c * 16 + 8) as *const __m128i);
            let f0 = _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(b0));
            let f1 = _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(b1));
            acc0 = _mm256_fmadd_ps(f0, _mm256_loadu_ps(gpx.add(c * 16)), acc0);
            acc1 = _mm256_fmadd_ps(f1, _mm256_loadu_ps(gpx.add(c * 16 + 8)), acc1);
        }
        let acc = _mm256_add_ps(acc0, acc1);
        let gdot = hsum256_ps(acc);
        total +=
            *scales.get_unchecked(g) * gdot + *qbiases.get_unchecked(g) * *x_gsums.get_unchecked(g);
    }
    total
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn dot4_f32_avx2(
    x: &[f32],
    w0: &[f32],
    w1: &[f32],
    w2: &[f32],
    w3: &[f32],
) -> [f32; 4] {
    use std::arch::x86_64::*;
    let n = x.len();
    let px = x.as_ptr();
    let p0 = w0.as_ptr();
    let p1 = w1.as_ptr();
    let p2 = w2.as_ptr();
    let p3 = w3.as_ptr();
    let mut a0 = _mm256_setzero_ps();
    let mut a1 = _mm256_setzero_ps();
    let mut a2 = _mm256_setzero_ps();
    let mut a3 = _mm256_setzero_ps();
    let mut b0 = _mm256_setzero_ps();
    let mut b1 = _mm256_setzero_ps();
    let mut b2 = _mm256_setzero_ps();
    let mut b3 = _mm256_setzero_ps();
    let mut i = 0;
    while i + 16 <= n {
        let xv0 = _mm256_loadu_ps(px.add(i));
        let xv1 = _mm256_loadu_ps(px.add(i + 8));
        a0 = _mm256_fmadd_ps(xv0, _mm256_loadu_ps(p0.add(i)), a0);
        b0 = _mm256_fmadd_ps(xv1, _mm256_loadu_ps(p0.add(i + 8)), b0);
        a1 = _mm256_fmadd_ps(xv0, _mm256_loadu_ps(p1.add(i)), a1);
        b1 = _mm256_fmadd_ps(xv1, _mm256_loadu_ps(p1.add(i + 8)), b1);
        a2 = _mm256_fmadd_ps(xv0, _mm256_loadu_ps(p2.add(i)), a2);
        b2 = _mm256_fmadd_ps(xv1, _mm256_loadu_ps(p2.add(i + 8)), b2);
        a3 = _mm256_fmadd_ps(xv0, _mm256_loadu_ps(p3.add(i)), a3);
        b3 = _mm256_fmadd_ps(xv1, _mm256_loadu_ps(p3.add(i + 8)), b3);
        i += 16;
    }
    while i + 8 <= n {
        let xv = _mm256_loadu_ps(px.add(i));
        a0 = _mm256_fmadd_ps(xv, _mm256_loadu_ps(p0.add(i)), a0);
        a1 = _mm256_fmadd_ps(xv, _mm256_loadu_ps(p1.add(i)), a1);
        a2 = _mm256_fmadd_ps(xv, _mm256_loadu_ps(p2.add(i)), a2);
        a3 = _mm256_fmadd_ps(xv, _mm256_loadu_ps(p3.add(i)), a3);
        i += 8;
    }
    let mut s0 = hsum256_ps(_mm256_add_ps(a0, b0));
    let mut s1 = hsum256_ps(_mm256_add_ps(a1, b1));
    let mut s2 = hsum256_ps(_mm256_add_ps(a2, b2));
    let mut s3 = hsum256_ps(_mm256_add_ps(a3, b3));
    while i < n {
        let xv = *px.add(i);
        s0 += xv * *p0.add(i);
        s1 += xv * *p1.add(i);
        s2 += xv * *p2.add(i);
        s3 += xv * *p3.add(i);
        i += 1;
    }
    [s0, s1, s2, s3]
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn compute_group_sums_64_avx2(x: &[f32], out: &mut [f32]) {
    use std::arch::x86_64::*;
    let px = x.as_ptr();
    for (g, dst) in out.iter_mut().enumerate() {
        let b = px.add(g * 64);
        let mut a0 = _mm256_loadu_ps(b);
        let mut a1 = _mm256_loadu_ps(b.add(8));
        for c in 1..4 {
            let p = b.add(c * 16);
            a0 = _mm256_add_ps(a0, _mm256_loadu_ps(p));
            a1 = _mm256_add_ps(a1, _mm256_loadu_ps(p.add(8)));
        }
        let s = _mm256_add_ps(a0, a1);
        let hi = _mm256_extractf128_ps(s, 1);
        let lo = _mm256_castps256_ps128(s);
        let s128 = _mm_add_ps(lo, hi);
        let shuf = _mm_movehdup_ps(s128);
        let sums = _mm_add_ps(s128, shuf);
        let shuf2 = _mm_movehl_ps(sums, sums);
        *dst = _mm_cvtss_f32(_mm_add_ss(sums, shuf2));
    }
}

#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn matvec_q4_64_avx2_range(
    x: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
    bias: Option<&[f32]>,
    row_bytes: usize,
    ng: usize,
    r0: usize,
    out: &mut [f32],
) {
    use std::arch::x86_64::*;
    let n = out.len();
    let mut j = 0;
    let mask_lo = _mm_set1_epi8(0x0F);
    let px = x.as_ptr();
    let pp_base = packed.as_ptr();
    let ps_base = scales.as_ptr();
    let pb_base = qbiases.as_ptr();

    while j + 4 <= n {
        let r = r0 + j;
        let p0 = pp_base.add(r * row_bytes);
        let p1 = pp_base.add((r + 1) * row_bytes);
        let p2 = pp_base.add((r + 2) * row_bytes);
        let p3 = pp_base.add((r + 3) * row_bytes);
        let s0 = ps_base.add(r * ng);
        let s1 = ps_base.add((r + 1) * ng);
        let s2 = ps_base.add((r + 2) * ng);
        let s3 = ps_base.add((r + 3) * ng);
        let b0 = pb_base.add(r * ng);
        let b1 = pb_base.add((r + 1) * ng);
        let b2 = pb_base.add((r + 2) * ng);
        let b3 = pb_base.add((r + 3) * ng);

        let mut tot0 = 0.0f32;
        let mut tot1 = 0.0f32;
        let mut tot2 = 0.0f32;
        let mut tot3 = 0.0f32;

        for g in 0..ng {
            let mut a0 = _mm256_setzero_ps();
            let mut a1 = _mm256_setzero_ps();
            let mut a2 = _mm256_setzero_ps();
            let mut a3 = _mm256_setzero_ps();

            for c in 0..8 {
                let xv = _mm256_loadu_ps(px.add(g * 64 + c * 8));
                let boff = g * 32 + c * 4;

                macro_rules! accum_q4_avx2 {
                    ($ptr:expr, $acc:ident) => {{
                        let raw = std::ptr::read_unaligned($ptr.add(boff) as *const u32);
                        let v = _mm_cvtsi32_si128(raw as i32);
                        let lo = _mm_and_si128(v, mask_lo);
                        let hi = _mm_and_si128(_mm_srli_epi16(v, 4), mask_lo);
                        let qf =
                            _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(_mm_unpacklo_epi8(lo, hi)));
                        $acc = _mm256_fmadd_ps(qf, xv, $acc);
                    }};
                }
                accum_q4_avx2!(p0, a0);
                accum_q4_avx2!(p1, a1);
                accum_q4_avx2!(p2, a2);
                accum_q4_avx2!(p3, a3);
            }

            let xs = *x_gsums.get_unchecked(g);
            tot0 += *s0.add(g) * hsum256_ps(a0) + *b0.add(g) * xs;
            tot1 += *s1.add(g) * hsum256_ps(a1) + *b1.add(g) * xs;
            tot2 += *s2.add(g) * hsum256_ps(a2) + *b2.add(g) * xs;
            tot3 += *s3.add(g) * hsum256_ps(a3) + *b3.add(g) * xs;
        }

        if let Some(b) = bias {
            tot0 += *b.get_unchecked(r);
            tot1 += *b.get_unchecked(r + 1);
            tot2 += *b.get_unchecked(r + 2);
            tot3 += *b.get_unchecked(r + 3);
        }
        out[j] = tot0;
        out[j + 1] = tot1;
        out[j + 2] = tot2;
        out[j + 3] = tot3;
        j += 4;
    }

    while j < n {
        let r = r0 + j;
        let pr = &packed[r * row_bytes..(r + 1) * row_bytes];
        let sr = &scales[r * ng..(r + 1) * ng];
        let br = &qbiases[r * ng..(r + 1) * ng];
        let mut acc = dot_q4_64_avx2(x, x_gsums, pr, sr, br);
        if let Some(b) = bias {
            acc += *b.get_unchecked(r);
        }
        out[j] = acc;
        j += 1;
    }
}

#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn matvec_q8_64_avx2_range(
    x: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
    bias: Option<&[f32]>,
    row_bytes: usize,
    ng: usize,
    r0: usize,
    out: &mut [f32],
) {
    use std::arch::x86_64::*;
    let n = out.len();
    let mut j = 0;
    let px = x.as_ptr();
    let pp_base = packed.as_ptr();
    let ps_base = scales.as_ptr();
    let pb_base = qbiases.as_ptr();

    while j + 4 <= n {
        let r = r0 + j;
        let p0 = pp_base.add(r * row_bytes);
        let p1 = pp_base.add((r + 1) * row_bytes);
        let p2 = pp_base.add((r + 2) * row_bytes);
        let p3 = pp_base.add((r + 3) * row_bytes);
        let s0 = ps_base.add(r * ng);
        let s1 = ps_base.add((r + 1) * ng);
        let s2 = ps_base.add((r + 2) * ng);
        let s3 = ps_base.add((r + 3) * ng);
        let b0 = pb_base.add(r * ng);
        let b1 = pb_base.add((r + 1) * ng);
        let b2 = pb_base.add((r + 2) * ng);
        let b3 = pb_base.add((r + 3) * ng);

        let mut tot0 = 0.0f32;
        let mut tot1 = 0.0f32;
        let mut tot2 = 0.0f32;
        let mut tot3 = 0.0f32;

        for g in 0..ng {
            let mut a0_0 = _mm256_setzero_ps();
            let mut a0_1 = _mm256_setzero_ps();
            let mut a1_0 = _mm256_setzero_ps();
            let mut a1_1 = _mm256_setzero_ps();
            let mut a2_0 = _mm256_setzero_ps();
            let mut a2_1 = _mm256_setzero_ps();
            let mut a3_0 = _mm256_setzero_ps();
            let mut a3_1 = _mm256_setzero_ps();

            for c in 0..4 {
                let off = g * 64 + c * 16;
                let xv0 = _mm256_loadu_ps(px.add(off));
                let xv1 = _mm256_loadu_ps(px.add(off + 8));

                macro_rules! accum_q8_avx2 {
                    ($ptr:expr, $ac0:ident, $ac1:ident) => {{
                        let b0 = _mm_loadl_epi64($ptr.add(off) as *const __m128i);
                        let b1 = _mm_loadl_epi64($ptr.add(off + 8) as *const __m128i);
                        let f0 = _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(b0));
                        let f1 = _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(b1));
                        $ac0 = _mm256_fmadd_ps(f0, xv0, $ac0);
                        $ac1 = _mm256_fmadd_ps(f1, xv1, $ac1);
                    }};
                }
                accum_q8_avx2!(p0, a0_0, a0_1);
                accum_q8_avx2!(p1, a1_0, a1_1);
                accum_q8_avx2!(p2, a2_0, a2_1);
                accum_q8_avx2!(p3, a3_0, a3_1);
            }

            let xs = *x_gsums.get_unchecked(g);
            tot0 += *s0.add(g) * hsum256_ps(_mm256_add_ps(a0_0, a0_1)) + *b0.add(g) * xs;
            tot1 += *s1.add(g) * hsum256_ps(_mm256_add_ps(a1_0, a1_1)) + *b1.add(g) * xs;
            tot2 += *s2.add(g) * hsum256_ps(_mm256_add_ps(a2_0, a2_1)) + *b2.add(g) * xs;
            tot3 += *s3.add(g) * hsum256_ps(_mm256_add_ps(a3_0, a3_1)) + *b3.add(g) * xs;
        }

        if let Some(b) = bias {
            tot0 += *b.get_unchecked(r);
            tot1 += *b.get_unchecked(r + 1);
            tot2 += *b.get_unchecked(r + 2);
            tot3 += *b.get_unchecked(r + 3);
        }
        out[j] = tot0;
        out[j + 1] = tot1;
        out[j + 2] = tot2;
        out[j + 3] = tot3;
        j += 4;
    }

    while j < n {
        let r = r0 + j;
        let pr = &packed[r * row_bytes..(r + 1) * row_bytes];
        let sr = &scales[r * ng..(r + 1) * ng];
        let br = &qbiases[r * ng..(r + 1) * ng];
        let mut acc = dot_q8_64_avx2(x, x_gsums, pr, sr, br);
        if let Some(b) = bias {
            acc += *b.get_unchecked(r);
        }
        out[j] = acc;
        j += 1;
    }
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn quantize_x_q8_64_avx2(
    x: &[f32],
    xq: &mut [i8],
    x_scales: &mut [f32],
    x_gsums: &mut [f32],
) {
    quantize_x_q8_64_avx2_raw(
        x,
        xq.as_mut_ptr(),
        x_scales.as_mut_ptr(),
        x_gsums.as_mut_ptr(),
        x_scales.len(),
    );
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn quantize_x_q8_64_avx2_raw(
    x: &[f32],
    pq: *mut i8,
    x_scales: *mut f32,
    x_gsums: *mut f32,
    ng: usize,
) {
    use std::arch::x86_64::*;
    let px = x.as_ptr();
    let sign_mask = _mm256_set1_ps(-0.0);
    let vmin = _mm_set1_epi16(-127);
    let vmax = _mm_set1_epi16(127);
    for g in 0..ng {
        let base = px.add(g * 64);
        let mut s0 = _mm256_setzero_ps();
        let mut s1 = _mm256_setzero_ps();
        let mut m0 = _mm256_setzero_ps();
        let mut m1 = _mm256_setzero_ps();
        for c in 0..4 {
            let v0 = _mm256_loadu_ps(base.add(c * 16));
            let v1 = _mm256_loadu_ps(base.add(c * 16 + 8));
            s0 = _mm256_add_ps(s0, v0);
            s1 = _mm256_add_ps(s1, v1);
            m0 = _mm256_max_ps(m0, _mm256_andnot_ps(sign_mask, v0));
            m1 = _mm256_max_ps(m1, _mm256_andnot_ps(sign_mask, v1));
        }
        let s = _mm256_add_ps(s0, s1);
        let hi = _mm256_extractf128_ps(s, 1);
        let lo = _mm256_castps256_ps128(s);
        let s128 = _mm_add_ps(lo, hi);
        let shuf = _mm_movehdup_ps(s128);
        let sums = _mm_add_ps(s128, shuf);
        let shuf2 = _mm_movehl_ps(sums, sums);
        *x_gsums.add(g) = _mm_cvtss_f32(_mm_add_ss(sums, shuf2));

        let m = _mm256_max_ps(m0, m1);
        let m128 = _mm_max_ps(_mm256_castps256_ps128(m), _mm256_extractf128_ps(m, 1));
        let m64 = _mm_max_ps(m128, _mm_movehl_ps(m128, m128));
        let m32 = _mm_max_ss(m64, _mm_movehdup_ps(m64));
        let amax = _mm_cvtss_f32(m32);

        let dst = pq.add(g * 64);
        if amax > 0.0 {
            *x_scales.add(g) = amax / 127.0;
            let vinv = _mm_set1_ps(127.0 / amax);
            for c in 0..4 {
                let b = base.add(c * 16);
                let q0 = _mm_cvtps_epi32(_mm_mul_ps(_mm_loadu_ps(b), vinv));
                let q1 = _mm_cvtps_epi32(_mm_mul_ps(_mm_loadu_ps(b.add(4)), vinv));
                let q2 = _mm_cvtps_epi32(_mm_mul_ps(_mm_loadu_ps(b.add(8)), vinv));
                let q3 = _mm_cvtps_epi32(_mm_mul_ps(_mm_loadu_ps(b.add(12)), vinv));
                let s16_lo = _mm_min_epi16(_mm_max_epi16(_mm_packs_epi32(q0, q1), vmin), vmax);
                let s16_hi = _mm_min_epi16(_mm_max_epi16(_mm_packs_epi32(q2, q3), vmin), vmax);
                let s8 = _mm_packs_epi16(s16_lo, s16_hi);
                _mm_storeu_si128(dst.add(c * 16) as *mut __m128i, s8);
            }
        } else {
            *x_scales.add(g) = 0.0;
            let z = _mm256_setzero_si256();
            _mm256_storeu_si256(dst as *mut __m256i, z);
            _mm256_storeu_si256(dst.add(32) as *mut __m256i, z);
        }
    }
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn hsum256_epi32(v: std::arch::x86_64::__m256i) -> i32 {
    use std::arch::x86_64::*;
    let lo = _mm256_castsi256_si128(v);
    let hi = _mm256_extracti128_si256(v, 1);
    let s128 = _mm_add_epi32(lo, hi);
    let s64 = _mm_add_epi32(s128, _mm_shuffle_epi32(s128, 0x4E));
    let s32 = _mm_add_epi32(s64, _mm_shuffle_epi32(s64, 0xB1));
    _mm_cvtsi128_si32(s32)
}

#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn matvec_q8_64_avx2_i8_range(
    xq: &[i8],
    x_scales: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
    bias: Option<&[f32]>,
    row_bytes: usize,
    ng: usize,
    r0: usize,
    out: &mut [f32],
) {
    use std::arch::x86_64::*;
    let n = out.len();
    let mut j = 0;
    let flip = _mm256_set1_epi8(-128i8);
    let ones = _mm256_set1_epi16(1);
    let px = xq.as_ptr();
    let pp_base = packed.as_ptr();
    let ps_base = scales.as_ptr();
    let pb_base = qbiases.as_ptr();

    while j + 4 <= n {
        let r = r0 + j;
        let p0 = pp_base.add(r * row_bytes);
        let p1 = pp_base.add((r + 1) * row_bytes);
        let p2 = pp_base.add((r + 2) * row_bytes);
        let p3 = pp_base.add((r + 3) * row_bytes);
        let s0 = ps_base.add(r * ng);
        let s1 = ps_base.add((r + 1) * ng);
        let s2 = ps_base.add((r + 2) * ng);
        let s3 = ps_base.add((r + 3) * ng);
        let b0 = pb_base.add(r * ng);
        let b1 = pb_base.add((r + 1) * ng);
        let b2 = pb_base.add((r + 2) * ng);
        let b3 = pb_base.add((r + 3) * ng);

        let mut tot0 = 0.0f32;
        let mut tot1 = 0.0f32;
        let mut tot2 = 0.0f32;
        let mut tot3 = 0.0f32;

        for g in 0..ng {
            let off = g * 64;
            let xv0 = _mm256_loadu_si256(px.add(off) as *const __m256i);
            let xv1 = _mm256_loadu_si256(px.add(off + 32) as *const __m256i);

            macro_rules! dot_row_avx2_i8 {
                ($ptr:expr) => {{
                    let qs0 =
                        _mm256_xor_si256(_mm256_loadu_si256($ptr.add(off) as *const __m256i), flip);
                    let qs1 = _mm256_xor_si256(
                        _mm256_loadu_si256($ptr.add(off + 32) as *const __m256i),
                        flip,
                    );
                    let p0_16 =
                        _mm256_maddubs_epi16(_mm256_abs_epi8(qs0), _mm256_sign_epi8(xv0, qs0));
                    let p1_16 =
                        _mm256_maddubs_epi16(_mm256_abs_epi8(qs1), _mm256_sign_epi8(xv1, qs1));
                    let sum32 = _mm256_add_epi32(
                        _mm256_madd_epi16(p0_16, ones),
                        _mm256_madd_epi16(p1_16, ones),
                    );
                    hsum256_epi32(sum32) as f32
                }};
            }

            let d0 = dot_row_avx2_i8!(p0);
            let d1 = dot_row_avx2_i8!(p1);
            let d2 = dot_row_avx2_i8!(p2);
            let d3 = dot_row_avx2_i8!(p3);

            let xs = *x_gsums.get_unchecked(g);
            let sx = *x_scales.get_unchecked(g);
            let xs128 = 128.0 * xs;
            tot0 += *s0.add(g) * (sx * d0 + xs128) + *b0.add(g) * xs;
            tot1 += *s1.add(g) * (sx * d1 + xs128) + *b1.add(g) * xs;
            tot2 += *s2.add(g) * (sx * d2 + xs128) + *b2.add(g) * xs;
            tot3 += *s3.add(g) * (sx * d3 + xs128) + *b3.add(g) * xs;
        }

        if let Some(b) = bias {
            tot0 += *b.get_unchecked(r);
            tot1 += *b.get_unchecked(r + 1);
            tot2 += *b.get_unchecked(r + 2);
            tot3 += *b.get_unchecked(r + 3);
        }
        out[j] = tot0;
        out[j + 1] = tot1;
        out[j + 2] = tot2;
        out[j + 3] = tot3;
        j += 4;
    }

    while j < n {
        let r = r0 + j;
        let p = pp_base.add(r * row_bytes);
        let s = ps_base.add(r * ng);
        let b = pb_base.add(r * ng);
        let mut tot = 0.0f32;
        for g in 0..ng {
            let off = g * 64;
            let xv0 = _mm256_loadu_si256(px.add(off) as *const __m256i);
            let xv1 = _mm256_loadu_si256(px.add(off + 32) as *const __m256i);
            let qs0 = _mm256_xor_si256(_mm256_loadu_si256(p.add(off) as *const __m256i), flip);
            let qs1 = _mm256_xor_si256(_mm256_loadu_si256(p.add(off + 32) as *const __m256i), flip);
            let p0_16 = _mm256_maddubs_epi16(_mm256_abs_epi8(qs0), _mm256_sign_epi8(xv0, qs0));
            let p1_16 = _mm256_maddubs_epi16(_mm256_abs_epi8(qs1), _mm256_sign_epi8(xv1, qs1));
            let d = hsum256_epi32(_mm256_add_epi32(
                _mm256_madd_epi16(p0_16, ones),
                _mm256_madd_epi16(p1_16, ones),
            )) as f32;
            let xs = *x_gsums.get_unchecked(g);
            let sx = *x_scales.get_unchecked(g);
            tot += *s.add(g) * (sx * d + 128.0 * xs) + *b.add(g) * xs;
        }
        if let Some(bv) = bias {
            tot += *bv.get_unchecked(r);
        }
        out[j] = tot;
        j += 1;
    }
}

#[target_feature(enable = "avx512f,avx512bw,avx512vl,avx512vnni")]
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn matvec_q8_64_avx512vnni_range(
    xq: &[i8],
    x_scales: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
    bias: Option<&[f32]>,
    row_bytes: usize,
    ng: usize,
    r0: usize,
    out: &mut [f32],
) {
    use std::arch::x86_64::*;
    let n = out.len();
    let mut j = 0;
    let zero = _mm512_setzero_si512();
    let px = xq.as_ptr();
    let pp_base = packed.as_ptr();
    let ps_base = scales.as_ptr();
    let pb_base = qbiases.as_ptr();

    while j + 4 <= n {
        let r = r0 + j;
        let p0 = pp_base.add(r * row_bytes);
        let p1 = pp_base.add((r + 1) * row_bytes);
        let p2 = pp_base.add((r + 2) * row_bytes);
        let p3 = pp_base.add((r + 3) * row_bytes);
        let s0 = ps_base.add(r * ng);
        let s1 = ps_base.add((r + 1) * ng);
        let s2 = ps_base.add((r + 2) * ng);
        let s3 = ps_base.add((r + 3) * ng);
        let b0 = pb_base.add(r * ng);
        let b1 = pb_base.add((r + 1) * ng);
        let b2 = pb_base.add((r + 2) * ng);
        let b3 = pb_base.add((r + 3) * ng);

        let mut tot0 = 0.0f32;
        let mut tot1 = 0.0f32;
        let mut tot2 = 0.0f32;
        let mut tot3 = 0.0f32;

        for g in 0..ng {
            let off = g * 64;
            let xv = _mm512_loadu_si512(px.add(off) as *const __m512i);
            let a0 =
                _mm512_dpbusd_epi32(zero, _mm512_loadu_si512(p0.add(off) as *const __m512i), xv);
            let a1 =
                _mm512_dpbusd_epi32(zero, _mm512_loadu_si512(p1.add(off) as *const __m512i), xv);
            let a2 =
                _mm512_dpbusd_epi32(zero, _mm512_loadu_si512(p2.add(off) as *const __m512i), xv);
            let a3 =
                _mm512_dpbusd_epi32(zero, _mm512_loadu_si512(p3.add(off) as *const __m512i), xv);

            let xs = *x_gsums.get_unchecked(g);
            let sx = *x_scales.get_unchecked(g);
            tot0 += *s0.add(g) * sx * (_mm512_reduce_add_epi32(a0) as f32) + *b0.add(g) * xs;
            tot1 += *s1.add(g) * sx * (_mm512_reduce_add_epi32(a1) as f32) + *b1.add(g) * xs;
            tot2 += *s2.add(g) * sx * (_mm512_reduce_add_epi32(a2) as f32) + *b2.add(g) * xs;
            tot3 += *s3.add(g) * sx * (_mm512_reduce_add_epi32(a3) as f32) + *b3.add(g) * xs;
        }

        if let Some(b) = bias {
            tot0 += *b.get_unchecked(r);
            tot1 += *b.get_unchecked(r + 1);
            tot2 += *b.get_unchecked(r + 2);
            tot3 += *b.get_unchecked(r + 3);
        }
        out[j] = tot0;
        out[j + 1] = tot1;
        out[j + 2] = tot2;
        out[j + 3] = tot3;
        j += 4;
    }

    while j < n {
        let r = r0 + j;
        let p = pp_base.add(r * row_bytes);
        let s = ps_base.add(r * ng);
        let b = pb_base.add(r * ng);
        let mut tot = 0.0f32;
        for g in 0..ng {
            let off = g * 64;
            let xv = _mm512_loadu_si512(px.add(off) as *const __m512i);
            let a = _mm512_dpbusd_epi32(zero, _mm512_loadu_si512(p.add(off) as *const __m512i), xv);
            let xs = *x_gsums.get_unchecked(g);
            let sx = *x_scales.get_unchecked(g);
            tot += *s.add(g) * sx * (_mm512_reduce_add_epi32(a) as f32) + *b.add(g) * xs;
        }
        if let Some(bv) = bias {
            tot += *bv.get_unchecked(r);
        }
        out[j] = tot;
        j += 1;
    }
}

#[target_feature(enable = "avx512f,avx512bw,avx512vl,avx512vnni")]
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn matmul_q8_64_avx512vnni_range(
    xq_all: &[i8],
    xs_all: &[f32],
    xg_all: &[f32],
    t: usize,
    in_dim: usize,
    ng: usize,
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
    bias: Option<&[f32]>,
    row_start: usize,
    r_start: usize,
    r_end: usize,
    out_ptr: *mut f32,
    out_dim: usize,
) {
    use std::arch::x86_64::*;
    let zero = _mm512_setzero_si512();
    let px = xq_all.as_ptr();
    let pp_base = packed.as_ptr();
    let ps_base = scales.as_ptr();
    let pb_base = qbiases.as_ptr();

    let mut r = r_start;
    while r + 4 <= r_end {
        let rr = row_start + r;
        let p0 = pp_base.add(rr * in_dim);
        let p1 = pp_base.add((rr + 1) * in_dim);
        let p2 = pp_base.add((rr + 2) * in_dim);
        let p3 = pp_base.add((rr + 3) * in_dim);
        let s0 = ps_base.add(rr * ng);
        let s1 = ps_base.add((rr + 1) * ng);
        let s2 = ps_base.add((rr + 2) * ng);
        let s3 = ps_base.add((rr + 3) * ng);
        let b0 = pb_base.add(rr * ng);
        let b1 = pb_base.add((rr + 1) * ng);
        let b2 = pb_base.add((rr + 2) * ng);
        let b3 = pb_base.add((rr + 3) * ng);
        let bv0 = bias.map_or(0.0, |bs| *bs.get_unchecked(r));
        let bv1 = bias.map_or(0.0, |bs| *bs.get_unchecked(r + 1));
        let bv2 = bias.map_or(0.0, |bs| *bs.get_unchecked(r + 2));
        let bv3 = bias.map_or(0.0, |bs| *bs.get_unchecked(r + 3));

        let mut ti = 0;
        while ti + 4 <= t {
            let mut tot = [[0.0f32; 4]; 4];
            for g in 0..ng {
                let off = g * 64;
                let w0 = _mm512_loadu_si512(p0.add(off) as *const __m512i);
                let w1 = _mm512_loadu_si512(p1.add(off) as *const __m512i);
                let w2 = _mm512_loadu_si512(p2.add(off) as *const __m512i);
                let w3 = _mm512_loadu_si512(p3.add(off) as *const __m512i);
                let sc0 = *s0.add(g);
                let sc1 = *s1.add(g);
                let sc2 = *s2.add(g);
                let sc3 = *s3.add(g);
                let qb0 = *b0.add(g);
                let qb1 = *b1.add(g);
                let qb2 = *b2.add(g);
                let qb3 = *b3.add(g);

                for (k, acc) in tot.iter_mut().enumerate() {
                    let xv = _mm512_loadu_si512(px.add((ti + k) * in_dim + off) as *const __m512i);
                    let a0 = _mm512_dpbusd_epi32(zero, w0, xv);
                    let a1 = _mm512_dpbusd_epi32(zero, w1, xv);
                    let a2 = _mm512_dpbusd_epi32(zero, w2, xv);
                    let a3 = _mm512_dpbusd_epi32(zero, w3, xv);
                    let xs = *xg_all.get_unchecked((ti + k) * ng + g);
                    let sx = *xs_all.get_unchecked((ti + k) * ng + g);
                    acc[0] += sc0 * sx * (_mm512_reduce_add_epi32(a0) as f32) + qb0 * xs;
                    acc[1] += sc1 * sx * (_mm512_reduce_add_epi32(a1) as f32) + qb1 * xs;
                    acc[2] += sc2 * sx * (_mm512_reduce_add_epi32(a2) as f32) + qb2 * xs;
                    acc[3] += sc3 * sx * (_mm512_reduce_add_epi32(a3) as f32) + qb3 * xs;
                }
            }
            for (k, acc) in tot.iter().enumerate() {
                let dst = out_ptr.add((ti + k) * out_dim + r);
                *dst = acc[0] + bv0;
                *dst.add(1) = acc[1] + bv1;
                *dst.add(2) = acc[2] + bv2;
                *dst.add(3) = acc[3] + bv3;
            }
            ti += 4;
        }
        while ti < t {
            let mut tot = [0.0f32; 4];
            for g in 0..ng {
                let off = g * 64;
                let xv = _mm512_loadu_si512(px.add(ti * in_dim + off) as *const __m512i);
                let a0 = _mm512_dpbusd_epi32(
                    zero,
                    _mm512_loadu_si512(p0.add(off) as *const __m512i),
                    xv,
                );
                let a1 = _mm512_dpbusd_epi32(
                    zero,
                    _mm512_loadu_si512(p1.add(off) as *const __m512i),
                    xv,
                );
                let a2 = _mm512_dpbusd_epi32(
                    zero,
                    _mm512_loadu_si512(p2.add(off) as *const __m512i),
                    xv,
                );
                let a3 = _mm512_dpbusd_epi32(
                    zero,
                    _mm512_loadu_si512(p3.add(off) as *const __m512i),
                    xv,
                );
                let xs = *xg_all.get_unchecked(ti * ng + g);
                let sx = *xs_all.get_unchecked(ti * ng + g);
                tot[0] += *s0.add(g) * sx * (_mm512_reduce_add_epi32(a0) as f32) + *b0.add(g) * xs;
                tot[1] += *s1.add(g) * sx * (_mm512_reduce_add_epi32(a1) as f32) + *b1.add(g) * xs;
                tot[2] += *s2.add(g) * sx * (_mm512_reduce_add_epi32(a2) as f32) + *b2.add(g) * xs;
                tot[3] += *s3.add(g) * sx * (_mm512_reduce_add_epi32(a3) as f32) + *b3.add(g) * xs;
            }
            let dst = out_ptr.add(ti * out_dim + r);
            *dst = tot[0] + bv0;
            *dst.add(1) = tot[1] + bv1;
            *dst.add(2) = tot[2] + bv2;
            *dst.add(3) = tot[3] + bv3;
            ti += 1;
        }
        r += 4;
    }

    while r < r_end {
        let rr = row_start + r;
        let p = pp_base.add(rr * in_dim);
        let s = ps_base.add(rr * ng);
        let b = pb_base.add(rr * ng);
        let bv = bias.map_or(0.0, |bs| *bs.get_unchecked(r));
        for ti in 0..t {
            let mut tot = 0.0f32;
            for g in 0..ng {
                let off = g * 64;
                let xv = _mm512_loadu_si512(px.add(ti * in_dim + off) as *const __m512i);
                let a =
                    _mm512_dpbusd_epi32(zero, _mm512_loadu_si512(p.add(off) as *const __m512i), xv);
                let xs = *xg_all.get_unchecked(ti * ng + g);
                let sx = *xs_all.get_unchecked(ti * ng + g);
                tot += *s.add(g) * sx * (_mm512_reduce_add_epi32(a) as f32) + *b.add(g) * xs;
            }
            *out_ptr.add(ti * out_dim + r) = tot + bv;
        }
        r += 1;
    }
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn add_bias_rows_avx2(
    out: &mut [f32],
    t: usize,
    out_dim: usize,
    r0: usize,
    nb: usize,
    bias: &[f32],
) {
    use std::arch::x86_64::*;
    let pb = bias.as_ptr().add(r0);
    for ti in 0..t {
        let po = out.as_mut_ptr().add(ti * out_dim + r0);
        let mut c = 0;
        while c + 8 <= nb {
            let v = _mm256_add_ps(_mm256_loadu_ps(po.add(c)), _mm256_loadu_ps(pb.add(c)));
            _mm256_storeu_ps(po.add(c), v);
            c += 8;
        }
        while c < nb {
            *po.add(c) += *pb.add(c);
            c += 1;
        }
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn axpy_f32_avx2(dst: &mut [f32], src: &[f32], alpha: f32) {
    use std::arch::x86_64::*;
    let n = dst.len();
    let pd = dst.as_mut_ptr();
    let ps = src.as_ptr();
    let va = _mm256_set1_ps(alpha);
    let mut i = 0;
    while i + 16 <= n {
        _mm256_storeu_ps(
            pd.add(i),
            _mm256_fmadd_ps(_mm256_loadu_ps(ps.add(i)), va, _mm256_loadu_ps(pd.add(i))),
        );
        _mm256_storeu_ps(
            pd.add(i + 8),
            _mm256_fmadd_ps(
                _mm256_loadu_ps(ps.add(i + 8)),
                va,
                _mm256_loadu_ps(pd.add(i + 8)),
            ),
        );
        i += 16;
    }
    while i + 8 <= n {
        _mm256_storeu_ps(
            pd.add(i),
            _mm256_fmadd_ps(_mm256_loadu_ps(ps.add(i)), va, _mm256_loadu_ps(pd.add(i))),
        );
        i += 8;
    }
    while i < n {
        *pd.add(i) += *ps.add(i) * alpha;
        i += 1;
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn fma_slice_f32_avx2(dst: &mut [f32], src: &[f32], w: &[f32]) {
    use std::arch::x86_64::*;
    let n = dst.len();
    let pd = dst.as_mut_ptr();
    let ps = src.as_ptr();
    let pw = w.as_ptr();
    let mut i = 0;
    while i + 16 <= n {
        _mm256_storeu_ps(
            pd.add(i),
            _mm256_fmadd_ps(
                _mm256_loadu_ps(ps.add(i)),
                _mm256_loadu_ps(pw.add(i)),
                _mm256_loadu_ps(pd.add(i)),
            ),
        );
        _mm256_storeu_ps(
            pd.add(i + 8),
            _mm256_fmadd_ps(
                _mm256_loadu_ps(ps.add(i + 8)),
                _mm256_loadu_ps(pw.add(i + 8)),
                _mm256_loadu_ps(pd.add(i + 8)),
            ),
        );
        i += 16;
    }
    while i + 8 <= n {
        _mm256_storeu_ps(
            pd.add(i),
            _mm256_fmadd_ps(
                _mm256_loadu_ps(ps.add(i)),
                _mm256_loadu_ps(pw.add(i)),
                _mm256_loadu_ps(pd.add(i)),
            ),
        );
        i += 8;
    }
    while i < n {
        *pd.add(i) += *ps.add(i) * *pw.add(i);
        i += 1;
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn fma_residual_inplace_avx2(out: &mut [f32], res: &[f32], gamma: &[f32]) {
    use std::arch::x86_64::*;
    let n = out.len();
    let po = out.as_mut_ptr();
    let pr = res.as_ptr();
    let pg = gamma.as_ptr();
    let mut i = 0;
    while i + 16 <= n {
        _mm256_storeu_ps(
            po.add(i),
            _mm256_fmadd_ps(
                _mm256_loadu_ps(po.add(i)),
                _mm256_loadu_ps(pg.add(i)),
                _mm256_loadu_ps(pr.add(i)),
            ),
        );
        _mm256_storeu_ps(
            po.add(i + 8),
            _mm256_fmadd_ps(
                _mm256_loadu_ps(po.add(i + 8)),
                _mm256_loadu_ps(pg.add(i + 8)),
                _mm256_loadu_ps(pr.add(i + 8)),
            ),
        );
        i += 16;
    }
    while i + 8 <= n {
        _mm256_storeu_ps(
            po.add(i),
            _mm256_fmadd_ps(
                _mm256_loadu_ps(po.add(i)),
                _mm256_loadu_ps(pg.add(i)),
                _mm256_loadu_ps(pr.add(i)),
            ),
        );
        i += 8;
    }
    while i < n {
        *po.add(i) = *pr.add(i) + *po.add(i) * *pg.add(i);
        i += 1;
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn dequant_q4_64_row_avx2(
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
    out: &mut [f32],
) {
    use std::arch::x86_64::*;
    let ng = scales.len();
    let mask_lo = _mm_set1_epi8(0x0F);
    let pp = packed.as_ptr();
    let pd = out.as_mut_ptr();
    for g in 0..ng {
        let vs = _mm256_set1_ps(*scales.get_unchecked(g));
        let vb = _mm256_set1_ps(*qbiases.get_unchecked(g));
        for c in 0..8 {
            let raw = std::ptr::read_unaligned(pp.add(g * 32 + c * 4) as *const u32);
            let v = _mm_cvtsi32_si128(raw as i32);
            let lo = _mm_and_si128(v, mask_lo);
            let hi = _mm_and_si128(_mm_srli_epi16(v, 4), mask_lo);
            let qf = _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(_mm_unpacklo_epi8(lo, hi)));
            _mm256_storeu_ps(pd.add(g * 64 + c * 8), _mm256_fmadd_ps(qf, vs, vb));
        }
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn dequant_q8_64_row_avx2(
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
    out: &mut [f32],
) {
    use std::arch::x86_64::*;
    let ng = scales.len();
    let pp = packed.as_ptr();
    let pd = out.as_mut_ptr();
    for g in 0..ng {
        let vs = _mm256_set1_ps(*scales.get_unchecked(g));
        let vb = _mm256_set1_ps(*qbiases.get_unchecked(g));
        for c in 0..8 {
            let b = _mm_loadl_epi64(pp.add(g * 64 + c * 8) as *const __m128i);
            let qf = _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(b));
            _mm256_storeu_ps(pd.add(g * 64 + c * 8), _mm256_fmadd_ps(qf, vs, vb));
        }
    }
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn rms_norm_scale_avx2(x: &[f32], weight: &[f32], inv: f32, out: &mut [f32]) {
    use std::arch::x86_64::*;
    let n = x.len();
    let px = x.as_ptr();
    let pw = weight.as_ptr();
    let po = out.as_mut_ptr();
    let vinv = _mm256_set1_ps(inv);
    let mut i = 0;
    while i + 16 <= n {
        _mm256_storeu_ps(
            po.add(i),
            _mm256_mul_ps(
                _mm256_mul_ps(_mm256_loadu_ps(px.add(i)), vinv),
                _mm256_loadu_ps(pw.add(i)),
            ),
        );
        _mm256_storeu_ps(
            po.add(i + 8),
            _mm256_mul_ps(
                _mm256_mul_ps(_mm256_loadu_ps(px.add(i + 8)), vinv),
                _mm256_loadu_ps(pw.add(i + 8)),
            ),
        );
        i += 16;
    }
    while i + 8 <= n {
        _mm256_storeu_ps(
            po.add(i),
            _mm256_mul_ps(
                _mm256_mul_ps(_mm256_loadu_ps(px.add(i)), vinv),
                _mm256_loadu_ps(pw.add(i)),
            ),
        );
        i += 8;
    }
    while i < n {
        *po.add(i) = *px.add(i) * inv * *pw.add(i);
        i += 1;
    }
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn rms_norm_inplace_scale_avx2(x: &mut [f32], weight: &[f32], inv: f32) {
    use std::arch::x86_64::*;
    let n = x.len();
    let px = x.as_mut_ptr();
    let pw = weight.as_ptr();
    let vinv = _mm256_set1_ps(inv);
    let mut i = 0;
    while i + 8 <= n {
        _mm256_storeu_ps(
            px.add(i),
            _mm256_mul_ps(
                _mm256_mul_ps(_mm256_loadu_ps(px.add(i)), vinv),
                _mm256_loadu_ps(pw.add(i)),
            ),
        );
        i += 8;
    }
    while i < n {
        *px.add(i) = *px.add(i) * inv * *pw.add(i);
        i += 1;
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn mean_and_inv_std_avx2(x: &[f32], eps: f32) -> (f32, f32) {
    use std::arch::x86_64::*;
    let n = x.len();
    let px = x.as_ptr();
    let mut s0 = _mm256_setzero_ps();
    let mut s1 = _mm256_setzero_ps();
    let mut i = 0;
    while i + 16 <= n {
        s0 = _mm256_add_ps(s0, _mm256_loadu_ps(px.add(i)));
        s1 = _mm256_add_ps(s1, _mm256_loadu_ps(px.add(i + 8)));
        i += 16;
    }
    let mut sum = hsum256_ps(_mm256_add_ps(s0, s1));
    while i < n {
        sum += *px.add(i);
        i += 1;
    }
    let mean = sum / (n as f32);
    let vmean = _mm256_set1_ps(mean);
    let mut v0 = _mm256_setzero_ps();
    let mut v1 = _mm256_setzero_ps();
    i = 0;
    while i + 16 <= n {
        let d0 = _mm256_sub_ps(_mm256_loadu_ps(px.add(i)), vmean);
        let d1 = _mm256_sub_ps(_mm256_loadu_ps(px.add(i + 8)), vmean);
        v0 = _mm256_fmadd_ps(d0, d0, v0);
        v1 = _mm256_fmadd_ps(d1, d1, v1);
        i += 16;
    }
    let mut var = hsum256_ps(_mm256_add_ps(v0, v1));
    while i < n {
        let d = *px.add(i) - mean;
        var += d * d;
        i += 1;
    }
    (mean, 1.0 / (var / (n as f32) + eps).sqrt())
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn layer_norm_avx2(
    x: &[f32],
    weight: &[f32],
    bias: &[f32],
    mean: f32,
    inv: f32,
    out: &mut [f32],
) {
    use std::arch::x86_64::*;
    let n = x.len();
    let px = x.as_ptr();
    let pw = weight.as_ptr();
    let pb = bias.as_ptr();
    let po = out.as_mut_ptr();
    let vmean = _mm256_set1_ps(mean);
    let vinv = _mm256_set1_ps(inv);
    let mut i = 0;
    while i + 8 <= n {
        let d = _mm256_mul_ps(_mm256_sub_ps(_mm256_loadu_ps(px.add(i)), vmean), vinv);
        _mm256_storeu_ps(
            po.add(i),
            _mm256_fmadd_ps(d, _mm256_loadu_ps(pw.add(i)), _mm256_loadu_ps(pb.add(i))),
        );
        i += 8;
    }
    while i < n {
        *po.add(i) = (*px.add(i) - mean) * inv * *pw.add(i) + *pb.add(i);
        i += 1;
    }
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn layer_norm_no_affine_avx2(x: &[f32], mean: f32, inv: f32, out: &mut [f32]) {
    use std::arch::x86_64::*;
    let n = x.len();
    let px = x.as_ptr();
    let po = out.as_mut_ptr();
    let vmean = _mm256_set1_ps(mean);
    let vinv = _mm256_set1_ps(inv);
    let mut i = 0;
    while i + 8 <= n {
        _mm256_storeu_ps(
            po.add(i),
            _mm256_mul_ps(_mm256_sub_ps(_mm256_loadu_ps(px.add(i)), vmean), vinv),
        );
        i += 8;
    }
    while i < n {
        *po.add(i) = (*px.add(i) - mean) * inv;
        i += 1;
    }
}

#[target_feature(enable = "avx2,fma")]
#[allow(clippy::excessive_precision)]
pub(super) unsafe fn exp_f32_avx2(x: std::arch::x86_64::__m256) -> std::arch::x86_64::__m256 {
    use std::arch::x86_64::*;
    let x = _mm256_min_ps(
        _mm256_max_ps(x, _mm256_set1_ps(-87.33654)),
        _mm256_set1_ps(88.72284),
    );
    let log2e = _mm256_set1_ps(std::f32::consts::LOG2_E);
    let n = _mm256_round_ps::<{ _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC }>(_mm256_mul_ps(
        x, log2e,
    ));
    let r = _mm256_fnmadd_ps(n, _mm256_set1_ps(0.693145751953125), x);
    let r = _mm256_fnmadd_ps(n, _mm256_set1_ps(1.428606765330187e-6), r);
    let mut p = _mm256_set1_ps(0.0013888889);
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(0.008333334));
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(0.041666668));
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(0.16666667));
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(0.5));
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(1.0));
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(1.0));
    let ni = _mm256_add_epi32(_mm256_cvtps_epi32(n), _mm256_set1_epi32(127));
    let pow2n = _mm256_castsi256_ps(_mm256_slli_epi32::<23>(ni));
    _mm256_mul_ps(p, pow2n)
}

#[target_feature(enable = "avx2,fma")]
#[allow(clippy::excessive_precision)]
pub(super) unsafe fn gelu_exact_avx2_slice(x: &mut [f32]) {
    use std::arch::x86_64::*;
    let n = x.len();
    let px = x.as_mut_ptr();
    let inv_sqrt2 = _mm256_set1_ps(std::f32::consts::FRAC_1_SQRT_2);
    let c_p = _mm256_set1_ps(0.3275911);
    let a1 = _mm256_set1_ps(0.254829592);
    let a2 = _mm256_set1_ps(-0.284496736);
    let a3 = _mm256_set1_ps(1.421413741);
    let a4 = _mm256_set1_ps(-1.453152027);
    let a5 = _mm256_set1_ps(1.061405429);
    let one = _mm256_set1_ps(1.0);
    let half = _mm256_set1_ps(0.5);
    let sign_mask = _mm256_set1_ps(-0.0);
    let mut i = 0;
    while i + 8 <= n {
        let vx = _mm256_loadu_ps(px.add(i));
        let z = _mm256_mul_ps(vx, inv_sqrt2);
        let az = _mm256_andnot_ps(sign_mask, z);
        let t = _mm256_div_ps(one, _mm256_fmadd_ps(c_p, az, one));
        let mut poly = _mm256_fmadd_ps(a5, t, a4);
        poly = _mm256_fmadd_ps(poly, t, a3);
        poly = _mm256_fmadd_ps(poly, t, a2);
        poly = _mm256_fmadd_ps(poly, t, a1);
        let neg_az2 = _mm256_xor_ps(_mm256_mul_ps(az, az), sign_mask);
        let e = exp_f32_avx2(neg_az2);
        let y_abs = _mm256_sub_ps(one, _mm256_mul_ps(_mm256_mul_ps(poly, t), e));
        let erf_z = _mm256_or_ps(y_abs, _mm256_and_ps(z, sign_mask));
        let res = _mm256_mul_ps(_mm256_mul_ps(half, vx), _mm256_add_ps(one, erf_z));
        _mm256_storeu_ps(px.add(i), res);
        i += 8;
    }
    while i < n {
        *px.add(i) = gelu_exact(*px.add(i));
        i += 1;
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn silu_inplace_avx2(x: &mut [f32]) {
    use std::arch::x86_64::*;
    let n = x.len();
    let px = x.as_mut_ptr();
    let one = _mm256_set1_ps(1.0);
    let sign_mask = _mm256_set1_ps(-0.0);
    let mut i = 0;
    while i + 8 <= n {
        let v = _mm256_loadu_ps(px.add(i));
        let s = _mm256_div_ps(
            v,
            _mm256_add_ps(one, exp_f32_avx2(_mm256_xor_ps(v, sign_mask))),
        );
        _mm256_storeu_ps(px.add(i), s);
        i += 8;
    }
    while i < n {
        *px.add(i) = silu(*px.add(i));
        i += 1;
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn silu_mul_slice_avx2(gate: &[f32], up: &[f32], out: &mut [f32]) {
    use std::arch::x86_64::*;
    let n = out.len();
    let pg = gate.as_ptr();
    let pu = up.as_ptr();
    let po = out.as_mut_ptr();
    let one = _mm256_set1_ps(1.0);
    let sign_mask = _mm256_set1_ps(-0.0);
    let mut i = 0;
    while i + 8 <= n {
        let g = _mm256_loadu_ps(pg.add(i));
        let u = _mm256_loadu_ps(pu.add(i));
        let s = _mm256_div_ps(
            g,
            _mm256_add_ps(one, exp_f32_avx2(_mm256_xor_ps(g, sign_mask))),
        );
        _mm256_storeu_ps(po.add(i), _mm256_mul_ps(s, u));
        i += 8;
    }
    while i < n {
        *po.add(i) = silu(*pg.add(i)) * *pu.add(i);
        i += 1;
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn sigmoid_mul_inplace_avx2(out: &mut [f32], gate: &[f32]) {
    use std::arch::x86_64::*;
    let n = out.len();
    let po = out.as_mut_ptr();
    let pg = gate.as_ptr();
    let one = _mm256_set1_ps(1.0);
    let sign_mask = _mm256_set1_ps(-0.0);
    let mut i = 0;
    while i + 8 <= n {
        let o = _mm256_loadu_ps(po.add(i));
        let g = _mm256_loadu_ps(pg.add(i));
        let sig = _mm256_div_ps(
            one,
            _mm256_add_ps(one, exp_f32_avx2(_mm256_xor_ps(g, sign_mask))),
        );
        _mm256_storeu_ps(po.add(i), _mm256_mul_ps(o, sig));
        i += 8;
    }
    while i < n {
        *po.add(i) *= sigmoid(*pg.add(i));
        i += 1;
    }
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn add_slice_inplace_avx2(dst: &mut [f32], src: &[f32]) {
    use std::arch::x86_64::*;
    let n = dst.len();
    let pd = dst.as_mut_ptr();
    let ps = src.as_ptr();
    let mut i = 0;
    while i + 16 <= n {
        _mm256_storeu_ps(
            pd.add(i),
            _mm256_add_ps(_mm256_loadu_ps(pd.add(i)), _mm256_loadu_ps(ps.add(i))),
        );
        _mm256_storeu_ps(
            pd.add(i + 8),
            _mm256_add_ps(
                _mm256_loadu_ps(pd.add(i + 8)),
                _mm256_loadu_ps(ps.add(i + 8)),
            ),
        );
        i += 16;
    }
    while i + 8 <= n {
        _mm256_storeu_ps(
            pd.add(i),
            _mm256_add_ps(_mm256_loadu_ps(pd.add(i)), _mm256_loadu_ps(ps.add(i))),
        );
        i += 8;
    }
    while i < n {
        *pd.add(i) += *ps.add(i);
        i += 1;
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn apply_partial_rope_precomputed_avx2(
    vec: &mut [f32],
    cos: &[f32],
    sin: &[f32],
) {
    use std::arch::x86_64::*;
    let n = cos.len();
    let pv = vec.as_mut_ptr();
    let pc = cos.as_ptr();
    let ps = sin.as_ptr();
    let mut k = 0;
    while k + 4 <= n {
        let c4 = _mm_loadu_ps(pc.add(k));
        let s4 = _mm_loadu_ps(ps.add(k));
        // Duplicate each lane: [c0, c0, c1, c1, c2, c2, c3, c3]
        let c_lo = _mm_unpacklo_ps(c4, c4);
        let c_hi = _mm_unpackhi_ps(c4, c4);
        let c8 = _mm256_insertf128_ps::<1>(_mm256_castps128_ps256(c_lo), c_hi);
        let s_lo = _mm_unpacklo_ps(s4, s4);
        let s_hi = _mm_unpackhi_ps(s4, s4);
        let s8 = _mm256_insertf128_ps::<1>(_mm256_castps128_ps256(s_lo), s_hi);

        let x = _mm256_loadu_ps(pv.add(2 * k));
        let x_swap = _mm256_permute_ps::<0xB1>(x);
        // Even lanes: x0*c - x1*s; Odd lanes: x1*c + x0*s
        let res = _mm256_fmaddsub_ps(x, c8, _mm256_mul_ps(x_swap, s8));
        _mm256_storeu_ps(pv.add(2 * k), res);
        k += 4;
    }
    while k < n {
        let c = *pc.add(k);
        let s = *ps.add(k);
        let x0 = *pv.add(2 * k);
        let x1 = *pv.add(2 * k + 1);
        *pv.add(2 * k) = x0 * c - x1 * s;
        *pv.add(2 * k + 1) = x0 * s + x1 * c;
        k += 1;
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn vocos_polar_to_complex_avx2(
    log_mag: &[f32],
    phase: &[f32],
    log_min: f32,
    log_max: f32,
    out_re_im: &mut [f32],
) {
    use std::arch::x86_64::*;
    let n = log_mag.len();
    let plm = log_mag.as_ptr();
    let pph = phase.as_ptr();
    let pout = out_re_im.as_mut_ptr();

    let vmin = _mm256_set1_ps(log_min);
    let vmax = _mm256_set1_ps(log_max);
    let inv_pi2 = _mm256_set1_ps(std::f32::consts::FRAC_2_PI);
    let pi2_hi = _mm256_set1_ps(f32::from_bits(0x3fc9_0fda));
    let pi2_lo = _mm256_set1_ps(7.549_789_4e-8);
    let s1 = _mm256_set1_ps(-1.666_665_5e-1);
    let s2 = _mm256_set1_ps(8.332_161e-3);
    let s3 = _mm256_set1_ps(-1.951_529_6e-4);
    let c1 = _mm256_set1_ps(-0.5);
    let c2 = _mm256_set1_ps(4.166_664_6e-2);
    let c3 = _mm256_set1_ps(-1.388_731_6e-3);
    let c4 = _mm256_set1_ps(2.443_315_7e-5);
    let one = _mm256_set1_ps(1.0);
    let i_one = _mm256_set1_epi32(1);
    let i_two = _mm256_set1_epi32(2);

    let mut i = 0;
    while i + 8 <= n {
        let lm = _mm256_min_ps(_mm256_max_ps(_mm256_loadu_ps(plm.add(i)), vmin), vmax);
        let mag = exp_f32_avx2(lm);

        let ph = _mm256_loadu_ps(pph.add(i));
        let q = _mm256_round_ps::<{ _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC }>(
            _mm256_mul_ps(ph, inv_pi2),
        );
        let qi = _mm256_cvtps_epi32(q);
        let r = _mm256_fnmadd_ps(q, pi2_lo, _mm256_fnmadd_ps(q, pi2_hi, ph));
        let r2 = _mm256_mul_ps(r, r);

        let sp = _mm256_fmadd_ps(r2, _mm256_fmadd_ps(r2, s3, s2), s1);
        let sin_r = _mm256_fmadd_ps(_mm256_mul_ps(r, r2), sp, r);
        let cp = _mm256_fmadd_ps(r2, _mm256_fmadd_ps(r2, _mm256_fmadd_ps(r2, c4, c3), c2), c1);
        let cos_r = _mm256_fmadd_ps(r2, cp, one);

        // swap_mask = (qi & 1) != 0 ? all-1s : 0
        let swap_mask = _mm256_castsi256_ps(_mm256_cmpeq_epi32(_mm256_and_si256(qi, i_one), i_one));
        let s_raw = _mm256_blendv_ps(sin_r, cos_r, swap_mask);
        let c_raw = _mm256_blendv_ps(cos_r, sin_r, swap_mask);

        // Shift bit 1 into sign bit (bit 31): (x & 2) << 30
        let neg_s = _mm256_castsi256_ps(_mm256_slli_epi32::<30>(_mm256_and_si256(qi, i_two)));
        let neg_c = _mm256_castsi256_ps(_mm256_slli_epi32::<30>(_mm256_and_si256(
            _mm256_add_epi32(qi, i_one),
            i_two,
        )));
        let sin_p = _mm256_xor_ps(s_raw, neg_s);
        let cos_p = _mm256_xor_ps(c_raw, neg_c);

        let re = _mm256_mul_ps(mag, cos_p);
        let im = _mm256_mul_ps(mag, sin_p);
        // Interleave [re0, im0, re1, im1, re2, im2, re3, im3] and [re4..im7]
        let lo_inter = _mm256_unpacklo_ps(re, im); // [r0,i0,r1,i1 | r4,i4,r5,i5]
        let hi_inter = _mm256_unpackhi_ps(re, im); // [r2,i2,r3,i3 | r6,i6,r7,i7]
        let out0 = _mm256_permute2f128_ps::<0x20>(lo_inter, hi_inter); // [r0,i0,r1,i1,r2,i2,r3,i3]
        let out1 = _mm256_permute2f128_ps::<0x31>(lo_inter, hi_inter); // [r4,i4,r5,i5,r6,i6,r7,i7]
        _mm256_storeu_ps(pout.add(2 * i), out0);
        _mm256_storeu_ps(pout.add(2 * i + 8), out1);
        i += 8;
    }
    while i < n {
        let mag = (*plm.add(i)).clamp(log_min, log_max).exp();
        let (sin_p, cos_p) = (*pph.add(i)).sin_cos();
        *pout.add(2 * i) = mag * cos_p;
        *pout.add(2 * i + 1) = mag * sin_p;
        i += 1;
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn softmax_inplace_avx2(scores: &mut [f32]) {
    use std::arch::x86_64::*;
    let n = scores.len();
    let p = scores.as_mut_ptr();
    let mut vmax = _mm256_set1_ps(f32::NEG_INFINITY);
    let mut i = 0;
    while i + 8 <= n {
        vmax = _mm256_max_ps(vmax, _mm256_loadu_ps(p.add(i)));
        i += 8;
    }
    let m128 = _mm_max_ps(_mm256_castps256_ps128(vmax), _mm256_extractf128_ps(vmax, 1));
    let m64 = _mm_max_ps(m128, _mm_movehl_ps(m128, m128));
    let mut max_v = _mm_cvtss_f32(_mm_max_ss(m64, _mm_movehdup_ps(m64)));
    while i < n {
        let s = *p.add(i);
        if s > max_v {
            max_v = s;
        }
        i += 1;
    }
    let vm = _mm256_set1_ps(max_v);
    let mut vsum = _mm256_setzero_ps();
    i = 0;
    while i + 8 <= n {
        let e = exp_f32_avx2(_mm256_sub_ps(_mm256_loadu_ps(p.add(i)), vm));
        _mm256_storeu_ps(p.add(i), e);
        vsum = _mm256_add_ps(vsum, e);
        i += 8;
    }
    let mut sum = hsum256_ps(vsum);
    while i < n {
        let e = (*p.add(i) - max_v).exp();
        *p.add(i) = e;
        sum += e;
        i += 1;
    }
    let inv = 1.0 / sum;
    let vinv = _mm256_set1_ps(inv);
    i = 0;
    while i + 8 <= n {
        _mm256_storeu_ps(p.add(i), _mm256_mul_ps(_mm256_loadu_ps(p.add(i)), vinv));
        i += 8;
    }
    while i < n {
        *p.add(i) *= inv;
        i += 1;
    }
}
