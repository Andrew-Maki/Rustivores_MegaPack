//! What the score is made with: filters, a plucked string, an oscillator
//! and a room. Nothing here knows about music.

use std::f32::consts::{PI, TAU};

use super::RATE;

pub(super) use crate::audio::synth::noise;

/// Seconds as frames at the score's rate.
pub fn frames(seconds: f32) -> usize {
    (seconds.max(0.0) * RATE as f32).round() as usize
}

/// Seconds since the start of a sound, at frame `index`.
pub fn time(index: usize) -> f32 {
    index as f32 / RATE as f32
}

/// A MIDI note's frequency: 69 is the A at 440 Hz, and a semitone is 1.
pub fn hz(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

/// A second-order filter from the RBJ cookbook, in transposed direct form
/// II: a low-pass, a high-pass, a band-pass or a bell.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn from(b: [f32; 3], a: [f32; 3]) -> Self {
        let a0 = a[0];
        Self {
            b0: b[0] / a0,
            b1: b[1] / a0,
            b2: b[2] / a0,
            a1: a[1] / a0,
            a2: a[2] / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// The cosine of the centre and the cookbook's alpha.
    fn terms(hz: f32, q: f32) -> (f32, f32) {
        let w = TAU * hz.clamp(10.0, RATE as f32 * 0.45) / RATE as f32;
        (w.cos(), w.sin() / (2.0 * q.max(0.05)))
    }

    pub fn low_pass(hz: f32, q: f32) -> Self {
        let (cos, alpha) = Self::terms(hz, q);
        Self::from(
            [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0],
            [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        )
    }

    pub fn high_pass(hz: f32, q: f32) -> Self {
        let (cos, alpha) = Self::terms(hz, q);
        Self::from(
            [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0],
            [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        )
    }

    /// A band-pass with a gain of one at `hz`.
    pub fn band_pass(hz: f32, q: f32) -> Self {
        let (cos, alpha) = Self::terms(hz, q);
        Self::from([alpha, 0.0, -alpha], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
    }

    /// A bell, `db` up or down round `hz`.
    pub fn peak(hz: f32, q: f32, db: f32) -> Self {
        let (cos, alpha) = Self::terms(hz, q);
        let a = 10f32.powf(db / 40.0);
        Self::from(
            [1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a],
            [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a],
        )
    }

    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// A resonant low-pass whose cutoff can move every sample: the
/// state-variable filter in its trapezoidal form, which stays stable however
/// fast it is swept. What makes the sequencer synth's pluck.
#[derive(Default)]
pub struct Sweep {
    ic1: f32,
    ic2: f32,
}

impl Sweep {
    pub fn run(&mut self, x: f32, hz: f32, q: f32) -> f32 {
        let g = (PI * hz.clamp(20.0, RATE as f32 * 0.45) / RATE as f32).tan();
        let k = 1.0 / q.max(0.5);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        v2
    }
}

/// A sawtooth at `phase` (0 to 1) moving `step` a sample, with the worst of
/// its aliasing taken off the jump (polyBLEP).
pub fn saw(phase: f32, step: f32) -> f32 {
    let step = step.clamp(1e-6, 0.5);
    let mut value = 2.0 * phase - 1.0;
    if phase < step {
        let t = phase / step;
        value -= t + t - t * t - 1.0;
    } else if phase > 1.0 - step {
        let t = (phase - 1.0) / step;
        value -= t * t + t + t + 1.0;
    }
    value
}

/// A plucked string, Karplus–Strong: a burst of noise one period long round
/// a delay line that loses a little and dulls a little on every pass.
///
/// * `ring`: seconds for it to fall 60 dB.
/// * `dull`: how much more each pass is darkened than the plain average, 0
///   for an open string to near 1 for a palm laid on it.
/// * `pick`: how bright the pick's burst is, 0 to 1.
pub fn string(hz: f32, seconds: f32, ring: f32, dull: f32, pick: f32, salt: u32) -> Vec<f32> {
    let hz = hz.max(20.0);
    let length = frames(seconds);
    // The loop's delay is the period less the half sample the average adds.
    let period = (RATE as f32 / hz - 0.5).round().max(2.0) as usize;
    let loss = 10f32.powf(-3.0 / (ring.max(0.01) * hz));
    let mut line = Vec::with_capacity(period);
    let mut held = 0.0;
    for index in 0..period {
        held += (noise(index, salt) - held) * pick.clamp(0.05, 1.0);
        line.push(held);
    }
    // No offset in the burst, or the string rings off centre.
    let mean = line.iter().sum::<f32>() / period as f32;
    for sample in &mut line {
        *sample -= mean;
    }
    let keep = 1.0 - dull.clamp(0.0, 0.95);
    let mut out = Vec::with_capacity(length);
    let (mut at, mut previous, mut dulled) = (0, 0.0, 0.0);
    for _ in 0..length {
        let delayed = line[at];
        let next = loss * 0.5 * (delayed + previous);
        dulled += (next - dulled) * keep;
        previous = delayed;
        line[at] = dulled;
        at += 1;
        if at == period {
            at = 0;
        }
        out.push(delayed);
    }
    out
}

/// Fade the last `over` frames to nothing, so a sound cut short does not
/// click.
pub fn fade_out(samples: &mut [f32], over: usize) {
    let length = samples.len();
    let over = over.min(length);
    for k in 0..over {
        samples[length - over + k] *= 1.0 - (k + 1) as f32 / over as f32;
    }
}

/// A rise from nothing over `seconds`, eased.
pub fn swell(t: f32, seconds: f32) -> f32 {
    let x = (t / seconds.max(1e-4)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A room: Schroeder's reverberator as Freeverb tunes it, four damped combs
/// side by side and two all-passes after them. `spread` lengthens every
/// delay a little, so the right side's room is not the left's and the
/// space is wide.
pub fn room(input: &[f32], spread: usize, feedback: f32, damp: f32) -> Vec<f32> {
    let scale = RATE as f32 / 44_100.0;
    let at_rate = |delay: usize| (delay as f32 * scale) as usize + spread;
    let mut out = vec![0.0f32; input.len()];
    for delay in [1116, 1277, 1422, 1557].map(at_rate) {
        let mut line = vec![0.0f32; delay];
        let (mut at, mut store) = (0, 0.0f32);
        for (sample, x) in out.iter_mut().zip(input) {
            let y = line[at];
            store = y * (1.0 - damp) + store * damp;
            line[at] = x + store * feedback;
            at += 1;
            if at == delay {
                at = 0;
            }
            *sample += y;
        }
    }
    for delay in [556, 441].map(at_rate) {
        let mut line = vec![0.0f32; delay];
        let mut at = 0;
        for sample in out.iter_mut() {
            let held = line[at];
            let y = held - *sample;
            line[at] = *sample + held * 0.5;
            at += 1;
            if at == delay {
                at = 0;
            }
            *sample = y;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A string rings at its pitch: the zero crossings of a plucked A at
    /// 110 Hz come about 220 times a second, and it dies away.
    #[test]
    fn a_plucked_string_rings_at_its_pitch_and_dies() {
        let pluck = string(110.0, 1.0, 0.8, 0.0, 0.6, 7);
        // The fundamental, through a low-pass that leaves nothing above it.
        let mut tone = Biquad::low_pass(160.0, 0.7);
        let low: Vec<f32> = pluck.iter().map(|it| tone.run(*it)).collect();
        let crossings = low[frames(0.2)..frames(0.7)]
            .windows(2)
            .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
            .count() as f32
            / 0.5;
        assert!(
            (crossings / 2.0 - 110.0).abs() < 6.0,
            "it rings at {:.0} Hz",
            crossings / 2.0
        );
        let loud = |range: std::ops::Range<usize>| {
            pluck[range].iter().map(|it| it * it).sum::<f32>().sqrt()
        };
        assert!(loud(frames(0.8)..frames(1.0)) < loud(0..frames(0.2)) * 0.2);
    }

    /// The filters do what they are called: a low-pass keeps a low tone and
    /// drops a high one, a high-pass the other way round.
    #[test]
    fn the_filters_pass_what_they_say() {
        let tone = |hz: f32| -> Vec<f32> {
            (0..frames(0.5))
                .map(|index| (TAU * hz * time(index)).sin())
                .collect()
        };
        let through = |mut filter: Biquad, input: &[f32]| -> f32 {
            let out: Vec<f32> = input.iter().map(|it| filter.run(*it)).collect();
            out[frames(0.1)..]
                .iter()
                .fold(0.0f32, |most, it| most.max(it.abs()))
        };
        let (low, high) = (tone(100.0), tone(6000.0));
        assert!(through(Biquad::low_pass(800.0, 0.7), &low) > 0.9);
        assert!(through(Biquad::low_pass(800.0, 0.7), &high) < 0.05);
        assert!(through(Biquad::high_pass(800.0, 0.7), &low) < 0.05);
        assert!(through(Biquad::high_pass(800.0, 0.7), &high) > 0.9);
        let middle = tone(1000.0);
        assert!((through(Biquad::band_pass(1000.0, 2.0), &middle) - 1.0).abs() < 0.05);
    }
}
