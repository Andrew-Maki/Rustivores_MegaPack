//! Audio: the other half of the sound mechanic.
//!
//! Until now the animals could hear the player and the player could hear
//! nothing. DESIGN.md is explicit that this is a mechanic rather than polish —
//! "footstep noise by surface, scent and sound propagation and the SFX/music
//! buses are perception mechanics in Hunt mode, not polish" — and two of the
//! things here are load-bearing:
//!
//! * **Predators call.** Andrew's rule, 2026-12-03. In a trophy hunt the
//!   player carries no lethal weapon and evasion is the only answer, which is
//!   only possible if there was a warning. An unannounced predator is an
//!   unavoidable one.
//! * **The wind is audible, and its loudness tracks the wind field.** So the
//!   thing that decides whether the player is giving away scent or noise is
//!   something they can *hear* changing as they climb, not only a HUD line.
//!   The readout teaches the rule; the sound makes it felt.
//!
//! **No music during a hunt.** Also Andrew's, and for a reason worth keeping:
//! music masks the exact cues the perception mechanic is built on. The music
//! bus exists, is mixed and has its toggle — it is simply silent on an island,
//! and the lodge and menus are where it will play.
//!
//! Everything is synthesised at startup — see [`synth`]. No audio files, so
//! nothing to credit and nothing to download.

pub mod synth;

use bevy::audio::{AddAudioSource, AudioSink, AudioSinkPlayback, SpatialListener, Volume};
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::creatures::behaviour::Temperament;
use crate::creatures::{Creature, CreatureParams};
use crate::perception::HunterSignals;
use crate::player::{Gait, Player};
use crate::util::{hash3, unit};
use crate::world::heightfield::{Heightfield, TerrainParams};
use crate::world::wind::WindParams;
use synth::{Footfall, Synth, footstep};

/// Mixing and the tuning behind it.
///
/// The three buses are a stated requirement: "separate SFX and music buses,
/// each independently mutable and volume-adjustable". Master sits over both,
/// because a player who wants the game quiet wants one control, not two.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioParams {
    pub master_volume: f32,
    pub master_muted: bool,
    pub sfx_volume: f32,
    pub sfx_muted: bool,
    /// Silent on an island by design. The bus exists for the lodge and menus,
    /// and so that the toggle is there from the start rather than retrofitted.
    pub music_volume: f32,
    pub music_muted: bool,

    /// Loudest the wind bed ever gets, in a full gale.
    ///
    /// **Deliberately quiet.** Andrew, 2026-12-03: "I'd hate to have it
    /// whistling past my ears the entire game. It could make it unplayable...
    /// maybe rustling of the leaves but muted." So this is a bed, not a
    /// feature — see `wind_masks_sound` for what the wind actually *does*.
    pub wind_volume: f32,
    /// Share of `wind_volume` that is there in still air.
    ///
    /// Non-zero so the island is never silent, and high so that the gap
    /// between calm and gale is small: the wind is a presence throughout
    /// rather than something that arrives and takes over.
    pub wind_floor: f32,
    /// Loudest the surf gets, standing at the waterline.
    pub surf_volume: f32,
    /// How far inland the surf is still audible, in metres.
    pub surf_distance: f32,
    /// How completely a gale muffles the world's sounds, 0 to 1.
    ///
    /// **This is what wind does to the player's hearing**, and it is the
    /// mirror of what it already does to the animals': the wind masks the
    /// player's footsteps so animals cannot hear them, so it must mask the
    /// animals' sounds so the player cannot either. Hearing *less* is the cost
    /// of high ground — not hearing wind.
    pub wind_masks_sound: f32,
    /// How much of that masking a predator's call shrugs off, 0 to 1.
    ///
    /// A low roar carries through wind where a rustle does not, which is both
    /// physically true and mechanically necessary: the call is the warning
    /// that makes evasion possible in a mode with no weapon, so a gale must
    /// not be able to delete it. At 1 a call ignores the wind entirely.
    pub call_carries: f32,
    /// Footfall loudness at a sprint. Scaled down for quieter gaits, and
    /// silent at a crouch — the same four tiers the *animals* hear, so what
    /// the player hears of themselves agrees with what they are giving away.
    pub footstep_volume: f32,
    /// Loudest a creature's footfall is, right beside the animal.
    ///
    /// Andrew asked for this directly: "if an animal was downwind of you and
    /// it was windy, I'd rather hear their muted footsteps rather than a wind
    /// whistling in my ear."
    pub creature_step_volume: f32,
    /// How far a creature's footfalls carry, in metres. Much shorter than a
    /// call: a footstep is a close-quarters cue, and hearing a ten-tonne
    /// animal walking means it is already near.
    pub creature_step_distance: f32,
    /// Loudest a creature call is, right on top of the animal.
    pub call_volume: f32,
    /// Average seconds between one predator's calls.
    pub call_interval: f32,
    /// How far a call carries, in metres. Deliberately further than any sense
    /// the *animal* has: the warning has to arrive before the animal does.
    pub call_distance: f32,
}

impl Default for AudioParams {
    fn default() -> Self {
        Self {
            master_volume: 0.8,
            master_muted: false,
            sfx_volume: 1.0,
            sfx_muted: false,
            music_volume: 0.6,
            music_muted: false,
            // A fifth of the mix at its loudest, and three quarters of that is
            // present even in still air — so the difference between a valley
            // and a summit is a slight thickening of a quiet bed, not a roar
            // arriving.
            wind_volume: 0.20,
            wind_floor: 0.75,
            surf_volume: 0.45,
            surf_distance: 220.0,
            // A gale takes most of the world's sound away, but not all: total
            // silence would be as disorienting as a roar, and it would hide
            // the one thing the player needs.
            wind_masks_sound: 0.8,
            call_carries: 0.6,
            footstep_volume: 0.35,
            creature_step_volume: 0.7,
            creature_step_distance: 55.0,
            call_volume: 0.9,
            // Often enough to be a usable warning, rarely enough that it is
            // not a siren. With up to five predators on a map the player hears
            // something every few seconds somewhere.
            call_interval: 11.0,
            // Further than the 300 m gunshot radius is too far; this is the
            // distance at which a call is just audible.
            call_distance: 260.0,
        }
    }
}

impl AudioParams {
    /// The SFX bus level, with both mutes applied.
    pub fn sfx(&self) -> f32 {
        if self.master_muted || self.sfx_muted {
            0.0
        } else {
            self.master_volume.clamp(0.0, 1.0) * self.sfx_volume.clamp(0.0, 1.0)
        }
    }

    /// What survives the wind, given how much of the masking this kind of
    /// sound shrugs off.
    ///
    /// `masking` is [`WindParams::noise_masking`] — the very same figure that
    /// decides whether the animals can hear the player. Using one number for
    /// both directions is the point: the player cannot be mistaken about how
    /// loud the world is relative to how loud they are, because it is the same
    /// quantity read twice.
    pub fn heard_through_wind(&self, masking: f32, carries: f32) -> f32 {
        let muffled = self.wind_masks_sound.clamp(0.0, 1.0)
            * masking.clamp(0.0, 1.0)
            * (1.0 - carries.clamp(0.0, 1.0));
        1.0 - muffled
    }

    /// The wind bed's own level, which barely moves.
    pub fn wind_bed(&self, masking: f32) -> f32 {
        let floor = self.wind_floor.clamp(0.0, 1.0);
        self.wind_volume.clamp(0.0, 1.0) * (floor + (1.0 - floor) * masking.clamp(0.0, 1.0))
    }

    /// The music bus level, with both mutes applied.
    pub fn music(&self) -> f32 {
        if self.master_muted || self.music_muted {
            0.0
        } else {
            self.master_volume.clamp(0.0, 1.0) * self.music_volume.clamp(0.0, 1.0)
        }
    }
}

/// The generated sounds, built once at startup.
#[derive(Resource)]
pub struct Sounds {
    wind: Handle<Synth>,
    surf: Handle<Synth>,
    /// Four timbres by four variations, so consecutive paces differ.
    steps: Vec<Handle<Synth>>,
    call: Handle<Synth>,
}

impl Sounds {
    const STEP_VARIANTS: usize = 4;

    fn step(&self, kind: Footfall, variant: usize) -> Handle<Synth> {
        let timbre = match kind {
            Footfall::Soft => 0,
            Footfall::Brush => 1,
            Footfall::Hard => 2,
            Footfall::Water => 3,
        };
        let index = timbre * Self::STEP_VARIANTS + variant % Self::STEP_VARIANTS;
        self.steps[index].clone()
    }
}

type SurfOnly = (With<SurfVoice>, Without<WindVoice>);

/// Marks the looping ambience so its volume can be driven every frame.
///
/// `PlaybackSettings` is documented as *not* applying to already-playing
/// audio, so a loop's level has to be set through its sink. These two markers
/// are how the sinks are found again.
#[derive(Component)]
struct WindVoice;

#[derive(Component)]
struct SurfVoice;

/// An animal's voice and feet: when it next calls, and which half-stride it
/// was on last frame.
///
/// Rolled per animal so a herd does not chorus or march in step.
#[derive(Component)]
pub struct CreatureVoice {
    call_in: f32,
    /// Half-strides completed, as a whole number. A footfall fires when this
    /// changes, which is twice a stride — because an animal has two feet, and
    /// the gait phase already advances with distance so the sound lands with
    /// the step at any speed.
    last_half_stride: i64,
}

/// Walking state, for timing footfalls to strides.
#[derive(Resource, Default)]
struct Strides {
    /// Fraction of a stride completed, which advances with distance rather
    /// than with time — so footfalls land with the pace instead of drifting
    /// against it, the same reason the creatures' gait phase does.
    phase: f32,
    paces: usize,
    last_at: Option<Vec3>,
}

pub struct GameAudioPlugin;

impl Plugin for GameAudioPlugin {
    fn build(&self, app: &mut App) {
        // An unattended run must not make noise. The same courtesy the window
        // already extends by not stealing focus: a screenshot script playing
        // dinosaur growls through the speakers while someone is working is the
        // same kind of rude.
        //
        // It mutes the master bus rather than skipping the plugin, which is a
        // deliberate difference. Skipping would mean `--shot` and
        // `--benchmark` never execute a line of audio code — so the generators
        // would go unexercised by every automated check, and the benchmark
        // would be measuring a game with a system missing. Muted, the whole
        // path runs: sounds are generated, sinks are spawned, levels are
        // computed, and the output is zero.
        let automated = crate::devtools::is_automated();
        if automated {
            info!("Audio: master muted, because this is an unattended run");
        }

        app.insert_resource(AudioParams {
            master_muted: automated,
            ..AudioParams::default()
        })
        .init_resource::<Strides>()
        .add_audio_source::<Synth>()
        .add_systems(Startup, generate_sounds)
        .add_systems(PostStartup, start_ambience.after(generate_sounds))
        .add_systems(
            Update,
            (
                follow_listener,
                mix_ambience,
                play_footsteps,
                voice_the_animals,
            ),
        );
    }
}

/// Build every sound. Takes a few milliseconds and happens once.
fn generate_sounds(mut commands: Commands, mut sounds: ResMut<Assets<Synth>>) {
    let started = std::time::Instant::now();

    let mut steps = Vec::new();
    for kind in [
        Footfall::Soft,
        Footfall::Brush,
        Footfall::Hard,
        Footfall::Water,
    ] {
        for variant in 0..Sounds::STEP_VARIANTS {
            steps.push(sounds.add(footstep(kind, variant as u32)));
        }
    }

    // Four seconds of wind and ten of surf: long enough that the loop is not
    // obvious, short enough to be a couple of hundred kilobytes.
    let wind = synth::wind_loop(4.0);
    let surf = synth::surf_loop(10.0);
    let call = synth::creature_call(68.0, 1.7);

    // Logged because audio is the one system here that cannot be checked from
    // a screenshot, and a buffer that came out the wrong length is the failure
    // most likely to be silent in both senses.
    info!(
        "Audio: generated in {:.1?} — {:.1} s of wind, {:.1} s of surf, a {:.1} s call, \
         {} footfalls",
        started.elapsed(),
        wind.seconds(),
        surf.seconds(),
        call.seconds(),
        steps.len(),
    );

    commands.insert_resource(Sounds {
        wind: sounds.add(wind),
        surf: sounds.add(surf),
        steps,
        call: sounds.add(call),
    });
}

/// Start the two loops, muted, and leave them running for the session.
///
/// Started once rather than spawned and despawned with the volume, because a
/// restarted loop clicks and restarts its swell. They play silently when there
/// is nothing to hear.
fn start_ambience(mut commands: Commands, sounds: Res<Sounds>) {
    commands.spawn((
        AudioPlayer(sounds.wind.clone()),
        PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)),
        WindVoice,
    ));
    commands.spawn((
        AudioPlayer(sounds.surf.clone()),
        PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)),
        SurfVoice,
    ));
}

/// Keep the spatial listener on the camera.
///
/// Spatial audio pans by the offset between a sound's transform and the
/// listener's, so without this every call would come from dead centre and the
/// warning would tell the player nothing about *where*.
type Earless = (With<Player>, Without<SpatialListener>);

fn follow_listener(mut commands: Commands, player: Option<Single<Entity, Earless>>) {
    if let Some(player) = player {
        // Ear spacing. Bevy pans left-right only, so this is the whole of the
        // stereo image.
        commands.entity(*player).insert(SpatialListener::new(0.25));
    }
}

/// Drive the ambience levels from the world the player is standing in.
///
/// The wind rises with the wind field and the surf with proximity to water,
/// which means the two most important facts about where the player is standing
/// — how far their scent carries, and whether they are on the exposed coast —
/// are both audible before they are read.
fn mix_ambience(
    audio: Res<AudioParams>,
    signals: Res<HunterSignals>,
    wind_params: Res<WindParams>,
    field: Res<Heightfield>,
    wind_voice: Option<Single<&mut AudioSink, With<WindVoice>>>,
    surf_voice: Option<Single<&mut AudioSink, SurfOnly>>,
) {
    let bus = audio.sfx();

    // The same figure the animals' hearing is computed from: 0 in still air,
    // 1 in a full gale.
    let masking = wind_params.noise_masking(signals.wind_speed);

    if let Some(voice) = wind_voice {
        let mut voice = voice.into_inner();
        // A quiet bed that barely moves. The first version ramped this from
        // silence to full and swept the playback rate up with it, which is
        // exactly how you synthesise whistling — Andrew: "I'd hate to have it
        // whistling past my ears the entire game. It could make it
        // unplayable." He is right, and the deeper point is that a loud wind
        // is the *opposite* of the mechanic: wind is supposed to take sound
        // away, and a wind that competes for the player's attention adds
        // sound instead.
        voice.set_volume(Volume::Linear(bus * audio.wind_bed(masking)));
        // Rate left alone. A rising pitch is the whistle.
        voice.set_speed(1.0);
    }

    if let Some(voice) = surf_voice {
        let mut voice = voice.into_inner();
        let coast = if signals.present {
            field.coast_distance_at(signals.eye.x, signals.eye.z)
        } else {
            f32::MAX
        };
        let nearness = (1.0 - coast / audio.surf_distance.max(1.0)).clamp(0.0, 1.0);
        // Masked like everything else in the world, and with no special
        // exemption: on an exposed headland the surf goes quiet too. It is a
        // place cue rather than a warning, so nothing breaks if the wind takes
        // it, and exempting it would make the coast louder in a gale than the
        // animals on it — which is the thing being fixed.
        let through = audio.heard_through_wind(masking, 0.0);
        voice.set_volume(Volume::Linear(bus * audio.surf_volume * nearness * through));
    }
}

/// Footfalls, timed to the player's pace and voiced by the ground.
///
/// Silent at a crouch, which is not a special case here but a consequence:
/// the volume follows the same gait tiers the animals hear, so the player
/// hears themselves exactly as loud as they are actually being. That agreement
/// is the point — a footstep sound that played while the hunter was
/// mechanically silent would teach the player the wrong rule.
#[expect(
    clippy::too_many_arguments,
    reason = "a footfall is a function of the pace, the ground underfoot and \n              the wind over it, and those live in four different resources"
)]
fn play_footsteps(
    mut commands: Commands,
    mut strides: ResMut<Strides>,
    audio: Res<AudioParams>,
    sounds: Res<Sounds>,
    field: Res<Heightfield>,
    terrain: Res<TerrainParams>,
    wind_params: Res<WindParams>,
    signals: Res<HunterSignals>,
    player: Option<Single<(&Transform, &Player)>>,
) {
    let Some(player) = player else {
        return;
    };
    let (transform, state) = *player;
    let at = transform.translation;

    let Some(previous) = strides.last_at.replace(at) else {
        return;
    };
    let travelled = (at.xz() - previous.xz()).length();

    // Not a timer: phase advances with distance, so footfalls land with the
    // pace at every speed rather than drifting against it.
    let gait = match state.gait {
        Gait::Crouching => 0.0,
        Gait::Walking => 0.45,
        Gait::Hurrying => 0.75,
        Gait::Running => 1.0,
    };
    if gait <= 0.0 || travelled <= 0.0 || !state.grounded || state.noclip {
        return;
    }

    let stride_length = 1.6;
    strides.phase += travelled / stride_length;
    if strides.phase < 1.0 {
        return;
    }
    strides.phase -= 1.0;
    strides.paces += 1;

    let surface = field.surface_at_world(at.x, at.z, &terrain);
    let kind = Footfall::for_surface(surface);
    // Spawned even at zero volume, deliberately. Short-circuiting on a muted
    // bus would mean the unattended runs — which mute the master — never
    // execute this spawn at all, so `--shot` would stop being a check that
    // one-shot playback works. A handful of silent, despawning sources costs
    // nothing next to having two different code paths.
    //
    // Masked by the wind using the same figure the animals' hearing uses, so
    // in a gale the player hears their own feet about as well as the animals
    // do — which is to say barely. That agreement is deliberate: the one thing
    // worse than no feedback is feedback that contradicts the rule.
    let masking = wind_params.noise_masking(signals.wind_speed);
    let level = audio.sfx() * audio.footstep_volume * gait * audio.heard_through_wind(masking, 0.0);

    commands.spawn((
        AudioPlayer(sounds.step(kind, strides.paces)),
        PlaybackSettings::DESPAWN.with_volume(Volume::Linear(level)),
    ));
}

/// The animals' feet and voices.
///
/// Both are spatial one-shots fired from where the animal was at the moment it
/// made the sound, rather than sounds that follow it about — which is also more
/// useful to the player, since what they want is a bearing to a place.
///
/// Footfalls are the close cue and calls are the distant warning, and the wind
/// treats them differently: a rustle is muffled, a roar carries.
#[expect(
    clippy::too_many_arguments,
    reason = "same again, for the animals: their gait, the ground they are on, \n              the wind between them and the hunter, and how far away that is"
)]
fn voice_the_animals(
    mut commands: Commands,
    time: Res<Time>,
    audio: Res<AudioParams>,
    sounds: Res<Sounds>,
    params: Res<CreatureParams>,
    signals: Res<HunterSignals>,
    wind_params: Res<WindParams>,
    field: Res<Heightfield>,
    terrain: Res<TerrainParams>,
    mut animals: Query<(Entity, &Transform, &Creature, Option<&mut CreatureVoice>)>,
) {
    let dt = time.delta_secs();
    let bus = audio.sfx();
    let masking = wind_params.noise_masking(signals.wind_speed);
    let dangerous = params.temperament == Temperament::Dangerous;

    for (entity, transform, creature, voice) in &mut animals {
        let Some(mut voice) = voice else {
            // First sight of this animal: roll its first call so the herd does
            // not chorus on the frame it spawned.
            let offset = unit(hash3(entity.index().index(), 0xCA11_0001, 7)) * audio.call_interval;
            commands.entity(entity).insert(CreatureVoice {
                call_in: offset,
                last_half_stride: (creature.phase * 2.0) as i64,
            });
            continue;
        };

        let at = transform.translation;
        let distance = if signals.present {
            at.distance(signals.eye)
        } else {
            f32::MAX
        };

        // --- Feet ---
        //
        // Andrew, 2026-12-03: "if an animal was downwind of you and it was
        // windy, I'd rather hear their muted footsteps rather than a wind
        // whistling in my ear." So this is the sound the wind is making room
        // for, and it is a close-quarters cue: hearing a ten-tonne animal
        // walking means it is already near.
        let half_stride = (creature.phase * 2.0) as i64;
        if half_stride != voice.last_half_stride {
            voice.last_half_stride = half_stride;

            if distance <= audio.creature_step_distance {
                // Inverse-square-ish falloff, computed here rather than left to
                // the spatial sink, so it is tunable and so the panel can
                // report the same number the mixer used.
                let near = (1.0 - distance / audio.creature_step_distance.max(1.0)).clamp(0.0, 1.0);
                let surface = field.surface_at_world(at.x, at.z, &terrain);
                let level = bus
                    * audio.creature_step_volume
                    * near
                    * near
                    * audio.heard_through_wind(masking, 0.0);

                commands.spawn((
                    AudioPlayer(sounds.step(
                        Footfall::for_surface(surface),
                        half_stride.unsigned_abs() as usize,
                    )),
                    PlaybackSettings::DESPAWN
                        .with_volume(Volume::Linear(level))
                        .with_spatial(true),
                    Transform::from_translation(at),
                ));
            }
        }

        // --- Voice ---
        voice.call_in -= dt;
        if voice.call_in > 0.0 {
            continue;
        }
        // Spread by ±40%, so a predator's calls are not metronomic.
        let spread = 0.6 + unit(hash3(entity.index().index(), half_stride as u32, 0x11)) * 0.8;
        voice.call_in = audio.call_interval * spread;

        // Only the dangerous call. Andrew's rule is about warning the player
        // off a predator; prey bleating is atmosphere for a later pass.
        if !dangerous || distance > audio.call_distance {
            continue;
        }

        // A roar carries through wind where a rustle does not, so a call keeps
        // most of its level in a gale. That is not a flourish: the call is the
        // warning that makes evasion possible in a mode with no weapon, and a
        // gale must not be able to delete it.
        let near = (1.0 - distance / audio.call_distance.max(1.0)).clamp(0.0, 1.0);
        let level =
            bus * audio.call_volume * near * audio.heard_through_wind(masking, audio.call_carries);

        commands.spawn((
            AudioPlayer(sounds.call.clone()),
            PlaybackSettings::DESPAWN
                .with_volume(Volume::Linear(level))
                .with_spatial(true),
            Transform::from_translation(at),
        ));
    }
}

/// How many animals are currently within earshot, for the dev panel.
pub fn audible_predators(
    audio: &AudioParams,
    signals: &HunterSignals,
    positions: impl Iterator<Item = Vec3>,
) -> usize {
    if !signals.present {
        return 0;
    }
    positions
        .filter(|at| at.distance(signals.eye) <= audio.call_distance)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both mutes have to work, and either one has to be able to silence its
    /// bus on its own. A mute that only lowers the volume is the kind of thing
    /// that ships.
    #[test]
    fn either_mute_silences_its_bus() {
        let loud = AudioParams::default();
        assert!(loud.sfx() > 0.0 && loud.music() > 0.0);

        let sfx_off = AudioParams {
            sfx_muted: true,
            ..AudioParams::default()
        };
        assert_eq!(sfx_off.sfx(), 0.0, "muting SFX must silence SFX");
        assert!(sfx_off.music() > 0.0, "and must not touch music");

        let music_off = AudioParams {
            music_muted: true,
            ..AudioParams::default()
        };
        assert_eq!(music_off.music(), 0.0);
        assert!(music_off.sfx() > 0.0);

        let all_off = AudioParams {
            master_muted: true,
            ..AudioParams::default()
        };
        assert_eq!(all_off.sfx(), 0.0, "master mute silences everything");
        assert_eq!(all_off.music(), 0.0);
    }

    /// Master multiplies rather than replaces, and nothing escapes the 0..1
    /// range however the sliders are dragged — a bus over 1.0 is distortion.
    #[test]
    fn the_master_bus_scales_the_others_and_cannot_overdrive() {
        let half = AudioParams {
            master_volume: 0.5,
            sfx_volume: 0.5,
            ..AudioParams::default()
        };
        assert!((half.sfx() - 0.25).abs() < 1e-6);

        let silly = AudioParams {
            master_volume: 10.0,
            sfx_volume: 10.0,
            music_volume: 10.0,
            ..AudioParams::default()
        };
        assert!(silly.sfx() <= 1.0, "sfx overdrove to {}", silly.sfx());
        assert!(silly.music() <= 1.0);

        let negative = AudioParams {
            master_volume: -3.0,
            ..AudioParams::default()
        };
        assert_eq!(negative.sfx(), 0.0);
    }

    /// **Wind takes sound away; it does not add it.** Andrew, 2026-12-03:
    /// "I'd hate to have it whistling past my ears the entire game. It could
    /// make it unplayable... if an animal was downwind of you and it was
    /// windy, I'd rather hear their muted footsteps rather than a wind
    /// whistling in my ear."
    ///
    /// So the gale case has to be *quieter overall* than the still case, and
    /// the wind bed has to stay a bed. The first version ramped the wind from
    /// silence to full and swept its pitch up with it, which is a recipe for
    /// whistling and is also backwards: wind is supposed to remove sound, and
    /// a loud wind adds it.
    #[test]
    fn a_gale_makes_the_world_quieter_not_louder() {
        let audio = AudioParams::default();

        let still_bed = audio.wind_bed(0.0);
        let gale_bed = audio.wind_bed(1.0);
        assert!(
            still_bed > 0.0,
            "the island should never be perfectly silent",
        );
        assert!(
            gale_bed <= audio.wind_volume + 1e-6,
            "the bed must stay a bed, got {gale_bed}",
        );
        assert!(
            gale_bed / still_bed < 1.5,
            "a gale should thicken the bed, not take over: {still_bed} to {gale_bed}",
        );

        // A footfall in a gale is much quieter than the same footfall in still
        // air — that is the muffling doing its job.
        let still_step = audio.heard_through_wind(0.0, 0.0);
        let gale_step = audio.heard_through_wind(1.0, 0.0);
        assert!((still_step - 1.0).abs() < 1e-6, "still air muffles nothing");
        assert!(
            gale_step < 0.35,
            "a gale should muffle a footfall hard, left {gale_step}",
        );

        // And the whole mix is quieter in a gale than in calm: bed plus a
        // muffled footstep against bed plus a full one.
        let calm_total = still_bed + audio.footstep_volume * still_step;
        let gale_total = gale_bed + audio.footstep_volume * gale_step;
        assert!(
            gale_total < calm_total,
            "a gale must be quieter overall: {calm_total} calm vs {gale_total} gale",
        );
    }

    /// A gale may muffle a predator's call but must never delete it. The call
    /// is the warning that makes evasion possible in a mode with no weapon, so
    /// losing it exactly when the player is most exposed — on high ground,
    /// where the wind is — would be the worst possible failure.
    #[test]
    fn a_roar_carries_through_a_gale() {
        let audio = AudioParams::default();

        let call = audio.heard_through_wind(1.0, audio.call_carries);
        let footfall = audio.heard_through_wind(1.0, 0.0);

        assert!(
            call > footfall * 1.5,
            "a roar should cut through where a rustle cannot: {call} vs {footfall}",
        );
        assert!(
            call > 0.4,
            "a call must stay clearly audible in a gale, left {call}",
        );
        assert!(call <= 1.0, "and must not get louder: {call}");
    }

    /// The call radius has to be longer than the animal's own senses, or the
    /// warning arrives after the animal does — which is the whole point of
    /// predators calling in a mode with no weapon.
    #[test]
    fn a_call_carries_further_than_the_animal_can_perceive() {
        let audio = AudioParams::default();
        let senses = crate::perception::SpeciesSenses::default();
        let wind = WindParams::default();

        assert!(
            audio.call_distance > senses.sight_range,
            "a call must outrange sight: {} vs {}",
            audio.call_distance,
            senses.sight_range,
        );
        assert!(
            audio.call_distance > wind.scent_range_gale,
            "and outrange scent in a gale: {} vs {}",
            audio.call_distance,
            wind.scent_range_gale,
        );
    }
}
