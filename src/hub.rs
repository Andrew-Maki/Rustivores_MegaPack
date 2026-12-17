//! The hub: the screen before landing (M5).
//!
//! Andrew's calls, 2026-12-14 (DESIGN.md, M5): the hub **comes before
//! landing** and is not the island compound. In it the player chooses
//!
//! * **the island** — tropical or glacier;
//! * **the hunt** — hunt and survive, a named trophy hunt, or a trophy hunt
//!   for any animal;
//! * **the weapon** — the survival weapons of [`Rifle::ALL`], those the
//!   hunter's trophies have not opened shown locked ([`crate::progression`]),
//!   chosen here and only here; a trophy hunt carries the
//!   tranquiliser and nothing else, shown fixed;
//! * **the quarry** — for a named hunt, a species that can live on that
//!   island, guaranteed to be on it ([`crate::creatures::roll_roster_with`]),
//!   or "random", which is the old behaviour;
//! * **the seed** — a new island every visit unless the player picks one;
//!
//! and can visit **the trophy room** — one mount per capture, built from the
//! saved species, labelled with species, date and island — and **the
//! settings** that matter to a player: the quality preset and the three audio
//! buses, saved through the existing settings path.
//!
//! # How it sits on top of the game
//!
//! The hub is a resource ([`Hub`]) with an `open` flag, not a Bevy state: the
//! island keeps existing underneath it, which is what lets `--no-hub` and every
//! self-test run exactly as before. While it is open:
//!
//! * **virtual time is paused**, so nothing on the island moves, senses,
//!   decides, bleeds or bites — every system reads `Time` and sees no time
//!   pass. The player cannot be killed behind the menu.
//! * **the island camera is switched off** (not drawn, so it costs nothing)
//!   and the room's own camera, on its own [`RenderLayers`], draws the trophy
//!   room behind the menu. The HUD, map and summary are pinned to the island
//!   camera with `IsDefaultUiCamera`, so they vanish with it.
//! * **the keyboard and mouse buttons are the hub's**: read in `PreUpdate`
//!   and then cleared, so no hunt system sees a key — no `E` calling the ship,
//!   no `Tab` changing the hunt, no `Enter` starting one behind the menu.
//!   `F12` still takes a screenshot. The cursor is released.
//!
//! **Land** puts the choices in [`NextHunt`] and sends the same [`NewHunt`]
//! the summary's `Enter` always sent; the new hunt applies them — [`Hunt`],
//! the chosen quarry, the island's kind and seed — rebuilds the island and
//! resets the hunt. After a hunt, `Enter` on the summary comes back here, and `N` lands
//! again with the same choices on a new island.
//!
//! The hub shows only on a bare launch (or with `--hub`). Any other flag —
//! every self-test, `--shot`, `--seed`, `--hunt`, `--rifle`, the dev views —
//! skips it, as does `--no-hub`, so nothing that existed before changes.
//!
//! **The hunters page** — several named hunters, each with their own
//! trophies, unlocks and remembered choices — is its own module,
//! [`hunters_page`], over [`crate::hunters`]; the active hunter is the
//! [`Profile`], so every other page follows a switch without knowing.

mod hunters_page;

use bevy::camera::visibility::RenderLayers;
use bevy::ecs::hierarchy::ChildSpawnerCommands;
use bevy::ecs::system::SystemParam;
use bevy::input::InputSystems;
use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::light::CascadeShadowConfigBuilder;
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::picking::Pickable;
use bevy::picking::events::{PointerClick, PointerOut, PointerOver};
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use crate::audio::AudioParams;
use crate::creatures::Species;
use crate::creatures::mount::{self, MountMaterials, Prepared};
use crate::hud::glyph_safe;
use crate::hunters::Hunters;
use crate::player::Player;
use crate::profile::{Profile, ProfilePath};
use crate::session::{NewHunt, NextHunt, Session};
use crate::settings::{Quality, SettingsIo};
use crate::weapons::{Hunt, HuntType, Rifle, Weapon};
use crate::world::heightfield::{Biome, TerrainParams};
use serde::{Deserialize, Serialize};

/// The render layer the trophy room lives on, apart from the island (layer
/// 0): the island's sun does not light it and its lights do not light the
/// island.
pub const ROOM_LAYER: usize = 3;

/// Whether this run shows the hub. See [`wanted`].
pub fn enabled() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    wanted(&args)
}

/// The rule: `--no-hub` never; `--hub`, `--hub-shot`, `--trophy-shot` and
/// `--profiles-shot` and `--perks-shot` always; otherwise only a **bare launch**,
/// with nothing on the command line but a `--profile` or a `--profiles-dir`.
/// Every existing flag is a dev view, a self-test or a choice the hub would
/// make (`--hunt`, `--rifle`, `--seed`, `--island`), and each of them keeps the
/// behaviour it had before the hub.
pub fn wanted(args: &[String]) -> bool {
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    if has("--no-hub") {
        return false;
    }
    if has("--hub")
        || has("--hub-shot")
        || has("--trophy-shot")
        || has("--profiles-shot")
        || has("--perks-shot")
    {
        return true;
    }
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--profile" || arg == "--profiles-dir" {
            rest.next();
            continue;
        }
        return false;
    }
    true
}

/// The hub's pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Hunt,
    Trophies,
    Settings,
    /// Choosing, naming and deleting hunters: [`hunters_page`].
    Hunters,
}

impl Page {
    pub const ALL: [Page; 4] = [Page::Hunt, Page::Trophies, Page::Settings, Page::Hunters];

    fn next(self) -> Self {
        let at = Page::ALL.iter().position(|it| *it == self).unwrap_or(0);
        Page::ALL[(at + 1) % Page::ALL.len()]
    }
}

/// The hunts, as the player chooses them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HuntChoice {
    #[default]
    Survive,
    /// A named trophy hunt: the quarry's captures pay.
    Named,
    /// A trophy hunt for whatever turns up: every capture pays (Andrew,
    /// 2026-12-15).
    AnyAnimal,
    /// Remove every one of a species from the island (Andrew, 2026-12-15),
    /// with a survival weapon or the tranquiliser. A completed cull is a
    /// trophy.
    Cull,
    /// Specimen extraction (Andrew, 2026-12-16): dart one of a named species
    /// and hold the site until the ship lifts it out. Tranquiliser only; each
    /// one lifted is a trophy.
    Recovery,
}

impl HuntChoice {
    pub const ALL: [HuntChoice; 5] = [
        HuntChoice::Survive,
        HuntChoice::Named,
        HuntChoice::AnyAnimal,
        HuntChoice::Cull,
        HuntChoice::Recovery,
    ];

    pub fn name(self) -> &'static str {
        match self {
            HuntChoice::Survive => "hunt and survive",
            HuntChoice::Named => "named trophy hunt",
            HuntChoice::AnyAnimal => "any animal",
            HuntChoice::Cull => "cull",
            HuntChoice::Recovery => "recovery",
        }
    }

    pub fn of(hunt: &Hunt) -> Self {
        match (hunt.kind, hunt.any_animal) {
            (HuntType::Survival, _) => HuntChoice::Survive,
            (HuntType::Trophy, false) => HuntChoice::Named,
            (HuntType::Trophy, true) => HuntChoice::AnyAnimal,
            (HuntType::Cull, _) => HuntChoice::Cull,
            (HuntType::Recovery, _) => HuntChoice::Recovery,
        }
    }
}

/// What the armoury offers for a hunt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Armoury {
    /// A survival hunt: pick one, keep it. Every entry of [`Rifle::ALL`].
    Choose(&'static [Rifle]),
    /// A trophy hunt: this and nothing else. DESIGN.md: "trophy hunters
    /// carry no lethal weapon".
    Fixed(Weapon),
    /// A cull: the tranquiliser, or one of these.
    Either(&'static [Rifle]),
}

/// Everything the hub chooses, and nothing else.
#[derive(Clone, Debug, PartialEq)]
pub struct Choices {
    pub biome: Biome,
    pub hunt: HuntChoice,
    /// The survival weapon. Kept while a trophy hunt is chosen, so switching
    /// back finds the rifle that was picked.
    pub rifle: Rifle,
    /// A cull with the tranquiliser rather than [`Self::rifle`].
    pub darts: bool,
    /// The named quarry, by species name; `None` is "random".
    pub quarry: Option<String>,
    pub seed: u32,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            biome: Biome::default(),
            hunt: HuntChoice::default(),
            rifle: Rifle::default(),
            darts: false,
            quarry: None,
            seed: fresh_seed(),
        }
    }
}

impl Choices {
    /// Write the choices into the hunt. Only the fields the hub owns are
    /// touched, so anything else a [`Hunt`] grows is left as it was.
    pub fn apply(&self, hunt: &mut Hunt) {
        (hunt.kind, hunt.rifle, hunt.any_animal, hunt.darts) = self.hunt_fields();
    }

    /// The hunt's kind, the survival weapon, whether it is for any animal,
    /// and whether a cull carries the tranquiliser: what
    /// [`apply`](Self::apply) writes, as [`NextHunt`] carries it.
    pub fn hunt_fields(&self) -> (HuntType, Rifle, bool, bool) {
        let kind = match self.hunt {
            HuntChoice::Survive => HuntType::Survival,
            HuntChoice::Named | HuntChoice::AnyAnimal => HuntType::Trophy,
            HuntChoice::Cull => HuntType::Cull,
            HuntChoice::Recovery => HuntType::Recovery,
        };
        (
            kind,
            self.rifle,
            self.hunt == HuntChoice::AnyAnimal,
            self.hunt == HuntChoice::Cull && self.darts,
        )
    }

    /// The species the island must hold: on a named hunt, a cull or a
    /// recovery with one picked.
    pub fn chosen_quarry(&self) -> Option<String> {
        match self.hunt {
            HuntChoice::Named | HuntChoice::Cull | HuntChoice::Recovery => self.quarry.clone(),
            _ => None,
        }
    }

    /// Every species that can live on the chosen island, which is every one
    /// the quarry row offers. Andrew: "only species that can live on the
    /// chosen island are offered".
    pub fn quarries(&self) -> Vec<String> {
        Species::pool_for(self.biome)
            .into_iter()
            .map(|it| it.name)
            .collect()
    }

    /// Change island, dropping a quarry that cannot live on the new one.
    pub fn set_biome(&mut self, biome: Biome) {
        self.biome = biome;
        if let Some(quarry) = &self.quarry
            && !self.quarries().contains(quarry)
        {
            self.quarry = None;
        }
    }

    /// What the armoury row offers.
    pub fn armoury(&self) -> Armoury {
        match self.hunt {
            HuntChoice::Survive => Armoury::Choose(Rifle::ALL),
            HuntChoice::Named | HuntChoice::AnyAnimal | HuntChoice::Recovery => {
                Armoury::Fixed(Weapon::Tranquiliser)
            }
            HuntChoice::Cull => Armoury::Either(Rifle::ALL),
        }
    }

    /// The hunt in a few lines, for the card beside the choices.
    pub fn describe(&self) -> String {
        let mut hunt = Hunt::default();
        self.apply(&mut hunt);
        let island = format!("{} island {}", self.biome.name(), self.seed).to_uppercase();
        let what = match self.hunt {
            HuntChoice::Survive => format!(
                "Hunt and survive, with the {}.\nGet to the obelisk and call the ship, or \
                 put down every predator.\nIt pays no trophies.",
                hunt.weapon().name()
            ),
            HuntChoice::Named => format!(
                "A trophy hunt for {}.\nTranquiliser only: nothing you carry can kill.\n\
                 Each one you bring back alive is a trophy and a mount.",
                match &self.quarry {
                    Some(name) => format!("the {name}, which will be on the island"),
                    None => "a species named when you land".to_string(),
                }
            ),
            HuntChoice::AnyAnimal => "A trophy hunt for any animal.\nTranquiliser only. Take \
                                      whatever you like:\neach one you bring back alive is a \
                                      trophy and a mount."
                .to_string(),
            HuntChoice::Cull => format!(
                "A cull of {}.\nRemove every one from the island, with the {}.\nWhen the last \
                 is gone, the cull is a trophy and a mount.",
                match &self.quarry {
                    Some(name) => format!("the {name}, which will be on the island"),
                    None => "a species named when you land".to_string(),
                },
                hunt.weapon().name()
            ),
            HuntChoice::Recovery => format!(
                "A recovery of {}.\nTranquiliser only. Dart one, and the ship comes for it:\n\
                 hold the site until it lifts the animal out.\nWhatever smells it will come. \
                 Each one lifted is a trophy and a mount.",
                match &self.quarry {
                    Some(name) => format!("the {name}, which will be on the island"),
                    None => "a species named when you land".to_string(),
                }
            ),
        };
        format!("{island}\n\n{what}")
    }
}

/// A seed from the clock, for a new island.
fn fresh_seed() -> u32 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() ^ (d.as_secs() as u32).rotate_left(13))
        .unwrap_or(0x5EED);
    // Short enough to read and type.
    crate::util::hash3(now, 0x4B0B, 1) % 1_000_000
}

/// One line of a page the keyboard can stand on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Island,
    Hunt,
    Weapon,
    Quarry,
    Seed,
    Land,
    Quality,
    Master,
    Effects,
    Music,
}

/// The rows of a page the keyboard visits, in order. A row with nothing to
/// choose — the fixed tranquiliser, the quarry on any hunt but a named one —
/// is drawn but skipped.
pub fn rows(page: Page, choices: &Choices) -> Vec<Row> {
    match page {
        Page::Hunt => {
            let mut rows = vec![Row::Island, Row::Hunt];
            if matches!(choices.hunt, HuntChoice::Survive | HuntChoice::Cull) {
                rows.push(Row::Weapon);
            }
            if matches!(
                choices.hunt,
                HuntChoice::Named | HuntChoice::Cull | HuntChoice::Recovery
            ) {
                rows.push(Row::Quarry);
            }
            rows.extend([Row::Seed, Row::Land]);
            rows
        }
        Page::Settings => vec![Row::Quality, Row::Master, Row::Effects, Row::Music],
        // The hunters page keeps its own place: `hunters_page::HuntersPage`.
        Page::Trophies | Page::Hunters => Vec::new(),
    }
}

/// The three audio buses the settings page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    Master,
    Effects,
    Music,
}

impl Bus {
    fn level(self, audio: &mut AudioParams) -> (&mut f32, &mut bool) {
        match self {
            Bus::Master => (&mut audio.master_volume, &mut audio.master_muted),
            Bus::Effects => (&mut audio.sfx_volume, &mut audio.sfx_muted),
            Bus::Music => (&mut audio.music_volume, &mut audio.music_muted),
        }
    }
}

/// The hub's state.
#[derive(Resource)]
pub struct Hub {
    pub open: bool,
    pub page: Page,
    /// Index into [`rows`] for the page.
    pub row: usize,
    pub choices: Choices,
    /// The trophy the room is looking at.
    pub trophy: usize,
    /// Digits typed into the seed row, while typing.
    pub typing: Option<String>,
    /// Whether this run has a hub at all.
    pub enabled: bool,
    /// What the hunter's trophies have opened in the armoury, kept up to
    /// date by [`crate::progression`].
    pub opened: crate::progression::Opened,
}

impl Hub {
    fn row(&self) -> Option<Row> {
        rows(self.page, &self.choices).get(self.row).copied()
    }

    fn clamp_row(&mut self) {
        let count = rows(self.page, &self.choices).len();
        self.row = self.row.min(count.saturating_sub(1));
    }
}

/// Everything the hub can be asked to do, by a key or a click. Also a
/// component: a clickable thing on screen carries the action it performs.
#[derive(Message, Component, Clone, Debug, PartialEq)]
pub enum HubAction {
    /// Come back to the hub from the summary.
    Open,
    /// Land again with the same choices, on a new island.
    Again,
    Page(Page),
    NextPage,
    Back,
    Up,
    Down,
    Left,
    Right,
    /// Space: mute a bus, land from the land row, a new seed from the seed
    /// row.
    Toggle,
    Biome(Biome),
    Hunt(HuntChoice),
    Rifle(Rifle),
    /// A cull with the tranquiliser.
    Darts,
    Quarry(Option<String>),
    NewSeed,
    SeedStep(i64),
    Digit(u32),
    Backspace,
    Land,
    Quit,
    Quality(Quality),
    Volume(Bus, i32),
    Mute(Bus),
    Trophy(usize),
    TrophyStep(i64),
    /// Anything on the hunters page, done by [`hunters_page::act`].
    Hunter(hunters_page::HunterAction),
}

/// The room's numbers, for a dev panel. Andrew does not edit code to tune.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct HubParams {
    /// 1 is life size.
    pub mount_scale: f32,
    /// Longer than this, nose to tail or floor to crown, and a mount is shown
    /// scaled down to it — a Brachiosaurus would otherwise fill the hall.
    pub max_mount_size: f32,
    /// Which way the mounts face, degrees: 90 is side-on with the head to
    /// the right; less turns them towards the viewer.
    pub mount_heading_degrees: f32,
    pub plinth_height: f32,
    /// Stone showing round the animal on its plinth, metres.
    pub plinth_margin: f32,
    /// Floor between one plinth and the next.
    pub mount_gap: f32,
    /// The plinth waiting for a first trophy, when there are none.
    pub empty_plinth_width: f32,
    pub camera_fov_degrees: f32,
    /// How much room round a mount the view leaves, as a multiple of what
    /// would just fit it.
    pub frame_margin: f32,
    /// How far above the mount the view looks down from, degrees.
    pub camera_rise_degrees: f32,
    /// How far the mount sits above the middle of the screen, as a share of
    /// its height, so the card at the bottom does not cover its feet.
    pub frame_lift: f32,
    /// How quickly the view moves to the next mount, per second.
    pub camera_ease: f32,
    pub key_light_lux: f32,
    pub fill_light_lux: f32,
    pub ambient_brightness: f32,
    /// Where the room's fog starts and ends, metres: the hall fades into the
    /// dark rather than ending at an edge.
    pub fog_start: f32,
    pub fog_end: f32,
    pub label_font: f32,
    pub menu_font: f32,
}

impl Default for HubParams {
    fn default() -> Self {
        Self {
            mount_scale: 1.0,
            max_mount_size: 14.0,
            mount_heading_degrees: 62.0,
            plinth_height: 0.6,
            plinth_margin: 0.5,
            mount_gap: 2.5,
            empty_plinth_width: 3.0,
            camera_fov_degrees: 38.0,
            frame_margin: 1.25,
            camera_rise_degrees: 9.0,
            frame_lift: 0.22,
            camera_ease: 3.5,
            key_light_lux: 9000.0,
            fill_light_lux: 2500.0,
            ambient_brightness: 350.0,
            fog_start: 35.0,
            fog_end: 120.0,
            label_font: 15.0,
            menu_font: 20.0,
        }
    }
}

/// One plinth in the row, in room coordinates: x along the row, z towards
/// the viewer, y up from the floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub centre_x: f32,
    /// The plinth's top, as wide and deep as the animal plus the margin.
    pub width: f32,
    pub depth: f32,
    /// Floor to the mount's highest point.
    pub top: f32,
}

/// Lay mounts of these sizes (already scaled and turned) out in a row, a
/// plinth each, left to right in the order taken. None is empty: with no
/// trophies the room has one bare plinth waiting.
pub fn lay_out(sizes: &[Vec3], params: &HubParams) -> Vec<Slot> {
    let mut slots = Vec::with_capacity(sizes.len().max(1));
    let mut cursor = 0.0;
    // Framed as if something two metres tall stood on it, so the bare plinth
    // reads as a plinth rather than filling the screen.
    let empty = [Vec3::new(
        params.empty_plinth_width,
        2.0,
        params.empty_plinth_width * 0.6,
    )];
    let sizes = if sizes.is_empty() { &empty[..] } else { sizes };
    for size in sizes {
        let width = size.x + params.plinth_margin * 2.0;
        slots.push(Slot {
            centre_x: cursor + width * 0.5,
            width,
            depth: size.z + params.plinth_margin * 2.0,
            top: params.plinth_height + size.y,
        });
        cursor += width + params.mount_gap;
    }
    slots
}

/// The scale a mount is shown at: [`HubParams::mount_scale`], and smaller
/// for anything bigger than [`HubParams::max_mount_size`].
pub fn mount_scale(size: Vec3, params: &HubParams) -> f32 {
    let largest = size.max_element().max(0.01);
    params.mount_scale * (params.max_mount_size / (largest * params.mount_scale)).min(1.0)
}

/// Where the camera stands, and what it looks at, to show one plinth and its
/// animal whole.
pub fn frame(slot: &Slot, params: &HubParams, aspect: f32) -> (Vec3, Vec3) {
    let half_fov = (params.camera_fov_degrees.to_radians() * 0.5).max(0.05);
    let tall = slot.top.max(0.5);
    let target = Vec3::new(slot.centre_x, tall * (0.5 - params.frame_lift * 0.5), 0.0);
    let half_height = tall * (0.5 + params.frame_lift * 0.5);
    let half_width = slot.width * 0.5;
    let distance = (half_height / half_fov.tan())
        .max(half_width / (half_fov.tan() * aspect.max(0.1)))
        * params.frame_margin
        + slot.depth * 0.5;
    let rise = params.camera_rise_degrees.to_radians();
    let eye = target + Vec3::new(0.0, rise.sin(), rise.cos()) * distance.max(3.0);
    (eye, target)
}

/// What the room holds right now.
#[derive(Resource, Default)]
struct HubScene {
    camera: Option<Entity>,
    slots: Vec<Slot>,
    /// How many trophies the room was built for, and for which hunter
    /// ([`Hunters::generation`]).
    built_for: (usize, u32),
    /// The scale each mount is shown at, 1 for life size.
    scales: Vec<f32>,
}

/// The room's view, eased towards what it should be showing. Apart from
/// [`HubScene`] because it changes every frame and the menu redraws when the
/// scene does.
#[derive(Resource, Default)]
struct RoomView {
    eye: Vec3,
    target: Vec3,
    /// Jump straight there next frame rather than easing.
    snap: bool,
}

/// Everything the hub spawns, room and menu, so closing it takes it all.
#[derive(Component)]
struct HubEntity;

/// The menu's root, rebuilt whenever what it shows changes.
#[derive(Component)]
struct HubUi;

/// A clickable thing's resting colour, for the hover to return to.
#[derive(Component)]
struct Chip {
    base: Color,
}

/// A label under a mount, placed on screen each frame.
#[derive(Component)]
struct MountLabel(usize);

const AMBER: Color = Color::srgb(0.93, 0.66, 0.24);
const CHIP: Color = Color::srgba(1.0, 1.0, 1.0, 0.07);
const LIGHT: Color = Color::srgb(0.93, 0.94, 0.95);
const DIM: Color = Color::srgb(0.55, 0.57, 0.60);
const DARK: Color = Color::srgb(0.08, 0.07, 0.05);
const PANEL: Color = Color::srgba(0.02, 0.025, 0.03, 0.80);

pub struct HubPlugin;

impl Plugin for HubPlugin {
    fn build(&self, app: &mut App) {
        let enabled = enabled();
        let mut hub = Hub {
            open: enabled,
            page: Page::Hunt,
            row: 0,
            choices: Choices::default(),
            trophy: 0,
            typing: None,
            enabled,
            opened: default(),
        };
        if crate::devtools::has_flag("--trophy-shot") {
            hub.page = Page::Trophies;
        }
        if enabled {
            info!("Hub: open — choose a hunt and land (--no-hub skips it)");
        }
        app.insert_resource(hub)
            .init_resource::<HubParams>()
            .init_resource::<HubScene>()
            .init_resource::<RoomView>()
            .init_resource::<MountMaterials>()
            .add_message::<HubAction>()
            .add_systems(PostStartup, take_the_island_as_found)
            .add_systems(
                PreUpdate,
                (hunters_page::read_the_keys, read_the_keys)
                    .chain()
                    .after(InputSystems),
            )
            .add_systems(
                Update,
                (
                    mark_the_island_camera,
                    read_the_clicks,
                    act,
                    hunters_page::act,
                    hold_the_island,
                    build_the_room,
                    draw_the_menu,
                    frame_the_room,
                    place_the_labels,
                    hover,
                )
                    .chain(),
            );
        hunters_page::build(app);
        let shot = if crate::devtools::has_flag("--hub-shot") {
            Some(Shot::hub())
        } else if crate::devtools::has_flag("--trophy-shot") {
            Some(Shot::trophies())
        } else if crate::devtools::has_flag("--perks-shot") {
            Some(Shot::perks())
        } else {
            None
        };
        if let Some(shot) = shot {
            app.insert_resource(shot)
                .add_systems(Update, run_the_shot.before(read_the_clicks));
        }
    }
}

/// The first visit starts from whatever the launch set up: the saved island
/// kind and the hunt the flags (or the defaults) chose — and then, on a
/// launch that shows the hub, from the choices it last landed with.
fn take_the_island_as_found(
    mut hub: ResMut<Hub>,
    terrain: Res<TerrainParams>,
    hunt: Res<Hunt>,
    profile: Res<Profile>,
) {
    hub.choices.biome = terrain.biome;
    hub.choices.hunt = HuntChoice::of(&hunt);
    hub.choices.rifle = hunt.rifle;
    hub.choices.darts = hunt.darts;
    if hub.enabled
        && let Some(last) = &profile.last_hunt
    {
        last.restore(&mut hub.choices);
        info!("Hub: as last time — {}", hub.choices.hunt.name());
    }
}

/// The choices kept between launches: everything but the seed, because a
/// new launch is a new island unless one is typed in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Remembered {
    pub biome: Biome,
    pub hunt: HuntChoice,
    pub rifle: Rifle,
    pub quarry: Option<String>,
    /// A cull with the tranquiliser.
    #[serde(default)]
    pub darts: bool,
}

impl Remembered {
    pub fn of(choices: &Choices) -> Self {
        Self {
            biome: choices.biome,
            hunt: choices.hunt,
            rifle: choices.rifle,
            quarry: choices.quarry.clone(),
            darts: choices.darts,
        }
    }

    /// Put them back, through `set_biome` so a quarry that cannot live on
    /// the island — a species renamed or removed since — is dropped.
    pub fn restore(&self, choices: &mut Choices) {
        choices.hunt = self.hunt;
        choices.rifle = self.rifle;
        choices.darts = self.darts;
        choices.quarry = self.quarry.clone();
        choices.set_biome(self.biome);
    }
}

/// The HUD, the map and the summary belong to the island camera, so they go
/// when it is switched off behind the hub. Without the marker they would
/// follow the highest-order camera — the room's.
fn mark_the_island_camera(mut commands: Commands, added: Query<Entity, Added<Player>>) {
    for camera in &added {
        commands.entity(camera).insert(IsDefaultUiCamera);
    }
}

/// The keyboard and the wheel, before anything in `Update` can see them.
///
/// Closed, this only listens on the summary: `Enter` back to the hub, `N`
/// for the same hunt again — and takes the key, so the summary's own `Enter`
/// does not also start a hunt. Open, it reads everything and then clears it,
/// which is how the hub holds the island's input: no hunt system sees a key
/// or a button while it is up.
fn read_the_keys(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut wheel: MessageReader<MouseWheel>,
    hub: Res<Hub>,
    session: Res<Session>,
    mut actions: MessageWriter<HubAction>,
) {
    if !hub.open {
        if hub.enabled && session.over() {
            if keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter) {
                keys.clear_just_pressed(KeyCode::Enter);
                keys.clear_just_pressed(KeyCode::NumpadEnter);
                actions.write(HubAction::Open);
            } else if keys.just_pressed(KeyCode::KeyN) {
                keys.clear_just_pressed(KeyCode::KeyN);
                actions.write(HubAction::Again);
            }
        }
        wheel.clear();
        return;
    }

    let row = hub.row();
    let typing_seed = row == Some(Row::Seed);
    for key in keys.get_just_pressed() {
        let action = match key {
            KeyCode::ArrowUp | KeyCode::KeyW => Some(HubAction::Up),
            KeyCode::ArrowDown | KeyCode::KeyS => Some(HubAction::Down),
            KeyCode::ArrowLeft | KeyCode::KeyA => Some(HubAction::Left),
            KeyCode::ArrowRight | KeyCode::KeyD => Some(HubAction::Right),
            KeyCode::Enter | KeyCode::NumpadEnter => Some(HubAction::Land),
            KeyCode::Tab => Some(HubAction::NextPage),
            KeyCode::Escape => Some(HubAction::Back),
            KeyCode::Space => Some(HubAction::Toggle),
            KeyCode::KeyR if hub.page == Page::Hunt => Some(HubAction::NewSeed),
            KeyCode::KeyT => Some(HubAction::Page(Page::Trophies)),
            KeyCode::PageUp => Some(HubAction::TrophyStep(-5)),
            KeyCode::PageDown => Some(HubAction::TrophyStep(5)),
            KeyCode::Home => Some(HubAction::Trophy(0)),
            KeyCode::End => Some(HubAction::Trophy(usize::MAX)),
            KeyCode::Backspace if typing_seed => Some(HubAction::Backspace),
            other if typing_seed => digit(*other).map(HubAction::Digit),
            _ => None,
        };
        if let Some(action) = action {
            actions.write(action);
        }
    }
    if hub.page == Page::Trophies {
        let mut lines = 0.0;
        for event in wheel.read() {
            lines += match event.unit {
                MouseScrollUnit::Line => event.y,
                MouseScrollUnit::Pixel => event.y / 40.0,
            };
        }
        if lines.abs() >= 0.5 {
            actions.write(HubAction::TrophyStep(-lines.signum() as i64));
        }
    } else {
        wheel.clear();
    }

    // The hub has the keyboard: nothing behind it sees a key. `F12` is kept,
    // so a screenshot of the hub can be taken by hand.
    let screenshot = keys.just_pressed(KeyCode::F12);
    keys.reset_all();
    buttons.reset_all();
    if screenshot {
        keys.press(KeyCode::F12);
    }
}

fn digit(key: KeyCode) -> Option<u32> {
    let digits = [
        (KeyCode::Digit0, KeyCode::Numpad0),
        (KeyCode::Digit1, KeyCode::Numpad1),
        (KeyCode::Digit2, KeyCode::Numpad2),
        (KeyCode::Digit3, KeyCode::Numpad3),
        (KeyCode::Digit4, KeyCode::Numpad4),
        (KeyCode::Digit5, KeyCode::Numpad5),
        (KeyCode::Digit6, KeyCode::Numpad6),
        (KeyCode::Digit7, KeyCode::Numpad7),
        (KeyCode::Digit8, KeyCode::Numpad8),
        (KeyCode::Digit9, KeyCode::Numpad9),
    ];
    digits
        .iter()
        .position(|(row, pad)| *row == key || *pad == key)
        .map(|it| it as u32)
}

/// A click on anything carrying a [`HubAction`] does it — or on its text,
/// which hands the click to its parent.
fn read_the_clicks(
    hub: Res<Hub>,
    mut clicks: MessageReader<PointerClick>,
    targets: Query<(Option<&HubAction>, Option<&ChildOf>)>,
    mut actions: MessageWriter<HubAction>,
) {
    for click in clicks.read() {
        if !hub.open || click.button != PointerButton::Primary {
            continue;
        }
        let mut at = Some(click.entity);
        for _ in 0..3 {
            let Some(entity) = at else {
                break;
            };
            let Ok((action, parent)) = targets.get(entity) else {
                break;
            };
            if let Some(action) = action {
                actions.write(action.clone());
                break;
            }
            at = parent.map(|it| it.parent());
        }
    }
}

/// What the hub writes when it lands.
#[derive(SystemParam)]
struct Landing<'w> {
    next: ResMut<'w, NextHunt>,
    new_hunt: MessageWriter<'w, NewHunt>,
    exit: MessageWriter<'w, AppExit>,
    /// Where the choices are remembered, with the trophies.
    path: Res<'w, ProfilePath>,
}

/// Do what was asked.
fn act(
    mut actions: MessageReader<HubAction>,
    mut hub: ResMut<Hub>,
    mut view: ResMut<RoomView>,
    mut profile: ResMut<Profile>,
    mut audio: ResMut<AudioParams>,
    mut io: ResMut<SettingsIo>,
    mut landing: Landing,
) {
    let trophies = profile.trophies.len();
    for action in actions.read() {
        let action = resolve(&hub, action.clone(), io.apply_quality.or(io.quality));
        match action {
            HubAction::Open => {
                hub.open = true;
                hub.page = Page::Hunt;
                hub.row = 0;
                hub.typing = None;
                // A new island every visit, unless the player picks one.
                hub.choices.seed = fresh_seed();
                hub.trophy = trophies.saturating_sub(1);
                view.snap = true;
                info!("Hub: open");
            }
            HubAction::Again => {
                *landing.next = NextHunt::default();
                landing.new_hunt.write(NewHunt);
                info!("Hub: the same hunt again, on a new island");
            }
            HubAction::Page(page) => {
                hub.page = page;
                hub.row = 0;
                hub.typing = None;
            }
            HubAction::NextPage => {
                hub.page = hub.page.next();
                hub.row = 0;
                hub.typing = None;
            }
            HubAction::Back => {
                if hub.page != Page::Hunt {
                    hub.page = Page::Hunt;
                    hub.row = 0;
                }
                hub.typing = None;
            }
            HubAction::Up => {
                hub.row = hub.row.saturating_sub(1);
                hub.typing = None;
            }
            HubAction::Down => {
                hub.row += 1;
                hub.clamp_row();
                hub.typing = None;
            }
            HubAction::Biome(biome) => {
                hub.choices.set_biome(biome);
                focus(&mut hub, Row::Island);
            }
            HubAction::Hunt(choice) => {
                hub.choices.hunt = choice;
                hub.clamp_row();
                focus(&mut hub, Row::Hunt);
            }
            HubAction::Rifle(rifle) => {
                // A locked weapon is shown, not chosen.
                if hub.opened.open(rifle) {
                    hub.choices.rifle = rifle;
                    hub.choices.darts = false;
                }
                focus(&mut hub, Row::Weapon);
            }
            HubAction::Darts => {
                hub.choices.darts = true;
                focus(&mut hub, Row::Weapon);
            }
            HubAction::Quarry(quarry) => {
                hub.choices.quarry = quarry;
                focus(&mut hub, Row::Quarry);
            }
            HubAction::NewSeed => {
                hub.choices.seed = fresh_seed();
                hub.typing = None;
                focus(&mut hub, Row::Seed);
            }
            HubAction::SeedStep(step) => {
                hub.choices.seed = (i64::from(hub.choices.seed) + step).rem_euclid(1 << 32) as u32;
                hub.typing = None;
                focus(&mut hub, Row::Seed);
            }
            HubAction::Digit(digit) => {
                let mut typed = hub.typing.take().unwrap_or_default();
                if typed.len() < 9 {
                    typed.push(char::from_digit(digit, 10).unwrap_or('0'));
                }
                hub.choices.seed = typed.parse().unwrap_or(0);
                hub.typing = Some(typed);
            }
            HubAction::Backspace => {
                let mut typed = hub
                    .typing
                    .take()
                    .unwrap_or_else(|| hub.choices.seed.to_string());
                typed.pop();
                hub.choices.seed = typed.parse().unwrap_or(0);
                hub.typing = Some(typed);
            }
            HubAction::Land => {
                // Andrew, 2026-12-14: the hub's choices are remembered
                // between launches. Saved on landing, with the trophies;
                // an unattended run has no profile and saves nothing.
                let remembered = Some(Remembered::of(&hub.choices));
                if profile.last_hunt != remembered {
                    profile.last_hunt = remembered;
                    if let Some(at) = &landing.path.0
                        && let Err(err) = profile.write(at)
                    {
                        error!(
                            "Hub: could not remember the choices in {}: {err}",
                            at.display()
                        );
                    }
                }
                land(&mut hub, &mut landing);
            }
            HubAction::Quit => {
                info!("Hub: quit");
                landing.exit.write(AppExit::Success);
            }
            HubAction::Quality(quality) => {
                io.apply_quality = Some(quality);
                save_settings(&mut io);
                focus(&mut hub, Row::Quality);
            }
            HubAction::Volume(bus, steps) => {
                let (level, _) = bus.level(&mut audio);
                *level = ((*level * 10.0).round() + steps as f32).clamp(0.0, 10.0) / 10.0;
                save_settings(&mut io);
                focus(&mut hub, bus_row(bus));
            }
            HubAction::Mute(bus) => {
                let (_, muted) = bus.level(&mut audio);
                *muted = !*muted;
                save_settings(&mut io);
                focus(&mut hub, bus_row(bus));
            }
            HubAction::Trophy(index) => {
                hub.trophy = index.min(trophies.saturating_sub(1));
            }
            HubAction::TrophyStep(step) => {
                let last = trophies.saturating_sub(1) as i64;
                hub.trophy = (hub.trophy as i64 + step).clamp(0, last) as usize;
            }
            // Resolved into one of the above, or nothing on this row.
            HubAction::Left | HubAction::Right | HubAction::Toggle => {}
            // The hunters page's own: `hunters_page::act`.
            HubAction::Hunter(_) => {}
        }
    }
}

/// Turn a direction or a toggle into the concrete action it is on the row
/// the keyboard is standing on.
fn resolve(hub: &Hub, action: HubAction, quality: Option<Quality>) -> HubAction {
    let step = match action {
        HubAction::Left => -1,
        HubAction::Right => 1,
        HubAction::Toggle => 0,
        other => return other,
    };
    if hub.page == Page::Trophies {
        return HubAction::TrophyStep(step);
    }
    let choices = &hub.choices;
    let cycle = |at: usize, len: usize| (at as i64 + step).rem_euclid(len.max(1) as i64) as usize;
    let Some(row) = hub.row() else {
        return HubAction::Toggle;
    };
    match (row, step) {
        (Row::Seed, 0) => HubAction::NewSeed,
        (Row::Land, 0) => HubAction::Land,
        (Row::Master, 0) => HubAction::Mute(Bus::Master),
        (Row::Effects, 0) => HubAction::Mute(Bus::Effects),
        (Row::Music, 0) => HubAction::Mute(Bus::Music),
        (_, 0) | (Row::Land, _) => HubAction::Toggle,
        (Row::Island, _) => {
            let at = Biome::ALL.iter().position(|it| *it == choices.biome);
            HubAction::Biome(Biome::ALL[cycle(at.unwrap_or(0), Biome::ALL.len())])
        }
        (Row::Hunt, _) => {
            let at = HuntChoice::ALL.iter().position(|it| *it == choices.hunt);
            HubAction::Hunt(HuntChoice::ALL[cycle(at.unwrap_or(0), HuntChoice::ALL.len())])
        }
        (Row::Weapon, _) => {
            // Only what the hunter's trophies have opened — and on a cull,
            // the tranquiliser first.
            let mut open: Vec<Option<Rifle>> =
                hub.opened.open_rifles().into_iter().map(Some).collect();
            if choices.hunt == HuntChoice::Cull {
                open.insert(0, None);
            }
            let now = if choices.hunt == HuntChoice::Cull && choices.darts {
                None
            } else {
                Some(choices.rifle)
            };
            let at = open.iter().position(|it| *it == now);
            match open[cycle(at.unwrap_or(0), open.len())] {
                Some(rifle) => HubAction::Rifle(rifle),
                None => HubAction::Darts,
            }
        }
        (Row::Quarry, _) => {
            // "Random" first, then the island's species.
            let mut options = vec![None];
            options.extend(choices.quarries().into_iter().map(Some));
            let at = options.iter().position(|it| *it == choices.quarry);
            HubAction::Quarry(options[cycle(at.unwrap_or(0), options.len())].clone())
        }
        (Row::Seed, step) => HubAction::SeedStep(step),
        (Row::Quality, _) => {
            let at = Quality::ALL.iter().position(|it| Some(*it) == quality);
            // From "unknown", Right starts at the bottom and Left at the top.
            let at = at.unwrap_or(if step > 0 { Quality::ALL.len() - 1 } else { 0 });
            HubAction::Quality(Quality::ALL[cycle(at, Quality::ALL.len())])
        }
        (Row::Master, step) => HubAction::Volume(Bus::Master, step as i32),
        (Row::Effects, step) => HubAction::Volume(Bus::Effects, step as i32),
        (Row::Music, step) => HubAction::Volume(Bus::Music, step as i32),
    }
}

fn bus_row(bus: Bus) -> Row {
    match bus {
        Bus::Master => Row::Master,
        Bus::Effects => Row::Effects,
        Bus::Music => Row::Music,
    }
}

/// Put the keyboard on the row something was just clicked in.
fn focus(hub: &mut Hub, row: Row) {
    if let Some(at) = rows(hub.page, &hub.choices)
        .iter()
        .position(|it| *it == row)
    {
        hub.row = at;
    }
    hub.clamp_row();
}

/// Save the settings through the settings module's own path — never from an
/// unattended run.
fn save_settings(io: &mut SettingsIo) {
    if !crate::devtools::is_automated() {
        io.save = true;
    }
}

/// Write the choices into the game and land.
fn land(hub: &mut Hub, landing: &mut Landing) {
    let choices = hub.choices.clone();
    // Everything goes through the new hunt, which applies it all together —
    // see `NextHunt`.
    *landing.next = NextHunt {
        seed: Some(choices.seed),
        biome: Some(choices.biome),
        quarry: Some(choices.chosen_quarry()),
        hunt: Some(choices.hunt_fields()),
    };
    landing.new_hunt.write(NewHunt);
    hub.open = false;
    hub.typing = None;
    info!(
        "Hub: landing — {} on {} island {}{}, carrying the {}",
        choices.hunt.name(),
        choices.biome.name(),
        choices.seed,
        choices
            .chosen_quarry()
            .map(|it| format!(", quarry {it}"))
            .unwrap_or_default(),
        {
            let mut hunt = Hunt::default();
            choices.apply(&mut hunt);
            hunt.weapon().name()
        },
    );
}

/// While the hub is up the island is held still and out of sight: virtual
/// time paused, its camera off, the cursor free. Handed back on landing.
fn hold_the_island(
    hub: Res<Hub>,
    mut time: ResMut<Time<Virtual>>,
    mut cameras: Query<&mut Camera, With<Player>>,
    cursor: Option<Single<&mut CursorOptions, With<PrimaryWindow>>>,
    mut was_open: Local<bool>,
) {
    if hub.open {
        if !time.is_paused() {
            time.pause();
        }
        for mut camera in &mut cameras {
            if camera.is_active {
                camera.is_active = false;
            }
        }
        if let Some(cursor) = cursor {
            let mut cursor = cursor.into_inner();
            if cursor.grab_mode != CursorGrabMode::None || !cursor.visible {
                cursor.grab_mode = CursorGrabMode::None;
                cursor.visible = true;
            }
        }
        *was_open = true;
        return;
    }
    if !*was_open {
        return;
    }
    *was_open = false;
    time.unpause();
    for mut camera in &mut cameras {
        camera.is_active = true;
    }
    // An unattended run never takes the pointer; see `PlayerPlugin`.
    if !crate::devtools::is_automated()
        && let Some(cursor) = cursor
    {
        let mut cursor = cursor.into_inner();
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
    }
}

/// The trophy room's assets, as building it needs them.
#[derive(SystemParam)]
struct RoomBuild<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    images: ResMut<'w, Assets<Image>>,
    cache: ResMut<'w, MountMaterials>,
    profile: Res<'w, Profile>,
    params: Res<'w, HubParams>,
    /// Whose room it is: a switch of hunter rebuilds it.
    hunters: Res<'w, Hunters>,
}

/// Build the room when the hub opens, take it down when it closes, and
/// rebuild it if the trophies change while it is up — or the hunter does.
fn build_the_room(
    mut commands: Commands,
    hub: Res<Hub>,
    mut scene: ResMut<HubScene>,
    mut build: RoomBuild,
    mut view: ResMut<RoomView>,
    spawned: Query<Entity, (With<HubEntity>, Without<ChildOf>)>,
) {
    let (profile, params) = (&*build.profile, &*build.params);
    let built_for = (profile.trophies.len(), build.hunters.generation);
    let stale = scene.camera.is_some() && scene.built_for != built_for;
    if (!hub.open || stale) && scene.camera.is_some() {
        for entity in &spawned {
            commands.entity(entity).despawn();
        }
        scene.camera = None;
        scene.slots.clear();
        scene.scales.clear();
    }
    if !hub.open || scene.camera.is_some() {
        return;
    }
    let layers = RenderLayers::layer(ROOM_LAYER);
    let heading = params.mount_heading_degrees.to_radians();

    // Measure every mount first: the row is laid out from their sizes.
    let prepared: Vec<Prepared> = profile
        .trophies
        .iter()
        .map(|it| mount::prepare(&mut build.meshes, &it.species, heading))
        .collect();
    let scales: Vec<f32> = prepared
        .iter()
        .map(|it| mount_scale(it.size(), params))
        .collect();
    let sizes: Vec<Vec3> = prepared
        .iter()
        .zip(&scales)
        .map(|(it, scale)| it.standing() * *scale)
        .collect();
    let slots = lay_out(&sizes, params);

    let stone = build.materials.add(StandardMaterial {
        base_color: Color::srgb(0.30, 0.28, 0.26),
        perceptual_roughness: 0.85,
        ..default()
    });
    let trim = build.materials.add(StandardMaterial {
        base_color: Color::srgb(0.62, 0.48, 0.26),
        metallic: 0.6,
        perceptual_roughness: 0.4,
        ..default()
    });
    let floor = build.materials.add(StandardMaterial {
        base_color: Color::srgb(0.16, 0.13, 0.11),
        perceptual_roughness: 0.7,
        ..default()
    });
    let wall = build.materials.add(StandardMaterial {
        base_color: Color::srgb(0.11, 0.10, 0.10),
        perceptual_roughness: 0.95,
        ..default()
    });

    for (i, slot) in slots.iter().enumerate() {
        let plinth = Vec3::new(slot.width, params.plinth_height, slot.depth);
        commands.spawn((
            Mesh3d(build.meshes.add(Cuboid::from_size(plinth))),
            MeshMaterial3d(stone.clone()),
            Transform::from_xyz(slot.centre_x, params.plinth_height * 0.5, 0.0),
            layers.clone(),
            HubEntity,
        ));
        // A brass strip along the front edge, where the label reads.
        commands.spawn((
            Mesh3d(build.meshes.add(Cuboid::new(slot.width * 0.6, 0.12, 0.02))),
            MeshMaterial3d(trim.clone()),
            Transform::from_xyz(
                slot.centre_x,
                params.plinth_height * 0.55,
                slot.depth * 0.5 + 0.01,
            ),
            layers.clone(),
            HubEntity,
        ));
        let (Some(prepared), Some(scale)) = (prepared.get(i), scales.get(i)) else {
            continue;
        };
        // Centred on the plinth, standing on its top as it stood on the
        // island: hips a leg's length up.
        let centre = (prepared.min + prepared.max) * 0.5 * *scale;
        let position = Vec3::new(
            slot.centre_x - centre.x,
            params.plinth_height + prepared.hips() * *scale,
            -centre.z,
        );
        let root = mount::spawn(
            &mut commands,
            &mut build.materials,
            &mut build.images,
            &mut build.cache,
            prepared,
            position,
            *scale,
            &layers,
            HubEntity,
        );
        // A recovery a predator fed on before the ship came hangs here with
        // the bite in it (Andrew, 2026-12-16).
        if let Some(trophy) = profile.trophies.get(i)
            && trophy.bitten
        {
            mount::bite(
                &mut commands,
                &mut build.meshes,
                &mut build.materials,
                root,
                &trophy.species,
                Some(&layers),
            );
        }
    }

    // The hall: a floor, and a wall behind the deepest mount.
    let first = slots
        .first()
        .map(|it| it.centre_x - it.width)
        .unwrap_or(-10.0);
    let last = slots
        .last()
        .map(|it| it.centre_x + it.width)
        .unwrap_or(10.0);
    let deepest = slots.iter().map(|it| it.depth).fold(2.0, f32::max);
    let length = last - first + 200.0;
    let middle = (first + last) * 0.5;
    commands.spawn((
        Mesh3d(
            build
                .meshes
                .add(Plane3d::default().mesh().size(length, 240.0)),
        ),
        MeshMaterial3d(floor),
        Transform::from_xyz(middle, 0.0, 0.0),
        layers.clone(),
        HubEntity,
    ));
    commands.spawn((
        Mesh3d(build.meshes.add(Cuboid::new(length, 40.0, 0.5))),
        MeshMaterial3d(wall),
        Transform::from_xyz(middle, 20.0, -(deepest * 0.5 + 4.0)),
        layers.clone(),
        HubEntity,
    ));

    // A key light from the front left, high, with shadows so each animal
    // stands on its plinth; a weaker fill from the right; the camera's own
    // ambient. None of them reach the island, on its own layer.
    commands.spawn((
        DirectionalLight {
            illuminance: params.key_light_lux,
            shadow_maps_enabled: true,
            ..default()
        },
        CascadeShadowConfigBuilder {
            num_cascades: 2,
            first_cascade_far_bound: 25.0,
            maximum_distance: 140.0,
            ..default()
        }
        .build(),
        Transform::from_xyz(-6.0, 14.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
        layers.clone(),
        HubEntity,
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: params.fill_light_lux,
            shadow_maps_enabled: false,
            color: Color::srgb(0.85, 0.90, 1.0),
            ..default()
        },
        Transform::from_xyz(8.0, 5.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
        layers.clone(),
        HubEntity,
    ));

    let backdrop = Color::srgb(0.035, 0.03, 0.028);
    let at = hub.trophy.min(slots.len().saturating_sub(1));
    let (eye, target) = frame(&slots[at], params, 16.0 / 9.0);
    let camera = commands
        .spawn((
            Camera3d::default(),
            Camera {
                // Above the island camera, which is off while the hub is up.
                order: 1,
                clear_color: ClearColorConfig::Custom(backdrop),
                ..default()
            },
            Projection::from(PerspectiveProjection {
                fov: params.camera_fov_degrees.to_radians(),
                far: 600.0,
                ..default()
            }),
            Transform::from_translation(eye).looking_at(target, Vec3::Y),
            AmbientLight {
                color: Color::srgb(0.95, 0.88, 0.80),
                brightness: params.ambient_brightness,
                ..default()
            },
            room_fog(params, backdrop),
            layers,
            HubEntity,
        ))
        .id();
    scene.camera = Some(camera);
    scene.slots = slots;
    scene.scales = scales;
    scene.built_for = built_for;
    view.eye = eye;
    view.target = target;
    view.snap = false;
    info!("Hub: trophy room built — {} mounts", profile.trophies.len());
}

/// The hall fading into the dark. Set on the room camera every frame, since
/// the sky's own fog is written onto every camera when the sky changes.
fn room_fog(params: &HubParams, colour: Color) -> DistanceFog {
    DistanceFog {
        color: colour,
        directional_light_color: Color::NONE,
        directional_light_exponent: 8.0,
        falloff: FogFalloff::Linear {
            start: params.fog_start,
            end: params.fog_end,
        },
    }
}

/// Ease the room's view to the mount it should be showing.
fn frame_the_room(
    hub: Res<Hub>,
    time: Res<Time<Real>>,
    params: Res<HubParams>,
    scene: Res<HubScene>,
    mut view: ResMut<RoomView>,
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    mut cameras: Query<(&mut Transform, &mut DistanceFog)>,
) {
    let Some(camera) = scene.camera else {
        return;
    };
    let Ok((mut transform, mut fog)) = cameras.get_mut(camera) else {
        return;
    };
    if scene.slots.is_empty() {
        return;
    }
    let aspect = window
        .map(|it| it.width() / it.height().max(1.0))
        .unwrap_or(16.0 / 9.0);
    let at = hub.trophy.min(scene.slots.len() - 1);
    let (eye, target) = frame(&scene.slots[at], &params, aspect);
    let blend = if view.snap {
        1.0
    } else {
        1.0 - (-params.camera_ease * time.delta_secs()).exp()
    };
    view.snap = false;
    view.eye = view.eye.lerp(eye, blend);
    view.target = view.target.lerp(target, blend);
    *transform = Transform::from_translation(view.eye).looking_at(view.target, Vec3::Y);
    if let FogFalloff::Linear { start, end } = fog.falloff
        && (start != params.fog_start || end != params.fog_end)
    {
        let colour = fog.color;
        *fog = room_fog(&params, colour);
    } else if !matches!(fog.falloff, FogFalloff::Linear { .. }) {
        let colour = fog.color;
        *fog = room_fog(&params, colour);
    }
}

/// What the menu needs to read to draw itself.
#[derive(SystemParam)]
struct MenuInputs<'w> {
    hub: Res<'w, Hub>,
    scene: Res<'w, HubScene>,
    profile: Res<'w, Profile>,
    profile_path: Res<'w, ProfilePath>,
    audio: Res<'w, AudioParams>,
    io: Res<'w, SettingsIo>,
    params: Res<'w, HubParams>,
    hunters: Res<'w, Hunters>,
    hunters_page: Res<'w, hunters_page::HuntersPage>,
    perks: Res<'w, crate::perks::PerkParams>,
    gear: Res<'w, crate::gear::GearParams>,
    /// The trophies' photographs, as they are read from disk.
    album: Res<'w, crate::photos::Album>,
}

impl MenuInputs<'_> {
    fn changed(&self) -> bool {
        self.hub.is_changed()
            || self.scene.is_changed()
            || self.profile.is_changed()
            || self.audio.is_changed()
            || self.params.is_changed()
            || self.hunters.is_changed()
            || self.hunters_page.is_changed()
            || self.perks.is_changed()
            || self.gear.is_changed()
            || self.album.is_changed()
    }

    /// What the menu shows of the settings. Compared rather than
    /// change-detected: the settings system takes its requests out of
    /// [`SettingsIo`] every frame, which marks it changed every frame.
    fn settings_shown(&self) -> SettingsShown {
        (
            self.io.apply_quality.or(self.io.quality),
            self.io.status.clone(),
        )
    }
}

/// The quality preset and status line the settings page shows.
type SettingsShown = (Option<Quality>, String);

/// The menu, rebuilt whenever anything it shows changes. A few dozen nodes:
/// cheaper to redraw than to keep in step by hand.
fn draw_the_menu(
    mut commands: Commands,
    inputs: MenuInputs,
    drawn: Query<Entity, With<HubUi>>,
    mut drawn_for: Local<(Option<Entity>, SettingsShown)>,
) {
    let camera = inputs.scene.camera;
    let settings = inputs.settings_shown();
    if !inputs.changed() && drawn_for.0 == camera && drawn_for.1 == settings {
        return;
    }
    for entity in &drawn {
        commands.entity(entity).despawn();
    }
    *drawn_for = (camera, settings);
    let (Some(camera), true) = (camera, inputs.hub.open) else {
        return;
    };
    let hub = &*inputs.hub;
    let font = inputs.params.menu_font;
    let shaded = hub.page != Page::Trophies;
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(Val::Px(48.0), Val::Px(28.0)),
                row_gap: Val::Px(18.0),
                ..default()
            },
            BackgroundColor(if shaded { PANEL } else { Color::NONE }),
            GlobalZIndex(20),
            UiTargetCamera(camera),
            HubUi,
            HubEntity,
        ))
        .with_children(|root| {
            top_bar(
                root,
                hub,
                inputs.profile.trophies.len(),
                &inputs.profile.name,
                font,
            );
            match hub.page {
                Page::Hunt => {
                    let kit = crate::gear::kit_line(&inputs.gear);
                    hunt_page(root, hub, inputs.profile.trophies.len(), &kit, font);
                    perks_card(root, inputs.profile.trophies.len(), &inputs.perks, font);
                }
                Page::Trophies => trophy_page(
                    root,
                    hub,
                    &inputs.profile,
                    &inputs.scene,
                    &inputs.params,
                    &inputs.album,
                    font,
                ),
                Page::Settings => settings_page(
                    root,
                    hub,
                    &inputs.audio,
                    &inputs.io,
                    inputs.profile_path.0.is_some(),
                    font,
                ),
                Page::Hunters => hunters_page::page(
                    root,
                    &inputs.hunters_page,
                    &inputs.hunters,
                    &inputs.profile,
                    font,
                ),
            }
            // The footer: what the keys do, always, at the bottom. The trophy
            // page puts its own card just above it.
            if hub.page != Page::Trophies {
                root.spawn(Node {
                    flex_grow: 1.0,
                    ..default()
                });
            }
            text(
                root,
                match hub.page {
                    Page::Hunt => {
                        "Up/Down choose a line   Left/Right change it   R new island   \
                         Enter LAND   Tab next page   or click"
                    }
                    Page::Trophies => {
                        "Left/Right or the wheel browse   Home/End first/last   Tab next page   \
                         Esc back   Enter LAND"
                    }
                    Page::Settings => {
                        "Up/Down choose   Left/Right change   Space mute   Tab next page   \
                         Esc back   Enter LAND"
                    }
                    Page::Hunters => hunters_page::footer(&inputs.hunters_page),
                },
                font * 0.8,
                DIM,
            );
        });
}

fn text(parent: &mut ChildSpawnerCommands, content: &str, size: f32, colour: Color) {
    parent.spawn((
        Text::new(glyph_safe(content)),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(colour),
        Pickable::IGNORE,
    ));
}

/// A clickable choice: amber when it is the one chosen.
fn chip(
    parent: &mut ChildSpawnerCommands,
    label: &str,
    action: HubAction,
    chosen: bool,
    size: f32,
) {
    let base = if chosen { AMBER } else { CHIP };
    parent
        .spawn((
            Node {
                padding: UiRect::axes(Val::Px(size * 0.7), Val::Px(size * 0.35)),
                border_radius: BorderRadius::all(Val::Px(5.0)),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(base),
            Chip { base },
            action,
        ))
        .with_children(|chip| text(chip, label, size, if chosen { DARK } else { LIGHT }));
}

/// What a chosen chip looks like, for something that cannot be changed.
fn badge(parent: &mut ChildSpawnerCommands, label: &str, size: f32) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(Val::Px(size * 0.7), Val::Px(size * 0.35)),
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            },
            BackgroundColor(AMBER),
        ))
        .with_children(|chip| text(chip, label, size, DARK));
}

/// What a choice looks like that the hunter's trophies have not opened yet:
/// a chip's shape, dimmed, outlined, and with nothing to click.
fn locked(parent: &mut ChildSpawnerCommands, label: &str, size: f32) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(Val::Px(size * 0.7), Val::Px(size * 0.35)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            },
            BorderColor::all(Color::srgba(1.0, 1.0, 1.0, 0.12)),
            Pickable::IGNORE,
        ))
        .with_children(|chip| text(chip, label, size, DIM));
}

fn top_bar(root: &mut ChildSpawnerCommands, hub: &Hub, trophies: usize, hunter: &str, font: f32) {
    root.spawn(Node {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::Center,
        column_gap: Val::Px(14.0),
        ..default()
    })
    .with_children(|bar| {
        text(bar, "RUSTIVORES", font * 1.7, AMBER);
        bar.spawn(Node {
            width: Val::Px(24.0),
            ..default()
        });
        for (page, name) in [
            (Page::Hunt, "HUNT".to_string()),
            (Page::Trophies, format!("TROPHY ROOM ({trophies})")),
            (Page::Settings, "SETTINGS".to_string()),
        ] {
            chip(bar, &name, HubAction::Page(page), hub.page == page, font);
        }
        bar.spawn(Node {
            flex_grow: 1.0,
            ..default()
        });
        // Who is hunting; a click (or Tab round to it) chooses another.
        hunters_page::top_bar_chip(bar, hub, hunter, font);
        chip(bar, "QUIT", HubAction::Quit, false, font * 0.8);
    });
}

/// One line of choices: its name, and what can be picked on it.
fn line(
    parent: &mut ChildSpawnerCommands,
    name: &str,
    focused: bool,
    font: f32,
    body: impl FnOnce(&mut ChildSpawnerCommands),
) {
    parent
        .spawn((
            Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)),
                border: UiRect::left(Val::Px(4.0)),
                column_gap: Val::Px(8.0),
                ..default()
            },
            BorderColor::all(if focused { AMBER } else { Color::NONE }),
            BackgroundColor(if focused {
                Color::srgba(1.0, 1.0, 1.0, 0.05)
            } else {
                Color::NONE
            }),
        ))
        .with_children(|line| {
            line.spawn(Node {
                width: Val::Px(font * 8.0),
                flex_shrink: 0.0,
                ..default()
            })
            .with_children(|label| text(label, name, font, if focused { AMBER } else { LIGHT }));
            line.spawn(Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                row_gap: Val::Px(8.0),
                max_width: Val::Px(font * 44.0),
                ..default()
            })
            .with_children(body);
        });
}

fn hunt_page(root: &mut ChildSpawnerCommands, hub: &Hub, trophies: usize, kit: &str, font: f32) {
    let choices = &hub.choices;
    let focused = hub.row();
    let on = |row: Row| focused == Some(row);
    root.spawn(Node {
        flex_direction: FlexDirection::Row,
        column_gap: Val::Px(36.0),
        ..default()
    })
    .with_children(|columns| {
        columns
            .spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(10.0),
                ..default()
            })
            .with_children(|list| {
                line(list, "Island", on(Row::Island), font, |it| {
                    for biome in Biome::ALL {
                        chip(
                            it,
                            biome.name(),
                            HubAction::Biome(biome),
                            choices.biome == biome,
                            font,
                        );
                    }
                });
                line(list, "Hunt", on(Row::Hunt), font, |it| {
                    for choice in HuntChoice::ALL {
                        chip(
                            it,
                            choice.name(),
                            HubAction::Hunt(choice),
                            choices.hunt == choice,
                            font,
                        );
                    }
                });
                line(list, "Weapon", on(Row::Weapon), font, |it| {
                    match choices.armoury() {
                        Armoury::Choose(rifles) | Armoury::Either(rifles) => {
                            let cull = matches!(choices.armoury(), Armoury::Either(_));
                            if cull {
                                chip(
                                    it,
                                    Weapon::Tranquiliser.name(),
                                    HubAction::Darts,
                                    choices.darts,
                                    font,
                                );
                            }
                            for &rifle in rifles {
                                // Locked: shown, with how far off it is, and
                                // not clickable.
                                if let Some(label) = hub.opened.lock_label(rifle) {
                                    locked(it, &label, font * 0.75);
                                    continue;
                                }
                                chip(
                                    it,
                                    rifle.name(),
                                    HubAction::Rifle(rifle),
                                    choices.rifle == rifle && !(cull && choices.darts),
                                    font,
                                );
                            }
                            text(it, "kept for the whole hunt", font * 0.8, DIM);
                        }
                        Armoury::Fixed(weapon) => {
                            badge(it, weapon.name(), font);
                            text(
                                it,
                                if choices.hunt == HuntChoice::Recovery {
                                    "a recovery carries the tranquiliser and nothing else"
                                } else {
                                    "a trophy hunt carries the tranquiliser and nothing else"
                                },
                                font * 0.8,
                                DIM,
                            );
                            // Its upgrades: the ones on as badges, the rest
                            // as how far off they are.
                            let lines = hub.opened.dart_lines();
                            for (line, (upgrade, _, on)) in lines.iter().zip(&hub.opened.darts) {
                                if *on {
                                    badge(it, upgrade.name(), font * 0.75);
                                } else {
                                    locked(it, line, font * 0.75);
                                }
                            }
                        }
                    }
                });
                line(list, "Quarry", on(Row::Quarry), font, |it| {
                    if matches!(
                        choices.hunt,
                        HuntChoice::Named | HuntChoice::Cull | HuntChoice::Recovery
                    ) {
                        chip(
                            it,
                            "random",
                            HubAction::Quarry(None),
                            choices.quarry.is_none(),
                            font * 0.85,
                        );
                        for name in choices.quarries() {
                            let chosen = choices.quarry.as_deref() == Some(name.as_str());
                            chip(
                                it,
                                &name,
                                HubAction::Quarry(Some(name.clone())),
                                chosen,
                                font * 0.85,
                            );
                        }
                    } else {
                        text(it, "only on a named trophy hunt", font * 0.8, DIM);
                    }
                });
                line(list, "Island seed", on(Row::Seed), font, |it| {
                    chip(it, "<", HubAction::SeedStep(-1), false, font);
                    let shown = match &hub.typing {
                        Some(typed) => format!("{typed}_"),
                        None => choices.seed.to_string(),
                    };
                    it.spawn(Node {
                        min_width: Val::Px(font * 6.0),
                        justify_content: JustifyContent::Center,
                        ..default()
                    })
                    .with_children(|it| text(it, &shown, font * 1.1, LIGHT));
                    chip(it, ">", HubAction::SeedStep(1), false, font);
                    chip(it, "new island (R)", HubAction::NewSeed, false, font * 0.85);
                    if on(Row::Seed) {
                        text(it, "or type a number", font * 0.8, DIM);
                    }
                });
                list.spawn(Node {
                    height: Val::Px(8.0),
                    ..default()
                });
                line(list, "", on(Row::Land), font, |it| {
                    chip(it, "LAND  (Enter)", HubAction::Land, true, font * 1.4);
                });
            });
        // The hunt in words, and the record.
        columns
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(14.0),
                    padding: UiRect::all(Val::Px(22.0)),
                    width: Val::Px(font * 22.0),
                    border_radius: BorderRadius::all(Val::Px(8.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.05)),
            ))
            .with_children(|card| {
                text(card, &choices.describe(), font, LIGHT);
                text(card, kit, font * 0.85, LIGHT);
                text(
                    card,
                    &format!(
                        "Trophies taken: {trophies}\nEvery capture on a trophy hunt — the named \
                         quarry, or anything on an any-animal hunt — is one mount in the trophy \
                         room, and the count opens the armoury from the next hunt.\n\
                         Tranquiliser: {}",
                        hub.opened.dart_lines().join("; ")
                    ),
                    font * 0.85,
                    DIM,
                );
            });
    });
}

/// The hunter's perks, under the hunt page: the four, the held ones lit,
/// what they do, and how far off the next is. Its own card so it stays out of
/// the rows above (`crate::perks`).
fn perks_card(
    root: &mut ChildSpawnerCommands,
    trophies: usize,
    params: &crate::perks::PerkParams,
    font: f32,
) {
    use crate::perks::{Perk, active, hub_lines, unlocks_at};
    let held = active(trophies, params);
    let (effects, next) = hub_lines(trophies, params);
    root.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(10.0),
            padding: UiRect::axes(Val::Px(22.0), Val::Px(14.0)),
            border_radius: BorderRadius::all(Val::Px(8.0)),
            align_self: AlignSelf::FlexStart,
            ..default()
        },
        BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.05)),
    ))
    .with_children(|card| {
        card.spawn(Node {
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::Wrap,
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            row_gap: Val::Px(8.0),
            ..default()
        })
        .with_children(|row| {
            row.spawn(Node {
                width: Val::Px(font * 5.0),
                ..default()
            })
            .with_children(|it| text(it, "Perks", font, LIGHT));
            for perk in Perk::ALL {
                if held.has(perk) {
                    badge(row, perk.name(), font * 0.85);
                } else {
                    let at = unlocks_at(params.terms(perk));
                    row.spawn((
                        Node {
                            padding: UiRect::axes(Val::Px(font * 0.6), Val::Px(font * 0.3)),
                            border_radius: BorderRadius::all(Val::Px(5.0)),
                            ..default()
                        },
                        BackgroundColor(CHIP),
                    ))
                    .with_children(|it| {
                        text(it, &format!("{}  at {at}", perk.name()), font * 0.85, DIM)
                    });
                }
            }
        });
        let said = if effects.is_empty() {
            "Permanent, and earned by trophies taken: a new hunter has none.".to_string()
        } else {
            effects.join("\n")
        };
        text(card, &said, font * 0.8, DIM);
        if let Some(next) = next {
            text(card, &next, font * 0.85, AMBER);
        }
    });
}

fn trophy_page(
    root: &mut ChildSpawnerCommands,
    hub: &Hub,
    profile: &Profile,
    scene: &HubScene,
    params: &HubParams,
    album: &crate::photos::Album,
    font: f32,
) {
    // A label under every plinth, placed on screen by `place_the_labels`.
    for (i, trophy) in profile.trophies.iter().enumerate() {
        root.spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Px(220.0),
                justify_content: JustifyContent::Center,
                padding: UiRect::axes(Val::Px(6.0), Val::Px(3.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                display: Display::None,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)),
            MountLabel(i),
            HubAction::Trophy(i),
        ))
        .with_children(|label| {
            label.spawn((
                Text::new(glyph_safe(&format!(
                    "{}\n{}",
                    trophy.species.name,
                    trophy.date.label()
                ))),
                TextFont {
                    font_size: FontSize::Px(params.label_font),
                    ..default()
                },
                TextColor(if i == hub.trophy { AMBER } else { LIGHT }),
                TextLayout::justify(Justify::Center),
                Pickable::IGNORE,
            ));
        });
    }
    root.spawn(Node {
        flex_grow: 1.0,
        ..default()
    });
    root.spawn((
        Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            align_self: AlignSelf::Center,
            column_gap: Val::Px(24.0),
            padding: UiRect::axes(Val::Px(28.0), Val::Px(16.0)),
            border_radius: BorderRadius::all(Val::Px(8.0)),
            ..default()
        },
        BackgroundColor(PANEL),
    ))
    .with_children(|card| {
        let count = profile.trophies.len();
        if count == 0 {
            text(
                card,
                "No trophies yet.\nGo on a trophy hunt, tranquilise an animal and bring it \
                 back:\nevery capture that pays stands here.",
                font,
                LIGHT,
            );
            return;
        }
        let at = hub.trophy.min(count - 1);
        chip(card, "<", HubAction::TrophyStep(-1), false, font * 1.3);
        // The photograph of its taking, where it fell (`crate::photos`).
        if let Some(photo) = profile.trophies[at]
            .photo
            .as_ref()
            .and_then(|file| album.loaded.get(file))
        {
            card.spawn((
                ImageNode::new(photo.clone()),
                Node {
                    width: Val::Px(font * 13.0),
                    height: Val::Px(font * 13.0 * 9.0 / 16.0),
                    ..default()
                },
            ));
        }
        card.spawn(Node {
            flex_direction: FlexDirection::Column,
            min_width: Val::Px(font * 26.0),
            align_items: AlignItems::Center,
            row_gap: Val::Px(4.0),
            ..default()
        })
        .with_children(|it| {
            let trophy = &profile.trophies[at];
            text(it, &trophy.species.name.to_uppercase(), font * 1.4, AMBER);
            text(
                it,
                &format!(
                    "{}   |   {}   |   {:.0} min into the hunt   |   {:.1} m",
                    trophy.date.label(),
                    trophy.island.label(),
                    (trophy.hunt_seconds / 60.0).max(0.0),
                    trophy.species.total_length(),
                ),
                font * 0.85,
                LIGHT,
            );
            let scale = scene.scales.get(at).copied().unwrap_or(1.0);
            let bite = if trophy.bitten {
                "   |   a bite out of it, before the ship came"
            } else {
                ""
            };
            text(
                it,
                &if scale < 0.995 {
                    format!(
                        "{} of {count}   |   shown at {:.0}% of life size{bite}",
                        at + 1,
                        scale * 100.0
                    )
                } else {
                    format!("{} of {count}   |   life size{bite}", at + 1)
                },
                font * 0.8,
                DIM,
            );
        });
        chip(card, ">", HubAction::TrophyStep(1), false, font * 1.3);
    });
    // The cull list: other species taken on named hunts, which pay nothing
    // and get no mount (Andrew, 2026-12-15).
    if !profile.culls.is_empty() {
        let names: Vec<String> = profile
            .culls
            .iter()
            .map(|it| it.species.name.clone())
            .collect();
        root.spawn(Node {
            align_self: AlignSelf::Center,
            ..default()
        })
        .with_children(|it| {
            text(
                it,
                &format!(
                    "Cull list (other species on a named hunt, no trophy): {}",
                    crate::session::tallied(&names)
                ),
                font * 0.8,
                DIM,
            )
        });
    }
}

fn settings_page(
    root: &mut ChildSpawnerCommands,
    hub: &Hub,
    audio: &AudioParams,
    io: &SettingsIo,
    saving: bool,
    font: f32,
) {
    let focused = hub.row();
    let on = |row: Row| focused == Some(row);
    root.spawn(Node {
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(10.0),
        ..default()
    })
    .with_children(|list| {
        let current = io.apply_quality.or(io.quality);
        line(list, "Quality", on(Row::Quality), font, |it| {
            for quality in Quality::ALL {
                chip(
                    it,
                    quality.name(),
                    HubAction::Quality(quality),
                    current == Some(quality),
                    font,
                );
            }
            text(
                it,
                "how far shadows, grass and detail reach; low for integrated graphics",
                font * 0.8,
                DIM,
            );
        });
        for (bus, row, name, volume, muted, note) in [
            (
                Bus::Master,
                Row::Master,
                "Volume",
                audio.master_volume,
                audio.master_muted,
                "",
            ),
            (
                Bus::Effects,
                Row::Effects,
                "Effects",
                audio.sfx_volume,
                audio.sfx_muted,
                "",
            ),
            (
                Bus::Music,
                Row::Music,
                "Music",
                audio.music_volume,
                audio.music_muted,
                "the lodge's own score; never on a hunt",
            ),
        ] {
            line(list, name, on(row), font, |it| {
                chip(it, "<", HubAction::Volume(bus, -1), false, font);
                it.spawn(Node {
                    min_width: Val::Px(font * 4.0),
                    justify_content: JustifyContent::Center,
                    ..default()
                })
                .with_children(|it| {
                    text(
                        it,
                        &format!("{:.0}%", volume * 100.0),
                        font,
                        if muted { DIM } else { LIGHT },
                    )
                });
                chip(it, ">", HubAction::Volume(bus, 1), false, font);
                chip(
                    it,
                    if muted { "muted" } else { "mute" },
                    HubAction::Mute(bus),
                    muted,
                    font * 0.85,
                );
                if !note.is_empty() {
                    text(it, note, font * 0.8, DIM);
                }
            });
        }
        list.spawn(Node {
            height: Val::Px(10.0),
            ..default()
        });
        text(
            list,
            &if crate::devtools::is_automated() {
                "An unattended run: nothing here is saved.".to_string()
            } else {
                format!(
                    "Saved as you change them, to userdata/settings.ron.{}",
                    if saving {
                        "  Hunters and their trophies are kept in userdata/profiles."
                    } else {
                        ""
                    }
                )
            },
            font * 0.8,
            DIM,
        );
        if !io.status.is_empty() {
            text(list, &io.status, font * 0.75, DIM);
        }
    });
}

/// Put each mount's label under its plinth on screen, or hide it if its
/// plinth is out of view.
fn place_the_labels(
    hub: Res<Hub>,
    scene: Res<HubScene>,
    params: Res<HubParams>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    mut labels: Query<(&MountLabel, &mut Node)>,
) {
    let Some((camera, at)) = scene.camera.and_then(|it| cameras.get(it).ok()) else {
        return;
    };
    for (label, mut node) in &mut labels {
        let Some(slot) = scene.slots.get(label.0) else {
            continue;
        };
        // On the plinth's front face, over its brass strip, like a plaque.
        // Not under the mount being looked at: the card says it all there.
        let anchor = Vec3::new(slot.centre_x, params.plinth_height * 0.5, slot.depth * 0.5);
        let shown = hub.page == Page::Trophies && label.0 != hub.trophy;
        match camera.world_to_viewport(at, anchor) {
            Ok(point) if shown => {
                node.display = Display::Flex;
                node.left = Val::Px(point.x - 110.0);
                node.top = Val::Px(point.y - params.label_font * 1.2);
            }
            _ => {
                if node.display != Display::None {
                    node.display = Display::None;
                }
            }
        }
    }
}

/// Light a chip up under the pointer.
fn hover(
    mut over: MessageReader<PointerOver>,
    mut out: MessageReader<PointerOut>,
    mut chips: Query<(&Chip, &mut BackgroundColor)>,
) {
    for event in over.read() {
        if let Ok((chip, mut colour)) = chips.get_mut(event.entity) {
            colour.0 = if chip.base == AMBER {
                Color::srgb(1.0, 0.78, 0.40)
            } else {
                Color::srgba(1.0, 1.0, 1.0, 0.20)
            };
        }
    }
    for event in out.read() {
        if let Ok((chip, mut colour)) = chips.get_mut(event.entity) {
            colour.0 = chip.base;
        }
    }
}

/// `--hub-shot` and `--trophy-shot`: a short script of what to show and when
/// to photograph it, then exit — the hub's equivalent of `--shot`.
#[derive(Resource)]
struct Shot {
    steps: Vec<Step>,
    at: usize,
    next_at: f32,
}

enum Step {
    Wait(f32),
    Photograph(&'static str),
    Show(Page),
    Choose(HuntChoice, Option<&'static str>),
    /// A trophy by index; past the end means the last.
    Look(usize),
    /// Do what a key or a click would.
    Act(HubAction),
    Exit,
}

impl Shot {
    fn hub() -> Self {
        Self {
            steps: vec![
                Step::Wait(4.0),
                Step::Photograph("hub"),
                Step::Choose(HuntChoice::Named, Some("Triceratops")),
                Step::Wait(1.0),
                Step::Photograph("hub-named"),
                // The recovery's card, then back to the named hunt it lands on.
                Step::Choose(HuntChoice::Recovery, Some("Triceratops")),
                Step::Wait(1.0),
                Step::Photograph("hub-recovery"),
                Step::Choose(HuntChoice::Named, Some("Triceratops")),
                Step::Show(Page::Settings),
                Step::Wait(1.0),
                Step::Photograph("hub-settings"),
                Step::Show(Page::Trophies),
                Step::Wait(2.0),
                Step::Photograph("hub-empty-room"),
                // Land on the named hunt chosen above, and come back: the
                // island must be drawn again, its HUD with it, and the hub
                // must cover it again.
                Step::Act(HubAction::Land),
                Step::Wait(6.0),
                Step::Photograph("hub-landed"),
                Step::Act(HubAction::Open),
                Step::Wait(2.0),
                Step::Photograph("hub-again"),
                Step::Wait(1.5),
                Step::Exit,
            ],
            at: 0,
            next_at: 0.0,
        }
    }

    /// `--perks-shot`: the hunt page for a hunter with five trophies (the
    /// sample profile `crate::perks` writes), then a named hunt chosen.
    fn perks() -> Self {
        Self {
            steps: vec![
                Step::Wait(4.0),
                Step::Photograph("perks"),
                Step::Choose(HuntChoice::Named, Some("Triceratops")),
                Step::Wait(1.0),
                Step::Photograph("perks-named"),
                Step::Wait(1.5),
                Step::Exit,
            ],
            at: 0,
            next_at: 0.0,
        }
    }

    fn trophies() -> Self {
        Self {
            steps: vec![
                Step::Show(Page::Trophies),
                Step::Look(0),
                Step::Wait(5.0),
                Step::Photograph("trophy-0"),
                Step::Look(3),
                Step::Wait(3.0),
                Step::Photograph("trophy-1"),
                Step::Look(6),
                Step::Wait(3.0),
                Step::Photograph("trophy-2"),
                Step::Look(usize::MAX),
                Step::Wait(3.0),
                Step::Photograph("trophy-3"),
                Step::Wait(1.5),
                Step::Exit,
            ],
            at: 0,
            next_at: 0.0,
        }
    }
}

fn run_the_shot(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut shot: ResMut<Shot>,
    mut hub: ResMut<Hub>,
    profile: Res<Profile>,
    mut actions: MessageWriter<HubAction>,
) {
    let now = time.elapsed_secs();
    while now >= shot.next_at {
        let Some(step) = shot.steps.get(shot.at) else {
            return;
        };
        match step {
            Step::Wait(seconds) => shot.next_at = now + seconds,
            Step::Photograph(name) => {
                let path = format!("userdata/screenshots/{name}.png");
                std::fs::create_dir_all("userdata/screenshots").ok();
                info!("hub shot: saving {path}");
                commands
                    .spawn(Screenshot::primary_window())
                    .observe(save_to_disk(
                        // An owned String: see `devtools::capture`.
                        #[allow(clippy::unnecessary_to_owned)]
                        path.to_string(),
                    ));
                // The capture is taken from a later frame: hold the scene
                // still until it is, or the next step's changes land in it.
                shot.next_at = now + 0.5;
            }
            Step::Show(page) => {
                hub.page = *page;
                hub.row = 0;
            }
            Step::Choose(choice, quarry) => {
                hub.choices.hunt = *choice;
                hub.choices.quarry = quarry.map(String::from);
                hub.clamp_row();
            }
            Step::Look(index) => {
                hub.trophy = (*index).min(profile.trophies.len().saturating_sub(1));
            }
            Step::Act(action) => {
                info!("hub shot: {action:?}");
                actions.write(action.clone());
            }
            Step::Exit => {
                info!("hub shot: done, exiting");
                actions.write(HubAction::Quit);
            }
        }
        shot.at += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|it| it.to_string()).collect()
    }

    /// Only a bare launch shows the hub; every existing flag keeps its old
    /// behaviour; `--hub` and the shots force it; `--no-hub` wins.
    #[test]
    fn the_hub_shows_only_on_a_bare_launch() {
        assert!(wanted(&args(&[])));
        assert!(wanted(&args(&["--profile", "x.ron"])));
        for flag in [
            "--shot",
            "--session-test",
            "--perception-test",
            "--benchmark",
            "--view-volcano",
            "--dev-panel",
            "--aerial",
        ] {
            assert!(!wanted(&args(&[flag])), "{flag}");
        }
        assert!(!wanted(&args(&["--hunt", "trophy"])));
        assert!(!wanted(&args(&["--rifle", "double"])));
        assert!(!wanted(&args(&["--seed", "2"])));
        assert!(wanted(&args(&["--hub", "--quality", "low"])));
        assert!(wanted(&args(&["--hub-shot"])));
        assert!(wanted(&args(&["--trophy-shot"])));
        assert!(wanted(&args(&["--profiles-shot"])));
        assert!(wanted(&args(&["--profiles-dir", "somewhere"])));
        assert!(!wanted(&args(&["--profiles-dir", "somewhere", "--shot"])));
        assert!(wanted(&args(&["--perks-shot"])));
        assert!(!wanted(&args(&["--no-hub"])));
        assert!(!wanted(&args(&["--hub", "--no-hub"])));
    }

    /// The hub's choices become the hunt: **a trophy hunt always carries the
    /// tranquiliser**, whatever rifle was picked for survival; a survival
    /// hunt carries the rifle picked, and only a survival hunt can carry a
    /// lethal weapon — which is the bow's rule too, once it is in
    /// `Rifle::ALL`. The quarry is only guaranteed on a named hunt.
    #[test]
    fn the_choices_become_the_hunt() {
        for &rifle in Rifle::ALL {
            for hunt_choice in HuntChoice::ALL {
                let choices = Choices {
                    biome: Biome::Tropical,
                    hunt: hunt_choice,
                    rifle,
                    darts: false,
                    quarry: Some("Triceratops".into()),
                    seed: 7,
                };
                let mut hunt = Hunt::default();
                choices.apply(&mut hunt);
                assert_eq!(HuntChoice::of(&hunt), hunt_choice);
                match hunt_choice {
                    HuntChoice::Survive => {
                        assert_eq!(hunt.kind, HuntType::Survival);
                        assert_eq!(hunt.rifle, rifle);
                        assert!(hunt.weapon().is_lethal(), "{rifle:?}");
                        assert_ne!(hunt.weapon(), Weapon::Tranquiliser);
                        assert_eq!(choices.armoury(), Armoury::Choose(Rifle::ALL));
                        assert_eq!(choices.chosen_quarry(), None);
                    }
                    HuntChoice::Named | HuntChoice::AnyAnimal => {
                        assert_eq!(hunt.kind, HuntType::Trophy);
                        assert_eq!(hunt.weapon(), Weapon::Tranquiliser, "{rifle:?}");
                        assert_eq!(choices.armoury(), Armoury::Fixed(Weapon::Tranquiliser));
                        assert_eq!(hunt.open(), hunt_choice == HuntChoice::AnyAnimal);
                        assert_eq!(
                            choices.chosen_quarry().is_some(),
                            hunt_choice == HuntChoice::Named
                        );
                    }
                    // A cull: the survival weapon, or the dart if chosen, and
                    // the species guaranteed on the island like a quarry.
                    HuntChoice::Cull => {
                        assert_eq!(hunt.kind, HuntType::Cull);
                        assert_eq!(hunt.weapon(), rifle.weapon());
                        assert_eq!(choices.armoury(), Armoury::Either(Rifle::ALL));
                        assert_eq!(choices.chosen_quarry().as_deref(), Some("Triceratops"));
                        let mut darted = Hunt::default();
                        Choices {
                            darts: true,
                            ..choices.clone()
                        }
                        .apply(&mut darted);
                        assert_eq!(darted.weapon(), Weapon::Tranquiliser);
                    }
                    // A recovery: the dart whatever the survival weapon, and
                    // the species guaranteed on the island like a quarry.
                    HuntChoice::Recovery => {
                        assert_eq!(hunt.kind, HuntType::Recovery);
                        assert_eq!(hunt.weapon(), Weapon::Tranquiliser, "{rifle:?}");
                        assert_eq!(choices.armoury(), Armoury::Fixed(Weapon::Tranquiliser));
                        assert_eq!(choices.chosen_quarry().as_deref(), Some("Triceratops"));
                    }
                }
            }
        }
        // Every survival weapon is offered, each by its own name.
        let names: Vec<&str> = Rifle::ALL.iter().map(|it| it.name()).collect();
        let mut unique = names.clone();
        unique.dedup();
        assert_eq!(names.len(), unique.len());
        assert!(names.len() >= 2);
    }

    /// The quarry row offers only what can live on the chosen island, and a
    /// change of island drops a quarry that cannot.
    #[test]
    fn the_quarry_row_offers_only_the_islands_species() {
        let mut choices = Choices {
            biome: Biome::Tropical,
            hunt: HuntChoice::Named,
            rifle: Rifle::default(),
            darts: false,
            quarry: Some("Triceratops".into()),
            seed: 1,
        };
        let tropical = choices.quarries();
        assert_eq!(tropical.len(), Species::island_pool().len());
        assert!(tropical.contains(&"Triceratops".to_string()));
        choices.set_biome(Biome::Glacier);
        assert_eq!(choices.quarry, None, "no Triceratops on the glacier");
        assert!(!choices.quarries().contains(&"Triceratops".to_string()));
        assert_eq!(choices.quarries().len(), Species::glacier_pool().len());
        choices.quarry = Some(choices.quarries()[0].clone());
        let kept = choices.quarry.clone();
        choices.set_biome(Biome::Glacier);
        assert_eq!(choices.quarry, kept);
    }

    /// Left and Right walk every option of a line and come back round; the
    /// keyboard never stands on a line with nothing to choose.
    #[test]
    fn the_keyboard_walks_every_option() {
        let mut hub = Hub {
            open: true,
            page: Page::Hunt,
            row: 0,
            choices: Choices {
                hunt: HuntChoice::Named,
                ..Choices::default()
            },
            trophy: 0,
            typing: None,
            enabled: true,
            opened: default(),
        };
        assert_eq!(
            rows(Page::Hunt, &hub.choices),
            vec![Row::Island, Row::Hunt, Row::Quarry, Row::Seed, Row::Land]
        );
        focus(&mut hub, Row::Quarry);
        let mut seen = Vec::new();
        for _ in 0..=hub.choices.quarries().len() {
            let HubAction::Quarry(quarry) = resolve(&hub, HubAction::Right, None) else {
                panic!("Right on the quarry line picks a quarry");
            };
            seen.push(quarry.clone());
            hub.choices.quarry = quarry;
        }
        assert_eq!(seen.last(), Some(&None), "round to random again");
        assert_eq!(seen.len(), Species::island_pool().len() + 1);
        hub.choices.hunt = HuntChoice::Survive;
        assert!(rows(Page::Hunt, &hub.choices).contains(&Row::Weapon));
        assert!(!rows(Page::Hunt, &hub.choices).contains(&Row::Quarry));
        // The weapon line walks only what the trophies have opened: with
        // none, the three every hunter has, and round again.
        focus(&mut hub, Row::Weapon);
        let mut walked = Vec::new();
        for _ in 0..3 {
            let HubAction::Rifle(rifle) = resolve(&hub, HubAction::Right, None) else {
                panic!("Right on the weapon line picks a weapon");
            };
            walked.push(rifle);
            hub.choices.rifle = rifle;
        }
        assert_eq!(walked, [Rifle::Double, Rifle::Bow, Rifle::SemiAuto]);
        hub.opened = crate::progression::Opened::of(2, &crate::weapons::WeaponParams::default());
        hub.choices.rifle = Rifle::Bow;
        assert_eq!(
            resolve(&hub, HubAction::Right, None),
            HubAction::Rifle(Rifle::Lever),
            "two trophies open the lever-action"
        );
        hub.choices.hunt = HuntChoice::AnyAnimal;
        assert!(!rows(Page::Hunt, &hub.choices).contains(&Row::Weapon));
    }

    /// The room: one plinth per mount, left to right without overlapping,
    /// each wider and deeper than its animal; one bare plinth when there are
    /// none; every mount framed whole.
    #[test]
    fn the_room_lays_out_a_plinth_per_mount() {
        let params = HubParams::default();
        assert_eq!(lay_out(&[], &params).len(), 1);
        let sizes = [
            Vec3::new(2.0, 1.0, 0.8),
            Vec3::new(12.0, 5.0, 4.0),
            Vec3::new(1.2, 0.9, 0.5),
            Vec3::new(14.0, 12.0, 6.0),
        ];
        let slots = lay_out(&sizes, &params);
        assert_eq!(slots.len(), sizes.len());
        for (pair, size) in slots.windows(2).zip(&sizes) {
            let (a, b) = (pair[0], pair[1]);
            assert!(
                a.centre_x + a.width * 0.5 + params.mount_gap <= b.centre_x - b.width * 0.5 + 1e-3
            );
            assert!(a.width > size.x && a.depth > size.z);
        }
        for slot in &slots {
            let (eye, target) = frame(slot, &params, 16.0 / 9.0);
            let distance = eye.distance(target);
            let half_fov = (params.camera_fov_degrees.to_radians() * 0.5).tan();
            assert!(
                distance * half_fov * 16.0 / 9.0 >= slot.width * 0.5,
                "{slot:?}"
            );
            assert!(distance * half_fov >= slot.top * 0.5, "{slot:?}");
            assert!(eye.z > slot.depth * 0.5, "in front of the plinth: {slot:?}");
        }
        // Life size, except what would not fit the hall.
        let small = Vec3::new(2.0, 1.0, 1.0);
        assert_eq!(mount_scale(small, &params), 1.0);
        let huge = Vec3::new(28.0, 13.0, 8.0);
        assert!((mount_scale(huge, &params) * 28.0 - params.max_mount_size).abs() < 1e-3);
    }
}
