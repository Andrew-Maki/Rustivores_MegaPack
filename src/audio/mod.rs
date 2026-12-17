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
//! bus is silent on an island; the lodge is where it plays, its own score
//! ([`score`], 2026-12-17), coming up as the hub opens and gone before a hunt
//! begins.
//!
//! Everything is synthesised at startup — see [`synth`]. No audio files, so
//! nothing to credit and nothing to download.

pub mod score;
pub mod synth;

use bevy::audio::{AddAudioSource, AudioSink, AudioSinkPlayback, SpatialListener, Volume};
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::creatures::behaviour::Temperament;
use crate::creatures::{Creature, Species};
use crate::perception::HunterSignals;
use crate::player::{Gait, Player};
use crate::util::{hash3, unit};
use crate::weapons::{Armoury, Hunt, Weapon, WeaponParams};
use crate::world::heightfield::{Heightfield, TerrainParams};
use crate::world::wind::WindParams;
use synth::{Footfall, Mechanism, Synth, footstep};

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
    /// Silent on an island by design. The bus is for the lodge's score
    /// ([`score`]), which plays while the hub is open and nowhere else.
    pub music_volume: f32,
    pub music_muted: bool,
    /// Seconds the lodge's music takes to come up when the hub opens.
    pub music_fade_in: f32,
    /// Seconds it takes to go when the hub closes for a hunt. It is gone
    /// before the island's first sound matters.
    pub music_fade_out: f32,

    /// Loudest the surf gets, standing at the waterline.
    pub surf_volume: f32,
    /// How far inland the surf is still audible, in metres.
    pub surf_distance: f32,
    /// How completely a gale muffles the world's sounds, 0 to 1.
    ///
    /// **This is the whole of what wind does to audio, and the wind makes no
    /// sound of its own at all.** Andrew, 2026-12-03: "I don't think I want to
    /// hear any wind noise. The wind would affect how the hunter hears the
    /// animals in the brush walking and vice versa, but wind noise... not so
    /// much."
    ///
    /// So there is no wind loop, no bed, no rustle — the wind is purely an
    /// attenuation on everything else. It is the mirror of what it already
    /// does to the animals: the wind masks the player's footsteps so animals
    /// cannot hear them, so it masks the animals' sounds so the player cannot
    /// either. Hearing *less* is the cost of high ground.
    ///
    /// Two versions of this were wrong before arriving here. The first had the
    /// wind rise to a roar and sweep its pitch up, which is how whistling is
    /// synthesised. The second kept a quiet bed. Both were adding sound in
    /// order to express a rule about removing it.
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
    /// The player's rifle.
    pub gunshot_volume: f32,
    /// A round going into an animal, heard from right beside it. Andrew's
    /// pick, 2026-12-11: the thump that comes back from a hit and never from
    /// a miss. It says *hit*, not where or how badly — the blood says that.
    pub hit_volume: f32,
    /// How far off a hit is still heard, in metres. Past the rifle's 400 m
    /// range, so every hit the gun can make can be heard.
    pub hit_distance: f32,
    /// Metres a second. Why the thump comes late: at 200 m it is back over
    /// half a second after the round arrived. And why an animal answers a
    /// shot late: the gunfire rule acts when the report reaches it
    /// ([`crate::creatures::behaviour::hear_gunfire`]), so this one number
    /// times both.
    pub speed_of_sound: f32,
    /// The gun's action through a reload, in the hunter's hands. The animals
    /// do not hear it — it is the hunter's cue, not a noise rule.
    pub reload_volume: f32,
    /// The bow's string as an arrow leaves it. In the hunter's hands, like
    /// the reload, and like it **heard by nothing else**: the bow is silent
    /// to the island. Quiet next to the gun on purpose.
    pub bow_volume: f32,
    /// Loudest a pterosaur's or a bird's call is, right under it
    /// (2026-12-17). How far each kind carries is its own
    /// ([`crate::creatures::flyers::FlyerSpecies::call_distance`]). Muffled
    /// by the wind in full: a bird's call is a sign, not the warning a
    /// predator's roar is.
    pub flyer_call_volume: f32,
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
            music_fade_in: 2.5,
            music_fade_out: 1.5,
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
            gunshot_volume: 0.8,
            hit_volume: 0.75,
            hit_distance: 450.0,
            speed_of_sound: 343.0,
            reload_volume: 0.5,
            bow_volume: 0.35,
            flyer_call_volume: 0.45,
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

    /// The music bus level, with both mutes applied.
    pub fn music(&self) -> f32 {
        if self.master_muted || self.music_muted {
            0.0
        } else {
            self.master_volume.clamp(0.0, 1.0) * self.music_volume.clamp(0.0, 1.0)
        }
    }

    /// How loud a hit `distance` off is, before the bus and the wind: full
    /// beside it, falling to nothing at [`Self::hit_distance`].
    pub fn hit_level(&self, distance: f32) -> f32 {
        let near = (1.0 - distance / self.hit_distance.max(1.0)).clamp(0.0, 1.0);
        self.hit_volume.clamp(0.0, 1.0) * near
    }

    /// Seconds between a round arriving `distance` off and the hunter hearing
    /// it land.
    pub fn heard_after(&self, distance: f32) -> f32 {
        distance.max(0.0) / self.speed_of_sound.max(1.0)
    }
}

/// When, through a reload, each part of the action sounds — as a share of
/// the reload's length, so a slider that changes the reload time moves the
/// sounds with it. In step with the gun lowered for a reload on screen.
pub fn reload_cues(weapon: Weapon) -> &'static [(f32, Mechanism)] {
    match weapon {
        // The MP5 too: its magazine out and in, and the cocking handle
        // slapped home.
        Weapon::SemiAuto | Weapon::HeavySemiAuto | Weapon::Mp5 => &[
            (0.10, Mechanism::MagOut),
            (0.55, Mechanism::MagIn),
            (0.85, Mechanism::Bolt),
        ],
        // Break-actions, all three: open, a cartridge or a dart into each
        // barrel, and shut.
        Weapon::DoubleRifle | Weapon::Tranquiliser | Weapon::Nitro => &[
            (0.08, Mechanism::Open),
            (0.45, Mechanism::Shell),
            (0.62, Mechanism::Shell),
            (0.88, Mechanism::Close),
        ],
        // One arrow onto the string, and that is all: the bow's 0.3 s.
        Weapon::Bow => &[(0.6, Mechanism::Nock)],
        // Four cartridges into the tube through the loading gate, then the
        // lever worked to chamber the first.
        Weapon::LeverAction => &[
            (0.10, Mechanism::Shell),
            (0.30, Mechanism::Shell),
            (0.50, Mechanism::Shell),
            (0.70, Mechanism::Shell),
            (0.88, Mechanism::Bolt),
        ],
        // The string spanned back to the latch, and a bolt laid on the rail.
        Weapon::Crossbow => &[(0.15, Mechanism::Span), (0.85, Mechanism::Nock)],
        // Five shells into the tube, and the pump racked.
        Weapon::Shotgun => &[
            (0.08, Mechanism::Shell),
            (0.24, Mechanism::Shell),
            (0.40, Mechanism::Shell),
            (0.56, Mechanism::Shell),
            (0.72, Mechanism::Shell),
            (0.90, Mechanism::Pump),
        ],
    }
}

/// The cues a reload passes going from `before` to `after` of the way
/// through it — each exactly once however the frames fall.
pub fn cues_between(
    cues: &'static [(f32, Mechanism)],
    before: f32,
    after: f32,
) -> impl Iterator<Item = Mechanism> {
    cues.iter()
        .filter(move |(at, _)| *at > before && *at <= after)
        .map(|(_, kind)| *kind)
}

/// What the hunter has heard of their own shooting — for the self-tests,
/// which run muted and so cannot listen.
#[derive(Resource, Default, Debug)]
pub struct Heard {
    /// Hits that will sound or have sounded.
    pub hits: u32,
    /// Parts of reloads played.
    pub reload_cues: u32,
}

/// A sound that has not reached the hunter yet. Becomes an `AudioPlayer` on
/// the same entity when it does, and despawns when it has played.
#[derive(Component)]
struct OnItsWay {
    left: f32,
    sound: Handle<Synth>,
    level: f32,
}

/// Where the reload sounds have got to.
#[derive(Default)]
struct ReloadEar {
    weapon: Option<Weapon>,
    /// How far through the reload the last frame was, or `None` if there
    /// was none.
    through: Option<f32>,
}

/// The generated sounds, built once at startup.
#[derive(Resource)]
pub struct Sounds {
    surf: Handle<Synth>,
    /// Four timbres by four variations, so consecutive paces differ.
    steps: Vec<Handle<Synth>>,
    call: Handle<Synth>,
    gunshot: Handle<Synth>,
    /// The big-bore boom: the heavy semi-auto, the .600 Nitro, the shotgun.
    heavy_gunshot: Handle<Synth>,
    hit: Handle<Synth>,
    bow: Handle<Synth>,
    crossbow: Handle<Synth>,
    /// The scent mask's hiss.
    spray: Handle<Synth>,
    /// The MP5's five-round burst.
    burst: Handle<Synth>,
    /// One per [`Mechanism`], in [`Mechanism::ALL`] order.
    mechanisms: Vec<Handle<Synth>>,
    /// One per kind of flyer's call, in
    /// [`crate::creatures::flyers::Call::ALL`] order.
    flyer_calls: Vec<Handle<Synth>>,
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

/// Marks the surf loop so its volume can be driven every frame.
///
/// `PlaybackSettings` is documented as *not* applying to already-playing
/// audio, so a loop's level has to be set through its sink, and this marker is
/// how the sink is found again.
///
/// The surf is **the only looping ambience there is.** There was a wind loop
/// too; it is gone — see the note on `wind_masks_sound`.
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
        .init_resource::<Heard>()
        .init_resource::<Music>()
        .add_audio_source::<Synth>()
        .add_systems(Startup, (generate_sounds, start_composing))
        .add_systems(PostStartup, start_ambience.after(generate_sounds))
        .add_systems(Update, play_lodge_music)
        .add_systems(
            Update,
            (
                follow_listener,
                mix_ambience,
                play_footsteps,
                voice_the_animals,
                voice_the_flyers,
                play_gunshots,
                play_bow,
                play_sprays,
                (hear_hits, arrive).chain(),
                play_reloads.after(crate::weapons::Shooting),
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

    // Ten seconds of surf: long enough that the loop is not obvious, short
    // enough to be a couple of hundred kilobytes.
    let surf = synth::surf_loop(10.0);
    let call = synth::creature_call(68.0, 1.7);

    // Logged because audio is the one system here that cannot be checked from
    // a screenshot, and a buffer that came out the wrong length is the failure
    // most likely to be silent in both senses.
    info!(
        "Audio: generated in {:.1?} — {:.1} s of surf, a {:.1} s call, {} footfalls. \
         No wind: the wind only muffles.",
        started.elapsed(),
        surf.seconds(),
        call.seconds(),
        steps.len(),
    );

    commands.insert_resource(Sounds {
        surf: sounds.add(surf),
        steps,
        call: sounds.add(call),
        gunshot: sounds.add(synth::gunshot()),
        heavy_gunshot: sounds.add(synth::heavy_report()),
        hit: sounds.add(synth::hit_thump()),
        bow: sounds.add(synth::bow_release()),
        crossbow: sounds.add(synth::crossbow_release()),
        spray: sounds.add(synth::spray()),
        burst: {
            let mp5 = WeaponParams::default();
            sounds.add(synth::burst(mp5.mp5_burst as usize, mp5.mp5_burst_gap))
        },
        mechanisms: Mechanism::ALL
            .iter()
            .map(|&kind| sounds.add(synth::mechanism(kind)))
            .collect(),
        flyer_calls: crate::creatures::flyers::Call::ALL
            .iter()
            .map(|&call| sounds.add(synth::flyer_call(call)))
            .collect(),
    });
}

/// A round going into an animal, heard where it went in — once the sound has
/// had time to come back. Masked by the wind like every other sound in the
/// world. Rifle rounds only: a dart that lands makes no sound worth hearing,
/// and the animal bolting is the news.
fn hear_hits(
    mut commands: Commands,
    audio: Res<AudioParams>,
    sounds: Res<Sounds>,
    signals: Res<HunterSignals>,
    wind_params: Res<WindParams>,
    mut heard: ResMut<Heard>,
    mut struck: MessageReader<crate::impact::Struck>,
) {
    let masking = wind_params.noise_masking(signals.wind_speed);
    for hit in struck.read() {
        let distance = hit.at.distance(hit.from);
        if distance > audio.hit_distance {
            continue;
        }
        heard.hits += 1;
        commands.spawn((
            Transform::from_translation(hit.at),
            OnItsWay {
                left: audio.heard_after(distance),
                sound: sounds.hit.clone(),
                level: audio.hit_level(distance) * audio.heard_through_wind(masking, 0.0),
            },
        ));
    }
}

/// Sounds on their way arrive and play. The bus is read on arrival, so a mute
/// in between is honoured.
fn arrive(
    mut commands: Commands,
    time: Res<Time>,
    audio: Res<AudioParams>,
    mut coming: Query<(Entity, &mut OnItsWay)>,
) {
    for (entity, mut sound) in &mut coming {
        sound.left -= time.delta_secs();
        if sound.left > 0.0 {
            continue;
        }
        commands.entity(entity).remove::<OnItsWay>().insert((
            AudioPlayer(sound.sound.clone()),
            PlaybackSettings::DESPAWN
                .with_volume(Volume::Linear(audio.sfx() * sound.level))
                .with_spatial(true),
        ));
    }
}

/// The gun's action through a reload: each part as the reload passes it, so
/// the hunter hears how far along it is without looking at the HUD. Not
/// spatial and not muffled — it is in their hands.
#[expect(
    clippy::too_many_arguments,
    reason = "the reload's sounds read the gun, how far through its reload it \
              is, and the mix, and keep a count for the self-tests"
)]
fn play_reloads(
    mut commands: Commands,
    audio: Res<AudioParams>,
    sounds: Res<Sounds>,
    hunt: Res<Hunt>,
    params: Res<WeaponParams>,
    armoury: Res<Armoury>,
    mut heard: ResMut<Heard>,
    mut ear: Local<ReloadEar>,
) {
    let weapon = hunt.weapon();
    // A different gun is a refilled magazine, not a finished reload.
    if ear.weapon != Some(weapon) {
        *ear = ReloadEar {
            weapon: Some(weapon),
            through: None,
        };
    }
    let seconds = params.gun(weapon).reload_seconds.max(0.01);
    let now = if armoury.reloading_for > 0.0 {
        Some((1.0 - armoury.reloading_for / seconds).clamp(0.0, 1.0))
    } else {
        None
    };
    let (before, after) = match (ear.through, now) {
        (None, None) => return,
        // Started this frame.
        (None, Some(now)) => (-1.0, now),
        (Some(was), Some(now)) => (was, now),
        // Finished this frame: whatever was left plays.
        (Some(was), None) => (was, 1.0),
    };
    ear.through = now;
    for kind in cues_between(reload_cues(weapon), before, after) {
        heard.reload_cues += 1;
        commands.spawn((
            AudioPlayer(sounds.mechanisms[kind.index()].clone()),
            PlaybackSettings::DESPAWN
                .with_volume(Volume::Linear(audio.sfx() * audio.reload_volume)),
        ));
    }
}

/// The player's own gun. Not spatial — it is in their hands — and not
/// muffled by the wind: nothing on the island is louder, which is the rule.
/// A gun heard further off sounds it: past [`HEAVY_REPORT`] the report is
/// the big-bore boom, and every report is louder with its reach, up to the
/// bus's ceiling.
fn play_gunshots(
    mut commands: Commands,
    audio: Res<AudioParams>,
    sounds: Res<Sounds>,
    hunt: Res<Hunt>,
    mut shots: MessageReader<crate::weapons::Gunshot>,
) {
    for shot in shots.read() {
        let sound = if hunt.weapon() == Weapon::Mp5 {
            sounds.burst.clone()
        } else if shot.loudness >= HEAVY_REPORT {
            sounds.heavy_gunshot.clone()
        } else {
            sounds.gunshot.clone()
        };
        commands.spawn((
            AudioPlayer(sound),
            PlaybackSettings::DESPAWN.with_volume(Volume::Linear(
                audio.sfx() * report_level(audio.gunshot_volume, shot.loudness),
            )),
        ));
    }
}

/// The scent mask's hiss: in the hunter's hands, so not spatial, and heard
/// by nothing on the island — no creature reads [`crate::gear::Sprayed`].
fn play_sprays(
    mut commands: Commands,
    audio: Res<AudioParams>,
    sounds: Res<Sounds>,
    mut sprayed: MessageReader<crate::gear::Sprayed>,
) {
    for _ in sprayed.read() {
        commands.spawn((
            AudioPlayer(sounds.spray.clone()),
            PlaybackSettings::DESPAWN
                .with_volume(Volume::Linear(audio.sfx() * audio.reload_volume)),
        ));
    }
}

/// From this [`crate::weapons::Gunshot::loudness`] up, a report is the
/// big-bore boom rather than the rifle's crack.
pub const HEAVY_REPORT: f32 = 1.15;

/// How loud a report is in the hunter's ears, before the bus: the gunshot
/// level at a rifle's reach, rising with the square root of how much
/// further a gun is heard, and never past full.
pub fn report_level(gunshot_volume: f32, loudness: f32) -> f32 {
    (gunshot_volume.clamp(0.0, 1.0) * loudness.max(0.0).sqrt()).min(1.0)
}

/// The bow's string as an arrow goes — or the crossbow's, as a bolt does: in
/// the hunter's hands, so not spatial, and quiet. Read off
/// [`crate::weapons::Loosed`], which nothing on the island listens to — this
/// is the only thing that hears either.
fn play_bow(
    mut commands: Commands,
    audio: Res<AudioParams>,
    sounds: Res<Sounds>,
    hunt: Res<Hunt>,
    mut loosed: MessageReader<crate::weapons::Loosed>,
) {
    let sound = if hunt.weapon() == Weapon::Crossbow {
        &sounds.crossbow
    } else {
        &sounds.bow
    };
    for _ in loosed.read() {
        commands.spawn((
            AudioPlayer(sound.clone()),
            PlaybackSettings::DESPAWN.with_volume(Volume::Linear(audio.sfx() * audio.bow_volume)),
        ));
    }
}

/// Start the surf loop, silent, and leave it running for the session.
///
/// Started once rather than spawned and despawned with the volume, because a
/// restarted loop clicks and restarts its wave cycle. It plays silently when
/// the player is inland.
fn start_ambience(mut commands: Commands, sounds: Res<Sounds>) {
    commands.spawn((
        AudioPlayer(sounds.surf.clone()),
        PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)),
        SurfVoice,
    ));
}

/// The lodge's score being made, on a thread of its own: half a second of
/// work at startup that the first frame should not wait for.
#[derive(Resource)]
struct Composing(std::sync::Mutex<Option<std::thread::JoinHandle<(Synth, score::Mixed)>>>);

/// The lodge's music: the score once it is made, and how far up it is.
#[derive(Resource, Default)]
struct Music {
    score: Option<Handle<Synth>>,
    /// 0 silent to 1 full, eased in as the hub opens and out as it closes.
    fade: f32,
}

/// Marks the lodge music's voice, to find its sink again.
#[derive(Component)]
struct MusicVoice;

fn start_composing(mut commands: Commands) {
    match std::thread::Builder::new()
        .name("lodge score".into())
        .spawn(score::lodge_score)
    {
        Ok(handle) => commands.insert_resource(Composing(std::sync::Mutex::new(Some(handle)))),
        Err(err) => {
            warn!("Audio: could not start composing the lodge score ({err}); the lodge is silent")
        }
    }
}

/// The lodge's music: up while the hub is open, down and gone when it
/// closes for a hunt, and started from the top each time it opens. Never on
/// a hunt (DESIGN.md, "No music in play"). On the music bus, so the
/// settings page's music slider and mute are what turn it down.
#[expect(
    clippy::too_many_arguments,
    reason = "the music collects its score from the thread making it, reads \
              the hub and the mix, and drives its one voice"
)]
fn play_lodge_music(
    mut commands: Commands,
    time: Res<Time>,
    audio: Res<AudioParams>,
    hub: Option<Res<crate::hub::Hub>>,
    composing: Option<Res<Composing>>,
    mut synths: ResMut<Assets<Synth>>,
    mut music: ResMut<Music>,
    mut voice: Query<(Entity, Option<&mut AudioSink>), With<MusicVoice>>,
) {
    if let Some(composing) = composing {
        let mut slot = composing
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if slot.as_ref().is_some_and(|it| it.is_finished()) {
            match slot.take().map(|it| it.join()) {
                Some(Ok((made, mixed))) => {
                    info!(
                        "Audio: the lodge score, {} bars at {} bpm ({:.1} s round), {} notes from {} \
                         sounds, made on a thread of its own",
                        score::BARS,
                        score::BPM,
                        made.seconds(),
                        mixed.notes,
                        mixed.sounds,
                    );
                    music.score = Some(synths.add(made));
                }
                _ => warn!("Audio: composing the lodge score failed; the lodge is silent"),
            }
            commands.remove_resource::<Composing>();
        }
    }

    let in_the_lodge = hub.is_some_and(|hub| hub.enabled && hub.open);
    let dt = time.delta_secs();
    music.fade = if in_the_lodge {
        (music.fade + dt / audio.music_fade_in.max(0.05)).min(1.0)
    } else {
        (music.fade - dt / audio.music_fade_out.max(0.05)).max(0.0)
    };
    // Squared, so the fade sounds even to the ear rather than all at the
    // quiet end.
    let level = audio.music() * music.fade * music.fade;
    match voice.iter_mut().next() {
        Some((entity, sink)) => {
            if let Some(mut sink) = sink {
                sink.set_volume(Volume::Linear(level));
            }
            if !in_the_lodge && music.fade <= 0.0 {
                info!("Audio: the lodge music has faded out for the hunt");
                commands.entity(entity).despawn();
            }
        }
        None => {
            if in_the_lodge && let Some(score) = music.score.clone() {
                info!("Audio: the lodge music starts, from the top");
                music.fade = 0.0;
                commands.spawn((
                    AudioPlayer(score),
                    PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)),
                    MusicVoice,
                ));
            }
        }
    }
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

/// Drive the surf's level from how near the water the player is.
///
/// **There is no wind voice to drive.** The wind's entire contribution to the
/// audio is taking other sounds away, which happens wherever those sounds are
/// played — see `AudioParams::wind_masks_sound`.
fn mix_ambience(
    audio: Res<AudioParams>,
    signals: Res<HunterSignals>,
    wind_params: Res<WindParams>,
    field: Res<Heightfield>,
    surf_voice: Option<Single<&mut AudioSink, With<SurfVoice>>>,
) {
    let bus = audio.sfx();

    // The same figure the animals' hearing is computed from: 0 in still air,
    // 1 in a full gale.
    let masking = wind_params.noise_masking(signals.wind_speed);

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
    perks: Res<crate::perks::ActivePerks>,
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
    // The "quieter footsteps" perk, too: the hunter hears their feet as much
    // quieter as the animals do.
    let masking = wind_params.noise_masking(signals.wind_speed);
    let level = audio.sfx()
        * audio.footstep_volume
        * gait
        * perks.footsteps
        * audio.heard_through_wind(masking, 0.0);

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
    signals: Res<HunterSignals>,
    wind_params: Res<WindParams>,
    field: Res<Heightfield>,
    terrain: Res<TerrainParams>,
    mut animals: Query<(
        Entity,
        &Transform,
        &Creature,
        &Species,
        Option<&mut CreatureVoice>,
    )>,
) {
    let dt = time.delta_secs();
    let bus = audio.sfx();
    let masking = wind_params.noise_masking(signals.wind_speed);

    for (entity, transform, creature, species, voice) in &mut animals {
        let Some(mut voice) = voice else {
            // First sight of this animal: roll its first call so the herd does
            // not chorus on the frame it spawned. `try_insert`, because an
            // island rebuild can despawn this animal in the same frame — the
            // herd respawned for a new roll and then swept with the old world
            // — and an insert on it would panic `--regen-test`.
            let offset = unit(hash3(entity.index().index(), 0xCA11_0001, 7)) * audio.call_interval;
            commands.entity(entity).try_insert(CreatureVoice {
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
        // Per animal: only the carnivores call. A grazing Stegosaurus is not
        // what the warning is for.
        if species.temperament != Temperament::Dangerous || distance > audio.call_distance {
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

/// A flock's call, where the caller was, if the hunter is in earshot of it:
/// ravens croaking over a kill, an eagle high over the peaks. Muffled by the
/// wind in full — `call_carries` is for the predators' roars, which are the
/// warning evasion depends on; a bird's call is a sign, not an alarm.
fn voice_the_flyers(
    mut commands: Commands,
    audio: Res<AudioParams>,
    sounds: Res<Sounds>,
    signals: Res<HunterSignals>,
    wind_params: Res<WindParams>,
    mut calls: MessageReader<crate::creatures::flyers::FlyerCalled>,
) {
    let masking = wind_params.noise_masking(signals.wind_speed);
    for call in calls.read() {
        if !signals.present {
            continue;
        }
        let distance = call.at.distance(signals.eye);
        if distance > call.distance {
            continue;
        }
        let Some(sound) = sounds.flyer_calls.get(call.call.index()) else {
            continue;
        };
        let near = (1.0 - distance / call.distance.max(1.0)).clamp(0.0, 1.0);
        let level =
            audio.sfx() * audio.flyer_call_volume * near * audio.heard_through_wind(masking, 0.0);
        commands.spawn((
            AudioPlayer(sound.clone()),
            PlaybackSettings::DESPAWN
                .with_volume(Volume::Linear(level))
                .with_spatial(true),
            Transform::from_translation(call.at),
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

    /// **Wind only ever takes sound away.** Andrew, 2026-12-03, in two
    /// passes: first "I'd hate to have it whistling past my ears the entire
    /// game — it could make it unplayable", then plainly, "I don't think I
    /// want to hear any wind noise. The wind would affect how the hunter
    /// hears the animals in the brush walking and vice versa, but wind noise
    /// .. not so much."
    ///
    /// So every sound in the world is monotonically quieter as the wind rises,
    /// and the wind contributes nothing. There were two wrong versions before
    /// this: one that swept the wind up to a roar, and one that kept a quiet
    /// bed. Both added sound in order to express a rule about removing it.
    #[test]
    fn wind_only_ever_takes_sound_away() {
        let audio = AudioParams::default();

        // Still air muffles nothing at all.
        assert!((audio.heard_through_wind(0.0, 0.0) - 1.0).abs() < 1e-6);

        // Every step up in wind is a step down in how much is heard, for both
        // a rustle and a roar. Monotonic, with no bump anywhere — a bump would
        // be the wind adding something back.
        let mut quietest_rustle = f32::MAX;
        let mut quietest_roar = f32::MAX;
        for step in 0..=20 {
            let masking = step as f32 / 20.0;
            let rustle = audio.heard_through_wind(masking, 0.0);
            let roar = audio.heard_through_wind(masking, audio.call_carries);

            assert!(
                rustle <= quietest_rustle + 1e-6,
                "a rustle got louder at masking {masking}: {quietest_rustle} then {rustle}",
            );
            assert!(
                roar <= quietest_roar + 1e-6,
                "a roar got louder at masking {masking}: {quietest_roar} then {roar}",
            );
            assert!(rustle <= 1.0 && roar <= 1.0, "nothing may exceed its level");
            quietest_rustle = rustle;
            quietest_roar = roar;
        }

        assert!(
            quietest_rustle < 0.35,
            "a gale should muffle a footfall hard, left {quietest_rustle}",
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

    /// A hit comes back late and quieter the further off it is, and every
    /// hit the rifle can make is within hearing.
    #[test]
    fn a_far_hit_is_heard_late_and_faint() {
        let audio = AudioParams::default();
        assert!((audio.heard_after(343.0) - 1.0).abs() < 1e-3);
        assert!(
            audio.heard_after(200.0) > 0.5,
            "half a second back from 200 m"
        );
        assert_eq!(audio.heard_after(0.0), 0.0);
        assert!(audio.hit_level(50.0) > audio.hit_level(300.0));
        assert!(
            audio.hit_level(crate::weapons::WeaponParams::default().rifle_range) > 0.0,
            "a hit at the rifle's full range must still be heard"
        );
        assert_eq!(audio.hit_level(audio.hit_distance + 1.0), 0.0);
    }

    /// Every part of a reload sounds once and once only, however coarsely the
    /// frames step through it — one long frame, many short ones, or a reload
    /// that finishes between two frames.
    #[test]
    fn each_part_of_a_reload_sounds_once() {
        for weapon in Weapon::ALL {
            let cues = reload_cues(weapon);
            assert!(
                cues.windows(2).all(|pair| pair[0].0 < pair[1].0),
                "in order"
            );
            assert!(cues.iter().all(|(at, _)| *at > 0.0 && *at < 1.0));
            for frames in [1usize, 7, 60, 1000] {
                let mut played = Vec::new();
                let mut was = -1.0;
                for frame in 1..=frames {
                    let now = frame as f32 / frames as f32;
                    played.extend(cues_between(cues, was, now));
                    was = now;
                }
                let wanted: Vec<_> = cues.iter().map(|(_, kind)| *kind).collect();
                assert_eq!(played, wanted, "{weapon:?} over {frames} frames");
            }
        }
    }

    /// A gun heard further off is louder in the hunter's ears too, and the
    /// big ones use the big-bore boom: the rifles crack, the heavy semi-auto,
    /// the .600 Nitro and the shotgun boom. Nothing goes past full.
    #[test]
    fn a_louder_gun_sounds_louder() {
        let audio = AudioParams::default();
        let params = crate::weapons::WeaponParams::default();
        let report = |weapon: Weapon| params.gun(weapon).report;
        let rifle = report_level(audio.gunshot_volume, report(Weapon::SemiAuto));
        let heavy = report_level(audio.gunshot_volume, report(Weapon::HeavySemiAuto));
        let nitro = report_level(audio.gunshot_volume, report(Weapon::Nitro));
        assert!(rifle < heavy && heavy <= nitro, "{rifle} {heavy} {nitro}");
        assert!(nitro <= 1.0);
        for weapon in [Weapon::SemiAuto, Weapon::DoubleRifle, Weapon::LeverAction] {
            assert!(report(weapon) < HEAVY_REPORT, "{weapon:?} cracks");
        }
        for weapon in [Weapon::HeavySemiAuto, Weapon::Nitro, Weapon::Shotgun] {
            assert!(report(weapon) >= HEAVY_REPORT, "{weapon:?} booms");
        }
    }
}
