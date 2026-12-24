// One workgroup computes 32 tokens x 32 outputs. Each lane reuses
// one dequantized weight vector across eight rows of the input tile.
var<workgroup> lhs: array<vec4f, 512>;
fn unpack(row: u32, col: u32, bits: u32) -> vec4f {
    let iw = row * gp.in_dim + col;
    if (row >= gp.out_dim) {
        return vec4f(0.);
    } else if (bits == 32u) {
        return vec4f(w_scales[iw], w_scales[iw+1u], w_scales[iw+2u], w_scales[iw+3u]);
    } else {
        let group = iw / 64u;
        var q: vec4u;
        if (bits == 4u) {
            let word = w_packed[iw/8u] >> ((iw & 4u) * 4u);
            q = (vec4u(word) >> vec4u(0,4,8,12)) & vec4u(15);
        } else {
            q = (vec4u(w_packed[iw/4u]) >> vec4u(0,8,16,24)) & vec4u(255);
        }
        return vec4f(q) * w_scales[group] + vec4f(w_qbiases[group]);
    }

}
fn tile(wg: vec3u, lid: vec3u, bits: u32) {
    let row = wg.x*32u+lid.x;
    let t = wg.y*32u;
    let lane = lid.y*32u+lid.x;
    let a = lid.y*128u;
    var lo = vec4f(0.);
    var hi = vec4f(0.);
    for (var k=0u;k<gp.in_dim;k+=64u) {
        for (var l=lane;l<512u;l+=128u) {
            let ix = (t+l/16u)*gp.in_dim+k+(l%16u)*4u;
            if (k+(l%16u)*4u<gp.in_dim) {
                lhs[l]=vec4f(x_in[ix],x_in[ix+1u],x_in[ix+2u],x_in[ix+3u]);
            }
        }
        workgroupBarrier();
        for (var i=0u;i<min(16u,(gp.in_dim-k)/4u);i++) {
            let w = unpack(row,k+i*4u,bits);
            lo += w * mat4x4f(lhs[a+i],lhs[a+i+16u],lhs[a+i+32u],lhs[a+i+48u]);
            hi += w * mat4x4f(lhs[a+i+64u],lhs[a+i+80u],lhs[a+i+96u],lhs[a+i+112u]);
        }
        workgroupBarrier();
    }
    if (row >= gp.out_dim) { return; }
    if (gp.has_bias!=0u) {
        lo+=vec4f(w_bias[row]);
        hi+=vec4f(w_bias[row]);
    }
    let offset = (t+lid.y*8u)*gp.out_dim+row;
    y_out[offset+0u*gp.out_dim] = lo[0];
    y_out[offset+1u*gp.out_dim] = lo[1];
    y_out[offset+2u*gp.out_dim] = lo[2];
    y_out[offset+3u*gp.out_dim] = lo[3];
    y_out[offset+4u*gp.out_dim] = hi[0];
    y_out[offset+5u*gp.out_dim] = hi[1];
    y_out[offset+6u*gp.out_dim] = hi[2];
    y_out[offset+7u*gp.out_dim] = hi[3];
 }
@compute @workgroup_size(32,4)
fn q4_mm(@builtin(workgroup_id) wg: vec3u, @builtin(local_invocation_id) lid: vec3u) { tile(wg,lid,4u); }
@compute @workgroup_size(32,4)
fn q8_mm(@builtin(workgroup_id) wg: vec3u, @builtin(local_invocation_id) lid: vec3u) { tile(wg,lid,8u); }
@compute @workgroup_size(32,4)
fn dense_mm(@builtin(workgroup_id) wg: vec3u, @builtin(local_invocation_id) lid: vec3u) { tile(wg,lid,32u); }
