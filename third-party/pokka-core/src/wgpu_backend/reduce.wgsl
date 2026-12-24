struct Shape {
    in_dim: u32,
    out_dim: u32,
    n_groups: u32,
    has_bias: u32,
}
@group(0) @binding(0) var<uniform> gp: Shape;
@group(0) @binding(1) var<storage,read> x: array<vec4f>;
@group(0) @binding(2) var<storage,read> w_packed: array<u32>;
@group(0) @binding(3) var<storage,read> weights: array<vec4f>;
@group(0) @binding(4) var<storage,read> w_qbiases: array<f32>;
@group(0) @binding(5) var<storage,read> w_bias: array<f32>;
@group(0) @binding(6) var<storage,read_write> y_out: array<f32>;

// Single SIMD group per output. Packed loads are contiguous across lanes.
// Each lane unpacks a full word, amortizing addressing and affine scaling.
@compute @workgroup_size(32)
fn simd_q4(@builtin(workgroup_id) wg: vec3u, @builtin(local_invocation_index) lane: u32) {
    let row = wg.x;
    var acc = 0.;
    for (var i = lane; i < gp.in_dim/8u; i += 32u) {
        let w = w_packed[row*(gp.in_dim/8u)+i];
        let g = row*gp.n_groups + i/8u;
        let sc = weights[g/4u][g%4u];
        let b = vec4f(w_qbiases[g]);
        let shift = vec4u(0,4,8,12);
        let lo = vec4f((vec4u(w) >> shift) & vec4u(15))*sc+b;
        let hi = vec4f((vec4u(w>>16u) >> shift) & vec4u(15))*sc+b;
        acc += dot(lo,x[i*2u]) + dot(hi,x[i*2u+1u]);
    }
    let sum = subgroupAdd(acc);
    if (lane == 0u) {
        var result = sum;
        if (gp.has_bias != 0u) { result += w_bias[row]; }
        y_out[row] = result;
    }
}

@compute @workgroup_size(32)
fn simd_q8(@builtin(workgroup_id) wg: vec3u, @builtin(local_invocation_index) lane: u32) {
    let row = wg.x;
    var acc = 0.;
    for (var i = lane; i < gp.in_dim/4u; i += 32u) {
        let w = w_packed[row*(gp.in_dim/4u)+i];
        let g = row*gp.n_groups + i/16u;
        let sc = weights[g/4u][g%4u];
        let b = vec4f(w_qbiases[g]);
        let q = (vec4u(w) >> vec4u(0,8,16,24)) & vec4u(255);
        acc += dot(vec4f(q)*sc + b, x[i]);
    }
    let sum = subgroupAdd(acc);
    if (lane == 0u) {
        var result = sum;
        if (gp.has_bias != 0u) { result += w_bias[row]; }
        y_out[row] = result;
    }
}

@compute @workgroup_size(32)
fn simd_dense(@builtin(workgroup_id) wg: vec3u, @builtin(local_invocation_index) lane: u32) {
    let row = wg.x;
    var acc = 0.;
    for (var i = lane; i < gp.in_dim/4u; i += 32u) {
        acc += dot(weights[row*(gp.in_dim/4u)+i],x[i]);
    }
    let sum = subgroupAdd(acc);
    if (lane == 0u) {
        var result = sum;
        if (gp.has_bias != 0u) { result += w_bias[row]; }
        y_out[row] = result;
    }
}
