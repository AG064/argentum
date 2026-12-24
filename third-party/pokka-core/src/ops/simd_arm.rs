//! ARM64 NEON & DotProd (`sdot`) SIMD kernels for `ops`.

use super::{gelu_exact, sigmoid, silu};

#[inline]
pub(super) unsafe fn dot_f32_neon(a: &[f32], b: &[f32]) -> f32 {
    use std::arch::aarch64::*;
    let n = a.len();
    let pa = a.as_ptr();
    let pb = b.as_ptr();
    let mut acc0 = vdupq_n_f32(0.0);
    let mut acc1 = vdupq_n_f32(0.0);
    let mut acc2 = vdupq_n_f32(0.0);
    let mut acc3 = vdupq_n_f32(0.0);
    let mut i = 0;
    while i + 16 <= n {
        acc0 = vfmaq_f32(acc0, vld1q_f32(pa.add(i)), vld1q_f32(pb.add(i)));
        acc1 = vfmaq_f32(acc1, vld1q_f32(pa.add(i + 4)), vld1q_f32(pb.add(i + 4)));
        acc2 = vfmaq_f32(acc2, vld1q_f32(pa.add(i + 8)), vld1q_f32(pb.add(i + 8)));
        acc3 = vfmaq_f32(acc3, vld1q_f32(pa.add(i + 12)), vld1q_f32(pb.add(i + 12)));
        i += 16;
    }
    let mut sum = vaddvq_f32(vaddq_f32(vaddq_f32(acc0, acc1), vaddq_f32(acc2, acc3)));
    while i < n {
        sum += *pa.add(i) * *pb.add(i);
        i += 1;
    }
    sum
}

#[inline]
pub(super) unsafe fn dot_q4_64_neon(
    x: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
) -> f32 {
    use std::arch::aarch64::*;
    let ng = scales.len();
    let mask_lo = vdupq_n_u8(0x0F);
    let px = x.as_ptr();
    let pp = packed.as_ptr();
    let mut total = 0.0f32;

    for g in 0..ng {
        let mut acc_lo = vdupq_n_f32(0.0);
        let mut acc_hi = vdupq_n_f32(0.0);
        let gpx = px.add(g * 64);
        let gpp = pp.add(g * 32);

        // Process 32 bytes = 64 nibbles in two 16-byte chunks
        for c in 0..2 {
            let bytes = vld1q_u8(gpp.add(c * 16));
            let lo_u8 = vandq_u8(bytes, mask_lo);
            let hi_u8 = vshrq_n_u8::<4>(bytes);

            let lo_u16_0 = vmovl_u8(vget_low_u8(lo_u8));
            let lo_u16_1 = vmovl_u8(vget_high_u8(lo_u8));
            let hi_u16_0 = vmovl_u8(vget_low_u8(hi_u8));
            let hi_u16_1 = vmovl_u8(vget_high_u8(hi_u8));

            let xbase = gpx.add(c * 32);
            // 4 × 8 floats deinterleaved into (even, odd) pairs
            let x0 = vld2q_f32(xbase);
            let qlo0 = vcvtq_f32_u32(vmovl_u16(vget_low_u16(lo_u16_0)));
            let qhi0 = vcvtq_f32_u32(vmovl_u16(vget_low_u16(hi_u16_0)));
            acc_lo = vfmaq_f32(acc_lo, qlo0, x0.0);
            acc_hi = vfmaq_f32(acc_hi, qhi0, x0.1);

            let x1 = vld2q_f32(xbase.add(8));
            let qlo1 = vcvtq_f32_u32(vmovl_u16(vget_high_u16(lo_u16_0)));
            let qhi1 = vcvtq_f32_u32(vmovl_u16(vget_high_u16(hi_u16_0)));
            acc_lo = vfmaq_f32(acc_lo, qlo1, x1.0);
            acc_hi = vfmaq_f32(acc_hi, qhi1, x1.1);

            let x2 = vld2q_f32(xbase.add(16));
            let qlo2 = vcvtq_f32_u32(vmovl_u16(vget_low_u16(lo_u16_1)));
            let qhi2 = vcvtq_f32_u32(vmovl_u16(vget_low_u16(hi_u16_1)));
            acc_lo = vfmaq_f32(acc_lo, qlo2, x2.0);
            acc_hi = vfmaq_f32(acc_hi, qhi2, x2.1);

            let x3 = vld2q_f32(xbase.add(24));
            let qlo3 = vcvtq_f32_u32(vmovl_u16(vget_high_u16(lo_u16_1)));
            let qhi3 = vcvtq_f32_u32(vmovl_u16(vget_high_u16(hi_u16_1)));
            acc_lo = vfmaq_f32(acc_lo, qlo3, x3.0);
            acc_hi = vfmaq_f32(acc_hi, qhi3, x3.1);
        }

        let gdot = vaddvq_f32(vaddq_f32(acc_lo, acc_hi));
        total +=
            *scales.get_unchecked(g) * gdot + *qbiases.get_unchecked(g) * *x_gsums.get_unchecked(g);
    }
    total
}

#[inline]
pub(super) unsafe fn dot_q8_64_neon(
    x: &[f32],
    x_gsums: &[f32],
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
) -> f32 {
    use std::arch::aarch64::*;
    let ng = scales.len();
    let px = x.as_ptr();
    let pp = packed.as_ptr();
    let mut total = 0.0f32;

    for g in 0..ng {
        let mut acc0 = vdupq_n_f32(0.0);
        let mut acc1 = vdupq_n_f32(0.0);
        let mut acc2 = vdupq_n_f32(0.0);
        let mut acc3 = vdupq_n_f32(0.0);
        let gpx = px.add(g * 64);
        let gpp = pp.add(g * 64);
        for c in 0..4 {
            let b = vld1q_u8(gpp.add(c * 16));
            let u16_lo = vmovl_u8(vget_low_u8(b));
            let u16_hi = vmovl_u8(vget_high_u8(b));
            let xb = gpx.add(c * 16);
            acc0 = vfmaq_f32(
                acc0,
                vcvtq_f32_u32(vmovl_u16(vget_low_u16(u16_lo))),
                vld1q_f32(xb),
            );
            acc1 = vfmaq_f32(
                acc1,
                vcvtq_f32_u32(vmovl_u16(vget_high_u16(u16_lo))),
                vld1q_f32(xb.add(4)),
            );
            acc2 = vfmaq_f32(
                acc2,
                vcvtq_f32_u32(vmovl_u16(vget_low_u16(u16_hi))),
                vld1q_f32(xb.add(8)),
            );
            acc3 = vfmaq_f32(
                acc3,
                vcvtq_f32_u32(vmovl_u16(vget_high_u16(u16_hi))),
                vld1q_f32(xb.add(12)),
            );
        }
        let gdot = vaddvq_f32(vaddq_f32(vaddq_f32(acc0, acc1), vaddq_f32(acc2, acc3)));
        total +=
            *scales.get_unchecked(g) * gdot + *qbiases.get_unchecked(g) * *x_gsums.get_unchecked(g);
    }
    total
}

#[inline]
pub(super) unsafe fn dot4_f32_neon(
    x: &[f32],
    w0: &[f32],
    w1: &[f32],
    w2: &[f32],
    w3: &[f32],
) -> [f32; 4] {
    use std::arch::aarch64::*;
    let n = x.len();
    let px = x.as_ptr();
    let p0 = w0.as_ptr();
    let p1 = w1.as_ptr();
    let p2 = w2.as_ptr();
    let p3 = w3.as_ptr();
    let mut a0 = vdupq_n_f32(0.0);
    let mut a1 = vdupq_n_f32(0.0);
    let mut a2 = vdupq_n_f32(0.0);
    let mut a3 = vdupq_n_f32(0.0);
    let mut b0 = vdupq_n_f32(0.0);
    let mut b1 = vdupq_n_f32(0.0);
    let mut b2 = vdupq_n_f32(0.0);
    let mut b3 = vdupq_n_f32(0.0);
    let mut i = 0;
    while i + 8 <= n {
        let xv0 = vld1q_f32(px.add(i));
        let xv1 = vld1q_f32(px.add(i + 4));
        a0 = vfmaq_f32(a0, xv0, vld1q_f32(p0.add(i)));
        b0 = vfmaq_f32(b0, xv1, vld1q_f32(p0.add(i + 4)));
        a1 = vfmaq_f32(a1, xv0, vld1q_f32(p1.add(i)));
        b1 = vfmaq_f32(b1, xv1, vld1q_f32(p1.add(i + 4)));
        a2 = vfmaq_f32(a2, xv0, vld1q_f32(p2.add(i)));
        b2 = vfmaq_f32(b2, xv1, vld1q_f32(p2.add(i + 4)));
        a3 = vfmaq_f32(a3, xv0, vld1q_f32(p3.add(i)));
        b3 = vfmaq_f32(b3, xv1, vld1q_f32(p3.add(i + 4)));
        i += 8;
    }
    let mut s0 = vaddvq_f32(vaddq_f32(a0, b0));
    let mut s1 = vaddvq_f32(vaddq_f32(a1, b1));
    let mut s2 = vaddvq_f32(vaddq_f32(a2, b2));
    let mut s3 = vaddvq_f32(vaddq_f32(a3, b3));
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

#[inline]
pub(super) unsafe fn deinterleave_x_neon(x: &[f32], x_even: &mut [f32], x_odd: &mut [f32]) {
    use std::arch::aarch64::*;
    let n = x.len();
    let px = x.as_ptr();
    let pe = x_even.as_mut_ptr();
    let po = x_odd.as_mut_ptr();
    let mut i = 0;
    let mut j = 0;
    while i + 8 <= n {
        let pair = vld2q_f32(px.add(i));
        vst1q_f32(pe.add(j), pair.0);
        vst1q_f32(po.add(j), pair.1);
        i += 8;
        j += 4;
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn matvec_q4_64_neon_range(
    x_even: &[f32],
    x_odd: &[f32],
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
    use std::arch::aarch64::*;
    let n = out.len();
    let mut j = 0;
    unsafe {
        let mask_lo = vdupq_n_u8(0x0F);
        let pe = x_even.as_ptr();
        let po = x_odd.as_ptr();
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
                let mut a0_lo = vdupq_n_f32(0.0);
                let mut a0_hi = vdupq_n_f32(0.0);
                let mut a1_lo = vdupq_n_f32(0.0);
                let mut a1_hi = vdupq_n_f32(0.0);
                let mut a2_lo = vdupq_n_f32(0.0);
                let mut a2_hi = vdupq_n_f32(0.0);
                let mut a3_lo = vdupq_n_f32(0.0);
                let mut a3_hi = vdupq_n_f32(0.0);

                for c in 0..2 {
                    let xoff = g * 32 + c * 16;
                    let xe0 = vld1q_f32(pe.add(xoff));
                    let xe1 = vld1q_f32(pe.add(xoff + 4));
                    let xe2 = vld1q_f32(pe.add(xoff + 8));
                    let xe3 = vld1q_f32(pe.add(xoff + 12));
                    let xo0 = vld1q_f32(po.add(xoff));
                    let xo1 = vld1q_f32(po.add(xoff + 4));
                    let xo2 = vld1q_f32(po.add(xoff + 8));
                    let xo3 = vld1q_f32(po.add(xoff + 12));
                    let boff = g * 32 + c * 16;

                    macro_rules! accum_q4 {
                        ($ptr:expr, $alo:ident, $ahi:ident) => {{
                            let bytes = vld1q_u8($ptr.add(boff));
                            let lo_u8 = vandq_u8(bytes, mask_lo);
                            let hi_u8 = vshrq_n_u8::<4>(bytes);
                            let lo_u16_0 = vmovl_u8(vget_low_u8(lo_u8));
                            let lo_u16_1 = vmovl_u8(vget_high_u8(lo_u8));
                            let hi_u16_0 = vmovl_u8(vget_low_u8(hi_u8));
                            let hi_u16_1 = vmovl_u8(vget_high_u8(hi_u8));
                            $alo = vfmaq_f32(
                                $alo,
                                vcvtq_f32_u32(vmovl_u16(vget_low_u16(lo_u16_0))),
                                xe0,
                            );
                            $ahi = vfmaq_f32(
                                $ahi,
                                vcvtq_f32_u32(vmovl_u16(vget_low_u16(hi_u16_0))),
                                xo0,
                            );
                            $alo = vfmaq_f32(
                                $alo,
                                vcvtq_f32_u32(vmovl_u16(vget_high_u16(lo_u16_0))),
                                xe1,
                            );
                            $ahi = vfmaq_f32(
                                $ahi,
                                vcvtq_f32_u32(vmovl_u16(vget_high_u16(hi_u16_0))),
                                xo1,
                            );
                            $alo = vfmaq_f32(
                                $alo,
                                vcvtq_f32_u32(vmovl_u16(vget_low_u16(lo_u16_1))),
                                xe2,
                            );
                            $ahi = vfmaq_f32(
                                $ahi,
                                vcvtq_f32_u32(vmovl_u16(vget_low_u16(hi_u16_1))),
                                xo2,
                            );
                            $alo = vfmaq_f32(
                                $alo,
                                vcvtq_f32_u32(vmovl_u16(vget_high_u16(lo_u16_1))),
                                xe3,
                            );
                            $ahi = vfmaq_f32(
                                $ahi,
                                vcvtq_f32_u32(vmovl_u16(vget_high_u16(hi_u16_1))),
                                xo3,
                            );
                        }};
                    }
                    accum_q4!(p0, a0_lo, a0_hi);
                    accum_q4!(p1, a1_lo, a1_hi);
                    accum_q4!(p2, a2_lo, a2_hi);
                    accum_q4!(p3, a3_lo, a3_hi);
                }

                let xs = *x_gsums.get_unchecked(g);
                tot0 += *s0.add(g) * vaddvq_f32(vaddq_f32(a0_lo, a0_hi)) + *b0.add(g) * xs;
                tot1 += *s1.add(g) * vaddvq_f32(vaddq_f32(a1_lo, a1_hi)) + *b1.add(g) * xs;
                tot2 += *s2.add(g) * vaddvq_f32(vaddq_f32(a2_lo, a2_hi)) + *b2.add(g) * xs;
                tot3 += *s3.add(g) * vaddvq_f32(vaddq_f32(a3_lo, a3_hi)) + *b3.add(g) * xs;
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
                let mut alo = vdupq_n_f32(0.0);
                let mut ahi = vdupq_n_f32(0.0);
                for c in 0..2 {
                    let xoff = g * 32 + c * 16;
                    let bytes = vld1q_u8(p.add(xoff));
                    let lo_u8 = vandq_u8(bytes, mask_lo);
                    let hi_u8 = vshrq_n_u8::<4>(bytes);
                    let lo_u16_0 = vmovl_u8(vget_low_u8(lo_u8));
                    let lo_u16_1 = vmovl_u8(vget_high_u8(lo_u8));
                    let hi_u16_0 = vmovl_u8(vget_low_u8(hi_u8));
                    let hi_u16_1 = vmovl_u8(vget_high_u8(hi_u8));
                    alo = vfmaq_f32(
                        alo,
                        vcvtq_f32_u32(vmovl_u16(vget_low_u16(lo_u16_0))),
                        vld1q_f32(pe.add(xoff)),
                    );
                    ahi = vfmaq_f32(
                        ahi,
                        vcvtq_f32_u32(vmovl_u16(vget_low_u16(hi_u16_0))),
                        vld1q_f32(po.add(xoff)),
                    );
                    alo = vfmaq_f32(
                        alo,
                        vcvtq_f32_u32(vmovl_u16(vget_high_u16(lo_u16_0))),
                        vld1q_f32(pe.add(xoff + 4)),
                    );
                    ahi = vfmaq_f32(
                        ahi,
                        vcvtq_f32_u32(vmovl_u16(vget_high_u16(hi_u16_0))),
                        vld1q_f32(po.add(xoff + 4)),
                    );
                    alo = vfmaq_f32(
                        alo,
                        vcvtq_f32_u32(vmovl_u16(vget_low_u16(lo_u16_1))),
                        vld1q_f32(pe.add(xoff + 8)),
                    );
                    ahi = vfmaq_f32(
                        ahi,
                        vcvtq_f32_u32(vmovl_u16(vget_low_u16(hi_u16_1))),
                        vld1q_f32(po.add(xoff + 8)),
                    );
                    alo = vfmaq_f32(
                        alo,
                        vcvtq_f32_u32(vmovl_u16(vget_high_u16(lo_u16_1))),
                        vld1q_f32(pe.add(xoff + 12)),
                    );
                    ahi = vfmaq_f32(
                        ahi,
                        vcvtq_f32_u32(vmovl_u16(vget_high_u16(hi_u16_1))),
                        vld1q_f32(po.add(xoff + 12)),
                    );
                }
                tot += *s.add(g) * vaddvq_f32(vaddq_f32(alo, ahi))
                    + *b.add(g) * *x_gsums.get_unchecked(g);
            }
            if let Some(bv) = bias {
                tot += *bv.get_unchecked(r);
            }
            out[j] = tot;
            j += 1;
        }
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn matvec_q8_64_neon_range(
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
    use std::arch::aarch64::*;
    let n = out.len();
    let mut j = 0;
    unsafe {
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
                let mut a0_0 = vdupq_n_f32(0.0);
                let mut a0_1 = vdupq_n_f32(0.0);
                let mut a1_0 = vdupq_n_f32(0.0);
                let mut a1_1 = vdupq_n_f32(0.0);
                let mut a2_0 = vdupq_n_f32(0.0);
                let mut a2_1 = vdupq_n_f32(0.0);
                let mut a3_0 = vdupq_n_f32(0.0);
                let mut a3_1 = vdupq_n_f32(0.0);

                for c in 0..4 {
                    let off = g * 64 + c * 16;
                    let xv0 = vld1q_f32(px.add(off));
                    let xv1 = vld1q_f32(px.add(off + 4));
                    let xv2 = vld1q_f32(px.add(off + 8));
                    let xv3 = vld1q_f32(px.add(off + 12));

                    macro_rules! accum_q8 {
                        ($ptr:expr, $ac0:ident, $ac1:ident) => {{
                            let b = vld1q_u8($ptr.add(off));
                            let u16_lo = vmovl_u8(vget_low_u8(b));
                            let u16_hi = vmovl_u8(vget_high_u8(b));
                            $ac0 = vfmaq_f32(
                                $ac0,
                                vcvtq_f32_u32(vmovl_u16(vget_low_u16(u16_lo))),
                                xv0,
                            );
                            $ac1 = vfmaq_f32(
                                $ac1,
                                vcvtq_f32_u32(vmovl_u16(vget_high_u16(u16_lo))),
                                xv1,
                            );
                            $ac0 = vfmaq_f32(
                                $ac0,
                                vcvtq_f32_u32(vmovl_u16(vget_low_u16(u16_hi))),
                                xv2,
                            );
                            $ac1 = vfmaq_f32(
                                $ac1,
                                vcvtq_f32_u32(vmovl_u16(vget_high_u16(u16_hi))),
                                xv3,
                            );
                        }};
                    }
                    accum_q8!(p0, a0_0, a0_1);
                    accum_q8!(p1, a1_0, a1_1);
                    accum_q8!(p2, a2_0, a2_1);
                    accum_q8!(p3, a3_0, a3_1);
                }

                let xs = *x_gsums.get_unchecked(g);
                tot0 += *s0.add(g) * vaddvq_f32(vaddq_f32(a0_0, a0_1)) + *b0.add(g) * xs;
                tot1 += *s1.add(g) * vaddvq_f32(vaddq_f32(a1_0, a1_1)) + *b1.add(g) * xs;
                tot2 += *s2.add(g) * vaddvq_f32(vaddq_f32(a2_0, a2_1)) + *b2.add(g) * xs;
                tot3 += *s3.add(g) * vaddvq_f32(vaddq_f32(a3_0, a3_1)) + *b3.add(g) * xs;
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
            let mut acc = dot_q8_64_neon(x, x_gsums, pr, sr, br);
            if let Some(b) = bias {
                acc += *b.get_unchecked(r);
            }
            out[j] = acc;
            j += 1;
        }
    }
}

#[inline]
pub(super) unsafe fn quantize_x_q8_64_neon(
    x: &[f32],
    xq: &mut [i8],
    x_scales: &mut [f32],
    x_gsums: &mut [f32],
) {
    quantize_x_q8_64_neon_raw(
        x,
        xq.as_mut_ptr(),
        x_scales.as_mut_ptr(),
        x_gsums.as_mut_ptr(),
        x_scales.len(),
    );
}

#[inline]
pub(super) unsafe fn quantize_x_q8_64_neon_raw(
    x: &[f32],
    pq: *mut i8,
    x_scales: *mut f32,
    x_gsums: *mut f32,
    ng: usize,
) {
    use std::arch::aarch64::*;
    let px = x.as_ptr();
    for g in 0..ng {
        let base = px.add(g * 64);
        let mut s0 = vdupq_n_f32(0.0);
        let mut s1 = vdupq_n_f32(0.0);
        let mut m0 = vdupq_n_f32(0.0);
        let mut m1 = vdupq_n_f32(0.0);
        for c in 0..8 {
            let v0 = vld1q_f32(base.add(c * 8));
            let v1 = vld1q_f32(base.add(c * 8 + 4));
            s0 = vaddq_f32(s0, v0);
            s1 = vaddq_f32(s1, v1);
            m0 = vmaxq_f32(m0, vabsq_f32(v0));
            m1 = vmaxq_f32(m1, vabsq_f32(v1));
        }
        *x_gsums.add(g) = vaddvq_f32(vaddq_f32(s0, s1));
        let amax = vmaxvq_f32(vmaxq_f32(m0, m1));
        let dst = pq.add(g * 64);
        if amax > 0.0 {
            *x_scales.add(g) = amax / 127.0;
            let vinv = vdupq_n_f32(127.0 / amax);
            let vmin = vdupq_n_s16(-127);
            let vmax = vdupq_n_s16(127);
            for c in 0..4 {
                let b = base.add(c * 16);
                let q0 = vqmovn_s32(vcvtnq_s32_f32(vmulq_f32(vld1q_f32(b), vinv)));
                let q1 = vqmovn_s32(vcvtnq_s32_f32(vmulq_f32(vld1q_f32(b.add(4)), vinv)));
                let q2 = vqmovn_s32(vcvtnq_s32_f32(vmulq_f32(vld1q_f32(b.add(8)), vinv)));
                let q3 = vqmovn_s32(vcvtnq_s32_f32(vmulq_f32(vld1q_f32(b.add(12)), vinv)));
                let s16_lo = vminq_s16(vmaxq_s16(vcombine_s16(q0, q1), vmin), vmax);
                let s16_hi = vminq_s16(vmaxq_s16(vcombine_s16(q2, q3), vmin), vmax);
                let s8 = vcombine_s8(vqmovn_s16(s16_lo), vqmovn_s16(s16_hi));
                vst1q_s8(dst.add(c * 16), s8);
            }
        } else {
            *x_scales.add(g) = 0.0;
            let z = vdupq_n_s8(0);
            for c in 0..4 {
                vst1q_s8(dst.add(c * 16), z);
            }
        }
    }
}

#[target_feature(enable = "dotprod")]
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn matvec_q8_64_sdot_range(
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
    use std::arch::aarch64::*;
    let n = out.len();
    let mut j = 0;
    let flip = vdupq_n_u8(0x80);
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
            let xv0 = vld1q_s8(px.add(off));
            let xv1 = vld1q_s8(px.add(off + 16));
            let xv2 = vld1q_s8(px.add(off + 32));
            let xv3 = vld1q_s8(px.add(off + 48));

            // Interleave 4 rows × 2 independent accumulators so all NEON pipes run at full IPC.
            let mut a0 = vdotq_s32(
                vdupq_n_s32(0),
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p0.add(off)), flip)),
                xv0,
            );
            let mut a1 = vdotq_s32(
                vdupq_n_s32(0),
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p1.add(off)), flip)),
                xv0,
            );
            let mut a2 = vdotq_s32(
                vdupq_n_s32(0),
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p2.add(off)), flip)),
                xv0,
            );
            let mut a3 = vdotq_s32(
                vdupq_n_s32(0),
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p3.add(off)), flip)),
                xv0,
            );

            let mut b0_acc = vdotq_s32(
                vdupq_n_s32(0),
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p0.add(off + 16)), flip)),
                xv1,
            );
            let mut b1_acc = vdotq_s32(
                vdupq_n_s32(0),
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p1.add(off + 16)), flip)),
                xv1,
            );
            let mut b2_acc = vdotq_s32(
                vdupq_n_s32(0),
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p2.add(off + 16)), flip)),
                xv1,
            );
            let mut b3_acc = vdotq_s32(
                vdupq_n_s32(0),
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p3.add(off + 16)), flip)),
                xv1,
            );

            a0 = vdotq_s32(
                a0,
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p0.add(off + 32)), flip)),
                xv2,
            );
            a1 = vdotq_s32(
                a1,
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p1.add(off + 32)), flip)),
                xv2,
            );
            a2 = vdotq_s32(
                a2,
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p2.add(off + 32)), flip)),
                xv2,
            );
            a3 = vdotq_s32(
                a3,
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p3.add(off + 32)), flip)),
                xv2,
            );

            b0_acc = vdotq_s32(
                b0_acc,
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p0.add(off + 48)), flip)),
                xv3,
            );
            b1_acc = vdotq_s32(
                b1_acc,
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p1.add(off + 48)), flip)),
                xv3,
            );
            b2_acc = vdotq_s32(
                b2_acc,
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p2.add(off + 48)), flip)),
                xv3,
            );
            b3_acc = vdotq_s32(
                b3_acc,
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p3.add(off + 48)), flip)),
                xv3,
            );

            let p01 = vpaddq_s32(vaddq_s32(a0, b0_acc), vaddq_s32(a1, b1_acc));
            let p23 = vpaddq_s32(vaddq_s32(a2, b2_acc), vaddq_s32(a3, b3_acc));
            let vd = vcvtq_f32_s32(vpaddq_s32(p01, p23));

            let xs = *x_gsums.get_unchecked(g);
            let sx = *x_scales.get_unchecked(g);
            let xs128 = 128.0 * xs;
            tot0 += *s0.add(g) * (sx * vgetq_lane_f32::<0>(vd) + xs128) + *b0.add(g) * xs;
            tot1 += *s1.add(g) * (sx * vgetq_lane_f32::<1>(vd) + xs128) + *b1.add(g) * xs;
            tot2 += *s2.add(g) * (sx * vgetq_lane_f32::<2>(vd) + xs128) + *b2.add(g) * xs;
            tot3 += *s3.add(g) * (sx * vgetq_lane_f32::<3>(vd) + xs128) + *b3.add(g) * xs;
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
            let mut acc = vdupq_n_s32(0);
            acc = vdotq_s32(
                acc,
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p.add(off)), flip)),
                vld1q_s8(px.add(off)),
            );
            acc = vdotq_s32(
                acc,
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p.add(off + 16)), flip)),
                vld1q_s8(px.add(off + 16)),
            );
            acc = vdotq_s32(
                acc,
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p.add(off + 32)), flip)),
                vld1q_s8(px.add(off + 32)),
            );
            acc = vdotq_s32(
                acc,
                vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p.add(off + 48)), flip)),
                vld1q_s8(px.add(off + 48)),
            );
            let xs = *x_gsums.get_unchecked(g);
            let sx = *x_scales.get_unchecked(g);
            tot += *s.add(g) * (sx * (vaddvq_s32(acc) as f32) + 128.0 * xs) + *b.add(g) * xs;
        }
        if let Some(bv) = bias {
            tot += *bv.get_unchecked(r);
        }
        out[j] = tot;
        j += 1;
    }
}

#[target_feature(enable = "dotprod")]
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn matmul_small_t_q8_64_sdot_range(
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
    use std::arch::aarch64::*;
    debug_assert!((2..8).contains(&t));
    let flip = vdupq_n_u8(0x80);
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

        let mut tot = [[0.0f32; 4]; 7];
        for g in 0..ng {
            let off = g * 64;
            let w0_0 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p0.add(off)), flip));
            let w0_1 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p0.add(off + 16)), flip));
            let w0_2 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p0.add(off + 32)), flip));
            let w0_3 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p0.add(off + 48)), flip));

            let w1_0 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p1.add(off)), flip));
            let w1_1 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p1.add(off + 16)), flip));
            let w1_2 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p1.add(off + 32)), flip));
            let w1_3 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p1.add(off + 48)), flip));

            let w2_0 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p2.add(off)), flip));
            let w2_1 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p2.add(off + 16)), flip));
            let w2_2 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p2.add(off + 32)), flip));
            let w2_3 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p2.add(off + 48)), flip));

            let w3_0 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p3.add(off)), flip));
            let w3_1 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p3.add(off + 16)), flip));
            let w3_2 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p3.add(off + 32)), flip));
            let w3_3 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p3.add(off + 48)), flip));

            let sc0 = *s0.add(g);
            let sc1 = *s1.add(g);
            let sc2 = *s2.add(g);
            let sc3 = *s3.add(g);
            let qb0 = *b0.add(g);
            let qb1 = *b1.add(g);
            let qb2 = *b2.add(g);
            let qb3 = *b3.add(g);

            for (ti, acc) in tot.iter_mut().enumerate().take(t) {
                let xptr = px.add(ti * in_dim + off);
                let xv0 = vld1q_s8(xptr);
                let xv1 = vld1q_s8(xptr.add(16));
                let xv2 = vld1q_s8(xptr.add(32));
                let xv3 = vld1q_s8(xptr.add(48));

                let mut a0 = vdotq_s32(vdupq_n_s32(0), w0_0, xv0);
                let mut a1 = vdotq_s32(vdupq_n_s32(0), w1_0, xv0);
                let mut a2 = vdotq_s32(vdupq_n_s32(0), w2_0, xv0);
                let mut a3 = vdotq_s32(vdupq_n_s32(0), w3_0, xv0);

                let mut b0a = vdotq_s32(vdupq_n_s32(0), w0_1, xv1);
                let mut b1a = vdotq_s32(vdupq_n_s32(0), w1_1, xv1);
                let mut b2a = vdotq_s32(vdupq_n_s32(0), w2_1, xv1);
                let mut b3a = vdotq_s32(vdupq_n_s32(0), w3_1, xv1);

                a0 = vdotq_s32(a0, w0_2, xv2);
                a1 = vdotq_s32(a1, w1_2, xv2);
                a2 = vdotq_s32(a2, w2_2, xv2);
                a3 = vdotq_s32(a3, w3_2, xv2);

                b0a = vdotq_s32(b0a, w0_3, xv3);
                b1a = vdotq_s32(b1a, w1_3, xv3);
                b2a = vdotq_s32(b2a, w2_3, xv3);
                b3a = vdotq_s32(b3a, w3_3, xv3);

                let xs = *xg_all.get_unchecked(ti * ng + g);
                let sx = *xs_all.get_unchecked(ti * ng + g);
                let xs128 = 128.0 * xs;
                acc[0] += sc0 * (sx * (vaddvq_s32(vaddq_s32(a0, b0a)) as f32) + xs128) + qb0 * xs;
                acc[1] += sc1 * (sx * (vaddvq_s32(vaddq_s32(a1, b1a)) as f32) + xs128) + qb1 * xs;
                acc[2] += sc2 * (sx * (vaddvq_s32(vaddq_s32(a2, b2a)) as f32) + xs128) + qb2 * xs;
                acc[3] += sc3 * (sx * (vaddvq_s32(vaddq_s32(a3, b3a)) as f32) + xs128) + qb3 * xs;
            }
        }

        let bv0 = bias.map_or(0.0, |bs| *bs.get_unchecked(r));
        let bv1 = bias.map_or(0.0, |bs| *bs.get_unchecked(r + 1));
        let bv2 = bias.map_or(0.0, |bs| *bs.get_unchecked(r + 2));
        let bv3 = bias.map_or(0.0, |bs| *bs.get_unchecked(r + 3));
        for (ti, acc) in tot.iter().enumerate().take(t) {
            let dst = out_ptr.add(ti * out_dim + r);
            *dst = acc[0] + bv0;
            *dst.add(1) = acc[1] + bv1;
            *dst.add(2) = acc[2] + bv2;
            *dst.add(3) = acc[3] + bv3;
        }
        r += 4;
    }

    while r < r_end {
        let rr = row_start + r;
        let p = pp_base.add(rr * in_dim);
        let s = ps_base.add(rr * ng);
        let b = pb_base.add(rr * ng);
        let mut tot = [0.0f32; 7];
        for g in 0..ng {
            let off = g * 64;
            let w0 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p.add(off)), flip));
            let w1 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p.add(off + 16)), flip));
            let w2 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p.add(off + 32)), flip));
            let w3 = vreinterpretq_s8_u8(veorq_u8(vld1q_u8(p.add(off + 48)), flip));
            let sc = *s.add(g);
            let qb = *b.add(g);
            for (ti, slot) in tot.iter_mut().enumerate().take(t) {
                let xptr = px.add(ti * in_dim + off);
                let mut acc = vdotq_s32(vdupq_n_s32(0), w0, vld1q_s8(xptr));
                acc = vdotq_s32(acc, w1, vld1q_s8(xptr.add(16)));
                acc = vdotq_s32(acc, w2, vld1q_s8(xptr.add(32)));
                acc = vdotq_s32(acc, w3, vld1q_s8(xptr.add(48)));
                let xs = *xg_all.get_unchecked(ti * ng + g);
                let sx = *xs_all.get_unchecked(ti * ng + g);
                *slot += sc * (sx * (vaddvq_s32(acc) as f32) + 128.0 * xs) + qb * xs;
            }
        }
        let bv = bias.map_or(0.0, |bs| *bs.get_unchecked(r));
        for (ti, &slot) in tot.iter().enumerate().take(t) {
            *out_ptr.add(ti * out_dim + r) = slot + bv;
        }
        r += 1;
    }
}

#[inline]
#[allow(clippy::excessive_precision)]
pub(super) unsafe fn exp_f32_neon(
    x: std::arch::aarch64::float32x4_t,
) -> std::arch::aarch64::float32x4_t {
    use std::arch::aarch64::*;
    let x = vminq_f32(vmaxq_f32(x, vdupq_n_f32(-87.33654)), vdupq_n_f32(88.72284));
    let log2e = vdupq_n_f32(std::f32::consts::LOG2_E);
    let n = vrndnq_f32(vmulq_f32(x, log2e));
    let r = vfmsq_f32(x, n, vdupq_n_f32(0.693145751953125));
    let r = vfmsq_f32(r, n, vdupq_n_f32(1.428606765330187e-6));
    let mut p = vdupq_n_f32(0.0013888889);
    p = vfmaq_f32(vdupq_n_f32(0.008333334), p, r);
    p = vfmaq_f32(vdupq_n_f32(0.041666668), p, r);
    p = vfmaq_f32(vdupq_n_f32(0.16666667), p, r);
    p = vfmaq_f32(vdupq_n_f32(0.5), p, r);
    p = vfmaq_f32(vdupq_n_f32(1.0), p, r);
    p = vfmaq_f32(vdupq_n_f32(1.0), p, r);
    let ni = vaddq_s32(vcvtq_s32_f32(n), vdupq_n_s32(127));
    let pow2n = vreinterpretq_f32_s32(vshlq_n_s32::<23>(ni));
    vmulq_f32(p, pow2n)
}

#[inline]
#[allow(clippy::excessive_precision)]
pub(super) unsafe fn gelu_exact_neon_slice(x: &mut [f32]) {
    use std::arch::aarch64::*;
    let n = x.len();
    let px = x.as_mut_ptr();
    let inv_sqrt2 = vdupq_n_f32(std::f32::consts::FRAC_1_SQRT_2);
    let c_p = vdupq_n_f32(0.3275911);
    let a1 = vdupq_n_f32(0.254829592);
    let a2 = vdupq_n_f32(-0.284496736);
    let a3 = vdupq_n_f32(1.421413741);
    let a4 = vdupq_n_f32(-1.453152027);
    let a5 = vdupq_n_f32(1.061405429);
    let one = vdupq_n_f32(1.0);
    let half = vdupq_n_f32(0.5);
    let sign_mask = vdupq_n_u32(0x8000_0000);
    let mut i = 0;
    while i + 4 <= n {
        let vx = vld1q_f32(px.add(i));
        let z = vmulq_f32(vx, inv_sqrt2);
        let az = vabsq_f32(z);
        let t = vdivq_f32(one, vfmaq_f32(one, c_p, az));
        let mut poly = vfmaq_f32(a4, a5, t);
        poly = vfmaq_f32(a3, poly, t);
        poly = vfmaq_f32(a2, poly, t);
        poly = vfmaq_f32(a1, poly, t);
        let e = exp_f32_neon(vnegq_f32(vmulq_f32(az, az)));
        let y_abs = vsubq_f32(one, vmulq_f32(vmulq_f32(poly, t), e));
        // Copy sign of z onto y_abs
        let sign_bits = vandq_u32(vreinterpretq_u32_f32(z), sign_mask);
        let erf_z = vreinterpretq_f32_u32(vorrq_u32(vreinterpretq_u32_f32(y_abs), sign_bits));
        let res = vmulq_f32(vmulq_f32(half, vx), vaddq_f32(one, erf_z));
        vst1q_f32(px.add(i), res);
        i += 4;
    }
    while i < n {
        *px.add(i) = gelu_exact(*px.add(i));
        i += 1;
    }
}

#[inline]
pub(super) unsafe fn vocos_polar_to_complex_neon(
    log_mag: &[f32],
    phase: &[f32],
    log_min: f32,
    log_max: f32,
    out_re_im: &mut [f32],
) {
    use std::arch::aarch64::*;
    let n = log_mag.len();
    let plm = log_mag.as_ptr();
    let pph = phase.as_ptr();
    let pout = out_re_im.as_mut_ptr();

    let vmin = vdupq_n_f32(log_min);
    let vmax = vdupq_n_f32(log_max);
    let inv_pi2 = vdupq_n_f32(std::f32::consts::FRAC_2_PI);
    let pi2_hi = vdupq_n_f32(f32::from_bits(0x3fc9_0fda));
    let pi2_lo = vdupq_n_f32(7.549_789_4e-8);
    let s1 = vdupq_n_f32(-1.666_665_5e-1);
    let s2 = vdupq_n_f32(8.332_161e-3);
    let s3 = vdupq_n_f32(-1.951_529_6e-4);
    let c1 = vdupq_n_f32(-0.5);
    let c2 = vdupq_n_f32(4.166_664_6e-2);
    let c3 = vdupq_n_f32(-1.388_731_6e-3);
    let c4 = vdupq_n_f32(2.443_315_7e-5);
    let one = vdupq_n_f32(1.0);
    let i_one = vdupq_n_s32(1);
    let i_two = vdupq_n_s32(2);
    let sign_mask = vdupq_n_u32(0x8000_0000);

    let mut i = 0;
    while i + 4 <= n {
        let lm = vminq_f32(vmaxq_f32(vld1q_f32(plm.add(i)), vmin), vmax);
        let mag = exp_f32_neon(lm);

        let ph = vld1q_f32(pph.add(i));
        let q = vrndnq_f32(vmulq_f32(ph, inv_pi2));
        let qi = vcvtq_s32_f32(q);
        let r = vfmsq_f32(vfmsq_f32(ph, q, pi2_hi), q, pi2_lo);
        let r2 = vmulq_f32(r, r);

        let sp = vfmaq_f32(s1, r2, vfmaq_f32(s2, r2, s3));
        let sin_r = vfmaq_f32(r, vmulq_f32(r, r2), sp);
        let cp = vfmaq_f32(c1, r2, vfmaq_f32(c2, r2, vfmaq_f32(c3, r2, c4)));
        let cos_r = vfmaq_f32(one, r2, cp);

        let swap = vtstq_s32(qi, i_one);
        let s_raw = vbslq_f32(swap, cos_r, sin_r);
        let c_raw = vbslq_f32(swap, sin_r, cos_r);

        let neg_s = vandq_u32(vtstq_s32(qi, i_two), sign_mask);
        let neg_c = vandq_u32(vtstq_s32(vaddq_s32(qi, i_one), i_two), sign_mask);
        let sin_p = vreinterpretq_f32_u32(veorq_u32(vreinterpretq_u32_f32(s_raw), neg_s));
        let cos_p = vreinterpretq_f32_u32(veorq_u32(vreinterpretq_u32_f32(c_raw), neg_c));

        let re = vmulq_f32(mag, cos_p);
        let im = vmulq_f32(mag, sin_p);
        vst2q_f32(pout.add(2 * i), float32x4x2_t(re, im));
        i += 4;
    }
    while i < n {
        let mag = (*plm.add(i)).clamp(log_min, log_max).exp();
        let (sin_p, cos_p) = (*pph.add(i)).sin_cos();
        *pout.add(2 * i) = mag * cos_p;
        *pout.add(2 * i + 1) = mag * sin_p;
        i += 1;
    }
}

#[inline]
pub(super) unsafe fn compute_group_sums_64_neon(x: &[f32], out: &mut [f32]) {
    use std::arch::aarch64::*;
    let px = x.as_ptr();
    for (g, dst) in out.iter_mut().enumerate() {
        let b = px.add(g * 64);
        let mut a0 = vld1q_f32(b);
        let mut a1 = vld1q_f32(b.add(4));
        let mut a2 = vld1q_f32(b.add(8));
        let mut a3 = vld1q_f32(b.add(12));
        for c in 1..4 {
            let p = b.add(c * 16);
            a0 = vaddq_f32(a0, vld1q_f32(p));
            a1 = vaddq_f32(a1, vld1q_f32(p.add(4)));
            a2 = vaddq_f32(a2, vld1q_f32(p.add(8)));
            a3 = vaddq_f32(a3, vld1q_f32(p.add(12)));
        }
        *dst = vaddvq_f32(vaddq_f32(vaddq_f32(a0, a1), vaddq_f32(a2, a3)));
    }
}

#[inline]
pub(super) unsafe fn add_bias_rows_neon(
    out: &mut [f32],
    t: usize,
    out_dim: usize,
    r0: usize,
    nb: usize,
    bias: &[f32],
) {
    use std::arch::aarch64::*;
    let pb = bias.as_ptr().add(r0);
    for ti in 0..t {
        let po = out.as_mut_ptr().add(ti * out_dim + r0);
        let mut c = 0;
        while c + 4 <= nb {
            let v = vaddq_f32(vld1q_f32(po.add(c)), vld1q_f32(pb.add(c)));
            vst1q_f32(po.add(c), v);
            c += 4;
        }
        while c < nb {
            *po.add(c) += *pb.add(c);
            c += 1;
        }
    }
}

#[inline]
pub(super) unsafe fn axpy_f32_neon(dst: &mut [f32], src: &[f32], alpha: f32) {
    use std::arch::aarch64::*;
    let n = dst.len();
    let pd = dst.as_mut_ptr();
    let ps = src.as_ptr();
    let va = vdupq_n_f32(alpha);
    let mut i = 0;
    while i + 16 <= n {
        vst1q_f32(
            pd.add(i),
            vfmaq_f32(vld1q_f32(pd.add(i)), vld1q_f32(ps.add(i)), va),
        );
        vst1q_f32(
            pd.add(i + 4),
            vfmaq_f32(vld1q_f32(pd.add(i + 4)), vld1q_f32(ps.add(i + 4)), va),
        );
        vst1q_f32(
            pd.add(i + 8),
            vfmaq_f32(vld1q_f32(pd.add(i + 8)), vld1q_f32(ps.add(i + 8)), va),
        );
        vst1q_f32(
            pd.add(i + 12),
            vfmaq_f32(vld1q_f32(pd.add(i + 12)), vld1q_f32(ps.add(i + 12)), va),
        );
        i += 16;
    }
    while i + 4 <= n {
        vst1q_f32(
            pd.add(i),
            vfmaq_f32(vld1q_f32(pd.add(i)), vld1q_f32(ps.add(i)), va),
        );
        i += 4;
    }
    while i < n {
        *pd.add(i) += *ps.add(i) * alpha;
        i += 1;
    }
}

#[inline]
pub(super) unsafe fn fma_slice_f32_neon(dst: &mut [f32], src: &[f32], w: &[f32]) {
    use std::arch::aarch64::*;
    let n = dst.len();
    let pd = dst.as_mut_ptr();
    let ps = src.as_ptr();
    let pw = w.as_ptr();
    let mut i = 0;
    while i + 16 <= n {
        vst1q_f32(
            pd.add(i),
            vfmaq_f32(
                vld1q_f32(pd.add(i)),
                vld1q_f32(ps.add(i)),
                vld1q_f32(pw.add(i)),
            ),
        );
        vst1q_f32(
            pd.add(i + 4),
            vfmaq_f32(
                vld1q_f32(pd.add(i + 4)),
                vld1q_f32(ps.add(i + 4)),
                vld1q_f32(pw.add(i + 4)),
            ),
        );
        vst1q_f32(
            pd.add(i + 8),
            vfmaq_f32(
                vld1q_f32(pd.add(i + 8)),
                vld1q_f32(ps.add(i + 8)),
                vld1q_f32(pw.add(i + 8)),
            ),
        );
        vst1q_f32(
            pd.add(i + 12),
            vfmaq_f32(
                vld1q_f32(pd.add(i + 12)),
                vld1q_f32(ps.add(i + 12)),
                vld1q_f32(pw.add(i + 12)),
            ),
        );
        i += 16;
    }
    while i + 4 <= n {
        vst1q_f32(
            pd.add(i),
            vfmaq_f32(
                vld1q_f32(pd.add(i)),
                vld1q_f32(ps.add(i)),
                vld1q_f32(pw.add(i)),
            ),
        );
        i += 4;
    }
    while i < n {
        *pd.add(i) += *ps.add(i) * *pw.add(i);
        i += 1;
    }
}

#[inline]
pub(super) unsafe fn fma_residual_inplace_neon(out: &mut [f32], res: &[f32], gamma: &[f32]) {
    use std::arch::aarch64::*;
    let n = out.len();
    let po = out.as_mut_ptr();
    let pr = res.as_ptr();
    let pg = gamma.as_ptr();
    let mut i = 0;
    while i + 8 <= n {
        vst1q_f32(
            po.add(i),
            vfmaq_f32(
                vld1q_f32(pr.add(i)),
                vld1q_f32(po.add(i)),
                vld1q_f32(pg.add(i)),
            ),
        );
        vst1q_f32(
            po.add(i + 4),
            vfmaq_f32(
                vld1q_f32(pr.add(i + 4)),
                vld1q_f32(po.add(i + 4)),
                vld1q_f32(pg.add(i + 4)),
            ),
        );
        i += 8;
    }
    while i < n {
        *po.add(i) = *pr.add(i) + *po.add(i) * *pg.add(i);
        i += 1;
    }
}

#[inline]
pub(super) unsafe fn dequant_q4_64_row_neon(
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
    out: &mut [f32],
) {
    use std::arch::aarch64::*;
    let ng = scales.len();
    let mask_lo = vdupq_n_u8(0x0F);
    let pp = packed.as_ptr();
    let pd = out.as_mut_ptr();
    for g in 0..ng {
        let vs = vdupq_n_f32(*scales.get_unchecked(g));
        let vb = vdupq_n_f32(*qbiases.get_unchecked(g));
        for c in 0..2 {
            let bytes = vld1q_u8(pp.add(g * 32 + c * 16));
            let lo_u8 = vandq_u8(bytes, mask_lo);
            let hi_u8 = vshrq_n_u8::<4>(bytes);
            let lo_u16_0 = vmovl_u8(vget_low_u8(lo_u8));
            let lo_u16_1 = vmovl_u8(vget_high_u8(lo_u8));
            let hi_u16_0 = vmovl_u8(vget_low_u8(hi_u8));
            let hi_u16_1 = vmovl_u8(vget_high_u8(hi_u8));
            let dst = pd.add(g * 64 + c * 32);

            let e0 = vfmaq_f32(vb, vcvtq_f32_u32(vmovl_u16(vget_low_u16(lo_u16_0))), vs);
            let o0 = vfmaq_f32(vb, vcvtq_f32_u32(vmovl_u16(vget_low_u16(hi_u16_0))), vs);
            vst2q_f32(dst, float32x4x2_t(e0, o0));

            let e1 = vfmaq_f32(vb, vcvtq_f32_u32(vmovl_u16(vget_high_u16(lo_u16_0))), vs);
            let o1 = vfmaq_f32(vb, vcvtq_f32_u32(vmovl_u16(vget_high_u16(hi_u16_0))), vs);
            vst2q_f32(dst.add(8), float32x4x2_t(e1, o1));

            let e2 = vfmaq_f32(vb, vcvtq_f32_u32(vmovl_u16(vget_low_u16(lo_u16_1))), vs);
            let o2 = vfmaq_f32(vb, vcvtq_f32_u32(vmovl_u16(vget_low_u16(hi_u16_1))), vs);
            vst2q_f32(dst.add(16), float32x4x2_t(e2, o2));

            let e3 = vfmaq_f32(vb, vcvtq_f32_u32(vmovl_u16(vget_high_u16(lo_u16_1))), vs);
            let o3 = vfmaq_f32(vb, vcvtq_f32_u32(vmovl_u16(vget_high_u16(hi_u16_1))), vs);
            vst2q_f32(dst.add(24), float32x4x2_t(e3, o3));
        }
    }
}

#[inline]
pub(super) unsafe fn dequant_q8_64_row_neon(
    packed: &[u8],
    scales: &[f32],
    qbiases: &[f32],
    out: &mut [f32],
) {
    use std::arch::aarch64::*;
    let ng = scales.len();
    let pp = packed.as_ptr();
    let pd = out.as_mut_ptr();
    for g in 0..ng {
        let vs = vdupq_n_f32(*scales.get_unchecked(g));
        let vb = vdupq_n_f32(*qbiases.get_unchecked(g));
        for c in 0..4 {
            let b = vld1q_u8(pp.add(g * 64 + c * 16));
            let u16_lo = vmovl_u8(vget_low_u8(b));
            let u16_hi = vmovl_u8(vget_high_u8(b));
            let dst = pd.add(g * 64 + c * 16);
            vst1q_f32(
                dst,
                vfmaq_f32(vb, vcvtq_f32_u32(vmovl_u16(vget_low_u16(u16_lo))), vs),
            );
            vst1q_f32(
                dst.add(4),
                vfmaq_f32(vb, vcvtq_f32_u32(vmovl_u16(vget_high_u16(u16_lo))), vs),
            );
            vst1q_f32(
                dst.add(8),
                vfmaq_f32(vb, vcvtq_f32_u32(vmovl_u16(vget_low_u16(u16_hi))), vs),
            );
            vst1q_f32(
                dst.add(12),
                vfmaq_f32(vb, vcvtq_f32_u32(vmovl_u16(vget_high_u16(u16_hi))), vs),
            );
        }
    }
}

#[inline]
pub(super) unsafe fn rms_norm_scale_neon(x: &[f32], weight: &[f32], inv: f32, out: &mut [f32]) {
    use std::arch::aarch64::*;
    let n = x.len();
    let px = x.as_ptr();
    let pw = weight.as_ptr();
    let po = out.as_mut_ptr();
    let vinv = vdupq_n_f32(inv);
    let mut i = 0;
    while i + 16 <= n {
        vst1q_f32(
            po.add(i),
            vmulq_f32(vmulq_f32(vld1q_f32(px.add(i)), vinv), vld1q_f32(pw.add(i))),
        );
        vst1q_f32(
            po.add(i + 4),
            vmulq_f32(
                vmulq_f32(vld1q_f32(px.add(i + 4)), vinv),
                vld1q_f32(pw.add(i + 4)),
            ),
        );
        vst1q_f32(
            po.add(i + 8),
            vmulq_f32(
                vmulq_f32(vld1q_f32(px.add(i + 8)), vinv),
                vld1q_f32(pw.add(i + 8)),
            ),
        );
        vst1q_f32(
            po.add(i + 12),
            vmulq_f32(
                vmulq_f32(vld1q_f32(px.add(i + 12)), vinv),
                vld1q_f32(pw.add(i + 12)),
            ),
        );
        i += 16;
    }
    while i + 4 <= n {
        vst1q_f32(
            po.add(i),
            vmulq_f32(vmulq_f32(vld1q_f32(px.add(i)), vinv), vld1q_f32(pw.add(i))),
        );
        i += 4;
    }
    while i < n {
        *po.add(i) = *px.add(i) * inv * *pw.add(i);
        i += 1;
    }
}

#[inline]
pub(super) unsafe fn rms_norm_inplace_scale_neon(x: &mut [f32], weight: &[f32], inv: f32) {
    use std::arch::aarch64::*;
    let n = x.len();
    let px = x.as_mut_ptr();
    let pw = weight.as_ptr();
    let vinv = vdupq_n_f32(inv);
    let mut i = 0;
    while i + 8 <= n {
        vst1q_f32(
            px.add(i),
            vmulq_f32(vmulq_f32(vld1q_f32(px.add(i)), vinv), vld1q_f32(pw.add(i))),
        );
        vst1q_f32(
            px.add(i + 4),
            vmulq_f32(
                vmulq_f32(vld1q_f32(px.add(i + 4)), vinv),
                vld1q_f32(pw.add(i + 4)),
            ),
        );
        i += 8;
    }
    while i < n {
        *px.add(i) = *px.add(i) * inv * *pw.add(i);
        i += 1;
    }
}

#[inline]
pub(super) unsafe fn mean_and_inv_std_neon(x: &[f32], eps: f32) -> (f32, f32) {
    use std::arch::aarch64::*;
    let n = x.len();
    let px = x.as_ptr();
    let mut s0 = vdupq_n_f32(0.0);
    let mut s1 = vdupq_n_f32(0.0);
    let mut i = 0;
    while i + 8 <= n {
        s0 = vaddq_f32(s0, vld1q_f32(px.add(i)));
        s1 = vaddq_f32(s1, vld1q_f32(px.add(i + 4)));
        i += 8;
    }
    let mut sum = vaddvq_f32(vaddq_f32(s0, s1));
    while i < n {
        sum += *px.add(i);
        i += 1;
    }
    let mean = sum / (n as f32);
    let vmean = vdupq_n_f32(mean);
    let mut v0 = vdupq_n_f32(0.0);
    let mut v1 = vdupq_n_f32(0.0);
    i = 0;
    while i + 8 <= n {
        let d0 = vsubq_f32(vld1q_f32(px.add(i)), vmean);
        let d1 = vsubq_f32(vld1q_f32(px.add(i + 4)), vmean);
        v0 = vfmaq_f32(v0, d0, d0);
        v1 = vfmaq_f32(v1, d1, d1);
        i += 8;
    }
    let mut var = vaddvq_f32(vaddq_f32(v0, v1));
    while i < n {
        let d = *px.add(i) - mean;
        var += d * d;
        i += 1;
    }
    (mean, 1.0 / (var / (n as f32) + eps).sqrt())
}

#[inline]
pub(super) unsafe fn layer_norm_neon(
    x: &[f32],
    weight: &[f32],
    bias: &[f32],
    mean: f32,
    inv: f32,
    out: &mut [f32],
) {
    use std::arch::aarch64::*;
    let n = x.len();
    let px = x.as_ptr();
    let pw = weight.as_ptr();
    let pb = bias.as_ptr();
    let po = out.as_mut_ptr();
    let vmean = vdupq_n_f32(mean);
    let vinv = vdupq_n_f32(inv);
    let mut i = 0;
    while i + 8 <= n {
        let d0 = vmulq_f32(vsubq_f32(vld1q_f32(px.add(i)), vmean), vinv);
        let d1 = vmulq_f32(vsubq_f32(vld1q_f32(px.add(i + 4)), vmean), vinv);
        vst1q_f32(
            po.add(i),
            vfmaq_f32(vld1q_f32(pb.add(i)), d0, vld1q_f32(pw.add(i))),
        );
        vst1q_f32(
            po.add(i + 4),
            vfmaq_f32(vld1q_f32(pb.add(i + 4)), d1, vld1q_f32(pw.add(i + 4))),
        );
        i += 8;
    }
    while i < n {
        *po.add(i) = (*px.add(i) - mean) * inv * *pw.add(i) + *pb.add(i);
        i += 1;
    }
}

#[inline]
pub(super) unsafe fn layer_norm_no_affine_neon(x: &[f32], mean: f32, inv: f32, out: &mut [f32]) {
    use std::arch::aarch64::*;
    let n = x.len();
    let px = x.as_ptr();
    let po = out.as_mut_ptr();
    let vmean = vdupq_n_f32(mean);
    let vinv = vdupq_n_f32(inv);
    let mut i = 0;
    while i + 8 <= n {
        vst1q_f32(
            po.add(i),
            vmulq_f32(vsubq_f32(vld1q_f32(px.add(i)), vmean), vinv),
        );
        vst1q_f32(
            po.add(i + 4),
            vmulq_f32(vsubq_f32(vld1q_f32(px.add(i + 4)), vmean), vinv),
        );
        i += 8;
    }
    while i < n {
        *po.add(i) = (*px.add(i) - mean) * inv;
        i += 1;
    }
}

#[inline]
pub(super) unsafe fn silu_inplace_neon(x: &mut [f32]) {
    use std::arch::aarch64::*;
    let n = x.len();
    let px = x.as_mut_ptr();
    let one = vdupq_n_f32(1.0);
    let mut i = 0;
    while i + 4 <= n {
        let v = vld1q_f32(px.add(i));
        let s = vdivq_f32(v, vaddq_f32(one, exp_f32_neon(vnegq_f32(v))));
        vst1q_f32(px.add(i), s);
        i += 4;
    }
    while i < n {
        *px.add(i) = silu(*px.add(i));
        i += 1;
    }
}

#[inline]
pub(super) unsafe fn silu_mul_slice_neon(gate: &[f32], up: &[f32], out: &mut [f32]) {
    use std::arch::aarch64::*;
    let n = out.len();
    let pg = gate.as_ptr();
    let pu = up.as_ptr();
    let po = out.as_mut_ptr();
    let one = vdupq_n_f32(1.0);
    let mut i = 0;
    while i + 4 <= n {
        let g = vld1q_f32(pg.add(i));
        let u = vld1q_f32(pu.add(i));
        let s = vdivq_f32(g, vaddq_f32(one, exp_f32_neon(vnegq_f32(g))));
        vst1q_f32(po.add(i), vmulq_f32(s, u));
        i += 4;
    }
    while i < n {
        *po.add(i) = silu(*pg.add(i)) * *pu.add(i);
        i += 1;
    }
}

#[inline]
pub(super) unsafe fn sigmoid_mul_inplace_neon(out: &mut [f32], gate: &[f32]) {
    use std::arch::aarch64::*;
    let n = out.len();
    let po = out.as_mut_ptr();
    let pg = gate.as_ptr();
    let one = vdupq_n_f32(1.0);
    let mut i = 0;
    while i + 4 <= n {
        let o = vld1q_f32(po.add(i));
        let g = vld1q_f32(pg.add(i));
        let sig = vdivq_f32(one, vaddq_f32(one, exp_f32_neon(vnegq_f32(g))));
        vst1q_f32(po.add(i), vmulq_f32(o, sig));
        i += 4;
    }
    while i < n {
        *po.add(i) *= sigmoid(*pg.add(i));
        i += 1;
    }
}

#[inline]
pub(super) unsafe fn add_slice_inplace_neon(dst: &mut [f32], src: &[f32]) {
    use std::arch::aarch64::*;
    let n = dst.len();
    let pd = dst.as_mut_ptr();
    let ps = src.as_ptr();
    let mut i = 0;
    while i + 8 <= n {
        vst1q_f32(
            pd.add(i),
            vaddq_f32(vld1q_f32(pd.add(i)), vld1q_f32(ps.add(i))),
        );
        vst1q_f32(
            pd.add(i + 4),
            vaddq_f32(vld1q_f32(pd.add(i + 4)), vld1q_f32(ps.add(i + 4))),
        );
        i += 8;
    }
    while i < n {
        *pd.add(i) += *ps.add(i);
        i += 1;
    }
}

#[inline]
pub(super) unsafe fn apply_partial_rope_precomputed_neon(
    vec: &mut [f32],
    cos: &[f32],
    sin: &[f32],
) {
    use std::arch::aarch64::*;
    let n = cos.len();
    let pv = vec.as_mut_ptr();
    let pc = cos.as_ptr();
    let ps = sin.as_ptr();
    let mut k = 0;
    while k + 4 <= n {
        let pair = vld2q_f32(pv.add(2 * k));
        let vc = vld1q_f32(pc.add(k));
        let vs = vld1q_f32(ps.add(k));
        let y0 = vfmsq_f32(vmulq_f32(pair.0, vc), pair.1, vs);
        let y1 = vfmaq_f32(vmulq_f32(pair.1, vc), pair.0, vs);
        vst2q_f32(pv.add(2 * k), float32x4x2_t(y0, y1));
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

#[inline]
pub(super) unsafe fn softmax_inplace_neon(scores: &mut [f32]) {
    use std::arch::aarch64::*;
    let n = scores.len();
    let p = scores.as_mut_ptr();
    let mut vmax = vdupq_n_f32(f32::NEG_INFINITY);
    let mut i = 0;
    while i + 4 <= n {
        vmax = vmaxq_f32(vmax, vld1q_f32(p.add(i)));
        i += 4;
    }
    let mut max_v = vmaxvq_f32(vmax);
    while i < n {
        let s = *p.add(i);
        if s > max_v {
            max_v = s;
        }
        i += 1;
    }
    let vm = vdupq_n_f32(max_v);
    let mut vsum = vdupq_n_f32(0.0);
    i = 0;
    while i + 4 <= n {
        let e = exp_f32_neon(vsubq_f32(vld1q_f32(p.add(i)), vm));
        vst1q_f32(p.add(i), e);
        vsum = vaddq_f32(vsum, e);
        i += 4;
    }
    let mut sum = vaddvq_f32(vsum);
    while i < n {
        let e = (*p.add(i) - max_v).exp();
        *p.add(i) = e;
        sum += e;
        i += 1;
    }
    let inv = 1.0 / sum;
    let vinv = vdupq_n_f32(inv);
    i = 0;
    while i + 4 <= n {
        vst1q_f32(p.add(i), vmulq_f32(vld1q_f32(p.add(i)), vinv));
        i += 4;
    }
    while i < n {
        *p.add(i) *= inv;
        i += 1;
    }
}
