//! The hunt from drop to departure: how it ends, and what the player is after.
//!
//! DESIGN.md, "A hunt, start to finish", with Andrew's answers of 2026-12-04
//! filling in the parts it left open:
//!
//! * **Death ends the hunt.** A summary, then `Enter` starts a fresh hunt on a
//!   new island. No more respawning at the drop zone.
//! * **Extraction is an obelisk at the drop zone with a call button.** Press
//!   `E` at it, **survive fifteen seconds**, and a ship comes down and
//!   tractor-beams you up — if you are standing in the beam.
//! * **A trophy hunt names a random species** from the ones on the island, and
//!   tells the hunter what it is. Capturing one offers a choice on the HUD:
//!   `F` to finish there, or keep hunting, or walk to the obelisk.
//! * **The quarry is not protected.** If something kills one of the species,
//!   `Main Quarry died .. selecting new`; if none are left,
//!   `No trophies available .. survival mode now`.
//! * **Hunt and survive ends when the last predator is down**, wherever the
//!   hunter is standing.
//! * **Deep sea is a gamble.** Over your head in the sea — not a lake — the
//!   hunter swims, slowly, and cannot shoot, and there is a **one in five**
//!   chance of being taken by a marine predator, rolled once on going in and
//!   re-armed on reaching dry land.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::creatures::behaviour::Temperament;
use crate::creatures::{Body, ChosenQuarry, Creature, CreatureParams, Species};
use crate::player::{Player, PlayerParams, PlayerVitals, UiFocus};
use crate::util::{hash3, unit};
use crate::weapons::{Armoury, Hunt, HuntType};
use crate::world::WorldEntity;
use crate::world::heightfield::{Heightfield, SEA_LEVEL, TerrainParams};
use crate::world::terrain::DropZone;

/// Session tunables, for the dev panel.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionParams {
    /// How close to the obelisk the call button can be pressed from.
    pub call_reach: f32,
    /// Andrew: "survive 15 more seconds" after the call.
    pub call_seconds: f32,
    /// How wide the tractor beam is on the ground.
    pub beam_radius: f32,
    /// How long the lift takes once the hunter is in it.
    pub beam_seconds: f32,
    /// How high the ship hovers while the beam is on.
    pub ship_height: f32,
    /// DESIGN.md: one in five.
    pub marine_chance: f32,
    /// A recovery: seconds from darting the specimen to the ship over it.
    /// Andrew, 2026-12-16: 30.
    pub specimen_seconds: f32,
    /// A recovery: seconds of a predator feeding on the sleeping specimen
    /// before it is ruined — a bite out of it. Andrew, 2026-12-16: 10, "a
    /// window to dart it or draw it off first"; and later the same day, "a
    /// ruined recovery will just go to the trophy room with a bite out of
    /// it". So the ship still lifts it and it still pays, with the bite.
    pub specimen_ruined_after: f32,
}

impl Default for SessionParams {
    fn default() -> Self {
        Self {
            call_reach: 4.0,
            call_seconds: 15.0,
            beam_radius: 7.0,
            beam_seconds: 3.0,
            ship_height: 28.0,
            marine_chance: 0.2,
            specimen_seconds: 30.0,
            specimen_ruined_after: 10.0,
        }
    }
}

/// How a hunt ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Ending {
    /// Killed, and by what.
    Died(String),
    /// Beamed up from the obelisk.
    Extracted,
    /// Chose to finish on the spot after capturing the quarry.
    Finished,
    /// Hunt and survive, with no predator left alive.
    IslandCleared,
}

impl Ending {
    pub fn title(&self) -> String {
        match self {
            Ending::Died(cause) => format!("KILLED — {cause}"),
            Ending::Extracted => "EXTRACTED".into(),
            Ending::Finished => "HUNT FINISHED — trophy taken".into(),
            Ending::IslandCleared => "ISLAND CLEARED — nothing left to survive".into(),
        }
    }
}

/// Where the pickup is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Extraction {
    #[default]
    Idle,
    /// Called; the ship is coming down. Survive this long.
    Called { left: f32 },
    /// The ship is overhead and the beam is on. Step into it.
    Waiting,
    /// In the beam, going up. `t` 0 to 1.
    Beaming { t: f32 },
}

/// This hunt.
#[derive(Resource, Default)]
pub struct Session {
    pub ending: Option<Ending>,
    /// The species a trophy hunt is after. `None` on a survival hunt, or once
    /// the species is gone.
    pub quarry: Option<String>,
    /// The trophy hunt lost its quarry and became a walk to extraction.
    pub survival_run: bool,
    pub extraction: Extraction,
    /// Seconds this hunt has lasted.
    pub elapsed: f32,
    /// A line for the HUD, and how long it has been showing.
    pub message: Option<(String, f32)>,
    /// Seconds left on the "quarry captured — F to finish" prompt.
    pub prompt_for: f32,
    /// Living animals of the quarry species and captures of it, last frame —
    /// so a drop in one can be told from a rise in the other.
    pub quarry_alive: Option<usize>,
    pub quarry_captured: usize,
    /// Whether predators have ever been seen alive this hunt, so "the last one
    /// is dead" is not declared before the herd has spawned.
    pub saw_predators: bool,
    /// The sea roll is armed: the next time the hunter goes over their head in
    /// the sea, roll. Re-armed on dry land.
    pub sea_armed: bool,
    /// Rolls made, for seeding the next one.
    pub sea_rolls: u32,
    /// What the island holds, species by species, in roster order — the one
    /// count the HUD and the summary read. Refreshed every frame.
    pub census: Vec<Census>,
    /// Captures that **pay**: on a named hunt the quarry's, and on an "any
    /// animal" hunt every one — Andrew, 2026-12-15: "I'd like the any animal
    /// hunt to be a trophy hunt as we are using tranquilizers." Each is a
    /// mount in the trophy room and one towards the armoury.
    pub trophies: usize,
    /// The species of each of [`Self::trophies`], in the order they were
    /// taken: what the trophy room records.
    pub paid: Vec<String>,
    /// On a named hunt, the other species darted and taken: **culls**, which
    /// pay nothing — Andrew, 2026-12-15: "named hunt other species no pay but
    /// can show up in list of culls". Listed on the HUD and the summary, and
    /// kept in the profile's cull list.
    pub culled: Vec<String>,
    /// A cull hunt's species is gone from the island: the objective is met,
    /// and its trophy paid.
    pub cull_done: bool,
    /// The photographs this hunt took, one per capture and kill, in order
    /// ([`crate::photos`]): what the summary shows.
    pub photos: Vec<crate::photos::Photo>,
    /// What this hunt's trophies opened — weapons and dart upgrades, by
    /// name — and when, by [`Self::elapsed`], the last of them did. Written
    /// by [`crate::progression`]; shown on the HUD and the summary. They are
    /// the hunter's from the next hunt: upgrades appear next hunt (Andrew,
    /// 2026-12-15).
    pub unlocked: Vec<String>,
    pub unlocked_at: f32,
    /// The lifetime trophy count the hunter landed with, taken on the hunt's
    /// first frame on the island: what its dart upgrades and perks are
    /// worked out from, so a capture mid-hunt changes nothing until the next
    /// one ([`crate::progression::Unlocked`]). `None` until then; a new hunt
    /// resets the session and so takes it again.
    pub carried: Option<usize>,
    /// Sprays of the scent mask used this hunt, and how long its masking has
    /// left ([`crate::gear`]). A new hunt resets the session, and so refills
    /// the bottle.
    pub sprays: u32,
    pub masked_for: f32,
    /// A recovery's specimens the ship has lifted out: each one a trophy
    /// ([`crate::recovery`]).
    pub recovered: usize,
    /// Which of [`Self::paid`] — by place in it — have a bite out of them: a
    /// recovery a predator fed on before the ship came, which still goes to
    /// the trophy room (Andrew, 2026-12-16) and whose mount shows the bite.
    pub bitten: Vec<usize>,
    /// A line per specimen waiting for the ship — where it is, how long the
    /// ship will be, whether something is feeding on it — written each frame
    /// by [`crate::recovery`] for the HUD.
    pub specimen_lines: Vec<String>,
}

/// One species on the island, as the hunter's survey has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Census {
    pub name: String,
    pub alive: usize,
    pub captured: usize,
    pub dangerous: bool,
}

/// Each species with its count, `Name 3, Name 1`.
fn listed<'a>(census: impl Iterator<Item = &'a Census>) -> String {
    census
        .map(|it| format!("{} {}", it.name, it.alive))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Species names, each once with how many times it came, in the order each
/// first came: `Stegosaurus 2, Triceratops 1`.
pub fn tallied(names: &[String]) -> String {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for name in names {
        match counts.iter_mut().find(|(it, _)| *it == name.as_str()) {
            Some((_, count)) => *count += 1,
            None => counts.push((name.as_str(), 1)),
        }
    }
    counts
        .iter()
        .map(|(name, count)| format!("{name} {count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Which species were captured since the last census, and how many of each:
/// the rise in each one's captured count, in roster order. Pure, for the test.
pub fn rises(before: &[Census], now: &[Census]) -> Vec<(String, usize)> {
    now.iter()
        .filter_map(|now| {
            let was = before.iter().find(|was| was.name == now.name)?;
            (now.captured > was.captured).then(|| (now.name.clone(), now.captured - was.captured))
        })
        .collect()
}

/// What the HUD says about the island, which differs by hunt — DESIGN.md,
/// "What the HUD shows": *the HUD carries what the player has a decision to
/// make about, and nothing else.*
///
/// * **"Any animal":** the whole roster, the dangerous ones marked, because
///   choosing the quarry is the task. Every capture is a trophy (Andrew,
///   2026-12-15). Captures are on the weapon line.
/// * **A named trophy hunt:** the quarry and what can kill you. The harmless
///   rest of the roster is not information once the choice is made.
/// * **Hunt and survive:** what can kill you, which is also what is left
///   between the hunter and the end of the hunt.
///
/// Never positions. That is the radar's job, and only when asked for.
pub fn island_lines(session: &Session, kind: HuntType, open: bool) -> Vec<String> {
    let danger: Vec<&Census> = session
        .census
        .iter()
        .filter(|it| it.dangerous && it.alive > 0)
        .collect();
    let danger_line = if danger.is_empty() {
        "nothing dangerous left alive".to_string()
    } else {
        format!("DANGER  {}", listed(danger.iter().copied()))
    };
    let mut lines = Vec::new();
    match (kind, open) {
        (HuntType::Trophy, true) => {
            let harmless: Vec<&Census> = session
                .census
                .iter()
                .filter(|it| !it.dangerous && it.alive > 0)
                .collect();
            lines.push(format!(
                "any animal: every one you take alive is a trophy — {} so far",
                session.trophies
            ));
            lines.push(danger_line);
            if !harmless.is_empty() {
                lines.push(format!("harmless  {}", listed(harmless.iter().copied())));
            }
        }
        (HuntType::Trophy, false) => {
            if let Some(name) = &session.quarry {
                lines.push(format!(
                    "quarry: {name} — {} on the island",
                    session.quarry_alive.unwrap_or(0)
                ));
            } else if session.survival_run {
                lines.push("no quarry left — get to the obelisk".into());
            }
            if !session.culled.is_empty() {
                lines.push(format!("culled, no trophy: {}", tallied(&session.culled)));
            }
            lines.push(danger_line);
        }
        (HuntType::Survival, _) => lines.push(danger_line),
        (HuntType::Cull, _) => {
            match &session.quarry {
                Some(name) if session.cull_done => {
                    lines.push(format!("cull complete: no {name} left on the island"))
                }
                Some(name) => lines.push(format!(
                    "cull: {name} — {} left on the island",
                    session.quarry_alive.unwrap_or(0)
                )),
                None => {}
            }
            if !session.culled.is_empty() {
                lines.push(format!("culled, no trophy: {}", tallied(&session.culled)));
            }
            lines.push(danger_line);
        }
        (HuntType::Recovery, _) => {
            if let Some(name) = &session.quarry {
                lines.push(format!(
                    "recover: {name} — {} on the island, {} lifted out",
                    session.quarry_alive.unwrap_or(0),
                    session.recovered
                ));
            } else if session.survival_run {
                lines.push("nothing left to recover — get to the obelisk".into());
            }
            lines.extend(session.specimen_lines.iter().cloned());
            if !session.culled.is_empty() {
                lines.push(format!("culled, no trophy: {}", tallied(&session.culled)));
            }
            lines.push(danger_line);
        }
    }
    lines
}

impl Session {
    pub fn over(&self) -> bool {
        self.ending.is_some()
    }

    pub fn say(&mut self, text: impl Into<String>) {
        let text = text.into();
        info!("{text}");
        self.message = Some((text, 0.0));
    }
}

/// Start a fresh hunt on a new island. `Enter` on the summary writes it, and
/// so can a test.
#[derive(Message, Clone, Copy, Debug)]
pub struct NewHunt;

/// What the next hunt is, when something chose it — the hub. Taken by the
/// next [`NewHunt`], which applies all of it at once, in the same place and
/// frame the seed has always changed. Applied any earlier, a new island kind
/// or quarry would roll and place a herd on the old island just before the
/// rebuild takes it away, and a new hunt type would name a quarry from the
/// old island's animals. Without a seed the clock picks, as `Enter` always
/// has; an empty field leaves that part as it was.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct NextHunt {
    pub seed: Option<u32>,
    pub biome: Option<crate::world::heightfield::Biome>,
    /// `Some` sets [`ChosenQuarry`]: to a species, or to none.
    pub quarry: Option<Option<String>>,
    /// The hunt's kind, the survival weapon, whether it is for any animal,
    /// and whether a cull carries the tranquiliser — the four fields of
    /// [`Hunt`] the hub chooses.
    pub hunt: Option<(HuntType, crate::weapons::Rifle, bool, bool)>,
}

/// The obelisk at the drop zone: where the hunt starts and where it ends.
#[derive(Component)]
pub struct Obelisk;

/// The pickup.
#[derive(Component)]
pub struct Ship;

/// Its beam.
#[derive(Component)]
pub struct Beam;

/// The hunt-over screen.
#[derive(Component)]
struct Summary;

pub struct SessionPlugin;

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SessionParams>()
            .insert_resource(Session {
                sea_armed: true,
                ..default()
            })
            .add_message::<NewHunt>()
            .init_resource::<NextHunt>()
            .add_systems(
                Update,
                (
                    raise_the_obelisk,
                    follow_the_quarry,
                    count_the_predators,
                    roll_for_the_sea,
                    call_the_ship,
                    fly_the_ship,
                    end_on_death,
                    show_the_summary,
                    start_a_new_hunt,
                )
                    .chain()
                    .after(crate::creatures::Deciding),
            );
    }
}

/// Where the obelisk stands, beside the drop zone rather than on it so the
/// hunter does not arrive inside it.
pub fn obelisk_site(drop_zone: Vec3) -> Vec2 {
    drop_zone.xz() + Vec2::new(5.0, 0.0)
}

/// Put an obelisk up whenever an island is built. It carries `WorldEntity`, so
/// a rebuild takes it down with everything else.
fn raise_the_obelisk(
    mut commands: Commands,
    drop_zone: Res<DropZone>,
    field: Res<Heightfield>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if !drop_zone.is_changed() {
        return;
    }
    let site = obelisk_site(drop_zone.0);
    let ground = field.height_at(site.x, site.y);
    let stone = materials.add(StandardMaterial {
        base_color: Color::srgb(0.12, 0.12, 0.14),
        perceptual_roughness: 0.4,
        metallic: 0.3,
        ..default()
    });
    // A glowing cap, because the obelisk is the one place on the island the
    // hunter has to be able to find again, and it has to read from a
    // distance and at dusk.
    let glow = materials.add(StandardMaterial {
        base_color: Color::srgb(0.2, 0.9, 1.0),
        emissive: LinearRgba::rgb(2.0, 9.0, 12.0),
        ..default()
    });
    commands
        .spawn((
            Mesh3d(meshes.add(Cuboid::new(1.4, 9.0, 1.4))),
            MeshMaterial3d(stone),
            Transform::from_xyz(site.x, ground + 4.0, site.y),
            Obelisk,
            WorldEntity,
        ))
        .with_child((
            Mesh3d(meshes.add(Cuboid::new(0.9, 0.9, 0.9))),
            MeshMaterial3d(glow),
            Transform::from_xyz(0.0, 5.0, 0.0)
                .with_rotation(Quat::from_rotation_y(0.785) * Quat::from_rotation_x(0.6)),
        ));
}

/// The trophy quarry: chosen, announced, watched.
#[expect(
    clippy::too_many_arguments,
    reason = "the quarry reads the hunt, the roster, the finish key and every \
              animal alive or down"
)]
fn follow_the_quarry(
    time: Res<Time>,
    hunt: Res<Hunt>,
    roster: Res<CreatureParams>,
    chosen: Res<ChosenQuarry>,
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<UiFocus>,
    mut session: ResMut<Session>,
    living: Query<&Species, With<Creature>>,
    bodies: Query<(&Species, &Body)>,
) {
    let dt = time.delta_secs();
    if let Some((_, age)) = &mut session.message {
        *age += dt;
    }
    session.prompt_for = (session.prompt_for - dt).max(0.0);
    if session.over() {
        return;
    }
    session.elapsed += dt;

    // The survey, whatever the hunt: every species the roster put on the
    // island, how many are still standing and how many have been darted.
    let census: Vec<Census> = roster
        .roster
        .iter()
        .filter(|it| it.count > 0)
        .map(|it| {
            let name = it.species.name.clone();
            Census {
                alive: living.iter().filter(|s| s.name == name).count(),
                captured: bodies
                    .iter()
                    .filter(|(s, body)| s.name == name && body.captured)
                    .count(),
                dangerous: it.species.temperament == Temperament::Dangerous,
                name,
            }
        })
        .collect();
    let before = std::mem::replace(&mut session.census, census);

    if hunt.kind == HuntType::Survival {
        // A survival hunt has no quarry — including one switched to from a
        // trophy hunt, which the first version left showing a stale one.
        session.quarry = None;
        session.quarry_alive = None;
        return;
    }

    let risen = rises(&before, &session.census);
    if hunt.kind == HuntType::Cull {
        // Other species taken are culls, as on a named hunt; the species
        // being culled is counted by what is left of it.
        note_culls(&mut session, risen);
        cull_quarry(&mut session, &living, chosen.0.as_deref());
    } else if hunt.kind == HuntType::Recovery {
        // Other species taken are culls; the quarry's captures are
        // specimens, which pay when the ship lifts them (`crate::recovery`).
        note_culls(&mut session, risen);
        recovery_quarry(&mut session, &living, &bodies, chosen.0.as_deref());
    } else if hunt.open() {
        // "Any animal": no quarry to name, lose or reassign — DESIGN.md, so
        // neither reassignment message applies — and every capture of
        // anything is a trophy (Andrew, 2026-12-15).
        session.quarry = None;
        session.quarry_alive = None;
        for (name, rise) in &risen {
            session.trophies += rise;
            session
                .paid
                .extend(std::iter::repeat_n(name.clone(), *rise));
        }
        if let Some((name, _)) = risen.last() {
            let a = crate::util::a_or_an(name);
            session.say(format!(
                "TROPHY — {a} {name}. F to finish the hunt here, or keep hunting, or walk to the \
                 obelisk."
            ));
            session.prompt_for = 12.0;
        }
        let anything_left = session.census.iter().any(|it| it.alive > 0);
        let anything_taken = session.census.iter().any(|it| it.captured > 0);
        if !before.is_empty() && !anything_left && !anything_taken && !session.survival_run {
            session.say("No trophies available .. survival mode now");
            session.survival_run = true;
        }
    } else {
        // A named hunt: another species taken is a cull, listed and never
        // paid (Andrew, 2026-12-15). The quarry's captures are counted below.
        note_culls(&mut session, risen);
        named_quarry(&mut session, &living, &bodies, chosen.0.as_deref());
    }

    if session.prompt_for > 0.0 && !focus.keyboard && keys.just_pressed(KeyCode::KeyF) {
        session.ending = Some(Ending::Finished);
    }
}

/// Captures of anything but the quarry — on a named hunt or a cull — onto
/// the cull list, announced. `risen` is what the census says was captured
/// this frame.
fn note_culls(session: &mut Session, risen: Vec<(String, usize)>) {
    let quarry = session.quarry.clone();
    let culls: Vec<(String, usize)> = risen
        .into_iter()
        .filter(|(name, _)| quarry.as_ref() != Some(name))
        .collect();
    for (name, rise) in &culls {
        session
            .culled
            .extend(std::iter::repeat_n(name.clone(), *rise));
    }
    if let Some((name, _)) = culls.last() {
        let a = crate::util::a_or_an(name);
        session.say(format!(
            "CULLED — {a} {name}. Not your quarry: no trophy, but it goes on your cull list."
        ));
    }
}

/// The species for a hunt to be after: the one the hub picked if it is on
/// the island, otherwise one at random from those that are.
fn choose_species(present: &[String], chosen: Option<&str>) -> Option<String> {
    if present.is_empty() {
        return None;
    }
    Some(match chosen {
        Some(name) if present.iter().any(|it| it == name) => name.to_string(),
        _ => {
            if let Some(name) = chosen {
                warn!("The chosen quarry, {name}, is not on the island; choosing at random");
            }
            let pick = (unit(hash3(clock_seed(), 0x0A44_7777, 1)) * present.len() as f32) as usize;
            present[pick.min(present.len() - 1)].clone()
        }
    })
}

/// A cull: choose the species, announce it, and watch it go. When the last
/// of it is gone from the island — by bullet, by dart, or in a predator's
/// jaws — the cull is complete, and pays one trophy (Andrew, 2026-12-15).
fn cull_quarry(
    session: &mut Session,
    living: &Query<&Species, With<Creature>>,
    chosen: Option<&str>,
) {
    let Some(name) = session.quarry.clone() else {
        if session.cull_done {
            return;
        }
        let present: Vec<String> = session
            .census
            .iter()
            .filter(|it| it.alive > 0)
            .map(|it| it.name.clone())
            .collect();
        let Some(name) = choose_species(&present, chosen) else {
            return;
        };
        let count = living.iter().filter(|it| it.name == name).count();
        session.say(format!(
            "Cull the {name}: {count} on the island. Remove every one, by dart or by bullet."
        ));
        session.quarry = Some(name);
        session.quarry_alive = Some(count);
        return;
    };
    let alive = living.iter().filter(|it| it.name == name).count();
    session.quarry_alive = Some(alive);
    if alive == 0 && !session.cull_done {
        session.cull_done = true;
        session.trophies += 1;
        session.paid.push(name.clone());
        session.say(format!(
            "CULL COMPLETE — no {name} left on the island. A trophy. F to finish the hunt here, \
             or walk to the obelisk."
        ));
        session.prompt_for = 12.0;
    }
}

/// A recovery: choose the species, announce it, and watch it. A capture of
/// it is a specimen, which [`crate::recovery`] sends the ship for and pays
/// for when it is lifted out; this only chooses, and says when the quarry is
/// lost. A specimen waiting for the ship is a captured body of the species,
/// so "nothing left" is none alive and none waiting.
fn recovery_quarry(
    session: &mut Session,
    living: &Query<&Species, With<Creature>>,
    bodies: &Query<(&Species, &Body)>,
    chosen: Option<&str>,
) {
    if session.survival_run {
        return;
    }
    let Some(name) = session.quarry.clone() else {
        let present: Vec<String> = session
            .census
            .iter()
            .filter(|it| it.alive > 0)
            .map(|it| it.name.clone())
            .collect();
        let Some(name) = choose_species(&present, chosen) else {
            return;
        };
        let count = living.iter().filter(|it| it.name == name).count();
        let a = crate::util::a_or_an(&name);
        session.say(format!(
            "Recover {a} {name}: {count} on the island. Dart one, and hold the site until the \
             ship lifts it out."
        ));
        session.quarry = Some(name);
        session.quarry_alive = Some(count);
        session.quarry_captured = 0;
        return;
    };
    let alive = living.iter().filter(|it| it.name == name).count();
    let waiting = bodies
        .iter()
        .filter(|(species, body)| species.name == name && body.captured)
        .count();
    if let Some(before) = session.quarry_alive
        && alive < before
        && waiting <= session.quarry_captured
        && alive > 0
    {
        // One of the quarry died, and not by the dart.
        session.say("Main Quarry died .. selecting new");
    }
    if alive == 0 && waiting == 0 {
        // Every one is gone: killed, ruined or lifted out. After a recovery
        // that is the hunt done, and the summary says so; before one, there
        // is nothing to take.
        if session.recovered == 0 {
            session.say("No trophies available .. survival mode now");
        }
        session.survival_run = true;
    }
    session.quarry_alive = Some(alive);
    session.quarry_captured = waiting;
}

/// A named trophy hunt: choose the species, announce it, and watch it.
/// `chosen` is the species picked in the hub, if one was; otherwise the pick
/// is random.
fn named_quarry(
    session: &mut Session,
    living: &Query<&Species, With<Creature>>,
    bodies: &Query<(&Species, &Body)>,
    chosen: Option<&str>,
) {
    if session.survival_run {
        return;
    }

    // Choose, once there is something to choose from. The species picked in
    // the hub (Andrew, 2026-12-14: it "replaces the random pick"), which the
    // roll guaranteed a place; otherwise a random species from those actually
    // on the island. Andrew: "random species, tell the hunter what it is."
    if session.quarry.is_none() {
        let present: Vec<String> = session
            .census
            .iter()
            .filter(|it| it.alive > 0)
            .map(|it| it.name.clone())
            .collect();
        if present.is_empty() {
            return;
        }
        let name = match chosen {
            Some(name) if present.iter().any(|it| it == name) => name.to_string(),
            _ => {
                if let Some(name) = chosen {
                    warn!("The chosen quarry, {name}, is not on the island; choosing at random");
                }
                let pick =
                    (unit(hash3(clock_seed(), 0x0A44_7777, 1)) * present.len() as f32) as usize;
                present[pick.min(present.len() - 1)].clone()
            }
        };
        let count = living.iter().filter(|it| it.name == name).count();
        session.say(format!(
            "Your quarry is the {name}. {count} on the island — tranquilise one."
        ));
        session.quarry = Some(name);
        session.quarry_alive = Some(count);
        session.quarry_captured = 0;
        return;
    }

    let Some(name) = session.quarry.clone() else {
        return;
    };
    let alive = living.iter().filter(|it| it.name == name).count();
    let captured = bodies
        .iter()
        .filter(|(species, body)| species.name == name && body.captured)
        .count();

    if captured > session.quarry_captured {
        let rise = captured - session.quarry_captured;
        session.trophies += rise;
        session.paid.extend(std::iter::repeat_n(name.clone(), rise));
        let a = crate::util::a_or_an(&name);
        session.say(format!(
            "QUARRY CAPTURED — {a} {name}. F to finish the hunt here, or keep hunting, \
             or walk to the obelisk."
        ));
        session.prompt_for = 12.0;
    } else if let Some(before) = session.quarry_alive
        && alive < before
    {
        // One of the quarry died, and not by the dart.
        if alive > 0 {
            session.say("Main Quarry died .. selecting new");
        } else if captured == 0 {
            session.say("No trophies available .. survival mode now");
            session.survival_run = true;
        }
    }
    session.quarry_alive = Some(alive);
    session.quarry_captured = captured;
}

/// Hunt and survive: over when the last predator is down.
fn count_the_predators(
    hunt: Res<Hunt>,
    mut session: ResMut<Session>,
    living: Query<&Species, With<Creature>>,
) {
    if session.over() || hunt.kind != HuntType::Survival {
        return;
    }
    let predators = living
        .iter()
        .filter(|it| it.temperament == Temperament::Dangerous)
        .count();
    if predators > 0 {
        session.saw_predators = true;
    } else if session.saw_predators {
        session.say("The last predator is down.");
        session.ending = Some(Ending::IslandCleared);
    }
}

/// Over your head in the sea: one roll, re-armed on dry land.
fn roll_for_the_sea(
    params: Res<SessionParams>,
    field: Res<Heightfield>,
    mut session: ResMut<Session>,
    mut vitals: ResMut<PlayerVitals>,
    player: Single<(&Transform, &Player)>,
) {
    let (transform, player) = *player;
    if session.over() || player.noclip {
        return;
    }
    let at = transform.translation;
    if field.height_at(at.x, at.z) > SEA_LEVEL {
        session.sea_armed = true;
        return;
    }
    if !player.swimming || !session.sea_armed || in_a_lake(&field, at.xz()) {
        return;
    }
    session.sea_armed = false;
    session.sea_rolls += 1;
    let roll = unit(hash3(clock_seed(), session.sea_rolls, 0x5EA5));
    if roll < params.marine_chance {
        // DESIGN.md: period-correct, named in the message, no model needed.
        let taker = if roll < params.marine_chance * 0.5 {
            "Mosasaurus"
        } else {
            "Cretoxyrhina"
        };
        warn!("Taken by a {taker} in deep water");
        vitals.health = 0.0;
        vitals.killed_by = Some(format!("taken by a {taker} in deep water"));
    } else {
        session.say("Deep water. Something large passed underneath, and kept going.");
    }
}

/// Whether a point is in the lake rather than the sea. See
/// [`Heightfield::in_lake`], which is the rule.
pub fn in_a_lake(field: &Heightfield, at: Vec2) -> bool {
    field.in_lake(at)
}

/// `E` at the obelisk calls the pickup.
#[expect(
    clippy::too_many_arguments,
    reason = "a call needs the key, the obelisk, the hunter and the numbers, \
              and spawns the ship"
)]
fn call_the_ship(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<UiFocus>,
    params: Res<SessionParams>,
    mut session: ResMut<Session>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    obelisk: Option<Single<&Transform, With<Obelisk>>>,
    player: Single<&Transform, With<Player>>,
) {
    let Some(obelisk) = obelisk else {
        return;
    };
    if session.over() || session.extraction != Extraction::Idle {
        return;
    }
    let near = obelisk.translation.xz().distance(player.translation.xz()) <= params.call_reach;
    if !(near && !focus.keyboard && keys.just_pressed(KeyCode::KeyE)) {
        return;
    }
    call(
        &mut commands,
        &mut meshes,
        &mut materials,
        &params,
        &mut session,
        obelisk.translation,
    );
}

/// Call the pickup. Shared with the self-test, which presses the button
/// without a keyboard.
pub fn call(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    params: &SessionParams,
    session: &mut Session,
    obelisk: Vec3,
) {
    session.extraction = Extraction::Called {
        left: params.call_seconds,
    };
    session.say(format!(
        "Pickup called. Survive {:.0} seconds, then get into the beam.",
        params.call_seconds
    ));
    // Starts high and comes down over the wait, so the countdown is visible
    // in the sky as well as on the HUD.
    let (ship, beam) = spawn_ship(
        commands,
        meshes,
        materials,
        params,
        obelisk + Vec3::Y * SHIP_START,
    );
    commands.entity(ship).insert(Ship);
    commands.entity(beam).insert(Beam);
}

/// How high above its pickup a ship starts its descent, metres.
pub const SHIP_START: f32 = 400.0;

/// Where a descending ship is, `left` seconds out of `total`: falling fast
/// from [`SHIP_START`] and slowing to its hover, so the countdown can be read
/// in the sky.
pub fn ship_height(ground: f32, params: &SessionParams, left: f32, total: f32) -> f32 {
    let progress = 1.0 - (left / total.max(0.1)).clamp(0.0, 1.0);
    ground + params.ship_height + (SHIP_START - params.ship_height) * (1.0 - progress).powi(2)
}

/// A ship, and its beam (hidden until it is on): the hull, a glowing ring,
/// and a beam as wide as [`SessionParams::beam_radius`]. Shared by the pickup
/// at the obelisk and a recovery's ship, which mark them as their own.
pub fn spawn_ship(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    params: &SessionParams,
    at: Vec3,
) -> (Entity, Entity) {
    let hull = materials.add(StandardMaterial {
        base_color: Color::srgb(0.55, 0.58, 0.62),
        metallic: 0.8,
        perceptual_roughness: 0.3,
        ..default()
    });
    let ring = materials.add(StandardMaterial {
        base_color: Color::srgb(0.3, 1.0, 0.8),
        emissive: LinearRgba::rgb(3.0, 14.0, 10.0),
        ..default()
    });
    let glow = materials.add(StandardMaterial {
        base_color: Color::srgba(0.4, 1.0, 0.9, 0.22),
        emissive: LinearRgba::rgb(0.6, 2.5, 2.0),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let beam = commands
        .spawn((
            Mesh3d(meshes.add(Cylinder::new(params.beam_radius, 1.0))),
            MeshMaterial3d(glow),
            // Sized each frame to reach the ground; hidden until it is on.
            Transform::from_xyz(0.0, -1.0, 0.0),
            Visibility::Hidden,
        ))
        .id();
    let ship = commands
        .spawn((
            Mesh3d(meshes.add(Cylinder::new(9.0, 2.2))),
            MeshMaterial3d(hull),
            Transform::from_translation(at),
            WorldEntity,
        ))
        .with_children(|ship| {
            ship.spawn((
                Mesh3d(meshes.add(Torus::new(8.0, 9.6))),
                MeshMaterial3d(ring),
                Transform::from_xyz(0.0, -1.2, 0.0),
            ));
        })
        .add_child(beam)
        .id();
    (ship, beam)
}

/// The four transforms the pickup touches, kept provably apart so Bevy can
/// hand out the mutable ones together.
type ObeliskOnly = (With<Obelisk>, Without<Ship>, Without<Beam>, Without<Player>);
type ShipOnly = (With<Ship>, Without<Beam>, Without<Player>);
type BeamOnly = (With<Beam>, Without<Ship>, Without<Player>);
type HunterOnly = (Without<Ship>, Without<Beam>);

/// The ship's descent, the beam, and the lift.
#[expect(
    clippy::too_many_arguments,
    reason = "the pickup moves the ship, the beam and the hunter, and judges \
              against the ground and the clock"
)]
fn fly_the_ship(
    time: Res<Time>,
    params: Res<SessionParams>,
    field: Res<Heightfield>,
    mut session: ResMut<Session>,
    obelisk: Option<Single<&Transform, ObeliskOnly>>,
    mut ship: Query<&mut Transform, ShipOnly>,
    mut beam: Query<(&mut Transform, &mut Visibility), BeamOnly>,
    player: Single<(&mut Transform, &mut Player), HunterOnly>,
) {
    let Some(obelisk) = obelisk else {
        return;
    };
    let dt = time.delta_secs();
    let site = obelisk.translation;
    let ground = field.height_at(site.x, site.z);
    let hover = ground + params.ship_height;
    let (mut hunter, mut hunter_state) = player.into_inner();
    let in_beam = hunter.translation.xz().distance(site.xz()) <= params.beam_radius;

    let next = match session.extraction {
        Extraction::Idle => return,
        Extraction::Called { left } => {
            let left = left - dt;
            if let Ok(mut ship) = ship.single_mut() {
                let progress = 1.0 - (left / params.call_seconds.max(0.1)).clamp(0.0, 1.0);
                ship.translation.y =
                    hover + (400.0 - params.ship_height) * (1.0 - progress).powi(2);
            }
            if left <= 0.0 {
                session.say("The ship is overhead. Get into the beam.");
                Extraction::Waiting
            } else {
                Extraction::Called { left }
            }
        }
        Extraction::Waiting => {
            if in_beam && !session.over() {
                session.say("In the beam.");
                Extraction::Beaming { t: 0.0 }
            } else {
                Extraction::Waiting
            }
        }
        Extraction::Beaming { t } => {
            let t = t + dt / params.beam_seconds.max(0.1);
            // Up, and out of the reach of everything on the island.
            hunter_state.noclip = true;
            hunter.translation.y = ground + 1.75 + t * (params.ship_height - 3.0);
            if t >= 1.0 {
                if !session.over() {
                    session.ending = Some(Ending::Extracted);
                }
                Extraction::Beaming { t: 1.0 }
            } else {
                Extraction::Beaming { t }
            }
        }
    };
    session.extraction = next;

    let beam_on = matches!(next, Extraction::Waiting | Extraction::Beaming { .. });
    if let Ok((mut transform, mut visibility)) = beam.single_mut() {
        *visibility = if beam_on {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        let reach = params.ship_height;
        transform.scale = Vec3::new(1.0, reach, 1.0);
        transform.translation.y = -reach * 0.5;
    }
}

/// Death ends the hunt — any death, by teeth, lava or the sea.
fn end_on_death(vitals: Res<PlayerVitals>, mut session: ResMut<Session>) {
    if session.over() || vitals.health > 0.0 {
        return;
    }
    let cause = vitals
        .killed_by
        .clone()
        .unwrap_or_else(|| "killed".to_string());
    session.ending = Some(Ending::Died(cause));
}

/// The hunt-over screen. Bevy UI, per the HUD decision: shipped UI is not
/// egui.
fn show_the_summary(
    mut commands: Commands,
    session: Res<Session>,
    hunt: Res<Hunt>,
    armoury: Res<Armoury>,
    shown: Query<Entity, With<Summary>>,
) {
    let Some(ending) = &session.ending else {
        return;
    };
    if !shown.is_empty() {
        return;
    }
    info!("Hunt over: {}", ending.title());
    let minutes = session.elapsed / 60.0;
    let quarry = match (&session.quarry, hunt.kind) {
        _ if hunt.open() => format!("any animal: trophies {}\n", session.trophies),
        (Some(name), HuntType::Trophy) => {
            format!("quarry: {name}   trophies {}\n", session.trophies)
        }
        (Some(name), HuntType::Cull) if session.cull_done => {
            format!("cull: {name} - complete, a trophy\n")
        }
        (Some(name), HuntType::Cull) => format!(
            "cull: {name} - {} left on the island, no trophy\n",
            session.quarry_alive.unwrap_or(0)
        ),
        (Some(name), HuntType::Recovery) => format!(
            "recovery: {name}   lifted out {}   trophies {}\n",
            session.recovered, session.trophies
        ),
        (None, HuntType::Trophy) if session.survival_run => {
            "quarry: none left — it became a survival run\n".into()
        }
        _ => String::new(),
    };
    let unlocked = if session.unlocked.is_empty() {
        String::new()
    } else {
        format!(
            "unlocked, from your next hunt: {}\n",
            session.unlocked.join(", ")
        )
    };
    let culls = if session.culled.is_empty() {
        String::new()
    } else {
        format!("culled, no trophy: {}\n", tallied(&session.culled))
    };
    // With the hub, `Enter` goes back to it and `N` lands again with the
    // same choices; without it (`--no-hub`, every self-test) `Enter` is the
    // new hunt it always was.
    let next = if crate::hub::enabled() {
        "Enter — back to the hub   ·   N — the same hunt again, on a new island"
    } else {
        "Enter — a new hunt on a new island"
    };
    let text = format!(
        "{}\n\n{}   ·   {:.1} minutes\n{quarry}{culls}{unlocked}kills {}   captures {}\n\n{next}",
        ending.title(),
        hunt.name(),
        minutes,
        armoury.kills,
        armoury.captures,
    );
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(18.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.6)),
            Summary,
        ))
        .with_children(|summary| {
            summary.spawn((
                Text::new(crate::hud::glyph_safe(&text)),
                TextFont {
                    font_size: FontSize::Px(28.0),
                    ..default()
                },
                TextColor(Color::srgb(0.95, 0.97, 1.0)),
                TextLayout::justify(Justify::Center),
            ));
            // The hunt's photographs, the latest four: each the site of a
            // capture or a kill (`crate::photos`).
            let shown = session.photos.len().saturating_sub(4);
            if session.photos.is_empty() {
                return;
            }
            summary
                .spawn(Node {
                    flex_direction: FlexDirection::Row,
                    column_gap: Val::Px(14.0),
                    ..default()
                })
                .with_children(|row| {
                    for photo in &session.photos[shown..] {
                        row.spawn(Node {
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::Center,
                            row_gap: Val::Px(4.0),
                            ..default()
                        })
                        .with_children(|it| {
                            it.spawn((
                                ImageNode::new(photo.image.clone()),
                                Node {
                                    width: Val::Px(288.0),
                                    height: Val::Px(162.0),
                                    ..default()
                                },
                            ));
                            it.spawn((
                                Text::new(format!(
                                    "{} {}, {} at {:.0} min",
                                    crate::util::a_or_an(&photo.species),
                                    photo.species,
                                    photo.taken.name(),
                                    photo.hunt_seconds / 60.0
                                )),
                                TextFont {
                                    font_size: FontSize::Px(16.0),
                                    ..default()
                                },
                                TextColor(Color::srgb(0.85, 0.87, 0.9)),
                            ));
                        });
                    }
                });
        });
}

/// `Enter` after a hunt: a new island, everything reset. The island is the
/// one [`NextHunt`] describes, if the hub chose it, or a new one from the
/// clock.
#[expect(
    clippy::too_many_arguments,
    reason = "a new hunt resets the island, the hunter, the weapon, the climb \
              and the session, and takes down the summary"
)]
fn start_a_new_hunt(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mut requests: MessageReader<NewHunt>,
    mut session: ResMut<Session>,
    mut terrain: ResMut<TerrainParams>,
    mut next: ResMut<NextHunt>,
    mut chosen: ResMut<ChosenQuarry>,
    mut hunt: ResMut<Hunt>,
    mut rebuild: ResMut<crate::world::WorldRebuild>,
    mut vitals: ResMut<PlayerVitals>,
    params: Res<PlayerParams>,
    mut armoury: ResMut<Armoury>,
    mut climb: ResMut<crate::player::Climb>,
    summary: Query<Entity, With<Summary>>,
    player: Single<&mut Player>,
) {
    let asked = requests.read().count() > 0;
    if !(asked || (session.over() && keys.just_pressed(KeyCode::Enter))) {
        return;
    }
    for entity in &summary {
        commands.entity(entity).despawn();
    }
    let next = std::mem::take(&mut *next);
    terrain.seed = next.seed.unwrap_or_else(clock_seed);
    if let Some(biome) = next.biome {
        terrain.biome = biome;
    }
    if let Some(quarry) = next.quarry {
        chosen.0 = quarry;
    }
    if let Some((kind, rifle, any_animal, darts)) = next.hunt {
        hunt.kind = kind;
        hunt.rifle = rifle;
        hunt.any_animal = any_animal;
        hunt.darts = darts;
    }
    rebuild.requested = true;
    *vitals = PlayerVitals {
        health: params.max_health,
        ..default()
    };
    *armoury = Armoury::default();
    *climb = crate::player::Climb::default();
    *session = Session {
        sea_armed: true,
        ..default()
    };
    player.into_inner().noclip = false;
    info!(
        "A new hunt, on {} island {}",
        terrain.biome.name(),
        terrain.seed
    );
}

/// A seed from the clock: the new island, the quarry, the sea.
fn clock_seed() -> u32 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() ^ d.as_secs() as u32)
        .unwrap_or(0x5EED)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DESIGN.md, "What the HUD shows": an open hunt shows the whole roster
    /// with the dangerous marked; a named hunt the quarry and what can kill
    /// you, not the harmless rest; survival only what can kill you. No hunt
    /// shows a species that is not on the island, and none shows positions —
    /// there are none in the census to show.
    #[test]
    fn each_hunt_shows_what_it_has_a_decision_about() {
        let census = |name: &str, alive, dangerous| Census {
            name: name.into(),
            alive,
            captured: 0,
            dangerous,
        };
        let session = Session {
            quarry: Some("Stegosaurus".into()),
            quarry_alive: Some(9),
            census: vec![
                census("Allosaurus", 3, true),
                census("Tyrannosaurus", 0, true),
                census("Stegosaurus", 9, false),
                census("Triceratops", 5, false),
            ],
            ..default()
        };
        let text = |kind, open| island_lines(&session, kind, open).join("\n");

        let open = text(HuntType::Trophy, true);
        assert!(open.contains("DANGER  Allosaurus 3"), "{open}");
        assert!(
            open.contains("Triceratops 5"),
            "the open hunt shows the harmless: {open}"
        );
        assert!(
            !open.contains("quarry"),
            "an open hunt has no quarry: {open}"
        );

        let named = text(HuntType::Trophy, false);
        assert!(named.contains("quarry: Stegosaurus — 9"), "{named}");
        assert!(named.contains("Allosaurus 3"), "what can kill you: {named}");
        assert!(
            !named.contains("Triceratops"),
            "the harmless rest is noise: {named}"
        );

        let survival = text(HuntType::Survival, false);
        assert!(survival.contains("Allosaurus 3"), "{survival}");
        assert!(!survival.contains("Stegosaurus"), "{survival}");

        for shown in [open, named, survival] {
            assert!(
                !shown.contains("Tyrannosaurus"),
                "a species with none left is not a danger: {shown}"
            );
        }
    }

    /// Andrew, 2026-12-15: on a named hunt "other species no pay but can show
    /// up in list of culls". What was captured since the last census is
    /// read species by species; the named hunt's HUD lists the culls with
    /// their counts, and nothing in them is a trophy.
    #[test]
    fn a_named_hunt_lists_other_captures_as_culls() {
        let census = |name: &str, captured| Census {
            name: name.into(),
            alive: 3,
            captured,
            dangerous: false,
        };
        let before = vec![census("Stegosaurus", 0), census("Triceratops", 1)];
        let now = vec![census("Stegosaurus", 2), census("Triceratops", 1)];
        assert_eq!(rises(&before, &now), vec![("Stegosaurus".to_string(), 2)]);
        assert!(rises(&now, &now).is_empty());
        assert!(rises(&[], &now).is_empty(), "a first census is no capture");

        let session = Session {
            quarry: Some("Triceratops".into()),
            quarry_alive: Some(3),
            culled: vec![
                "Stegosaurus".into(),
                "Gallimimus".into(),
                "Stegosaurus".into(),
            ],
            ..default()
        };
        assert_eq!(tallied(&session.culled), "Stegosaurus 2, Gallimimus 1");
        let named = island_lines(&session, HuntType::Trophy, false).join("\n");
        assert!(
            named.contains("culled, no trophy: Stegosaurus 2, Gallimimus 1"),
            "{named}"
        );
        assert_eq!(session.trophies, 0);
    }

    /// The lake does not count as the sea. DESIGN.md: "a lake does not save
    /// you, the ocean might" — so the marine roll must never fire in a lake,
    /// and the only way to know is to ask the one heightfield.
    #[test]
    fn a_lake_is_not_the_sea() {
        // Seeds 2 and 3 roll no volcano, so they get a lake.
        for seed in [2, 3] {
            let field = Heightfield::generate(&TerrainParams { seed, ..default() });
            let lake = field.lake().expect("a volcano-free island has a lake");
            assert!(
                in_a_lake(&field, lake.center),
                "seed {seed}: the lake's centre"
            );
            assert!(
                !in_a_lake(&field, Vec2::new(1400.0, 1400.0)),
                "seed {seed}: the open sea is not the lake",
            );
        }
    }

    /// Every ending has something to say on the summary.
    #[test]
    fn every_ending_has_a_title() {
        for ending in [
            Ending::Died("killed by a Tyrannosaurus".into()),
            Ending::Extracted,
            Ending::Finished,
            Ending::IslandCleared,
        ] {
            assert!(!ending.title().is_empty());
        }
        assert!(
            Ending::Died("taken by a Mosasaurus".into())
                .title()
                .contains("Mosasaurus")
        );
    }
}
