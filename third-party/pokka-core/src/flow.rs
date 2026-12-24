use crate::config::ArchConfig;
use crate::ops::{fma_slice_f32, layer_norm, layer_norm_no_affine, silu, silu_inplace, QLinear};
use crate::safetensors::SafeTensors;

pub struct FlowResBlock {
    pub in_ln_w: Vec<f32>,
    pub in_ln_b: Vec<f32>,
    pub mlp0: QLinear,
    pub mlp2: QLinear,
}

pub struct FlowNet {
    pub model_channels: usize,
    pub in_channels: usize,
    pub input_proj: QLinear,
    pub cond_embed: QLinear,
    /// Precomputed `(time_embed[0](0.0) + time_embed[1](1.0)) / 2.0` for 1-step LSD decode.
    pub t_const: Vec<f32>,
    /// Fused 7-in-1 `adaLN_modulation` projection (`[model_channels] -> [(3*depth + 2)*model_channels]`).
    pub fused_adaln: QLinear,
    pub res_blocks: Vec<FlowResBlock>,
    pub final_linear: QLinear,
}

pub struct FlowScratch {
    pub hf: Vec<f32>,
    pub yf: Vec<f32>,
    pub yf_act: Vec<f32>,
    pub mods: Vec<f32>,
    pub u: Vec<f32>,
    pub m1: Vec<f32>,
    pub m2: Vec<f32>,
    pub vel: Vec<f32>,
}

impl FlowScratch {
    pub fn new(flow: &FlowNet) -> Self {
        let c = flow.model_channels;
        Self {
            hf: vec![0.0; c],
            yf: vec![0.0; c],
            yf_act: vec![0.0; c],
            mods: vec![0.0; flow.fused_adaln.out_dim],
            u: vec![0.0; c],
            m1: vec![0.0; c],
            m2: vec![0.0; c],
            vel: vec![0.0; flow.in_channels],
        }
    }
}

/// Evaluate `TimestepEmbedder` (`rms_var` with `ddof=1`, `eps=1e-5`) at scalar `t_val`.
fn eval_time_embed(st: &SafeTensors, prefix: &str, t_val: f32) -> Result<Vec<f32>, String> {
    let (_, freqs) = st.load_f32(&format!("{prefix}.freqs"))?;
    let half = freqs.len();
    let mut emb = vec![0.0f32; 2 * half];
    for i in 0..half {
        let arg = t_val * freqs[i];
        emb[i] = arg.cos();
        emb[half + i] = arg.sin();
    }
    let l0 = QLinear::load(st, &format!("{prefix}.mlp.0"), true)?;
    let l2 = QLinear::load(st, &format!("{prefix}.mlp.2"), true)?;
    let (_, alpha) = st.load_f32(&format!("{prefix}.mlp.3.alpha"))?;

    let mut h = vec![0.0f32; l0.out_dim];
    l0.matvec(&emb, &mut h);
    for v in h.iter_mut() {
        *v = silu(*v);
    }
    let mut out = vec![0.0f32; l2.out_dim];
    l2.matvec(&h, &mut out);

    // rms_var: eps + var(x, ddof=1)
    let n = out.len() as f32;
    let mean = out.iter().sum::<f32>() / n;
    let var = out.iter().map(|&v| (v - mean) * (v - mean)).sum::<f32>() / (n - 1.0);
    let inv = 1.0 / (var + 1e-5).sqrt();
    for i in 0..out.len() {
        out[i] = out[i] * alpha[i] * inv;
    }
    Ok(out)
}

impl FlowNet {
    /// Load `flow_lm.flow_net` from safetensors.
    /// Supports both standard MLX bundles (pre-fusing `time_embed` + `adaLN` on load) and
    /// pre-fused web bundles (`flow_lm.flow_net.t_const` + `flow_lm.flow_net.fused_adaln.*`).
    /// When `quantize_dense_to_q8` is true, any dense F32 large matmuls (`mlp0`, `mlp2`, `cond_embed`,
    /// `fused_adaln`) are quantized to Q8_64 in-memory for 3.5× lower memory bandwidth on CPU.
    pub fn load(
        st: &SafeTensors,
        arch: &ArchConfig,
        quantize_dense_to_q8: bool,
    ) -> Result<Self, String> {
        let p = "flow_lm.flow_net";
        let c = arch.flow_dim;
        let depth = arch.flow_depth;

        let input_proj = QLinear::load(st, &format!("{p}.input_proj"), true)?;
        let mut cond_embed = QLinear::load(st, &format!("{p}.cond_embed"), true)?;
        let final_linear = QLinear::load(st, &format!("{p}.final_layer.linear"), true)?;

        let t_const = if st.contains(&format!("{p}.t_const")) {
            st.load_f32(&format!("{p}.t_const"))?.1
        } else {
            let t0 = eval_time_embed(st, &format!("{p}.time_embed.0"), 0.0)?;
            let t1 = eval_time_embed(st, &format!("{p}.time_embed.1"), 1.0)?;
            t0.iter()
                .zip(t1.iter())
                .map(|(a, b)| 0.5 * (a + b))
                .collect()
        };

        let mut fused_adaln = if st.contains(&format!("{p}.fused_adaln.weight")) {
            QLinear::load(st, &format!("{p}.fused_adaln"), true)?
        } else {
            let total_out = (3 * depth + 2) * c;
            let mut w_cat = Vec::with_capacity(total_out * c);
            let mut b_cat = Vec::with_capacity(total_out);
            for i in 0..depth {
                let (_, w) =
                    st.load_f32(&format!("{p}.res_blocks.{i}.adaLN_modulation.1.weight"))?;
                let (_, b) = st.load_f32(&format!("{p}.res_blocks.{i}.adaLN_modulation.1.bias"))?;
                w_cat.extend_from_slice(&w);
                b_cat.extend_from_slice(&b);
            }
            let (_, fw) = st.load_f32(&format!("{p}.final_layer.adaLN_modulation.1.weight"))?;
            let (_, fb) = st.load_f32(&format!("{p}.final_layer.adaLN_modulation.1.bias"))?;
            w_cat.extend_from_slice(&fw);
            b_cat.extend_from_slice(&fb);
            if quantize_dense_to_q8 && c.is_multiple_of(64) {
                QLinear::from_dense_as_q8(c, total_out, &w_cat, Some(b_cat))
            } else {
                QLinear::from_dense(c, total_out, w_cat, Some(b_cat))
            }
        };

        if quantize_dense_to_q8 {
            cond_embed = cond_embed.into_q8_if_dense();
            fused_adaln = fused_adaln.into_q8_if_dense();
        }

        let mut res_blocks = Vec::with_capacity(depth);
        for i in 0..depth {
            let bp = format!("{p}.res_blocks.{i}");
            let (_, in_ln_w) = st.load_f32(&format!("{bp}.in_ln.weight"))?;
            let (_, in_ln_b) = st.load_f32(&format!("{bp}.in_ln.bias"))?;
            let mut mlp0 = QLinear::load(st, &format!("{bp}.mlp.0"), true)?;
            let mut mlp2 = QLinear::load(st, &format!("{bp}.mlp.2"), true)?;
            if quantize_dense_to_q8 {
                mlp0 = mlp0.into_q8_if_dense();
                mlp2 = mlp2.into_q8_if_dense();
            }
            res_blocks.push(FlowResBlock {
                in_ln_w,
                in_ln_b,
                mlp0,
                mlp2,
            });
        }

        Ok(Self {
            model_channels: c,
            in_channels: arch.ldim(),
            input_proj,
            cond_embed,
            t_const,
            fused_adaln,
            res_blocks,
            final_linear,
        })
    }

    /// 1-step LSD decode: `next_lat = noise + flow_net(z, s=0, t=1, noise)`.
    pub fn step_1(&self, z: &[f32], noise: &[f32], sc: &mut FlowScratch, out: &mut [f32]) {
        let c = self.model_channels;
        self.input_proj.matvec(noise, &mut sc.hf);
        self.cond_embed.matvec(z, &mut sc.yf);
        for i in 0..c {
            sc.yf_act[i] = sc.yf[i] + self.t_const[i];
        }
        silu_inplace(&mut sc.yf_act);
        self.fused_adaln.matvec(&sc.yf_act, &mut sc.mods);

        let mut off = 0;
        for blk in &self.res_blocks {
            let sh = &sc.mods[off..off + c];
            let sc_v = &sc.mods[off + c..off + 2 * c];
            let gt = &sc.mods[off + 2 * c..off + 3 * c];
            off += 3 * c;

            layer_norm(&sc.hf, &blk.in_ln_w, &blk.in_ln_b, 1e-6, &mut sc.u);
            for i in 0..c {
                sc.u[i] = sc.u[i] * (1.0 + sc_v[i]) + sh[i];
            }
            blk.mlp0.matvec(&sc.u, &mut sc.m1);
            silu_inplace(&mut sc.m1);
            blk.mlp2.matvec(&sc.m1, &mut sc.m2);
            fma_slice_f32(&mut sc.hf, &sc.m2, gt);
        }

        let f_sh = &sc.mods[off..off + c];
        let f_sc = &sc.mods[off + c..off + 2 * c];
        layer_norm_no_affine(&sc.hf, 1e-6, &mut sc.u);
        for i in 0..c {
            sc.u[i] = sc.u[i] * (1.0 + f_sc[i]) + f_sh[i];
        }
        self.final_linear.matvec(&sc.u, &mut sc.vel);
        for i in 0..self.in_channels {
            out[i] = noise[i] + sc.vel[i];
        }
    }
}
