//! The score: thirty-two bars of sixteenths at 116 to the minute, in D minor
//! on guitars tuned down to drop D. Every note here is this project's own:
//! what it takes from Rammstein is the grammar, not a phrase (DESIGN.md,
//! "Lodge music, as built").
//!
//! | Bars  | What                                                           |
//! |-------|----------------------------------------------------------------|
//! | 1-4   | The synth alone, its filter opening; a side drum marching in   |
//! | 5-12  | The riff: palm-muted chugs on D, the kick doubling every one   |
//! | 13-20 | The verse: the guitars only stab, the kick stamps the beat     |
//! | 21-28 | The chorus: chords chugged in eighths, a choir over them       |
//! | 29-32 | The riff again, and a last chord that rings into bar 1         |

use std::ops::Range;

use super::sounds::{Hand, Sound};

pub const INTRO: Range<usize> = 0..4;
pub const RIFF: Range<usize> = 4..12;
pub const VERSE: Range<usize> = 12..20;
pub const CHORUS: Range<usize> = 20..28;
pub const REPRISE: Range<usize> = 28..32;

/// The chorus's chords, a bar each, as the roots of power chords in drop D.
pub const CHORUS_CHORDS: [&str; 8] = ["D", "Bb", "F", "C", "D", "Bb", "G", "A"];

/// The choir over each chorus chord, as MIDI notes: close triads whose top
/// voice moves by step, A B♭ A G A F G A.
pub const CHOIR: [[u8; 3]; 8] = [
    [62, 65, 69], // D minor
    [62, 65, 70], // B♭
    [60, 65, 69], // F
    [60, 64, 67], // C
    [62, 65, 69], // D minor
    [58, 62, 65], // B♭
    [58, 62, 67], // G minor
    [61, 64, 69], // A
];

/// The sequencer synth's two bars: a pedal D on every other sixteenth, under
/// a line that wanders the minor scale.
const SEQUENCE: [[u8; 16]; 2] = [
    [
        50, 57, 50, 53, 50, 60, 50, 57, 50, 53, 50, 62, 50, 57, 50, 53,
    ],
    [
        50, 58, 50, 53, 50, 57, 50, 52, 50, 53, 50, 57, 50, 58, 50, 57,
    ],
];

/// The riff: two bars, the second answering the first, and the bar it
/// breaks off on before the verse.
const RIFF_A: &str = "x . x x . x . x x . x . F - - -";
const RIFF_B: &str = "x . x x . x . x x . x . Eb - C -";
const RIFF_BREAK: &str = "x . x x . x . x Bb - - - - - - -";
/// The verse: an open D stabbed and stopped, and every fourth bar a turn.
const VERSE_STAB: &str = "D - - . . . . . . . . . . . . .";
const VERSE_TURN: &str = "D - - . . . . . . . . . x . x .";
/// A drum corps' cadence for the side drum, accents in threes and twos.
const CADENCE: &str = "8228228282828888";

/// Which player a note is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    GuitarLeft,
    GuitarRight,
    Bass,
    Synth,
    Drums,
    Choir,
}

impl Part {
    /// Whether a part's next note stops its last: a hand on the strings
    /// does, and so does a synth that plays one note at a time.
    pub fn chokes(self) -> bool {
        matches!(
            self,
            Part::GuitarLeft | Part::GuitarRight | Part::Bass | Part::Synth
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Note {
    /// `None` is a rest: the part's last note stops there.
    pub sound: Option<Sound>,
    pub part: Part,
    /// Sixteenths from the top of the score; fractional for a player a
    /// little behind the beat.
    pub step: f32,
    pub gain: f32,
    /// −1 hard left to 1 hard right.
    pub pan: f32,
    /// How much of it goes to the room.
    pub send: f32,
}

impl Note {
    fn rest(part: Part, step: f32) -> Self {
        Self {
            sound: None,
            part,
            step,
            gain: 0.0,
            pan: 0.0,
            send: 0.0,
        }
    }
}

/// The whole score, every part.
pub fn score() -> Vec<Note> {
    let mut notes = Vec::new();
    intro(&mut notes);
    riff(&mut notes);
    verse(&mut notes);
    chorus(&mut notes);
    reprise(&mut notes);
    notes
}

/// Where each note is stopped by its part's next note or rest, in
/// sixteenths, or `None` if it rings out. A part's last note is stopped by
/// its first, a loop later, so the loop is played as one piece.
pub fn stops(notes: &[Note]) -> Vec<Option<f32>> {
    let length = (super::BARS * 16) as f32;
    let mut stops = vec![None; notes.len()];
    let parts = [
        Part::GuitarLeft,
        Part::GuitarRight,
        Part::Bass,
        Part::Synth,
        Part::Drums,
        Part::Choir,
    ];
    for part in parts.into_iter().filter(|it| it.chokes()) {
        let mut order: Vec<usize> = (0..notes.len())
            .filter(|&index| notes[index].part == part)
            .collect();
        order.sort_by(|a, b| notes[*a].step.total_cmp(&notes[*b].step));
        for (k, &index) in order.iter().enumerate() {
            let next = match order.get(k + 1) {
                Some(&next) => notes[next].step,
                None => notes[order[0]].step + length,
            };
            if notes[index].sound.is_some() && next > notes[index].step {
                stops[index] = Some(next);
            }
        }
    }
    stops
}

fn at(bar: usize, step: usize) -> f32 {
    (bar * 16 + step) as f32
}

/// The bottom note of a power chord in drop D, by name.
fn root(name: &str) -> u8 {
    match name {
        "D" => 38,
        "Eb" => 39,
        "E" => 40,
        "F" => 41,
        "G" => 43,
        "A" => 45,
        "Bb" => 46,
        "C" => 48,
        other => panic!("the score names a chord it has no root for: {other}"),
    }
}

/// One bar of the guitars, a token a sixteenth: `x` a palm-muted chug on D,
/// `xF` one on F, `hF` a half-muted one, `F` an open chord, `-` let it ring
/// and `.` stop it. Both guitars play it, one hard left and one hard right a
/// fraction behind, which is what makes two players sound like a wall; with
/// `bass`, the bass doubles it an octave down. Returns each attack's step,
/// and whether it was an open chord.
fn guitars(
    notes: &mut Vec<Note>,
    bar: usize,
    line: &str,
    gain: f32,
    bass: bool,
) -> Vec<(usize, bool)> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    assert_eq!(
        tokens.len(),
        16,
        "bar {bar} of the guitars is not 16 steps: {line}"
    );
    let mut attacks = Vec::new();
    for (step, token) in tokens.into_iter().enumerate() {
        let when = at(bar, step);
        match token {
            "-" => {}
            "." => {
                notes.push(Note::rest(Part::GuitarLeft, when));
                notes.push(Note::rest(Part::GuitarRight, when));
                if bass {
                    notes.push(Note::rest(Part::Bass, when));
                }
            }
            token => {
                let (hand, name) = if let Some(name) = token.strip_prefix('x') {
                    (Hand::Mute, name)
                } else if let Some(name) = token.strip_prefix('h') {
                    (Hand::Half, name)
                } else {
                    (Hand::Open, token)
                };
                let root = root(if name.is_empty() { "D" } else { name });
                for (take, part, pan, behind) in [
                    (0, Part::GuitarLeft, -0.85, 0.0),
                    (1, Part::GuitarRight, 0.85, 0.045),
                ] {
                    notes.push(Note {
                        sound: Some(Sound::Guitar { root, hand, take }),
                        part,
                        step: when + behind,
                        gain,
                        pan,
                        send: 0.06,
                    });
                }
                if bass {
                    notes.push(Note {
                        sound: Some(Sound::Bass {
                            note: root - 12,
                            hand,
                        }),
                        part: Part::Bass,
                        step: when,
                        gain: 0.5,
                        pan: 0.0,
                        send: 0.0,
                    });
                }
                attacks.push((step, hand == Hand::Open));
            }
        }
    }
    attacks
}

/// A drum hit, placed in the kit.
fn hit(sound: Sound, step: f32, gain: f32) -> Note {
    let (pan, send) = match sound {
        Sound::Snare => (0.0, 0.3),
        Sound::MarchSnare => (-0.1, 0.25),
        Sound::ClosedHat | Sound::OpenHat => (0.3, 0.05),
        Sound::Crash => (-0.35, 0.15),
        Sound::HighTom => (-0.3, 0.2),
        Sound::FloorTom => (0.3, 0.2),
        _ => (0.0, 0.0),
    };
    Note {
        sound: Some(sound),
        part: Part::Drums,
        step,
        gain,
        pan,
        send,
    }
}

/// One bar of one drum, a character a sixteenth: a digit is a hit that loud
/// (9 the loudest), anything else nothing.
fn drum(notes: &mut Vec<Note>, bar: usize, sound: Sound, line: &str, scale: f32) {
    for (step, c) in line.chars().filter(|c| !c.is_whitespace()).enumerate() {
        if let Some(loud) = c.to_digit(10).filter(|loud| *loud > 0) {
            notes.push(hit(sound, at(bar, step), loud as f32 / 9.0 * scale));
        }
    }
}

/// The sequencer synth over some sixteenths of a bar, its filter at
/// `bright(step)`, a little left and right by turns.
fn sequence(
    notes: &mut Vec<Note>,
    bar: usize,
    steps: Range<usize>,
    bright: impl Fn(usize) -> u8,
    gain: f32,
) {
    for step in steps {
        let accent = if step % 4 == 0 { 1.0 } else { 0.8 };
        notes.push(Note {
            sound: Some(Sound::Pluck {
                note: SEQUENCE[bar % 2][step],
                bright: bright(step).min(23),
            }),
            part: Part::Synth,
            step: at(bar, step),
            gain: gain * accent,
            pan: if step % 2 == 0 { -0.3 } else { 0.3 },
            send: 0.3,
        });
    }
}

/// The synth alone, opening from a murmur over four bars; a side drum
/// marching in on the third, louder on the fourth, with the kick stamping
/// the beat and the floor tom calling the riff in.
fn intro(notes: &mut Vec<Note>) {
    for bar in INTRO {
        let opened = |step: usize| 2 + ((bar * 16 + step) as f32 / 64.0 * 18.0) as u8;
        sequence(notes, bar, 0..16, opened, 0.55);
    }
    drum(notes, 2, Sound::MarchSnare, CADENCE, 0.55);
    drum(notes, 3, Sound::MarchSnare, CADENCE, 0.9);
    drum(notes, 3, Sound::Kick, "9...9...9...9...", 0.85);
    drum(notes, 3, Sound::FloorTom, "............7.9.", 1.0);
}

/// A bar of the riff: the guitars, the kick doubling every attack (harder
/// on the open chords), the backbeat and the hats.
fn riff_bar(notes: &mut Vec<Note>, bar: usize, line: &str, open_hat: bool) {
    for (step, open) in guitars(notes, bar, line, 0.5, true) {
        notes.push(hit(
            Sound::Kick,
            at(bar, step),
            if open { 0.95 } else { 0.8 },
        ));
    }
    drum(notes, bar, Sound::Snare, "....8.......8...", 1.0);
    if open_hat {
        drum(notes, bar, Sound::ClosedHat, "4.3.4.3.4.3.4...", 1.0);
        drum(notes, bar, Sound::OpenHat, "..............5.", 1.0);
    } else {
        drum(notes, bar, Sound::ClosedHat, "4.3.4.3.4.3.4.3.", 1.0);
    }
    // The synth high and quiet over it, as the riff's top line.
    sequence(notes, bar, 0..16, |_| 20, 0.14);
}

/// Eight bars of the riff, crashing in at the top and halfway, breaking off
/// on a held B♭ and a fill down the toms into the verse.
fn riff(notes: &mut Vec<Note>) {
    for bar in RIFF {
        let k = bar - RIFF.start;
        if bar + 1 == RIFF.end {
            for (step, _) in guitars(notes, bar, RIFF_BREAK, 0.5, true) {
                notes.push(hit(Sound::Kick, at(bar, step), 0.9));
            }
            drum(notes, bar, Sound::Snare, "....8.........89", 1.0);
            drum(notes, bar, Sound::HighTom, "..........78....", 1.0);
            drum(notes, bar, Sound::FloorTom, "............89..", 1.0);
            drum(notes, bar, Sound::ClosedHat, "4.3.4.3.4.......", 1.0);
        } else {
            riff_bar(
                notes,
                bar,
                if k.is_multiple_of(2) { RIFF_A } else { RIFF_B },
                k.is_multiple_of(2),
            );
        }
        if k.is_multiple_of(4) {
            notes.push(hit(
                Sound::Crash,
                at(bar, 0),
                if k == 0 { 1.0 } else { 0.8 },
            ));
        }
    }
}

/// Eight bars of verse, where a singer would be: the guitars only stab, the
/// bass keeps eighths on D, the kick stamps four to the bar and the side
/// drum creeps back in, rolling up into the chorus.
fn verse(notes: &mut Vec<Note>) {
    for bar in VERSE {
        let k = bar - VERSE.start;
        let last = bar + 1 == VERSE.end;
        guitars(
            notes,
            bar,
            if k % 4 == 3 { VERSE_TURN } else { VERSE_STAB },
            0.5,
            false,
        );
        for step in (0..16).step_by(2) {
            notes.push(Note {
                sound: Some(Sound::Bass {
                    note: 26,
                    hand: Hand::Mute,
                }),
                part: Part::Bass,
                step: at(bar, step),
                gain: if step % 4 == 0 { 0.5 } else { 0.4 },
                pan: 0.0,
                send: 0.0,
            });
        }
        drum(notes, bar, Sound::Kick, "9...9...9...9...", 0.95);
        drum(
            notes,
            bar,
            Sound::Snare,
            if last {
                "....8...45678999"
            } else {
                "....8.......8..."
            },
            1.0,
        );
        if k % 2 == 1 {
            drum(notes, bar, Sound::ClosedHat, "4.4.4.4.4.4.4...", 1.0);
            drum(notes, bar, Sound::OpenHat, "..............5.", 1.0);
        } else {
            drum(notes, bar, Sound::ClosedHat, "4.4.4.4.4.4.4.4.", 1.0);
        }
        if k >= 4 && !last {
            drum(notes, bar, Sound::MarchSnare, "3222322232223222", 0.45);
        }
        sequence(notes, bar, 0..16, |_| 14, 0.26);
    }
    notes.push(hit(Sound::Crash, at(VERSE.start, 0), 0.7));
}

/// Eight bars of chorus: each chord rung open and then chugged half-muted in
/// eighths, the fourth and eighth bars pushing; the bass under it and the
/// choir over it, one chord a bar.
fn chorus(notes: &mut Vec<Note>) {
    for bar in CHORUS {
        let k = bar - CHORUS.start;
        let r = CHORUS_CHORDS[k];
        let line = if k % 4 == 3 {
            format!("{r} - h{r} - h{r} - h{r} - {r} - - - {r} - - -")
        } else {
            format!("{r} - h{r} - h{r} - h{r} - h{r} - h{r} - h{r} - h{r} -")
        };
        guitars(notes, bar, &line, 0.62, true);
        for (take, pan) in [(0, -0.45), (1, 0.45)] {
            notes.push(Note {
                sound: Some(Sound::Choir {
                    chord: k as u8,
                    take,
                }),
                part: Part::Choir,
                step: at(bar, 0),
                gain: 0.42,
                pan,
                send: 0.5,
            });
        }
        drum(notes, bar, Sound::Kick, "9.....9.9.....9.", 0.95);
        drum(
            notes,
            bar,
            Sound::Snare,
            if bar + 1 == CHORUS.end {
                "....9.......7899"
            } else {
                "....9.......9..."
            },
            1.0,
        );
        drum(notes, bar, Sound::ClosedHat, "5.4.5.4.5.4.5.4.", 1.0);
        if k.is_multiple_of(4) {
            notes.push(hit(Sound::Crash, at(bar, 0), 0.9));
        }
    }
}

/// The riff three bars more, and a last open D with the kick and a crash,
/// left to ring across the loop into bar 1 as the synth creeps back in.
fn reprise(notes: &mut Vec<Note>) {
    for bar in REPRISE {
        let k = bar - REPRISE.start;
        if bar + 1 == REPRISE.end {
            guitars(notes, bar, "D - - - - - - - - - - - - - - -", 0.55, true);
            notes.push(hit(Sound::Kick, at(bar, 0), 1.0));
            notes.push(hit(Sound::Crash, at(bar, 0), 1.0));
            sequence(notes, bar, 8..16, |_| 1, 0.22);
        } else {
            riff_bar(
                notes,
                bar,
                if k.is_multiple_of(2) { RIFF_A } else { RIFF_B },
                k.is_multiple_of(2),
            );
            if k == 0 {
                notes.push(hit(Sound::Crash, at(bar, 0), 1.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kicks_at(notes: &[Note]) -> Vec<f32> {
        notes
            .iter()
            .filter(|it| it.sound == Some(Sound::Kick))
            .map(|it| it.step)
            .collect()
    }

    /// Every note is inside the thirty-two bars, and every part has notes.
    #[test]
    fn the_score_is_thirty_two_bars_and_every_part_plays() {
        let notes = score();
        let end = (super::super::BARS * 16) as f32;
        assert!(notes.iter().all(|it| it.step >= 0.0 && it.step < end));
        for part in [
            Part::GuitarLeft,
            Part::GuitarRight,
            Part::Bass,
            Part::Synth,
            Part::Drums,
            Part::Choir,
        ] {
            assert!(
                notes.iter().any(|it| it.part == part && it.sound.is_some()),
                "{part:?} never plays"
            );
        }
    }

    /// The verse marches: a kick on every beat of every bar of it.
    #[test]
    fn the_verse_marches() {
        let kicks = kicks_at(&score());
        for bar in VERSE {
            for beat in 0..4 {
                let step = at(bar, beat * 4);
                assert!(
                    kicks.contains(&step),
                    "no kick at bar {} beat {}",
                    bar + 1,
                    beat + 1
                );
            }
        }
    }

    /// In the riff the kick doubles the guitar: a kick under every attack.
    #[test]
    fn the_kick_doubles_the_riff() {
        let notes = score();
        let kicks = kicks_at(&notes);
        let riff_bars = RIFF.chain(REPRISE.start..REPRISE.end - 1);
        let starts: Vec<f32> = riff_bars.map(|bar| at(bar, 0)).collect();
        for note in notes.iter().filter(|it| {
            it.part == Part::GuitarLeft
                && it.sound.is_some()
                && starts
                    .iter()
                    .any(|start| it.step >= *start && it.step < start + 16.0)
        }) {
            assert!(
                kicks.contains(&note.step),
                "a riff chug at {} has no kick",
                note.step
            );
        }
    }

    /// The choir sings the chord the guitars play: each of its triads holds
    /// the chord's root.
    #[test]
    fn the_choir_sings_the_guitars_chords() {
        for (chord, voices) in CHORUS_CHORDS.iter().zip(CHOIR) {
            let class = root(chord) % 12;
            assert!(
                voices.iter().any(|note| note % 12 == class),
                "the choir over {chord} is {voices:?}"
            );
        }
    }

    /// A guitar's note is stopped by its next one, and the very last rings
    /// on until the first comes round again.
    #[test]
    fn a_hand_on_the_strings_stops_each_chord() {
        let notes = score();
        let stops = stops(&notes);
        let left: Vec<(usize, &Note)> = notes
            .iter()
            .enumerate()
            .filter(|(_, it)| it.part == Part::GuitarLeft && it.sound.is_some())
            .collect();
        let (last, note) = left
            .iter()
            .max_by(|a, b| a.1.step.total_cmp(&b.1.step))
            .copied()
            .expect("the guitar plays");
        let wrap = stops[last].expect("the last chord is stopped a loop on");
        assert!(
            wrap > (super::super::BARS * 16) as f32,
            "it stops at {wrap}"
        );
        assert!(note.step < wrap);
        for (index, note) in &left {
            if let Some(stop) = stops[*index] {
                assert!(stop > note.step);
            }
        }
    }
}
