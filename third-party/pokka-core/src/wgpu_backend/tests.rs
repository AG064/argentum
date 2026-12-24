//! Hardware parity test. Run with POKKA_GPU_BUNDLE pointing to a Q4 release bundle.
use super::*;

fn close(actual: &[f32], expected: &[f32]) {
    assert_eq!(actual.len(), expected.len());
    let mut error = 0.;
    let mut energy = 0.;
    for (&a, &b) in actual.iter().zip(expected) {
        error += (a - b).powi(2);
        energy += b * b;
    }
    let relative_rms = (error / energy).sqrt();
    assert!(relative_rms < 0.02, "relative RMS error {relative_rms}");
}

#[test]
#[ignore = "requires a GPU and POKKA_GPU_BUNDLE"]
fn gpu_stream_parity() {
    let model = PokkaModel::from_dir(std::env::var("POKKA_GPU_BUNDLE").unwrap(), false).unwrap();
    let gpu = WgpuEngine::new_blocking(&model, 512).unwrap();
    assert!(gpu.vocoder.is_some());
    let (len, voice) = model.resolve_voice("en-us-f", None).unwrap();
    let ids = [
        11968, 12089, 2634, 224, 12015, 12044, 12029, 12035, 12016, 12034, 12026, 17,
    ];
    // Force EOS inside a batch. Ignore the speculative rows after the
    // requested tail and flush all convolution and overlap-add history.
    let params = GenParams {
        eos_threshold: f32::NEG_INFINITY,
        min_steps_before_eos: 7,
        steps_after_eos: 2,
        max_steps: 13,
        ..Default::default()
    };
    let (cpu, stats) = model.synthesize_tokens(&ids, voice, len, &params, None);
    assert_eq!(stats.steps, 9);
    for chunk_frames in [1, 4, 8, 3] {
        let mut audio = Vec::new();
        let mut sizes = Vec::new();
        let opts = GenParams {
            chunk_frames,
            ..params.clone()
        };
        let result = gpu
            .stream_tokens_blocking(&model, &ids, voice, len, &opts, None, |pcm| {
                sizes.push(pcm.len());
                audio.extend_from_slice(pcm);
            })
            .unwrap();
        assert_eq!(result.steps, stats.steps);
        assert_eq!(result.samples, stats.samples);
        assert_eq!(sizes[0], 1920);
        close(&audio, &cpu);
    }

    // Partial first chunk and an unaligned, longer prefix immediately after
    // several streams. Neither previous audio nor stale KV slots may leak.
    let longer = ids.repeat(13);
    let opts = GenParams {
        max_steps: 2,
        ..params
    };
    let (cpu, _) = model.synthesize_tokens(&longer, voice, len, &opts, None);
    let mut audio = Vec::new();
    gpu.stream_tokens_blocking(&model, &longer, voice, len, &opts, None, |pcm| {
        audio.extend_from_slice(pcm)
    })
    .unwrap();
    close(&audio, &cpu);
    assert!(gpu
        .stream_tokens_blocking(&model, &[0; 512], voice, len, &opts, None, |_| {})
        .is_err());
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "requires a GPU"]
fn wgpu_pokka11_compat() {
    let cases = [
        ("native_mini_q4_rope05", 640, None, 0.5f32, 4usize, false),
        ("native_mini_q8_rope05", 640, None, 0.5, 8, false),
        ("native_mini_q8_rope10_web", 640, None, 1.0, 8, true),
        ("flagship_q4_rope10", 1024, None, 1.0, 4, false),
    ];
    let voice = vec![0.05f32; 8 * 32];
    let ids = [1u32, 5, 12, 7, 3, 19, 2, 11];
    let params = GenParams {
        max_steps: 7,
        eos_threshold: f32::INFINITY,
        chunk_frames: 4,
        ..Default::default()
    };
    for (name, d_model, z_dim, rotary, bits, q8_flow) in cases {
        let mut model =
            crate::metal_backend::tests::synthetic_model(d_model, 2, z_dim, rotary, bits);
        if q8_flow {
            model.flow_net.cond_embed = model.flow_net.cond_embed.into_q8_if_dense();
            model.flow_net.fused_adaln = model.flow_net.fused_adaln.into_q8_if_dense();
            for blk in &mut model.flow_net.res_blocks {
                blk.mlp0 = blk.mlp0.clone().into_q8_if_dense();
                blk.mlp2 = blk.mlp2.clone().into_q8_if_dense();
            }
        }
        let (cpu, _) = model.synthesize_tokens(&ids, &voice, 8, &params, None);
        let gpu = WgpuEngine::new_blocking(&model, 128).unwrap();
        let mut audio = Vec::new();
        gpu.stream_tokens_blocking(&model, &ids, &voice, 8, &params, None, |pcm| {
            audio.extend_from_slice(pcm)
        })
        .unwrap();
        eprintln!("wgpu_pokka11_compat {name}: len={}", audio.len());
        close(&audio, &cpu);
    }
}
