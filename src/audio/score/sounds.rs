//! The instruments: every distinct sound the score plays, rendered once and
//! then placed wherever the score has it.

use std::f32::consts::TAU;

use super::dsp::{Biquad, Sweep, fade_out, frames, hz, noise, saw, string, swell, time};
use crate::util::{hash3, unit};

/// How a string is struck: palm-muted into a chug, half-muted, or let ring.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Hand {
    Mute,
    Half,
    Open,
}

/// Every distinct sound in the score.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Sound {
    /// A power chord with `root` (a MIDI note) at the bottom: the root, its
    /// fifth and its octave, struck downwards, through the amp. `take` 0 is
    /// the left guitar and 1 the right: two players, never quite alike.
    Guitar {
        root: u8,
        hand: Hand,
        take: u8,
    },
    Bass {
        note: u8,
        hand: Hand,
    },
    Kick,
    Snare,
    /// Tighter and higher than the kit's snare: a drum corps' side drum.
    MarchSnare,
    ClosedHat,
    OpenHat,
    Crash,
    HighTom,
    FloorTom,
    /// The sequencer synth on `note`, its filter at `bright` of 0 to 23.
    Pluck {
        note: u8,
        bright: u8,
    },
    /// A sung chord, by its place in [`super::sheet::CHOIR`], in one of two
    /// takes, held a bar.
    Choir {
        chord: u8,
        take: u8,
    },
}

/// Render one sound, ending in silence however it was made: a drum cut at
/// the end of its render would click every time the score plays it.
pub fn render(sound: Sound) -> Vec<f32> {
    let mut samples = match sound {
        Sound::Guitar { root, hand, take } => guitar(root, hand, take),
        Sound::Bass { note, hand } => bass(note, hand),
        Sound::Kick => kick(),
        Sound::Snare => snare(190.0, 0.07, 0.17, 3800.0, 0.5, 0x5A4E_0001),
        Sound::MarchSnare => snare(255.0, 0.045, 0.10, 5200.0, 0.32, 0x3A2C_0002),
        Sound::ClosedHat => metal(0.09, 0.03, 7000.0, 0.5, 0x4A70_0003),
        Sound::OpenHat => metal(0.6, 0.22, 6500.0, 0.5, 0x4A70_0004),
        Sound::Crash => metal(2.4, 0.9, 4000.0, 0.9, 0xC2A5_0005),
        Sound::HighTom => tom(190.0, 135.0, 0.5),
        Sound::FloorTom => tom(120.0, 82.0, 0.7),
        Sound::Pluck { note, bright } => pluck(note, bright),
        Sound::Choir { chord, take } => {
            let notes = super::sheet::CHOIR
                .get(chord as usize)
                .copied()
                .unwrap_or(super::sheet::CHOIR[0]);
            choir(&notes, take, super::bar_seconds())
        }
    };
    fade_out(&mut samples, frames(0.012));
    samples
}

/// A power chord through a high-gain amp and a cabinet.
///
/// Three Karplus–Strong strings, struck a few milliseconds apart as a
/// downstroke does. Before the amp, the low end is cut so the drive stays
/// tight; then a hard, slightly lopsided drive, which is what makes it a
/// chord of this kind rather than a chord; then a cabinet's voice: a little
/// weight at 110 Hz, the mids scooped, some bite at 1.9 kHz and nothing much
/// above 5 kHz, as a 12" speaker has none. After it all, a gate: the drive
/// lifts a string's dying ring to full level, and in this music the chug
/// stops dead.
fn guitar(root: u8, hand: Hand, take: u8) -> Vec<f32> {
    let (seconds, ring, dull, pick, gate) = match hand {
        Hand::Mute => (0.32, 0.12, 0.55, 0.35, 0.085),
        Hand::Half => (0.75, 0.35, 0.3, 0.5, 0.28),
        Hand::Open => (3.6, 3.0, 0.0, 0.75, 1.9),
    };
    let length = frames(seconds);
    let mut chord = vec![0.0f32; length];
    // The second player is a shade sharp and a shade slower across the
    // strings.
    let (detune, strum) = if take == 0 {
        (0.0, 0.0035)
    } else {
        (0.05, 0.0048)
    };
    for (k, (interval, level)) in [(0.0, 1.0), (7.0, 0.85), (12.0, 0.6)]
        .into_iter()
        .enumerate()
    {
        let salt = hash3(
            root as u32,
            k as u32 * 7 + take as u32,
            0xC40D + hand as u32,
        );
        let plucked = string(
            hz(root as f32 + interval + detune),
            seconds,
            ring,
            dull,
            pick,
            salt,
        );
        let delay = frames(strum * k as f32);
        for (index, sample) in plucked.into_iter().enumerate() {
            if let Some(slot) = chord.get_mut(index + delay) {
                *slot += sample * level;
            }
        }
    }
    let mut tighten = Biquad::high_pass(120.0, 0.7);
    let mut cabinet = [
        Biquad::peak(110.0, 1.0, 3.0),
        Biquad::peak(520.0, 0.9, -5.0),
        Biquad::peak(1900.0, 1.2, 4.0),
        Biquad::low_pass(4800.0, 0.71),
        Biquad::low_pass(6500.0, 0.6),
        Biquad::high_pass(65.0, 0.7),
    ];
    let (drive, bias) = (26.0, 0.18f32);
    let offset = bias.tanh();
    for (index, sample) in chord.iter_mut().enumerate() {
        let mut y = (tighten.run(*sample) * drive + bias).tanh() - offset;
        for filter in cabinet.iter_mut() {
            y = filter.run(y);
        }
        *sample = y * (-time(index) / gate).exp();
    }
    fade_out(&mut chord, frames(0.006));
    chord
}

/// A picked bass an octave under the guitars: a string, a little drive and
/// most of the top taken off, so it is weight rather than a voice.
fn bass(note: u8, hand: Hand) -> Vec<f32> {
    let (seconds, ring, dull, gate) = match hand {
        Hand::Mute => (0.4, 0.25, 0.4, 0.14),
        Hand::Half => (0.8, 0.6, 0.25, 0.35),
        Hand::Open => (3.0, 2.5, 0.1, 1.6),
    };
    let mut samples = string(
        hz(note as f32),
        seconds,
        ring,
        dull,
        0.45,
        hash3(note as u32, hand as u32, 0xBA55),
    );
    let mut tone = [Biquad::low_pass(900.0, 0.7), Biquad::high_pass(42.0, 0.7)];
    for (index, sample) in samples.iter_mut().enumerate() {
        let mut y = (*sample * 3.0).tanh();
        for filter in tone.iter_mut() {
            y = filter.run(y);
        }
        *sample = y * (-time(index) / gate).exp();
    }
    fade_out(&mut samples, frames(0.006));
    samples
}

/// The kick: a sine dropping fast from 177 Hz to 47, the beater's click on
/// top, and pushed into a little saturation, as a triggered metal kick is.
fn kick() -> Vec<f32> {
    let mut phase = 0.0f32;
    let mut click = Biquad::high_pass(1800.0, 0.7);
    (0..frames(0.55))
        .map(|index| {
            let t = time(index);
            let pitch = 47.0 + 130.0 * (-t / 0.028).exp();
            phase = (phase + pitch / super::RATE as f32).fract();
            let body = (phase * TAU).sin() * (-t / 0.22).exp();
            let snap = click.run(noise(index, 0x41C4)) * (-t / 0.0035).exp() * 0.5;
            ((body + snap) * 1.6).tanh()
        })
        .collect()
}

/// A snare: the shell's two tones, the wires' rattle and the stick's crack.
fn snare(tone_hz: f32, ring: f32, rattle: f32, wires_hz: f32, seconds: f32, salt: u32) -> Vec<f32> {
    let mut wires = Biquad::band_pass(wires_hz, 0.8);
    let mut air = Biquad::high_pass(1200.0, 0.7);
    (0..frames(seconds))
        .map(|index| {
            let t = time(index);
            let shell = ((t * tone_hz * TAU).sin() * 0.65
                + (t * tone_hz * 1.78 * TAU).sin() * 0.35)
                * (-t / ring).exp();
            let n = noise(index, salt);
            let buzz = (wires.run(n) * 1.4 + air.run(n) * 0.35) * (-t / rattle).exp();
            let crack = n * (-t / 0.0025).exp() * 0.6;
            (shell * 0.75 + buzz + crack) * 0.8
        })
        .collect()
}

/// A cymbal: six square waves at the inharmonic ratios a drum machine's
/// cymbal is made of, with noise, and only the top left of them.
fn metal(seconds: f32, decay: f32, low_cut: f32, hiss: f32, salt: u32) -> Vec<f32> {
    const PARTIALS: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
    let mut cut = [
        Biquad::high_pass(low_cut, 0.7),
        Biquad::high_pass(low_cut, 0.7),
    ];
    let mut sheen = Biquad::peak(9000.0, 0.8, 4.0);
    (0..frames(seconds))
        .map(|index| {
            let t = time(index);
            let squares = PARTIALS
                .iter()
                .map(|hz| if (t * hz).fract() < 0.5 { 1.0 } else { -1.0 })
                .sum::<f32>()
                / PARTIALS.len() as f32;
            let mut y = squares * 0.6 + noise(index, salt) * hiss;
            for filter in cut.iter_mut() {
                y = filter.run(y);
            }
            sheen.run(y) * (-t / decay).exp()
        })
        .collect()
}

/// A tom: a skin's pitch falling from `from` to `to` as it settles.
fn tom(from: f32, to: f32, seconds: f32) -> Vec<f32> {
    let mut phase = 0.0f32;
    (0..frames(seconds))
        .map(|index| {
            let t = time(index);
            let pitch = to + (from - to) * (-t / 0.06).exp();
            phase = (phase + pitch / super::RATE as f32).fract();
            let skin = (phase * TAU).sin() * (-t / (seconds * 0.4)).exp();
            let hit = noise(index, 0x7031) * (-t / 0.004).exp() * 0.3;
            ((skin + hit) * 1.3).tanh()
        })
        .collect()
}

/// The sequencer synth: two sawtooths a few cents apart through a resonant
/// low-pass that snaps open as the note starts and closes after it. `bright`
/// sets where it closes to, from a murmur at 0 to a bite at 23.
fn pluck(note: u8, bright: u8) -> Vec<f32> {
    let pitch = hz(note as f32);
    let (step_a, step_b) = (
        pitch / super::RATE as f32,
        pitch * 2f32.powf(9.0 / 1200.0) / super::RATE as f32,
    );
    let floor = 280.0 * 2f32.powf(bright.min(23) as f32 / 23.0 * 3.2);
    let mut filter = Sweep::default();
    let (mut a, mut b) = (0.0f32, 0.37f32);
    (0..frames(0.22))
        .map(|index| {
            let t = time(index);
            a = (a + step_a).fract();
            b = (b + step_b).fract();
            let x = saw(a, step_a) * 0.6 + saw(b, step_b) * 0.4;
            let cutoff = floor * (1.0 + 2.5 * (-t / 0.05).exp());
            filter.run(x, cutoff, 3.2) * (t / 0.0015).min(1.0) * (-t / 0.10).exp()
        })
        .collect()
}

/// A choir of men on "ah": each note three voices a few cents apart, with a
/// vibrato that comes in after the attack, through the vowel's three
/// formants. Swells in, holds `held` seconds and lets go.
fn choir(notes: &[u8], take: u8, held: f32) -> Vec<f32> {
    let length = frames(held + 0.7);
    let mut voices = vec![0.0f32; length];
    let cents: [f32; 3] = if take == 0 {
        [-8.0, 0.0, 6.0]
    } else {
        [-5.0, 2.0, 9.0]
    };
    for (v, &note) in notes.iter().enumerate() {
        for (k, offset) in cents.iter().enumerate() {
            let pitch = hz(note as f32 + offset / 100.0);
            let salt = hash3(note as u32 * 3 + k as u32, v as u32, 0xC401 + take as u32);
            let mut phase = unit(salt);
            let wobble = 4.8 + 0.6 * unit(hash3(salt, 1, 0));
            for (index, slot) in voices.iter_mut().enumerate() {
                let t = time(index);
                let vibrato = 1.0 + 0.004 * swell(t - 0.25, 0.5) * (t * wobble * TAU).sin();
                let step = pitch * vibrato / super::RATE as f32;
                phase = (phase + step).fract();
                *slot += saw(phase, step);
            }
        }
    }
    let mut formants = [
        (Biquad::band_pass(730.0, 5.0), 1.0),
        (Biquad::band_pass(1090.0, 6.0), 0.55),
        (Biquad::band_pass(2440.0, 7.0), 0.3),
    ];
    let mut warm = Biquad::low_pass(3500.0, 0.7);
    for (index, sample) in voices.iter_mut().enumerate() {
        let t = time(index);
        let x = *sample;
        let sung: f32 = formants
            .iter_mut()
            .map(|(filter, gain)| filter.run(x) * *gain)
            .sum();
        let release = if t < held {
            1.0
        } else {
            (-(t - held) / 0.25).exp()
        };
        *sample = warm.run(sung + x * 0.08) * swell(t, 0.35) * release;
    }
    fade_out(&mut voices, frames(0.01));
    voices
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loudest(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0f32, |most, it| most.max(it.abs()))
    }

    /// Every instrument makes a sound, of a sane level, ending in silence;
    /// a palm-muted chug is short and an open chord rings.
    #[test]
    fn every_instrument_sounds_and_ends_quiet() {
        let all = [
            Sound::Guitar {
                root: 38,
                hand: Hand::Mute,
                take: 0,
            },
            Sound::Guitar {
                root: 41,
                hand: Hand::Open,
                take: 1,
            },
            Sound::Bass {
                note: 26,
                hand: Hand::Half,
            },
            Sound::Kick,
            Sound::Snare,
            Sound::MarchSnare,
            Sound::ClosedHat,
            Sound::OpenHat,
            Sound::Crash,
            Sound::HighTom,
            Sound::FloorTom,
            Sound::Pluck {
                note: 50,
                bright: 12,
            },
            Sound::Choir { chord: 0, take: 0 },
        ];
        for sound in all {
            let samples = render(sound);
            let peak = loudest(&samples);
            assert!(peak > 0.02 && peak < 8.0, "{sound:?} peaks at {peak}");
            assert!(samples.iter().all(|it| it.is_finite()), "{sound:?}");
            let end = samples.last().copied().unwrap_or(0.0).abs();
            assert!(end < 0.01, "{sound:?} ends at {end}");
        }
        let held = |hand| {
            let chord = render(Sound::Guitar {
                root: 38,
                hand,
                take: 0,
            });
            let peak = loudest(&chord);
            chord
                .iter()
                .rposition(|it| it.abs() > peak * 0.05)
                .unwrap_or(0) as f32
                / super::super::RATE as f32
        };
        assert!(
            held(Hand::Mute) < 0.3,
            "a chug rings {:.2} s",
            held(Hand::Mute)
        );
        assert!(
            held(Hand::Open) > 1.5,
            "an open chord rings {:.2} s",
            held(Hand::Open)
        );
    }
}
