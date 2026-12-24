//! Shared native and browser WebGPU inference. Prefix attention is batched
//! across tokens. Autoregressive frames share a command encoder until a
//! streaming boundary, where EOS is checked before committing vocoder state.

use crate::model::{GenParams, GenStats, PokkaModel, SimpleRng, Timer};
use crate::ops::{LinearWeights, QLinear};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

mod vocos;
const BATCH: usize = 8;

const WGSL_SHADERS: &str = r#"
struct GemvParams {
    in_dim: u32,
    out_dim: u32,
    n_groups: u32,
    has_bias: u32,
}

@group(0) @binding(0) var<uniform> gp: GemvParams;
@group(0) @binding(1) var<storage, read> x_in: array<f32>;
@group(0) @binding(2) var<storage, read> w_packed: array<u32>;
@group(0) @binding(3) var<storage, read> w_scales: array<f32>;
@group(0) @binding(4) var<storage, read> w_qbiases: array<f32>;
@group(0) @binding(5) var<storage, read> w_bias: array<f32>;
@group(0) @binding(6) var<storage, read_write> y_out: array<f32>;

var<workgroup> smem: array<f32, 64>;

// 4 rows per workgroup, 16 threads per row (each thread processes 4 elements per 64-element group).
@compute @workgroup_size(16, 4)
fn q4_gemv(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let row = wg.x * 4u + lid.y;
    let tx = lid.x; // 0..16 -> 4 elements [4*tx .. 4*tx+3] within each 64-element group
    let sm_idx = lid.y * 16u + tx;
    var acc: f32 = 0.0;
    if (row < gp.out_dim) {
        let ng = gp.n_groups;
        let row_words = ng * 8u;
        let word_in_grp = tx >> 1u;      // 0..8
        let half_shift = (tx & 1u) * 16u; // 0 or 16
        let w_row_base = row * row_words;
        let s_row_base = row * ng;
        for (var g: u32 = 0u; g < ng; g = g + 1u) {
            let word = w_packed[w_row_base + g * 8u + word_in_grp] >> half_shift;
            let sc = w_scales[s_row_base + g];
            let qb = w_qbiases[s_row_base + g];
            let xb = g * 64u + tx * 4u;
            let q0 = f32(word & 0xFu);
            let q1 = f32((word >> 4u) & 0xFu);
            let q2 = f32((word >> 8u) & 0xFu);
            let q3 = f32((word >> 12u) & 0xFu);
            acc = fma(fma(q0, sc, qb), x_in[xb], acc);
            acc = fma(fma(q1, sc, qb), x_in[xb + 1u], acc);
            acc = fma(fma(q2, sc, qb), x_in[xb + 2u], acc);
            acc = fma(fma(q3, sc, qb), x_in[xb + 3u], acc);
        }
    }
    smem[sm_idx] = acc;
    workgroupBarrier();
    if (tx < 8u) { smem[sm_idx] = smem[sm_idx] + smem[sm_idx + 8u]; }
    workgroupBarrier();
    if (tx < 4u) { smem[sm_idx] = smem[sm_idx] + smem[sm_idx + 4u]; }
    workgroupBarrier();
    if (tx < 2u) { smem[sm_idx] = smem[sm_idx] + smem[sm_idx + 2u]; }
    workgroupBarrier();
    if (tx == 0u && row < gp.out_dim) {
        var res = smem[sm_idx] + smem[sm_idx + 1u];
        if (gp.has_bias != 0u) { res = res + w_bias[row]; }
        y_out[row] = res;
    }
}

// 4 rows per workgroup, 16 threads per row (each thread reads ONE coalesced u32 = 4 u8s per group).
@compute @workgroup_size(16, 4)
fn q8_gemv(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let row = wg.x * 4u + lid.y;
    let tx = lid.x; // 0..16 -> 1 u32 = 4 bytes = 4 elements per 64-element group
    let sm_idx = lid.y * 16u + tx;
    var acc: f32 = 0.0;
    if (row < gp.out_dim) {
        let ng = gp.n_groups;
        let row_words = ng * 16u;
        let w_row_base = row * row_words;
        let s_row_base = row * ng;
        for (var g: u32 = 0u; g < ng; g = g + 1u) {
            let word = w_packed[w_row_base + g * 16u + tx];
            let sc = w_scales[s_row_base + g];
            let qb = w_qbiases[s_row_base + g];
            let xb = g * 64u + tx * 4u;
            let q0 = f32(word & 0xFFu);
            let q1 = f32((word >> 8u) & 0xFFu);
            let q2 = f32((word >> 16u) & 0xFFu);
            let q3 = f32((word >> 24u) & 0xFFu);
            acc = fma(fma(q0, sc, qb), x_in[xb], acc);
            acc = fma(fma(q1, sc, qb), x_in[xb + 1u], acc);
            acc = fma(fma(q2, sc, qb), x_in[xb + 2u], acc);
            acc = fma(fma(q3, sc, qb), x_in[xb + 3u], acc);
        }
    }
    smem[sm_idx] = acc;
    workgroupBarrier();
    if (tx < 8u) { smem[sm_idx] = smem[sm_idx] + smem[sm_idx + 8u]; }
    workgroupBarrier();
    if (tx < 4u) { smem[sm_idx] = smem[sm_idx] + smem[sm_idx + 4u]; }
    workgroupBarrier();
    if (tx < 2u) { smem[sm_idx] = smem[sm_idx] + smem[sm_idx + 2u]; }
    workgroupBarrier();
    if (tx == 0u && row < gp.out_dim) {
        var res = smem[sm_idx] + smem[sm_idx + 1u];
        if (gp.has_bias != 0u) { res = res + w_bias[row]; }
        y_out[row] = res;
    }
}

@compute @workgroup_size(64)
fn f32_gemv(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let row = wg.x;
    if (row >= gp.out_dim) { return; }
    let tid = lid.x;
    let in_dim = gp.in_dim;
    var acc: f32 = 0.0;
    let row_base = row * in_dim;
    var i: u32 = tid;
    while (i < in_dim) {
        // w_scales holds dense f32 weights for f32_gemv
        acc = fma(w_scales[row_base + i], x_in[i], acc);
        i = i + 64u;
    }
    smem[tid] = acc;
    workgroupBarrier();
    if (tid < 32u) { smem[tid] = smem[tid] + smem[tid + 32u]; }
    workgroupBarrier();
    if (tid < 16u) { smem[tid] = smem[tid] + smem[tid + 16u]; }
    workgroupBarrier();
    if (tid < 8u) { smem[tid] = smem[tid] + smem[tid + 8u]; }
    workgroupBarrier();
    if (tid < 4u) { smem[tid] = smem[tid] + smem[tid + 4u]; }
    workgroupBarrier();
    if (tid < 2u) { smem[tid] = smem[tid] + smem[tid + 2u]; }
    workgroupBarrier();
    if (tid == 0u) {
        var res = smem[0] + smem[1];
        if (gp.has_bias != 0u) { res = res + w_bias[row]; }
        y_out[row] = res;
    }
}
"#;

const WGSL_ELEM_SHADERS: &str = r#"
struct NormParams {
    dim: u32,
    eps: f32,
    pad0: u32,
    pad1: u32,
}

@group(0) @binding(0) var<uniform> np: NormParams;
@group(0) @binding(1) var<storage, read> src: array<f32>;
@group(0) @binding(2) var<storage, read> weight: array<f32>;
@group(0) @binding(3) var<storage, read_write> dst: array<f32>;

var<workgroup> nsmem: array<f32, 64>;

@compute @workgroup_size(64)
fn rms_norm_op(@builtin(workgroup_id) wg: vec3u, @builtin(local_invocation_id) lid: vec3<u32>) {
    let tid = lid.x;
    let dim = np.dim;
    var ss: f32 = 0.0;
    var i: u32 = tid;
    while (i < dim) {
        let v = src[wg.y * dim + i];
        ss = fma(v, v, ss);
        i = i + 64u;
    }
    nsmem[tid] = ss;
    workgroupBarrier();
    if (tid < 32u) { nsmem[tid] = nsmem[tid] + nsmem[tid + 32u]; }
    workgroupBarrier();
    if (tid < 16u) { nsmem[tid] = nsmem[tid] + nsmem[tid + 16u]; }
    workgroupBarrier();
    if (tid < 8u) { nsmem[tid] = nsmem[tid] + nsmem[tid + 8u]; }
    workgroupBarrier();
    if (tid < 4u) { nsmem[tid] = nsmem[tid] + nsmem[tid + 4u]; }
    workgroupBarrier();
    if (tid < 2u) { nsmem[tid] = nsmem[tid] + nsmem[tid + 2u]; }
    workgroupBarrier();
    let inv = inverseSqrt((nsmem[0] + nsmem[1]) / f32(dim) + np.eps);
    i = tid;
    while (i < dim) {
        dst[wg.y * dim + i] = src[wg.y * dim + i] * inv * weight[i];
        i = i + 64u;
    }
}

@compute @workgroup_size(64)
fn swiglu_op(
    @builtin(global_invocation_id) gid: vec3<u32>,
) {
    let i = gid.x;
    let ff = np.dim;
    if (i >= ff) { return; }
    let g = src[gid.y * 2u * ff + i];
    let u = src[gid.y * 2u * ff + ff + i];
    dst[gid.y * ff + i] = (g / (1.0 + exp(-g))) * u;
}

@compute @workgroup_size(64)
fn add_silu_op(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= np.dim) { return; }
    let v = src[i] + weight[i];
    dst[i] = v / (1.0 + exp(-v));
}

@compute @workgroup_size(64)
fn add_vec_op(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= np.dim) { return; }
    dst[i] = src[i] + weight[i];
}

@compute @workgroup_size(64)
fn residual(@builtin(global_invocation_id) id: vec3u) {
    if (id.x < np.dim) {
        let i = id.y * np.dim + id.x;
        dst[i] += src[i];
    }
}
"#;

const WGSL_RMS_FUSED_SHADER: &str = r#"
struct NormParams {
    dim: u32,
    eps: f32,
    pad0: u32,
    pad1: u32,
}
@group(0) @binding(0) var<uniform> np: NormParams;
@group(0) @binding(1) var<storage, read> delta: array<f32>;
@group(0) @binding(2) var<storage, read> post_w: array<f32>;
@group(0) @binding(3) var<storage, read> next_w: array<f32>;
@group(0) @binding(4) var<storage, read_write> x_buf: array<f32>;
@group(0) @binding(5) var<storage, read_write> norm_out: array<f32>;

var<workgroup> smem1: array<f32, 64>;
var<workgroup> smem2: array<f32, 64>;

@compute @workgroup_size(64)
fn rms_post_pre(@builtin(workgroup_id) wg: vec3u, @builtin(local_invocation_id) lid: vec3<u32>) {
    let tid = lid.x;
    let dim = np.dim;
    let base = wg.y * dim;
    var ss1: f32 = 0.0;
    var i: u32 = tid;
    while (i < dim) {
        let v = delta[base + i];
        ss1 = fma(v, v, ss1);
        i = i + 64u;
    }
    smem1[tid] = ss1;
    workgroupBarrier();
    if (tid < 32u) { smem1[tid] = smem1[tid] + smem1[tid + 32u]; }
    workgroupBarrier();
    if (tid < 16u) { smem1[tid] = smem1[tid] + smem1[tid + 16u]; }
    workgroupBarrier();
    if (tid < 8u) { smem1[tid] = smem1[tid] + smem1[tid + 8u]; }
    workgroupBarrier();
    if (tid < 4u) { smem1[tid] = smem1[tid] + smem1[tid + 4u]; }
    workgroupBarrier();
    if (tid < 2u) { smem1[tid] = smem1[tid] + smem1[tid + 2u]; }
    workgroupBarrier();
    let inv1 = inverseSqrt((smem1[0] + smem1[1]) / f32(dim) + np.eps);

    var ss2: f32 = 0.0;
    i = tid;
    while (i < dim) {
        let a = x_buf[base + i] + delta[base + i] * inv1 * post_w[i];
        x_buf[base + i] = a;
        ss2 = fma(a, a, ss2);
        i = i + 64u;
    }
    smem2[tid] = ss2;
    workgroupBarrier();
    if (tid < 32u) { smem2[tid] = smem2[tid] + smem2[tid + 32u]; }
    workgroupBarrier();
    if (tid < 16u) { smem2[tid] = smem2[tid] + smem2[tid + 16u]; }
    workgroupBarrier();
    if (tid < 8u) { smem2[tid] = smem2[tid] + smem2[tid + 8u]; }
    workgroupBarrier();
    if (tid < 4u) { smem2[tid] = smem2[tid] + smem2[tid + 4u]; }
    workgroupBarrier();
    if (tid < 2u) { smem2[tid] = smem2[tid] + smem2[tid + 2u]; }
    workgroupBarrier();
    let inv2 = inverseSqrt((smem2[0] + smem2[1]) / f32(dim) + np.eps);

    i = tid;
    while (i < dim) {
        norm_out[base + i] = x_buf[base + i] * inv2 * next_w[i];
        i = i + 64u;
    }
}
"#;

const WGSL_ATTN_SHADERS: &str = r#"
struct AttnParams {
    d_model: u32,
    num_heads: u32,
    num_kv_heads: u32,
    head_dim: u32,
    rope_dims: u32,
    capacity: u32,
    flags: u32, // bit0=gated, bit1=has_qk_norm, bit2=has_v_res, bit3=return_v0
    scale: f32,
}

@group(0) @binding(0) var<uniform> ap: AttnParams;
@group(0) @binding(1) var<storage, read> proj_buf: array<f32>;
@group(0) @binding(2) var<storage, read> q_norm_w: array<f32>;
@group(0) @binding(3) var<storage, read> k_norm_w: array<f32>;
@group(0) @binding(4) var<storage, read> v_res_lam: array<f32>;
@group(0) @binding(5) var<storage, read_write> v0_buf: array<f32>;
@group(0) @binding(6) var<storage, read_write> k_cache: array<f32>;
@group(0) @binding(7) var<storage, read_write> v_cache: array<f32>;
@group(0) @binding(8) var<storage, read_write> attn_out: array<f32>;

// xy = causal position and prefix length (zero during decoding)
@group(0) @binding(9) var<uniform> pos: vec2u;
var<workgroup> scores: array<f32, 2048>;
var<workgroup> parts: array<vec2f, 256>;
var<workgroup> asmem: array<f32, 64>;
var<workgroup> kv_tmp: array<f32, 64>;

@compute @workgroup_size(64)
fn kv_update(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let kh = wg.x;
    if (kh >= ap.num_kv_heads) { return; }
    let d = lid.x; // assumes head_dim == 64
    let kv_dim = ap.num_kv_heads * ap.head_dim;
    let gated = (ap.flags & 1u) != 0u;
    let has_qk = (ap.flags & 2u) != 0u;
    let has_vres = (ap.flags & 4u) != 0u;
    let ret_v0 = (ap.flags & 8u) != 0u;
    let width = select(ap.d_model, 2u * ap.d_model, gated);
    let kv_off = width + wg.y * (width + 2u * kv_dim);

    // 1. K: load, RMSNorm, partial RoPE, store into k_cache[kh, slot, d]
    let k_raw = proj_buf[kv_off + kh * 64u + d];
    var k_val = k_raw;
    if (has_qk) {
        asmem[d] = k_raw * k_raw;
        workgroupBarrier();
        if (d < 32u) { asmem[d] = asmem[d] + asmem[d + 32u]; }
        workgroupBarrier();
        if (d < 16u) { asmem[d] = asmem[d] + asmem[d + 16u]; }
        workgroupBarrier();
        if (d < 8u) { asmem[d] = asmem[d] + asmem[d + 8u]; }
        workgroupBarrier();
        if (d < 4u) { asmem[d] = asmem[d] + asmem[d + 4u]; }
        workgroupBarrier();
        if (d < 2u) { asmem[d] = asmem[d] + asmem[d + 2u]; }
        workgroupBarrier();
        let inv = inverseSqrt((asmem[0] + asmem[1]) / 64.0 + 1e-6);
        k_val = k_raw * inv * k_norm_w[d];
    }
    kv_tmp[d] = k_val;
    workgroupBarrier();
    var k_rot = k_val;
    if (d < ap.rope_dims) {
        let pair = d >> 1u;
        let is_odd = (d & 1u) == 1u;
        let freq = 1.0 / pow(10000.0, f32(2u * pair) / f32(ap.rope_dims));
        let ang = f32((pos.x + wg.y)) * freq;
        let c = cos(ang);
        let s = sin(ang);
        let x0 = kv_tmp[2u * pair];
        let x1 = kv_tmp[2u * pair + 1u];
        k_rot = select(x0 * c - x1 * s, x0 * s + x1 * c, is_odd);
    }
    let cache_idx = (kh * ap.capacity + (pos.x + wg.y)) * 64u + d;
    k_cache[(kh*64u + d)*ap.capacity + pos.x + wg.y] = k_rot;

    // 2. V: raw v0 capture + optional value residual + store into v_cache[kh, slot, d]
    let v_raw = proj_buf[kv_off + kv_dim + kh * 64u + d];
    if (ret_v0) {
        v0_buf[wg.y * kv_dim + kh * 64u + d] = v_raw;
    }
    var v_val = v_raw;
    if (has_vres) {
        let lam = v_res_lam[kh];
        v_val = (1.0 - lam) * v_raw + lam * v0_buf[wg.y * kv_dim + kh * 64u + d];
    }
    v_cache[cache_idx] = v_val;
}

@compute @workgroup_size(256)
fn sdpa_step(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let h = wg.x;
    if (h >= ap.num_heads) { return; }
    let lane = lid.x;
    let d = lane%64u; // 0..64 (head_dim == 64)
    let heads_per_kv = ap.num_heads / ap.num_kv_heads;
    let kh = h / heads_per_kv;
    let gated = (ap.flags & 1u) != 0u;
    let has_qk = (ap.flags & 2u) != 0u;

    // 1. Q: load, RMSNorm, partial RoPE
    let offset = wg.y * (select(ap.d_model, 2u * ap.d_model, gated) + 128u * ap.num_kv_heads);
    let q_raw = proj_buf[offset + h * 64u + d];
    var q_val = q_raw;
    if (has_qk) {
        if (lane<64u) {asmem[d] = q_raw * q_raw;}
        workgroupBarrier();
        if (lane < 32u) { asmem[d] = asmem[d] + asmem[d + 32u]; }
        workgroupBarrier();
        if (lane < 16u) { asmem[d] = asmem[d] + asmem[d + 16u]; }
        workgroupBarrier();
        if (lane < 8u) { asmem[d] = asmem[d] + asmem[d + 8u]; }
        workgroupBarrier();
        if (lane < 4u) { asmem[d] = asmem[d] + asmem[d + 4u]; }
        workgroupBarrier();
        if (lane < 2u) { asmem[d] = asmem[d] + asmem[d + 2u]; }
        workgroupBarrier();
        let inv = inverseSqrt((asmem[0] + asmem[1]) / 64.0 + 1e-6);
        q_val = q_raw * inv * q_norm_w[d];
    }
    if (lane<64u) {kv_tmp[d] = q_val;}
    workgroupBarrier();
    var q_rot = q_val;
    if (d < ap.rope_dims) {
        let pair = d >> 1u;
        let is_odd = (d & 1u) == 1u;
        let freq = 1.0 / pow(10000.0, f32(2u * pair) / f32(ap.rope_dims));
        let ang = f32((pos.x + wg.y)) * freq;
        let c = cos(ang);
        let s = sin(ang);
        let x0 = kv_tmp[2u * pair];
        let x1 = kv_tmp[2u * pair + 1u];
        q_rot = select(x0 * c - x1 * s, x0 * s + x1 * c, is_odd);
    }

    // One lane per key, then one lane per output channel. Tiling keeps
    // workgroup storage bounded even for a large KV cache.
    let len = max(pos.y, pos.x + wg.y + 1u);
    let base = kh * ap.capacity * 64u;
    workgroupBarrier();
    if (lane<64u) {kv_tmp[d] = q_rot * ap.scale;}
    workgroupBarrier();
    var sum = 0.0;
    var value = 0.0;
    var peak = -1e30;
    for (var first = 0u; first < len; first += 2048u) {
        let end = min(first + 2048u, len);
        var local_max = peak;
        for (var t = first+lane; t < end; t += 256u) {
            var dotp = 0.;
            for (var c = 0u; c < 64u; c++) {
                dotp = fma(kv_tmp[c], k_cache[base+c*ap.capacity+t], dotp);
            }
            scores[t-first] = dotp;
            local_max = max(local_max,dotp);
        }
        parts[lane] = vec2f(local_max,0.);
        workgroupBarrier();
        for (var stride = 128u; stride > 0u; stride /= 2u) {
            if (lane < stride) { parts[lane] = max(parts[lane],parts[lane+stride]); }
            workgroupBarrier();
        }
        let next_peak = parts[0].x;
        let scale = exp(peak-next_peak);
        value *= scale;
        sum *= scale;
        peak = next_peak;
        for (var t = first+lane; t < end; t += 256u) {
            scores[t-first] = exp(scores[t-first]-peak);
        }
        workgroupBarrier();
        for (var t = first + lane/64u; t < end; t+=4u) {
            let w = scores[t-first];
            value = fma(w,v_cache[base+t*64u+d],value);
            sum += w;
        }
        workgroupBarrier();
    }
    parts[lane] = vec2f(value,sum);
    workgroupBarrier();
    if (lane>=64u) {return;}
    let result = parts[d] + parts[d+64u] + parts[d+128u] + parts[d+192u];
    var out_v = result.x / result.y;
    if (gated) {
        let g = proj_buf[offset + ap.d_model + h * 64u + d];
        out_v = out_v * (1.0 / (1.0 + exp(-g)));
    }
    attn_out[wg.y * ap.d_model + h * 64u + d] = out_v;
}
"#;

const WGSL_FLOW_SHADERS: &str = r#"
struct FlowOpParams {
    dim: u32,
    mod_offset: u32,
    has_affine: u32,
    eps: f32,
}

@group(0) @binding(0) var<uniform> fp: FlowOpParams;
@group(0) @binding(1) var<storage, read> x_buf: array<f32>;
@group(0) @binding(2) var<storage, read> ln_w: array<f32>;
@group(0) @binding(3) var<storage, read> ln_b: array<f32>;
@group(0) @binding(4) var<storage, read> mods: array<f32>;
@group(0) @binding(5) var<storage, read_write> out_buf: array<f32>;

var<workgroup> fmean: array<f32, 64>;
var<workgroup> fvar: array<f32, 64>;

@compute @workgroup_size(64)
fn layernorm_mod(@builtin(local_invocation_id) lid: vec3<u32>) {
    let tid = lid.x;
    let dim = fp.dim;
    var s: f32 = 0.0;
    var i: u32 = tid;
    while (i < dim) {
        s = s + x_buf[i];
        i = i + 64u;
    }
    fmean[tid] = s;
    workgroupBarrier();
    if (tid < 32u) { fmean[tid] = fmean[tid] + fmean[tid + 32u]; }
    workgroupBarrier();
    if (tid < 16u) { fmean[tid] = fmean[tid] + fmean[tid + 16u]; }
    workgroupBarrier();
    if (tid < 8u) { fmean[tid] = fmean[tid] + fmean[tid + 8u]; }
    workgroupBarrier();
    if (tid < 4u) { fmean[tid] = fmean[tid] + fmean[tid + 4u]; }
    workgroupBarrier();
    if (tid < 2u) { fmean[tid] = fmean[tid] + fmean[tid + 2u]; }
    workgroupBarrier();
    let mean = (fmean[0] + fmean[1]) / f32(dim);

    var v: f32 = 0.0;
    i = tid;
    while (i < dim) {
        let df = x_buf[i] - mean;
        v = fma(df, df, v);
        i = i + 64u;
    }
    fvar[tid] = v;
    workgroupBarrier();
    if (tid < 32u) { fvar[tid] = fvar[tid] + fvar[tid + 32u]; }
    workgroupBarrier();
    if (tid < 16u) { fvar[tid] = fvar[tid] + fvar[tid + 16u]; }
    workgroupBarrier();
    if (tid < 8u) { fvar[tid] = fvar[tid] + fvar[tid + 8u]; }
    workgroupBarrier();
    if (tid < 4u) { fvar[tid] = fvar[tid] + fvar[tid + 4u]; }
    workgroupBarrier();
    if (tid < 2u) { fvar[tid] = fvar[tid] + fvar[tid + 2u]; }
    workgroupBarrier();
    let inv = inverseSqrt((fvar[0] + fvar[1]) / f32(dim) + fp.eps);

    let sh_off = fp.mod_offset;
    let sc_off = fp.mod_offset + dim;
    i = tid;
    while (i < dim) {
        var h = (x_buf[i] - mean) * inv;
        if (fp.has_affine != 0u) {
            h = h * ln_w[i] + ln_b[i];
        }
        out_buf[i] = h * (1.0 + mods[sc_off + i]) + mods[sh_off + i];
        i = i + 64u;
    }
}

@compute @workgroup_size(64)
fn silu_inplace(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= fp.dim) { return; }
    let v = out_buf[i];
    out_buf[i] = v / (1.0 + exp(-v));
}

@compute @workgroup_size(64)
fn gated_res_add(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= fp.dim) { return; }
    let gt = mods[fp.mod_offset + 2u * fp.dim + i];
    out_buf[i] = out_buf[i] + gt * x_buf[i];
}
"#;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct GemvParams {
    in_dim: u32,
    out_dim: u32,
    n_groups: u32,
    has_bias: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct NormParams {
    dim: u32,
    eps: f32,
    pad0: u32,
    pad1: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct AttnParams {
    d_model: u32,
    num_heads: u32,
    num_kv_heads: u32,
    head_dim: u32,
    rope_dims: u32,
    capacity: u32,
    flags: u32,
    scale: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct FlowOpParams {
    dim: u32,
    mod_offset: u32,
    has_affine: u32,
    eps: f32,
}

#[derive(Clone, Copy)]
enum GpuLinearKind {
    Q4,
    Q8,
    F32,
}

struct GpuLinear {
    kind: GpuLinearKind,
    out_dim: u32,
    params_buf: wgpu::Buffer,
    packed_buf: wgpu::Buffer,
    scales_buf: wgpu::Buffer,
    qbiases_buf: wgpu::Buffer,
    bias_buf: wgpu::Buffer,
}

fn group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffers: &[&wgpu::Buffer],
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &buffers
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: b.as_entire_binding(),
            })
            .collect::<Vec<_>>(),
    })
}

impl GpuLinear {
    fn bind(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        x: &wgpu::Buffer,
        y: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        group(
            device,
            layout,
            &[
                &self.params_buf,
                x,
                &self.packed_buf,
                &self.scales_buf,
                &self.qbiases_buf,
                &self.bias_buf,
                y,
            ],
        )
    }

    fn upload(device: &wgpu::Device, lin: &QLinear) -> Self {
        let dummy_u32 = [0u32; 1];
        let dummy_f32 = [0.0f32; 1];
        let (kind, n_groups, packed_bytes, scales_slice, qbiases_slice): (
            GpuLinearKind,
            u32,
            &[u8],
            &[f32],
            &[f32],
        ) = match &lin.weights {
            LinearWeights::Q4 {
                packed,
                scales,
                qbiases,
                group_size,
            } => (
                GpuLinearKind::Q4,
                (lin.in_dim / *group_size) as u32,
                packed.as_slice(),
                scales.as_slice(),
                qbiases.as_slice(),
            ),
            LinearWeights::Q8 {
                packed,
                scales,
                qbiases,
                group_size,
            } => (
                GpuLinearKind::Q8,
                (lin.in_dim / *group_size) as u32,
                packed.as_slice(),
                scales.as_slice(),
                qbiases.as_slice(),
            ),
            LinearWeights::F32 { weight } => (
                GpuLinearKind::F32,
                0,
                bytemuck::cast_slice(&dummy_u32),
                weight.as_slice(),
                &dummy_f32,
            ),
        };

        let has_bias = lin.bias.is_some();
        let params = GemvParams {
            in_dim: lin.in_dim as u32,
            out_dim: lin.out_dim as u32,
            n_groups,
            has_bias: u32::from(has_bias),
        };
        let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("gemv_params"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let packed_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("w_packed"),
            contents: packed_bytes,
            usage: wgpu::BufferUsages::STORAGE,
        });
        let scales_padded: Vec<f32>;
        let scales_bytes = if scales_slice.len() % 4 != 0 {
            scales_padded = scales_slice
                .iter()
                .copied()
                .chain(std::iter::repeat_n(0.0, 4 - scales_slice.len() % 4))
                .collect();
            bytemuck::cast_slice(&scales_padded)
        } else {
            bytemuck::cast_slice(scales_slice)
        };
        let scales_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("w_scales"),
            contents: scales_bytes,
            usage: wgpu::BufferUsages::STORAGE,
        });
        let qbiases_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("w_qbiases"),
            contents: bytemuck::cast_slice(qbiases_slice),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let bias_slice = lin.bias.as_deref().unwrap_or(&dummy_f32);
        let bias_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("w_bias"),
            contents: bytemuck::cast_slice(bias_slice),
            usage: wgpu::BufferUsages::STORAGE,
        });

        Self {
            kind,
            out_dim: lin.out_dim as u32,
            params_buf,
            packed_buf,
            scales_buf,
            qbiases_buf,
            bias_buf,
        }
    }
}

struct GpuLayer {
    norm1_w: wgpu::Buffer,
    norm1_post_w: Option<wgpu::Buffer>,
    in_proj: GpuLinear,
    q_norm_w: wgpu::Buffer,
    k_norm_w: wgpu::Buffer,
    v_res_lam: wgpu::Buffer,
    out_proj: GpuLinear,
    norm2_w: wgpu::Buffer,
    norm2_post_w: Option<wgpu::Buffer>,
    linear1: GpuLinear,
    linear2: GpuLinear,
}

struct GpuFlowBlock {
    in_ln_w: wgpu::Buffer,
    in_ln_b: wgpu::Buffer,
    mlp0: GpuLinear,
    mlp2: GpuLinear,
}

struct PrebuiltDispatch {
    pipeline: wgpu::ComputePipeline,
    bind_group: wgpu::BindGroup,
    wg_x: u32,
    batched: Option<(wgpu::ComputePipeline, u32)>,
}

pub struct WgpuEngine {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_name: String,

    step_ops: Vec<PrebuiltDispatch>,

    // Autoregressive state and batch staging buffers
    prev_buf: wgpu::Buffer,
    noise_buf: wgpu::Buffer,
    next_lat_buf: wgpu::Buffer,
    eos_buf: wgpu::Buffer,
    readback_buf: wgpu::Buffer,
    frames: wgpu::Buffer,
    position: wgpu::Buffer,
    prefix: wgpu::Buffer,
    speaker: PrebuiltDispatch,
    speaker_input: wgpu::Buffer,
    speaker_output: wgpu::Buffer,
    vocoder: Option<vocos::GpuVocos>,
    transformer_end: usize,
    kv_capacity: usize,
}

fn upload_f32(device: &wgpu::Device, data: &[f32]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("f32_storage"),
        contents: bytemuck::cast_slice(data),
        usage: wgpu::BufferUsages::STORAGE,
    })
}

fn alloc_rw(device: &wgpu::Device, len_f32: usize, extra: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rw_f32"),
        size: (len_f32.max(1) * 4) as u64,
        usage: wgpu::BufferUsages::STORAGE | extra,
        mapped_at_creation: false,
    })
}

impl WgpuEngine {
    /// Async constructor (works on both native and browser WebGPU!).
    pub async fn new_async(model: &PokkaModel, kv_capacity: usize) -> Result<Self, String> {
        Self::open(model, kv_capacity, false).await
    }

    async fn open(
        model: &PokkaModel,
        kv_capacity: usize,
        hardware_only: bool,
    ) -> Result<Self, String> {
        let instance = wgpu::Instance::default();
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| format!("No GPU adapter found: {e}"))?;
        let info = adapter.get_info();
        if hardware_only && info.device_type == wgpu::DeviceType::Cpu {
            return Err("WebGPU adapter is software-only".into());
        }
        let adapter_name = format!("{} ({:?})", info.name, info.backend);
        // Metal reports a conservative family-wide minimum of four lanes.
        // Apple M-series GPUs execute a full 32-lane SIMD group.
        let simd32 = info.subgroup_min_size >= 32
            || (info.backend == wgpu::Backend::Metal && info.name.starts_with("Apple M"));

        #[cfg(target_arch = "wasm32")]
        let required_limits = wgpu::Limits::default();
        #[cfg(not(target_arch = "wasm32"))]
        let required_limits = adapter.limits();

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("pokka_wgpu"),
                required_features: if simd32 {
                    adapter.features() & wgpu::Features::SUBGROUP
                } else {
                    wgpu::Features::empty()
                },
                required_limits,
                memory_hints: wgpu::MemoryHints::Performance,
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                trace: wgpu::Trace::Off,
            })
            .await
            .map_err(|e| format!("Failed to request GPU device: {e}"))?;

        Self::from_device(device, queue, adapter_name, model, kv_capacity)
    }

    #[cfg(feature = "wgpu-gpu")]
    pub fn hardware(model: &PokkaModel, kv_capacity: usize) -> Result<Self, String> {
        pollster::block_on(Self::open(model, kv_capacity, true))
    }

    #[cfg(feature = "wgpu-gpu")]
    pub fn new_blocking(model: &PokkaModel, kv_capacity: usize) -> Result<Self, String> {
        pollster::block_on(Self::new_async(model, kv_capacity))
    }

    fn from_device(
        device: wgpu::Device,
        queue: wgpu::Queue,
        adapter_name: String,
        model: &PokkaModel,
        kv_capacity: usize,
    ) -> Result<Self, String> {
        let arch = &model.config.arch;
        if arch.head_dim() != 64 {
            return Err(format!(
                "wgpu backend currently expects head_dim=64, got {}",
                arch.head_dim()
            ));
        }

        let simd = device.features().contains(wgpu::Features::SUBGROUP);
        let reduce = simd.then(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("simd_reduce"),
                source: wgpu::ShaderSource::Wgsl(include_str!("wgpu_backend/reduce.wgsl").into()),
            })
        });
        let mod_gemv = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pokka_gemv"),
            source: wgpu::ShaderSource::Wgsl(
                (WGSL_SHADERS.to_owned() + include_str!("wgpu_backend/matmul.wgsl")).into(),
            ),
        });
        let mod_elem = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pokka_elem"),
            source: wgpu::ShaderSource::Wgsl(WGSL_ELEM_SHADERS.into()),
        });
        let mod_rms_fused = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pokka_rms_fused"),
            source: wgpu::ShaderSource::Wgsl(WGSL_RMS_FUSED_SHADER.into()),
        });
        let mod_attn = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pokka_attn"),
            source: wgpu::ShaderSource::Wgsl(WGSL_ATTN_SHADERS.into()),
        });
        let mod_flow = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pokka_flow"),
            source: wgpu::ShaderSource::Wgsl(WGSL_FLOW_SHADERS.into()),
        });

        let u_ty = wgpu::BufferBindingType::Uniform;
        let ro_ty = wgpu::BufferBindingType::Storage { read_only: true };
        let rw_ty = wgpu::BufferBindingType::Storage { read_only: false };
        let make_layout = |label: &str, types: &[wgpu::BufferBindingType]| {
            let entries: Vec<_> = types
                .iter()
                .enumerate()
                .map(|(i, &ty)| wgpu::BindGroupLayoutEntry {
                    binding: i as u32,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect();
            let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &entries,
            });
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(&bgl)],
                immediate_size: 0,
            });
            (bgl, pl)
        };

        let (bgl_gemv, pl_gemv) =
            make_layout("gemv", &[u_ty, ro_ty, ro_ty, ro_ty, ro_ty, ro_ty, rw_ty]);
        let (bgl_elem, pl_elem) = make_layout("elem", &[u_ty, ro_ty, ro_ty, rw_ty]);
        let (bgl_rms_fused, pl_rms_fused) =
            make_layout("rms_fused", &[u_ty, ro_ty, ro_ty, ro_ty, rw_ty, rw_ty]);
        let (bgl_attn, pl_attn) = make_layout(
            "attn",
            &[
                u_ty, ro_ty, ro_ty, ro_ty, ro_ty, rw_ty, rw_ty, rw_ty, rw_ty, u_ty,
            ],
        );
        let (bgl_flow, pl_flow) = make_layout("flow", &[u_ty, ro_ty, ro_ty, ro_ty, ro_ty, rw_ty]);

        let mk_pipe = |module: &wgpu::ShaderModule, layout: &wgpu::PipelineLayout, entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(layout),
                module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions {
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
                cache: None,
            })
        };

        let p_q4_gemv = mk_pipe(
            reduce.as_ref().unwrap_or(&mod_gemv),
            &pl_gemv,
            if simd { "simd_q4" } else { "q4_gemv" },
        );
        let p_q8_gemv = mk_pipe(
            reduce.as_ref().unwrap_or(&mod_gemv),
            &pl_gemv,
            if simd { "simd_q8" } else { "q8_gemv" },
        );
        let p_f32_gemv = mk_pipe(
            reduce.as_ref().unwrap_or(&mod_gemv),
            &pl_gemv,
            if simd { "simd_dense" } else { "f32_gemv" },
        );
        let p_rms_norm = mk_pipe(&mod_elem, &pl_elem, "rms_norm_op");
        let p_rms_fused = mk_pipe(&mod_rms_fused, &pl_rms_fused, "rms_post_pre");
        let p_swiglu = mk_pipe(&mod_elem, &pl_elem, "swiglu_op");
        let p_add_silu = mk_pipe(&mod_elem, &pl_elem, "add_silu_op");
        let p_residual = mk_pipe(&mod_elem, &pl_elem, "residual");
        let p_add_vec = mk_pipe(&mod_elem, &pl_elem, "add_vec_op");
        let p_kv_update = mk_pipe(&mod_attn, &pl_attn, "kv_update");
        let p_sdpa = mk_pipe(&mod_attn, &pl_attn, "sdpa_step");
        let p_ln_mod = mk_pipe(&mod_flow, &pl_flow, "layernorm_mod");
        let p_silu_inplace = mk_pipe(&mod_flow, &pl_flow, "silu_inplace");
        let p_gated_res_add = mk_pipe(&mod_flow, &pl_flow, "gated_res_add");

        let dummy_f32_buf = upload_f32(&device, &[0.0f32; 64]);

        let input_linear = GpuLinear::upload(&device, &model.input_linear);
        let mut layers = Vec::with_capacity(arch.num_layers);
        let mut u_attn_params = Vec::with_capacity(arch.num_layers);
        for layer in &model.transformer.layers {
            let attn = &layer.self_attn;
            let mut flags = 0u32;
            if attn.gated_attn {
                flags |= 1;
            }
            if attn.q_norm.is_some() {
                flags |= 2;
            }
            if attn.v_res_lam.is_some() {
                flags |= 4;
            }
            if attn.return_v {
                flags |= 8;
            }

            let q_norm_w = attn
                .q_norm
                .as_deref()
                .map(|w| upload_f32(&device, w))
                .unwrap_or_else(|| upload_f32(&device, &[1.0; 64]));
            let k_norm_w = attn
                .k_norm
                .as_deref()
                .map(|w| upload_f32(&device, w))
                .unwrap_or_else(|| upload_f32(&device, &[1.0; 64]));
            let v_res_lam = attn
                .v_res_lam
                .as_deref()
                .map(|w| upload_f32(&device, w))
                .unwrap_or_else(|| upload_f32(&device, &[0.0; 16]));

            let ap = AttnParams {
                d_model: arch.d_model as u32,
                num_heads: arch.num_heads as u32,
                num_kv_heads: arch.num_kv_heads as u32,
                head_dim: arch.head_dim() as u32,
                rope_dims: arch.rope_dims() as u32,
                capacity: kv_capacity as u32,
                flags,
                scale: attn.scale,
            };
            let ap_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("attn_params"),
                contents: bytemuck::bytes_of(&ap),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
            u_attn_params.push(ap_buf);

            layers.push(GpuLayer {
                norm1_w: upload_f32(&device, &layer.norm1),
                norm1_post_w: layer.norm1_post.as_deref().map(|w| upload_f32(&device, w)),
                in_proj: GpuLinear::upload(&device, &attn.in_proj),
                q_norm_w,
                k_norm_w,
                v_res_lam,
                out_proj: GpuLinear::upload(&device, &attn.out_proj),
                norm2_w: upload_f32(&device, &layer.norm2),
                norm2_post_w: layer.norm2_post.as_deref().map(|w| upload_f32(&device, w)),
                linear1: GpuLinear::upload(&device, &layer.linear1),
                linear2: GpuLinear::upload(&device, &layer.linear2),
            });
        }

        let out_norm_w = upload_f32(&device, &model.out_norm);
        let z_proj = model.z_proj.as_ref().map(|z| GpuLinear::upload(&device, z));
        let out_eos = GpuLinear::upload(&device, &model.out_eos);

        let fn_net = &model.flow_net;
        let flow_input_proj = GpuLinear::upload(&device, &fn_net.input_proj);
        let flow_cond_embed = GpuLinear::upload(&device, &fn_net.cond_embed);
        let flow_t_const = upload_f32(&device, &fn_net.t_const);
        let flow_fused_adaln = GpuLinear::upload(&device, &fn_net.fused_adaln);
        let flow_final_linear = GpuLinear::upload(&device, &fn_net.final_linear);

        let mut flow_blocks = Vec::with_capacity(fn_net.res_blocks.len());
        let mut u_flow_blk_params = Vec::with_capacity(fn_net.res_blocks.len());
        let c = fn_net.model_channels as u32;
        for (bi, blk) in fn_net.res_blocks.iter().enumerate() {
            flow_blocks.push(GpuFlowBlock {
                in_ln_w: upload_f32(&device, &blk.in_ln_w),
                in_ln_b: upload_f32(&device, &blk.in_ln_b),
                mlp0: GpuLinear::upload(&device, &blk.mlp0),
                mlp2: GpuLinear::upload(&device, &blk.mlp2),
            });
            let fp = FlowOpParams {
                dim: c,
                mod_offset: (bi as u32) * 3 * c,
                has_affine: 1,
                eps: 1e-6,
            };
            u_flow_blk_params.push(
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("flow_blk_params"),
                    contents: bytemuck::bytes_of(&fp),
                    usage: wgpu::BufferUsages::UNIFORM,
                }),
            );
        }
        let u_flow_final_params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("flow_final_params"),
            contents: bytemuck::bytes_of(&FlowOpParams {
                dim: c,
                mod_offset: (fn_net.res_blocks.len() as u32) * 3 * c,
                has_affine: 0,
                eps: 1e-6,
            }),
            usage: wgpu::BufferUsages::UNIFORM,
        });

        let d = arch.d_model;
        let kv_dim = arch.num_kv_heads * arch.head_dim();
        let proj_dim = 2 * d + 2 * kv_dim;
        let ff = arch.dim_feedforward;
        let cond_dim = arch.cond_dim();
        let ldim = arch.ldim();
        let fc = fn_net.model_channels;

        let prev_buf = alloc_rw(&device, ldim, wgpu::BufferUsages::COPY_DST);
        let position = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("position"),
            size: 8,
            mapped_at_creation: false,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let rows = kv_capacity.next_multiple_of(32);
        let x_buf = alloc_rw(&device, rows * d, wgpu::BufferUsages::COPY_DST);
        let norm_buf = alloc_rw(&device, rows * d, wgpu::BufferUsages::COPY_SRC);
        let proj_buf = alloc_rw(&device, rows * proj_dim, wgpu::BufferUsages::empty());
        let v0_buf = alloc_rw(&device, rows * kv_dim, wgpu::BufferUsages::empty());
        let attn_out_buf = alloc_rw(&device, rows * d, wgpu::BufferUsages::empty());
        let proj_out_buf = alloc_rw(&device, rows * d, wgpu::BufferUsages::empty());
        let ffn_buf = alloc_rw(&device, rows * 2 * ff, wgpu::BufferUsages::empty());
        let ffn_act_buf = alloc_rw(&device, rows * ff, wgpu::BufferUsages::empty());
        let z_buf = alloc_rw(&device, cond_dim, wgpu::BufferUsages::empty());
        let eos_buf = alloc_rw(&device, 1, wgpu::BufferUsages::COPY_SRC);
        let noise_buf = alloc_rw(&device, ldim, wgpu::BufferUsages::COPY_DST);
        let hf_buf = alloc_rw(&device, fc, wgpu::BufferUsages::empty());
        let yf_buf = alloc_rw(&device, fc, wgpu::BufferUsages::empty());
        let yf_act_buf = alloc_rw(&device, fc, wgpu::BufferUsages::empty());
        let mods_buf = alloc_rw(
            &device,
            fn_net.fused_adaln.out_dim,
            wgpu::BufferUsages::empty(),
        );
        let u_buf = alloc_rw(&device, fc, wgpu::BufferUsages::empty());
        let m1_buf = alloc_rw(&device, fc, wgpu::BufferUsages::empty());
        let m2_buf = alloc_rw(&device, fc, wgpu::BufferUsages::empty());
        let vel_buf = alloc_rw(&device, ldim, wgpu::BufferUsages::empty());
        let next_lat_buf = alloc_rw(&device, ldim, wgpu::BufferUsages::COPY_SRC);
        let frames = alloc_rw(
            &device,
            (ldim + 2) * BATCH,
            wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
        );
        let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("decode_readback"),
            size: ((ldim + 1) * 4 * BATCH) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let kv_elems = arch.num_kv_heads * kv_capacity * arch.head_dim();
        let k_caches: Vec<wgpu::Buffer> = (0..arch.num_layers)
            .map(|_| alloc_rw(&device, kv_elems, wgpu::BufferUsages::COPY_DST))
            .collect();
        let v_caches: Vec<wgpu::Buffer> = (0..arch.num_layers)
            .map(|_| alloc_rw(&device, kv_elems, wgpu::BufferUsages::COPY_DST))
            .collect();

        let mk_norm_u = |dim: usize| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("norm_u"),
                contents: bytemuck::bytes_of(&NormParams {
                    dim: dim as u32,
                    eps: 1e-6,
                    pad0: 0,
                    pad1: 0,
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            })
        };
        let u_norm_d = mk_norm_u(d);
        let u_swiglu = mk_norm_u(ff);
        let u_add_silu = mk_norm_u(fc);
        let u_add_lat = mk_norm_u(ldim);

        let matrix_pipelines = [
            mk_pipe(&mod_gemv, &pl_gemv, "q4_mm"),
            mk_pipe(&mod_gemv, &pl_gemv, "q8_mm"),
            mk_pipe(&mod_gemv, &pl_gemv, "dense_mm"),
        ];
        let vectors = [p_q4_gemv, p_q8_gemv, p_f32_gemv];
        let mut step_ops: Vec<PrebuiltDispatch> = Vec::with_capacity(256);
        let project = |lin: &GpuLinear, x: &wgpu::Buffer, y: &wgpu::Buffer| {
            let idx = lin.kind as usize;
            let width = match lin.kind {
                GpuLinearKind::Q4 | GpuLinearKind::Q8 if simd => lin.out_dim,
                GpuLinearKind::Q4 | GpuLinearKind::Q8 => lin.out_dim.div_ceil(4),
                GpuLinearKind::F32 => lin.out_dim,
            };
            PrebuiltDispatch {
                pipeline: vectors[idx].clone(),
                bind_group: lin.bind(&device, &bgl_gemv, x, y),
                wg_x: width,
                batched: Some((matrix_pipelines[idx].clone(), lin.out_dim.div_ceil(32))),
            }
        };
        let push_elem = |ops: &mut Vec<PrebuiltDispatch>,
                         pipeline: &wgpu::ComputePipeline,
                         u: &wgpu::Buffer,
                         src: &wgpu::Buffer,
                         w: &wgpu::Buffer,
                         dst: &wgpu::Buffer,
                         wg_x: u32| {
            let bg = group(&device, &bgl_elem, &[u, src, w, dst]);
            ops.push(PrebuiltDispatch {
                batched: None,
                pipeline: pipeline.clone(),
                bind_group: bg,
                wg_x,
            });
        };
        let push_flow = |ops: &mut Vec<PrebuiltDispatch>,
                         pipeline: &wgpu::ComputePipeline,
                         u: &wgpu::Buffer,
                         x: &wgpu::Buffer,
                         ln_w: &wgpu::Buffer,
                         ln_b: &wgpu::Buffer,
                         mods: &wgpu::Buffer,
                         out: &wgpu::Buffer,
                         wg_x: u32| {
            let bg = group(&device, &bgl_flow, &[u, x, ln_w, ln_b, mods, out]);
            ops.push(PrebuiltDispatch {
                batched: None,
                pipeline: pipeline.clone(),
                bind_group: bg,
                wg_x,
            });
        };

        let push_rms_fused =
            |ops: &mut Vec<PrebuiltDispatch>, post_w: &wgpu::Buffer, next_w: &wgpu::Buffer| {
                let bg = group(
                    &device,
                    &bgl_rms_fused,
                    &[&u_norm_d, &proj_out_buf, post_w, next_w, &x_buf, &norm_buf],
                );
                ops.push(PrebuiltDispatch {
                    batched: None,
                    pipeline: p_rms_fused.clone(),
                    bind_group: bg,
                    wg_x: 1,
                });
            };

        let d_u = d as u32;
        let ff_u = ff as u32;
        let fc_u = fc as u32;
        let ldim_u = ldim as u32;

        // 1. x = input_linear(prev)
        step_ops.push(project(&input_linear, &prev_buf, &x_buf));

        // 2. Transformer layers
        let mut prefill_end = step_ops.len();
        let mut norm_ready = false;
        for (l_idx, layer) in layers.iter().enumerate() {
            if !norm_ready {
                push_elem(
                    &mut step_ops,
                    &p_rms_norm,
                    &u_norm_d,
                    &x_buf,
                    &layer.norm1_w,
                    &norm_buf,
                    1,
                );
            }
            step_ops.push(project(&layer.in_proj, &norm_buf, &proj_buf));

            let attention = group(
                &device,
                &bgl_attn,
                &[
                    &u_attn_params[l_idx],
                    &proj_buf,
                    &layer.q_norm_w,
                    &layer.k_norm_w,
                    &layer.v_res_lam,
                    &v0_buf,
                    &k_caches[l_idx],
                    &v_caches[l_idx],
                    &attn_out_buf,
                    &position,
                ],
            );
            step_ops.push(PrebuiltDispatch {
                batched: None,
                pipeline: p_kv_update.clone(),
                bind_group: attention.clone(),
                wg_x: arch.num_kv_heads as u32,
            });
            // Prefix outputs are discarded; only the final layer's K/V cache is needed.
            if l_idx + 1 == layers.len() {
                prefill_end = step_ops.len();
            }
            step_ops.push(PrebuiltDispatch {
                batched: None,
                pipeline: p_sdpa.clone(),
                bind_group: attention,
                wg_x: arch.num_heads as u32,
            });

            step_ops.push(project(&layer.out_proj, &attn_out_buf, &proj_out_buf));
            if let Some(np) = &layer.norm1_post_w {
                push_rms_fused(&mut step_ops, np, &layer.norm2_w);
            } else {
                push_elem(
                    &mut step_ops,
                    &p_residual,
                    &u_norm_d,
                    &proj_out_buf,
                    &dummy_f32_buf,
                    &x_buf,
                    d_u.div_ceil(64),
                );
                push_elem(
                    &mut step_ops,
                    &p_rms_norm,
                    &u_norm_d,
                    &x_buf,
                    &layer.norm2_w,
                    &norm_buf,
                    1,
                );
            }

            step_ops.push(project(&layer.linear1, &norm_buf, &ffn_buf));
            push_elem(
                &mut step_ops,
                &p_swiglu,
                &u_swiglu,
                &ffn_buf,
                &dummy_f32_buf,
                &ffn_act_buf,
                ff_u.div_ceil(64),
            );
            step_ops.push(project(&layer.linear2, &ffn_act_buf, &proj_out_buf));
            if let Some(np) = &layer.norm2_post_w {
                let next_w = layers.get(l_idx + 1).map_or(&out_norm_w, |nl| &nl.norm1_w);
                push_rms_fused(&mut step_ops, np, next_w);
                norm_ready = true;
            } else {
                push_elem(
                    &mut step_ops,
                    &p_residual,
                    &u_norm_d,
                    &proj_out_buf,
                    &dummy_f32_buf,
                    &x_buf,
                    d_u.div_ceil(64),
                );
                norm_ready = false;
            }
        }

        let transformer_end = prefill_end;
        // 3. out_norm -> optional z_proj -> out_eos
        if !norm_ready {
            push_elem(
                &mut step_ops,
                &p_rms_norm,
                &u_norm_d,
                &x_buf,
                &out_norm_w,
                &norm_buf,
                1,
            );
        }
        let z_src = if let Some(zp) = &z_proj {
            step_ops.push(project(zp, &norm_buf, &z_buf));
            &z_buf
        } else {
            &norm_buf
        };
        step_ops.push(project(&out_eos, z_src, &eos_buf));

        // 4. Fused 1-step FlowNet
        step_ops.push(project(&flow_input_proj, &noise_buf, &hf_buf));
        step_ops.push(project(&flow_cond_embed, z_src, &yf_buf));
        push_elem(
            &mut step_ops,
            &p_add_silu,
            &u_add_silu,
            &yf_buf,
            &flow_t_const,
            &yf_act_buf,
            fc_u.div_ceil(64),
        );
        step_ops.push(project(&flow_fused_adaln, &yf_act_buf, &mods_buf));

        for (bi, blk) in flow_blocks.iter().enumerate() {
            let u_p = &u_flow_blk_params[bi];
            push_flow(
                &mut step_ops,
                &p_ln_mod,
                u_p,
                &hf_buf,
                &blk.in_ln_w,
                &blk.in_ln_b,
                &mods_buf,
                &u_buf,
                1,
            );
            step_ops.push(project(&blk.mlp0, &u_buf, &m1_buf));
            push_flow(
                &mut step_ops,
                &p_silu_inplace,
                u_p,
                &hf_buf,
                &blk.in_ln_w,
                &blk.in_ln_b,
                &mods_buf,
                &m1_buf,
                fc_u.div_ceil(64),
            );
            step_ops.push(project(&blk.mlp2, &m1_buf, &m2_buf));
            push_flow(
                &mut step_ops,
                &p_gated_res_add,
                u_p,
                &m2_buf,
                &blk.in_ln_w,
                &blk.in_ln_b,
                &mods_buf,
                &hf_buf,
                fc_u.div_ceil(64),
            );
        }
        push_flow(
            &mut step_ops,
            &p_ln_mod,
            &u_flow_final_params,
            &hf_buf,
            &dummy_f32_buf,
            &dummy_f32_buf,
            &mods_buf,
            &u_buf,
            1,
        );
        step_ops.push(project(&flow_final_linear, &u_buf, &vel_buf));
        push_elem(
            &mut step_ops,
            &p_add_vec,
            &u_add_lat,
            &noise_buf,
            &vel_buf,
            &next_lat_buf,
            ldim_u.div_ceil(64),
        );

        // Bind groups retain their buffers. Reuse the normalization scratch
        // for speaker projection before the transformer starts.
        let speaker_input = alloc_rw(&device, rows * ldim, wgpu::BufferUsages::COPY_DST);
        let speaker = project(
            &GpuLinear::upload(&device, &model.speaker_proj),
            &speaker_input,
            &norm_buf,
        );
        let vocoder = vocos::GpuVocos::new(&device, model, &bgl_gemv, &matrix_pipelines);
        Ok(Self {
            vocoder,
            device,
            queue,
            adapter_name,

            step_ops,
            prev_buf,
            noise_buf,
            next_lat_buf,
            eos_buf,
            readback_buf,
            frames,
            position,
            prefix: x_buf,
            transformer_end,
            kv_capacity,
            speaker,
            speaker_input,
            speaker_output: norm_buf,
        })
    }

    /// Process the bidirectional prefix directly into the resident KV cache.
    /// The first audio BOS is decoded separately at slot "rows".
    fn prefill(
        &self,
        model: &PokkaModel,
        tokens: &[u32],
        voice: &[f32],
        voice_frames: usize,
    ) -> Result<(), String> {
        let arch = &model.config.arch;
        let d = arch.d_model;
        if voice_frames >= self.kv_capacity
            || voice.len() != voice_frames * arch.ldim()
            || tokens.len() + 1 >= self.kv_capacity - voice_frames
        {
            return Err("invalid voice length or prefix exceeds GPU cache capacity".into());
        }
        let rows = 1 + voice_frames + tokens.len();
        let bidirectional = arch.prefix_lm;
        let embeddings: Vec<f32> = tokens
            .iter()
            .flat_map(|&id| {
                let offset = (id as usize).min(model.embed_rows - 1) * d;
                model.embed_weight[offset..offset + d]
                    .iter()
                    .map(|&bits| half::f16::from_bits(bits).to_f32())
            })
            .collect();
        self.queue.write_buffer(
            &self.prefix,
            0,
            bytemuck::cast_slice(&model.bos_before_voice[..d]),
        );
        self.queue.write_buffer(
            &self.prefix,
            ((voice_frames + 1) * d * 4) as u64,
            bytemuck::cast_slice(&embeddings),
        );
        self.queue
            .write_buffer(&self.speaker_input, 0, bytemuck::cast_slice(voice));
        self.queue.write_buffer(
            &self.position,
            0,
            bytemuck::cast_slice(&[0, if bidirectional { rows as u32 } else { 0 }]),
        );
        let mut enc = self.device.create_command_encoder(&Default::default());
        if voice_frames > 0 {
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                self.prefill_op(&mut pass, &self.speaker, voice_frames);
            }
            enc.copy_buffer_to_buffer(
                &self.speaker_output,
                0,
                &self.prefix,
                (d * 4) as u64,
                (voice_frames * d * 4) as u64,
            );
        }
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            for op in &self.step_ops[1..self.transformer_end] {
                self.prefill_op(&mut pass, op, rows);
            }
        }
        self.queue.submit(Some(enc.finish()));
        Ok(())
    }

    fn prefill_op(&self, pass: &mut wgpu::ComputePass, op: &PrebuiltDispatch, rows: usize) {
        let (pipeline, x, y) = if let Some((matrix, width)) = &op.batched {
            (matrix, *width, (rows as u32).div_ceil(32))
        } else {
            (&op.pipeline, op.wg_x, rows as u32)
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &op.bind_group, &[]);
        pass.dispatch_workgroups(x, y, 1);
    }

    // Only EOS decisions cross back to the host on the GPU vocoder path.
    // The CPU vocoder fallback also requests the latent rows.
    async fn decode_batch(
        &self,
        slot: usize,
        noise: &[f32],
        dim: usize,
        output: Option<&wgpu::Buffer>,
    ) -> Result<Vec<f32>, String> {
        let n = noise.len() / dim;
        let stride = ((dim + 1) * 4) as u64;
        let mut input = Vec::<u32>::with_capacity(n * (dim + 2));
        for (i, row) in noise.chunks_exact(dim).enumerate() {
            input.extend([(slot + i) as u32, 0]);
            input.extend_from_slice(bytemuck::cast_slice(row));
        }
        self.queue
            .write_buffer(&self.frames, 0, bytemuck::cast_slice(&input));
        let mut enc = self.device.create_command_encoder(&Default::default());
        for i in 0..n as u64 {
            let offset = i * (stride + 4);
            enc.copy_buffer_to_buffer(&self.frames, offset, &self.position, 0, 8);
            enc.copy_buffer_to_buffer(&self.frames, offset + 8, &self.noise_buf, 0, stride - 4);
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                for op in &self.step_ops {
                    pass.set_pipeline(&op.pipeline);
                    pass.set_bind_group(0, &op.bind_group, &[]);
                    pass.dispatch_workgroups(op.wg_x, 1, 1);
                }
            }
            enc.copy_buffer_to_buffer(&self.next_lat_buf, 0, &self.prev_buf, 0, stride - 4);
            if let Some(latents) = output {
                enc.copy_buffer_to_buffer(
                    &self.next_lat_buf,
                    0,
                    latents,
                    i * (stride - 4),
                    stride - 4,
                );
                enc.copy_buffer_to_buffer(&self.eos_buf, 0, &self.readback_buf, i * 4, 4);
            } else {
                enc.copy_buffer_to_buffer(
                    &self.next_lat_buf,
                    0,
                    &self.readback_buf,
                    i * stride,
                    stride - 4,
                );
                enc.copy_buffer_to_buffer(
                    &self.eos_buf,
                    0,
                    &self.readback_buf,
                    (i + 1) * stride - 4,
                    4,
                );
            }
        }
        self.queue.submit(Some(enc.finish()));
        read_floats(
            &self.device,
            &self.readback_buf,
            if output.is_some() { n } else { n * (dim + 1) },
        )
        .await
    }
}

async fn read_floats(
    _device: &wgpu::Device,
    buf: &wgpu::Buffer,
    count: usize,
) -> Result<Vec<f32>, String> {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    struct MapState {
        done: Option<Result<(), wgpu::BufferAsyncError>>,
        waker: Option<Waker>,
    }
    struct MapFuture(Arc<Mutex<MapState>>);
    impl Future for MapFuture {
        type Output = Result<(), wgpu::BufferAsyncError>;
        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            let mut g = self.0.lock().unwrap();
            if let Some(res) = g.done.take() {
                Poll::Ready(res)
            } else {
                g.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }

    let slice = buf.slice(..(count * 4) as u64);
    let state = Arc::new(Mutex::new(MapState {
        done: None,
        waker: None,
    }));
    let state_cb = state.clone();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let mut g = state_cb.lock().unwrap();
        g.done = Some(res);
        if let Some(w) = g.waker.take() {
            w.wake();
        }
    });
    #[cfg(not(target_arch = "wasm32"))]
    _device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| format!("GPU wait error: {e}"))?;

    MapFuture(state)
        .await
        .map_err(|e| format!("GPU map error: {e}"))?;
    let data = slice
        .get_mapped_range()
        .map_err(|e| format!("GPU map error: {e}"))?;
    let floats = bytemuck::cast_slice(&data).to_vec();
    drop(data);
    buf.unmap();
    Ok(floats)
}

impl WgpuEngine {
    #[cfg(feature = "wgpu-gpu")]
    #[allow(clippy::too_many_arguments)]
    pub fn stream_tokens_blocking<F: FnMut(&[f32])>(
        &self,
        model: &PokkaModel,
        token_ids: &[u32],
        voice_latents: &[f32],
        voice_frames: usize,
        params: &GenParams,
        noise_override: Option<&[f32]>,
        on_chunk: F,
    ) -> Result<GenStats, String> {
        pollster::block_on(self.stream_tokens_async(
            model,
            token_ids,
            voice_latents,
            voice_frames,
            params,
            noise_override,
            on_chunk,
        ))
    }

    #[cfg(feature = "wgpu-gpu")]
    #[allow(clippy::too_many_arguments)]
    pub fn stream_until<F: FnMut(&[f32]) -> bool>(
        &self,
        model: &PokkaModel,
        token_ids: &[u32],
        voice_latents: &[f32],
        voice_frames: usize,
        params: &GenParams,
        noise_override: Option<&[f32]>,
        on_chunk: F,
    ) -> Result<GenStats, String> {
        pollster::block_on(self.stream_until_async(
            model,
            token_ids,
            voice_latents,
            voice_frames,
            params,
            noise_override,
            on_chunk,
        ))
    }

    /// Decode up to eight frames per submission, honoring the smaller first
    /// audio window. Discard speculative frames beyond EOS before vocoding.
    #[allow(clippy::too_many_arguments)]
    pub async fn stream_tokens_async<F: FnMut(&[f32])>(
        &self,
        model: &PokkaModel,
        token_ids: &[u32],
        voice_latents: &[f32],
        voice_frames: usize,
        params: &GenParams,
        noise_override: Option<&[f32]>,
        mut on_chunk: F,
    ) -> Result<GenStats, String> {
        self.stream_until_async(
            model,
            token_ids,
            voice_latents,
            voice_frames,
            params,
            noise_override,
            |x| {
                on_chunk(x);
                true
            },
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn stream_until_async<F: FnMut(&[f32]) -> bool>(
        &self,
        model: &PokkaModel,
        token_ids: &[u32],
        voice_latents: &[f32],
        voice_frames: usize,
        params: &GenParams,
        noise_override: Option<&[f32]>,
        mut on_chunk: F,
    ) -> Result<GenStats, String> {
        let ldim = model.config.arch.ldim();
        let t_start = Timer::new();
        self.prefill(model, token_ids, voice_latents, voice_frames)?;
        let p_c = 1 + voice_frames + token_ids.len();
        #[cfg(not(target_arch = "wasm32"))]
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("GPU wait error: {e}"))?;
        let prefill_ms = t_start.ms();

        let mut vocos_state = self.vocoder.is_none().then(|| model.vocos.new_state());
        let mut gpu_state = self.vocoder.as_ref().map(|v| (v, v.state()));
        let mut rng = SimpleRng::new(params.seed);
        self.queue
            .write_buffer(&self.prev_buf, 0, bytemuck::cast_slice(&model.bos_emb));
        let mut noise = vec![0.; ldim * BATCH];
        let mut denorm_buf = Vec::new();
        let std_dev = params.temp.max(0.0).sqrt();
        let chunk_sz = params.chunk_frames.max(1);
        let prime_frames = if model.vocos.has_lookahead {
            model.vocos.cfg.lookahead_frames + 1
        } else {
            1
        };

        let mut limit = params.max_steps.min(self.kv_capacity - p_c);
        let mut steps_done = 0;
        let mut total_samples = 0;
        let mut ttfa_ms = 0.;
        let mut decode_ms = 0.;
        let mut vocos_ms = 0.;
        while steps_done < limit {
            let target = if total_samples == 0 {
                prime_frames
            } else {
                chunk_sz
            };
            let n = (limit - steps_done).min(target).min(BATCH);
            let timer = Timer::new();
            for (i, row) in noise[..n * ldim].chunks_exact_mut(ldim).enumerate() {
                let offset = (steps_done + i) * ldim;
                if let Some(src) = noise_override.and_then(|x| x.get(offset..offset + ldim)) {
                    row.copy_from_slice(src);
                } else {
                    rng.fill_normal(row, std_dev);
                }
            }
            let output = self.vocoder.as_ref().map(|v| &v.latents);
            let frames = self
                .decode_batch(p_c + steps_done, &noise[..n * ldim], ldim, output)
                .await?;
            let start = steps_done;
            decode_ms += timer.ms();
            for row in frames.chunks_exact(if output.is_some() { 1 } else { ldim + 1 }) {
                if steps_done >= params.min_steps_before_eos
                    && row[row.len() - 1] > params.eos_threshold
                {
                    limit = limit.min(steps_done + params.steps_after_eos.max(1));
                }
                for (i, value) in row[..row.len() - 1].iter().enumerate() {
                    denorm_buf.push(value * model.emb_std[i] + model.emb_mean[i]);
                }
                steps_done += 1;
                if steps_done == limit {
                    break;
                }
            }
            let timer = Timer::new();
            let buffered = steps_done - start;
            let pcm = if let Some((gpu, state)) = &mut gpu_state {
                gpu.decode(&self.device, &self.queue, buffered, state, false)
                    .await?
            } else {
                model
                    .vocos
                    .decode_step(&denorm_buf, buffered, vocos_state.as_mut().unwrap())
            };
            denorm_buf.clear();
            vocos_ms += timer.ms();
            if !pcm.is_empty() {
                if total_samples == 0 {
                    ttfa_ms = t_start.ms();
                }
                total_samples += pcm.len();
                if !on_chunk(&pcm) {
                    return Ok(GenStats {
                        steps: steps_done,
                        samples: total_samples,
                        prefill_ms,
                        ttfa_ms,
                        total_ms: t_start.ms(),
                        ..Default::default()
                    });
                }
            }
        }
        let timer = Timer::new();
        let tail = if let Some((gpu, state)) = &mut gpu_state {
            gpu.decode(&self.device, &self.queue, 0, state, true)
                .await?
        } else {
            model.vocos.flush(vocos_state.as_mut().unwrap())
        };
        vocos_ms += timer.ms();
        if !tail.is_empty() {
            if total_samples == 0 {
                ttfa_ms = t_start.ms();
            }
            total_samples += tail.len();
            on_chunk(&tail);
        }
        let total_ms = t_start.ms();
        Ok(GenStats {
            steps: steps_done,
            samples: total_samples,
            prefill_ms,
            ttfa_ms,
            total_ms,
            decode_ms_per_step: if steps_done > 0 {
                decode_ms / steps_done as f64
            } else {
                0.0
            },
            vocos_ms_per_step: if steps_done > 0 {
                vocos_ms / steps_done as f64
            } else {
                0.0
            },
        })
    }
}

#[cfg(all(test, feature = "wgpu-gpu"))]
mod tests;
