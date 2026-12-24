//! Frame-local sampling matching MLX's keyed normal(shape=(1, ldim)) calls.
//! All Rust backends advance the key once per frame, regardless of batching.
pub struct SimpleRng([u32; 2]);

fn threefry([a, b]: [u32; 2], left: u32, right: u32) -> [u32; 2] {
    // Threefry2x32-20, with a key injection after every four rounds.
    const ROT: [u32; 8] = [13, 15, 26, 6, 17, 29, 16, 24];
    let keys = [a, b, a ^ b ^ 0x1bd11bda];
    let (mut x, mut y) = (left.wrapping_add(a), right.wrapping_add(b));
    for i in 0..20 {
        x = x.wrapping_add(y);
        y = y.rotate_left(ROT[i % 8]) ^ x;
        if i % 4 == 3 {
            let step = i / 4 + 1;
            x = x.wrapping_add(keys[step % 3]);
            y = y
                .wrapping_add(keys[(step + 1) % 3])
                .wrapping_add(step as u32);
        }
    }
    [x, y]
}

fn normal(bits: u32) -> f32 {
    // Uniform over the open interval (-1, 1), followed by the single
    // precision inverse-erf approximation from Giles (2010).
    let edge = f32::from_bits(1f32.to_bits() - 1);
    let x = (bits as f32 * (2.0 / 4294967296.0) - edge).min(edge);
    let w = -((1. - x) * (1. + x)).ln();
    let (t, coeffs) = if w < 5. {
        (
            w - 2.5,
            [
                2.8102264e-8,
                3.4327394e-7,
                -3.5233877e-6,
                -4.3915065e-6,
                0.00021858087,
                -0.001253725,
                -0.0041776816,
                0.24664073,
                1.5014094,
            ],
        )
    } else {
        (
            w.sqrt() - 3.,
            [
                -0.00020021426,
                0.00010095056,
                0.0013493432,
                -0.0036734284,
                0.0057395087,
                -0.0076224613,
                0.009438871,
                1.001674,
                2.8329768,
            ],
        )
    };
    let p = coeffs.into_iter().fold(0f32, |p, c| p.mul_add(t, c));
    std::f32::consts::SQRT_2 * (p * x)
}

impl SimpleRng {
    pub fn new(seed: u64) -> Self {
        Self([(seed >> 32) as u32, seed as u32])
    }

    pub fn fill_normal(&mut self, dst: &mut [f32], std: f32) {
        let [a, c] = threefry(self.0, 0, 2);
        let [b, d] = threefry(self.0, 1, 3);
        self.0 = [a, b];
        let n = dst.len().div_ceil(2);
        let (left, right) = dst.split_at_mut(n);
        for (i, v) in left.iter_mut().enumerate() {
            let [x, y] = threefry(
                [c, d],
                i as u32,
                if i < right.len() { (i + n) as u32 } else { 0 },
            );
            *v = normal(x) * std;
            if let Some(r) = right.get_mut(i) {
                *r = normal(y) * std;
            }
        }
    }
}

#[test]
fn matches_mlx_seed_470() {
    let mut rng = SimpleRng::new(470);
    let mut frame = [0.; 32];
    for expected in [
        [
            -0.09437954,
            -0.65780336,
            -1.5944144,
            1.3573525,
            -1.7449994,
            0.5507706,
        ],
        [
            0.01748154,
            1.5440935,
            0.6433053,
            -1.4951944,
            0.5288848,
            -0.70646244,
        ],
    ] {
        rng.fill_normal(&mut frame, 1.);
        for (&a, b) in frame.iter().zip(expected) {
            assert!((a - b).abs() < 2e-6, "{a} vs {b}");
        }
    }
    assert!(normal(0).is_finite() && normal(u32::MAX).is_finite());
}
