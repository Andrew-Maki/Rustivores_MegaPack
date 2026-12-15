//! Settings: quality presets and persistence.
//!
//! Two jobs, both of which the project had decided it needed but did not have:
//!
//! 1. **Persistence.** Every tunable lives in a `Resource` so the dev panel can
//!    drive it, but until now closing the game threw the numbers away. A set of
//!    good values that cannot survive a restart is not a design tool.
//! 2. **Scaling.** The locked decisions commit to 1080p at 60 fps on Intel
//!    integrated graphics, scaling up automatically on discrete GPUs. Measured
//!    with `--benchmark --igpu`, the 3 km island ran at 28–33 fps on the Intel
//!    UHD with everything on, so the quality presets are not a nicety — they
//!    are how the floor gets met.
//!
//! Presets only touch *rendering* cost: shadows, LOD distances, draw distances,
//! fog. They deliberately do not touch terrain shape, foliage density, lava
//! lethality or player movement, because those change the game rather than how
//! fast it draws, and two players on different hardware should be playing the
//! same game.

use std::fs;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use serde::{Deserialize, Serialize};
use wgpu_types::DeviceType;

use crate::aim::AimParams;
use crate::audio::AudioParams;
use crate::perks::PerkParams;
use crate::player::PlayerParams;
use crate::sights::SightParams;
use crate::world::WorldBuild;
use crate::world::compound::CompoundParams;
use crate::world::foliage::FoliageParams;
use crate::world::grass::GrassParams;
use crate::world::heightfield::{TerrainParams, WORLD_SIZE};
use crate::world::sky::SkyParams;
use crate::world::terrain::TerrainRenderParams;
use crate::world::volcano::LavaParams;
use crate::world::wind::WindParams;

/// Where tuned values live. Outside `assets/`, because this is the player's
/// data rather than the game's content.
const SETTINGS_DIR: &str = "userdata";
const SETTINGS_FILE: &str = "userdata/settings.ron";

/// Rendering cost level.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Quality {
    /// Integrated graphics. No shadows, close LOD transitions, undergrowth only
    /// in the immediate foreground.
    Low,
    Medium,
    #[default]
    High,
}

impl Quality {
    pub const ALL: [Quality; 3] = [Quality::Low, Quality::Medium, Quality::High];

    pub fn name(self) -> &'static str {
        match self {
            Quality::Low => "low",
            Quality::Medium => "medium",
            Quality::High => "high",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|quality| quality.name() == name.to_ascii_lowercase())
    }

    /// Pick a starting point from the adapter the renderer actually got.
    ///
    /// Integrated graphics are the floor spec, so they start at `Low` and the
    /// player can raise it; a discrete GPU starts at `High`. This is the
    /// "scales up automatically" half of the performance decision.
    ///
    /// `DeviceType` is not re-exported by Bevy, hence the direct `wgpu-types`
    /// dependency pinned to the version Bevy already resolves to — one entry in
    /// the lockfile, so it is the same type.
    pub fn for_adapter(adapter: &RenderAdapterInfo) -> Self {
        match adapter.device_type {
            DeviceType::DiscreteGpu => Quality::High,
            DeviceType::IntegratedGpu => Quality::Low,
            // Software rendering or something unrecognised: assume the worst.
            _ => Quality::Low,
        }
    }

    /// Write this preset's values into the live parameters.
    ///
    /// The numbers are measured, not guessed. On the Intel UHD at 1080p, with
    /// the 3 km island:
    ///
    /// * everything on — 28–33 fps;
    /// * medium values with shadows on — 32–43 fps, and shortening the shadow
    ///   distance from 350 m to 120 m changed nothing;
    /// * one cascade instead of four — 45–56 fps, still short;
    /// * shadows off — holds 60 in play.
    ///
    /// So shadows are the cliff on integrated graphics, and the cost is in
    /// fragment-side sampling rather than in the casters: removing the 13,000
    /// fern casters moved nothing. `Low` therefore turns shadows off, and no
    /// amount of distance tuning substitutes for that.
    pub fn apply(
        self,
        sky: &mut SkyParams,
        foliage: &mut FoliageParams,
        grass: &mut GrassParams,
        render: &mut TerrainRenderParams,
    ) {
        let sky_defaults = SkyParams::default();

        match self {
            Quality::Low => {
                sky.shadows_enabled = false;
                sky.shadow_cascades = 1;
                sky.shadow_distance = 200.0;
                sky.fog_start = WORLD_SIZE * 0.10;
                sky.fog_end = WORLD_SIZE * 0.40;
                foliage.undergrowth_draw_distance = 45.0;
                // Grass survives even the lowest preset: it is the cheapest
                // depth cue in the game and the thing the foreground looks
                // bare without. It gets a smaller patch instead.
                grass.enabled = true;
                grass.draw_distance = 20.0;
                grass.spacing = 1.5;
                render.lod_distances = [120.0, 260.0, 500.0];
            }
            Quality::Medium => {
                sky.shadows_enabled = true;
                sky.shadow_cascades = 2;
                sky.shadow_distance = 350.0;
                sky.fog_start = WORLD_SIZE * 0.16;
                sky.fog_end = WORLD_SIZE * 0.70;
                foliage.undergrowth_draw_distance = 90.0;
                grass.enabled = true;
                grass.draw_distance = 28.0;
                grass.spacing = 1.25;
                render.lod_distances = [220.0, 440.0, 820.0];
            }
            Quality::High => {
                sky.shadows_enabled = true;
                sky.shadow_cascades = sky_defaults.shadow_cascades;
                sky.shadow_distance = sky_defaults.shadow_distance;
                sky.fog_start = sky_defaults.fog_start;
                sky.fog_end = sky_defaults.fog_end;
                foliage.undergrowth_draw_distance =
                    FoliageParams::default().undergrowth_draw_distance;
                let grass_defaults = GrassParams::default();
                grass.enabled = true;
                grass.draw_distance = grass_defaults.draw_distance;
                grass.spacing = grass_defaults.spacing;
                render.lod_distances = TerrainRenderParams::default().lod_distances;
            }
        }
    }
}

/// Everything worth keeping between sessions, in one file.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Settings {
    pub quality: Quality,
    pub terrain: TerrainParams,
    pub foliage: FoliageParams,
    pub grass: GrassParams,
    pub lava: LavaParams,
    pub sky: SkyParams,
    pub player: PlayerParams,
    pub render: TerrainRenderParams,
    /// The wind field's numbers. Not this session's rolled *direction*, which
    /// is deliberately not persisted — see [`Wind`](crate::world::wind::Wind).
    pub wind: WindParams,
    /// The mix. Volumes and mutes are exactly the kind of thing that must
    /// survive a restart.
    pub audio: AudioParams,
    /// The compounds: their shape, the gate's cycle, the ladder and the
    /// body rules. Where they go is in `terrain`.
    pub compound: CompoundParams,
    /// The perks' thresholds and strengths, and the aim sway they steady.
    pub perks: PerkParams,
    pub aim: AimParams,
    /// The sights: their zooms, raise, steadiness and pace, and the scope's
    /// look.
    pub sights: SightParams,
    /// The kit: the binoculars' zoom and rangefinder, the scent mask's
    /// sprays.
    pub gear: crate::gear::GearParams,
}

impl Settings {
    fn read(path: &Path) -> Option<Self> {
        let text = fs::read_to_string(path).ok()?;
        // Strip a UTF-8 byte-order mark. This file is meant to be hand-editable,
        // and plenty of Windows tools — PowerShell's `Set-Content -Encoding
        // utf8` among them — add one, which RON rejects at 1:1 with a message
        // that does not mention the real cause. Cost an experiment to find.
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);

        match ron::from_str::<Settings>(text) {
            Ok(settings) => Some(settings),
            Err(err) => {
                // Do not silently fall back to defaults: a typo in a
                // hand-edited file would otherwise look like the game ignoring
                // the whole file.
                error!("{} could not be parsed, ignoring it: {err}", path.display());
                None
            }
        }
    }

    fn write(&self, path: &Path) -> Result<(), String> {
        fs::create_dir_all(SETTINGS_DIR).map_err(|err| err.to_string())?;
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|err| err.to_string())?;
        fs::write(path, text).map_err(|err| err.to_string())
    }
}

/// Requests from the dev panel, consumed by [`service_requests`].
///
/// A resource rather than direct file access in the UI so that saving and
/// loading happen in one place, and so the panel stays a view over state.
#[derive(Resource, Default)]
pub struct SettingsIo {
    pub save: bool,
    pub load: bool,
    /// Apply a preset on the next frame.
    pub apply_quality: Option<Quality>,
    /// The preset last applied or loaded, for the hub's settings page to
    /// show. `None` when nothing says (a file from before this was saved).
    pub quality: Option<Quality>,
    /// Last thing that happened, shown in the panel.
    pub status: String,
}

pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SettingsIo>()
            // Before the world is built: foliage draw distance is baked into
            // components at spawn, so a preset applied afterwards would not
            // take effect until the next rebuild.
            .add_systems(Startup, load_at_startup.before(WorldBuild))
            .add_systems(Update, service_requests);
    }
}

fn settings_path() -> PathBuf {
    PathBuf::from(SETTINGS_FILE)
}

/// Load `userdata/settings.ron` if it exists; otherwise pick a quality preset
/// from the adapter and leave everything else at its default.
#[allow(clippy::too_many_arguments)]
fn load_at_startup(
    adapter: Res<RenderAdapterInfo>,
    mut io: ResMut<SettingsIo>,
    mut terrain: ResMut<TerrainParams>,
    mut foliage: ResMut<FoliageParams>,
    mut grass: ResMut<GrassParams>,
    mut lava: ResMut<LavaParams>,
    mut sky: ResMut<SkyParams>,
    mut player: ResMut<PlayerParams>,
    mut render: ResMut<TerrainRenderParams>,
    mut wind: ResMut<WindParams>,
    mut audio: ResMut<AudioParams>,
    mut compound: ResMut<CompoundParams>,
    mut perks: ResMut<PerkParams>,
    mut aim: ResMut<AimParams>,
    mut sights: ResMut<SightParams>,
    mut gear: ResMut<crate::gear::GearParams>,
) {
    // An explicit `--quality` on the command line wins, so a benchmark can
    // measure a preset without touching the saved file.
    if let Some(forced) = crate::devtools::forced_quality() {
        forced.apply(&mut sky, &mut foliage, &mut grass, &mut render);
        io.quality = Some(forced);
        io.status = format!("--quality {} (command line)", forced.name());
        info!("Settings: {}", io.status);
        return;
    }

    if let Some(settings) = Settings::read(&settings_path()) {
        *terrain = settings.terrain;
        *foliage = settings.foliage;
        *grass = settings.grass;
        *lava = settings.lava;
        *sky = settings.sky;
        *player = settings.player;
        *render = settings.render;
        *wind = settings.wind;
        *audio = settings.audio;
        *compound = settings.compound;
        *perks = settings.perks;
        *aim = settings.aim;
        *sights = settings.sights;
        *gear = settings.gear;
        io.quality = Some(settings.quality);
        io.status = format!("loaded {SETTINGS_FILE}");
        info!("Settings: {}", io.status);
        return;
    }

    let quality = Quality::for_adapter(&adapter);
    quality.apply(&mut sky, &mut foliage, &mut grass, &mut render);
    io.quality = Some(quality);
    io.status = format!(
        "no saved settings; {} quality chosen for {}",
        quality.name(),
        adapter.name
    );
    info!("Settings: {}", io.status);
}

#[allow(clippy::too_many_arguments)]
fn service_requests(
    mut io: ResMut<SettingsIo>,
    mut terrain: ResMut<TerrainParams>,
    mut foliage: ResMut<FoliageParams>,
    mut grass: ResMut<GrassParams>,
    mut lava: ResMut<LavaParams>,
    mut sky: ResMut<SkyParams>,
    mut player: ResMut<PlayerParams>,
    mut render: ResMut<TerrainRenderParams>,
    mut wind: ResMut<WindParams>,
    mut audio: ResMut<AudioParams>,
    mut compound: ResMut<CompoundParams>,
    mut perks: ResMut<PerkParams>,
    mut aim: ResMut<AimParams>,
    mut sights: ResMut<SightParams>,
    mut gear: ResMut<crate::gear::GearParams>,
) {
    if let Some(quality) = io.apply_quality.take() {
        quality.apply(&mut sky, &mut foliage, &mut grass, &mut render);
        io.quality = Some(quality);
        io.status = format!("{} quality applied", quality.name());
        info!("Settings: {}", io.status);
    }

    if std::mem::take(&mut io.save) {
        let settings = Settings {
            // Recorded for information and for the hub to show; the
            // individual values are what is actually restored, since the
            // panel can diverge from any preset.
            quality: io.quality.unwrap_or_default(),
            terrain: terrain.clone(),
            foliage: foliage.clone(),
            grass: grass.clone(),
            lava: lava.clone(),
            sky: sky.clone(),
            player: player.clone(),
            render: render.clone(),
            wind: wind.clone(),
            audio: audio.clone(),
            compound: compound.clone(),
            perks: perks.clone(),
            aim: aim.clone(),
            sights: sights.clone(),
            gear: gear.clone(),
        };

        io.status = match settings.write(&settings_path()) {
            Ok(()) => format!("saved {SETTINGS_FILE}"),
            Err(err) => format!("could not save: {err}"),
        };
        info!("Settings: {}", io.status);
    }

    if std::mem::take(&mut io.load) {
        io.status = match Settings::read(&settings_path()) {
            Some(settings) => {
                *terrain = settings.terrain;
                *foliage = settings.foliage;
                *grass = settings.grass;
                *lava = settings.lava;
                *sky = settings.sky;
                *player = settings.player;
                *render = settings.render;
                *wind = settings.wind;
                *audio = settings.audio;
                *compound = settings.compound;
                *perks = settings.perks;
                *aim = settings.aim;
                *sights = settings.sights;
                *gear = settings.gear;
                io.quality = Some(settings.quality);
                format!("loaded {SETTINGS_FILE}")
            }
            None => format!("no readable {SETTINGS_FILE}"),
        };
        info!("Settings: {}", io.status);
    }
}
