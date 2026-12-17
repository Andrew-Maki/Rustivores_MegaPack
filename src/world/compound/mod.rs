//! The walled compounds: where they stand, what they are made of, and who
//! can get where inside them.
//!
//! DESIGN.md, under the islands: **two walled compounds** per island, nominally
//! safe, behind a gate that **leaks because it cycles** — it opens for the
//! hunter and closes slowly, so whatever was close behind them comes in too.
//! A raptor inside hunts you until you reach geometry it cannot follow you
//! onto: **a roof reached by ladder** (`E`, as for a tree) or **a catwalk up a
//! stair too steep for it**. Andrew, 2026-12-11.
//!
//! Two authorities, kept apart on purpose:
//!
//! * **The ground is the heightfield's.** Each compound stands on a square
//!   [`Pad`] levelled into the grid by [`cut_compounds`], the way the volcano
//!   and the lake are cut, so meshing, the player's feet, foliage, creature
//!   placement, the splat map and the minimap all see one level yard without
//!   any of them knowing what a compound is.
//! * **What is built is this module's.** [`Compounds`] holds every wall, the
//!   gate, the building, the roof, the catwalk, its stair and the ladder as
//!   boxes and one ramp, and answers the questions the rest of the game asks
//!   of them: where is the floor under this foot ([`Compounds::floor_under`]),
//!   push this body out of the walls ([`Compounds::push_out`]), does this
//!   line of sight or this round hit anything ([`Compounds::sight_blocked`],
//!   [`Compounds::ray_stops`]), which way through the gate
//!   ([`Compounds::steer_goal`]), and can this animal get at the hunter at all
//!   ([`Compounds::hunter_as_seen`]). Nothing else re-derives a wall.
//!
//! **Body size decides everything a creature may do here**, as DESIGN.md asks
//! ("predator navigation is driven by body-size volume tests"): a [`Body`]
//! passes a gap it is narrower than, takes a stair only if it fits it and the
//! pitch is within the slope it will climb anywhere else on the island, and
//! never climbs a ladder. Nothing about the Velociraptor is special-cased: a
//! roof is safe from it because its bite does not reach three and a half
//! metres up, and an Allosaurus, whose bite does, can still take you off the
//! edge of the same roof.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::creatures::Species;
use crate::creatures::behaviour::Temperament;
use crate::creatures::steering::{Goal, SteeringParams};
use crate::perception::HunterSignals;
use crate::player::PlayerParams;
use crate::util::{hash3, unit};

use super::heightfield::{Heightfield, Pad, TerrainParams, WORLD_SIZE};
use super::volcano::LavaParams;

mod build;
mod ladder;
pub mod panel;
mod selftest;

pub use ladder::LadderClimb;

// ---------------------------------------------------------------------------
// Tunables
// ---------------------------------------------------------------------------

/// Where compounds go and how much ground each one levels. Nested in
/// [`TerrainParams`] because the pads are cut into the heightfield, so a
/// change here is an island rebuild, saved with the terrain, like the volcano.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompoundSiting {
    /// How many per island. DESIGN.md: two.
    pub count: usize,
    /// Whether the glacier island gets them too. Off: DESIGN.md puts them on
    /// the two Mesozoic islands, and the glacier's cold-shelter rules are
    /// their own thing, not yet decided.
    pub on_glacier: bool,
    /// Length of each wall, centre to centre, in metres.
    pub side: f32,
    /// Level ground beyond the walls, so the gate is not opening onto a
    /// slope and the palisade does not stand on a bank.
    pub apron: f32,
    /// Metres over which the levelled ground eases back into the terrain.
    pub blend: f32,
    /// Closest a compound may be to where the hunter lands. Far enough that
    /// the first thing a hunt does is not walk into one.
    pub drop_zone_clearance: f32,
    /// How far from the drop zone a compound would ideally be: a walk, not a
    /// trek. Scored, not required.
    pub preferred_distance: f32,
    /// Closest two compounds may be to each other.
    pub separation: f32,
    /// Distance kept from the volcano's foot, the lava flow, the lake's
    /// shore and the sea, over and above the pad's own size.
    pub hazard_clearance: f32,
    /// Most the ground may rise and fall across the pad before levelling.
    /// These islands are rugged — on the default seed the flattest 44 m
    /// square anywhere suitable still falls 12 m — so this allows a yard cut
    /// into a hillside, with a bank behind it; much more and it is a pit.
    pub max_relief: f32,
}

impl Default for CompoundSiting {
    fn default() -> Self {
        Self {
            count: 2,
            // Andrew, 2026-12-14: on the glacier as well.
            on_glacier: true,
            side: 36.0,
            apron: 6.0,
            blend: 20.0,
            drop_zone_clearance: 260.0,
            preferred_distance: 600.0,
            separation: 450.0,
            hazard_clearance: 60.0,
            max_relief: 24.0,
        }
    }
}

/// What a compound is built of. Baked into meshes and into the collision
/// boxes, so a change rebuilds the compounds — just the compounds, not the
/// island: their ground does not change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompoundShape {
    /// Palisade height. Above a standing hunter's eye, so nothing outside
    /// sees in and nothing inside sees out, except from the catwalk.
    pub wall_height: f32,
    pub wall_thickness: f32,
    /// The gate's opening when fully open. Wide enough for anything that
    /// lives on the islands bar the Brachiosaurus.
    pub gate_width: f32,
    /// The building: across, deep, and the height of its flat roof.
    pub building_width: f32,
    pub building_depth: f32,
    /// The roof. Out of a Velociraptor's reach (hip 0.58 m plus a 1 m bite)
    /// by nearly two metres; inside an Allosaurus's (2 m plus 3.2 m) near
    /// the edge, which is the point: a roof is a refuge from small things.
    pub roof_height: f32,
    /// The catwalk along the back wall: deck height, width and length.
    /// High enough that a raptor below cannot reach the hunter's feet, low
    /// enough that a hunter on it sees over the wall.
    pub catwalk_height: f32,
    pub catwalk_width: f32,
    pub catwalk_length: f32,
    /// The stair up to it. Steeper than any slope an animal will take
    /// ([`SteeringParams::max_steepness`], about 46°), which is what makes it
    /// a human's stair: the same rule that keeps animals off cliffs keeps them
    /// off it, and turning this below that angle lets them up.
    pub stair_pitch_degrees: f32,
    pub stair_width: f32,
}

impl Default for CompoundShape {
    fn default() -> Self {
        Self {
            wall_height: 4.0,
            wall_thickness: 0.6,
            gate_width: 4.0,
            building_width: 9.0,
            building_depth: 7.0,
            roof_height: 3.4,
            catwalk_height: 2.7,
            catwalk_width: 1.4,
            catwalk_length: 15.0,
            stair_pitch_degrees: 55.0,
            stair_width: 0.9,
        }
    }
}

/// The compounds' live tunables, and the structural [`CompoundShape`].
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompoundParams {
    pub shape: CompoundShape,
    // --- The gate ---
    /// How close the hunter has to come to the gate, inside or out, for it to
    /// open. It opens for the hunter and nothing else.
    pub gate_trigger: f32,
    /// Seconds from shut to fully open.
    pub gate_open_seconds: f32,
    /// Seconds it stays fully open once the hunter has moved off.
    pub gate_hold_seconds: f32,
    /// Seconds from fully open to shut. **Slow on purpose**: this is the
    /// leak. Anything within a stalk of the hunter's heels comes in with
    /// them, and how close they let it get is up to them.
    pub gate_close_seconds: f32,
    // --- The ladder ---
    /// How close to the ladder, at the foot or at the top, `E` reaches it.
    pub ladder_reach: f32,
    /// Seconds to climb it, up or down. Exposed while on it, like a trunk.
    pub ladder_seconds: f32,
    // --- Bodies ---
    /// Spare width a body needs to get through a gap or up a stair, over its
    /// own width.
    pub body_clearance: f32,
    /// How far ahead creature steering looks for walls.
    pub wall_probe: f32,
    /// How hard steering avoids a heading into a wall, against the goal's
    /// pull of 10 and water's 40.
    pub wall_penalty: f32,
    // --- Making sure a raptor comes ---
    /// Put a pack hunter (the Velociraptor, on a tropical island) on every
    /// rolled island with compounds, in place of one of its predators.
    pub ensure_pack: bool,
    /// Make every pack hunter's territory start near a compound, so packs
    /// roam past the gates and incursions actually happen.
    pub packs_haunt: bool,
    /// How far outside a compound's cleared ground a haunting pack is put.
    pub haunt_distance: f32,
}

impl Default for CompoundParams {
    fn default() -> Self {
        Self {
            shape: CompoundShape::default(),
            gate_trigger: 5.0,
            gate_open_seconds: 2.0,
            gate_hold_seconds: 3.0,
            gate_close_seconds: 9.0,
            ladder_reach: 1.4,
            ladder_seconds: 2.2,
            body_clearance: 0.1,
            wall_probe: 6.0,
            wall_penalty: 60.0,
            ensure_pack: true,
            packs_haunt: true,
            haunt_distance: 90.0,
        }
    }
}

// ---------------------------------------------------------------------------
// Siting
// ---------------------------------------------------------------------------

/// Choose the compounds' pads for this island and cut them into the
/// heightfield. Returns how many were placed.
///
/// Run by the world builder after the drop zone is found and before anything
/// is meshed or scattered. **Not inside [`Heightfield::generate`]**, unlike
/// the volcano, because it has to know where the lava will run, and the flow
/// is traced from [`LavaParams`] that the terrain does not carry. Tracing it
/// here, before any pad exists, and keeping well clear of its course means
/// the flow traced again later over the finished ground is the same flow.
pub fn cut_compounds(
    field: &mut Heightfield,
    terrain: &TerrainParams,
    lava: &LavaParams,
    drop_zone: Vec3,
) -> usize {
    let pads = site_compounds(field, terrain, lava, drop_zone);
    for pad in &pads {
        field.cut_pad(*pad);
    }
    if !pads.is_empty() {
        field.finish_pads(terrain);
    }
    for pad in &pads {
        info!(
            "Compound at {:.0}, {:.0} on ground levelled to {:.1} m, {:.0} m from the drop zone",
            pad.centre.x,
            pad.centre.y,
            pad.level,
            pad.centre.distance(drop_zone.xz()),
        );
    }
    if pads.len() < terrain.compounds.count && wants_compounds(terrain) {
        warn!(
            "Only {} of {} compounds found room on island {}",
            pads.len(),
            terrain.compounds.count,
            terrain.seed
        );
    }
    pads.len()
}

/// Both dinosaur islands have their compounds (DESIGN.md, "two walled
/// compounds" each); the glacier only if its checkbox says so.
fn wants_compounds(terrain: &TerrainParams) -> bool {
    terrain.compounds.count > 0 && (terrain.biome.is_mesozoic() || terrain.compounds.on_glacier)
}

/// Where the compounds would go, without cutting anything. Pure, and hashed
/// from the seed, so an island always has its compounds in the same places.
///
/// Scored rather than filtered beyond a few hard rules, for the reason the
/// volcano's siting gives: on a procedural island any fixed set of
/// thresholds either rejects every candidate on some seeds or accepts poor
/// ones on others. The hard rules are the ones the design names — dry land,
/// away from the drop zone, the volcano, the lava, the lake and the sea, and
/// apart from each other. After that the flattest ground at about a walk
/// from the drop zone wins.
pub fn site_compounds(
    field: &Heightfield,
    terrain: &TerrainParams,
    lava: &LavaParams,
    drop_zone: Vec3,
) -> Vec<Pad> {
    let siting = &terrain.compounds;
    if !wants_compounds(terrain) {
        return Vec::new();
    }

    let half = siting.side * 0.5 + siting.apron;
    let outer = half + siting.blend;
    // The corner of the square, which is as far as it reaches.
    let corner = outer * std::f32::consts::SQRT_2;
    let flow: Vec<(Vec2, f32)> = field
        .volcano()
        .and_then(|site| super::volcano::trace_flow(field, site, lava))
        .map(|trace| {
            trace
                .steps
                .iter()
                .map(|step| (step.centre, step.width))
                .collect()
        })
        .unwrap_or_default();
    let drop = drop_zone.xz();

    let mut scored: Vec<(f32, Pad)> = Vec::new();
    for attempt in 0..1500u32 {
        let angle = unit(hash3(terrain.seed, attempt, 0xC0A1_0001)) * std::f32::consts::TAU;
        let distance = WORLD_SIZE * (0.04 + 0.38 * unit(hash3(terrain.seed, attempt, 0xC0A1_0002)));
        let centre = Vec2::from_angle(angle) * distance;

        if centre.distance(drop) < siting.drop_zone_clearance + corner {
            continue;
        }
        if let Some(volcano) = field.volcano()
            && centre.distance(volcano.center) < volcano.radius + corner + siting.hazard_clearance
        {
            continue;
        }
        if let Some(lake) = field.lake()
            && centre.distance(lake.center) < lake.radius + corner + siting.hazard_clearance
        {
            continue;
        }
        if flow
            .iter()
            .any(|&(at, width)| at.distance(centre) < corner + width + siting.hazard_clearance)
        {
            continue;
        }
        if field.coast_distance_at(centre.x, centre.y) < corner + siting.hazard_clearance {
            continue;
        }

        // The ground under the level square, and dry land under the blend.
        let mut low = f32::MAX;
        let mut high = f32::MIN;
        let mut total = 0.0;
        let mut samples = 0.0;
        let steps = (outer / 4.0).ceil() as i32;
        let mut dry = true;
        for j in -steps..=steps {
            for i in -steps..=steps {
                let offset = Vec2::new(i as f32, j as f32) * (outer / steps as f32);
                let at = centre + offset;
                let h = field.height_at(at.x, at.y);
                if h < 4.0 {
                    dry = false;
                }
                if offset.x.abs() <= half && offset.y.abs() <= half {
                    low = low.min(h);
                    high = high.max(h);
                    total += h;
                    samples += 1.0;
                }
            }
        }
        if !dry || samples == 0.0 {
            continue;
        }
        let relief = high - low;
        if relief > siting.max_relief {
            continue;
        }

        let level = (total / samples * 10.0).round() / 10.0;
        let score = -relief - (centre.distance(drop) - siting.preferred_distance).abs() * 0.01;
        scored.push((
            score,
            Pad {
                centre,
                half,
                blend: siting.blend,
                level,
            },
        ));
    }

    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut chosen: Vec<Pad> = Vec::new();
    for (_, pad) in scored {
        if chosen.len() >= siting.count {
            break;
        }
        if chosen
            .iter()
            .all(|other| other.centre.distance(pad.centre) >= siting.separation)
        {
            chosen.push(pad);
        }
    }
    chosen
}

/// Which way a compound faces: its gate looks towards the drop zone, along
/// whichever axis is nearer, so the hunter walking from the landing comes up
/// to the gate rather than round the back. Returns the inward direction, from
/// the gate into the yard.
pub fn inward_from(centre: Vec2, drop_zone: Vec2) -> Vec2 {
    let out = drop_zone - centre;
    if out.x.abs() >= out.y.abs() {
        Vec2::new(-out.x.signum(), 0.0)
    } else {
        Vec2::new(0.0, -out.y.signum())
    }
}

// ---------------------------------------------------------------------------
// Bodies
// ---------------------------------------------------------------------------

/// What a body needs of the compound to go somewhere: how wide and tall it
/// is, how high it can step, how far up it can bite, the steepest ground it
/// will take, and whether it has hands.
///
/// Every rule about who gets where reads this and nothing else — DESIGN.md's
/// "body-size volume tests". Built from a [`Species`] for an animal and from
/// [`PlayerParams`] for the hunter, so tuning either moves the rules.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// Radius of its footprint. For an animal, the hips: a long tail and
    /// neck are not tested against walls.
    pub radius: f32,
    /// Top of it, above its feet.
    pub height: f32,
    /// Highest ledge it walks straight up onto.
    pub step: f32,
    /// Hip height, which is where an animal's bite is measured from.
    pub hip: f32,
    /// How far it bites.
    pub reach: f32,
    /// Steepest ground it will take, as the normal's deviation from vertical
    /// — steering's own measure.
    pub max_steepness: f32,
    /// Hands: ladders, and any stair at all.
    pub climbs: bool,
}

impl Body {
    /// The hunter: about a shoulder's width, eye height plus the top of the
    /// head, a stair tread of a step, and hands.
    pub fn hunter(params: &PlayerParams) -> Self {
        Self {
            radius: 0.3,
            height: params.stand_eye_height + 0.15,
            step: 0.45,
            hip: 0.0,
            reach: 0.0,
            max_steepness: 1.0,
            climbs: true,
        }
    }

    /// An animal, from its own numbers. The footprint is the torso and the
    /// legs splayed under it — half again the torso's radius — and never
    /// thinner than a small animal's legs actually are.
    pub fn of(species: &Species, steering: &SteeringParams) -> Self {
        let radius = (species.body_radius * 1.5).max(0.2);
        Self {
            radius,
            height: species.eye_height().max(species.leg_length + radius),
            step: (species.leg_length * 0.5).clamp(0.2, 0.6),
            hip: species.leg_length,
            reach: species.strike_reach,
            max_steepness: steering.max_steepness,
            climbs: false,
        }
    }

    pub fn width(&self) -> f32 {
        self.radius * 2.0
    }

    /// Whether it gets through a gap this wide.
    pub fn fits(&self, gap: f32, clearance: f32) -> bool {
        self.width() + clearance <= gap
    }

    /// Whether it can go up a stair: anything with hands, or an animal that
    /// fits between the stringers on a pitch no steeper than the ground it
    /// will walk anywhere else.
    pub fn takes_stair(&self, stair: &Ramp, clearance: f32) -> bool {
        self.climbs
            || (self.fits(stair.width, clearance) && 1.0 - stair.pitch.cos() <= self.max_steepness)
    }
}

/// Whether a species hunts in packs: dangerous, and more than one at a time.
/// The Velociraptor on the tropical island, the dire wolf on the glacier —
/// read off the species, not its name.
pub fn hunts_in_packs(species: &Species) -> bool {
    species.temperament == Temperament::Dangerous && species.group[1] >= 2
}

// ---------------------------------------------------------------------------
// The geometry
// ---------------------------------------------------------------------------

/// Who can stand on top of something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Only something with hands: a roof, a wall, a rail.
    Climbers,
    /// Whatever can take the stair: the catwalk.
    Stairs,
}

/// A solid box, world-aligned. Every wall, post, deck and roof is one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solid {
    pub min: Vec3,
    pub max: Vec3,
    pub top: Reach,
}

impl Solid {
    fn overlaps_height(&self, low: f32, high: f32) -> bool {
        self.max.y > low && self.min.y < high
    }

    fn contains_xz(&self, at: Vec2) -> bool {
        at.x >= self.min.x && at.x <= self.max.x && at.y >= self.min.z && at.y <= self.max.z
    }

    /// How far a point inside the footprint is from its nearest edge.
    fn edge_distance(&self, at: Vec2) -> f32 {
        (at.x - self.min.x)
            .min(self.max.x - at.x)
            .min(at.y - self.min.z)
            .min(self.max.z - at.y)
            .max(0.0)
    }

    /// Move a circle out of the footprint, if it overlaps it.
    fn push_circle(&self, at: Vec2, radius: f32) -> Vec2 {
        push_out_of_rect(
            at,
            radius,
            Vec2::new(self.min.x, self.min.z),
            Vec2::new(self.max.x, self.max.z),
        )
    }

    /// Distance along a ray to where it enters the box, slab method.
    fn ray_enters(&self, origin: Vec3, dir: Vec3, range: f32) -> Option<f32> {
        let mut near = 0.0f32;
        let mut far = range;
        for axis in 0..3 {
            let (o, d, lo, hi) = (origin[axis], dir[axis], self.min[axis], self.max[axis]);
            if d.abs() < 1e-8 {
                if o < lo || o > hi {
                    return None;
                }
                continue;
            }
            let (mut t0, mut t1) = ((lo - o) / d, (hi - o) / d);
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            near = near.max(t0);
            far = far.min(t1);
            if near > far {
                return None;
            }
        }
        Some(near)
    }
}

/// Push a circle out of a rectangle: along the shorter way out if its centre
/// is inside, or straight away from the nearest point if only its edge is.
fn push_out_of_rect(at: Vec2, radius: f32, min: Vec2, max: Vec2) -> Vec2 {
    let nearest = at.clamp(min, max);
    let off = at - nearest;
    if off != Vec2::ZERO {
        let d = off.length();
        if d >= radius {
            return at;
        }
        return nearest + off / d * radius;
    }
    // Centre inside: out through the nearest side.
    let exits = [
        (at.x - min.x, Vec2::new(min.x - radius, at.y)),
        (max.x - at.x, Vec2::new(max.x + radius, at.y)),
        (at.y - min.y, Vec2::new(at.x, min.y - radius)),
        (max.y - at.y, Vec2::new(at.x, max.y + radius)),
    ];
    exits
        .iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(at, |exit| exit.1)
}

/// The stair: a sloped surface over a rectangle, rising along one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    pub min: Vec2,
    pub max: Vec2,
    /// Height at the foot and at the head.
    pub low: f32,
    pub high: f32,
    /// Unit, world-aligned: the way up.
    pub rise: Vec2,
    pub width: f32,
    /// Radians from level.
    pub pitch: f32,
}

impl Ramp {
    fn contains(&self, at: Vec2) -> bool {
        at.cmpge(self.min).all() && at.cmple(self.max).all()
    }

    /// The tread height at a point over it.
    pub fn height_at(&self, at: Vec2) -> f32 {
        // Distance up the run from whichever end is the foot.
        let start = if self.rise.x + self.rise.y > 0.0 {
            self.min
        } else {
            self.max
        };
        let run = (self.max - self.min).dot(self.rise.abs());
        let along = ((at - start).dot(self.rise) / run.max(0.01)).clamp(0.0, 1.0);
        self.low + (self.high - self.low) * along
    }

    fn as_solid(&self) -> Solid {
        Solid {
            min: Vec3::new(self.min.x, self.low, self.min.y),
            max: Vec3::new(self.max.x, self.high, self.max.y),
            top: Reach::Stairs,
        }
    }

    fn edge_distance(&self, at: Vec2) -> f32 {
        (at - self.min).min(self.max - at).min_element().max(0.0)
    }
}

/// How far out from the gate the approach points stand, either side.
const GATE_APPROACH: f32 = 3.0;

/// The gate: an opening in the front wall and a door that slides across it,
/// behind the wall on the inside.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gate {
    /// Middle of the opening, on the wall's centreline.
    pub centre: Vec2,
    /// Along the wall, the way the door slides open.
    pub across: Vec2,
    /// Into the yard.
    pub inward: Vec2,
    pub width: f32,
    pub level: f32,
    pub height: f32,
    /// How far the door overlaps the wall either side when shut.
    pub overlap: f32,
    pub door_thickness: f32,
    /// Distance from the wall's centreline to the door's outer face.
    pub door_offset: f32,
    /// 0 shut, 1 fully open.
    pub open: f32,
    /// Running open, whether or not the hunter is still there.
    pub opening: bool,
    /// Seconds fully open with nobody at it.
    pub held_for: f32,
}

impl Gate {
    /// One frame of the cycle, as a pure state change: it **opens for the
    /// hunter**, all the way once started, **holds** for a while once they
    /// have gone, then **closes slowly** — and opens again if they come back
    /// while it is closing. That slow close is the leak.
    pub fn advance(&mut self, hunter_near: bool, dt: f32, params: &CompoundParams) {
        if hunter_near {
            self.held_for = 0.0;
            if self.open < 1.0 {
                self.opening = true;
            }
        }
        if self.opening {
            self.open += dt / params.gate_open_seconds.max(0.05);
            if self.open >= 1.0 {
                self.open = 1.0;
                self.opening = false;
            }
            return;
        }
        if self.open <= 0.0 || hunter_near {
            return;
        }
        if self.held_for < params.gate_hold_seconds {
            self.held_for += dt;
            return;
        }
        self.open = (self.open - dt / params.gate_close_seconds.max(0.05)).max(0.0);
    }

    /// How far the door has slid.
    fn slid(&self) -> f32 {
        self.open.clamp(0.0, 1.0) * (self.width + self.overlap)
    }

    /// Width of the gap the door has left.
    pub fn gap(&self) -> f32 {
        (self.slid() - self.overlap).clamp(0.0, self.width)
    }

    /// Whether a body gets through it as it stands.
    pub fn lets_through(&self, body: &Body, clearance: f32) -> bool {
        body.fits(self.gap(), clearance)
    }

    /// Middle of the gap, along the wall from the gate's centre. The
    /// gate's centre itself while it is shut.
    fn gap_middle(&self) -> f32 {
        let gap = self.gap();
        if gap <= 0.0 {
            0.0
        } else {
            -self.width * 0.5 + gap * 0.5
        }
    }

    /// Standing just outside the gap, and just inside it.
    pub fn outer(&self) -> Vec2 {
        self.centre + self.across * self.gap_middle() - self.inward * GATE_APPROACH
    }

    pub fn inner(&self) -> Vec2 {
        self.centre + self.across * self.gap_middle() + self.inward * GATE_APPROACH
    }

    /// Whether a point is in the passage through the gap or just either side
    /// of it, where the way on is straight through.
    fn in_the_passage(&self, at: Vec2) -> bool {
        let rel = at - self.centre;
        let along = rel.dot(self.across) - self.gap_middle();
        let depth = rel.dot(self.inward);
        along.abs() < self.gap() * 0.5 + 0.3 && depth.abs() <= GATE_APPROACH + 0.5
    }

    /// The door as it stands, as a solid.
    pub fn door(&self) -> Solid {
        let mid = self.centre
            + self.across * self.slid()
            + self.inward * (self.door_offset + self.door_thickness * 0.5);
        let half_along = self.width * 0.5 + self.overlap;
        let extent =
            self.across.abs() * half_along + self.inward.abs() * (self.door_thickness * 0.5);
        Solid {
            min: Vec3::new(mid.x - extent.x, self.level - 0.3, mid.y - extent.y),
            max: Vec3::new(mid.x + extent.x, self.level + self.height, mid.y + extent.y),
            top: Reach::Climbers,
        }
    }

    /// Where the door's centre is when shut, for the mesh.
    fn closed_centre(&self) -> Vec2 {
        self.centre + self.inward * (self.door_offset + self.door_thickness * 0.5)
    }
}

/// The ladder up the building to the roof.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ladder {
    /// Where the hunter stands at the foot.
    pub foot: Vec2,
    /// Where they are while on it, against the wall.
    pub on: Vec2,
    /// Where they step off onto the roof.
    pub top: Vec2,
    pub bottom: f32,
    pub roof: f32,
    /// Out of the wall it is fixed to.
    pub out: Vec2,
}

/// One compound: walls, gate, building, catwalk, stair and ladder.
#[derive(Clone, Debug, PartialEq)]
pub struct Compound {
    pub centre: Vec2,
    pub level: f32,
    /// Half the side, to the walls' centrelines.
    pub half: f32,
    pub wall_thickness: f32,
    pub wall_height: f32,
    pub inward: Vec2,
    pub across: Vec2,
    /// Everything that does not move.
    pub solids: Vec<Solid>,
    pub stair: Ramp,
    pub gate: Gate,
    pub ladder: Ladder,
    /// The building's footprint, for the minimap and the self-tests.
    pub building: Solid,
    /// The catwalk's deck.
    pub deck: Solid,
}

impl Compound {
    /// Lay a compound out on a pad, gate towards `inward`'s opposite.
    ///
    /// Written in the compound's own frame — `a` along the gate wall, `n`
    /// from the gate inwards — and turned into world boxes as it goes. The
    /// four facings are quarter turns, so every box stays world-aligned and
    /// every test against one stays an interval test.
    pub fn lay_out(pad: &Pad, half: f32, inward: Vec2, shape: &CompoundShape) -> Self {
        let across = Vec2::new(inward.y, -inward.x);
        let centre = pad.centre;
        let level = pad.level;
        let t = shape.wall_thickness;
        let height = shape.wall_height;
        let gate_half = shape.gate_width * 0.5;
        let inner = half - t * 0.5;

        // A box from a rectangle in the compound's frame.
        let block = |a0: f32, a1: f32, n0: f32, n1: f32, y0: f32, y1: f32, top: Reach| {
            let p = centre + across * a0 + inward * n0;
            let q = centre + across * a1 + inward * n1;
            let (min, max) = (p.min(q), p.max(q));
            Solid {
                min: Vec3::new(min.x, level + y0, min.y),
                max: Vec3::new(max.x, level + y1, max.y),
                top,
            }
        };

        let mut solids = Vec::new();
        // The palisade, sunk a little into the ground so no edge of the
        // terrain mesh can show a gap under it.
        let (outer_edge, inner_edge) = (half + t * 0.5, half - t * 0.5);
        let wall = |a0, a1, n0, n1| block(a0, a1, n0, n1, -1.0, height, Reach::Climbers);
        solids.push(wall(-outer_edge, outer_edge, inner_edge, outer_edge));
        solids.push(wall(-outer_edge, -inner_edge, -outer_edge, outer_edge));
        solids.push(wall(inner_edge, outer_edge, -outer_edge, outer_edge));
        solids.push(wall(-outer_edge, -gate_half, -outer_edge, -inner_edge));
        solids.push(wall(gate_half, outer_edge, -outer_edge, -inner_edge));
        // The gate posts, taller than the wall so the gate reads from afar.
        for side in [-1.0, 1.0] {
            let a = side * (gate_half + 0.3);
            solids.push(block(
                a - 0.3,
                a + 0.3,
                -outer_edge - 0.1,
                -inner_edge + 0.1,
                -1.0,
                height + 0.8,
                Reach::Climbers,
            ));
        }

        // The building, on the left of the yard, clear of the walls.
        let b0 = -inner + 2.0;
        let b1 = b0 + shape.building_width;
        let (bn0, bn1) = (-2.0, -2.0 + shape.building_depth);
        let roof = shape.roof_height;
        solids.push(block(b0, b1, bn0, bn1, -0.5, roof - 0.25, Reach::Climbers));
        // The roof slab, overhanging a little.
        let building = block(
            b0 - 0.3,
            b1 + 0.3,
            bn0 - 0.3,
            bn1 + 0.3,
            roof - 0.25,
            roof,
            Reach::Climbers,
        );
        solids.push(building);

        // The ladder, on the building's face towards the yard.
        let ladder_n = bn0 + shape.building_depth * 0.6;
        let face = centre + across * b1 + inward * ladder_n;
        let ladder = Ladder {
            foot: face + across * 0.8,
            on: face + across * 0.45,
            top: face - across * 1.0,
            bottom: level,
            roof: level + roof,
            out: across,
        };

        // The catwalk along the back wall, on the right, against the wall.
        let deck_height = shape.catwalk_height;
        let (c0, c1) = (inner - shape.catwalk_length.min(inner * 2.0 - 1.0), inner);
        let (cn0, cn1) = (inner - shape.catwalk_width, inner);
        let deck = block(
            c0,
            c1,
            cn0,
            cn1,
            deck_height - 0.15,
            deck_height,
            Reach::Stairs,
        );
        solids.push(deck);
        // Posts under the deck's inner edge.
        let posts = ((c1 - c0) / 3.0).ceil().max(1.0) as usize;
        for i in 0..=posts {
            let a = c0 + 0.1 + (c1 - c0 - 0.2) * i as f32 / posts as f32;
            solids.push(block(
                a - 0.08,
                a + 0.08,
                cn0,
                cn0 + 0.16,
                -0.3,
                deck_height - 0.15,
                Reach::Climbers,
            ));
        }

        // The stair, rising towards the wall at the catwalk's near end.
        let pitch = shape.stair_pitch_degrees.clamp(10.0, 80.0).to_radians();
        let run = deck_height / pitch.tan();
        let (s0, s1) = (c0 + 0.3, c0 + 0.3 + shape.stair_width);
        let p = centre + across * s0 + inward * (cn0 - run);
        let q = centre + across * s1 + inward * cn0;
        let stair = Ramp {
            min: p.min(q),
            max: p.max(q),
            low: level,
            high: level + deck_height,
            rise: inward,
            width: shape.stair_width,
            pitch,
        };
        // Its stringers, which keep a hunter on it and an animal off its
        // sides.
        for (a0, a1) in [(s0 - 0.08, s0), (s1, s1 + 0.08)] {
            solids.push(block(
                a0,
                a1,
                cn0 - run,
                cn0,
                0.0,
                deck_height + 0.9,
                Reach::Climbers,
            ));
        }
        // The handrail along the deck's open edge, broken where the stair
        // arrives, and across the deck's near end.
        solids.push(block(
            s1 + 0.1,
            c1,
            cn0,
            cn0 + 0.08,
            deck_height,
            deck_height + 1.0,
            Reach::Climbers,
        ));
        solids.push(block(
            c0,
            c0 + 0.08,
            cn0,
            cn1,
            deck_height,
            deck_height + 1.0,
            Reach::Climbers,
        ));

        let gate = Gate {
            centre: centre - inward * half,
            across,
            inward,
            width: shape.gate_width,
            level,
            height: height - 0.2,
            overlap: 0.3,
            door_thickness: 0.25,
            door_offset: t * 0.5 + 0.03,
            open: 0.0,
            opening: false,
            held_for: 0.0,
        };

        Self {
            centre,
            level,
            half,
            wall_thickness: t,
            wall_height: height,
            inward,
            across,
            solids,
            stair,
            gate,
            ladder,
            building,
            deck,
        }
    }

    /// Whether a point is inside the walls.
    pub fn inside(&self, at: Vec2) -> bool {
        let rel = at - self.centre;
        let inner = self.half - self.wall_thickness * 0.5;
        rel.x.abs() < inner && rel.y.abs() < inner
    }

    /// Every solid, with the door as it stands.
    fn each_solid(&self) -> impl Iterator<Item = Solid> + '_ {
        self.solids
            .iter()
            .copied()
            .chain(std::iter::once(self.gate.door()))
    }

    /// Whether anything here is near enough to matter.
    fn near(&self, at: Vec2, margin: f32) -> bool {
        let rel = (at - self.centre).abs();
        rel.x.max(rel.y) < self.half + self.wall_thickness + margin
    }
}

/// Every compound on the island: **the one authority on what is built.**
#[derive(Resource, Default)]
pub struct Compounds {
    pub sites: Vec<Compound>,
    /// What the sites were laid out from, so they are rebuilt only when it
    /// changes.
    built_from: Option<(Vec<Pad>, CompoundShape, Vec2)>,
}

/// Which way through the gates a creature should go to reach somewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Route {
    /// Same side of every wall: straight there.
    Direct,
    /// Through a gate, by way of this point.
    Via(Vec2),
    /// Behind a gate this body cannot get through as it stands: wait here.
    Blocked(Vec2),
}

impl Compounds {
    /// Lay every compound out afresh, gates shut.
    pub fn lay_out(pads: &[Pad], shape: &CompoundShape, drop_zone: Vec2, side: f32) -> Self {
        let sites = pads
            .iter()
            .map(|pad| {
                Compound::lay_out(pad, side * 0.5, inward_from(pad.centre, drop_zone), shape)
            })
            .collect();
        Self {
            sites,
            built_from: Some((pads.to_vec(), shape.clone(), drop_zone)),
        }
    }

    /// Which compound a point is inside the walls of.
    pub fn inside(&self, at: Vec2) -> Option<usize> {
        self.sites.iter().position(|site| site.inside(at))
    }

    fn near<'a>(&'a self, at: Vec2, margin: f32) -> impl Iterator<Item = &'a Compound> + 'a {
        self.sites.iter().filter(move |site| site.near(at, margin))
    }

    /// The floor under a foot: the highest built surface at this point that
    /// is no more than a step above the foot, if there is one. The caller
    /// takes the higher of this and the heightfield's ground.
    ///
    /// The stair counts only for a body that [`takes_stair`](Body::takes_stair):
    /// for anything else it is in the way, not underfoot.
    pub fn floor_under(&self, at: Vec2, feet: f32, body: &Body, clearance: f32) -> Option<f32> {
        let mut best: Option<f32> = None;
        let ceiling = feet + body.step;
        for site in self.near(at, 1.0) {
            for solid in site.each_solid() {
                if solid.contains_xz(at) && solid.max.y <= ceiling {
                    best = Some(best.map_or(solid.max.y, |b| b.max(solid.max.y)));
                }
            }
            if site.stair.contains(at) && body.takes_stair(&site.stair, clearance) {
                let h = site.stair.height_at(at);
                if h <= ceiling {
                    best = Some(best.map_or(h, |b| b.max(h)));
                }
            }
        }
        best
    }

    /// Push a body standing at `at` with its feet at `feet` out of anything
    /// it would be inside. Only what its height overlaps counts: walking
    /// under the catwalk is allowed, walking through the wall is not.
    pub fn push_out(&self, at: Vec2, feet: f32, body: &Body, clearance: f32) -> Vec2 {
        let (low, high) = (feet + body.step, feet + body.height);
        let mut at = at;
        // Twice, for corners where one push lands in a neighbour.
        for _ in 0..2 {
            for site in self.near(at, body.radius + 1.0) {
                for solid in site.each_solid() {
                    if solid.overlaps_height(low, high) {
                        at = solid.push_circle(at, body.radius);
                    }
                }
                let stair = &site.stair;
                if body.takes_stair(stair, clearance) {
                    // On it, it is a floor. Under it, from the side or the
                    // high end, it is a ceiling to walk into.
                    if stair.contains(at) && stair.height_at(at) > low && stair.height_at(at) < high
                    {
                        at = stair.as_solid().push_circle(at, body.radius);
                    }
                } else if stair.as_solid().overlaps_height(low, high) {
                    at = stair.as_solid().push_circle(at, body.radius);
                }
            }
        }
        at
    }

    /// Distance to the first thing a body walking from `from` along `dir`
    /// would walk into, within `probe` metres. Zero if it is already against
    /// something and heading into it.
    pub fn walks_into(
        &self,
        from: Vec2,
        dir: Vec2,
        probe: f32,
        feet: f32,
        body: &Body,
        clearance: f32,
    ) -> Option<f32> {
        let (low, high) = (feet + body.step, feet + body.height);
        let mut nearest: Option<f32> = None;
        let mut consider = |solid: Solid| {
            if !solid.overlaps_height(low, high) {
                return;
            }
            let grow = Vec2::splat(body.radius);
            let min = Vec2::new(solid.min.x, solid.min.z) - grow;
            let max = Vec2::new(solid.max.x, solid.max.z) + grow;
            if let Some(t) = ray_enters_rect(from, dir, probe, min, max) {
                nearest = Some(nearest.map_or(t, |n: f32| n.min(t)));
            }
        };
        for site in self.near(from, probe + body.radius) {
            for solid in site.each_solid() {
                consider(solid);
            }
            if !body.takes_stair(&site.stair, clearance) {
                consider(site.stair.as_solid());
            }
        }
        nearest
    }

    /// How far a ray goes before something built stops it: what a round hits.
    pub fn ray_stops(&self, origin: Vec3, dir: Vec3, range: f32) -> f32 {
        let mut best = range;
        for site in &self.sites {
            // Cheap reject: the ray's closest approach to the compound.
            let to = site.centre - origin.xz();
            let flat = dir.xz();
            let along = if flat.length_squared() > 1e-8 {
                (to.dot(flat) / flat.length_squared()).clamp(0.0, range)
            } else {
                0.0
            };
            if (origin.xz() + flat * along).distance(site.centre) > site.half * 1.5 + 2.0 {
                continue;
            }
            for solid in site.each_solid() {
                if let Some(t) = solid.ray_enters(origin, dir, best) {
                    best = best.min(t);
                }
            }
        }
        best
    }

    /// Whether anything built stands between two points. Walls, the door,
    /// the building — everything is opaque. The catwalk's rail and posts too,
    /// which is generous to nobody in particular.
    pub fn sight_blocked(&self, from: Vec3, to: Vec3) -> bool {
        let span = to - from;
        let length = span.length();
        if length < 1e-4 {
            return false;
        }
        self.ray_stops(from, span / length, length) < length - 0.05
    }

    /// What a body standing at `feet` is on, if it is on something built:
    /// who could follow it there, and how far it is from the edge.
    pub fn standing_on(&self, feet: Vec3) -> Option<(usize, Reach, f32)> {
        for (index, site) in self.sites.iter().enumerate() {
            if !site.near(feet.xz(), 1.0) || feet.y < site.level + 0.3 {
                continue;
            }
            // The surface nearest the feet, not the first one found: a
            // catwalk post's top is a hand's breadth under the deck.
            let mut best: Option<(f32, Reach, f32)> = None;
            for solid in site.each_solid() {
                let gap = (feet.y - solid.max.y).abs();
                if solid.contains_xz(feet.xz()) && gap < 0.3 && best.is_none_or(|b| gap < b.0) {
                    best = Some((gap, solid.top, solid.edge_distance(feet.xz())));
                }
            }
            if site.stair.contains(feet.xz()) {
                let gap = (feet.y - site.stair.height_at(feet.xz())).abs();
                if gap < 0.3 && best.is_none_or(|b| gap < b.0) {
                    best = Some((gap, Reach::Stairs, site.stair.edge_distance(feet.xz())));
                }
            }
            if let Some((_, reach, edge)) = best {
                return Some((index, reach, edge));
            }
        }
        None
    }

    /// Which way to go for a goal, given the walls: through a gate if the
    /// goal is on the other side of one, and out of a compound if fleeing or
    /// going home from inside one.
    ///
    /// The one place routing happens. DESIGN.md's "Why no navmesh yet" said
    /// compounds would need one; they turn out to need a gate. A compound is
    /// a box with one door, so there is exactly one way in or out of each, and
    /// local steering does the rest between waypoints — the portal graph of
    /// a navmesh with one portal per room.
    pub fn steer_goal(&self, here: Vec2, goal: Goal, body: &Body, clearance: f32) -> Goal {
        match goal {
            Goal::Approach(target) => match self.route(here, target, body, clearance) {
                Route::Direct => goal,
                Route::Via(point) | Route::Blocked(point) => Goal::Approach(point),
            },
            Goal::Avoid(_) | Goal::Hold { .. } => {
                let Some(inside) = self.inside(here) else {
                    return goal;
                };
                let home_inside = matches!(goal, Goal::Hold { centre, .. }
                    if self.inside(centre) == Some(inside));
                let gate = &self.sites[inside].gate;
                if home_inside || !gate.lets_through(body, clearance) {
                    return goal;
                }
                Goal::Approach(if gate.in_the_passage(here) {
                    gate.outer()
                } else {
                    gate.inner()
                })
            }
        }
    }

    /// The route from `from` to `to` through the gates.
    pub fn route(&self, from: Vec2, to: Vec2, body: &Body, clearance: f32) -> Route {
        let (start, end) = (self.inside(from), self.inside(to));
        if start == end {
            return Route::Direct;
        }
        // Out of the compound it is in, first.
        if let Some(index) = start {
            let gate = &self.sites[index].gate;
            if !gate.lets_through(body, clearance) {
                return Route::Blocked(gate.inner());
            }
            return Route::Via(if gate.in_the_passage(from) {
                gate.outer()
            } else {
                gate.inner()
            });
        }
        // Then into the one the goal is in. In the passage — between the
        // posts or just either side — it is already on its way in, and goes
        // on in whatever the door does; a door closing on it pushes it out.
        let index = end.expect("start and end differ and start is outside");
        let gate = &self.sites[index].gate;
        if gate.in_the_passage(from) && gate.gap() > 0.0 {
            return Route::Via(gate.inner());
        }
        if !gate.lets_through(body, clearance) {
            return Route::Blocked(gate.outer());
        }
        Route::Via(gate.outer())
    }

    /// The hunter as one animal sees them: **treed**, with a foot of the
    /// tree to wait at, when this body cannot get at them; otherwise exactly
    /// as they are.
    ///
    /// The tree rules already say what an animal does about quarry it cannot
    /// reach — it waits at the foot, and gives up after a while
    /// (`BehaviourParams::give_up_seconds`) — so rather than a second set of
    /// rules for a roof, a roof is a tree to anything that cannot get onto
    /// it. Two ways to be out of reach:
    ///
    /// 1. **On something it cannot follow onto, out of its bite.** A roof or
    ///    a wall for anything without hands; the catwalk or its stair for
    ///    anything the stair is too steep or narrow for. And the bite is
    ///    measured from where it could stand, at the edge — so an Allosaurus
    ///    waits while the hunter is in the middle of the roof and bites the
    ///    moment they come to the edge.
    /// 2. **On the other side of a gate it cannot get through.** It waits at
    ///    the gate.
    pub fn hunter_as_seen(
        &self,
        signals: &HunterSignals,
        here: Vec2,
        body: &Body,
        clearance: f32,
    ) -> HunterSignals {
        let mut seen = *signals;
        if !signals.present || signals.treed || self.sites.is_empty() {
            return seen;
        }
        if let Some(base) = self.out_of_reach(signals.feet, signals.eye, here, body, clearance) {
            seen.treed = true;
            seen.tree_base = base;
        }
        seen
    }

    /// See [`hunter_as_seen`](Self::hunter_as_seen).
    pub fn out_of_reach(
        &self,
        feet: Vec3,
        eye: Vec3,
        here: Vec2,
        body: &Body,
        clearance: f32,
    ) -> Option<Vec2> {
        if let Some((index, reach, edge)) = self.standing_on(feet) {
            let site = &self.sites[index];
            let follows = match reach {
                Reach::Climbers => body.climbs,
                Reach::Stairs => body.takes_stair(&site.stair, clearance),
            };
            if !follows && !bites_up_to(body, feet, eye, edge, site.level) {
                return Some(feet.xz());
            }
        }
        let (hunter_in, me_in) = (self.inside(feet.xz()), self.inside(here));
        if hunter_in != me_in {
            // Its own gate if it is shut in, else the one the hunter is
            // behind.
            let (index, from_inside) = match me_in {
                Some(index) => (index, true),
                None => (hunter_in.expect("one of the two is inside"), false),
            };
            let gate = &self.sites[index].gate;
            if !gate.lets_through(body, clearance) && !gate.in_the_passage(here) {
                return Some(if from_inside {
                    gate.inner()
                } else {
                    gate.outer()
                });
            }
        }
        None
    }

    /// The gate a hunter standing here would open, if any.
    pub fn gate_near(&self, feet: Vec3, trigger: f32) -> Option<usize> {
        self.sites.iter().position(|site| {
            site.gate.centre.distance(feet.xz()) <= trigger && (feet.y - site.level).abs() < 3.0
        })
    }
}

/// Whether an animal standing at the edge of what the hunter is on, as
/// close as its body lets it, reaches them with its bite. Measured from its
/// hips, as `strike_the_hunter` measures, to the nearest point of the hunter
/// between their feet and their eyes.
fn bites_up_to(body: &Body, feet: Vec3, eye: Vec3, edge: f32, ground: f32) -> bool {
    let across = edge + body.radius;
    let hips = ground + body.hip;
    let up = (feet.y - hips).max(hips - eye.y).max(0.0);
    across.hypot(up) <= body.reach
}

/// Distance along a 2D ray to where it enters a rectangle. A ray starting
/// inside counts as hitting at once only if it is heading further in —
/// otherwise an animal touching a wall could never turn away from it.
fn ray_enters_rect(from: Vec2, dir: Vec2, range: f32, min: Vec2, max: Vec2) -> Option<f32> {
    if from.cmpge(min).all() && from.cmple(max).all() {
        // The nearest side's outward normal.
        let sides = [
            (from.x - min.x, Vec2::NEG_X),
            (max.x - from.x, Vec2::X),
            (from.y - min.y, Vec2::NEG_Y),
            (max.y - from.y, Vec2::Y),
        ];
        let out = sides
            .iter()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(Vec2::X, |side| side.1);
        return (dir.dot(out) < 0.2).then_some(0.0);
    }
    let mut near = 0.0f32;
    let mut far = range;
    for axis in 0..2 {
        let (o, d, lo, hi) = (from[axis], dir[axis], min[axis], max[axis]);
        if d.abs() < 1e-8 {
            if o < lo || o > hi {
                return None;
            }
            continue;
        }
        let (mut t0, mut t1) = ((lo - o) / d, (hi - o) / d);
        if t0 > t1 {
            std::mem::swap(&mut t0, &mut t1);
        }
        near = near.max(t0);
        far = far.min(t1);
        if near > far {
            return None;
        }
    }
    Some(near)
}

// ---------------------------------------------------------------------------
// Creatures: making sure there is a pack, and that it comes by
// ---------------------------------------------------------------------------

/// Put a pack hunter on a rolled island that has compounds and none — the
/// Velociraptor DESIGN.md names, on a tropical island — in place of its last
/// predator, at a pack's size. The incursion is the compound's whole point,
/// and an island that rolled no raptors would have nothing to leak in.
///
/// Never in place of `quarry`, the species the hub promised the hunter.
pub fn ensure_a_pack(
    roster: &mut [crate::creatures::Population],
    pool: &[Species],
    field: &Heightfield,
    params: &CompoundParams,
    quarry: Option<&str>,
) {
    if !params.ensure_pack || field.pads().is_empty() {
        return;
    }
    if roster.iter().any(|it| hunts_in_packs(&it.species)) {
        return;
    }
    let Some(pack) = pool.iter().find(|it| hunts_in_packs(it)) else {
        return;
    };
    let Some(slot) = roster.iter_mut().rev().find(|it| {
        it.species.temperament == Temperament::Dangerous && quarry != Some(it.species.name.as_str())
    }) else {
        return;
    };
    let [few, many] = pack.group;
    info!(
        "Compounds: this island gets a {} pack in place of its {}",
        pack.name, slot.species.name
    );
    slot.count = slot
        .count
        .clamp(few.max(1) as usize, many.max(few) as usize);
    slot.species = pack.clone();
}

/// Where a pack hunter's group should make its territory: just outside one
/// of the compounds' cleared ground, a different compound and side per
/// group. `None` for anything else, or with no compounds.
pub fn haunt(
    field: &Heightfield,
    params: &CompoundParams,
    species: &Species,
    group: u32,
) -> Option<Vec2> {
    if !params.packs_haunt || !hunts_in_packs(species) {
        return None;
    }
    let pads = field.pads();
    if pads.is_empty() {
        return None;
    }
    let pad = pads[group as usize % pads.len()];
    let angle = unit(hash3(0xC0A1_0003, group, pad.centre.x as i32 as u32)) * std::f32::consts::TAU;
    Some(pad.centre + Vec2::from_angle(angle) * (pad.half + pad.blend + params.haunt_distance))
}

// ---------------------------------------------------------------------------
// Plugin
// ---------------------------------------------------------------------------

pub struct CompoundPlugin;

impl Plugin for CompoundPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CompoundParams>()
            .init_resource::<Compounds>()
            .init_resource::<LadderClimb>()
            .add_systems(Startup, build::build_compounds.after(super::WorldBuild))
            .add_systems(
                Update,
                (
                    build::build_compounds.after(super::WorldBuild),
                    cycle_gates,
                    build::slide_doors,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                ladder::climb_ladders
                    .after(crate::player::climb::climb_trees)
                    .after(crate::creatures::Deciding),
            );
        ladder::register_prompt(app);
        selftest::register(app);
    }
}

/// Open each gate for the hunter, and run its cycle.
fn cycle_gates(
    time: Res<Time>,
    params: Res<CompoundParams>,
    session: Res<crate::session::Session>,
    mut compounds: ResMut<Compounds>,
    player: Option<Single<(&Transform, &crate::player::Player)>>,
) {
    let dt = time.delta_secs();
    let near = player.filter(|_| !session.over()).and_then(|player| {
        let (transform, hunter) = *player;
        if hunter.noclip {
            return None;
        }
        let feet = transform.translation - Vec3::Y * hunter.eye_height;
        compounds.gate_near(feet, params.gate_trigger)
    });
    for (index, site) in compounds.sites.iter_mut().enumerate() {
        let was = site.gate.open;
        site.gate.advance(near == Some(index), dt, &params);
        if was <= 0.0 && site.gate.open > 0.0 {
            info!("A compound gate opens for the hunter");
        } else if was > 0.0 && site.gate.open <= 0.0 {
            info!("A compound gate is shut");
        }
    }
}

#[cfg(test)]
mod tests;
