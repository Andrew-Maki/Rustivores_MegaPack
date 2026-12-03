//! Sounds generated in code, with no asset files at all.
//!
//! Andrew chose synthesis over sourcing CC0 recordings for this pass, on the
//! same argument that made the creatures procedural first: it puts no asset
//! pipeline in front of the mechanic. There is nothing to download, nothing to
//! licence-check, nothing to credit, and the whole audio layer works offline on
//! a machine whose TLS is awkward. DESIGN.md sanctions both, so swapping in
//! recordings later is a different source behind the same code.
//!
//! **Not via a WAV in memory.** `AudioSource` decodes bytes with rodio, and
//! Bevy's `wav` and `vorbis` decoders are off by default — using one would
//! mean enabling a feature to decode audio this project generated itself.
//! Instead [`Synth`] is a custom [`Decodable`], which is how Bevy's own
//! `Pitch` source works: a buffer of samples and an iterator over it.
//!
//! Everything here is deterministic. Noise comes from the project's position
//! hash rather than an RNG, so a build always produces identical audio and a
//! test can assert something about it.

use std::num::NonZero;
use std::sync::Arc;
use std::time::Duration;

use bevy::asset::Asset;
use bevy::audio::{ChannelCount, Decodable, Sample, SampleRate, Source};
use bevy::prelude::*;

use crate::util::{hash3, unit};

/// Sample rate for everything generated here.
///
/// 22.05 kHz, which is half CD rate: it halves the memory of every loop and
/// the highest thing synthesised is a noise band well under 11 kHz, so there
/// is nothing above the Nyquist limit to lose. The sounds are wind, surf,
/// footfalls and a growl — none of them has anything to say at 20 kHz.
pub const SAMPLE_RATE: u32 = 22_050;

/// A buffer of mono samples, playable by Bevy.
#[derive(Asset, TypePath, Clone, Debug)]
pub struct Synth {
    samples: Arc<[f32]>,
}

impl Synth {
    pub fn new(samples: Vec<f32>) -> Self {
        Self {
            samples: samples.into(),
        }
    }

    pub fn seconds(&self) -> f32 {
        self.samples.len() as f32 / SAMPLE_RATE as f32
    }
}

impl Decodable for Synth {
    type Decoder = SynthPlayback;

    fn decoder(&self) -> Self::Decoder {
        SynthPlayback {
            samples: self.samples.clone(),
            next: 0,
        }
    }
}

/// One playthrough of a [`Synth`].
pub struct SynthPlayback {
    samples: Arc<[f32]>,
    next: usize,
}

impl Iterator for SynthPlayback {
    type Item = Sample;

    fn next(&mut self) -> Option<Sample> {
        let sample = self.samples.get(self.next).copied();
        self.next += 1;
        sample
    }
}

impl Source for SynthPlayback {
    /// One span for the whole buffer: the rate and channel count never change
    /// part-way through, which is what a span boundary is for.
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        // Mono. Spatial audio in Bevy is stereo panning of a source, so a
        // mono buffer is what a positioned sound wants; a stereo one would
        // already have its own left-right balance to argue with.
        NonZero::new(1).expect("1 is not zero")
    }

    fn sample_rate(&self) -> SampleRate {
        NonZero::new(SAMPLE_RATE).expect("the sample rate is not zero")
    }

    fn total_duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f32(
            self.samples.len() as f32 / SAMPLE_RATE as f32,
        ))
    }
}

/// Deterministic white noise in `-1.0..=1.0`.
///
/// Hashed from the sample index rather than drawn from an RNG, for the reason
/// every other random thing in this project is hashed: the same build makes the
/// same sound, so a test can assert against it and a bug reproduces.
fn noise(index: usize, salt: u32) -> f32 {
    unit(hash3(index as u32, salt, 0x9E37_79B9)) * 2.0 - 1.0
}

/// A one-pole low-pass, which is the whole of the filtering here.
///
/// `cutoff` is a blend factor rather than a frequency: 1 passes everything, 0
/// passes nothing. Crude, and exactly right for shaping noise into wind — the
/// difference between a hiss and a roar is almost entirely how much high end
/// is left in it.
fn low_pass(samples: &mut [f32], cutoff: f32) {
    let mut held = 0.0;
    for sample in samples.iter_mut() {
        held += (*sample - held) * cutoff.clamp(0.0001, 1.0);
        *sample = held;
    }
}

/// Scale a buffer so its loudest sample is `peak`.
///
/// Every generator ends with this, so each sound's level is a decision made
/// once here rather than an accident of how its synthesis happened to add up.
fn normalise(samples: &mut [f32], peak: f32) {
    let loudest = samples
        .iter()
        .fold(0.0f32, |worst, sample| worst.max(sample.abs()));
    if loudest <= f32::EPSILON {
        return;
    }
    let gain = peak / loudest;
    for sample in samples.iter_mut() {
        *sample *= gain;
    }
}

/// Cross-fade a buffer's end into its start so it loops without a click.
///
/// A click at the seam is the one flaw that makes a synthesised loop
/// immediately recognisable as one, and it is audible even when the noise
/// either side of it is not.
fn make_seamless(samples: &mut [f32], fade: usize) {
    let length = samples.len();
    let fade = fade.min(length / 2);
    if fade == 0 {
        return;
    }

    for step in 0..fade {
        let blend = step as f32 / fade as f32;
        let tail = samples[length - fade + step];
        let head = samples[step];
        samples[length - fade + step] = tail * (1.0 - blend) + head * blend;
    }
}

/// Wind: a seamless loop of low-passed noise with a slow swell.
///
/// One buffer for every wind speed. Loudness and *pitch* are driven live from
/// the sink instead — a faster playback rate is a brighter, more urgent wind,
/// which is a far better use of one buffer than generating a dozen.
pub fn wind_loop(seconds: f32) -> Synth {
    let length = (seconds * SAMPLE_RATE as f32) as usize;
    let mut samples: Vec<f32> = (0..length).map(|index| noise(index, 0x5717_0001)).collect();

    // Heavily low-passed: wind is a broad rumble with a hiss on top, not the
    // hiss on its own.
    low_pass(&mut samples, 0.035);

    // A slow swell, so it breathes instead of sitting there. Two gusts of
    // different periods, which is enough to stop the pattern being obvious
    // over a few seconds.
    for (index, sample) in samples.iter_mut().enumerate() {
        let t = index as f32 / SAMPLE_RATE as f32;
        let swell = 0.65 + 0.35 * (t * 0.7).sin() * (t * 0.23 + 1.1).cos();
        *sample *= swell;
    }

    normalise(&mut samples, 0.9);
    make_seamless(&mut samples, SAMPLE_RATE as usize / 4);
    Synth::new(samples)
}

/// Surf: slower and deeper than wind, with a clear wave period.
///
/// Its own loop rather than a filtered wind, because the thing that makes surf
/// recognisable is the rhythm, not the timbre — and the rhythm has to survive
/// being played at the same rate whatever the wind is doing.
pub fn surf_loop(seconds: f32) -> Synth {
    let length = (seconds * SAMPLE_RATE as f32) as usize;
    let mut samples: Vec<f32> = (0..length).map(|index| noise(index, 0x5017_0002)).collect();

    low_pass(&mut samples, 0.02);

    // Breaking waves: a sharp rise and a long fall, about one every five
    // seconds, which is roughly real and reads as unhurried.
    const WAVE_SECONDS: f32 = 5.0;
    for (index, sample) in samples.iter_mut().enumerate() {
        let t = index as f32 / SAMPLE_RATE as f32;
        let phase = (t / WAVE_SECONDS).fract();
        let envelope = if phase < 0.18 {
            phase / 0.18
        } else {
            (1.0 - (phase - 0.18) / 0.82).max(0.0).powf(1.6)
        };
        *sample *= 0.25 + 0.75 * envelope;
    }

    normalise(&mut samples, 0.85);
    make_seamless(&mut samples, SAMPLE_RATE as usize / 3);
    Synth::new(samples)
}

/// How a footfall sounds, which is a function of what is underfoot.
///
/// Three timbres rather than one per surface type: what a listener can
/// actually tell apart is soft, brushy and hard, and
/// [`Footfall::for_surface`] maps the heightfield's eight surfaces onto them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Footfall {
    /// Sand and soft ground: a dull thud with no ring.
    Soft,
    /// Grass, forest litter, undergrowth: the thud plus a rustle.
    Brush,
    /// Rock, basalt, alpine scree: brighter, with a scuff.
    Hard,
    /// Wading.
    Water,
}

impl Footfall {
    pub fn for_surface(surface: crate::world::heightfield::Surface) -> Self {
        use crate::world::heightfield::Surface;
        match surface {
            Surface::Sand => Footfall::Soft,
            Surface::Grass | Surface::Forest => Footfall::Brush,
            Surface::Rock | Surface::Alpine | Surface::Basalt | Surface::Lava => Footfall::Hard,
            Surface::Seabed => Footfall::Water,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Footfall::Soft => "soft",
            Footfall::Brush => "brush",
            Footfall::Hard => "hard",
            Footfall::Water => "water",
        }
    }
}

/// One footfall: a noise burst with a fast decay.
///
/// `variant` shifts the noise so consecutive steps are not identical — a
/// perfectly repeated footstep sounds mechanical within about four paces, and
/// it is the single most noticeable flaw in synthesised walking.
pub fn footstep(kind: Footfall, variant: u32) -> Synth {
    let (seconds, cutoff, decay) = match kind {
        Footfall::Soft => (0.10, 0.030, 48.0),
        Footfall::Brush => (0.22, 0.090, 16.0),
        Footfall::Hard => (0.14, 0.260, 30.0),
        Footfall::Water => (0.30, 0.120, 9.0),
    };

    let length = (seconds * SAMPLE_RATE as f32) as usize;
    let salt = 0xF007_0000 ^ variant.wrapping_mul(0x9E37);
    let mut samples: Vec<f32> = (0..length).map(|index| noise(index, salt)).collect();

    low_pass(&mut samples, cutoff);

    for (index, sample) in samples.iter_mut().enumerate() {
        let t = index as f32 / SAMPLE_RATE as f32;
        *sample *= (-t * decay).exp();
    }

    normalise(&mut samples, 0.8);
    Synth::new(samples)
}

/// A predator's call: low, loud and long.
///
/// Andrew's rule, 2026-12-03 — carnivores call, so an unseen one is not an
/// unavoidable one. That makes this the most mechanically important sound in
/// the game: in a trophy hunt the player carries no weapon, and evasion is
/// only possible if there was a warning.
///
/// Built from stacked low harmonics with vibrato rather than filtered noise,
/// because what has to survive distance and stereo panning is a *pitch* the
/// player can locate, and noise gives nothing to locate.
pub fn creature_call(base_hz: f32, seconds: f32) -> Synth {
    let length = (seconds * SAMPLE_RATE as f32) as usize;
    let mut samples = Vec::with_capacity(length);

    for index in 0..length {
        let t = index as f32 / SAMPLE_RATE as f32;
        let progress = t / seconds;

        // The pitch falls across the call, which is what makes it read as a
        // roar rather than a note.
        let sweep = 1.0 - progress * 0.35;
        // Vibrato: a growl is a wobble, and a steady tone sounds like a test
        // signal however low it is.
        let wobble = 1.0 + (t * 23.0).sin() * 0.035;
        let hz = base_hz * sweep * wobble;
        let phase = t * hz * std::f32::consts::TAU;

        // Odd harmonics, falling off, for a rough-edged voice.
        let voice = phase.sin()
            + 0.55 * (phase * 2.0).sin()
            + 0.30 * (phase * 3.0).sin()
            + 0.16 * (phase * 5.0).sin();

        // A breathy noise layer, which is most of what makes it animal.
        let breath = noise(index, 0x6A0A_0003) * 0.22;

        // Attack, hold, release.
        let envelope = if progress < 0.08 {
            progress / 0.08
        } else if progress > 0.55 {
            ((1.0 - progress) / 0.45).max(0.0).powf(1.4)
        } else {
            1.0
        };

        samples.push((voice * 0.3 + breath) * envelope);
    }

    normalise(&mut samples, 0.95);
    Synth::new(samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing may clip. A sample outside -1..1 is distortion on every
    /// playback, and it is the kind of flaw that is obvious in the ear and
    /// invisible in a log — so it is asserted for every generator rather than
    /// trusted to the normalise call at the end of each.
    #[test]
    fn nothing_clips() {
        let sounds = [
            ("wind", wind_loop(2.0)),
            ("surf", surf_loop(5.0)),
            ("soft step", footstep(Footfall::Soft, 0)),
            ("brush step", footstep(Footfall::Brush, 1)),
            ("hard step", footstep(Footfall::Hard, 2)),
            ("water step", footstep(Footfall::Water, 3)),
            ("call", creature_call(70.0, 1.6)),
        ];

        for (name, sound) in sounds {
            let mut playback = sound.decoder();
            let loudest = (&mut playback).fold(0.0f32, |worst, s| worst.max(s.abs()));
            assert!(
                loudest > 0.1,
                "{name} is silent or nearly so, peak {loudest}",
            );
            assert!(loudest <= 1.0, "{name} clips at {loudest}");
        }
    }

    /// A loop has to be seamless, because the click at the seam is what makes
    /// a synthesised loop recognisable — audible even when the noise either
    /// side of it is not.
    #[test]
    fn loops_do_not_click_at_the_seam() {
        for (name, sound) in [("wind", wind_loop(2.0)), ("surf", surf_loop(5.0))] {
            let samples: Vec<f32> = sound.decoder().collect();
            let seam = (samples[samples.len() - 1] - samples[0]).abs();

            // The step across the seam should be no worse than the steps
            // within the buffer. Measured against the buffer's own largest
            // sample-to-sample step rather than an absolute figure, because
            // what a click is depends on how busy the signal already is.
            let roughest = samples
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .fold(0.0f32, f32::max);
            assert!(
                seam <= roughest.max(0.01),
                "{name} jumps {seam} across the seam, against {roughest} within it",
            );
        }
    }

    /// Consecutive footsteps must differ, or walking sounds mechanical inside
    /// four paces.
    #[test]
    fn footsteps_vary_between_paces() {
        let first: Vec<f32> = footstep(Footfall::Brush, 0).decoder().collect();
        let second: Vec<f32> = footstep(Footfall::Brush, 1).decoder().collect();

        assert_eq!(first.len(), second.len());
        let difference: f32 = first
            .iter()
            .zip(&second)
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>()
            / first.len() as f32;
        assert!(
            difference > 0.01,
            "two paces differ by only {difference} on average",
        );
    }

    /// The four surfaces have to be tellable apart, and the ordering is the
    /// part that matters: brush is the longest because rustling outlasts the
    /// footfall, and soft is the shortest because sand absorbs it.
    #[test]
    fn the_surfaces_sound_different_from_each_other() {
        let length = |kind| footstep(kind, 0).seconds();

        assert!(length(Footfall::Brush) > length(Footfall::Hard));
        assert!(length(Footfall::Hard) > length(Footfall::Soft));
        assert!(
            length(Footfall::Water) > length(Footfall::Brush),
            "a splash should outlast a rustle",
        );

        // And the heightfield's eight surfaces all map onto one of the four.
        use crate::world::heightfield::Surface;
        assert_eq!(Footfall::for_surface(Surface::Sand), Footfall::Soft);
        assert_eq!(Footfall::for_surface(Surface::Forest), Footfall::Brush);
        assert_eq!(Footfall::for_surface(Surface::Basalt), Footfall::Hard);
        assert_eq!(Footfall::for_surface(Surface::Seabed), Footfall::Water);
    }

    /// The buffer length has to match the duration asked for, or every timer
    /// built on it is wrong — the call's repeat interval in particular.
    #[test]
    fn a_sound_is_as_long_as_it_claims() {
        for seconds in [0.2f32, 1.6, 4.0] {
            let sound = creature_call(70.0, seconds);
            assert!(
                (sound.seconds() - seconds).abs() < 0.01,
                "asked for {seconds}s, got {}s",
                sound.seconds(),
            );
            assert_eq!(
                sound.decoder().total_duration(),
                Some(Duration::from_secs_f32(sound.seconds())),
            );
        }
    }
}
