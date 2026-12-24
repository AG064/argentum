//! Stateful Vocos. Each convolution retains its left context plus unconsumed
//! lookahead. Flush pads each layer independently, as in the CPU implementation.
use super::{alloc_rw, group, read_floats, upload_f32, GpuLinear, BATCH};
use crate::ops::QLinear;
use crate::vocos::CausalConv1d;
use crate::PokkaModel;
use wgpu::{
    util::DeviceExt, Buffer, BufferUsages as Usage, CommandEncoder, ComputePipeline, Device,
};

struct Op {
    pipeline: ComputePipeline,
    group: wgpu::BindGroup,
    width: u32,
    tiled: bool,
}
impl Op {
    fn run(&self, pass: &mut wgpu::ComputePass, rows: usize) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.dispatch_workgroups(
            self.width,
            if self.tiled { rows.div_ceil(32) } else { rows } as u32,
            1,
        );
    }
}

struct Stage {
    input: Buffer,
    padded: Buffer,
    history: Buffer,
    left: usize,
    right: usize,
    stride: u64,
    ops: Vec<Op>,
}

impl Stage {
    fn encode(
        &self,
        enc: &mut CommandEncoder,
        rows: usize,
        pending: &mut usize,
        first: bool,
        flush: bool,
    ) -> usize {
        let prior = self.left + *pending;
        let available = rows + *pending;
        *pending = if flush { 0 } else { available.min(self.right) };
        let emit = available - *pending;
        let bytes = self.stride;
        if first {
            enc.clear_buffer(&self.history, 0, None);
        }
        if prior > 0 {
            enc.copy_buffer_to_buffer(&self.history, 0, &self.padded, 0, prior as u64 * bytes);
        }
        if rows > 0 {
            enc.copy_buffer_to_buffer(
                &self.input,
                0,
                &self.padded,
                prior as u64 * bytes,
                rows as u64 * bytes,
            );
        }
        if flush && self.right > 0 {
            enc.clear_buffer(
                &self.padded,
                (prior + rows) as u64 * bytes,
                Some(self.right as u64 * bytes),
            );
        }
        if !flush && self.left + *pending > 0 {
            enc.copy_buffer_to_buffer(
                &self.padded,
                emit as u64 * bytes,
                &self.history,
                0,
                (self.left + *pending) as u64 * bytes,
            );
        }
        if emit > 0 {
            let mut pass = enc.begin_compute_pass(&Default::default());
            for op in &self.ops {
                op.run(&mut pass, emit);
            }
        }
        emit
    }
}

pub(super) struct GpuVocos {
    pub(super) latents: Buffer,
    denorm: Op,
    stages: Vec<Stage>,
    up_norm: Op,
    upsample: usize,
    final_ops: Vec<Op>,
    overlap: Op,
    windows: Buffer,
    history: Buffer,
    pcm: Buffer,
    readback: Buffer,
    delay: usize,
}

pub(super) struct State {
    pending: Vec<usize>,
    skip: usize,
    first: bool,
}

impl GpuVocos {
    pub(super) fn new(
        device: &Device,
        model: &PokkaModel,
        linear_layout: &wgpu::BindGroupLayout,
        mm: &[ComputePipeline],
    ) -> Option<Self> {
        let v = &model.vocos;
        let cfg = &v.cfg;
        let d = cfg.dim;
        let up = cfg.upsample_factor;
        // Other FFT layouts retain the reference implementation.
        if cfg.n_fft != 960
            || cfg.hop_length != 240
            || cfg.istft_lookahead_hops > 3
            || !d.is_multiple_of(16)
            || v.blocks.iter().any(|b| b.intermediate_dim % 16 != 0)
        {
            return None;
        }
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("vocos"),
            source: wgpu::ShaderSource::Wgsl(include_str!("vocos.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vocos"),
            entries: &(0..5)
                .map(|binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: if binding == 4 {
                            wgpu::BufferBindingType::Uniform
                        } else {
                            wgpu::BufferBindingType::Storage {
                                read_only: binding != 3,
                            }
                        },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect::<Vec<_>>(),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipe = |name| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let conv = pipe("conv");
        let norm = pipe("norm");
        let gelu = pipe("gelu");
        let residual = pipe("residual");
        let dummy = upload_f32(device, &[0.]);
        let weights = |x: &[f32]| upload_f32(device, x);
        let op = |pipeline: &ComputePipeline,
                  x: &Buffer,
                  w: &Buffer,
                  b: &Buffer,
                  y: &Buffer,
                  params: [u32; 4],
                  width: usize| {
            let u = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&params),
                usage: Usage::UNIFORM,
            });
            Op {
                pipeline: pipeline.clone(),
                group: group(device, &layout, &[x, w, b, y, &u]),
                width: width as u32,
                tiled: false,
            }
        };
        let linear = |l: &QLinear, x: &Buffer, y: &Buffer| {
            let l = GpuLinear::upload(device, l);
            let idx = l.kind as usize;
            Op {
                pipeline: mm[idx].clone(),
                group: l.bind(device, linear_layout, x, y),
                width: l.out_dim.div_ceil(32),
                tiled: true,
            }
        };
        let ln = |x: &Buffer, w: &[f32], b: &[f32], y: &Buffer| {
            op(
                &norm,
                x,
                &weights(w),
                &weights(b),
                y,
                [d as u32, 0, 0, 0],
                1,
            )
        };
        let buf = |n| alloc_rw(device, n, Usage::COPY_SRC | Usage::COPY_DST);
        let max_hops = (BATCH + v.pre_conv.right_pad) * up
            + v.blocks.iter().map(|b| b.dwconv.right_pad).sum::<usize>();
        let rows = max_hops.next_multiple_of(32);
        let input = buf(cfg.in_dim * BATCH);
        let latents = buf(cfg.in_dim * BATCH);
        let denorm = op(
            &pipe("denorm"),
            &latents,
            &weights(&model.emb_std),
            &weights(&model.emb_mean),
            &input,
            [cfg.in_dim as u32, 0, 0, 0],
            cfg.in_dim.div_ceil(64),
        );
        let h = buf(rows * d);
        let tmp = buf(rows * d);
        let normalized = buf(rows * d);
        let mid = buf(rows * cfg.mult * d);
        let expanded = buf((BATCH + v.pre_conv.right_pad).next_multiple_of(32) * up * d);
        let stage = |c: &CausalConv1d, input: &Buffer| {
            let cin = c.in_channels;
            let pad = c.left_pad + c.right_pad;
            let padded = buf((max_hops + pad) * cin);
            let params = [
                d as u32,
                cin as u32,
                c.kernel_size as u32,
                c.left_pad as u32,
            ];
            let apply = op(
                &conv,
                &padded,
                &weights(&c.weight),
                &weights(&c.bias),
                &tmp,
                params,
                d.div_ceil(64),
            );
            Stage {
                input: input.clone(),
                padded,
                history: buf(pad * cin),
                stride: (cin * 4) as u64,
                left: c.left_pad,
                right: c.right_pad,
                ops: vec![apply],
            }
        };
        let mut pre = stage(&v.pre_conv, &input);
        pre.ops
            .push(ln(&tmp, &v.pre_norm_w, &v.pre_norm_b, &normalized));
        pre.ops.push(linear(&v.up_proj, &normalized, &expanded));
        let up_norm = ln(&expanded, &v.up_norm_w, &v.up_norm_b, &h);
        let mut stages = vec![pre];
        for block in &v.blocks {
            let mut s = stage(&block.dwconv, &h);
            let width = block.intermediate_dim;
            s.ops.extend([
                ln(&tmp, &block.norm_w, &block.norm_b, &normalized),
                linear(&block.pwconv1, &normalized, &mid),
                op(
                    &gelu,
                    &dummy,
                    &dummy,
                    &dummy,
                    &mid,
                    [width as u32, 0, 0, 0],
                    width.div_ceil(64),
                ),
                linear(&block.pwconv2, &mid, &tmp),
                op(
                    &residual,
                    &tmp,
                    &weights(&block.gamma),
                    &s.padded,
                    &h,
                    [d as u32, 0, 0, s.left as u32],
                    d.div_ceil(64),
                ),
            ]);
            stages.push(s);
        }
        let spec = buf(rows * 962);
        let windows = buf((max_hops + 6) * 960);
        let history = buf(3 * 960);
        let pcm = buf((max_hops + 3) * 240);
        let twiddles: Vec<_> = (0..960)
            .flat_map(|i| {
                let (s, c) = (std::f64::consts::TAU * i as f64 / 960.).sin_cos();
                [c as f32, s as f32]
            })
            .collect();
        let final_ops = vec![
            ln(&h, &v.final_norm_w, &v.final_norm_b, &normalized),
            linear(&v.head, &normalized, &spec),
            op(
                &pipe("inverse"),
                &spec,
                &weights(&v.window_norm),
                &weights(&twiddles),
                &windows,
                [cfg.log_mag_min.to_bits(), cfg.log_mag_max.to_bits(), 0, 0],
                1,
            ),
        ];
        let overlap = op(&pipe("overlap"), &windows, &dummy, &dummy, &pcm, [0; 4], 4);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pcm"),
            size: pcm.size(),
            usage: Usage::COPY_DST | Usage::MAP_READ,
            mapped_at_creation: false,
        });
        Some(Self {
            latents,
            denorm,
            stages,
            up_norm,
            upsample: up,
            final_ops,
            overlap,
            windows,
            history,
            pcm,
            readback,
            delay: cfg.istft_lookahead_hops,
        })
    }

    pub(super) fn state(&self) -> State {
        State {
            pending: vec![0; self.stages.len()],
            skip: self.delay,
            first: true,
        }
    }

    pub(super) async fn decode(
        &self,
        device: &Device,
        queue: &wgpu::Queue,
        mut rows: usize,
        state: &mut State,
        flush: bool,
    ) -> Result<Vec<f32>, String> {
        let mut enc = device.create_command_encoder(&Default::default());
        if rows > 0 {
            self.denorm
                .run(&mut enc.begin_compute_pass(&Default::default()), rows);
        }
        for (i, stage) in self.stages.iter().enumerate() {
            rows = stage.encode(&mut enc, rows, &mut state.pending[i], state.first, flush);
            if i == 0 && rows > 0 {
                rows *= self.upsample;
                self.up_norm
                    .run(&mut enc.begin_compute_pass(&Default::default()), rows);
            }
        }
        if state.first {
            enc.clear_buffer(&self.history, 0, None);
        }
        state.first = false;
        enc.copy_buffer_to_buffer(&self.history, 0, &self.windows, 0, self.history.size());
        if rows > 0 {
            let mut pass = enc.begin_compute_pass(&Default::default());
            for op in &self.final_ops {
                op.run(&mut pass, rows);
            }
        }
        if flush && self.delay > 0 {
            enc.clear_buffer(
                &self.windows,
                ((rows + 3) * 960 * 4) as u64,
                Some((self.delay * 960 * 4) as u64),
            );
            rows += self.delay;
        } else {
            enc.copy_buffer_to_buffer(
                &self.windows,
                (rows * 960 * 4) as u64,
                &self.history,
                0,
                self.history.size(),
            );
        }
        let drop = rows.min(state.skip);
        state.skip -= drop;
        let samples = (rows - drop) * 240;
        if samples > 0 {
            self.overlap
                .run(&mut enc.begin_compute_pass(&Default::default()), rows);
            enc.copy_buffer_to_buffer(
                &self.pcm,
                (drop * 240 * 4) as u64,
                &self.readback,
                0,
                (samples * 4) as u64,
            );
        }
        queue.submit(Some(enc.finish()));
        if samples == 0 {
            return Ok(Vec::new());
        }
        read_floats(device, &self.readback, samples).await
    }
}
