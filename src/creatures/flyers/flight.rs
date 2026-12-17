//! How the flyers fly: flocks circling a patch of sky, the vector field each
//! member follows round it, turning, banking and holding height, and what
//! makes a flock move on: time, the hunter, a gunshot, a fresh kill.

use bevy::prelude::*;

use std::f32::consts::TAU;

use super::{
    Flyer, FlyerCalled, FlyerJoint, FlyerLimb, FlyerOf, FlyerParams, FlyerPart, FlyerSpecies,
    Haunt, Layout, Wing, WingSide, mesh,
};
use crate::creatures::Body;
use crate::util::{hash3, unit};
use crate::world::WorldEntity;
use crate::world::heightfield::{Heightfield, SEA_LEVEL, TerrainParams, WORLD_SIZE};

/// What a flock is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FlockMode {
    /// Circling its anchor.
    Soaring,
    /// Going away from `from`, climbing towards `ceiling`, for `left`
    /// seconds more.
    Flushed { from: Vec2, left: f32, ceiling: f32 },
    /// Circling low over a fresh kill, until `until` or until the body is
    /// gone. The anchor is the kill.
    Carrion { body: Entity, until: f32 },
}

/// One flock: its kind, its home, the circle it is flying, what it is doing
/// and who is in it.
#[derive(Clone, Debug)]
pub struct Flock {
    pub kind: usize,
    /// The middle of its range: every circle it picks is within its kind's
    /// `roam` of here.
    pub home: Vec2,
    /// The middle of the circle it is flying now.
    pub anchor: Vec2,
    pub radius: f32,
    /// The highest ground under that circle, or the sea.
    pub base: f32,
    /// How far above `base` it circles.
    pub height: f32,
    /// Which way round: +1 or −1.
    pub sense: f32,
    /// Seconds before it moves on to another circle.
    pub circling_for: f32,
    pub mode: FlockMode,
    pub members: Vec<Entity>,
    /// Seconds to its next call.
    pub call_in: f32,
    pub salt: u32,
    /// How many circles it has picked, which every pick is hashed from.
    pub moves: u32,
}

/// Every flock on the island, and what they were built from.
#[derive(Resource, Default)]
pub struct Flocks {
    pub list: Vec<Flock>,
    built_for: Option<Layout>,
    generation: u32,
}

impl Flocks {
    /// How many flyers there are in all.
    pub fn flyer_count(&self) -> usize {
        self.list.iter().map(|it| it.members.len()).sum()
    }

    /// How many flocks are soaring, flushed and at carrion.
    pub fn modes(&self) -> [usize; 3] {
        let mut count = [0; 3];
        for flock in &self.list {
            count[match flock.mode {
                FlockMode::Soaring => 0,
                FlockMode::Flushed { .. } => 1,
                FlockMode::Carrion { .. } => 2,
            }] += 1;
        }
        count
    }
}

/// A kill: where, and when it died. What a scavenger comes to.
#[derive(Clone, Copy, Debug)]
pub struct Kill {
    pub body: Entity,
    pub at: Vec2,
    pub died_at: f32,
}

/// Every kill on the island, from the moment each fell.
#[derive(Resource, Default)]
pub struct Carrion {
    pub kills: Vec<Kill>,
}

/// A gunshot's report going out across the island: it flushes a flock as it
/// reaches it, at the speed of sound, as it moves an animal
/// ([`crate::creatures::behaviour::hear_gunfire`]).
pub struct Report {
    at: Vec2,
    reach: f32,
    out: f32,
    heard: Vec<usize>,
}

/// How hard the vector field bends towards a circle for each radius off it.
const ORBIT_GAIN: f32 = 2.0;
/// How far an eased turn rate catches up on the real one each second, which
/// is what keeps a bank from snapping.
const BANK_EASE: f32 = 3.0;
/// Gravity, for how far a turn banks.
const GRAVITY: f32 = 9.81;
/// How far a flushed flock climbs above where it was, metres.
const FLUSH_CLIMB: f32 = 30.0;
/// How far a flushed flock's next circle is from what flushed it, at least,
/// metres.
const FLUSH_CLEAR: f32 = 300.0;
/// How far from the edge of the world any circle stays, metres.
const WORLD_MARGIN: f32 = 150.0;
/// How far apart two flocks' homes are, at least, metres.
const HOME_APART: f32 = 350.0;
/// The lowest a flyer ever is above the ground right under it, metres: the
/// floor under the clearance, for a hill too steep to climb over in time.
const FLOOR: f32 = 1.5;

/// The heading that flies a circle: straight at it from far outside, round
/// it on it (towards `Vec2::perp` of the way out for a `sense` of +1), and
/// back out to it from inside. Smooth everywhere but the centre.
pub fn orbit_heading(at: Vec2, centre: Vec2, radius: f32, sense: f32) -> Vec2 {
    let offset = at - centre;
    let distance = offset.length();
    if distance < 1e-3 {
        return Vec2::X;
    }
    let out = offset / distance;
    let round = out.perp() * sense.signum();
    let error = (distance - radius) / radius.max(1.0);
    let bend = (ORBIT_GAIN * error).atan();
    (round * bend.cos() - out * bend.sin()).normalize()
}

/// `heading` turned towards `wanted` by no more than `most` radians, and
/// the signed angle turned: positive towards `heading.perp()`.
pub fn turn_towards(heading: Vec2, wanted: Vec2, most: f32) -> (Vec2, f32) {
    let angle = heading.angle_to(wanted);
    if !angle.is_finite() {
        return (heading, 0.0);
    }
    let turn = angle.clamp(-most.abs(), most.abs());
    (Vec2::from_angle(turn).rotate(heading).normalize(), turn)
}

/// The body's rotation for a velocity and a turn rate (radians a second,
/// positive towards the velocity's `perp`): the nose along the flight path,
/// and banked into the turn by as much as the turn needs. The lift leans
/// towards the middle of the circle, which is how anything with wings turns.
/// The body's +Z is forward and +Y its back, as for the animals.
pub fn flight_rotation(velocity: Vec3, turning: f32) -> Quat {
    let forward = velocity.normalize_or(Vec3::Z);
    // The acceleration a turn at this rate needs, towards its middle, held
    // to what a bank of about fifty degrees gives.
    let inward =
        (Vec3::new(-velocity.z, 0.0, velocity.x) * turning).clamp_length_max(GRAVITY * 1.2);
    let lift = (Vec3::Y * GRAVITY + inward).normalize();
    let side = lift.cross(forward).normalize_or(Vec3::X);
    let back = forward.cross(side);
    Quat::from_mat3(&Mat3::from_cols(side, back, forward))
}

/// The highest ground under a circle, or the sea.
pub fn circle_floor(field: &Heightfield, centre: Vec2, radius: f32) -> f32 {
    (0..12)
        .map(|k| centre + Vec2::from_angle(k as f32 / 12.0 * TAU) * radius)
        .chain(std::iter::once(centre))
        .map(|at| field.height_at(at.x, at.y))
        .fold(SEA_LEVEL, f32::max)
}

/// Where a flyer will be `t` seconds on if it holds its speed and its turn
/// (radians a second, positive towards `heading.perp()`): round the arc it
/// is turning on, or straight on if it is not turning. The ground a flyer
/// keeps its clearance over is the ground under this. A straight line ahead
/// of a raven circling 22 m round a kill in a valley ran up the valley's
/// walls, and held the flock 57 m over the kill 40 s after it came, when it
/// was to circle at 16; round the turn, it was down to 26 m in 21 s.
pub fn along_the_turn(here: Vec2, heading: Vec2, speed: f32, turning: f32, t: f32) -> Vec2 {
    let angle = turning * t;
    if angle.abs() < 1e-3 {
        return here + heading * speed * t;
    }
    let radius = speed / turning;
    here + (heading * angle.sin() + heading.perp() * (1.0 - angle.cos())) * radius
}

/// Whether a kind of flyer would circle over `spot`.
pub fn haunt_accepts(field: &Heightfield, haunt: Haunt, spot: Vec2) -> bool {
    let height = field.height_at(spot.x, spot.y);
    let land = height > SEA_LEVEL + 1.0;
    match haunt {
        // The beach and the shallows, either side of the waterline: the sea
        // stays near zero metres from water however far out it is, so the
        // depth keeps it to the shelf.
        Haunt::Coast => {
            height > -20.0 && height < 30.0 && field.coast_distance_at(spot.x, spot.y) < 150.0
        }
        Haunt::Heights => land && height >= field.top_land_altitude(0.3),
        Haunt::Lowland => land && height < field.top_land_altitude(0.15),
        Haunt::Anywhere => land,
    }
}

/// The freshest kill within `range` of `near` that died less than `keeps`
/// seconds before `now`.
pub fn fresh_kill(kills: &[Kill], near: Vec2, range: f32, now: f32, keeps: f32) -> Option<&Kill> {
    kills
        .iter()
        .filter(|it| now - it.died_at < keeps && it.at.distance(near) < range)
        .max_by(|a, b| a.died_at.total_cmp(&b.died_at))
}

/// How near the hunter can come before a flock with this flush distance
/// goes: half as near crouched.
pub fn flush_reach(flush_distance: f32, crouched: bool) -> f32 {
    if crouched {
        flush_distance * 0.5
    } else {
        flush_distance
    }
}

/// How far the outer wing folds back on the upstroke, radians: a bird tucks
/// its hand in, a pterosaur's membrane less.
fn fold_of(wing: Wing) -> f32 {
    match wing {
        Wing::Membrane => 0.25,
        Wing::Feathered { .. } => 0.5,
    }
}

/// A part's rotation off its rest pose, from where its flyer is in a
/// wingbeat and how hard it is flapping. `idle` is the clock, for the head
/// looking about and the tail.
pub fn pose(limb: FlyerLimb, flyer: &Flyer, species: &FlyerSpecies, idle: f32) -> Quat {
    let beat = flyer.phase * TAU;
    let flap = flyer.flapping.clamp(0.0, 1.0);
    let personal = unit(flyer.salt) * TAU;
    match limb {
        // Up is a turn about the body's forward axis, towards +Y for the
        // wing out along +X and the other way for the one along −X.
        FlyerLimb::InnerWing(side) => {
            let lift = species.dihedral + flap * species.flap_swing * beat.sin();
            Quat::from_rotation_z(side.sign() * lift)
        }
        // A little behind the arm, and swept back as it comes up.
        FlyerLimb::OuterWing(side) => {
            let lift =
                species.dihedral * 0.6 + flap * species.flap_swing * 0.8 * (beat - 0.9).sin();
            let fold = flap * fold_of(species.body.wing) * beat.cos().max(0.0);
            Quat::from_rotation_z(side.sign() * lift) * Quat::from_rotation_y(side.sign() * fold)
        }
        FlyerLimb::Head => {
            Quat::from_rotation_y((idle * 0.45 + personal).sin() * 0.22)
                * Quat::from_rotation_x((idle * 0.31 + personal).sin() * 0.06)
        }
        FlyerLimb::Tail => {
            Quat::from_rotation_y((idle * 1.4 + personal).sin() * 0.10 * (1.0 - flap * 0.5))
        }
    }
}

/// Whether a point is far enough inside the world for a circle round it.
fn inside_the_world(spot: Vec2) -> bool {
    let half = WORLD_SIZE * 0.5 - WORLD_MARGIN;
    spot.x.abs() < half && spot.y.abs() < half
}

/// The middle of a flock's next circle: within its kind's roam of home, over
/// the ground it likes, and clear of `away_from` if it was flushed. Hashed
/// from `salt`, so an island's flocks fly the same way every time. If
/// nothing near home suits it, anywhere in range will do, and failing that,
/// home.
fn pick_anchor(
    field: &Heightfield,
    species: &FlyerSpecies,
    home: Vec2,
    salt: u32,
    away_from: Option<Vec2>,
) -> Vec2 {
    for attempt in 0..96u32 {
        let angle = unit(hash3(salt, attempt, 0xA1)) * TAU;
        let distance = unit(hash3(salt, attempt, 0xA2)).sqrt() * species.roam.max(1.0);
        let spot = home + Vec2::from_angle(angle) * distance;
        if !inside_the_world(spot) || away_from.is_some_and(|it| spot.distance(it) < FLUSH_CLEAR) {
            continue;
        }
        if attempt >= 64 || haunt_accepts(field, species.haunt, spot) {
            return spot;
        }
    }
    home
}

/// Where a flock makes its home: hashed points across the island, over the
/// ground its kind likes, kept apart from the other flocks' homes.
fn find_home(
    field: &Heightfield,
    species: &FlyerSpecies,
    salt: u32,
    homes: &[Vec2],
) -> Option<Vec2> {
    for attempt in 0..256u32 {
        let angle = unit(hash3(salt, attempt, 0xB1)) * TAU;
        let distance = unit(hash3(salt, attempt, 0xB2)).sqrt() * WORLD_SIZE * 0.42;
        let spot = Vec2::from_angle(angle) * distance;
        // The spacing gives way late in the search rather than leave a
        // flock with no home on a crowded island.
        let apart = if attempt < 192 { HOME_APART } else { 0.0 };
        if inside_the_world(spot)
            && haunt_accepts(field, species.haunt, spot)
            && homes.iter().all(|it| it.distance(spot) >= apart)
        {
            return Some(spot);
        }
    }
    None
}

impl Flock {
    fn new(kind: usize, home: Vec2, salt: u32) -> Self {
        Self {
            kind,
            home,
            anchor: home,
            radius: 40.0,
            base: 0.0,
            height: 30.0,
            sense: 1.0,
            circling_for: 0.0,
            mode: FlockMode::Soaring,
            members: Vec::new(),
            call_in: 2.0 + unit(hash3(salt, 0xCA11, 0)) * 20.0,
            salt,
            moves: 0,
        }
    }

    /// A new circle to fly: its middle, its size, its height and which way
    /// round, and how long until the next.
    pub fn retarget(
        &mut self,
        field: &Heightfield,
        species: &FlyerSpecies,
        params: &FlyerParams,
        away_from: Option<Vec2>,
    ) {
        self.moves = self.moves.wrapping_add(1);
        let salt = hash3(self.salt, self.moves, 0x5EA7);
        let roll = |k: u32| unit(hash3(salt, k, 0x77));
        self.anchor = pick_anchor(field, species, self.home, salt, away_from);
        let between = |[low, high]: [f32; 2], t: f32| low + (high - low).max(0.0) * t;
        self.radius = between(species.circle, roll(1)).max(species.turn_radius * 1.2);
        self.height = between(species.height, roll(2));
        self.sense = if roll(3) < 0.5 { -1.0 } else { 1.0 };
        self.circling_for = between(params.circling_seconds, roll(4));
        self.base = circle_floor(field, self.anchor, self.radius);
    }

    /// Circle low over a kill.
    fn come_to(&mut self, field: &Heightfield, params: &FlyerParams, kill: &Kill) {
        self.anchor = kill.at;
        self.radius = params.carrion_radius.max(4.0);
        self.height = params.carrion_height;
        self.base = field.height_at(kill.at.x, kill.at.y).max(SEA_LEVEL);
        self.mode = FlockMode::Carrion {
            body: kill.body,
            until: kill.died_at + params.carrion_seconds,
        };
    }
}

/// Build the flocks when the island or what they are made of changes.
#[expect(
    clippy::too_many_arguments,
    reason = "placing flocks reads the island they fly over and the params, and \
              builds their meshes and materials"
)]
pub fn maintain_flyers(
    mut commands: Commands,
    mut flocks: ResMut<Flocks>,
    mut carrion: ResMut<Carrion>,
    params: Res<FlyerParams>,
    terrain: Res<TerrainParams>,
    field: Res<Heightfield>,
    generation: Res<crate::creatures::CreatureGeneration>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // A rebuild despawned every flyer with the rest of the world.
    if flocks.generation != generation.0 {
        flocks.generation = generation.0;
        flocks.list.clear();
        flocks.built_for = None;
        carrion.kills.clear();
    }
    let layout = params.layout(&terrain);
    if flocks.built_for.as_ref() == Some(&layout) {
        return;
    }
    for flock in flocks.list.drain(..) {
        for member in flock.members {
            commands.entity(member).try_despawn();
        }
    }
    flocks.built_for = Some(layout);
    if !params.enabled {
        return;
    }

    let mut homes: Vec<Vec2> = Vec::new();
    for (kind, species) in params.species.iter().enumerate() {
        if !super::flies_over(species.island, terrain.biome) || species.flocks == 0 {
            continue;
        }
        // One set of meshes and one material per kind, shared by the flock.
        let parts = mesh::build(&mut meshes, &species.body);
        let material = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.85,
            ..default()
        });
        for f in 0..species.flocks {
            let salt = hash3(terrain.seed, kind as u32 * 97 + f, 0xF1E5_0001);
            let Some(home) = find_home(&field, species, salt, &homes) else {
                continue;
            };
            homes.push(home);
            let [few, many] = species.flock;
            let (few, many) = (few.max(1), many.max(few).max(1));
            let size =
                (few + (unit(hash3(salt, 1, 0x512E)) * (many - few + 1) as f32) as u32).min(many);
            let mut flock = Flock::new(kind, home, salt);
            flock.retarget(&field, species, &params, None);
            let index = flocks.list.len();
            for member in 0..size {
                let own = hash3(salt, member, 0x3E3B);
                let angle = member as f32 / size as f32 * TAU + unit(own) * 0.8;
                let reach = 0.8 + 0.4 * unit(hash3(own, 1, 0));
                let spread = (species.height[1] - species.height[0]).abs().max(4.0) * 0.15;
                let lift = (unit(hash3(own, 2, 0)) - 0.5) * 2.0 * spread;
                let out = Vec2::from_angle(angle);
                let spot = flock.anchor + out * flock.radius * reach;
                let along = out.perp() * flock.sense;
                let velocity = Vec3::new(along.x, 0.0, along.y) * species.airspeed;
                let at = Vec3::new(spot.x, flock.base + flock.height + lift, spot.y);
                let flyer = Flyer {
                    kind,
                    flock: index,
                    velocity,
                    phase: unit(hash3(own, 3, 0)),
                    flapping: 0.0,
                    reach,
                    lift,
                    turning: 0.0,
                    salt: own,
                };
                flock.members.push(spawn_flyer(
                    &mut commands,
                    &parts,
                    &material,
                    species,
                    at,
                    flyer,
                ));
            }
            flocks.list.push(flock);
        }
    }
    info!(
        "Flyers: {} flocks, {} flyers over the {} island",
        flocks.list.len(),
        flocks.flyer_count(),
        terrain.biome.name()
    );
}

/// One flyer: the body at the root, and the head, the tail and the four wing
/// halves jointed off it.
fn spawn_flyer(
    commands: &mut Commands,
    parts: &mesh::FlyerMeshes,
    material: &Handle<StandardMaterial>,
    species: &FlyerSpecies,
    at: Vec3,
    flyer: Flyer,
) -> Entity {
    let rig = mesh::rig(&species.body);
    let rotation = flight_rotation(flyer.velocity, 0.0);
    let root = commands
        .spawn((
            flyer,
            FlyerPart,
            Mesh3d(parts.body.clone()),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(at).with_rotation(rotation),
            Visibility::default(),
            // On the root only: the rebuild despawns it, and the parts go
            // with it.
            WorldEntity,
        ))
        .id();
    let mut part = |limb: FlyerLimb, parent: Entity, at: Vec3, mesh: &Handle<Mesh>| {
        commands
            .spawn((
                FlyerJoint {
                    limb,
                    rest: Quat::IDENTITY,
                },
                FlyerOf(root),
                FlyerPart,
                ChildOf(parent),
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.clone()),
                Transform::from_translation(at),
            ))
            .id()
    };
    part(FlyerLimb::Head, root, rig.neck, &parts.head);
    if let Some(tail) = &parts.tail {
        part(FlyerLimb::Tail, root, rig.tail, tail);
    }
    for (index, side) in [WingSide::Left, WingSide::Right].into_iter().enumerate() {
        let shoulder = rig.shoulder * Vec3::new(side.sign(), 1.0, 1.0);
        let arm = part(
            FlyerLimb::InnerWing(side),
            root,
            shoulder,
            &parts.inner[index],
        );
        part(
            FlyerLimb::OuterWing(side),
            arm,
            Vec3::X * side.sign() * rig.wrist,
            &parts.outer[index],
        );
    }
    root
}

/// Every kill, from the moment it falls; a capture is asleep, not dead, and
/// is nothing to a raven. A body that is gone is forgotten.
pub fn note_the_dead(
    time: Res<Time>,
    mut carrion: ResMut<Carrion>,
    fallen: Query<(Entity, &Transform, &Body), Added<Body>>,
    bodies: Query<(), With<Body>>,
) {
    for (entity, at, body) in &fallen {
        if !body.captured {
            carrion.kills.push(Kill {
                body: entity,
                at: at.translation.xz(),
                died_at: time.elapsed_secs(),
            });
        }
    }
    carrion.kills.retain(|it| bodies.contains(it.body));
}

/// What each flock does: flush from the hunter or a gunshot's report, come
/// to a fresh kill, settle again, move on to another circle, and call.
#[expect(
    clippy::too_many_arguments,
    reason = "a flock's decisions read the hunter, the shots, the kills and the \
              clock, and the flock's members to know where it is"
)]
pub fn steer_the_flocks(
    time: Res<Time>,
    params: Res<FlyerParams>,
    field: Res<Heightfield>,
    signals: Res<crate::perception::HunterSignals>,
    behaviour: Res<crate::creatures::behaviour::BehaviourParams>,
    audio: Res<crate::audio::AudioParams>,
    carrion: Res<Carrion>,
    hunter: Option<Single<&crate::player::Player>>,
    mut flocks: ResMut<Flocks>,
    mut shots: MessageReader<crate::weapons::Gunshot>,
    mut calls: MessageWriter<FlyerCalled>,
    members: Query<&Transform, With<Flyer>>,
    mut reports: Local<Vec<Report>>,
) {
    let dt = time.delta_secs();
    let now = time.elapsed_secs();
    for shot in shots.read() {
        reports.push(Report {
            at: shot.at.xz(),
            reach: behaviour.gunfire_radius * shot.loudness.max(0.0),
            out: 0.0,
            heard: Vec::new(),
        });
    }
    let travel = audio.speed_of_sound.max(1.0) * dt;
    for report in reports.iter_mut() {
        report.out += travel;
    }
    // The dev camera flying about is nobody: it flushes nothing.
    let hunter_at = (signals.present && !hunter.is_some_and(|it| it.noclip)).then_some(signals.eye);

    for (index, flock) in flocks.list.iter_mut().enumerate() {
        let Some(species) = params.species.get(flock.kind) else {
            continue;
        };
        let positions: Vec<Vec3> = flock
            .members
            .iter()
            .filter_map(|it| members.get(*it).ok())
            .map(|it| it.translation)
            .collect();
        if positions.is_empty() {
            continue;
        }
        let centre = positions.iter().sum::<Vec3>() / positions.len() as f32;

        // What flushes it: the hunter seen close, or heard, or a shot.
        let mut flushed_by = None;
        if let Some(eye) = hunter_at {
            let reach = flush_reach(species.flush_distance, signals.crouched);
            let noise = signals.noise_radius;
            if positions
                .iter()
                .any(|it| it.distance(eye) < reach || it.distance(eye) < noise)
            {
                flushed_by = Some(eye.xz());
            }
        }
        for report in reports.iter_mut() {
            if centre.xz().distance(report.at) <= report.out.min(report.reach)
                && !report.heard.contains(&index)
            {
                report.heard.push(index);
                flushed_by = Some(report.at);
            }
        }
        if let Some(from) = flushed_by {
            if !matches!(flock.mode, FlockMode::Flushed { .. }) {
                // The alarm: a call as it goes.
                flock.call_in = flock.call_in.min(0.3);
            }
            flock.mode = FlockMode::Flushed {
                from,
                left: params.flushed_seconds,
                ceiling: centre.y + FLUSH_CLIMB,
            };
        }

        match flock.mode {
            FlockMode::Flushed {
                from,
                left,
                ceiling,
            } => {
                let left = left - dt;
                if left <= 0.0 {
                    flock.retarget(&field, species, &params, Some(from));
                    flock.mode = FlockMode::Soaring;
                } else {
                    flock.mode = FlockMode::Flushed {
                        from,
                        left,
                        ceiling,
                    };
                }
            }
            FlockMode::Carrion { body, until } => {
                if now > until || !carrion.kills.iter().any(|it| it.body == body) {
                    flock.retarget(&field, species, &params, None);
                    flock.mode = FlockMode::Soaring;
                }
            }
            FlockMode::Soaring => {
                let kill = species
                    .scavenger
                    .then(|| {
                        fresh_kill(
                            &carrion.kills,
                            centre.xz(),
                            params.carrion_range,
                            now,
                            params.carrion_seconds,
                        )
                    })
                    .flatten()
                    .copied();
                if let Some(kill) = kill {
                    flock.come_to(&field, &params, &kill);
                    info!(
                        "Flyers: a flock of {} has found a kill at {:.0}, {:.0}",
                        species.name, kill.at.x, kill.at.y
                    );
                } else {
                    flock.circling_for -= dt;
                    if flock.circling_for <= 0.0 {
                        flock.retarget(&field, species, &params, None);
                    }
                }
            }
        }

        flock.call_in -= dt;
        if flock.call_in <= 0.0 {
            let roll = unit(hash3(flock.salt, flock.moves, (now * 10.0) as u32));
            let busy = match flock.mode {
                FlockMode::Flushed { .. } => 0.25,
                FlockMode::Carrion { .. } => 0.5,
                FlockMode::Soaring => 1.0,
            };
            flock.call_in = species.call_interval.max(1.0) * (0.6 + 0.8 * roll) * busy;
            let caller = positions[(roll * positions.len() as f32) as usize % positions.len()];
            calls.write(FlyerCalled {
                at: caller,
                call: species.call,
                distance: species.call_distance,
            });
        }
    }
    reports.retain(|it| it.out < it.reach);
}

/// Move every flyer: round its flock's circle, or away from what flushed it,
/// turning no faster than it can, at its height above the highest ground
/// round the turn it is in, flapping when it has to climb or hurry and in
/// bouts otherwise.
pub fn fly(
    time: Res<Time>,
    params: Res<FlyerParams>,
    flocks: Res<Flocks>,
    field: Res<Heightfield>,
    mut flyers: Query<(&mut Transform, &mut Flyer)>,
) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    let now = time.elapsed_secs();
    for (mut transform, mut flyer) in &mut flyers {
        let (Some(species), Some(flock)) =
            (params.species.get(flyer.kind), flocks.list.get(flyer.flock))
        else {
            continue;
        };
        let at = transform.translation;
        let here = at.xz();
        let heading = flyer
            .velocity
            .xz()
            .try_normalize()
            .unwrap_or_else(|| (transform.rotation * Vec3::Z).xz().normalize_or(Vec2::X));

        let (wanted, height, hurry) = match flock.mode {
            FlockMode::Flushed { from, ceiling, .. } => (
                (here - from).normalize_or(heading),
                ceiling.max(flock.base + flock.height),
                true,
            ),
            FlockMode::Soaring | FlockMode::Carrion { .. } => (
                orbit_heading(here, flock.anchor, flock.radius * flyer.reach, flock.sense),
                flock.base + flock.height + flyer.lift,
                false,
            ),
        };

        let speed = species.airspeed
            * if hurry { 1.4 } else { 1.0 }
            * (1.0 + 0.06 * (now * 0.37 + unit(flyer.salt) * TAU).sin());
        let most = speed / species.turn_radius.max(1.0) * dt;
        let (heading, turned) = turn_towards(heading, wanted, most.min(1.0));
        flyer.turning += (turned / dt - flyer.turning) * (dt * BANK_EASE).min(1.0);

        // Over the highest ground on the way it is going, by the clearance,
        // whatever the circle asks for — the next twelve seconds of the turn
        // it is in — and climbing hard, wings going, if it is already under
        // that.
        let ground = [0.0, 2.0, 4.5, 8.0, 12.0]
            .iter()
            .map(|t| along_the_turn(here, heading, speed, flyer.turning, *t))
            .map(|it| field.height_at(it.x, it.y))
            .fold(SEA_LEVEL, f32::max);
        let floor = ground + params.clearance;
        let target = height.max(floor);
        let scrambling = at.y < floor;
        let climb = 1.0
            + 2.5 * flyer.flapping
            + if hurry { 1.5 } else { 0.0 }
            + if scrambling { 3.0 } else { 0.0 };
        let want = ((target - at.y) * 0.4).clamp(-2.0, climb);
        let rising = flyer.velocity.y + (want - flyer.velocity.y) * (dt * 1.5).min(1.0);

        let bout = (now * 0.18 + unit(flyer.salt)).fract() < species.flaps;
        let labour = want > 1.0 || hurry || scrambling;
        let flap_to = if bout || labour { 1.0 } else { 0.0 };
        flyer.flapping += (flap_to - flyer.flapping) * (dt * 2.5).min(1.0);
        let beats =
            species.flap_rate * (0.3 + 0.7 * flyer.flapping) * if hurry { 1.3 } else { 1.0 };
        flyer.phase = (flyer.phase + beats * dt).fract();

        flyer.velocity = Vec3::new(heading.x * speed, rising, heading.y * speed);
        let mut next = at + flyer.velocity * dt;
        let under = field.height_at(next.x, next.z).max(SEA_LEVEL);
        next.y = next.y.max(under + FLOOR);
        let half = WORLD_SIZE * 0.5 - 20.0;
        next.x = next.x.clamp(-half, half);
        next.z = next.z.clamp(-half, half);
        transform.translation = next;
        transform.rotation = flight_rotation(flyer.velocity, flyer.turning);
    }
}

/// Pose every wing, head and tail from its flyer's wingbeat.
pub fn beat_the_wings(
    time: Res<Time>,
    params: Res<FlyerParams>,
    flyers: Query<&Flyer>,
    mut joints: Query<(&mut Transform, &FlyerJoint, &FlyerOf)>,
) {
    let idle = time.elapsed_secs_wrapped();
    for (mut transform, joint, owner) in &mut joints {
        let Ok(flyer) = flyers.get(owner.0) else {
            continue;
        };
        let Some(species) = params.species.get(flyer.kind) else {
            continue;
        };
        transform.rotation = joint.rest * pose(joint.limb, flyer, species, idle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The field flies a circle: from far outside straight at it, on it
    /// round it the way `sense` says, and from inside back out to it.
    #[test]
    fn the_orbit_field_flies_a_circle() {
        let centre = Vec2::new(100.0, -40.0);
        let radius = 50.0;
        let far = centre + Vec2::new(600.0, 0.0);
        let heading = orbit_heading(far, centre, radius, 1.0);
        assert!(
            heading.dot(Vec2::NEG_X) > 0.95,
            "from far out it heads {heading}"
        );
        for sense in [1.0, -1.0] {
            let on = centre + Vec2::new(0.0, radius);
            let heading = orbit_heading(on, centre, radius, sense);
            let round = Vec2::Y.perp() * sense;
            assert!(
                heading.dot(round) > 0.99,
                "on the circle it heads {heading}"
            );
        }
        let inside = centre + Vec2::new(radius * 0.3, 0.0);
        let heading = orbit_heading(inside, centre, radius, 1.0);
        assert!(heading.x > 0.3, "from inside it heads {heading}, not out");
        // Followed, it settles on the circle.
        let mut at = far;
        let mut facing = Vec2::Y;
        for _ in 0..4000 {
            let (turned, _) = turn_towards(facing, orbit_heading(at, centre, radius, 1.0), 0.05);
            facing = turned;
            at += facing * 1.0;
        }
        let off = (at.distance(centre) - radius).abs();
        assert!(off < radius * 0.15, "it flies {off:.1} m off its circle");
    }

    /// The way ahead of a turning flyer is round its turn: on the circle the
    /// turn draws, curving the way it turns, and back where it began after
    /// a full turn; straight on when it is not turning.
    #[test]
    fn the_way_ahead_follows_the_turn() {
        let here = Vec2::new(10.0, -5.0);
        let heading = Vec2::new(0.6, 0.8);
        let straight = along_the_turn(here, heading, 9.0, 0.0, 4.0);
        assert!(
            straight.distance(here + heading * 36.0) < 1e-3,
            "{straight}"
        );
        for turning in [0.4f32, -0.4] {
            let radius = 9.0 / turning;
            let middle = here + heading.perp() * radius;
            for t in [1.0, 3.0, 7.0, 12.0] {
                let at = along_the_turn(here, heading, 9.0, turning, t);
                assert!(
                    (at.distance(middle) - radius.abs()).abs() < 1e-3,
                    "{t} s on, {at} is off the circle"
                );
            }
            let soon = along_the_turn(here, heading, 9.0, turning, 0.5) - here;
            assert!(
                soon.dot(heading.perp()) * turning > 0.0,
                "turning {turning}, it curves {soon}"
            );
            let round = along_the_turn(here, heading, 9.0, turning, TAU / turning.abs());
            assert!(round.distance(here) < 1e-2, "a full turn ends at {round}");
        }
    }

    /// A turn is held to what it is allowed, in the right direction, and
    /// reports what it turned.
    #[test]
    fn a_turn_is_held_to_its_rate() {
        let (heading, turned) = turn_towards(Vec2::X, Vec2::Y, 0.1);
        assert!((turned - 0.1).abs() < 1e-5, "turned {turned}");
        assert!((heading.angle_to(Vec2::X) + 0.1).abs() < 1e-4);
        let (heading, turned) = turn_towards(Vec2::X, Vec2::new(1.0, -0.01), 0.5);
        assert!(turned < 0.0 && turned > -0.02, "turned {turned}");
        assert!(heading.dot(Vec2::new(1.0, -0.01).normalize()) > 0.9999);
    }

    /// Flying straight, the back is up and the nose forward; turning, the
    /// back leans towards the middle of the turn, and further the harder it
    /// turns — and a climb puts the nose up.
    #[test]
    fn a_turning_flyer_banks_into_the_turn() {
        let velocity = Vec3::new(10.0, 0.0, 0.0);
        let level = flight_rotation(velocity, 0.0);
        assert!(
            (level * Vec3::Z).dot(Vec3::X) > 0.999,
            "nose along the flight"
        );
        assert!(
            (level * Vec3::Y).dot(Vec3::Y) > 0.999,
            "back up when straight"
        );
        // Turning towards +Z: the middle of the turn is that way.
        let middle = Vec2::new(velocity.x, velocity.z).perp();
        assert!(middle.y > 0.0);
        let gentle = flight_rotation(velocity, 0.2) * Vec3::Y;
        let hard = flight_rotation(velocity, 0.8) * Vec3::Y;
        assert!(gentle.z > 0.05, "the back leans {gentle} in a gentle turn");
        assert!(hard.z > gentle.z, "and further in a hard one: {hard}");
        assert!(hard.y > 0.5, "but never over on its back: {hard}");
        let away = flight_rotation(velocity, -0.5) * Vec3::Y;
        assert!(away.z < -0.05, "turning the other way it leans {away}");
        let climbing = flight_rotation(Vec3::new(10.0, 3.0, 0.0), 0.0) * Vec3::Z;
        assert!(climbing.y > 0.2, "climbing, the nose is at {climbing}");
    }

    /// A scavenger goes to the freshest kill in range that is still worth
    /// it, and none that is too old or too far.
    #[test]
    fn a_scavenger_picks_the_freshest_kill_in_range() {
        let kill = |index: u32, at: Vec2, died_at: f32| Kill {
            body: Entity::from_raw_u32(index).expect("an entity index"),
            at,
            died_at,
        };
        let kills = [
            kill(1, Vec2::new(100.0, 0.0), 10.0),
            kill(2, Vec2::new(200.0, 0.0), 50.0),
            kill(3, Vec2::new(5000.0, 0.0), 90.0),
        ];
        let found = fresh_kill(&kills, Vec2::ZERO, 700.0, 100.0, 600.0).expect("a kill");
        assert_eq!(found.at, Vec2::new(200.0, 0.0), "the freshest in range");
        assert!(
            fresh_kill(&kills, Vec2::ZERO, 700.0, 700.0, 600.0).is_none(),
            "all too old"
        );
        assert!(
            fresh_kill(&kills, Vec2::ZERO, 50.0, 100.0, 600.0).is_none(),
            "all too far"
        );
    }

    /// A crouched hunter can come twice as near.
    #[test]
    fn crouching_halves_the_flush_distance() {
        assert_eq!(flush_reach(40.0, false), 40.0);
        assert_eq!(flush_reach(40.0, true), 20.0);
    }

    /// The wings beat about their glide, the two sides mirrored; a gliding
    /// flyer holds them still at its dihedral; the outer wing folds back
    /// only as it comes up.
    #[test]
    fn the_wings_beat_mirrored_and_hold_still_in_a_glide() {
        let species = FlyerSpecies::raven();
        let mut flyer = Flyer {
            kind: 0,
            flock: 0,
            velocity: Vec3::X,
            phase: 0.25,
            flapping: 1.0,
            reach: 1.0,
            lift: 0.0,
            turning: 0.0,
            salt: 7,
        };
        let tip = |limb: FlyerLimb, flyer: &Flyer| pose(limb, flyer, &species, 0.0) * Vec3::X;
        let left = tip(FlyerLimb::InnerWing(WingSide::Left), &flyer);
        let right =
            pose(FlyerLimb::InnerWing(WingSide::Right), &flyer, &species, 0.0) * Vec3::NEG_X;
        assert!(
            left.y > 0.3,
            "at the top of the beat the left wing is at {left}"
        );
        assert!((left.y - right.y).abs() < 1e-5, "the right is at {right}");
        flyer.phase = 0.75;
        let down = tip(FlyerLimb::InnerWing(WingSide::Left), &flyer);
        assert!(down.y < -0.2, "at the bottom it is at {down}");
        flyer.flapping = 0.0;
        for phase in [0.0, 0.3, 0.6, 0.9] {
            flyer.phase = phase;
            let glide = tip(FlyerLimb::InnerWing(WingSide::Left), &flyer);
            assert!(
                (glide.y - species.dihedral.sin()).abs() < 1e-4,
                "gliding at {phase} it is at {glide}"
            );
        }
        flyer.flapping = 1.0;
        flyer.phase = 0.0;
        let rising = pose(FlyerLimb::OuterWing(WingSide::Left), &flyer, &species, 0.0) * Vec3::X;
        assert!(
            rising.z < -0.2,
            "coming up the hand is swept back: {rising}"
        );
        flyer.phase = 0.5;
        let falling = pose(FlyerLimb::OuterWing(WingSide::Left), &flyer, &species, 0.0) * Vec3::X;
        assert!(falling.z.abs() < 1e-4, "going down it is spread: {falling}");
    }

    /// On a real island every kind finds homes over the ground it likes,
    /// apart from one another, and its circles stay in range of home and
    /// inside the world.
    #[test]
    fn every_flock_finds_a_home_and_circles_where_it_likes() {
        let terrain = TerrainParams::default();
        let field = Heightfield::generate(&terrain);
        let params = FlyerParams::default();
        let mut homes = Vec::new();
        for (kind, species) in params.species.iter().enumerate() {
            for f in 0..species.flocks {
                let salt = hash3(terrain.seed, kind as u32 * 97 + f, 0xF1E5_0001);
                let home = find_home(&field, species, salt, &homes)
                    .unwrap_or_else(|| panic!("{} flock {f} found no home", species.name));
                assert!(
                    haunt_accepts(&field, species.haunt, home),
                    "{} lives over the wrong ground",
                    species.name
                );
                homes.push(home);
                let mut flock = Flock::new(kind, home, salt);
                let mut liked = 0;
                for _ in 0..20 {
                    flock.retarget(&field, species, &params, None);
                    assert!(inside_the_world(flock.anchor), "{}", species.name);
                    assert!(flock.anchor.distance(home) <= species.roam + 1.0);
                    assert!(flock.base >= circle_floor(&field, flock.anchor, flock.radius) - 1e-3);
                    liked += haunt_accepts(&field, species.haunt, flock.anchor) as usize;
                }
                assert!(
                    liked >= 15,
                    "{}: only {liked} of 20 circles it likes",
                    species.name
                );
                // Flushed, it goes well clear of what flushed it.
                flock.retarget(&field, species, &params, Some(home));
                assert!(
                    flock.anchor.distance(home) >= FLUSH_CLEAR || flock.anchor == home,
                    "{} settles {} m from what flushed it",
                    species.name,
                    flock.anchor.distance(home)
                );
            }
        }
    }
}
