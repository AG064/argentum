// Streaming Vocos. Inputs to convolutions include cached left context and
// pending right context. All other matrices have time on the leading axis.
@group(0) @binding(0) var<storage,read> x: array<f32>;
@group(0) @binding(1) var<storage,read> w: array<f32>;
@group(0) @binding(2) var<storage,read> b: array<f32>;
@group(0) @binding(3) var<storage,read_write> y: array<f32>;
@group(0) @binding(4) var<uniform> param: vec4u;

@compute @workgroup_size(64)
fn conv(@builtin(global_invocation_id) id: vec3u) {
    let c = id.x;
    let dim = param.x;
    let cin = param.y;
    let k = param.z;
    if (c >= dim) { return; }
    var a = b[c];
    if (cin == dim) {
        for (var j = 0u; j < k; j++) {
            a = fma(w[c*k+j], x[(id.y+j)*dim+c], a);
        }
    } else {
        for (var j = 0u; j < k*cin; j++) {
            a = fma(w[c*k*cin+j], x[id.y*cin+j], a);
        }
    }
    y[id.y*dim+c] = a;
}

var<workgroup> partial: array<vec2f,64>;
@compute @workgroup_size(64)
fn norm(@builtin(workgroup_id) wg: vec3u, @builtin(local_invocation_index) lane: u32) {
    let dim = param.x;
    let off = wg.y*dim;
    var sums = vec2f(0.);
    for (var c = lane; c < dim; c+=64u) {
        let v = x[off+c];
        sums += vec2f(v,v*v);
    }
    partial[lane] = sums;
    workgroupBarrier();
    for (var i=32u; i>0u; i/=2u) {
        if (lane < i) { partial[lane] += partial[lane+i]; }
        workgroupBarrier();
    }
    let moments = partial[0]/f32(dim);
    let inv = inverseSqrt(max(0.,moments.y-moments.x*moments.x)+1e-6);
    for (var c = lane; c < dim; c+=64u) {
        y[off+c] = (x[off+c]-moments.x)*inv*w[c]+b[c];
    }
}

@compute @workgroup_size(64)
fn gelu(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= param.x) {return;}
    let i = id.y*param.x+id.x;
    let v = y[i];
    // Abramowitz and Stegun 7.1.26, erf(v / sqrt(2)).
    let z = abs(v)*0.70710678118;
    let t = 1./(1.+0.3275911*z);
    let p = ((((1.061405429*t-1.453152027)*t+1.421413741)*t-0.284496736)*t+0.254829592)*t;
    y[i] = 0.5*v*(1.+sign(v)*(1.-p*exp(-z*z)));
}

@compute @workgroup_size(64)
fn residual(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= param.x) {return;}
    let i = id.y*param.x+id.x;
    y[i] = x[i]*w[id.x] + b[i+param.w*param.x];
}

// 960 = 15 x 64. Invert 15 interleaved radix-2 transforms in parallel,
// then combine the 15 bins per real sample with precomputed twiddles.
var<workgroup> fft: array<vec2f,960>;
fn twiddle(k: u32) -> vec2f {
    let i = (k%960u)*2u;
    return vec2f(b[i],b[i+1u]);
}
fn mul(a: vec2f, z: vec2f) -> vec2f {
    return vec2f(a.x*z.x-a.y*z.y,a.x*z.y+a.y*z.x);
}
@compute @workgroup_size(128)
fn inverse(@builtin(workgroup_id) wg: vec3u, @builtin(local_invocation_index) lane: u32) {
    for (var i=lane; i<960u; i+=128u) {
        let k = i/64u + 15u*(reverseBits(i%64u)>>26u);
        let off = wg.y*962u + min(k,960u-k);
        let mag = exp(clamp(x[off],bitcast<f32>(param.x),bitcast<f32>(param.y)));
        let phase = x[off+481u];
        let imag = select(sin(phase),0.,k==0u || k==480u);
        fft[i] = mag*vec2f(cos(phase),select(imag,-imag,k>480u));
    }
    workgroupBarrier();
    for (var half_len=1u; half_len<64u; half_len*=2u) {
        for (var i=lane; i<480u; i+=128u) {
            let j = i%half_len;
            let a = i*2u-j;
            let u = fft[a];
            let v = mul(fft[a+half_len],twiddle(j*(480u/half_len)));
            fft[a] = u+v;
            fft[a+half_len] = u-v;
        }
        workgroupBarrier();
    }
    for (var i=lane; i<960u; i+=128u) {
        var sample = 0.;
        for (var j=0u; j<15u; j++) {
            sample += mul(fft[j*64u+i%64u],twiddle(i*j)).x;
        }
        y[(wg.y+3u)*960u+i] = sample*w[i];
    }
}

@compute @workgroup_size(64)
fn overlap(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= 240u) { return; }
    let i = id.y*960u+id.x;
    y[id.y*240u+id.x] = x[i+2880u]+x[i+2160u]+x[i+1440u]+x[i+720u];
}

@compute @workgroup_size(64)
fn denorm(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= param.x) {return;}
    let i = id.y*param.x+id.x;
    y[i] = x[i]*w[id.x]+b[id.x];
}
