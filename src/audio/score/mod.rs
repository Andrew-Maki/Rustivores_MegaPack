//! The lodge's music: an original score, synthesised at startup like every
//! other sound in the game.
//!
//! Andrew, 2026-12-17: the music "should be reminiscent of Rammstein songs
//! like Deutschland, Ich tu dir weh, Links 2 3 4". Asked about sampling the
//! records he owns, he decided: "we will skip the sampling .. let's just use
//! original score you create". So nothing here is theirs: no riff, no
//! melody, no sample. What is borrowed is the grammar of the genre, Neue
//! Deutsche Härte:
//!
//! * **Guitars tuned down to drop D**, double-tracked hard left and right,
//!   palm-muted into tight, machine-like chugs, with open power chords as
//!   accents and a gate that stops each one dead.
//! * **A kick that doubles the guitar** in the riff, and stamps four to the
//!   bar in the verse: the march.
//! * **A dark sequencer synth** pulsing in sixteenths, alone at the top.
//! * **A side drum's cadence**, and **a choir** in the chorus where a singer
//!   would be.
//!
//! **How it is made** ([`sheet`], [`sounds`], [`dsp`]). A score of notes on
//! a grid of sixteenths, and a sampler: every distinct sound is rendered
//! once and mixed in wherever the score has it, each guitar, bass and synth
//! note stopped by its part's next, as a hand on the strings stops one. The
//! guitars are Karplus–Strong strings through a waveshaper and a cabinet's
//! roll-off. The drums are the usual synthesis. A small room under the
//! snare, the synth and the choir.
//!
//! **It loops without a seam, by construction.** It is rendered with
//! [`TAIL`] seconds past its end, and the tail is folded back onto its
//! start, so the last chord rings into bar 1 exactly as it would with the
//! song played twice through. No crossfade, no click.
//!
//! **It plays in the lodge only**, the hub, never on a hunt, where music
//! would mask the cues the perception mechanic is built on (DESIGN.md, "No
//! music in play").

mod dsp;
pub mod sheet;
mod sounds;

use std::collections::HashMap;
use std::f32::consts::FRAC_PI_4;
use std::path::Path;

use super::synth::Synth;
use sounds::Sound;

/// The score's sample rate: 32 kHz, so the cymbals keep their shine up to
/// 16 kHz, which the 22 kHz the rest of the game's sounds use would dull.
pub const RATE: u32 = 32_000;
/// Beats to the minute.
pub const BPM: f32 = 116.0;
/// How long the loop is.
pub const BARS: usize = 32;
/// Seconds rendered past the end of the loop and folded back onto its
/// start: the last chord's ring and the room's tail.
const TAIL: f32 = 4.0;
/// How much of the room is heard.
const WET: f32 = 0.16;
/// The loudest the mix is allowed, with the master's saturation, as a share
/// of full scale.
const CEILING: f32 = 0.89;
/// How hard the master is pushed into its saturation, which is the glue.
const MASTER_DRIVE: f32 = 1.8;

/// Frames in a sixteenth note.
pub fn step_frames() -> f64 {
    60.0 / BPM as f64 / 4.0 * RATE as f64
}

/// The frame a step (in sixteenths, fractional) falls on.
pub fn frame_of(step: f32) -> usize {
    (step as f64 * step_frames()).round().max(0.0) as usize
}

/// Frames in one time round.
pub fn loop_frames() -> usize {
    frame_of((BARS * 16) as f32)
}

pub fn bar_seconds() -> f32 {
    60.0 / BPM * 4.0
}

/// Equal-power panning: the left and right gains for `pan`, −1 to 1.
fn pan_law(pan: f32) -> (f32, f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * FRAC_PI_4;
    (angle.cos(), angle.sin())
}

/// What a mix came out at, for the log and the tests.
#[derive(Clone, Copy, Debug)]
pub struct Mixed {
    /// Distinct sounds rendered for it.
    pub sounds: usize,
    pub notes: usize,
    /// The room against the dry mix, as a ratio of their loudness.
    pub wet_to_dry: f32,
}

/// The lodge's score, mixed: interleaved stereo at [`RATE`], one loop long.
pub fn lodge_score() -> (Synth, Mixed) {
    let length = loop_frames();
    let total = length + dsp::frames(TAIL);
    let mut left = vec![0.0f32; total];
    let mut right = vec![0.0f32; total];
    let mut send = vec![0.0f32; total];

    let notes = sheet::score();
    let stops = sheet::stops(&notes);
    let fade = dsp::frames(0.008);
    let mut rendered: HashMap<Sound, Vec<f32>> = HashMap::new();
    for (note, stop) in notes.iter().zip(&stops) {
        let Some(sound) = note.sound else {
            continue;
        };
        let samples = rendered
            .entry(sound)
            .or_insert_with(|| sounds::render(sound));
        let start = frame_of(note.step);
        // Stopped by the part's next note: cut there, with a few
        // milliseconds' fade so the cut does not click.
        let until = stop.map_or(samples.len(), |stop| {
            (frame_of(stop).saturating_sub(start) + fade).min(samples.len())
        });
        let fading = if until < samples.len() {
            fade.min(until)
        } else {
            0
        };
        let (to_left, to_right) = pan_law(note.pan);
        for (index, sample) in samples.iter().take(until).enumerate() {
            let at = start + index;
            if at >= total {
                break;
            }
            let mut value = sample * note.gain;
            if fading > 0 && index + fading >= until {
                value *= (until - index) as f32 / fading as f32;
            }
            left[at] += value * to_left;
            right[at] += value * to_right;
            send[at] += value * note.send;
        }
    }

    let loudness = |samples: &[f32]| {
        (samples.iter().map(|it| it * it).sum::<f32>() / samples.len().max(1) as f32).sqrt()
    };
    let dry = 0.5 * (loudness(&left) + loudness(&right));
    let wet_left = dsp::room(&send, 0, 0.8, 0.3);
    let wet_right = dsp::room(&send, 17, 0.8, 0.3);
    let wet = 0.5 * (loudness(&wet_left) + loudness(&wet_right)) * WET;
    for index in 0..total {
        left[index] += wet_left[index] * WET;
        right[index] += wet_right[index] * WET;
    }

    // One time round: the tail folded back onto the start.
    for index in 0..total - length {
        left[index] += left[length + index];
        right[index] += right[length + index];
    }
    left.truncate(length);
    right.truncate(length);

    // The master: to full scale, pushed into a soft saturation, which
    // takes the kick's spikes down and brings everything else up, then the
    // ceiling. Memoryless, so the seam stays seamless.
    let peak = left
        .iter()
        .chain(&right)
        .fold(0.0f32, |most, it| most.max(it.abs()))
        .max(1e-6);
    let shape = |x: f32| (x / peak * MASTER_DRIVE).tanh() / MASTER_DRIVE.tanh() * CEILING;
    let mut interleaved = Vec::with_capacity(length * 2);
    for (l, r) in left.iter().zip(&right) {
        interleaved.push(shape(*l));
        interleaved.push(shape(*r));
    }
    (
        Synth::stereo(RATE, interleaved),
        Mixed {
            sounds: rendered.len(),
            notes: notes.iter().filter(|it| it.sound.is_some()).count(),
            wet_to_dry: wet / dry.max(1e-6),
        },
    )
}

/// A buffer as a 16-bit PCM WAV file, played `times` times round.
pub fn wav(synth: &Synth, times: usize) -> Vec<u8> {
    let channels = synth.channels();
    let rate = synth.rate();
    let samples = synth.samples();
    let data_len = samples.len() * 2 * times.max(1);
    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    for _ in 0..times.max(1) {
        for sample in samples {
            out.extend_from_slice(
                &((sample.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes(),
            );
        }
    }
    out
}

/// Where `--music-wav` writes the score.
pub const WAV_PATH: &str = "userdata/music/lodge-score.wav";

/// `--music-wav`: the score written to [`WAV_PATH`], twice round so the
/// loop's seam can be heard, to be listened to without starting the game.
pub fn export() -> bevy::app::AppExit {
    let started = std::time::Instant::now();
    let (score, mixed) = lodge_score();
    let path = Path::new(WAV_PATH);
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(path, wav(&score, 2)));
    match written {
        Ok(()) => {
            println!(
                "--music-wav: the lodge score, {BARS} bars at {BPM} bpm ({:.1} s a time round), \
                 {} notes from {} sounds, the room at {:.2} of the dry mix, composed in {:.1?}; \
                 written twice round to {WAV_PATH}",
                score.seconds(),
                mixed.notes,
                mixed.sounds,
                mixed.wet_to_dry,
                started.elapsed(),
            );
            bevy::app::AppExit::Success
        }
        Err(err) => {
            eprintln!("--music-wav: could not write {WAV_PATH}: {err}");
            bevy::app::AppExit::error()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::LazyLock;

    /// The score, mixed once for every test here: a second or so of work.
    static SCORE: LazyLock<(Synth, Mixed)> = LazyLock::new(lodge_score);

    fn channel(which: usize) -> Vec<f32> {
        SCORE
            .0
            .samples()
            .iter()
            .skip(which)
            .step_by(2)
            .copied()
            .collect()
    }

    fn bars(samples: &[f32], range: std::ops::Range<usize>) -> &[f32] {
        let bar = loop_frames() / BARS;
        &samples[range.start * bar..range.end * bar]
    }

    fn loudness(samples: &[f32]) -> f32 {
        (samples.iter().map(|it| it * it).sum::<f32>() / samples.len().max(1) as f32).sqrt()
    }

    /// Thirty-two bars at 116, stereo at 32 kHz: 66.2 s.
    #[test]
    fn the_score_is_thirty_two_bars_at_its_tempo() {
        let (score, mixed) = &*SCORE;
        assert_eq!(score.channels(), 2);
        assert_eq!(score.rate(), RATE);
        let expected = BARS as f32 * bar_seconds();
        assert!(
            (score.seconds() - expected).abs() < 0.01,
            "{} s",
            score.seconds()
        );
        assert!((expected - 66.2).abs() < 0.1);
        assert!(mixed.notes > 1000, "{} notes", mixed.notes);
        println!("{mixed:?}");
    }

    /// Loud, and never over the ceiling.
    #[test]
    fn the_score_never_clips() {
        let peak = SCORE
            .0
            .samples()
            .iter()
            .fold(0.0f32, |most, it| most.max(it.abs()));
        assert!(peak <= CEILING + 1e-4 && peak > 0.8, "peaks at {peak}");
        assert!(SCORE.0.samples().iter().all(|it| it.is_finite()));
        let level = loudness(SCORE.0.samples());
        assert!(level > 0.12, "only {level} loud overall");
    }

    /// The end runs into the start with no jump bigger than the music makes
    /// anywhere else: the seam cannot be heard.
    #[test]
    fn the_score_loops_without_a_seam() {
        for which in 0..2 {
            let samples = channel(which);
            let mut steps: Vec<f32> = samples.windows(2).map(|it| (it[1] - it[0]).abs()).collect();
            steps.sort_by(f32::total_cmp);
            let usual = steps[steps.len() * 999 / 1000];
            let seam = (samples[0] - samples[samples.len() - 1]).abs();
            assert!(
                seam <= usual,
                "channel {which}: the seam jumps {seam}, against {usual}"
            );
        }
    }

    /// The verse leaves room for the singer it has not got: quieter than
    /// the chorus by a good margin.
    #[test]
    fn the_verse_is_lighter_than_the_chorus() {
        let mono: Vec<f32> = channel(0)
            .iter()
            .zip(channel(1))
            .map(|(l, r)| 0.5 * (l + r))
            .collect();
        let verse = loudness(bars(&mono, sheet::VERSE));
        let chorus = loudness(bars(&mono, sheet::CHORUS));
        assert!(
            verse < chorus * 0.85,
            "the verse {verse:.3}, the chorus {chorus:.3}"
        );
    }

    /// The two guitars stand one each side: in the riff the left and right
    /// differ by a good share of what they share.
    #[test]
    fn the_guitars_stand_left_and_right() {
        let (left, right) = (channel(0), channel(1));
        let (left, right) = (bars(&left, sheet::RIFF), bars(&right, sheet::RIFF));
        let mid: Vec<f32> = left.iter().zip(right).map(|(l, r)| 0.5 * (l + r)).collect();
        let side: Vec<f32> = left.iter().zip(right).map(|(l, r)| 0.5 * (l - r)).collect();
        let width = loudness(&side) / loudness(&mid);
        assert!(width > 0.25, "the riff is only {width:.2} wide");
    }

    /// There is weight at the bottom: in the riff, a good share of the
    /// energy is under 150 Hz, the kick, the bass and the low string.
    #[test]
    fn the_riff_has_weight_low_down() {
        let mono: Vec<f32> = channel(0)
            .iter()
            .zip(channel(1))
            .map(|(l, r)| 0.5 * (l + r))
            .collect();
        let riff = bars(&mono, sheet::RIFF);
        let mut low = dsp::Biquad::low_pass(150.0, 0.7);
        let under: Vec<f32> = riff.iter().map(|it| low.run(*it)).collect();
        let share = loudness(&under) / loudness(riff);
        assert!(share > 0.3, "only {share:.2} of the riff is under 150 Hz");
    }

    /// A WAV of it has the right header and every sample.
    #[test]
    fn the_wav_is_well_formed() {
        let bytes = wav(&SCORE.0, 2);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 2, "stereo");
        assert_eq!(
            u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
            RATE
        );
        assert_eq!(bytes.len(), 44 + SCORE.0.samples().len() * 2 * 2);
    }

    /// Not a check: what the mix measures, for tuning it without ears.
    /// `cargo test --bin rustivores -- the_mix_measured --ignored --nocapture`
    /// prints how loud each bar is, and each section's share of energy in
    /// five bands, lowest to highest.
    #[test]
    #[ignore = "a measurement to read, not a pass or a fail"]
    fn the_mix_measured() {
        let mono: Vec<f32> = channel(0)
            .iter()
            .zip(channel(1))
            .map(|(l, r)| 0.5 * (l + r))
            .collect();
        let bar_level: Vec<String> = (0..BARS)
            .map(|bar| format!("{:.2}", loudness(bars(&mono, bar..bar + 1))))
            .collect();
        println!("loudness by bar: {}", bar_level.join(" "));
        for (name, range) in [
            ("intro", sheet::INTRO),
            ("riff", sheet::RIFF),
            ("verse", sheet::VERSE),
            ("chorus", sheet::CHORUS),
            ("reprise", sheet::REPRISE),
        ] {
            let section = bars(&mono, range);
            let total = loudness(section).max(1e-6);
            let band = |mut filters: Vec<dsp::Biquad>| -> f32 {
                let through: Vec<f32> = section
                    .iter()
                    .map(|it| filters.iter_mut().fold(*it, |x, filter| filter.run(x)))
                    .collect();
                loudness(&through) / total
            };
            println!(
                "{name:8} {total:.3}: <150 {:.2}  150-500 {:.2}  500-2k {:.2}  2k-6k {:.2}  >6k {:.2}",
                band(vec![
                    dsp::Biquad::low_pass(150.0, 0.7),
                    dsp::Biquad::low_pass(150.0, 0.7)
                ]),
                band(vec![
                    dsp::Biquad::high_pass(150.0, 0.7),
                    dsp::Biquad::low_pass(500.0, 0.7)
                ]),
                band(vec![
                    dsp::Biquad::high_pass(500.0, 0.7),
                    dsp::Biquad::low_pass(2000.0, 0.7)
                ]),
                band(vec![
                    dsp::Biquad::high_pass(2000.0, 0.7),
                    dsp::Biquad::low_pass(6000.0, 0.7)
                ]),
                band(vec![
                    dsp::Biquad::high_pass(6000.0, 0.7),
                    dsp::Biquad::high_pass(6000.0, 0.7)
                ]),
            );
        }
    }
}
