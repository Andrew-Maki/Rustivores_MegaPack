//! Creatures: procedural bodies, jointed animation, and the herd the island
//! carries.
//!
//! This is the first half of M2. It puts animals on the island that are built,
//! placed, and animated — and deliberately *not yet* perceiving or deciding.
//! Behaviour arrives next, against a creature that already exists and can be
//! watched, rather than being debugged at the same time as the thing it moves.
//!
//! Why procedural rather than a CC0 model: see DESIGN.md, "Creatures are
//! procedural first". Briefly — sourcing, licence-checking, rigging and
//! clip-authoring a downloaded model answers none of the questions M2 asks, and
//! it would sit on the critical path in front of all of them. A creature here
//! is a set of parts and dimensions the game owns, so a model later becomes a
//! different mesh behind the same joints.
//!
//! Animation is code-driven joint rotation: no skinning, no `AnimationPlayer`,
//! no clips. Each part is an entity with a [`Joint`], and every frame its local
//! rotation is set to its rest pose composed with an offset derived from the
//! creature's gait phase. Bevy propagates the hierarchy in `PostUpdate`, so
//! rotating a thigh carries its shin and foot with it for free.

pub mod behaviour;
mod body;
pub mod steering;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use std::f32::consts::TAU;

use crate::perception::{Senses, SpeciesSenses};
use crate::util::{hash3, unit};
use crate::world::WorldEntity;
use crate::world::heightfield::{Heightfield, Surface, TerrainParams, WORLD_SIZE};
use crate::world::terrain::DropZone;

/// Shape, gait and population of the island's creatures.
///
/// One species for now — Allosaurus, the entry-level carnivore, and the one the
/// design says spawns whether or not you are hunting it. Lengths are metres and
/// are not decoration: DESIGN.md derives hits-to-down from body length, so
/// these numbers are gameplay.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreatureParams {
    /// How many to place. The settled populations are 2-5 dangerous and 10-20
    /// benign, so 25 is the worst case a map ever has to carry; the slider goes
    /// past it on purpose, to find where the frame budget actually breaks.
    pub count: usize,
    /// Torso length, hip to shoulder.
    pub body_length: f32,
    /// Torso radius at the ribcage.
    pub body_radius: f32,
    pub neck_length: f32,
    pub head_length: f32,
    /// Total tail length, split across three segments.
    pub tail_length: f32,
    /// Hip height: how far the body rides above the ground.
    pub leg_length: f32,
    /// Ground speed when walking, in metres per second. The player walks at
    /// 4.2 and sprints at 8.0, so a wandering animal should be slower than
    /// both — being outrun is a decision for the behaviour pass, not a
    /// side effect of the idle gait.
    pub walk_speed: f32,
    /// Strides per second at `walk_speed`.
    pub stride_rate: f32,
    /// How far the legs swing, in radians.
    pub stride_swing: f32,
    /// How far the tail sways, in radians.
    pub tail_sway: f32,
    /// How much the head rises and falls over a stride, in radians.
    pub head_bob: f32,
    pub enabled: bool,
    /// What this species can see, smell and hear. Nested rather than flattened
    /// because it is the unit that becomes per-species data when there is more
    /// than one species — the same shape `VolcanoParams` has inside
    /// `TerrainParams`.
    pub senses: SpeciesSenses,
    /// Flat-out speed, in m/s, for a charge or a panicked run.
    ///
    /// **Faster than the player's 8 m/s sprint.** Andrew, 2026-12-03, choosing
    /// deliberately that a footrace cannot be won: "terrain is the answer".
    /// That is also what DESIGN.md already says about the trophy hunt — lava
    /// and steep ground that creature steering avoids are the real barriers —
    /// and this number is what makes that true rather than aspirational. An
    /// Allosaurus at 9.5 catches a sprinter in the open, every time.
    pub charge_speed: f32,
    /// How close it has to be to bite, in metres.
    pub strike_reach: f32,
    /// How long it rears up and calls before committing, in seconds.
    ///
    /// The window the player has to get behind something. Zero would make a
    /// fatal bite unreadable, which is unfair rather than hard when the trophy
    /// hunter carries no weapon.
    pub threaten_seconds: f32,
    /// Seconds between one animal's strikes.
    pub strike_cooldown: f32,
    /// Whether this species hunts or is hunted.
    ///
    /// The Allosaurus is a predator, so `Dangerous` is the only setting the
    /// game will ship it with. It is a slider anyway, because flipping it to
    /// `Benign` is the only way to watch the prey rules — flee on sight,
    /// withdraw from scent, scatter from carnivores — before there is a
    /// herbivore to watch them on. A rule that cannot be seen is a rule that
    /// is probably wrong.
    pub temperament: behaviour::Temperament,
}

impl Default for CreatureParams {
    fn default() -> Self {
        Self {
            count: 6,
            // ~9.5 m nose to tail-tip and 3.2 m to the head, which is a real
            // Allosaurus and nearly twice the player's eye height. Judged
            // against the player and against the palms, not in isolation.
            body_length: 3.2,
            body_radius: 0.62,
            neck_length: 1.5,
            head_length: 1.05,
            tail_length: 3.8,
            leg_length: 2.0,
            walk_speed: 1.3,
            stride_rate: 0.75,
            stride_swing: 0.42,
            tail_sway: 0.20,
            head_bob: 0.09,
            enabled: true,
            // Comfortably over the player's 8 m/s sprint, and under the
            // ~11 m/s a Tyrannosaur will get: the entry-level carnivore should
            // catch you in the open but not instantly.
            charge_speed: 9.5,
            // Head length plus a bit: it bites with its mouth, not its chest.
            strike_reach: 3.2,
            threaten_seconds: 0.8,
            strike_cooldown: 2.2,
            senses: SpeciesSenses::default(),
            temperament: behaviour::Temperament::Dangerous,
        }
    }
}

/// The parts of [`CreatureParams`] that are baked into meshes and placement,
/// and therefore need the herd respawned when they change.
///
/// Everything *not* in here — the senses, the temperament, the gait numbers —
/// is read live and must not trigger a respawn. That distinction was missing
/// when senses and temperament were added to `CreatureParams`, and the symptom
/// was unpleasant: nudging a sight-range slider teleported all 25 animals back
/// to fresh positions, and `--behaviour-test` lost the animal it was testing
/// the moment it flipped the temperament.
///
/// It is the same live-versus-structural split the dev panel already makes for
/// the world; this is it applied one level down.
#[derive(Clone, PartialEq, Debug)]
pub struct HerdShape {
    count: usize,
    enabled: bool,
    body_length: f32,
    body_radius: f32,
    neck_length: f32,
    head_length: f32,
    tail_length: f32,
    leg_length: f32,
}

/// Damage a bite does at the shortest body length that bites at all, and at
/// the length where a bite is simply fatal.
///
/// Andrew, 2026-12-03: "big ones kill, small ones maim." Scaled on **body
/// length**, which is the same thing hits-to-down is derived from and for the
/// same reason DESIGN.md gives — mass scales as the cube and would put every
/// huntable animal in one bracket.
///
/// Squared rather than linear, because linear cannot do what the rule asks: to
/// reach 100 at twelve metres while leaving a two-metre raptor at thirty, a
/// straight line has to pass through negative damage. The curve makes the top
/// end steep, which is where the drama is.
const BITE_AT_SHORTEST: f32 = 30.0;
const BITE_AT_FATAL: f32 = 100.0;
/// Body length, in metres, at which a single bite kills an unhurt player
/// outright. A Tyrannosaur and a Spinosaurus are both past it; an Allosaurus
/// is not, quite.
const FATAL_BITE_LENGTH: f32 = 11.0;

impl CreatureParams {
    /// Total nose-to-tail length, which is what the damage and hit scales both
    /// read.
    pub fn total_length(&self) -> f32 {
        self.body_length + self.neck_length + self.head_length + self.tail_length
    }

    /// What one bite from this animal takes off the player.
    ///
    /// The resulting table, which is the thing to check rather than the
    /// constants: a 2 m Velociraptor does ~32, so three bites; the 9.6 m
    /// Allosaurus does ~83, so you survive one and the second kills; a 12 m
    /// Tyrannosaur and a 15 m Spinosaurus are both over 100 and kill outright.
    ///
    /// **Nothing heals**, which is what makes the Allosaurus case the
    /// interesting one: surviving a mauling is not a reprieve, it is the rest
    /// of the hunt spent one bite from death.
    pub fn bite_damage(&self) -> f32 {
        let reach = (self.total_length() / FATAL_BITE_LENGTH).max(0.0);
        BITE_AT_SHORTEST + (BITE_AT_FATAL - BITE_AT_SHORTEST) * reach * reach
    }

    /// What the live herd would have to be rebuilt for.
    pub fn herd_shape(&self) -> HerdShape {
        HerdShape {
            count: self.count,
            enabled: self.enabled,
            body_length: self.body_length,
            body_radius: self.body_radius,
            neck_length: self.neck_length,
            head_length: self.head_length,
            tail_length: self.tail_length,
            leg_length: self.leg_length,
        }
    }

    /// Height of the animal's eye above the ground it stands on.
    ///
    /// Hip height plus the neck, which is where the posed skeleton puts the
    /// head to within a few centimetres — and there is a test that says so,
    /// because this is the third time a creature dimension has been stated in
    /// two places and the first two both ended in a bug. Perception runs every
    /// frame, so it cannot afford to walk the pose to find out.
    pub fn eye_height(&self) -> f32 {
        self.leg_length + self.neck_length
    }
}

/// Which part of the body a joint is, and therefore how the gait moves it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Limb {
    Neck,
    Head,
    /// Tail segments, base first.
    Tail(u8),
    Thigh(Side),
    Shin(Side),
    Foot(Side),
    /// The small forelimbs.
    Arm(Side),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    /// Half a stride out of step, which is what makes it a walk rather than a
    /// hop.
    fn phase_offset(self) -> f32 {
        match self {
            Side::Left => 0.0,
            Side::Right => 0.5,
        }
    }

    fn sign(self) -> f32 {
        match self {
            Side::Left => -1.0,
            Side::Right => 1.0,
        }
    }
}

/// One animated part.
///
/// `rest` is composed with the animated offset rather than overwritten, so a
/// limb's built-in pose survives animation and the rotation never accumulates
/// drift from frame to frame.
#[derive(Component)]
pub struct Joint {
    pub limb: Limb,
    pub rest: Quat,
}

/// Points every joint at the creature it belongs to.
///
/// Joints are nested three deep — thigh, shin, foot — so walking up `ChildOf`
/// to find the root would mean a variable number of hops. A direct link is one
/// lookup from anywhere in the body.
#[derive(Component)]
pub struct JointOf(pub Entity);

/// A creature. Lives on the root entity, which also carries the torso mesh.
#[derive(Component)]
pub struct Creature {
    /// Gait phase in strides. Advances with distance travelled, not with time,
    /// so the feet keep up with the body instead of sliding.
    pub phase: f32,
    /// How much of the walk animation to apply, 0 standing to 1 walking. A
    /// creature that stops mid-stride should settle, not snap.
    pub gait: f32,
    /// Where it is heading, as a compass direction in radians.
    pub heading: f32,
}

/// Bumped by the world builder so the herd knows its entities are gone.
#[derive(Resource, Default)]
pub struct CreatureGeneration(pub u32);

/// Cached meshes and material, plus what the herd was built from.
#[derive(Resource, Default)]
pub struct Herd {
    live: Vec<Entity>,
    /// Params the live creatures were built with. Changing any of them rebuilds
    /// the herd, because dimensions are baked into the meshes.
    built_with: Option<HerdShape>,
    generation: u32,
}

impl Herd {
    pub fn live_count(&self) -> usize {
        self.live.len()
    }
}

/// Keeping the herd, deciding what it does and posing it, as a set — so
/// `--behaviour-test` can judge a decision after it has been made rather than
/// before, which is the difference between reporting this frame's act and the
/// previous one's.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Deciding;

pub struct CreaturesPlugin;

impl Plugin for CreaturesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CreatureParams>()
            .init_resource::<CreatureGeneration>()
            .init_resource::<Herd>()
            .init_resource::<behaviour::BehaviourParams>()
            .init_resource::<steering::SteeringParams>()
            // Chained, and in this order for a reason: the herd has to exist
            // before anything decides what it is doing, deciding has to come
            // before the legs are posed, and all of it reads the senses that
            // `PerceptionPlugin` filled in — which is why this set runs after
            // `perception::Sensing`.
            .add_systems(
                Update,
                (
                    maintain_herd,
                    behaviour::decide_and_move,
                    behaviour::strike_the_hunter,
                    behaviour::hunt_the_herd,
                    animate,
                )
                    .chain()
                    .in_set(Deciding)
                    .after(crate::perception::Sensing),
            );
    }
}

/// Spawn or respawn the herd when the island or the creature's shape changes.
#[expect(
    clippy::too_many_arguments,
    reason = "placing animals needs the terrain they stand on, the drop zone \
              they must keep clear of, their own parameters and asset storage; \
              a struct would only move the argument list somewhere less obvious"
)]
fn maintain_herd(
    mut commands: Commands,
    mut herd: ResMut<Herd>,
    params: Res<CreatureParams>,
    behaviour_params: Res<behaviour::BehaviourParams>,
    terrain: Res<TerrainParams>,
    field: Res<Heightfield>,
    drop_zone: Res<DropZone>,
    generation: Res<CreatureGeneration>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // A rebuild despawned every creature along with the rest of the world, so
    // drop the stale ids rather than trying to despawn them again.
    if herd.generation != generation.0 {
        herd.generation = generation.0;
        herd.live.clear();
        herd.built_with = None;
    }

    let shape = params.herd_shape();
    if herd.built_with.as_ref() == Some(&shape) {
        return;
    }

    for entity in herd.live.drain(..) {
        // Despawning the root takes the whole body with it: `Children` is a
        // linked-spawn relationship, so the subtree goes too.
        commands.entity(entity).despawn();
    }
    herd.built_with = Some(shape);

    if !params.enabled || params.count == 0 {
        return;
    }

    let hide = materials.add(StandardMaterial {
        base_color: Color::srgb(0.30, 0.26, 0.19),
        perceptual_roughness: 0.88,
        ..default()
    });

    // One set of meshes shared by every creature. Six sides of tube is cheap,
    // but 25 animals each with their own handles would be 25 times the draw
    // batches for identical geometry.
    let parts = Parts::build(&mut meshes, &params);

    let mut placed: Vec<Vec2> = Vec::new();
    for index in 0..params.count {
        let Some(spot) = place(&field, &terrain, drop_zone.0, &placed, index as u32) else {
            continue;
        };
        placed.push(spot);

        let heading = unit(hash3(0xBEA5_0001, index as u32, 7)) * TAU;
        let ground = field.height_at(spot.x, spot.y);
        let entity = spawn_one(
            &mut commands,
            &parts,
            &hide,
            &params,
            Vec3::new(spot.x, ground + params.leg_length, spot.y),
            heading,
        );
        // Where it was placed becomes the middle of its territory, which is
        // how predators end up spread across the island without a spawn rule
        // that has to arrange it: placement already keeps them apart, and
        // being territorial keeps them there.
        commands.entity(entity).insert(behaviour::Behaviour::roll(
            &behaviour_params,
            params.temperament,
            spot,
            index as u32,
        ));
        herd.live.push(entity);
    }

    info!(
        "Creatures: {} Allosaurus placed, {:.1} m long, {:.1} m to the head",
        herd.live.len(),
        params.tail_length + params.body_length + params.neck_length + params.head_length,
        params.leg_length + params.body_radius + params.neck_length * 0.6,
    );
}

/// Meshes for one species, built once and shared.
struct Parts {
    torso: Handle<Mesh>,
    neck: Handle<Mesh>,
    head: Handle<Mesh>,
    tail: [Handle<Mesh>; 3],
    thigh: Handle<Mesh>,
    shin: Handle<Mesh>,
    foot: Handle<Mesh>,
    arm: Handle<Mesh>,
}

impl Parts {
    fn build(meshes: &mut Assets<Mesh>, params: &CreatureParams) -> Self {
        let tail_piece = params.tail_length / 3.0;
        let r = params.body_radius;

        Self {
            torso: meshes.add(body::torso(params.body_length, r)),
            neck: meshes.add(body::neck(params.neck_length, r * 0.52)),
            head: meshes.add(body::head(params.head_length, r * 0.40)),
            // Tapering down the tail, so it comes to a point rather than
            // stopping like a cut rope.
            tail: [
                meshes.add(body::tail_segment(tail_piece, r * 0.66, r * 0.48)),
                meshes.add(body::tail_segment(tail_piece, r * 0.48, r * 0.30)),
                meshes.add(body::tail_segment(tail_piece, r * 0.30, r * 0.06)),
            ],
            thigh: meshes.add(body::limb_segment(
                params.leg_length * THIGH_OF_LEG,
                r * 0.40,
                r * 0.28,
            )),
            shin: meshes.add(body::limb_segment(
                params.leg_length * SHIN_OF_LEG,
                r * 0.26,
                r * 0.17,
            )),
            foot: meshes.add(body::foot(r * 0.58, r * 0.17)),
            arm: meshes.add(body::limb_segment(
                params.leg_length * ARM_OF_LEG,
                r * 0.20,
                r * 0.12,
            )),
        }
    }
}

/// Limb lengths as fractions of `CreatureParams::leg_length`.
///
/// These live in one place because the length of a limb is stated twice — once
/// as the mesh that is drawn and once as the bone `tip` the pose and the tests
/// measure — and the two silently disagreeing is not a visible crash, it is a
/// limb that renders at a fraction of the length everything else believes it
/// has. That is exactly how the forelimbs shipped at half size: the mesh said
/// 0.26 and the skeleton said 0.42, and the shorter of the two is what you see.
const THIGH_OF_LEG: f32 = 0.52;
const SHIN_OF_LEG: f32 = 0.48;
/// An Allosaurus forelimb is roughly a metre on a 9 m animal — short, but a
/// limb with a visible upper arm, not a bump on the chest.
const ARM_OF_LEG: f32 = 0.52;

/// One bone of the skeleton: what it is, what it hangs off, where it sits in
/// its parent's space, and its rest pose.
///
/// The skeleton is described as data rather than built inline with nested
/// spawn closures for two reasons. It can be walked by a test — a body whose
/// head ends up behind its hips or whose feet do not reach the ground is a
/// silent bug that a screenshot of a creature standing in long grass under a
/// palm will not reveal, which is exactly what happened on the first attempt.
/// And a second species becomes a different list, not different code.
struct Bone {
    limb: Limb,
    /// Index into the skeleton of the bone this hangs off, or `None` for the
    /// torso, which is the root.
    parent: Option<usize>,
    /// Position in the parent's local space.
    translation: Vec3,
    rest: Quat,
    /// Offset from this bone's origin to its far end, in its own local space.
    /// Carried as data so a test can measure the assembled animal rather than
    /// re-deriving where each part points. Read only by the tests, which is
    /// the point of it: the geometry becomes measurable instead of eyeballed.
    #[cfg_attr(not(test), allow(dead_code))]
    tip: Vec3,
    part: Part,
}

/// Which mesh a bone wears.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Torso,
    Neck,
    Head,
    Tail(usize),
    Thigh,
    Shin,
    Foot,
    Arm,
}

/// The whole animal, in order, parents before children.
///
/// Local +Z is forward and the root sits at the hips, so the torso runs forward
/// from the origin and the tail runs back from it.
fn skeleton(params: &CreatureParams) -> Vec<Bone> {
    let r = params.body_radius;
    let piece = params.tail_length / 3.0;
    let thigh = params.leg_length * THIGH_OF_LEG;
    let shin = params.leg_length * SHIN_OF_LEG;

    let mut bones = vec![
        Bone {
            limb: Limb::Neck,
            parent: None,
            translation: Vec3::ZERO,
            rest: Quat::IDENTITY,
            tip: Vec3::new(0.0, 0.0, params.body_length),
            part: Part::Torso,
        },
        // Neck, rising from the shoulder at the forward end of the torso.
        //
        // Sign convention, which cost a bug: a positive X rotation pitches
        // local +Z *downward*. So the neck rises on a negative angle and the
        // head levels off on a positive one. A test asserts the head ends up
        // above the hips, because getting this backwards produced an animal
        // staring at its own feet and nothing said so.
        Bone {
            limb: Limb::Neck,
            parent: Some(0),
            translation: Vec3::new(0.0, r * 0.22, params.body_length),
            rest: Quat::from_rotation_x(-0.42),
            tip: Vec3::new(0.0, 0.0, params.neck_length),
            part: Part::Neck,
        },
        // Head, levelled back off the neck's rise so it looks ahead rather
        // than at the sky.
        Bone {
            limb: Limb::Head,
            parent: Some(1),
            translation: Vec3::new(0.0, 0.0, params.neck_length),
            rest: Quat::from_rotation_x(0.30),
            tip: Vec3::new(0.0, 0.0, params.head_length),
            part: Part::Head,
        },
    ];

    // Tail: three segments, each hanging off the last, so a sway at the base
    // carries to the tip. Angled slightly up rather than down - a theropod
    // carries its tail clear of the ground as a counterweight, and a tail that
    // drags reads as a lizard.
    for segment in 0..3usize {
        bones.push(Bone {
            limb: Limb::Tail(segment as u8),
            parent: if segment == 0 {
                Some(0)
            } else {
                Some(bones.len() - 1)
            },
            translation: if segment == 0 {
                Vec3::ZERO
            } else {
                Vec3::new(0.0, 0.0, -piece)
            },
            rest: Quat::from_rotation_x(if segment == 0 { 0.06 } else { 0.10 }),
            tip: Vec3::new(0.0, 0.0, -piece),
            part: Part::Tail(segment),
        });
    }

    for side in [Side::Left, Side::Right] {
        // Hips and shoulders sit *on* the flank, not inside it. The torso
        // bulges to roughly 0.53 m at this body radius, so the first version's
        // 0.29 m offset put both limb pairs inside the mesh — the legs were
        // long enough to poke out below and looked fine, and the forelimbs were
        // swallowed whole. Asking the torso where its surface is removes the
        // guesswork, and a test holds the invariant.
        let shoulder_t = 0.86;
        let hip_x = side.sign() * body::torso_radius(r, 0.18) * 0.82;
        let arm_x = side.sign() * body::torso_radius(r, shoulder_t) * 0.95;

        // Hip, then knee, then ankle. Thigh angled slightly forward and shin
        // back, which is the standing crouch a bipedal theropod holds.
        bones.push(Bone {
            limb: Limb::Thigh(side),
            parent: Some(0),
            translation: Vec3::new(hip_x, -r * 0.20, params.body_length * 0.18),
            rest: Quat::from_rotation_x(0.22),
            tip: Vec3::new(0.0, -thigh, 0.0),
            part: Part::Thigh,
        });
        let hip_index = bones.len() - 1;

        bones.push(Bone {
            limb: Limb::Shin(side),
            parent: Some(hip_index),
            translation: Vec3::new(0.0, -thigh, 0.0),
            rest: Quat::from_rotation_x(-0.44),
            tip: Vec3::new(0.0, -shin, 0.0),
            part: Part::Shin,
        });
        let knee_index = bones.len() - 1;

        bones.push(Bone {
            limb: Limb::Foot(side),
            parent: Some(knee_index),
            translation: Vec3::new(0.0, -shin, 0.0),
            rest: Quat::from_rotation_x(0.22),
            tip: Vec3::new(0.0, 0.0, r * 0.58),
            part: Part::Foot,
        });

        bones.push(Bone {
            limb: Limb::Arm(side),
            parent: Some(0),
            translation: Vec3::new(arm_x, -r * 0.08, params.body_length * shoulder_t),
            rest: Quat::from_rotation_x(-0.55),
            tip: Vec3::new(0.0, -params.leg_length * ARM_OF_LEG, 0.0),
            part: Part::Arm,
        });
    }

    bones
}

/// Build one creature by walking its skeleton.
///
/// Each bone is spawned as its own entity carrying `ChildOf` its parent, which
/// is simpler than nesting spawn closures and means the hierarchy follows the
/// data rather than the shape of the code.
fn spawn_one(
    commands: &mut Commands,
    parts: &Parts,
    hide: &Handle<StandardMaterial>,
    params: &CreatureParams,
    position: Vec3,
    heading: f32,
) -> Entity {
    let bones = skeleton(params);
    let mut entities: Vec<Entity> = Vec::with_capacity(bones.len());

    for bone in &bones {
        let mesh = match bone.part {
            Part::Torso => parts.torso.clone(),
            Part::Neck => parts.neck.clone(),
            Part::Head => parts.head.clone(),
            Part::Tail(segment) => parts.tail[segment].clone(),
            Part::Thigh => parts.thigh.clone(),
            Part::Shin => parts.shin.clone(),
            Part::Foot => parts.foot.clone(),
            Part::Arm => parts.arm.clone(),
        };

        let entity = match bone.parent {
            None => commands
                .spawn((
                    Creature {
                        phase: 0.0,
                        gait: 0.0,
                        heading,
                    },
                    // Starts knowing nothing. Only the root carries it, so
                    // `Query<&Senses>` is a query over animals, not parts.
                    Senses::default(),
                    Mesh3d(mesh),
                    MeshMaterial3d(hide.clone()),
                    Transform {
                        translation: position,
                        rotation: Quat::from_rotation_y(heading),
                        ..default()
                    },
                    Visibility::default(),
                    // Only the root carries this. The world rebuild despawns
                    // every `WorldEntity`, and children go with their parent —
                    // tagging them too would mean despawning entities that are
                    // already gone.
                    WorldEntity,
                ))
                .id(),
            Some(parent) => commands
                .spawn((
                    Joint {
                        limb: bone.limb,
                        rest: bone.rest,
                    },
                    JointOf(entities[0]),
                    ChildOf(entities[parent]),
                    Mesh3d(mesh),
                    MeshMaterial3d(hide.clone()),
                    Transform::from_translation(bone.translation).with_rotation(bone.rest),
                ))
                .id(),
        };

        entities.push(entity);
    }

    entities[0]
}

/// Find somewhere to put a creature: dry, gentle, not in the drop zone, and not
/// on top of another animal.
///
/// Scored by rejection rather than by ranking, unlike volcano and lake siting,
/// because any of hundreds of spots will do — there is no "best" place to stand.
fn place(
    field: &Heightfield,
    terrain: &TerrainParams,
    drop_zone: Vec3,
    placed: &[Vec2],
    index: u32,
) -> Option<Vec2> {
    for attempt in 0..256u32 {
        let angle = unit(hash3(0xBEA5_0002, index, attempt)) * TAU;
        let distance = unit(hash3(0xBEA5_0003, index, attempt)) * WORLD_SIZE * 0.42;
        let spot = Vec2::from_angle(angle) * distance;

        let height = field.height_at(spot.x, spot.y);
        if !(3.0..90.0).contains(&height) {
            continue;
        }
        if 1.0 - field.normal_at(spot.x, spot.y).y > 0.22 {
            continue;
        }
        if matches!(
            field.surface_at_world(spot.x, spot.y, terrain),
            Surface::Seabed | Surface::Lava | Surface::Alpine
        ) {
            continue;
        }
        // Not within sight of the player's landing spot, so the first thing a
        // hunt does is not walk into a predator.
        if spot.distance(drop_zone.xz()) < 120.0 {
            continue;
        }
        if placed.iter().any(|&other| other.distance(spot) < 40.0) {
            continue;
        }

        return Some(spot);
    }

    None
}

/// Pose every joint from its creature's gait phase.
///
/// One query over an enum marker rather than one query per limb: several
/// `Query<&mut Transform, With<..>>` in the same system cannot be proven
/// disjoint and panic at startup.
fn animate(
    time: Res<Time>,
    params: Res<CreatureParams>,
    creatures: Query<&Creature>,
    mut joints: Query<(&mut Transform, &Joint, &JointOf)>,
) {
    // Idle motion runs on wall-clock time; gait runs on distance travelled.
    let idle = time.elapsed_secs_wrapped();

    for (mut transform, joint, owner) in &mut joints {
        let Ok(creature) = creatures.get(owner.0) else {
            continue;
        };

        let stride = creature.phase * TAU;
        let gait = creature.gait;

        let offset = match joint.limb {
            Limb::Neck => {
                // Breathing while still, a slow nod in time with the stride
                // while walking.
                let breath = (idle * 0.7).sin() * 0.02;
                Quat::from_rotation_x(breath + (stride * 2.0).sin() * params.head_bob * gait)
            }
            Limb::Head => {
                // Counter-rotates the neck's nod, so the head stays level
                // instead of being thrown around by it — which is what real
                // animals do and what makes the motion read as deliberate.
                let look = (idle * 0.31).sin() * 0.10;
                Quat::from_rotation_y(look)
                    * Quat::from_rotation_x(-(stride * 2.0).sin() * params.head_bob * 0.7 * gait)
            }
            Limb::Tail(segment) => {
                // The sway runs down the tail as a travelling wave rather than
                // every segment moving together, which is the difference
                // between a tail and a windscreen wiper.
                let lag = segment as f32 * 0.9;
                let amplitude = params.tail_sway * (0.6 + 0.4 * gait);
                Quat::from_rotation_y(((idle * 1.1 + stride) - lag).sin() * amplitude)
            }
            Limb::Thigh(side) => {
                let swing = (stride + side.phase_offset() * TAU).sin();
                Quat::from_rotation_x(swing * params.stride_swing * gait)
            }
            Limb::Shin(side) => {
                // Quarter-stride behind the thigh: the knee bends as the leg
                // comes forward and straightens as it takes weight.
                let bend = (stride + side.phase_offset() * TAU - 1.3).sin().max(0.0);
                Quat::from_rotation_x(bend * params.stride_swing * 1.1 * gait)
            }
            Limb::Foot(side) => {
                let lift = (stride + side.phase_offset() * TAU - 2.0).sin();
                Quat::from_rotation_x(-lift * params.stride_swing * 0.5 * gait)
            }
            Limb::Arm(side) => {
                let swing = (stride + side.phase_offset() * TAU).cos();
                Quat::from_rotation_x(swing * 0.12 * gait + (idle * 0.9).sin() * 0.02)
            }
        };

        transform.rotation = joint.rest * offset;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where every bone's origin and far end end up, relative to the hips, with
    /// only the rest pose applied.
    fn rest_pose(params: &CreatureParams) -> Vec<(Limb, Part, Vec3, Vec3)> {
        let bones = skeleton(params);
        let mut global: Vec<(Vec3, Quat)> = Vec::with_capacity(bones.len());
        let mut out = Vec::with_capacity(bones.len());

        for bone in &bones {
            let (parent_position, parent_rotation) = match bone.parent {
                None => (Vec3::ZERO, Quat::IDENTITY),
                Some(index) => global[index],
            };
            let position = parent_position + parent_rotation * bone.translation;
            let rotation = parent_rotation * bone.rest;
            global.push((position, rotation));
            out.push((
                bone.limb,
                bone.part,
                position,
                position + rotation * bone.tip,
            ));
        }

        out
    }

    fn find(pose: &[(Limb, Part, Vec3, Vec3)], part: Part) -> (Vec3, Vec3) {
        pose.iter()
            .find(|(_, p, _, _)| *p == part)
            .map(|(_, _, base, tip)| (*base, *tip))
            .expect("every skeleton has one of each part")
    }

    /// A body whose head ends up behind its hips, or whose feet dangle above
    /// the ground, is the kind of bug a screenshot of an animal standing in
    /// long grass under a palm will not show you — which is exactly what
    /// happened on the first attempt at this.
    #[test]
    fn the_skeleton_is_assembled_the_right_way_round() {
        let params = CreatureParams::default();
        let pose = rest_pose(&params);

        let (_, nose) = find(&pose, Part::Head);
        let (_, tail_tip) = find(&pose, Part::Tail(2));

        assert!(
            nose.z > params.body_length,
            "the head should be forward of the shoulder, found z = {:.2} m",
            nose.z,
        );
        assert!(
            nose.y > 0.0,
            "the head should be above the hips, found y = {:.2} m",
            nose.y,
        );
        assert!(
            tail_tip.z < -params.tail_length * 0.7,
            "the tail should trail well behind the hips, found z = {:.2} m",
            tail_tip.z,
        );
    }

    /// The root is placed at `leg_length` above the ground, so the feet have to
    /// come back down to meet it. If they do not, the animal either floats or
    /// is buried — and both read as "the mesh is wrong" rather than "the
    /// placement is wrong", which sends you looking in the wrong file.
    #[test]
    fn the_feet_reach_the_ground() {
        let params = CreatureParams::default();
        let pose = rest_pose(&params);

        let (_, foot) = find(&pose, Part::Foot);
        let drop = -foot.y;

        assert!(
            (drop - params.leg_length).abs() < params.leg_length * 0.2,
            "feet should land within 20% of the hip height {:.2} m, found {:.2} m",
            params.leg_length,
            drop,
        );
    }

    /// The lethal hit scale in DESIGN.md is derived from body length, so the
    /// number in the params has to be the animal you actually get. An
    /// Allosaurus is about 9.5 m, and a creature that assembles to half that
    /// would be scored as something it is not.
    #[test]
    fn the_animal_is_the_length_the_params_claim() {
        let params = CreatureParams::default();
        let pose = rest_pose(&params);

        let (_, nose) = find(&pose, Part::Head);
        let (_, tail_tip) = find(&pose, Part::Tail(2));
        let nose_to_tail = nose.z - tail_tip.z;

        let claimed =
            params.body_length + params.neck_length + params.head_length + params.tail_length;

        // Not exact: the neck rises and the tail droops, so the horizontal
        // extent is a little shorter than the sum of the parts. Within 15% is
        // the test that a part has not been dropped or pointed backwards.
        assert!(
            (nose_to_tail - claimed).abs() < claimed * 0.15,
            "assembled length {nose_to_tail:.2} m should be within 15% of the \
             claimed {claimed:.2} m",
        );
        assert!(
            (8.0..11.0).contains(&nose_to_tail),
            "an Allosaurus should be 8-11 m nose to tail, found {nose_to_tail:.2} m",
        );
    }
    /// Head height is the figure a player judges an animal by before anything
    /// else, and DESIGN.md sizes the species against the player's 1.75 m eye
    /// line. An Allosaurus should look you down.
    #[test]
    fn the_head_is_at_the_height_the_species_should_be() {
        let params = CreatureParams::default();
        let pose = rest_pose(&params);
        let (_, nose) = find(&pose, Part::Head);

        // The root sits `leg_length` above the ground, so ground-relative
        // height is the hip height plus however far the head rises above it.
        let above_ground = params.leg_length + nose.y;

        assert!(
            (2.4..4.0).contains(&above_ground),
            "an Allosaurus's head should sit 2.4-4.0 m up, found {above_ground:.2} m",
        );
        assert!(
            above_ground > 1.75,
            "it should stand taller than the player's eye line, found {above_ground:.2} m",
        );
    }
    /// **"Big ones kill, small ones maim"** — Andrew, 2026-12-03. The scale is
    /// only right if it actually produces that, and the interesting case is
    /// the middle one: an Allosaurus bite you survive and then spend the rest
    /// of the hunt one bite from death, because nothing heals.
    #[test]
    fn the_bite_scale_kills_the_big_ones_and_maims_the_small() {
        let health = crate::player::PlayerParams::default().max_health;
        let bite = |length: f32| {
            // Length is distributed across the parts; only the total matters
            // to the scale, so pile it onto the tail.
            CreatureParams {
                tail_length: length - 3.2 - 1.5 - 1.05,
                ..CreatureParams::default()
            }
            .bite_damage()
        };

        // A 2 m Velociraptor: three or four bites.
        let raptor = bite(2.0);
        assert!(
            raptor > health * 0.2 && raptor < health * 0.45,
            "a raptor should take several bites, got {raptor} against {health}",
        );

        // The 9.6 m Allosaurus: survive one, die to the second.
        let allosaurus = CreatureParams::default().bite_damage();
        assert!(
            allosaurus < health,
            "one Allosaurus bite should be survivable, got {allosaurus}",
        );
        assert!(
            allosaurus * 2.0 > health,
            "but the second must kill: {allosaurus} twice against {health}",
        );

        // A 12 m Tyrannosaur and a 15 m Spinosaurus: outright.
        for (name, length) in [("Tyrannosaurus", 12.0), ("Spinosaurus", 15.0)] {
            let fatal = bite(length);
            assert!(
                fatal >= health,
                "{name} at {length} m should kill outright, got {fatal}",
            );
        }

        // Monotonic, or a bigger animal would somehow bite softer.
        let mut hardest = 0.0f32;
        for length in [2.0, 4.0, 6.0, 9.6, 12.0, 15.0, 25.0] {
            let damage = bite(length);
            assert!(
                damage > hardest,
                "{length} m bit softer than something smaller"
            );
            hardest = damage;
        }
    }

    /// **A charge has to beat a sprint.** Andrew chose "no, terrain is the
    /// answer" over winning a footrace, and this is the one number that makes
    /// that true. If it ever slips below the player's sprint, every encounter
    /// collapses into running in a straight line and the whole evasion design
    /// stops mattering — silently, because nothing would look wrong.
    #[test]
    fn a_charge_outruns_a_sprinting_player() {
        let animal = CreatureParams::default();
        let player = crate::player::PlayerParams::default();

        assert!(
            animal.charge_speed > player.sprint_speed,
            "a charge at {} must beat a sprint at {}",
            animal.charge_speed,
            player.sprint_speed,
        );
        // And a wander must not: an animal that patrols at sprint speed is
        // not an animal, it is a hazard.
        assert!(
            animal.walk_speed < player.walk_speed,
            "a wandering animal should be slower than a walking player",
        );
    }

    /// `eye_height` is a shortcut — hip height plus the neck — because
    /// perception runs every frame and cannot walk the pose to find the head.
    /// A shortcut that drifts from the thing it stands in for is the exact
    /// shape of the forelimb bug: two places stating one dimension, disagreeing
    /// silently. Here the animal would simply see over hills it is standing
    /// behind, or be blinded by ground it is standing on.
    #[test]
    fn the_eye_height_shortcut_agrees_with_the_posed_skeleton() {
        for params in [
            CreatureParams::default(),
            CreatureParams {
                leg_length: 3.4,
                neck_length: 2.8,
                head_length: 1.6,
                ..CreatureParams::default()
            },
            CreatureParams {
                leg_length: 0.8,
                neck_length: 0.5,
                ..CreatureParams::default()
            },
        ] {
            let pose = rest_pose(&params);
            let (_, nose) = find(&pose, Part::Head);
            let posed = params.leg_length + nose.y;
            let shortcut = params.eye_height();

            assert!(
                (posed - shortcut).abs() < params.neck_length * 0.5,
                "eye height {shortcut:.2} m should be within half a neck of the posed head at \
                 {posed:.2} m (legs {:.2}, neck {:.2})",
                params.leg_length,
                params.neck_length,
            );
            assert!(
                shortcut > params.leg_length,
                "the eye must be above the hip, got {shortcut:.2} m over {:.2} m",
                params.leg_length,
            );
        }
    }

    /// A limb attached inside the torso's surface is swallowed by it and simply
    /// does not appear — which is how the Allosaurus shipped without forelimbs
    /// for an hour. The mesh and the skeleton now agree about where the flank
    /// is, and this is what keeps them agreeing.
    #[test]
    fn the_limbs_emerge_from_the_body() {
        let params = CreatureParams::default();
        let bones = skeleton(&params);

        for bone in &bones {
            let (fraction, name) = match bone.part {
                Part::Thigh => (bone.translation.z / params.body_length, "thigh"),
                Part::Arm => (bone.translation.z / params.body_length, "forelimb"),
                _ => continue,
            };

            let flank = body::torso_radius(params.body_radius, fraction);
            let out = bone.translation.x.abs();

            assert!(
                out > flank * 0.75,
                "the {name} attaches {out:.2} m from the axis but the body is \
                 {flank:.2} m thick there, so it would be buried inside it",
            );
        }
    }

    /// A limb's length is stated twice: as the mesh handed to the renderer and
    /// as the bone `tip` the pose and these tests measure. When they disagree
    /// you get a limb that is drawn at a fraction of the length the rest of the
    /// code believes it has, which is a bug no assertion about position can
    /// see — the forelimbs were drawn at 0.52 m while the skeleton said 1.64 m.
    /// Both now come from the same constants, and this is what holds them
    /// there.
    #[test]
    fn a_limb_is_drawn_the_length_its_bone_claims() {
        let params = CreatureParams::default();
        let bones = skeleton(&params);

        // The lengths `Parts::build` hands to `body::limb_segment`, keyed by
        // the part that wears the mesh.
        let drawn = |part: Part| match part {
            Part::Thigh => Some(params.leg_length * THIGH_OF_LEG),
            Part::Shin => Some(params.leg_length * SHIN_OF_LEG),
            Part::Arm => Some(params.leg_length * ARM_OF_LEG),
            _ => None,
        };

        for bone in &bones {
            let Some(mesh_length) = drawn(bone.part) else {
                continue;
            };
            let bone_length = bone.tip.length();

            assert!(
                (mesh_length - bone_length).abs() < 1e-4,
                "a limb's mesh is {mesh_length:.2} m long but its bone claims \
                 {bone_length:.2} m, so it will be drawn the wrong size",
            );
        }
    }

    /// A forelimb shorter than the body is thick is a bump, not a limb. This is
    /// the shape of the complaint that caught the half-length arms: the part
    /// was present, attached and outside the flank, and still read as missing.
    #[test]
    fn the_forelimb_is_long_enough_to_read_as_a_limb() {
        let params = CreatureParams::default();
        let arm = params.leg_length * ARM_OF_LEG;
        let flank = body::torso_radius(params.body_radius, 0.86);

        assert!(
            arm > flank * 1.5,
            "a {arm:.2} m forelimb on a {flank:.2} m flank reads as a bump",
        );
        assert!(
            (0.8..1.4).contains(&arm),
            "an Allosaurus forelimb is about a metre, found {arm:.2} m",
        );
    }
}
