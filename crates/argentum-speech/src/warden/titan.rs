// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The Titan effect: a bigger chest, stepped pitch, rasp, drive and a metal hull.
//! It works while speech is still being made and needs about 0.1 seconds of sound
//! ahead of what it hands over. Its levels are fixed for the Warden voice.

use realfft::{num_complex::Complex, ComplexToReal, RealFftPlanner, RealToComplex};
use std::collections::VecDeque;
use std::f64::consts::PI;
use std::sync::Arc;

pub const RATE: usize = 24_000;
/// Pitch is looked at once per this many samples.
const HOP: usize = 240;
/// The Warden voice's usual pitch. A fixed one keeps every sentence in one key.
const USUAL_HZ: f64 = 73.0;
/// Natural minor, in semitones.
const SCALE: [i32; 7] = [0, 2, 3, 5, 7, 8, 10];

/// Two poles and two zeros.
#[derive(Clone)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    const fn new(b: [f64; 3], a: [f64; 2]) -> Self {
        Self { b, a, z: [0.0; 2] }
    }

    fn pass(high: bool, hz: f64, q: f64) -> Self {
        let w = 2.0 * PI * hz / RATE as f64;
        let (alpha, cos) = (w.sin() / (2.0 * q), w.cos());
        let a0 = 1.0 + alpha;
        let (edge, middle) = if high {
            ((1.0 + cos) / 2.0, -(1.0 + cos))
        } else {
            ((1.0 - cos) / 2.0, 1.0 - cos)
        };
        Self::new(
            [edge / a0, middle / a0, edge / a0],
            [-2.0 * cos / a0, (1.0 - alpha) / a0],
        )
    }

    fn high(hz: f64) -> Self {
        Self::pass(true, hz, std::f64::consts::FRAC_1_SQRT_2)
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The sound of a few milliseconds ago.
struct Delay(VecDeque<f64>);

impl Delay {
    fn new(samples: usize) -> Self {
        Self(vec![0.0; samples].into())
    }

    fn run(&mut self, x: f64) -> f64 {
        self.0.push_back(x);
        self.0.pop_front().unwrap_or(x)
    }
}

/// A tuned metal resonator.
struct Ring {
    past: Delay,
    keep: f64,
    last: f64,
}

impl Ring {
    fn new(hz: usize, keep: f64) -> Self {
        Self {
            past: Delay::new(RATE / hz - 1),
            keep,
            last: 0.0,
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let before = self.past.run(self.last);
        self.last = (1.0 - self.keep) * x + self.keep * before;
        self.last
    }
}

/// Uneven saturation, made at four times the rate so it stays warm, not harsh.
struct Drive {
    taps: Vec<f64>,
    raw: VecDeque<f64>,
    bent: VecDeque<f64>,
}

impl Drive {
    /// How late its output is.
    const LATE: usize = 20;
    const HALF: usize = 40;

    fn new() -> Self {
        // A windowed sinc: the low pass that goes with resampling by four.
        let bessel = |x: f64| {
            let (mut sum, mut term) = (1.0, 1.0);
            for k in 1..30 {
                term *= (x / 2.0 / f64::from(k)).powi(2);
                sum += term;
            }
            sum
        };
        let half = Self::HALF as f64;
        let mut taps = (0..=2 * Self::HALF)
            .map(|i| {
                let t = i as f64 - half;
                let sinc = if t == 0.0 {
                    0.25
                } else {
                    (PI * t / 4.0).sin() / (PI * t)
                };
                sinc * bessel(5.0 * (1.0 - (t / half).powi(2)).max(0.0).sqrt())
            })
            .collect::<Vec<_>>();
        let sum: f64 = taps.iter().sum();
        taps.iter_mut().for_each(|tap| *tap /= sum);
        Self {
            raw: vec![0.0; 21].into(),
            bent: vec![0.0; taps.len() + 3].into(),
            taps,
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        const LEAN: f64 = 0.12;
        self.raw.push_front(x);
        self.raw.pop_back();
        for phase in 0..4 {
            let up: f64 = self
                .raw
                .iter()
                .zip(self.taps[phase..].iter().step_by(4))
                .map(|(x, tap)| x * tap * 4.0)
                .sum();
            self.bent.push_front((7.0 * up + LEAN).tanh() - LEAN.tanh());
            self.bent.pop_back();
        }
        // `bent` now ends three steps past this sample's first one.
        self.bent
            .iter()
            .skip(3)
            .zip(&self.taps)
            .map(|(x, tap)| x * tap)
            .sum()
    }
}

/// A short metal room, as a recorded echo of 0.5 seconds.
struct Hall {
    ahead: Arc<dyn RealToComplex<f32>>,
    back: Arc<dyn ComplexToReal<f32>>,
    echo: Vec<Vec<Complex<f32>>>,
    heard: VecDeque<Vec<Complex<f32>>>,
    block: Vec<f32>,
}

impl Hall {
    const BLOCK: usize = 1024;

    fn new() -> Self {
        const PEAK: f32 = 0.109_731_52 / 32_767.0;
        let mut plan = RealFftPlanner::new();
        let ahead = plan.plan_fft_forward(2 * Self::BLOCK);
        let back = plan.plan_fft_inverse(2 * Self::BLOCK);
        let echo = include_bytes!("../../assets/titan-hall.i16")
            .as_chunks()
            .0
            .iter()
            .map(|bytes| f32::from(i16::from_le_bytes(*bytes)) * PEAK / (2 * Self::BLOCK) as f32)
            .collect::<Vec<_>>()
            .chunks(Self::BLOCK)
            .map(|part| {
                let mut input = part.to_vec();
                input.resize(2 * Self::BLOCK, 0.0);
                Self::spectrum(&*ahead, &mut input)
            })
            .collect::<Vec<_>>();
        Self {
            heard: VecDeque::with_capacity(echo.len()),
            ahead,
            back,
            echo,
            block: vec![0.0; Self::BLOCK],
        }
    }

    fn spectrum(fft: &dyn RealToComplex<f32>, input: &mut [f32]) -> Vec<Complex<f32>> {
        let mut out = fft.make_output_vec();
        // Only wrong lengths fail, and both come from the plan.
        let _ = fft.process(input, &mut out);
        out
    }

    /// The echo of one whole block.
    fn run(&mut self, block: &[f32]) -> Vec<f32> {
        let mut input = std::mem::replace(&mut self.block, block.to_vec());
        input.extend_from_slice(block);
        self.heard
            .push_front(Self::spectrum(&*self.ahead, &mut input));
        self.heard.truncate(self.echo.len());
        let mut sum = self.back.make_input_vec();
        for (heard, echo) in self.heard.iter().zip(&self.echo) {
            for ((sum, a), b) in sum.iter_mut().zip(heard).zip(echo) {
                *sum += a * b;
            }
        }
        for edge in [0, Self::BLOCK] {
            sum[edge].im = 0.0;
        }
        let _ = self.back.process(&mut sum, &mut input);
        input.split_off(Self::BLOCK)
    }
}

/// A steady coefficient that forgets the past over `ms`.
fn forget(ms: f64) -> f64 {
    (-1.0 / (RATE as f64 * ms / 1000.0)).exp()
}

/// One moment of the retuned voice.
#[derive(Clone, Copy, Default)]
struct Moment {
    voice: f64,
    chest: f64,
    /// The pitch heard there, 0 for a consonant or a pause.
    hz: f64,
}

/// Everything after the pitch: rasp, drive, resonators and room. It runs on across
/// sentences, so echoes are not cut.
struct Body {
    chest: Delay,
    phase: f64,
    voiced: f64,
    loud: f64,
    gain: f64,
    drive: Drive,
    drive_high: Biquad,
    dry: Delay,
    ring_high: [Biquad; 2],
    rings: [Ring; 2],
    hull_high: Biquad,
    hull: [Delay; 4],
    low_cut: Biquad,
    presence: [Biquad; 2],
    hall: Hall,
    waiting: Vec<(f32, f32)>,
}

impl Body {
    fn new() -> Self {
        Self {
            chest: Delay::new(192),
            phase: 0.0,
            voiced: 0.0,
            loud: 0.0,
            gain: 0.0,
            drive: Drive::new(),
            drive_high: Biquad::high(50.0),
            dry: Delay::new(Drive::LATE),
            ring_high: [Biquad::high(350.0), Biquad::high(800.0)],
            rings: [Ring::new(147, 0.78), Ring::new(523, 0.72)],
            hull_high: Biquad::high(200.0),
            hull: [168, 312, 456, 696].map(Delay::new),
            low_cut: Biquad::high(65.0),
            // 1700 to 4300 Hz, where consonants are.
            presence: [
                Biquad::new(
                    [0.077_112_299_3, 0.154_224_598_6, 0.077_112_299_3],
                    [-0.803_518_240_9, 0.539_164_332_9],
                ),
                Biquad::new([1.0, -2.0, 1.0], [-1.503_619_515, 0.712_373_143_1]),
            ],
            hall: Hall::new(),
            waiting: Vec::with_capacity(Hall::BLOCK),
        }
    }

    /// The sound before the room, and what the room hears.
    fn step(&mut self, at: Moment) -> (f64, f64) {
        // Every second pulse is weaker: a rasp one octave down.
        self.phase = (self.phase + at.hz / 2.0 / RATE as f64).fract();
        self.voiced = 0.996 * self.voiced + 0.004 * f64::from(u8::from(at.hz > 0.0));
        let rasp = 1.0 - 0.42 * self.voiced * (0.5 + 0.5 * (2.0 * PI * self.phase).sin());
        let voice = 1.50 * (at.voice * rasp + 0.55 * self.chest.run(at.chest));
        // Even loudness, like a voice behind a loudspeaker.
        let slow = forget(18.0);
        self.loud = slow * self.loud + (1.0 - slow) * voice * voice;
        let level = self.loud.max(1e-12).sqrt();
        let wanted = (level / 0.09).powf(1.0 / 2.5 - 1.0).min(1.0);
        self.gain = 0.98 * self.gain + 0.02 * wanted;
        let voice = 1.26 * voice * self.gain;
        let driven = self.drive.run(voice);
        let driven = 0.2295 * self.drive_high.run(driven);
        let y = 0.62 * self.dry.run(voice) + 0.38 * driven;
        let mut metal = 0.0;
        for (ring, high) in self.rings.iter_mut().zip(&mut self.ring_high) {
            metal += ring.run(high.run(y));
        }
        let near = self.hull_high.run(y);
        let hull: f64 = self
            .hull
            .iter_mut()
            .zip([0.32, 0.24, 0.18, 0.12])
            .map(|(delay, part)| part * delay.run(near))
            .sum();
        let sum = self.low_cut.run(y) + 0.5 * metal + 0.55 * hull;
        let clear = self.presence.iter_mut().fold(sum, |x, part| part.run(x));
        (sum + 0.995_262_3 * clear, y)
    }

    fn run(&mut self, moments: impl IntoIterator<Item = Moment>, out: &mut Vec<f32>) {
        for moment in moments {
            let (sound, room) = self.step(moment);
            self.waiting.push((sound as f32, room as f32));
            if self.waiting.len() == Hall::BLOCK {
                let heard = self.waiting.iter().map(|(_, y)| *y).collect::<Vec<_>>();
                let echo = self.hall.run(&heard);
                out.extend(self.waiting.drain(..).zip(echo).map(|((sound, _), echo)| {
                    let y = 0.99 * (sound + 0.03 * echo);
                    // Bends instead of clipping.
                    if y.abs() > 0.7 {
                        y.signum() * (0.7 + 0.25 * ((y.abs() - 0.7) / 0.25).tanh())
                    } else {
                        y
                    }
                }));
            }
        }
    }
}

/// Where one retuned copy of the voice has got to.
struct Copy {
    /// Below 1 stretches each pulse of the voice: a bigger body at the same pitch.
    form: f64,
    /// The place written to, in samples from the start of the sentence.
    to: f64,
    sound: Vec<f64>,
    weight: Vec<f64>,
}

/// Follows the pitch of one sentence and moves it onto the scale.
struct Pitch {
    x: Vec<f32>,
    /// `x` without its higher sounds, where the pitch is found.
    low: Vec<f32>,
    low_pass: [Biquad; 2],
    raw: Vec<f64>,
    hz: Vec<f64>,
    tuned: Vec<f64>,
    /// Steps of the note being held, as places in `tuned`.
    note: Vec<usize>,
    marks: Vec<usize>,
    copies: [Copy; 2],
    given: usize,
    ended: bool,
    speed: f64,
    shift: f64,
}

impl Pitch {
    const WINDOW: usize = 1440;
    const SHORT: usize = RATE / 260;
    const LONG: usize = RATE / 42;
    /// The most a pulse still to come reaches back.
    const REACH: usize = Self::LONG + 2;
    /// A note is held for this many steps.
    const HOLD: usize = 6;

    fn new(speed: f64, shift: f64) -> Self {
        let copy = |form| Copy {
            form,
            to: 0.0,
            sound: Vec::new(),
            weight: Vec::new(),
        };
        Self {
            x: Vec::new(),
            low: Vec::new(),
            low_pass: [0.541_196_1, 1.306_563].map(|q| Biquad::pass(false, 900.0, q)),
            raw: Vec::new(),
            hz: Vec::new(),
            tuned: Vec::new(),
            note: Vec::new(),
            marks: vec![0],
            copies: [copy(1.0), copy(0.74)],
            given: 0,
            ended: false,
            speed,
            shift,
        }
    }

    fn hear(&mut self, x: f32) {
        let low = self
            .low_pass
            .iter_mut()
            .fold(f64::from(x), |x, part| part.run(x));
        self.low.push(low as f32);
    }

    /// The pitch around one place, 0 if there is none.
    fn find(&self, middle: usize) -> f64 {
        let mut s = [0.0_f32; Pitch::WINDOW + Pitch::LONG];
        let from = middle as isize - (Self::WINDOW / 2) as isize;
        for (i, s) in s.iter_mut().enumerate() {
            if let Ok(at) = usize::try_from(from + i as isize) {
                *s = self.low.get(at).copied().unwrap_or(0.0);
            }
        }
        let dot = |a: &[f32], b: &[f32]| {
            let mut sums = [0.0_f32; 8];
            for (a, b) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
                for ((sum, a), b) in sums.iter_mut().zip(a).zip(b) {
                    *sum += a * b;
                }
            }
            f64::from(sums.iter().sum::<f32>())
        };
        let head = &s[..Self::WINDOW];
        let power = dot(head, head);
        if power < 8e-3 {
            return 0.0;
        }
        let mut other = dot(
            &s[Self::SHORT..Self::SHORT + Self::WINDOW],
            &s[Self::SHORT..Self::SHORT + Self::WINDOW],
        );
        let alike = (Self::SHORT..Self::LONG)
            .map(|lag| {
                let match_ = dot(head, &s[lag..lag + Self::WINDOW]);
                let same = match_ / (power * other.max(0.0) + 1e-9).sqrt();
                let square = |x: f32| f64::from(x) * f64::from(x);
                other += square(s[lag + Self::WINDOW]) - square(s[lag]);
                same
            })
            .collect::<Vec<_>>();
        let best = alike.iter().copied().fold(f64::MIN, f64::max);
        if best <= 0.5 {
            return 0.0;
        }
        let mut k = alike.iter().position(|c| *c > 0.9 * best).unwrap_or(0);
        while k + 1 < alike.len() && alike[k + 1] > alike[k] {
            k += 1;
        }
        let mut between = 0.0;
        if k > 0 && k + 1 < alike.len() {
            let (a, b, c) = (alike[k - 1], alike[k], alike[k + 1]);
            between = (0.5 * (a - c) / (a - 2.0 * b + c - 1e-12)).clamp(-0.5, 0.5);
        }
        RATE as f64 / ((Self::SHORT + k) as f64 + between)
    }

    /// Finds the pitch as far as the sound goes, and mends single wrong steps.
    fn follow(&mut self) {
        while self.raw.len() * HOP < self.x.len()
            && (self.ended
                || self.raw.len() * HOP + Self::WINDOW / 2 + Self::LONG <= self.low.len())
        {
            self.raw.push(self.find(self.raw.len() * HOP));
        }
        let count = self.raw.len();
        while self.hz.len() < count && (self.ended || self.hz.len() + 2 < count) {
            let i = self.hz.len();
            let mut hz = self.raw[i];
            if hz > 0.0 && i > 0 && i + 1 < count {
                let mut near = self.hz[i.saturating_sub(2)..]
                    .iter()
                    .chain(&self.raw[i..count.min(i + 3)])
                    .copied()
                    .filter(|hz| *hz > 0.0)
                    .collect::<Vec<_>>();
                if near.len() > 2 {
                    let usual = middle(&mut near);
                    if (hz / usual).log2().abs() > 0.3 {
                        hz = usual;
                    }
                }
            }
            self.hz.push(hz);
            self.tuned.push(if hz > 0.0 { on_scale(hz) } else { 0.0 });
            if hz > 0.0 {
                self.note.push(i);
            }
            if self.note.len() == Self::HOLD {
                self.hold();
            }
        }
        if self.ended {
            self.hold();
        }
    }

    /// Keeps one pitch for a whole note, so its steps are heard.
    fn hold(&mut self) {
        let note = std::mem::take(&mut self.note);
        if let (Some(first), Some(last)) = (note.first(), note.last()) {
            if last - first < 8 {
                let mut steps = note.iter().map(|i| self.tuned[*i]).collect::<Vec<_>>();
                let held = middle(&mut steps);
                for i in note {
                    self.tuned[i] = held;
                }
            }
        }
    }

    /// How many steps of `tuned` will not change any more.
    fn settled(&self) -> usize {
        self.note.first().copied().unwrap_or(self.tuned.len())
    }

    fn period(hz: f64) -> usize {
        if hz > 0.0 {
            (RATE as f64 / hz) as usize
        } else {
            120
        }
    }

    /// Marks each pulse of the voice at its peak.
    fn mark(&mut self) {
        let len = self.x.len();
        while let Some(&last) = self.marks.last() {
            let step = last / HOP;
            if last + 1 >= len || (!self.ended && step >= self.hz.len()) {
                break;
            }
            let hz = self.hz.get(step).or(self.hz.last()).copied().unwrap_or(0.0);
            let period = Self::period(hz);
            let mut at = last + period;
            if !self.ended && at + period / 3 >= len {
                break;
            }
            if hz > 0.0 && at + period / 3 < len {
                let from = (last + 1).max(at - period / 4);
                at = (from..=at + period / 4).fold(from, |best, i| {
                    if self.x[i] > self.x[best] {
                        i
                    } else {
                        best
                    }
                });
            }
            self.marks.push(at.max(last + 20));
        }
    }

    /// Lays the pulses out again at the new pitch.
    fn lay(&mut self) {
        let settled = self.settled();
        let len = self.x.len();
        for copy in &mut self.copies {
            loop {
                let from = copy.to * self.speed;
                let step = from as usize / HOP;
                let next = self.marks.partition_point(|mark| (*mark as f64) < from);
                if from >= len as f64 - 1.0
                    || (!self.ended && (step >= settled || next == self.marks.len()))
                {
                    break;
                }
                let mut k = next.min(self.marks.len() - 1);
                if k > 0
                    && (self.marks[k - 1] as f64 - from).abs()
                        <= (self.marks[k] as f64 - from).abs()
                {
                    k -= 1;
                }
                let mark = self.marks[k];
                let step = step.min(self.hz.len() - 1);
                let hz = self.hz[step];
                let period = Self::period(hz);
                if !self.ended && mark + period >= len {
                    break;
                }
                let to = copy.to as usize;
                if mark >= period && mark + period < len && to >= period {
                    let form = if hz > 0.0 { copy.form } else { 1.0 };
                    let start = to - period;
                    if copy.sound.len() < to + period {
                        copy.sound.resize(to + period, 0.0);
                        copy.weight.resize(to + period, 0.0);
                    }
                    for i in 0..2 * period {
                        let shape =
                            0.5 - 0.5 * (2.0 * PI * i as f64 / (2 * period - 1) as f64).cos();
                        let place = mark as f64 + (i as f64 - period as f64) * form;
                        let at = place as usize;
                        let (a, b) = (self.x[at], self.x[(at + 1).min(len - 1)]);
                        let part = place - at as f64;
                        let x = f64::from(a) * (1.0 - part) + f64::from(b) * part;
                        copy.sound[start + i] += x * shape;
                        copy.weight[start + i] += shape;
                    }
                }
                copy.to += if hz > 0.0 {
                    RATE as f64 / (self.tuned[step] * self.shift)
                } else {
                    period as f64
                };
            }
        }
    }

    fn take(&mut self) -> Vec<Moment> {
        self.follow();
        self.mark();
        self.lay();
        let ready = if self.ended {
            (self.x.len() as f64 / self.speed) as usize
        } else {
            let to = self
                .copies
                .iter()
                .fold(f64::MAX, |to, copy| to.min(copy.to));
            (to as usize).saturating_sub(Self::REACH)
        };
        let from = self.given;
        self.given = from.max(ready);
        (from..self.given)
            .map(|i| {
                let value = |copy: &Copy| match (copy.sound.get(i), copy.weight.get(i)) {
                    (Some(sound), Some(weight)) => sound / weight.max(0.35),
                    _ => 0.0,
                };
                let step = (i as f64 * self.speed) as usize / HOP;
                Moment {
                    voice: value(&self.copies[0]),
                    chest: value(&self.copies[1]),
                    hz: self.hz.get(step).copied().unwrap_or(0.0),
                }
            })
            .collect()
    }
}

fn middle(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let half = values.len() / 2;
    if values.len() % 2 == 1 {
        values[half]
    } else {
        (values[half - 1] + values[half]) / 2.0
    }
}

/// Less melody than was spoken, moved almost all the way to the nearest note.
fn on_scale(hz: f64) -> f64 {
    let spoken = 12.0 * (hz / USUAL_HZ).log2() * 0.45;
    let near = (-2..=2)
        .flat_map(|octave| SCALE.map(|note| f64::from(note + 12 * octave)))
        .fold(f64::MAX, |best, note| {
            if (spoken - note).abs() < (spoken - best).abs() {
                note
            } else {
                best
            }
        });
    USUAL_HZ * 2.0_f64.powf((0.05 * spoken + 0.95 * near) / 12.0)
}

pub struct Titan {
    pitch: Pitch,
    body: Body,
}

impl Titan {
    /// `speed` and `pitch` are factors, 1 is the voice as it was chosen.
    pub fn new(speed: f64, pitch: f64) -> Self {
        Self {
            pitch: Pitch::new(speed, pitch),
            body: Body::new(),
        }
    }

    /// Takes more of a sentence and hands over what is finished.
    pub fn push(&mut self, x: &[f32]) -> Vec<f32> {
        for x in x {
            self.pitch.x.push(*x);
            self.pitch.hear(*x);
        }
        let mut out = Vec::new();
        self.body.run(self.pitch.take(), &mut out);
        out
    }

    /// Ends a sentence and adds a pause, in which it rings out.
    pub fn end_sentence(&mut self, pause: usize) -> Vec<f32> {
        for _ in 0..Pitch::WINDOW + Pitch::LONG {
            self.pitch.hear(0.0);
        }
        self.pitch.ended = true;
        let moments = self.pitch.take();
        self.pitch = Pitch::new(self.pitch.speed, self.pitch.shift);
        let mut out = Vec::new();
        let quiet = std::iter::repeat_n(Moment::default(), pause);
        self.body.run(moments.into_iter().chain(quiet), &mut out);
        out
    }

    /// The echo after the last word.
    pub fn finish(&mut self) -> Vec<f32> {
        let mut out = self.end_sentence(RATE / 2 + Hall::BLOCK);
        let fade = out.len().min(RATE / 20);
        let from = out.len() - fade;
        for (i, x) in out[from..].iter_mut().enumerate() {
            *x *= 1.0 - i as f32 / fade as f32;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A buzzing voice that glides, with a hiss and a pause in it.
    fn voice() -> Vec<f32> {
        let mut phase = 0.0;
        let mut noise = 1_u32;
        (0..RATE * 2)
            .map(|i| {
                let t = i as f64 / RATE as f64;
                phase += (62.0 + 22.0 * t) / RATE as f64;
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let hiss = f64::from(noise) / f64::from(u32::MAX) - 0.5;
                let buzz: f64 = (1..12)
                    .map(|k| (2.0 * PI * phase * f64::from(k)).sin() / f64::from(k))
                    .sum();
                (match (t * 10.0) as usize {
                    7 => 0.05 * hiss,
                    12..=14 => 0.0,
                    _ => 0.12 * buzz,
                }) as f32
            })
            .collect()
    }

    fn all(x: &[f32], part: usize, speed: f64, pitch: f64) -> Vec<f32> {
        let mut titan = Titan::new(speed, pitch);
        let mut out = Vec::new();
        for part in x.chunks(part) {
            out.extend(titan.push(part));
        }
        out.extend(titan.finish());
        out
    }

    #[test]
    fn sound_in_small_parts_is_the_same_as_at_once() {
        let x = voice();
        let whole = all(&x, x.len(), 1.0, 1.0);
        for part in [331, 1920, 7680] {
            assert_eq!(whole, all(&x, part, 1.0, 1.0), "in parts of {part}");
        }
        assert!(whole.iter().all(|x| x.is_finite() && x.abs() < 0.96));
        let loud = (whole.iter().map(|x| x * x).sum::<f32>() / whole.len() as f32).sqrt();
        assert!((0.02..0.3).contains(&loud), "{loud}");
        assert!(whole.len() >= x.len() + RATE / 2 && whole.len() <= x.len() + RATE);
    }

    #[test]
    fn it_hands_over_sound_soon_and_silence_stays_silent() {
        let mut titan = Titan::new(1.0, 1.0);
        let given: usize = voice()[..RATE / 2]
            .chunks(1920)
            .map(|part| titan.push(part).len())
            .sum();
        assert!(given > RATE / 4, "{given}");
        let quiet = all(&vec![0.0; RATE], 1920, 1.0, 1.0);
        assert!(quiet.iter().all(|x| x.abs() < 1e-4));
        assert!(!all(&[], 1, 1.0, 1.0).is_empty(), "no words, no panic");
        assert!(all(&[0.3; 7], 1, 1.4, 0.8).iter().all(|x| x.is_finite()));
    }

    #[test]
    fn speed_and_pitch_change_only_themselves() {
        let x = voice();
        let tail = RATE / 2;
        let fast = all(&x, 1920, 1.25, 1.0).len() - tail;
        assert!(fast.abs_diff(x.len() * 4 / 5) < 2_500, "{fast}");
        let high = all(&x, 1920, 1.0, 1.2);
        assert!(high.len().abs_diff(all(&x, 1920, 1.0, 1.0).len()) <= Hall::BLOCK);
    }

    #[test]
    fn pitch_lands_on_the_scale() {
        let mut pitch = Pitch::new(1.0, 1.0);
        for x in &voice()[..RATE / 2] {
            pitch.x.push(*x);
            pitch.hear(*x);
        }
        pitch.take();
        // The glide starts at 62 Hz and is followed closely.
        let heard = pitch.hz[10];
        assert!((heard - 64.0).abs() < 2.0, "{heard}");
        for hz in &pitch.tuned[..pitch.settled()] {
            let note = 12.0 * (hz / USUAL_HZ).log2();
            let off = (note - note.round()).abs();
            assert!(off < 0.15, "{note}");
        }
    }
}
