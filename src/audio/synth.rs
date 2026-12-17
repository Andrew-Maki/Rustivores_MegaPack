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
/// is nothing above the Nyquist limit to lose. The sounds are surf,
/// footfalls, a growl, the gun, a hit and a reload's clicks — the brightest
/// ring in those is under 6 kHz, and none has anything to say at 20 kHz.
pub const SAMPLE_RATE: u32 = 22_050;

/// A buffer of samples, playable by Bevy: mono at [`SAMPLE_RATE`] for every
/// sound in the world, or interleaved stereo at a rate of its own for the
/// lodge's music ([`crate::audio::score`]), which is never positioned and
/// wants the cymbals a 22 kHz buffer would dull.
#[derive(Asset, TypePath, Clone, Debug)]
pub struct Synth {
    samples: Arc<[f32]>,
    channels: u16,
    rate: u32,
}

impl Synth {
    pub fn new(samples: Vec<f32>) -> Self {
        Self {
            samples: samples.into(),
            channels: 1,
            rate: SAMPLE_RATE,
        }
    }

    /// Interleaved stereo, left then right, at `rate` samples a second.
    pub fn stereo(rate: u32, interleaved: Vec<f32>) -> Self {
        Self {
            samples: interleaved.into(),
            channels: 2,
            rate: rate.max(1),
        }
    }

    pub fn seconds(&self) -> f32 {
        self.samples.len() as f32 / (self.rate as f32 * self.channels as f32)
    }

    /// Every sample, interleaved if there is more than one channel.
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }
}

impl Decodable for Synth {
    type Decoder = SynthPlayback;

    fn decoder(&self) -> Self::Decoder {
        SynthPlayback {
            samples: self.samples.clone(),
            next: 0,
            channels: self.channels,
            rate: self.rate,
        }
    }
}

/// One playthrough of a [`Synth`].
pub struct SynthPlayback {
    samples: Arc<[f32]>,
    next: usize,
    channels: u16,
    rate: u32,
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
        // Mono for everything in the world. Spatial audio in Bevy is stereo
        // panning of a source, so a mono buffer is what a positioned sound
        // wants; a stereo one would already have its own left-right balance
        // to argue with. The music is the one stereo buffer.
        NonZero::new(self.channels.max(1)).expect("at least one channel")
    }

    fn sample_rate(&self) -> SampleRate {
        NonZero::new(self.rate.max(1)).expect("the sample rate is not zero")
    }

    fn total_duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f32(
            self.samples.len() as f32 / (self.rate.max(1) as f32 * self.channels.max(1) as f32),
        ))
    }
}

/// Deterministic white noise in `-1.0..=1.0`.
///
/// Hashed from the sample index rather than drawn from an RNG, for the reason
/// every other random thing in this project is hashed: the same build makes the
/// same sound, so a test can assert against it and a bug reproduces.
pub(super) fn noise(index: usize, salt: u32) -> f32 {
    unit(hash3(index as u32, salt, 0x9E37_79B9)) * 2.0 - 1.0
}

/// A one-pole low-pass, which is the whole of the filtering here.
///
/// `cutoff` is a blend factor rather than a frequency: 1 passes everything, 0
/// passes nothing. Crude, and exactly right for shaping noise into surf and
/// footfalls: the difference between a hiss and a thud is almost entirely how
/// much high end is left in it.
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

/// Surf: deep, slow, with a clear wave period.
///
/// The only looping ambience in the game. What makes surf recognisable is the
/// rhythm rather than the timbre, which is why it is generated rather than
/// filtered out of something else.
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
            Surface::Grass | Surface::Forest | Surface::Tundra => Footfall::Brush,
            Surface::Rock
            | Surface::Alpine
            | Surface::Basalt
            | Surface::Lava
            | Surface::Redrock
            | Surface::Hardpan
            | Surface::Wash => Footfall::Hard,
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

/// A rifle shot: a sharp crack and a low thump under it, then a short tail.
///
/// The loudest sound in the game on purpose — DESIGN.md makes the player's
/// own weapon the loudest thing on the island by a factor of two, and the
/// sound should say so. What it costs is in the gunfire rule, not here.
pub fn gunshot() -> Synth {
    let seconds = 0.9;
    let length = (seconds * SAMPLE_RATE as f32) as usize;
    let mut crack: Vec<f32> = (0..length).map(|index| noise(index, 0x6005_0001)).collect();
    low_pass(&mut crack, 0.55);

    let samples: Vec<f32> = crack
        .iter()
        .enumerate()
        .map(|(index, &noise)| {
            let t = index as f32 / SAMPLE_RATE as f32;
            let crack = noise * (-t * 38.0).exp();
            // The thump falls in pitch as it goes, which is what reads as a
            // report rather than a click.
            let hz = 70.0 - t * 30.0;
            let thump = (t * hz * std::f32::consts::TAU).sin() * (-t * 7.0).exp() * 0.7;
            // A rough tail, so it sounds outdoors rather than in a booth.
            let tail = noise * 0.08 * (-t * 4.5).exp();
            crack + thump + tail
        })
        .collect();
    let mut samples = samples;
    normalise(&mut samples, 0.95);
    Synth::new(samples)
}

/// The MP5's burst: `rounds` sharp, lighter cracks `gap` seconds apart — a
/// pistol round's snap rather than a rifle's boom — over one shared tail.
pub fn burst(rounds: usize, gap: f32) -> Synth {
    let seconds = gap * rounds as f32 + 0.6;
    let length = (seconds * SAMPLE_RATE as f32) as usize;
    let mut snap: Vec<f32> = (0..length).map(|index| noise(index, 0x6005_0004)).collect();
    low_pass(&mut snap, 0.7);
    let samples: Vec<f32> = snap
        .iter()
        .enumerate()
        .map(|(index, &noise)| {
            let t = index as f32 / SAMPLE_RATE as f32;
            let mut sound = noise * 0.06 * (-(t - gap * rounds as f32).max(0.0) * 5.0).exp();
            for round in 0..rounds {
                let since = t - round as f32 * gap;
                if since < 0.0 {
                    continue;
                }
                let hz = 110.0 - since * 60.0;
                sound += noise * (-since * 60.0).exp()
                    + (since * hz * std::f32::consts::TAU).sin() * (-since * 14.0).exp() * 0.35;
            }
            sound
        })
        .collect();
    let mut samples = samples;
    normalise(&mut samples, 0.9);
    Synth::new(samples)
}

/// A big-bore report: the heavy semi-auto, the .600 Nitro, the shotgun. The
/// rifle's crack with a deeper, longer boom under it and a tail that rolls
/// on — so the hunter hears, without being told, that the island heard it
/// from further off.
pub fn heavy_report() -> Synth {
    let seconds = 1.5;
    let length = (seconds * SAMPLE_RATE as f32) as usize;
    let mut crack: Vec<f32> = (0..length).map(|index| noise(index, 0x6005_0002)).collect();
    low_pass(&mut crack, 0.4);
    let mut samples: Vec<f32> = crack
        .iter()
        .enumerate()
        .map(|(index, &noise)| {
            let t = index as f32 / SAMPLE_RATE as f32;
            let crack = noise * (-t * 30.0).exp();
            let hz = 48.0 - t * 18.0;
            let boom = (t * hz * std::f32::consts::TAU).sin() * (-t * 4.0).exp() * 1.1;
            let tail = noise * 0.12 * (-t * 2.6).exp();
            crack + boom + tail
        })
        .collect();
    normalise(&mut samples, 0.95);
    Synth::new(samples)
}

/// A crossbow loosing: a short, hard *thwack* of the prod slamming forward
/// and the string stopping, higher and drier than the bow's thrum. Quiet,
/// and like the bow's heard by nothing on the island.
pub fn crossbow_release() -> Synth {
    let seconds = 0.3;
    let length = (seconds * SAMPLE_RATE as f32) as usize;
    let mut slap: Vec<f32> = (0..length).map(|index| noise(index, 0xC805_0001)).collect();
    low_pass(&mut slap, 0.3);
    let mut samples: Vec<f32> = slap
        .iter()
        .enumerate()
        .map(|(index, &slap)| {
            let t = index as f32 / SAMPLE_RATE as f32;
            let phase = t * 150.0 * std::f32::consts::TAU;
            let string = (phase.sin() + 0.5 * (phase * 2.3).sin()) * (-t * 22.0).exp();
            string + slap * 0.9 * (-t * 70.0).exp()
        })
        .collect();
    normalise(&mut samples, 0.7);
    Synth::new(samples)
}

/// A round going into an animal: a dull, heavy *thwop* with no crack in it.
///
/// Hunters know the sound — it comes back a beat after the shot from a hit,
/// and never from a miss — so it says *hit* and nothing about where or how
/// badly. Low and round by construction: a falling sine body and a heavily
/// filtered noise burst, so it can never be mistaken for the gun.
pub fn hit_thump() -> Synth {
    let seconds = 0.35;
    let length = (seconds * SAMPLE_RATE as f32) as usize;
    let mut slap: Vec<f32> = (0..length).map(|index| noise(index, 0x7417_0001)).collect();
    low_pass(&mut slap, 0.07);
    let mut samples: Vec<f32> = slap
        .iter()
        .enumerate()
        .map(|(index, &slap)| {
            let t = index as f32 / SAMPLE_RATE as f32;
            let hz = 95.0 - t * 90.0;
            let body = (t * hz * std::f32::consts::TAU).sin() * (-t * 16.0).exp();
            body + slap * 2.5 * (-t * 28.0).exp()
        })
        .collect();
    normalise(&mut samples, 0.9);
    Synth::new(samples)
}

/// A spray of the scent mask: a short click of the valve, then a bright
/// hiss that swells and dies over half a second. In the hunter's hands, and
/// heard by nothing else on the island.
pub fn spray() -> Synth {
    let seconds = 0.55;
    let length = (seconds * SAMPLE_RATE as f32) as usize;
    let mut hiss: Vec<f32> = (0..length).map(|index| noise(index, 0x5B7A_0001)).collect();
    // Bright: only the lowest of the rumble taken out of the noise.
    let mut dull = hiss.clone();
    low_pass(&mut dull, 0.08);
    for (sample, low) in hiss.iter_mut().zip(&dull) {
        *sample -= low;
    }
    let mut samples: Vec<f32> = hiss
        .iter()
        .enumerate()
        .map(|(index, &hiss)| {
            let t = index as f32 / SAMPLE_RATE as f32;
            let swell = (t / 0.06).min(1.0) * (1.0 - (t / seconds)).max(0.0).powf(1.5);
            let click = if t < 0.012 {
                (t * 2900.0).sin() * 0.8
            } else {
                0.0
            };
            hiss * swell + click
        })
        .collect();
    normalise(&mut samples, 0.6);
    Synth::new(samples)
}

/// A part of a gun's action moving, for the reload.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mechanism {
    /// A magazine released and slid out.
    MagOut,
    /// A magazine seated: one heavy clack.
    MagIn,
    /// The bolt drawn back and let go: two clacks, a scrape between.
    Bolt,
    /// A break-action dropped open.
    Open,
    /// A cartridge or a dart pushed into a chamber.
    Shell,
    /// A break-action snapped shut.
    Close,
    /// An arrow's nock clicked onto the bowstring: the bow's whole "reload".
    Nock,
    /// A crossbow spanned: the string dragged back along the stock against
    /// the prod, and the latch catching it.
    Span,
    /// A pump worked: the fore-end racked back and slammed home.
    Pump,
}

impl Mechanism {
    pub const ALL: [Mechanism; 9] = [
        Mechanism::MagOut,
        Mechanism::MagIn,
        Mechanism::Bolt,
        Mechanism::Open,
        Mechanism::Shell,
        Mechanism::Close,
        Mechanism::Nock,
        Mechanism::Span,
        Mechanism::Pump,
    ];

    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|&it| it == self)
            .expect("ALL lists every mechanism")
    }
}

/// One metal-on-metal strike added into `samples` at `at` seconds: a click
/// of bright noise, a ring of two inharmonic partials, and a body thunk
/// under it. `weight` scales the thunk — a magazine seating is heavier than
/// a cartridge going in.
fn strike(samples: &mut [f32], at: f32, weight: f32, ring_hz: f32, salt: u32) {
    let start = (at * SAMPLE_RATE as f32) as usize;
    for (offset, sample) in samples.iter_mut().skip(start).enumerate() {
        let t = offset as f32 / SAMPLE_RATE as f32;
        if t > 0.2 {
            break;
        }
        let click = noise(offset, salt) * (-t * 320.0).exp();
        let ring = ((t * ring_hz * std::f32::consts::TAU).sin()
            + 0.6 * (t * ring_hz * 1.73 * std::f32::consts::TAU).sin())
            * 0.35
            * (-t * 45.0).exp();
        let thunk = (t * 170.0 * std::f32::consts::TAU).sin() * weight * (-t * 30.0).exp();
        *sample += click + ring + thunk;
    }
}

/// Metal sliding on metal from `from` to `to` seconds: band-limited noise
/// with a swell in the middle.
fn scrape(samples: &mut [f32], from: f32, to: f32, level: f32, salt: u32) {
    let rate = SAMPLE_RATE as f32;
    let (start, end) = (
        (from * rate) as usize,
        ((to * rate) as usize).min(samples.len()),
    );
    if end <= start {
        return;
    }
    let mut held = 0.0;
    for (index, sample) in samples.iter_mut().enumerate().take(end).skip(start) {
        let through = (index - start) as f32 / (end - start).max(1) as f32;
        let swell = (through * std::f32::consts::PI).sin();
        held += (noise(index, salt) - held) * 0.35;
        *sample += held * level * swell;
    }
}

/// The sound of one part of a reload. Short and dry — these are inches from
/// the hunter's ear, so nothing about them should sound like a distance.
pub fn mechanism(kind: Mechanism) -> Synth {
    let seconds = match kind {
        Mechanism::Bolt => 0.42,
        Mechanism::MagOut | Mechanism::Shell => 0.26,
        Mechanism::Nock => 0.12,
        Mechanism::Span => 0.48,
        Mechanism::Pump => 0.36,
        _ => 0.24,
    };
    let mut samples = vec![0.0; (seconds * SAMPLE_RATE as f32) as usize];
    let salt = 0x3EC4_0000 ^ kind.index() as u32;
    match kind {
        Mechanism::MagOut => {
            strike(&mut samples, 0.0, 0.2, 2900.0, salt);
            scrape(&mut samples, 0.02, 0.16, 0.5, salt + 1);
        }
        Mechanism::MagIn => {
            scrape(&mut samples, 0.0, 0.05, 0.4, salt + 1);
            strike(&mut samples, 0.05, 1.0, 1700.0, salt);
        }
        Mechanism::Bolt => {
            strike(&mut samples, 0.0, 0.5, 2200.0, salt);
            scrape(&mut samples, 0.02, 0.17, 0.6, salt + 1);
            strike(&mut samples, 0.19, 0.9, 1900.0, salt + 2);
        }
        Mechanism::Open => strike(&mut samples, 0.0, 1.0, 1200.0, salt),
        Mechanism::Shell => {
            scrape(&mut samples, 0.0, 0.07, 0.35, salt + 1);
            strike(&mut samples, 0.07, 0.25, 3100.0, salt);
        }
        Mechanism::Close => {
            strike(&mut samples, 0.0, 0.6, 2600.0, salt);
            strike(&mut samples, 0.012, 0.8, 1400.0, salt + 2);
        }
        // Plastic onto string: one small, high tick and no weight behind it.
        Mechanism::Nock => strike(&mut samples, 0.0, 0.05, 3600.0, salt),
        // A long, rough drag — the string over the stock — and the latch.
        Mechanism::Span => {
            scrape(&mut samples, 0.0, 0.34, 0.7, salt + 1);
            strike(&mut samples, 0.34, 0.7, 2400.0, salt);
        }
        // Back and forward: two heavy clacks a short slide apart, lower and
        // fuller than a bolt.
        Mechanism::Pump => {
            strike(&mut samples, 0.0, 0.8, 1500.0, salt);
            scrape(&mut samples, 0.02, 0.12, 0.5, salt + 1);
            strike(&mut samples, 0.13, 1.0, 1300.0, salt + 2);
        }
    }
    // The nock is the lightest thing the hunter's hands do.
    let peak = if kind == Mechanism::Nock { 0.45 } else { 0.85 };
    normalise(&mut samples, peak);
    Synth::new(samples)
}

/// An arrow leaving the bow: the string's low *thrum* as it stops against the
/// limbs, and the short hiss of the arrow going. Nothing like the gun — no
/// crack, no report — and quiet, because it is the hunter's sound alone:
/// the animals do not hear it (DESIGN.md, the bow).
pub fn bow_release() -> Synth {
    let seconds = 0.4;
    let length = (seconds * SAMPLE_RATE as f32) as usize;
    let mut hiss: Vec<f32> = (0..length).map(|index| noise(index, 0xB0B0_0001)).collect();
    low_pass(&mut hiss, 0.45);
    let mut samples: Vec<f32> = hiss
        .iter()
        .enumerate()
        .map(|(index, &hiss)| {
            let t = index as f32 / SAMPLE_RATE as f32;
            // The string: a plucked low note with a couple of overtones,
            // bending up a touch as it settles.
            let hz = 92.0 + t * 25.0;
            let phase = t * hz * std::f32::consts::TAU;
            let string = (phase.sin() + 0.45 * (phase * 2.0).sin() + 0.2 * (phase * 3.0).sin())
                * (-t * 11.0).exp();
            // The arrow's whip off the rest, over in a few hundredths.
            let whip = hiss * 0.5 * (-t * 60.0).exp();
            string + whip
        })
        .collect();
    normalise(&mut samples, 0.7);
    Synth::new(samples)
}

/// One voiced note added into `samples` at `start` seconds: `seconds` long,
/// its pitch going from `from_hz` to `to_hz`, with `harmonics` overtones
/// falling off, a breathy layer of noise and a quick rise and slower fall.
/// What every flyer's call is made of.
#[expect(
    clippy::too_many_arguments,
    reason = "a note is its place, its length, its pitch from and to, its \
              overtones, its breath and its rattle; each call spells its \
              notes out with these, and a struct would only rename them"
)]
fn note(
    samples: &mut [f32],
    start: f32,
    seconds: f32,
    from_hz: f32,
    to_hz: f32,
    harmonics: usize,
    breath: f32,
    rattle_hz: f32,
    salt: u32,
) {
    let rate = SAMPLE_RATE as f32;
    let first = (start * rate) as usize;
    let count = (seconds * rate) as usize;
    let mut phase = 0.0f32;
    for i in 0..count {
        let Some(sample) = samples.get_mut(first + i) else {
            break;
        };
        let t = i as f32 / rate;
        let progress = t / seconds;
        phase = (phase + (from_hz + (to_hz - from_hz) * progress) / rate).fract();
        let p = phase * std::f32::consts::TAU;
        let voice: f32 = (1..=harmonics.max(1))
            .map(|k| (p * k as f32).sin() / k as f32)
            .sum();
        // A rattle is the throat's buzz: a raven's croak is mostly that.
        let rattle = if rattle_hz > 0.0 {
            0.6 + 0.4 * (t * rattle_hz * std::f32::consts::TAU).sin()
        } else {
            1.0
        };
        let envelope = (progress / 0.1).min(1.0) * (1.0 - progress).max(0.0).powf(1.3);
        *sample += (voice * 0.4 * rattle + noise(first + i, salt) * breath) * envelope;
    }
}

/// A flyer's call, 2026-12-17: one per kind, short, and nothing like a
/// predator's roar, so the hunter never mistakes a bird for a threat.
///
/// * **Raven**: two or three deep, buzzing croaks, falling — the "kraa".
/// * **Golden eagle**: four thin, high yelps, each sliding down.
/// * **Pteranodon**: a hoarse, low rasp. Nobody knows what one sounded
///   like; this fits the size and does not sound like a bird.
/// * **Dimorphodon**: quick, high chittering.
pub fn flyer_call(call: crate::creatures::flyers::Call) -> Synth {
    use crate::creatures::flyers::Call;
    let (seconds, notes): (f32, Vec<(f32, f32, f32, f32)>) = match call {
        Call::Raven => (
            1.0,
            vec![
                (0.0, 0.22, 400.0, 330.0),
                (0.34, 0.22, 380.0, 310.0),
                (0.68, 0.2, 360.0, 300.0),
            ],
        ),
        Call::Eagle => (
            1.0,
            (0..4)
                .map(|k| (k as f32 * 0.22, 0.13, 2500.0, 1750.0))
                .collect(),
        ),
        Call::Pteranodon => (0.7, vec![(0.0, 0.62, 150.0, 105.0)]),
        Call::Dimorphodon => (
            0.6,
            (0..7)
                .map(|k| {
                    (
                        k as f32 * 0.075,
                        0.045,
                        3100.0 + (k % 2) as f32 * 300.0,
                        2700.0,
                    )
                })
                .collect(),
        ),
    };
    let (harmonics, breath, rattle) = match call {
        Call::Raven => (6, 0.25, 47.0),
        Call::Eagle => (2, 0.04, 0.0),
        Call::Pteranodon => (5, 0.7, 31.0),
        Call::Dimorphodon => (2, 0.08, 0.0),
    };
    let mut samples = vec![0.0f32; (seconds * SAMPLE_RATE as f32) as usize];
    for (k, (start, length, from_hz, to_hz)) in notes.into_iter().enumerate() {
        note(
            &mut samples,
            start,
            length,
            from_hz,
            to_hz,
            harmonics,
            breath,
            rattle,
            0xF1C0_0000 + call.index() as u32 * 16 + k as u32,
        );
    }
    if call == Call::Pteranodon {
        // Hoarse: the top taken off.
        low_pass(&mut samples, 0.25);
    }
    normalise(&mut samples, 0.8);
    Synth::new(samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every flyer's call is a short sound that does not clip, shorter than
    /// a predator's roar, and the birds' and the Dimorphodon's are brighter
    /// than one. The Pteranodon's rasp is low and hoarse on purpose, so it is
    /// held only to being short.
    #[test]
    fn flyer_calls_are_short_and_not_roars() {
        use crate::creatures::flyers::Call;
        let brightness = |sound: &Synth| {
            let samples: Vec<f32> = sound.decoder().collect();
            let level = samples.iter().map(|s| s.abs()).sum::<f32>() / samples.len() as f32;
            let steps = samples
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .sum::<f32>()
                / samples.len() as f32;
            steps / level.max(1e-6)
        };
        let roar = creature_call(68.0, 1.7);
        for call in Call::ALL {
            let sound = flyer_call(call);
            let loudest = sound.decoder().fold(0.0f32, |worst, s| worst.max(s.abs()));
            assert!(
                loudest > 0.1 && loudest <= 1.0,
                "{call:?} peaks at {loudest}"
            );
            assert!(sound.seconds() <= 1.2, "{call:?} is {} s", sound.seconds());
            assert!(sound.seconds() < roar.seconds(), "{call:?} outlasts a roar");
            if call != Call::Pteranodon {
                assert!(
                    brightness(&sound) > brightness(&roar),
                    "{call:?} is as dull as a roar"
                );
            }
        }
        assert!(
            brightness(&flyer_call(Call::Eagle)) > brightness(&flyer_call(Call::Raven)),
            "an eagle's yelp should be brighter than a raven's croak"
        );
    }

    /// Nothing may clip. A sample outside -1..1 is distortion on every
    /// playback, and it is the kind of flaw that is obvious in the ear and
    /// invisible in a log — so it is asserted for every generator rather than
    /// trusted to the normalise call at the end of each.
    #[test]
    fn nothing_clips() {
        let sounds = [
            ("surf", surf_loop(5.0)),
            ("gunshot", gunshot()),
            ("soft step", footstep(Footfall::Soft, 0)),
            ("brush step", footstep(Footfall::Brush, 1)),
            ("hard step", footstep(Footfall::Hard, 2)),
            ("water step", footstep(Footfall::Water, 3)),
            ("call", creature_call(70.0, 1.6)),
            ("hit", hit_thump()),
            ("bow", bow_release()),
            ("heavy report", heavy_report()),
            ("crossbow", crossbow_release()),
        ];

        let mechanisms = Mechanism::ALL.map(|kind| ("mechanism", mechanism(kind)));
        for (name, sound) in sounds.into_iter().chain(mechanisms) {
            let mut playback = sound.decoder();
            let loudest = (&mut playback).fold(0.0f32, |worst, s| worst.max(s.abs()));
            assert!(
                loudest > 0.1,
                "{name} is silent or nearly so, peak {loudest}",
            );
            assert!(loudest <= 1.0, "{name} clips at {loudest}");
        }
    }

    /// The surf loop has to be seamless, because the click at the seam is what
    /// makes a synthesised loop recognisable — audible even when the noise
    /// either side of it is not. It is the only loop in the game now that the
    /// wind has no sound of its own.
    #[test]
    fn the_surf_loop_does_not_click_at_the_seam() {
        let samples: Vec<f32> = surf_loop(5.0).decoder().collect();
        let seam = (samples[samples.len() - 1] - samples[0]).abs();

        // The step across the seam should be no worse than the steps within
        // the buffer. Measured against the buffer's own largest
        // sample-to-sample step rather than an absolute figure, because what
        // counts as a click depends on how busy the signal already is.
        let roughest = samples
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(
            seam <= roughest.max(0.01),
            "the surf jumps {seam} across the seam, against {roughest} within it",
        );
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

        // And the heightfield's surfaces all map onto one of the four.
        use crate::world::heightfield::Surface;
        assert_eq!(Footfall::for_surface(Surface::Sand), Footfall::Soft);
        assert_eq!(Footfall::for_surface(Surface::Forest), Footfall::Brush);
        assert_eq!(Footfall::for_surface(Surface::Basalt), Footfall::Hard);
        assert_eq!(Footfall::for_surface(Surface::Seabed), Footfall::Water);
        // Frozen tussock crunches like brush; the glacier's snow is hard.
        assert_eq!(Footfall::for_surface(Surface::Tundra), Footfall::Brush);
        assert_eq!(Footfall::for_surface(Surface::Alpine), Footfall::Hard);
        // The badlands are hard going all over: sandstone, baked clay and
        // the gravel of the dry beds.
        for surface in [Surface::Redrock, Surface::Hardpan, Surface::Wash] {
            assert_eq!(
                Footfall::for_surface(surface),
                Footfall::Hard,
                "{surface:?}"
            );
        }
    }

    /// A hit is a thump and a reload is clicks, and neither may sound like
    /// the other or like the gun. Measured as roughness — the mean step
    /// between samples against the mean level — which is high for a bright
    /// click and low for a dull, low sound.
    #[test]
    fn a_hit_is_dull_and_a_reload_is_bright() {
        let roughness = |sound: Synth| {
            let samples: Vec<f32> = sound.decoder().collect();
            let level = samples.iter().map(|s| s.abs()).sum::<f32>() / samples.len() as f32;
            let steps = samples
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .sum::<f32>()
                / samples.len() as f32;
            steps / level.max(1e-6)
        };
        let thump = roughness(hit_thump());
        let crack = roughness(gunshot());
        assert!(thump < crack * 0.5, "a hit {thump} against the gun {crack}");
        // The bow's string is nothing like a report: a low thrum, short.
        let twang = roughness(bow_release());
        assert!(
            twang < crack * 0.5,
            "the bow {twang} against the gun {crack}"
        );
        assert!(bow_release().seconds() < gunshot().seconds());
        for kind in Mechanism::ALL {
            let click = roughness(mechanism(kind));
            // Twice, not more: a break-action dropping open is a clunk, the
            // dullest of them by design (0.18 against the hit's 0.08 when
            // written), and it only has to be unmistakable for a hit.
            assert!(
                click > thump * 2.0,
                "{kind:?} {click} against a hit {thump}"
            );
            assert!(
                mechanism(kind).seconds() < 0.5,
                "{kind:?} is a click, not a sound"
            );
        }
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
