//! The dev tuning panel.
//!
//! `F1` opens an egui panel with a slider for every tunable in the game, plus a
//! regenerate button. This exists because tuning terrain, foliage and animal
//! behaviour by editing source and waiting on a rebuild is both slow and
//! something only a programmer can do — every `Resource` in this project was
//! shaped with these sliders in mind.
//!
//! Two kinds of parameter live here, and the difference matters:
//!
//! * **Live** values (sky, lava glow, player movement) are read by their
//!   systems every frame, so a slider moves the game immediately.
//! * **Structural** values (terrain, volcano, foliage, lava geometry) are baked
//!   into meshes and entity placement, so they need the island rebuilt. The
//!   panel tracks whether the live values have drifted from what is on screen
//!   and marks the regenerate button when they have.

use std::time::{SystemTime, UNIX_EPOCH};

use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use bevy_egui::input::EguiWantsInput;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui};
use bevy_inspector_egui::quick::WorldInspectorPlugin;

use crate::devtools;
use crate::perception::{Awareness, HunterSignals, PerceptionParams, Senses};
use crate::player::{self, Player, PlayerParams, PlayerVitals, UiFocus};
use crate::settings::{Quality, SettingsIo};
use crate::world::foliage::FoliageParams;
use crate::world::grass::{GrassParams, GrassPatch};
use crate::world::heightfield::{
    Biome, Heightfield, LakeParams, SEA_LEVEL, TerrainParams, VolcanoParams, WORLD_MIN, WORLD_SIZE,
};
use crate::world::sky::SkyParams;
use crate::world::terrain::{DropZone, TerrainRenderParams, surface_name};
use crate::world::wind::{Wind, WindParams, WindZone, compass_name};
use bevy::ecs::system::SystemParam;

use crate::audio::synth::Footfall;
use crate::audio::{AudioParams, audible_predators};
use crate::creatures::behaviour::{Activity, Behaviour, BehaviourParams, Scatter, Temperament};
use crate::creatures::steering::SteeringParams;
use crate::creatures::{Creature, CreatureParams, Herd, Population, Species};

/// The creature section's resources, bundled because panel_ui is at Bevy's
/// sixteen-parameter ceiling and a SystemParam struct counts as one.
#[derive(SystemParam)]
struct CreaturePanel<'w> {
    params: ResMut<'w, CreatureParams>,
    herd: Res<'w, Herd>,
    /// The flyers: animals too, and the panel is at the ceiling.
    flyers: ResMut<'w, crate::creatures::flyers::FlyerParams>,
    flocks: Res<'w, crate::creatures::flyers::Flocks>,
}

/// The player's tunables and their current condition, bundled for the same
/// reason.
#[derive(SystemParam)]
struct PlayerPanel<'w> {
    params: ResMut<'w, PlayerParams>,
    vitals: ResMut<'w, PlayerVitals>,
    climb: ResMut<'w, crate::player::ClimbParams>,
    hunt: ResMut<'w, crate::weapons::Hunt>,
    weapons: ResMut<'w, crate::weapons::WeaponParams>,
    session: ResMut<'w, crate::session::SessionParams>,
    /// The minimap and the radar assist. Here rather than its own parameter
    /// because `panel_ui` is at the ceiling, and the radar is the player's.
    map: ResMut<'w, crate::map::MapParams>,
    /// The gun on screen: presentation, and the player's.
    viewmodel: ResMut<'w, crate::viewmodel::ViewmodelParams>,
    /// The perks and the aim sway: the player's, and the panel is at the
    /// ceiling.
    perks: ResMut<'w, crate::perks::PerkParams>,
    aim: ResMut<'w, crate::aim::AimParams>,
    held_perks: Res<'w, crate::perks::ActivePerks>,
    sway: Res<'w, crate::aim::AimSway>,
    /// The sights' numbers and their state: the player's, same ceiling.
    sights: ResMut<'w, crate::sights::SightParams>,
    sighting: Res<'w, crate::sights::Sighting>,
    /// The kit: the binoculars and the scent mask.
    gear: ResMut<'w, crate::gear::GearParams>,
    binoculars: Res<'w, crate::gear::Binoculars>,
}

/// Everything the wind section reads: the numbers, this session's direction, the
/// island the field is derived from, and where the player is standing in it.
#[derive(SystemParam)]
struct WindPanel<'w, 's> {
    params: ResMut<'w, WindParams>,
    wind: ResMut<'w, Wind>,
    field: Res<'w, Heightfield>,
    /// A `Query` rather than a `Single` so the panel still draws before the
    /// player has spawned — the map is useful without the marker on it.
    player: Query<'w, 's, &'static Transform, With<Player>>,
}

/// The grass section's two, bundled for the same reason: `panel_ui` is at
/// Bevy's sixteen-parameter ceiling and a `SystemParam` struct counts as one.
#[derive(SystemParam)]
struct GrassPanel<'w> {
    params: ResMut<'w, GrassParams>,
    patch: Res<'w, GrassPatch>,
}

/// The perception section: the shared numbers, what the hunter is emitting,
/// and what every animal currently knows.
#[derive(SystemParam)]
struct PerceptionPanel<'w, 's> {
    params: ResMut<'w, PerceptionParams>,
    signals: Res<'w, HunterSignals>,
    herd: Query<'w, 's, (&'static Transform, &'static Senses), With<Creature>>,
}

/// The behaviour section: what the animals are doing about what they know.
#[derive(SystemParam)]
struct BehaviourPanel<'w, 's> {
    params: ResMut<'w, BehaviourParams>,
    steering: ResMut<'w, SteeringParams>,
    acts: Query<'w, 's, &'static Behaviour>,
}

/// The rebuild request and where the player lands, bundled — same ceiling,
/// same reason, and they belong together anyway: the only thing that
/// repositions the player is a rebuild.
#[derive(SystemParam)]
struct WorldPanel<'w> {
    rebuild: ResMut<'w, WorldRebuild>,
    drop_zone: Res<'w, DropZone>,
    /// The compounds' live tunables and what is built — here rather than a
    /// parameter of its own because `panel_ui` is at the ceiling.
    compound: ResMut<'w, crate::world::compound::CompoundParams>,
    compounds: Res<'w, crate::world::compound::Compounds>,
}

/// How the world looks: the sky and light, the terrain's LOD distances and
/// its ground texture. Adjacent sections about appearance, one parameter slot.
#[derive(SystemParam)]
struct LookPanel<'w> {
    sky: ResMut<'w, SkyParams>,
    render: ResMut<'w, TerrainRenderParams>,
    ground: ResMut<'w, crate::world::ground::GroundParams>,
}

/// The mix, and what is currently making a noise.
#[derive(SystemParam)]
struct AudioPanel<'w, 's> {
    params: ResMut<'w, AudioParams>,
    signals: Res<'w, HunterSignals>,
    creatures: Query<'w, 's, &'static Transform, With<Creature>>,
}
use crate::world::volcano::LavaParams;
use crate::world::{BuiltFrom, WorldRebuild};

/// Panel state. Closed by default so screenshots and ordinary play are clean.
#[derive(Resource, Default)]
pub struct DevPanel {
    pub open: bool,
    /// Rebuild as soon as a structural slider is released, rather than waiting
    /// for the button. Off by default because a full island build is not
    /// instant, and dragging would otherwise queue one per frame.
    pub auto_rebuild: bool,
    /// `bevy-inspector-egui`'s entity/resource/asset browser, for the things
    /// this panel deliberately does not expose.
    pub show_inspector: bool,
    /// The wind map, kept between frames. See [`WindMapCache`].
    wind_map: Option<WindMapCache>,
    /// Which roster slot the Creatures section is editing.
    ///
    /// Several species now share the island, and they have identical tunables —
    /// twenty sliders each. Showing them all at once would be eighty sliders in
    /// one section, and the pair that matter are always the *same* slider on
    /// two animals. A radio row at the top is how you compare them: flip it and
    /// watch one number move.
    editing: usize,
    /// Which kind of flyer the Flyers section is editing, for the same reason.
    flyer_editing: usize,
}

/// The wind map as an uploaded texture, with the zone shares measured while it
/// was built, and the parameters it was built from.
///
/// Cached rather than redrawn because the first version painted one coloured
/// rectangle per sample every frame, and 4096 of those cost **30 fps** with the
/// section open — which would have made the panel's own frame-rate readout lie
/// about the game whenever anyone looked at the wind. The field only changes
/// when the island or the numbers do, so it is rebuilt then and not otherwise;
/// the player marker and the flow arrow are drawn over it fresh each frame.
struct WindMapCache {
    texture: egui::TextureHandle,
    /// Share of the island's land area in each zone, sheltered first.
    share: [f32; 3],
    /// The wind numbers and the terrain they were read against. Any change to
    /// either means the picture is out of date.
    from: (WindParams, TerrainParams),
}

pub struct DevPanelPlugin;

impl Plugin for DevPanelPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<EguiPlugin>() {
            app.add_plugins(EguiPlugin::default());
        }

        // `--dev-panel` starts with the panel open, which is how a screenshot
        // run can show it: `cargo run -- --shot --dev-panel`.
        let open = std::env::args().any(|arg| arg == "--dev-panel");

        app.insert_resource(DevPanel { open, ..default() })
            .add_plugins(WorldInspectorPlugin::default().run_if(inspector_shown))
            // Before the player's own Escape handling, so that closing the
            // panel with Escape does not also re-grab the mouse. `report_focus`
            // comes first so the controller sees this frame's egui state.
            .add_systems(
                Update,
                (report_focus, toggle_panel)
                    .chain()
                    .before(player::toggle_cursor),
            )
            .add_systems(
                PostStartup,
                // After the player grabs the cursor, so an initially open panel
                // ends up with a usable pointer.
                release_cursor.after(player::grab_cursor).run_if(panel_open),
            )
            .add_systems(EguiPrimaryContextPass, panel_ui.run_if(panel_open));
    }
}

fn release_cursor(cursor: Single<&mut CursorOptions, With<PrimaryWindow>>) {
    let mut cursor = cursor.into_inner();
    cursor.grab_mode = CursorGrabMode::None;
    cursor.visible = true;
}

/// Tell the player controller what egui is currently using, so the two are not
/// both acting on the same click or keypress.
fn report_focus(wants: Res<EguiWantsInput>, panel: Res<DevPanel>, mut focus: ResMut<UiFocus>) {
    focus.keyboard = panel.open && wants.wants_any_keyboard_input();
    focus.pointer = panel.open && wants.wants_any_pointer_input();
}

fn panel_open(panel: Res<DevPanel>) -> bool {
    panel.open
}

fn inspector_shown(panel: Res<DevPanel>) -> bool {
    panel.open && panel.show_inspector
}

/// Open and close the panel, and hand the mouse cursor back and forth.
///
/// egui needs a free, visible cursor; the first-person controller needs it
/// locked and hidden. Whichever is in charge owns it exclusively, which is why
/// this system takes the keyboard input mutably: Escape while the panel is open
/// means "close the panel", and must not reach the player's cursor toggle as
/// well.
fn toggle_panel(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut panel: ResMut<DevPanel>,
    cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
) {
    let toggled = if keys.just_pressed(KeyCode::F1) {
        panel.open = !panel.open;
        true
    } else if panel.open && keys.just_pressed(KeyCode::Escape) {
        keys.clear_just_pressed(KeyCode::Escape);
        panel.open = false;
        true
    } else {
        false
    };

    if !toggled {
        return;
    }

    let mut cursor = cursor.into_inner();
    if panel.open {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
    } else {
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
    }
}

#[allow(clippy::too_many_arguments)]
fn panel_ui(
    mut commands: Commands,
    mut contexts: EguiContexts,
    mut panel: ResMut<DevPanel>,
    mut world: WorldPanel,
    mut terrain: ResMut<TerrainParams>,
    mut foliage: ResMut<FoliageParams>,
    mut grass: GrassPanel,
    mut creatures: CreaturePanel,
    mut awareness: PerceptionPanel,
    mut doing: BehaviourPanel,
    mut lava: ResMut<LavaParams>,
    mut look: LookPanel,
    mut movement: PlayerPanel,
    mut air: WindPanel,
    mut audio: AudioPanel,
    mut io: ResMut<SettingsIo>,
) -> Result {
    let ctx = contexts.ctx_mut()?.clone();

    egui::Window::new("Dev panel  ·  F1")
        .default_pos([16.0, 96.0])
        .default_width(380.0)
        // Tall enough to hold a section's worth of sliders *and* the readout
        // underneath them. At egui's default height the wind map fell below the
        // fold of its own section, which makes a widget whose whole job is to be
        // looked at useless until someone drags the window taller.
        .default_height(640.0)
        .vscroll(true)
        .show(&ctx, |ui| {
            // Anything the island on screen was not built from needs a rebuild
            // before it means anything.
            let stale = world.rebuild.built_from.as_ref()
                != Some(&BuiltFrom::capture(&terrain, &foliage, &lava));

            // Set by any structural slider that has just been let go of, so
            // auto-rebuild fires once per drag rather than once per frame.
            let mut released = false;

            ui.horizontal(|ui| {
                let label = if stale {
                    "Regenerate island  *"
                } else {
                    "Regenerate island"
                };
                if ui.button(label).clicked() {
                    world.rebuild.requested = true;
                }
                ui.checkbox(&mut panel.auto_rebuild, "auto");
                if ui.button("random seed").clicked() {
                    terrain.seed = fresh_seed();
                    world.rebuild.requested = true;
                }
            });

            let stats = world.rebuild.stats;
            ui.label(format!(
                "last build {:.2?}  ·  {} chunks  ·  {} trees  ·  {} ferns  ·  {} boulders  ·  \
                 landmark: {}",
                world.rebuild.last_build,
                stats.chunks,
                stats.palms + stats.conifers,
                stats.ferns,
                stats.boulders,
                if stats.has_volcano {
                    "volcano"
                } else if stats.has_lake {
                    "lake"
                } else {
                    "none"
                },
            ));
            if stale {
                ui.colored_label(
                    egui::Color32::from_rgb(240, 190, 90),
                    "* terrain, volcano or foliage settings differ from what is on screen",
                );
            }

            ui.separator();

            egui::CollapsingHeader::new("Settings and quality")
                .default_open(true)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("quality:");
                        for quality in Quality::ALL {
                            if ui.button(quality.name()).clicked() {
                                io.apply_quality = Some(quality);
                            }
                        }
                    });
                    ui.label(
                        "presets change rendering cost only — shadows, LOD and draw distances. \
                         They never change terrain, foliage density or how the game plays.",
                    );

                    ui.horizontal(|ui| {
                        if ui.button("save").clicked() {
                            io.save = true;
                        }
                        if ui.button("load").clicked() {
                            io.load = true;
                        }
                        ui.label("userdata/settings.ron");
                    });
                    if !io.status.is_empty() {
                        ui.label(io.status.clone());
                    }
                });

            egui::CollapsingHeader::new("Terrain")
                .default_open(true)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut terrain.seed).speed(1.0));
                        ui.label("seed");
                        if ui.button("reset section").clicked() {
                            let (seed, biome) = (terrain.seed, terrain.biome);
                            *terrain = TerrainParams {
                                seed,
                                biome,
                                ..TerrainParams::default()
                            };
                        }
                    });
                    // The kind of island. A whole new island rather than a
                    // tweak, so it rebuilds straight away, as a new seed does.
                    ui.horizontal(|ui| {
                        ui.label("island");
                        for biome in Biome::ALL {
                            if ui
                                .selectable_value(&mut terrain.biome, biome, biome.name())
                                .clicked()
                            {
                                world.rebuild.requested = true;
                            }
                        }
                    });
                    // The badlands' own shape, oases and the life at them.
                    // Each range takes in its default, as egui clamps a
                    // value to its slider the moment it is drawn.
                    if terrain.biome == Biome::Badlands {
                        ui.label("the badlands");
                        let badlands = &mut terrain.badlands;
                        released |= slide(
                            ui,
                            &mut badlands.floor_relief,
                            0.0..=1.0,
                            "the floor keeps relief",
                            "",
                        );
                        released |= slide(
                            ui,
                            &mut badlands.mesa_cover,
                            0.0..=0.9,
                            "tablelands cover",
                            "",
                        );
                        released |= slide(
                            ui,
                            &mut badlands.mesa_height,
                            0.0..=120.0,
                            "mesas stand",
                            " m",
                        );
                        released |= slide(
                            ui,
                            &mut badlands.butte_height,
                            0.0..=80.0,
                            "buttes on them",
                            " m",
                        );
                        released |= slide(
                            ui,
                            &mut badlands.ramp_share,
                            0.0..=1.0,
                            "edges that are ramps",
                            "",
                        );
                        released |= slide(
                            ui,
                            &mut badlands.canyon_width,
                            5.0..=200.0,
                            "canyons",
                            " m wide",
                        );
                        released |= slide(
                            ui,
                            &mut badlands.wash_width,
                            2.0..=80.0,
                            "dry beds",
                            " m wide",
                        );
                        released |= slide(
                            ui,
                            &mut badlands.rock_steepness,
                            0.1..=0.6,
                            "bare rock past",
                            "",
                        );
                        released |= slide(ui, &mut badlands.oases[0], 0..=3, "oases, fewest", "");
                        released |= slide(ui, &mut badlands.oases[1], 0..=3, "and most", "");
                        released |= slide(
                            ui,
                            &mut badlands.oasis_hectares[0],
                            10.0..=200.0,
                            "an oasis, smallest",
                            " ha",
                        );
                        released |= slide(
                            ui,
                            &mut badlands.oasis_hectares[1],
                            10.0..=200.0,
                            "and largest",
                            " ha",
                        );
                        released |= slide(
                            ui,
                            &mut badlands.oasis_herds,
                            0.0..=1.0,
                            "herds at an oasis",
                            "",
                        );
                        released |= slide(
                            ui,
                            &mut badlands.oasis_predators,
                            0.0..=1.0,
                            "predators at one",
                            "",
                        );
                    }

                    released |= slide(
                        ui,
                        &mut terrain.max_altitude,
                        40.0..=600.0,
                        "peak altitude",
                        " m",
                    );
                    released |= slide(
                        ui,
                        &mut terrain.shore_offset,
                        0.0..=90.0,
                        "shore offset",
                        " m",
                    );
                    released |= slide(
                        ui,
                        &mut terrain.ocean_depth,
                        5.0..=160.0,
                        "ocean depth",
                        " m",
                    );
                    released |= slide(
                        ui,
                        &mut terrain.beach_height,
                        0.0..=30.0,
                        "beach height",
                        " m",
                    );
                    released |= slide(
                        ui,
                        &mut terrain.ground_variation,
                        0.0..=1.0,
                        "ground variation",
                        "",
                    );
                    released |= slide(
                        ui,
                        &mut terrain.crescent_chance,
                        0.0..=1.0,
                        "crescent chance",
                        "",
                    );
                    released |= slide(ui, &mut terrain.bay_radius, 0.05..=0.8, "bay radius", "");
                    released |= slide(ui, &mut terrain.bay_offset, 0.0..=0.9, "bay offset", "");
                    released |= slide(ui, &mut terrain.bay_depth, 0.0..=120.0, "bay depth", " m");
                    released |= slide(ui, &mut terrain.coast_inner, 0.05..=0.95, "coast inner", "");
                    released |= slide(ui, &mut terrain.coast_outer, 0.10..=1.30, "coast outer", "");

                    ui.add_space(4.0);
                    ui.label("landmass shape");
                    released |=
                        slide_log(ui, &mut terrain.base_frequency, 0.0002..=0.01, "base freq");
                    released |= slide(ui, &mut terrain.base_octaves, 1..=8, "base octaves", "");

                    ui.add_space(4.0);
                    ui.label("ridges");
                    released |= slide_log(
                        ui,
                        &mut terrain.ridge_frequency,
                        0.0002..=0.01,
                        "ridge freq",
                    );
                    released |= slide(ui, &mut terrain.ridge_octaves, 1..=8, "ridge octaves", "");
                    released |= slide(
                        ui,
                        &mut terrain.ridge_strength,
                        0.0..=1.5,
                        "ridge strength",
                        "",
                    );

                    ui.add_space(4.0);
                    ui.label("human-scale roughness");
                    released |= slide_log(
                        ui,
                        &mut terrain.detail_frequency,
                        0.002..=0.08,
                        "detail freq",
                    );
                    released |= slide(ui, &mut terrain.detail_octaves, 1..=6, "detail octaves", "");
                    released |= slide(
                        ui,
                        &mut terrain.detail_amplitude,
                        0.0..=20.0,
                        "detail amplitude",
                        " m",
                    );
                });

            egui::CollapsingHeader::new("Volcano").show(ui, |ui| {
                let volcano = &mut terrain.volcano;
                released |= slide(ui, &mut volcano.chance, 0.0..=1.0, "chance per island", "");
                released |= slide(ui, &mut volcano.radius, 60.0..=500.0, "base radius", " m");
                released |= slide(ui, &mut volcano.height, 20.0..=260.0, "cone height", " m");
                released |= slide(
                    ui,
                    &mut volcano.crater_fraction,
                    0.05..=0.60,
                    "crater fraction",
                    "",
                );
                released |= slide(
                    ui,
                    &mut volcano.crater_depth,
                    0.0..=120.0,
                    "crater depth",
                    " m",
                );
                ui.label(if stats.has_volcano {
                    "this seed rolled a volcano"
                } else {
                    "this seed has no volcano — reroll the seed or raise the chance"
                });
                if ui.button("reset section").clicked() {
                    terrain.volcano = VolcanoParams::default();
                    released = true;
                }
            });

            egui::CollapsingHeader::new("Lake").show(ui, |ui| {
                ui.label("dug on islands that rolled no volcano, so every island has a landmark");
                let lake = &mut terrain.lake;
                released |= slide(ui, &mut lake.radius, 80.0..=600.0, "basin radius", " m");
                released |= slide(ui, &mut lake.depth, 4.0..=80.0, "depth at centre", " m");
                ui.label(if stats.has_volcano {
                    "this seed rolled a volcano, so it has no lake"
                } else if stats.has_lake {
                    "this seed has a lake"
                } else {
                    "this seed found nowhere to put one — widen the basin or reroll the seed"
                });
                if ui.button("reset section").clicked() {
                    terrain.lake = LakeParams::default();
                    released = true;
                }
            });

            released |= crate::world::compound::panel::section(
                ui,
                &mut terrain.compounds,
                &mut world.compound,
                &world.compounds,
            );

            egui::CollapsingHeader::new("Foliage").show(ui, |ui| {
                ui.label("spacing is the candidate lattice: smaller is denser");
                released |= slide(
                    ui,
                    &mut foliage.tree_spacing,
                    8.0..=60.0,
                    "tree spacing",
                    " m",
                );
                released |= slide(ui, &mut foliage.tree_density, 0.0..=1.0, "tree density", "");
                released |= slide(
                    ui,
                    &mut foliage.fern_spacing,
                    6.0..=40.0,
                    "fern spacing",
                    " m",
                );
                released |= slide(ui, &mut foliage.fern_density, 0.0..=1.0, "fern density", "");
                released |= slide(
                    ui,
                    &mut foliage.rock_spacing,
                    12.0..=120.0,
                    "rock spacing",
                    " m",
                );
                released |= slide(ui, &mut foliage.rock_density, 0.0..=1.0, "rock density", "");

                ui.add_space(4.0);
                released |= slide(
                    ui,
                    &mut foliage.treeline_fraction,
                    0.0..=1.0,
                    "treeline",
                    "",
                );
                released |= slide(
                    ui,
                    &mut foliage.palm_max_altitude,
                    0.0..=220.0,
                    "palms below",
                    " m",
                );
                released |= slide(
                    ui,
                    &mut foliage.max_tree_steepness,
                    0.0..=1.0,
                    "max steepness",
                    "",
                );
                released |= slide(
                    ui,
                    &mut foliage.clearing_radius,
                    0.0..=60.0,
                    "drop-zone clearing",
                    " m",
                );
                released |= slide(
                    ui,
                    &mut foliage.undergrowth_draw_distance,
                    20.0..=600.0,
                    "undergrowth draw",
                    " m",
                );

                // Candidate counts, because density and spacing interact
                // quadratically and it is easy to ask for a million entities
                // without realising.
                let candidates = |spacing: f32, density: f32| {
                    let steps = (WORLD_SIZE / spacing) as usize;
                    (steps * steps) as f32 * density
                };
                ui.label(format!(
                    "candidates before ground filtering: {:.0}k trees, {:.0}k ferns",
                    candidates(foliage.tree_spacing, foliage.tree_density) / 1000.0,
                    candidates(foliage.fern_spacing, foliage.fern_density) / 1000.0,
                ));

                if ui.button("reset section").clicked() {
                    *foliage = FoliageParams::default();
                    released = true;
                }
            });

            // Grass is live rather than build-time: the patch follows the
            // camera, so every slider here takes effect without a world.rebuild.
            egui::CollapsingHeader::new("Near-field grass  (live)").show(ui, |ui| {
                let turf = &mut *grass.params;
                ui.checkbox(&mut turf.enabled, "grass");
                slide(ui, &mut turf.spacing, 0.5..=6.0, "spacing", " m");
                slide(ui, &mut turf.density, 0.0..=1.0, "density", "");
                slide(
                    ui,
                    &mut turf.draw_distance,
                    5.0..=120.0,
                    "draw distance",
                    " m",
                );
                slide(ui, &mut turf.height, 0.05..=1.2, "tuft height", " m");
                slide(ui, &mut turf.max_steepness, 0.0..=1.0, "max steepness", "");

                // The live count is the thing worth watching: it grows with the
                // square of the draw distance and is the entire cost of the
                // layer.
                ui.label(format!(
                    "{} tufts live around the camera",
                    grass.patch.live_count()
                ));

                if ui.button("reset section").clicked() {
                    *grass.params = GrassParams::default();
                }
            });

            // Creatures respawn themselves whenever any of this changes, since
            // the dimensions are baked into the meshes — so no island rebuild
            // is needed, but the herd does jump back to fresh positions.
            egui::CollapsingHeader::new("Creatures  (live, respawns the herd)").show(ui, |ui| {
                ui.checkbox(&mut creatures.params.enabled, "creatures");

                // The roster first, because it is what the island's character
                // is made of: a count per species, all of them at once. That
                // is the one view that answers "is this a reasonable island",
                // which no amount of per-species detail can.
                ui.label(format!(
                    "{} alive of {} on the island  —  {} of them hunt",
                    creatures.herd.live_count(),
                    creatures.params.total_count(),
                    creatures.params.dangerous_count(),
                ));
                for slot in 0..creatures.params.roster.len() {
                    let label = creatures.params.roster[slot].species.name.clone();
                    slide(
                        ui,
                        &mut creatures.params.roster[slot].count,
                        0..=40,
                        &label,
                        "",
                    );
                }

                // Adding a species is a roster edit, not a code change, which
                // is the whole point of the list. Only the species that exist
                // are offered — an empty `Species::default()` would spawn an
                // unnamed Allosaurus clone and look like a bug.
                ui.checkbox(
                    &mut creatures.params.roll,
                    "roll a new mix for every island (off keeps this roster)",
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label("add:");
                    for species in Species::island_pool()
                        .into_iter()
                        .chain(Species::glacier_pool())
                    {
                        let already = creatures
                            .params
                            .roster
                            .iter()
                            .any(|it| it.species.name == species.name);
                        if ui
                            .add_enabled(!already, egui::Button::new(&species.name))
                            .clicked()
                        {
                            creatures
                                .params
                                .roster
                                .push(Population { species, count: 2 });
                        }
                    }
                });

                ui.add_space(4.0);
                // Every species has the same twenty tunables, so the only way
                // to compare two is to flip between them and watch one number
                // move. Four species stacked would be eighty sliders and would
                // hide exactly that.
                let names: Vec<String> = creatures
                    .params
                    .roster
                    .iter()
                    .map(|it| it.species.name.clone())
                    .collect();
                if names.is_empty() {
                    return;
                }
                panel.editing = panel.editing.min(names.len() - 1);
                ui.horizontal(|ui| {
                    ui.label("editing:");
                    for (slot, name) in names.iter().enumerate() {
                        ui.radio_value(&mut panel.editing, slot, name);
                    }
                });
                let editing = panel.editing;
                // Read off before the mutable borrow of one species below,
                // which would otherwise lock the whole resource.
                let live = creatures.herd.live_count();
                let planned = creatures.params.total_count();
                let creatures = &mut *creatures.params;
                let species = &mut creatures.roster[editing].species;

                ui.label("body — lengths are gameplay: hits-to-down comes from total length");
                slide(ui, &mut species.body_length, 0.5..=8.0, "torso", " m");
                slide(
                    ui,
                    &mut species.body_radius,
                    0.1..=2.0,
                    "torso radius",
                    " m",
                );
                slide(ui, &mut species.neck_length, 0.2..=5.0, "neck", " m");
                slide(ui, &mut species.head_length, 0.2..=3.0, "head", " m");
                // Baked into the head, so it respawns. Carnivores wear teeth
                // whatever this says: they show them always.
                slide(ui, &mut species.gape, 0.0..=0.9, "mouth open", " rad");
                // Down to a stub: the sliders clamp existing values, so a
                // floor above a bear's 0.15 m tail would quietly lengthen it
                // (and respawn the herd) the moment this section was drawn.
                slide(ui, &mut species.tail_length, 0.05..=12.0, "tail", " m");
                slide(ui, &mut species.leg_length, 0.3..=6.0, "hip height", " m");
                // The upright plan: baked into the rest pose, so it respawns.
                // The rear is live — how far it stands up to warn.
                slide(
                    ui,
                    &mut species.upright,
                    0.0..=1.6,
                    "stands upright",
                    " rad",
                );
                slide(ui, &mut species.rear, 0.0..=1.4, "rears to warn", " rad");

                ui.label("gait");
                slide(
                    ui,
                    &mut species.walk_speed,
                    0.0..=12.0,
                    "walk speed",
                    " m/s",
                );
                slide(ui, &mut species.stride_rate, 0.1..=4.0, "strides", "/s");
                slide(
                    ui,
                    &mut species.stride_swing,
                    0.0..=1.2,
                    "leg swing",
                    " rad",
                );
                slide(ui, &mut species.tail_sway, 0.0..=1.0, "tail sway", " rad");
                slide(ui, &mut species.head_bob, 0.0..=0.5, "head bob", " rad");

                // Total length is what the lethal hit scale reads, so show it
                // rather than making anyone add up five sliders. Stance beside
                // it, because `foreleg_length` is the one number that decides
                // biped or quadruped and the word is clearer than the metres.
                ui.label(format!(
                    "{}: {:.1} m nose to tail, {} — {} alive of {} on the island",
                    species.name,
                    species.total_length(),
                    if species.stands_upright() {
                        "stands upright"
                    } else if species.foreleg_length >= species.leg_length * 0.7 {
                        "walks on four legs"
                    } else {
                        "walks on two"
                    },
                    live,
                    planned,
                ));
                slide(ui, &mut species.foreleg_length, 0.1..=6.0, "foreleg", " m");

                if ui.button("reset section").clicked() {
                    *creatures = CreatureParams::default();
                }
            });

            crate::creatures::flyers::panel::section(
                ui,
                &mut creatures.flyers,
                &creatures.flocks,
                &mut panel.flyer_editing,
            );

            // Live, and unusually so: the wind field is a pure function of the
            // heightfield and these numbers, evaluated on demand rather than
            // baked into anything, so every slider here moves the map the same
            // frame and no rebuild is involved.
            //
            // The map goes first inside the section rather than under 400 px of
            // sliders, because it is the thing worth looking at. The section
            // itself started open while its numbers were unsettled; Andrew
            // approved the balance on 2026-12-03, so default-open passes to
            // Perception, which is where the guesses now live. Whichever
            // section has an open question is the one that should be in front
            // of whoever opens the panel next.
            egui::CollapsingHeader::new("Wind and exposure  (live)")
                .default_open(false)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let bearing = air.wind.from_bearing;
                        ui.label(format!(
                            "blowing from the {} ({:.0}°)",
                            compass_name(bearing),
                            bearing,
                        ));
                        if ui.button("reroll").clicked() {
                            air.wind.from_bearing = crate::world::wind::roll_bearing();
                        }
                    });

                    // `xz()` because the map is a plan view: x is world x and y
                    // is world z throughout this widget.
                    let standing = air.player.iter().next().map(|at| at.translation.xz());
                    // Every animal and what it knows, so the map can show
                    // where a detection is coming from rather than only that
                    // there is one.
                    let herd: Vec<(Vec2, Senses)> = awareness
                        .herd
                        .iter()
                        .map(|(at, sense)| (at.translation.xz(), *sense))
                        .collect();
                    let share = wind_map(
                        ui,
                        &mut panel.wind_map,
                        &air.field,
                        &terrain,
                        &air.params,
                        &air.wind,
                        standing,
                        &herd,
                    );

                    if let Some(here) = standing {
                        let speed = air.params.speed_at(&air.field, here.x, here.y);
                        ui.label(format!(
                            "standing in {} air: {:.1} m/s, scent {:.0} m  ·  {:.0} m from \
                             water, {:.0} m up",
                            air.params.zone(speed).name(),
                            speed,
                            air.params.scent_range(speed),
                            air.field.coast_distance_at(here.x, here.y),
                            air.field.height_at(here.x, here.y),
                        ));
                    }
                    // The gale band in metres as well as in land share, because
                    // a fraction cannot be pictured and an altitude can — and
                    // because watching these metres change from seed to seed is
                    // the whole argument for setting the band as a fraction.
                    let band = air.params.gale_band(&air.field);
                    ui.label(format!(
                        "full {:.0} m/s on the top {:.0}% of the land, which on this island is \
                         above {:.0} m; the climb to it starts at {:.0} m",
                        air.params.mountain_speed,
                        air.params.gale_land_fraction * 100.0,
                        band.summit,
                        band.foot,
                    ));
                    // And the softer measure beside it: how much of the island
                    // plays as each zone. It reads higher than the gale fraction
                    // on purpose — ground part-way up the climb is already windy
                    // enough to count as exposed without being a full gale — and
                    // it is the number worth judging the balance on.
                    ui.label(format!(
                        "land area:  {:.0}% sheltered  ·  {:.0}% shore  ·  {:.0}% exposed",
                        share[0] * 100.0,
                        share[1] * 100.0,
                        share[2] * 100.0,
                    ));

                    ui.add_space(4.0);
                    ui.label(
                        "direction is rolled once per session and then fixed; speed is a \
                         property of place, read off altitude and distance to water",
                    );
                    slide(ui, &mut air.wind.from_bearing, 0.0..=360.0, "bearing", "°");

                    ui.add_space(4.0);
                    ui.label("the three speeds, which are specified in DESIGN.md");
                    let wind = &mut *air.params;
                    slide(ui, &mut wind.inland_speed, 0.0..=10.0, "inland", " m/s");
                    slide(ui, &mut wind.shore_speed, 0.0..=20.0, "shore", " m/s");
                    slide(ui, &mut wind.mountain_speed, 0.0..=40.0, "mountain", " m/s");

                    ui.add_space(4.0);
                    ui.label(
                        "where those zones sit. the two gradients are independent: distance to \
                         water alone drives the shore wind, altitude alone drives the mountain \
                         wind, and the mountain term is switched off across the shore band so a \
                         clifftop above the surf is a shore and not a gale",
                    );
                    slide(
                        ui,
                        &mut wind.shelter_distance,
                        20.0..=1200.0,
                        "shore wind reaches",
                        " m inland",
                    );
                    // Land-area shares rather than altitudes, so they mean the
                    // same thing on every seed and survive the peak-altitude
                    // slider moving. The resolved metres are printed under the
                    // map, because a fraction is not something you can picture.
                    slide(
                        ui,
                        &mut wind.gale_land_fraction,
                        0.01..=0.60,
                        "full gale on the top",
                        " of the land",
                    );
                    slide(
                        ui,
                        &mut wind.high_ground_fraction,
                        0.02..=0.90,
                        "wind starts rising at the top",
                        " of the land",
                    );

                    ui.add_space(4.0);
                    ui.label("how far the player's scent carries, at the lowest and highest speed");
                    slide(
                        ui,
                        &mut wind.scent_range_still,
                        5.0..=120.0,
                        "still air",
                        " m",
                    );
                    slide(ui, &mut wind.scent_range_gale, 20.0..=600.0, "gale", " m");

                    if ui.button("reset section").clicked() {
                        *air.params = WindParams::default();
                    }
                });

            // DESIGN.md asks for detections to be observable, and the reason
            // is that an animal reacting to something 175 m away and out of
            // sight is indistinguishable from a bug. This is that: the
            // hunter's emissions as numbers, the herd's awareness as a tally,
            // and each animal drawn on the wind map above, coloured by what it
            // currently knows.
            egui::CollapsingHeader::new("Perception  (live)")
                .default_open(false)
                .show(ui, |ui| {
                    let signals = *awareness.signals;
                    let tally = Awareness::tally(awareness.herd.iter().map(|(_, sense)| sense));

                    ui.label("what the hunter is giving away right now");
                    ui.label(format!(
                        "moving {:.1} m/s  ·  scent {:.0} m  ·  noise {}",
                        signals.speed,
                        signals.scent_range,
                        if signals.noise_radius > 0.0 {
                            format!("{:.0} m", signals.noise_radius)
                        } else {
                            "silent".to_string()
                        },
                    ));
                    ui.colored_label(
                        if tally.aware() > 0 {
                            egui::Color32::from_rgb(240, 150, 110)
                        } else {
                            egui::Color32::from_rgb(140, 200, 140)
                        },
                        format!(
                            "{} of {} animals have you  —  {} smell, {} hear, {} see",
                            tally.aware(),
                            tally.total,
                            tally.smelling,
                            tally.hearing,
                            tally.seeing,
                        ),
                    );
                    ui.label(
                        "on the map above: grey unaware, amber hears, orange smells, red sees",
                    );

                    // The four gaits as metres, on the ground the hunter is
                    // standing on and in the wind they are standing in.
                    // Computed before the sliders take a mutable borrow of the
                    // same parameters, which is also the honest order: this is
                    // the *result* of the sliders below.
                    //
                    // It exists because the sliders multiply together with a
                    // squared speed term, which is not a sum to do in your
                    // head — and what the curve has to get right is these four
                    // reading as four distinguishable tiers.
                    let surface =
                        air.field
                            .surface_at_world(signals.eye.x, signals.eye.z, &terrain);
                    let tiers = [
                        ("crouch", movement.params.crouch_speed),
                        ("walk", movement.params.walk_speed),
                        ("hurry", movement.params.fast_walk_speed),
                        ("run", movement.params.sprint_speed),
                    ]
                    .iter()
                    .map(|(name, speed)| {
                        let metres = crate::perception::footsteps_at(
                            &awareness.params,
                            &air.params,
                            *speed,
                            surface,
                            signals.wind_speed,
                        );
                        if metres > 0.0 {
                            format!("{name} {metres:.0} m")
                        } else {
                            format!("{name} silent")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("  ·  ");

                    ui.add_space(4.0);
                    let senses = &mut *awareness.params;
                    ui.label("scent");
                    slide(
                        ui,
                        &mut senses.plume_half_angle,
                        5.0..=90.0,
                        "plume half-angle",
                        "°",
                    );

                    ui.add_space(4.0);
                    ui.label(
                        "footsteps: the 30-50 m band is specified, and so is silence below the \
                     slow gait and in a full gale",
                    );
                    ui.label(format!("on {}:  {tiers}", surface_name(surface)));

                    slide(
                        ui,
                        &mut senses.footstep_radius_quiet,
                        5.0..=120.0,
                        "quietest ground",
                        " m",
                    );
                    slide(
                        ui,
                        &mut senses.footstep_radius_loud,
                        5.0..=200.0,
                        "noisiest ground",
                        " m",
                    );
                    slide(
                        ui,
                        &mut senses.silent_speed,
                        0.0..=8.0,
                        "silent at or below",
                        " m/s",
                    );
                    slide(ui, &mut senses.loud_speed, 1.0..=20.0, "loudest at", " m/s");
                    slide(
                        ui,
                        &mut senses.climb_noise,
                        0.0..=80.0,
                        "climbing a tree carries",
                        " m",
                    );

                    ui.add_space(4.0);
                    ui.label(
                        "sight lines are blocked by terrain, trees and boulders as drawn; \
                         ferns hide a crouched hunter only",
                    );
                    slide(
                        ui,
                        &mut senses.tree_cover_margin,
                        0.0..=2.0,
                        "cover hides you within",
                        " m of its edge",
                    );
                    slide(
                        ui,
                        &mut senses.fern_reach,
                        0.0..=6.0,
                        "crouched, a fern hides you up to",
                        " m in front",
                    );
                    slide(
                        ui,
                        &mut senses.sight_step,
                        1.0..=20.0,
                        "sight sample every",
                        " m",
                    );
                    slide(ui, &mut senses.memory_seconds, 0.0..=120.0, "memory", " s");

                    ui.add_space(4.0);
                    ui.label(
                        "attacking: it closes, rears up and calls, then commits. The warning \
                         is the window the player gets instead of a weapon, and a charge is \
                         faster than their sprint on purpose — terrain is the answer, not a \
                         footrace.",
                    );
                    // Same species selector as the Creatures section, and
                    // deliberately the *same* slot: picking a species in one
                    // place picks it in both, so you are never editing the
                    // Allosaurus's teeth and the Stegosaurus's eyes at once.
                    let names: Vec<String> = creatures
                        .params
                        .roster
                        .iter()
                        .map(|it| it.species.name.clone())
                        .collect();
                    if names.is_empty() {
                        return;
                    }
                    panel.editing = panel.editing.min(names.len() - 1);
                    ui.horizontal(|ui| {
                        ui.label("editing:");
                        for (slot, name) in names.iter().enumerate() {
                            ui.radio_value(&mut panel.editing, slot, name);
                        }
                    });
                    let health = movement.params.max_health;
                    let attack = &mut creatures.params.roster[panel.editing].species;
                    let bite = attack.bite_damage();
                    ui.label(format!(
                        "{}: {:.1} m long, so one bite takes {:.0} of {:.0} health — {}",
                        attack.name,
                        attack.total_length(),
                        bite,
                        health,
                        if bite >= health {
                            "fatal outright".to_string()
                        } else {
                            format!(
                                "{} bites to kill, and nothing heals",
                                (health / bite).ceil()
                            )
                        },
                    ));
                    slide(ui, &mut attack.charge_speed, 1.0..=20.0, "charge", " m/s");
                    slide(
                        ui,
                        &mut attack.strike_reach,
                        0.5..=12.0,
                        "bites within",
                        " m",
                    );
                    slide(
                        ui,
                        &mut attack.threaten_seconds,
                        0.0..=4.0,
                        "warns for",
                        " s",
                    );
                    slide(
                        ui,
                        &mut attack.strike_cooldown,
                        0.2..=10.0,
                        "bites every",
                        " s",
                    );

                    ui.add_space(4.0);
                    // A carnivore and a plant-eater are supposed to sense
                    // differently — forward-facing eyes and a long nose on one,
                    // near-panoramic vision and better ears on the other — so
                    // these are per-species and the selector above applies.
                    ui.label(format!("{}'s senses", attack.name));
                    let eyes = &mut attack.senses;
                    slide(ui, &mut eyes.sight_range, 5.0..=600.0, "sight range", " m");
                    slide(ui, &mut eyes.sight_cone, 10.0..=360.0, "field of view", "°");
                    slide(ui, &mut eyes.scent_sensitivity, 0.0..=4.0, "nose", "×");
                    slide(ui, &mut eyes.hearing_sensitivity, 0.0..=4.0, "ears", "×");

                    if ui.button("reset section").clicked() {
                        *awareness.params = PerceptionParams::default();
                    }
                });

            // Named states rather than a utility score, because the question
            // this section has to answer is "why is that animal walking over
            // there" — and "scored 0.62" is not an answer anyone can act on.
            egui::CollapsingHeader::new("Behaviour  (live)")
                .default_open(true)
                .show(ui, |ui| {
                    ui.checkbox(&mut doing.params.enabled, "behaviour");
                    ui.label(Activity::tally(doing.acts.iter()).summary());

                    // Both temperaments now live on the island at once, which
                    // is what Andrew asked for on 2026-12-03: "herbivores and
                    // carnivores must exist in the same session island.
                    // otherwise it doesn't seem realistic." So this is no
                    // longer the only way to see the prey rules — it stays
                    // because swapping a species' temperament is still the
                    // fastest way to test one set of rules on both bodies.
                    for slot in 0..creatures.params.roster.len() {
                        let species = &mut creatures.params.roster[slot].species;
                        ui.horizontal(|ui| {
                            ui.label(format!("the {} is", species.name));
                            for temperament in [Temperament::Dangerous, Temperament::Benign] {
                                if ui
                                    .selectable_label(
                                        species.temperament == temperament,
                                        temperament.name(),
                                    )
                                    .clicked()
                                {
                                    species.temperament = temperament;
                                }
                            }
                        });
                    }

                    ui.add_space(4.0);
                    let acts = &mut *doing.params;
                    ui.label("predators hold a patch of the island rather than roaming it");
                    slide(
                        ui,
                        &mut acts.territory_radius,
                        20.0..=1200.0,
                        "territory",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.threaten_distance,
                        1.0..=60.0,
                        "warns within",
                        " m",
                    );

                    ui.add_space(4.0);
                    ui.label(
                        "eating. Grazing is what makes an animal unaware, which is the only \
                         reason an ambush can succeed — and a carcass is a place a predator \
                         returns to, which is what makes one predictable.",
                    );
                    slide(
                        ui,
                        &mut acts.graze_interval,
                        2.0..=180.0,
                        "eats every",
                        " s",
                    );
                    slide(ui, &mut acts.graze_seconds, 1.0..=60.0, "grazes for", " s");
                    slide(ui, &mut acts.feed_seconds, 1.0..=120.0, "feeds for", " s");
                    slide(ui, &mut acts.carcass_meals, 1..=20, "meals per carcass", "");
                    slide(
                        ui,
                        &mut acts.grazing_alertness,
                        0.0..=1.0,
                        "head-down, notices within this much of the scatter radius",
                        "",
                    );
                    slide(ui, &mut acts.ambush_seconds, 0.0..=30.0, "head start", " s");
                    // Real numbers off the roster rather than a guessed
                    // fraction, which was the best that could be said when
                    // predator and prey were one animal with a flag flipped.
                    //
                    // With several species this is a matrix, and the two ends
                    // of it are what matter: the fastest carnivore against the
                    // slowest and the fastest plant-eater. **If the hard end
                    // is zero, some species is uncatchable** — which may be
                    // exactly right (that is what being fast is for) but
                    // should be a decision rather than a surprise.
                    let fastest = |hunts: bool| {
                        creatures
                            .params
                            .roster
                            .iter()
                            .filter(|it| {
                                it.count > 0
                                    && (it.species.temperament == Temperament::Dangerous) == hunts
                            })
                            .map(|it| it.species.charge_speed)
                            .fold(f32::NEG_INFINITY, f32::max)
                    };
                    let slowest_prey = creatures
                        .params
                        .roster
                        .iter()
                        .filter(|it| it.count > 0 && it.species.temperament == Temperament::Benign)
                        .map(|it| it.species.charge_speed)
                        .fold(f32::INFINITY, f32::min);
                    let predator = fastest(true);
                    let easy = (predator - slowest_prey).max(0.0);
                    let hard = (predator - fastest(false)).max(0.0);
                    ui.label(format!(
                        "so a feeding animal lets a predator reach {:.0} m, and is then run \
                         down for {:.0} s. The fastest carnivore on this roster gains \
                         {easy:.1} m/s on the slowest plant-eater ({:.0} m over that chase) \
                         and {hard:.1} m/s on the fastest ({:.0} m)",
                        acts.scatter_radius * acts.grazing_alertness,
                        acts.ambush_seconds,
                        acts.ambush_seconds * easy,
                        acts.ambush_seconds * hard,
                    ));

                    ui.add_space(4.0);
                    ui.label(
                        "wounded: any animal, herbivores included, and only while it can see \
                         or smell you. Slower, which is how 'unable to get away' works.",
                    );
                    slide(
                        ui,
                        &mut acts.wounded_seconds,
                        1.0..=300.0,
                        "stays furious",
                        " s",
                    );
                    slide(
                        ui,
                        &mut acts.wounded_speed,
                        0.05..=1.0,
                        "keeps this much speed",
                        "",
                    );

                    ui.add_space(4.0);
                    ui.label(
                        "carnivore against carnivore. Different species is predation, the \
                         same species is a fight — attritional, on the same health pool the \
                         player's rifle draws from. Watch it with --clash-test.",
                    );
                    slide(
                        ui,
                        &mut acts.rival_notice,
                        10.0..=400.0,
                        "an equal seen or smelled within",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.rival_aggression,
                        0.0..=1.0,
                        "of pairs fight rather than part",
                        "",
                    );
                    slide(
                        ui,
                        &mut acts.big_rival_aggression,
                        0.0..=1.0,
                        "of pairs fight, for the big ones",
                        "",
                    );
                    slide(
                        ui,
                        &mut acts.big_rival_length,
                        5.0..=25.0,
                        "big means at least",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.retreat_health,
                        0.0..=1.0,
                        "breaks off below this much health",
                        "",
                    );
                    slide(
                        ui,
                        &mut acts.bully_margin,
                        1.0..=3.0,
                        "run rather than fight if this much longer",
                        "×",
                    );
                    slide(
                        ui,
                        &mut acts.apex_length,
                        5.0..=25.0,
                        "nothing stands up to anything longer than",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.pack_courage,
                        1..=10,
                        "this many of one kind will take on something bigger",
                        "",
                    );
                    slide(
                        ui,
                        &mut acts.pack_radius,
                        5.0..=300.0,
                        "and count as together within",
                        " m",
                    );
                    // The pecking order as the roster currently resolves it,
                    // because `bully_margin` and `apex_length` are ratios and
                    // metres and neither can be pictured. This is the line to
                    // read after moving either of them.
                    let mut order: Vec<(f32, &str)> = creatures
                        .params
                        .roster
                        .iter()
                        .filter(|it| {
                            it.count > 0 && it.species.temperament == Temperament::Dangerous
                        })
                        .map(|it| (it.species.total_length(), it.species.name.as_str()))
                        .collect();
                    order.sort_by(|a, b| b.0.total_cmp(&a.0));
                    if order.is_empty() {
                        ui.label("no carnivores on the roster, so none of this can happen");
                    } else {
                        ui.label(format!(
                            "on this roster, longest first: {}",
                            order
                                .iter()
                                .map(|(length, name)| {
                                    format!(
                                        "{name} {length:.1} m{}",
                                        if *length > acts.apex_length {
                                            " (apex)"
                                        } else {
                                            ""
                                        },
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join(" · "),
                        ));
                    }

                    ui.add_space(4.0);
                    ui.label("prey: flight distance is rolled per animal, not per species");
                    slide(
                        ui,
                        &mut acts.flee_distance_min,
                        5.0..=300.0,
                        "runs at least",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.flee_distance_max,
                        10.0..=600.0,
                        "and at most",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.scatter_radius,
                        10.0..=400.0,
                        "scatters from carnivores within",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.flee_seconds,
                        0.0..=30.0,
                        "stays committed",
                        " s",
                    );

                    ui.add_space(4.0);
                    ui.label(
                        "on an attack — a pounce, a kill, a fight, a bite on you — every \
                         herbivore in earshot scatters a long way, waits, then drifts home. \
                         Any fresh fright while waiting or walking back starts the wait over.",
                    );
                    slide(
                        ui,
                        &mut acts.alarm_radius,
                        10.0..=600.0,
                        "hears an attack within",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.attack_scatter_min,
                        10.0..=1000.0,
                        "and runs to at least",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.attack_scatter_max,
                        10.0..=1000.0,
                        "and at most",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.attack_scatter_seconds,
                        5.0..=300.0,
                        "gives up running after",
                        " s",
                    );
                    slide(
                        ui,
                        &mut acts.scatter_stall_seconds,
                        0.5..=60.0,
                        "or after this long boxed in, gaining no ground",
                        " s",
                    );
                    slide(
                        ui,
                        &mut acts.settle_seconds,
                        0.0..=600.0,
                        "waits before regrouping",
                        " s",
                    );
                    // Where the island's herbivores are in that cycle, because
                    // a region emptying for ten minutes after one kill is the
                    // intended result and is indistinguishable from a bug
                    // without it.
                    let mut phases = [0usize; 4];
                    for behaviour in doing.acts.iter() {
                        let index = match behaviour.scatter {
                            Scatter::Settled => 0,
                            Scatter::Running { .. } => 1,
                            Scatter::Wary { .. } => 2,
                            Scatter::Regrouping => 3,
                        };
                        phases[index] += 1;
                    }
                    if phases[1] + phases[2] + phases[3] == 0 {
                        ui.label("no attack has scattered anything");
                    } else {
                        ui.label(format!(
                            "{} scattering  ·  {} wary  ·  {} regrouping",
                            phases[1], phases[2], phases[3],
                        ));
                    }

                    ui.add_space(4.0);
                    ui.label(
                        "a hunter up a tree: anything that came for them stands at the trunk. \
                         The big ones shake it; the rest wait, then lose interest.",
                    );
                    slide(
                        ui,
                        &mut acts.besiege_distance,
                        1.0..=30.0,
                        "stands within",
                        " m of the trunk",
                    );
                    slide(
                        ui,
                        &mut acts.shake_length,
                        2.0..=30.0,
                        "shakes the tree if at least",
                        " m long",
                    );
                    slide(
                        ui,
                        &mut acts.give_up_seconds,
                        1.0..=300.0,
                        "otherwise gives up after",
                        " s",
                    );
                    slide(
                        ui,
                        &mut acts.bored_seconds,
                        1.0..=600.0,
                        "then walks away for",
                        " s",
                    );
                    slide(
                        ui,
                        &mut acts.turn_away_seconds,
                        0.0..=15.0,
                        "deaf to the hunter while turning away",
                        " s",
                    );
                    slide(
                        ui,
                        &mut acts.trail_hunger_seconds,
                        0.0..=7200.0,
                        "a predator follows blood if unfed for",
                        " s",
                    );
                    slide(
                        ui,
                        &mut acts.blood_scent_range,
                        0.0..=300.0,
                        "and smells it downwind from",
                        " m",
                    );

                    ui.add_space(4.0);
                    ui.label(
                        "gunfire, one step per shot: predators come towards it, prey leaves. \
                         Ten shots bring a predator from the edge of its hearing.",
                    );
                    slide(
                        ui,
                        &mut acts.gunfire_radius,
                        10.0..=1500.0,
                        "a shot carries",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.gunfire_pull,
                        0.0..=200.0,
                        "draws predators in by",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.gunfire_push_min,
                        0.0..=300.0,
                        "pushes prey at least",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.gunfire_push_max,
                        0.0..=300.0,
                        "and at most",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.dart_flee_min,
                        0.0..=400.0,
                        "a darted animal runs at least",
                        " m",
                    );
                    slide(
                        ui,
                        &mut acts.dart_flee_max,
                        0.0..=400.0,
                        "and at most",
                        " m",
                    );

                    ui.add_space(4.0);
                    ui.label(
                        "steering scores a fan of headings on slope, water, lava and the goal; \
                         no navmesh until compounds",
                    );
                    let steer = &mut *doing.steering;
                    slide(ui, &mut steer.candidates, 3..=32, "headings considered", "");
                    slide(ui, &mut steer.look_ahead, 2.0..=60.0, "looks ahead", " m");
                    slide(ui, &mut steer.turn_rate, 0.1..=6.0, "turn rate", " rad/s");
                    slide(ui, &mut steer.turn_cost, 0.0..=4.0, "cost of turning", "");
                    slide(ui, &mut steer.goal_weight, 0.0..=60.0, "goal weight", "");
                    slide(ui, &mut steer.max_steepness, 0.0..=1.0, "climbs up to", "");
                    slide(
                        ui,
                        &mut steer.slope_penalty,
                        0.0..=80.0,
                        "slope penalty",
                        "",
                    );
                    slide(
                        ui,
                        &mut steer.water_penalty,
                        0.0..=200.0,
                        "water penalty",
                        "",
                    );
                    slide_log(ui, &mut steer.lava_penalty, 1.0..=2000.0, "lava penalty");

                    if ui.button("reset section").clicked() {
                        *doing.params = BehaviourParams::default();
                        *doing.steering = SteeringParams::default();
                    }
                });

            // The two buses are a stated requirement; the rest is tuning. The
            // readout matters more than it looks, because this is the one
            // system in the project that cannot be verified from a screenshot
            // or a log — the only honest check is listening, so the panel at
            // least says what *should* be audible.
            egui::CollapsingHeader::new("Audio  (live)")
                .default_open(true)
                .show(ui, |ui| {
                    let mix = &mut *audio.params;
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut mix.master_muted, "mute all");
                        ui.checkbox(&mut mix.sfx_muted, "mute SFX");
                        ui.checkbox(&mut mix.music_muted, "mute music");
                    });
                    slide(ui, &mut mix.master_volume, 0.0..=1.0, "master", "");
                    slide(ui, &mut mix.sfx_volume, 0.0..=1.0, "SFX", "");
                    slide(ui, &mut mix.music_volume, 0.0..=1.0, "music", "");
                    slide(
                        ui,
                        &mut mix.music_fade_in,
                        0.1..=10.0,
                        "music comes up over",
                        " s",
                    );
                    slide(
                        ui,
                        &mut mix.music_fade_out,
                        0.1..=10.0,
                        "and goes over",
                        " s",
                    );
                    ui.label(
                        "no music plays during a hunt by design — it would mask the sound \
                         cues the whole perception mechanic rests on. The lodge's own score \
                         plays while the hub is open, and fades as it closes.",
                    );

                    ui.add_space(4.0);
                    ui.label(
                        "the wind makes no sound of its own. All it does is muffle \
                         everything else, which is the mirror of it masking the player's \
                         own noise to the animals — and the reason hearing less is the \
                         cost of high ground.",
                    );
                    slide(
                        ui,
                        &mut mix.wind_masks_sound,
                        0.0..=1.0,
                        "a gale muffles",
                        "",
                    );

                    ui.add_space(4.0);
                    ui.label("the sea, which is a place cue and is muffled like anything else");
                    slide(ui, &mut mix.surf_volume, 0.0..=1.0, "surf at the shore", "");
                    slide(
                        ui,
                        &mut mix.surf_distance,
                        20.0..=800.0,
                        "surf carries",
                        " m",
                    );

                    ui.add_space(4.0);
                    ui.label("the player's own footfalls, voiced by the ground underfoot");
                    slide(ui, &mut mix.footstep_volume, 0.0..=1.0, "footsteps", "");

                    ui.add_space(4.0);
                    ui.label(
                        "the shooting: a hit thumps back where it went in, late by the \
                         speed of sound, and the reload is heard part by part",
                    );
                    slide(ui, &mut mix.gunshot_volume, 0.0..=1.0, "gunshot", "");
                    slide(ui, &mut mix.hit_volume, 0.0..=1.0, "a hit", "");
                    slide(
                        ui,
                        &mut mix.hit_distance,
                        50.0..=1000.0,
                        "a hit heard up to",
                        " m",
                    );
                    slide(
                        ui,
                        &mut mix.speed_of_sound,
                        100.0..=1000.0,
                        "speed of sound",
                        " m/s",
                    );
                    slide(ui, &mut mix.reload_volume, 0.0..=1.0, "reload", "");
                    slide(ui, &mut mix.bow_volume, 0.0..=1.0, "bow string", "");

                    ui.add_space(4.0);
                    ui.label(
                        "the animals. Their footfalls are the close cue the silence makes \
                         room for; a call is the distant warning that has to survive a \
                         gale, because an unseen predator must not be an unavoidable one \
                         when there is no weapon to hand.",
                    );
                    slide(
                        ui,
                        &mut mix.creature_step_volume,
                        0.0..=1.0,
                        "their feet",
                        "",
                    );
                    slide(
                        ui,
                        &mut mix.creature_step_distance,
                        5.0..=200.0,
                        "feet carry",
                        " m",
                    );
                    slide(ui, &mut mix.call_volume, 0.0..=1.0, "calls", "");
                    slide(
                        ui,
                        &mut mix.call_carries,
                        0.0..=1.0,
                        "a roar cuts through",
                        "",
                    );
                    slide(
                        ui,
                        &mut mix.call_interval,
                        2.0..=60.0,
                        "roughly every",
                        " s",
                    );
                    slide(
                        ui,
                        &mut mix.call_distance,
                        20.0..=600.0,
                        "heard up to",
                        " m",
                    );
                    // How far each kind carries is the flyers' own, in their
                    // section.
                    slide(
                        ui,
                        &mut mix.flyer_call_volume,
                        0.0..=1.0,
                        "pterosaurs' and birds' calls",
                        "",
                    );

                    ui.add_space(4.0);
                    let surface = air.field.surface_at_world(
                        audio.signals.eye.x,
                        audio.signals.eye.z,
                        &terrain,
                    );
                    ui.label(format!(
                        "underfoot: {} ({} footfall)  ·  SFX bus {:.2}  ·  music bus {:.2}",
                        surface_name(surface),
                        Footfall::for_surface(surface).name(),
                        audio.params.sfx(),
                        audio.params.music(),
                    ));
                    ui.label(format!(
                        "{} of {} animals are within earshot",
                        audible_predators(
                            &audio.params,
                            &audio.signals,
                            audio.creatures.iter().map(|at| at.translation),
                        ),
                        audio.creatures.iter().len(),
                    ));

                    if ui.button("reset section").clicked() {
                        *audio.params = AudioParams::default();
                    }
                });

            egui::CollapsingHeader::new("Sky and light  (live)").show(ui, |ui| {
                slide(
                    ui,
                    &mut look.sky.sun_elevation,
                    0.0..=90.0,
                    "sun elevation",
                    "°",
                );
                slide(
                    ui,
                    &mut look.sky.sun_bearing,
                    0.0..=360.0,
                    "sun bearing",
                    "°",
                );
                slide_log(
                    ui,
                    &mut look.sky.sun_illuminance,
                    100.0..=130_000.0,
                    "sun illuminance",
                );
                slide_log(
                    ui,
                    &mut look.sky.ambient_brightness,
                    10.0..=30_000.0,
                    "ambient",
                );

                ui.add_space(4.0);
                ui.checkbox(&mut look.sky.shadows_enabled, "shadows");
                slide(
                    ui,
                    &mut look.sky.shadow_distance,
                    100.0..=2000.0,
                    "shadow distance",
                    " m",
                );
                slide(
                    ui,
                    &mut look.sky.shadow_cascades,
                    1..=4,
                    "shadow cascades",
                    "",
                );

                ui.add_space(4.0);
                slide(ui, &mut look.sky.fog_start, 0.0..=3000.0, "fog start", " m");
                slide(ui, &mut look.sky.fog_end, 100.0..=6000.0, "fog end", " m");

                ui.add_space(4.0);
                ui.label("the sky is the fog's colour at the horizon, deepening overhead");
                ui.horizontal(|ui| {
                    ui.color_edit_button_rgb(&mut look.sky.zenith_color);
                    ui.label("overhead");
                    ui.color_edit_button_rgb(&mut look.sky.fog_color);
                    ui.label("horizon and fog");
                    ui.color_edit_button_rgb(&mut look.sky.ambient_color);
                    ui.label("ambient");
                });
                slide(
                    ui,
                    &mut look.sky.sky_gradient,
                    0.1..=3.0,
                    "haze band (lower is thinner)",
                    "",
                );
                ui.horizontal(|ui| {
                    ui.color_edit_button_rgb(&mut look.sky.sun_glow_color);
                    ui.label("sun glow, in the sky and the fog");
                });
                slide(ui, &mut look.sky.sun_glow, 0.0..=2.0, "glow strength", "");
                slide(
                    ui,
                    &mut look.sky.sun_glow_exponent,
                    1.0..=200.0,
                    "glow tightness",
                    "",
                );

                if ui.button("reset section").clicked() {
                    *look.sky = SkyParams::default();
                }
            });

            egui::CollapsingHeader::new("Terrain rendering  (live)").show(ui, |ui| {
                ui.label(
                    "distance at which each terrain LOD takes over; closer is cheaper \
                          and costs detail (skirts close the seams)",
                );
                let [near, mid, far] = &mut look.render.lod_distances;
                slide(ui, near, 60.0..=600.0, "LOD 1 from", " m");
                slide(ui, mid, 100.0..=1200.0, "LOD 2 from", " m");
                slide(ui, far, 200.0..=2500.0, "LOD 3 from", " m");

                ui.add_space(4.0);
                ui.label(
                    "the ground's detail texture, one per surface, from the heightfield's \
                     own classification. 0 is the flat vertex colour.",
                );
                slide(
                    ui,
                    &mut look.ground.strength,
                    0.0..=1.0,
                    "ground detail",
                    "",
                );
                slide(
                    ui,
                    &mut look.ground.tile_metres,
                    1.0..=30.0,
                    "repeats every",
                    " m",
                );
                slide(
                    ui,
                    &mut look.ground.fade_from,
                    0.0..=500.0,
                    "full detail to",
                    " m",
                );
                slide(ui, &mut look.ground.fade_to, 10.0..=1500.0, "gone by", " m");

                if ui.button("reset section").clicked() {
                    *look.render = TerrainRenderParams::default();
                    *look.ground = crate::world::ground::GroundParams::default();
                }
            });

            egui::CollapsingHeader::new("Lava").show(ui, |ui| {
                ui.label(
                    "glow, pulse, light and lethality are live; the flow's shape needs a rebuild",
                );
                ui.checkbox(&mut lava.lethal, "lava is lethal");
                slide(ui, &mut lava.damage_per_second, 1.0..=300.0, "damage", "/s");
                ui.label(format!(
                    "{:.1} s to kill at {:.0} health",
                    movement.params.max_health / lava.damage_per_second.max(0.001),
                    movement.params.max_health,
                ));

                ui.add_space(4.0);
                slide(ui, &mut lava.glow, 0.0..=6.0, "glow", "");
                slide(ui, &mut lava.scroll_speed, 0.0..=1.0, "scroll speed", "");
                slide_log(ui, &mut lava.crater_light, 10_000.0..=30_000_000.0, "light");

                ui.add_space(4.0);
                released |= slide(ui, &mut lava.flow_width, 1.0..=30.0, "flow width", " m");
                released |= slide(ui, &mut lava.flow_steps, 10..=400, "flow steps", "");
                released |= slide(
                    ui,
                    &mut lava.flow_step_length,
                    2.0..=20.0,
                    "step length",
                    " m",
                );

                if ui.button("reset section").clicked() {
                    *lava = LavaParams::default();
                    released = true;
                }
            });

            egui::CollapsingHeader::new("Player  (live)").show(ui, |ui| {
                let human = &mut *movement.params;
                slide(ui, &mut human.walk_speed, 1.0..=20.0, "walk", " m/s");
                slide(ui, &mut human.fast_walk_speed, 1.0..=25.0, "hurry", " m/s");
                slide(ui, &mut human.sprint_speed, 1.0..=30.0, "sprint", " m/s");
                slide(ui, &mut human.crouch_speed, 0.3..=10.0, "crouch", " m/s");
                slide(ui, &mut human.jump_speed, 1.0..=16.0, "jump", " m/s");
                slide(ui, &mut human.gravity, 1.0..=40.0, "gravity", " m/s²");
                slide(
                    ui,
                    &mut human.stand_eye_height,
                    0.5..=3.0,
                    "eye height",
                    " m",
                );
                slide(
                    ui,
                    &mut human.crouch_eye_height,
                    0.3..=2.0,
                    "crouch eye",
                    " m",
                );
                slide_log(
                    ui,
                    &mut human.look_sensitivity,
                    0.0002..=0.02,
                    "look sensitivity",
                );

                ui.add_space(4.0);
                ui.label(
                    "trees: E climbs, E climbs down. Perched, nothing bites; a big animal \
                     shakes you out. Watch it with --climb-test.",
                );
                let trees = &mut *movement.climb;
                slide(ui, &mut trees.reach, 0.5..=8.0, "climb from within", " m");
                slide(
                    ui,
                    &mut trees.perch_height,
                    2.0..=15.0,
                    "perch eye height",
                    " m",
                );
                slide(
                    ui,
                    &mut trees.climb_seconds,
                    0.2..=15.0,
                    "climb takes",
                    " s",
                );
                slide(
                    ui,
                    &mut trees.descend_seconds,
                    0.2..=10.0,
                    "climb down takes",
                    " s",
                );
                slide(
                    ui,
                    &mut trees.shake_seconds,
                    0.5..=20.0,
                    "shaken out after",
                    " s",
                );
                slide(ui, &mut trees.fall_damage, 0.0..=100.0, "fall costs", "");
                slide(
                    ui,
                    &mut trees.stunned_seconds,
                    0.0..=10.0,
                    "stunned for",
                    " s",
                );

                ui.add_space(4.0);
                ui.label(
                    "weapons: a trophy hunt carries only the tranquiliser; a survival \
                     hunter picks one rifle before the hunt. One round per click. A head \
                     shot kills outright. Tab swaps hunt type in play.",
                );
                ui.horizontal(|ui| {
                    for kind in [
                        crate::weapons::HuntType::Survival,
                        crate::weapons::HuntType::Trophy,
                        crate::weapons::HuntType::Cull,
                        crate::weapons::HuntType::Recovery,
                    ] {
                        if ui
                            .selectable_label(movement.hunt.kind == kind, kind.name())
                            .clicked()
                        {
                            movement.hunt.kind = kind;
                        }
                    }
                    if movement.hunt.kind == crate::weapons::HuntType::Trophy {
                        ui.checkbox(&mut movement.hunt.any_animal, "any animal");
                    }
                    if movement.hunt.kind == crate::weapons::HuntType::Cull {
                        ui.checkbox(&mut movement.hunt.darts, "with the tranquiliser");
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    // Every weapon, trophy locks or not: this is development.
                    ui.label("rifle");
                    for &rifle in crate::weapons::Rifle::ALL {
                        if ui
                            .selectable_label(movement.hunt.rifle == rifle, rifle.name())
                            .clicked()
                        {
                            movement.hunt.rifle = rifle;
                        }
                    }
                });
                let arms = &mut *movement.weapons;
                slide(ui, &mut arms.semi_magazine, 1..=100, "semi-auto holds", "");
                slide(
                    ui,
                    &mut arms.semi_reload_seconds,
                    0.2..=15.0,
                    "semi-auto reload",
                    " s",
                );
                slide(ui, &mut arms.double_magazine, 1..=10, "double holds", "");
                slide(
                    ui,
                    &mut arms.double_reload_seconds,
                    0.2..=15.0,
                    "double reload",
                    " s",
                );
                slide(
                    ui,
                    &mut arms.double_power,
                    1.0..=10.0,
                    "double power",
                    "× round",
                );
                slide(
                    ui,
                    &mut arms.rifle_range,
                    20.0..=1500.0,
                    "rifle range",
                    " m",
                );
                slide(
                    ui,
                    &mut arms.dart_magazine,
                    1..=10,
                    "tranquiliser holds",
                    " darts",
                );
                slide(
                    ui,
                    &mut arms.dart_reload_seconds,
                    0.2..=15.0,
                    "dart reload",
                    " s",
                );
                slide(
                    ui,
                    &mut arms.dart_onset_seconds,
                    0.2..=15.0,
                    "dart takes effect after",
                    " s",
                );
                slide(ui, &mut arms.dart_range, 10.0..=500.0, "dart range", " m");
                slide(
                    ui,
                    &mut arms.hit_allowance,
                    0.5..=3.0,
                    "hit allowance",
                    "× body",
                );
                ui.label(
                    "where it lands: rump to base of skull is the body. A lethal round in the \
                     head kills, in the body a round; a dart in the head or body counts. The \
                     tail or a leg is a minor wound, and a dart there does not count. A rifle \
                     wound bleeds a trail to follow.",
                );
                slide(
                    ui,
                    &mut arms.minor_wound_min,
                    0.0..=0.5,
                    "a tail or leg wound takes at least",
                    " of its life",
                );
                slide(
                    ui,
                    &mut arms.minor_wound_max,
                    0.0..=0.5,
                    "and at most",
                    " of its life",
                );
                slide(
                    ui,
                    &mut arms.minor_wound_cap,
                    0.0..=1.0,
                    "minor wounds take no more than",
                    " of its life in all",
                );
                slide(
                    ui,
                    &mut arms.bleed_seconds,
                    0.0..=900.0,
                    "a wound bleeds for",
                    " s",
                );
                slide(
                    ui,
                    &mut arms.blood_spacing,
                    0.5..=20.0,
                    "a drop every",
                    " m",
                );
                slide(
                    ui,
                    &mut arms.blood_fade_seconds,
                    10.0..=1800.0,
                    "and each lasts",
                    " s",
                );
                slide(
                    ui,
                    &mut arms.bleed_out_fraction,
                    0.0..=1.0,
                    "bleeds to death once it has lost more than",
                    " of its life",
                );
                slide(
                    ui,
                    &mut arms.bleed_out_seconds,
                    5.0..=900.0,
                    "a mortal wound kills in",
                    " s",
                );
                ui.label(
                    "ballistics: rounds fall and take time. The sight is true at its zero, \
                     low beyond it — hold over, and lead a moving animal.",
                );
                slide(
                    ui,
                    &mut arms.rifle_speed,
                    100.0..=1500.0,
                    "rifle muzzle speed",
                    " m/s",
                );
                slide(
                    ui,
                    &mut arms.rifle_zero,
                    0.0..=400.0,
                    "rifle zeroed at",
                    " m",
                );
                slide(ui, &mut arms.dart_speed, 20.0..=400.0, "dart speed", " m/s");
                slide(ui, &mut arms.dart_zero, 0.0..=120.0, "dart zeroed at", " m");
                slide(ui, &mut arms.gravity, 0.0..=20.0, "gravity", " m/s²");
                slide(
                    ui,
                    &mut arms.puff_size,
                    0.1..=4.0,
                    "a miss kicks up a puff of",
                    "× size",
                );
                slide(
                    ui,
                    &mut arms.puff_seconds,
                    0.2..=6.0,
                    "which hangs for",
                    " s",
                );
                slide(
                    ui,
                    &mut arms.blood_puff_size,
                    0.1..=4.0,
                    "a rifle hit throws blood mist of",
                    "× size",
                );
                slide(
                    ui,
                    &mut arms.blood_puff_seconds,
                    0.1..=4.0,
                    "which hangs for",
                    " s",
                );
                ui.label(
                    "the bow: silent — no report, nothing on the island hears it — and \
                     weak, so it takes several arrows. Arrows fly visibly and drop; past \
                     its range one is spent and falls harmlessly.",
                );
                slide(ui, &mut arms.bow_range, 10.0..=200.0, "bow range", " m");
                slide(
                    ui,
                    &mut arms.bow_reload_seconds,
                    0.05..=5.0,
                    "next arrow nocked in",
                    " s",
                );
                slide(
                    ui,
                    &mut arms.bow_power,
                    0.05..=3.0,
                    "an arrow does",
                    "× round",
                );
                slide(
                    ui,
                    &mut arms.arrow_speed,
                    20.0..=150.0,
                    "arrow speed",
                    " m/s",
                );
                slide(ui, &mut arms.arrow_zero, 0.0..=60.0, "bow sighted at", " m");
                slide(
                    ui,
                    &mut arms.arrow_puff_share,
                    0.0..=1.0,
                    "an arrow's puff",
                    "× a round's",
                );
                slide(
                    ui,
                    &mut arms.arrow_stays_seconds,
                    0.0..=1800.0,
                    "a miss stands in the ground for",
                    " s",
                );
                slide(
                    ui,
                    &mut arms.arrow_fade_seconds,
                    0.1..=10.0,
                    "and sinks away over",
                    " s",
                );
                slide(
                    ui,
                    &mut arms.arrows_in_the_ground,
                    0..=200,
                    "at most standing in the ground",
                    " arrows",
                );
                slide(
                    ui,
                    &mut arms.arrows_in_an_animal,
                    0..=40,
                    "at most left in an animal",
                    " arrows",
                );
                slide(
                    ui,
                    &mut arms.spent_arrow_drag,
                    0.0..=20.0,
                    "a spent arrow slows by",
                    " /s",
                );
                trophy_armoury(ui, arms);
                for (weapon, distance) in [
                    (crate::weapons::Weapon::SemiAuto, 200.0),
                    (crate::weapons::Weapon::SemiAuto, 400.0),
                    (crate::weapons::Weapon::Tranquiliser, 40.0),
                    (crate::weapons::Weapon::Tranquiliser, 80.0),
                    (crate::weapons::Weapon::Bow, 30.0),
                    (crate::weapons::Weapon::Bow, 50.0),
                ] {
                    let gun = arms.gun(weapon);
                    ui.label(format!(
                        "  {} at {distance:.0} m: hold {:.2} m high, {:.2} s in flight",
                        weapon.name(),
                        crate::weapons::holdover(gun, arms.gravity, distance),
                        distance / gun.speed.max(1.0),
                    ));
                }
                ui.label("the gun in hand: drawn only, the shot still leaves from the eye.");
                let held = &mut *movement.viewmodel;
                ui.checkbox(&mut held.shown, "show the gun");
                ui.checkbox(&mut held.in_flight, "and while flying (noclip)");
                slide(ui, &mut held.offset.x, -0.5..=0.5, "held right", " m");
                slide(ui, &mut held.offset.y, -0.5..=0.2, "held up", " m");
                slide(ui, &mut held.offset.z, -0.8..=0.0, "held forward", " m");
                slide(ui, &mut held.recoil, 0.0..=3.0, "recoil", "×");
                slide(ui, &mut held.sway, 0.0..=3.0, "stride sway", "×");

                ui.add_space(4.0);
                ui.label(
                    "the hunt: E at the obelisk calls the ship; survive, then stand in the \
                     beam. Over your head in the sea, the hunter swims and may be taken.",
                );
                let hunt_rules = &mut *movement.session;
                slide(
                    ui,
                    &mut hunt_rules.call_seconds,
                    1.0..=120.0,
                    "survive after the call",
                    " s",
                );
                slide(
                    ui,
                    &mut hunt_rules.call_reach,
                    1.0..=20.0,
                    "call from within",
                    " m",
                );
                slide(
                    ui,
                    &mut hunt_rules.beam_radius,
                    1.0..=30.0,
                    "beam radius",
                    " m",
                );
                slide(
                    ui,
                    &mut hunt_rules.beam_seconds,
                    0.5..=15.0,
                    "beam lift takes",
                    " s",
                );
                slide(
                    ui,
                    &mut hunt_rules.ship_height,
                    10.0..=120.0,
                    "ship hovers at",
                    " m",
                );
                slide(
                    ui,
                    &mut hunt_rules.marine_chance,
                    0.0..=1.0,
                    "chance the sea takes you",
                    "",
                );
                ui.label(
                    "a recovery: the ship comes to a darted specimen, and a predator \
                     feeding on it takes a bite out of it, which the mount keeps.",
                );
                slide(
                    ui,
                    &mut hunt_rules.specimen_seconds,
                    1.0..=180.0,
                    "ship reaches a specimen after",
                    " s",
                );
                slide(
                    ui,
                    &mut hunt_rules.specimen_ruined_after,
                    1.0..=60.0,
                    "a bite out of it after feeding for",
                    " s",
                );
                slide(ui, &mut human.swim_speed, 0.2..=6.0, "swim speed", " m/s");

                ui.add_space(4.0);
                ui.label(
                    "the minimap: M swaps local and whole island. The radar assist \
                     (F2) rings each animal by what it knows of you; saved to \
                     userdata/assists.ron.",
                );
                let map = &mut *movement.map;
                let mut save = ui.checkbox(&mut map.radar_assist, "radar assist").changed();
                // Saved once the drag ends, or on a typed or clicked change,
                // so a drag does not write the file every frame.
                let span = ui.add(
                    egui::Slider::new(&mut map.local_metres, 150.0..=1500.0)
                        .text("local view spans")
                        .suffix(" m"),
                );
                save |= span.drag_stopped() || (span.changed() && !span.dragged());
                if save {
                    map.save();
                }

                ui.add_space(4.0);
                slide(ui, &mut human.max_health, 10.0..=500.0, "max health", "");
                let max_health = human.max_health;
                ui.horizontal(|ui| {
                    ui.label(format!("health now {:.0}", movement.vitals.health));
                    if ui.button("heal").clicked() {
                        movement.vitals.health = max_health;
                        movement.vitals.burning_for = 0.0;
                    }
                });

                if ui.button("reset section").clicked() {
                    *movement.params = PlayerParams::default();
                }
            });

            crate::perks::panel_section(
                ui,
                &mut movement.perks,
                &mut movement.aim,
                &movement.held_perks,
                &movement.sway,
            );
            crate::sights::panel_section(ui, &mut movement.sights, &movement.sighting);
            crate::gear::panel_section(ui, &mut movement.gear, &movement.binoculars);

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("to drop zone").clicked() {
                    world.rebuild.reposition_player = true;
                }
                if ui.button("screenshot").clicked() {
                    devtools::capture_timestamped(&mut commands);
                }
                ui.checkbox(&mut panel.show_inspector, "world inspector");
            });
            ui.label(format!(
                "drop zone {:.0}, {:.0}, {:.0}   ·   F8 flight   F12 screenshot",
                world.drop_zone.0.x, world.drop_zone.0.y, world.drop_zone.0.z
            ));
            ui.label(
                "the panel holds the cursor: WASD still moves, right-drag to look, \
                 F1 or Esc hands the mouse back",
            );

            if released
                && panel.auto_rebuild
                && world.rebuild.built_from.as_ref()
                    != Some(&BuiltFrom::capture(&terrain, &foliage, &lava))
            {
                world.rebuild.requested = true;
            }
        });

    Ok(())
}

/// A plan view of the island's wind field, returning the share of its land area
/// in each of the three zones, sheltered first.
///
/// This widget is the reason the wind thresholds are not three numbers guessed
/// in source. How much of an island plays as sheltered, shore or exposed cannot
/// be predicted from a shelter distance and two altitudes, and it changes with
/// every seed — so it is drawn, and the sliders above move it while you watch.
/// RESUME_TOMORROW.md asked for exactly this before the thresholds were set.
#[allow(clippy::too_many_arguments)]
fn wind_map(
    ui: &mut egui::Ui,
    cache: &mut Option<WindMapCache>,
    field: &Heightfield,
    terrain: &TerrainParams,
    params: &WindParams,
    wind: &Wind,
    standing: Option<Vec2>,
    herd: &[(Vec2, Senses)],
) -> [f32; 3] {
    /// Samples per side: 4096 of them at 48 m apart on a 3 km island — coarse
    /// enough to miss a single ridge, fine enough to show where the zones are.
    const CELLS: usize = 64;
    const SIZE: f32 = 208.0;

    let key = (params.clone(), terrain.clone());
    if cache.as_ref().is_none_or(|cached| cached.from != key) {
        let mut pixels = Vec::with_capacity(CELLS * CELLS);
        let mut counts = [0.0f32; 3];
        let mut land = 0.0f32;
        // Resolved once for the island rather than per sample: it walks an
        // altitude histogram, and this loop runs 4096 times.
        let band = params.gale_band(field);

        // An image's first row is its top one, and the top of the map is north,
        // which is +Z — so the rows are walked backwards through world z. Same
        // compass the HUD reads out.
        for row in 0..CELLS {
            for column in 0..CELLS {
                let here = Vec2::new(
                    WORLD_MIN + (column as f32 + 0.5) / CELLS as f32 * WORLD_SIZE,
                    WORLD_MIN
                        + (CELLS - 1 - row) as f32 * WORLD_SIZE / CELLS as f32
                        + WORLD_SIZE * 0.5 / CELLS as f32,
                );
                let altitude = field.height_at(here.x, here.y);

                pixels.push(if altitude <= SEA_LEVEL {
                    egui::Color32::from_rgb(26, 36, 54)
                } else {
                    let speed =
                        params.speed_in(altitude, field.coast_distance_at(here.x, here.y), band);
                    land += 1.0;
                    counts[match params.zone(speed) {
                        WindZone::Sheltered => 0,
                        WindZone::Shore => 1,
                        WindZone::Exposed => 2,
                    }] += 1.0;
                    exposure_colour(params, speed)
                });
            }
        }

        *cache = Some(WindMapCache {
            texture: ui.ctx().load_texture(
                "wind map",
                egui::ColorImage::new([CELLS, CELLS], pixels),
                // Nearest, so the map stays honest about its own resolution
                // rather than implying detail it does not have.
                egui::TextureOptions::NEAREST,
            ),
            // An island with no land at all is a degenerate seed, not a crash.
            share: if land > 0.0 {
                counts.map(|count| count / land)
            } else {
                [0.0; 3]
            },
            from: key,
        });
    }
    let cached = cache.as_ref().expect("just filled in above");

    let (rect, _) = ui.allocate_exact_size(egui::vec2(SIZE, SIZE), egui::Sense::hover());
    let painter = ui.painter_at(rect);

    let to_screen = |p: Vec2| {
        egui::pos2(
            rect.left() + (p.x - WORLD_MIN) / WORLD_SIZE * SIZE,
            rect.bottom() - (p.y - WORLD_MIN) / WORLD_SIZE * SIZE,
        )
    };

    painter.image(
        cached.texture.id(),
        rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
    painter.rect_stroke(
        rect,
        0.0,
        egui::Stroke::new(1.0, egui::Color32::from_gray(80)),
        egui::StrokeKind::Inside,
    );

    // The arrow is drawn through the player rather than in a corner, because
    // the wind that matters is the one where they are standing, and because
    // which way it crosses the island they are looking at is the whole question
    // a player asks of a wind indicator.
    let origin = standing.map(to_screen).unwrap_or(rect.center());
    let flow = egui::vec2(wind.flow().x, -wind.flow().y) * 30.0;
    painter.arrow(
        origin - flow,
        flow * 2.0,
        egui::Stroke::new(2.0, egui::Color32::from_rgb(120, 205, 255)),
    );

    // The animals, before the player marker, so a creature standing on the
    // hunter does not hide them.
    //
    // Colour is what the animal *knows*, strongest sense winning, because that
    // is the question being asked of this map: not where the herd is, but
    // which of them the player has given themselves away to, and from which
    // direction. Sight is drawn last and reddest since it is the one the
    // player can do something about by moving.
    for (at, sense) in herd {
        let dot = to_screen(*at);
        let colour = if sense.sees {
            egui::Color32::from_rgb(255, 90, 80)
        } else if sense.smells {
            egui::Color32::from_rgb(255, 160, 60)
        } else if sense.hears {
            egui::Color32::from_rgb(240, 220, 90)
        } else {
            egui::Color32::from_gray(150)
        };

        painter.circle_filled(dot, 2.5, colour);
        if sense.detects() {
            // A ring, so an alerted animal is findable on a 208 px map without
            // hunting for a two-pixel colour change.
            painter.circle_stroke(dot, 5.0, egui::Stroke::new(1.0, colour));
        }
    }

    if let Some(here) = standing {
        let at = to_screen(here);
        painter.circle_filled(at, 3.5, egui::Color32::WHITE);
        painter.circle_stroke(at, 3.5, egui::Stroke::new(1.0, egui::Color32::BLACK));
    }

    cached.share
}

/// Ground colour for the wind map: dark green where the air is still, through
/// straw at the shore, to white in a gale.
///
/// Three stops rather than a smooth hue sweep, so the three *named* zones are
/// what the eye picks out — the point of the map is judging how much of an
/// island is each one, not reading an exact speed off a gradient.
fn exposure_colour(params: &WindParams, speed: f32) -> egui::Color32 {
    const STOPS: [[f32; 3]; 3] = [
        [46.0, 82.0, 58.0],
        [206.0, 190.0, 84.0],
        [246.0, 248.0, 255.0],
    ];

    let span = (params.mountain_speed - params.inland_speed).max(0.001);
    let t = ((speed - params.inland_speed) / span).clamp(0.0, 1.0) * 2.0;
    let stop = (t.floor() as usize).min(1);
    let blend = t - stop as f32;

    let channel = |k: usize| (STOPS[stop][k] + (STOPS[stop + 1][k] - STOPS[stop][k]) * blend) as u8;
    egui::Color32::from_rgb(channel(0), channel(1), channel(2))
}

/// A labelled slider that reports whether a drag has just finished.
///
/// Structural parameters use that to rebuild the island once, on release,
/// instead of once per frame of a drag — a full rebuild takes long enough that
/// doing it continuously would make the slider unusable.
fn slide<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    label: &str,
    suffix: &str,
) -> bool {
    ui.add(egui::Slider::new(value, range).text(label).suffix(suffix))
        .drag_stopped()
}

/// The trophy-unlocked weapons and the tranquiliser's upgrades (Andrew,
/// 2026-12-14): when each opens, and how each handles. Every default sits
/// inside its slider's range — egui clamps to the range on draw.
fn trophy_armoury(ui: &mut egui::Ui, arms: &mut crate::weapons::WeaponParams) {
    use crate::weapons::Weapon;
    ui.label(
        "trophy-unlocked weapons: each opens at a lifetime count of trophies, from the hunt \
         after the one that earned it. The hub locks them; this panel and --rifle do not.",
    );
    ui.label("lever-action: four in a tube, twice a round, quick to work");
    slide(ui, &mut arms.lever_unlock, 0..=50, "opens at", " trophies");
    slide(ui, &mut arms.lever_magazine, 1..=20, "holds", "");
    slide(
        ui,
        &mut arms.lever_reload_seconds,
        0.2..=15.0,
        "reload",
        " s",
    );
    slide(
        ui,
        &mut arms.lever_interval,
        0.05..=2.0,
        "between shots",
        " s",
    );
    slide(ui, &mut arms.lever_power, 0.1..=10.0, "power", "× round");
    ui.label("heavy semi-auto: five in a box, twice a round, louder");
    slide(ui, &mut arms.heavy_unlock, 0..=50, "opens at", " trophies");
    slide(ui, &mut arms.heavy_magazine, 1..=30, "holds", "");
    slide(
        ui,
        &mut arms.heavy_reload_seconds,
        0.2..=15.0,
        "reload",
        " s",
    );
    slide(
        ui,
        &mut arms.heavy_interval,
        0.05..=2.0,
        "between shots",
        " s",
    );
    slide(ui, &mut arms.heavy_power, 0.1..=10.0, "power", "× round");
    slide(
        ui,
        &mut arms.heavy_report,
        0.0..=5.0,
        "heard",
        "× the gunfire radius",
    );
    ui.label(".600 Nitro double: two barrels, six times a round, an enormous report");
    slide(ui, &mut arms.nitro_unlock, 0..=50, "opens at", " trophies");
    slide(ui, &mut arms.nitro_magazine, 1..=10, "holds", "");
    slide(
        ui,
        &mut arms.nitro_reload_seconds,
        0.2..=20.0,
        "reload",
        " s",
    );
    slide(
        ui,
        &mut arms.nitro_interval,
        0.05..=2.0,
        "between shots",
        " s",
    );
    slide(ui, &mut arms.nitro_power, 0.1..=20.0, "power", "× round");
    slide(
        ui,
        &mut arms.nitro_report,
        0.0..=5.0,
        "heard",
        "× the gunfire radius",
    );
    ui.label("crossbow: silent like the bow; one bolt spanned at a time, and no end to them");
    slide(
        ui,
        &mut arms.crossbow_unlock,
        0..=50,
        "opens at",
        " trophies",
    );
    slide(
        ui,
        &mut arms.crossbow_reload_seconds,
        0.1..=10.0,
        "spanned again in",
        " s",
    );
    slide(
        ui,
        &mut arms.crossbow_power,
        0.05..=5.0,
        "a bolt does",
        "× round",
    );
    slide(ui, &mut arms.crossbow_range, 10.0..=300.0, "range", " m");
    slide(ui, &mut arms.bolt_speed, 20.0..=250.0, "bolt speed", " m/s");
    slide(ui, &mut arms.bolt_zero, 0.0..=100.0, "sighted at", " m");
    ui.label("shotgun: a cone of weak pellets, each falling off to a short range");
    slide(
        ui,
        &mut arms.shotgun_unlock,
        0..=50,
        "opens at",
        " trophies",
    );
    slide(ui, &mut arms.shotgun_magazine, 1..=12, "holds", " shells");
    slide(
        ui,
        &mut arms.shotgun_reload_seconds,
        0.2..=15.0,
        "reload",
        " s",
    );
    slide(
        ui,
        &mut arms.shotgun_interval,
        0.05..=3.0,
        "pumped in",
        " s",
    );
    slide(ui, &mut arms.shotgun_pellets, 1..=30, "pellets a shot", "");
    slide(
        ui,
        &mut arms.pellet_power,
        0.01..=3.0,
        "a pellet does",
        "× round",
    );
    slide(
        ui,
        &mut arms.shotgun_spread_degrees,
        0.0..=15.0,
        "spread, half-angle",
        "°",
    );
    slide(ui, &mut arms.shotgun_range, 5.0..=200.0, "range", " m");
    slide(
        ui,
        &mut arms.shotgun_falloff,
        0.0..=1.0,
        "power lost by full range",
        "",
    );
    slide(
        ui,
        &mut arms.shotgun_speed,
        50.0..=1000.0,
        "pellet speed",
        " m/s",
    );
    slide(ui, &mut arms.shotgun_zero, 0.0..=100.0, "sighted at", " m");
    slide(
        ui,
        &mut arms.shotgun_report,
        0.0..=5.0,
        "heard",
        "× the gunfire radius",
    );
    slide(
        ui,
        &mut arms.pellet_puff_share,
        0.0..=1.0,
        "a pellet's puff",
        "× a round's",
    );
    ui.label("MP5: a burst of five a pull, fifty to a magazine");
    slide(ui, &mut arms.mp5_unlock, 0..=50, "opens at", " trophies");
    slide(ui, &mut arms.mp5_magazine, 1..=200, "holds", "");
    slide(ui, &mut arms.mp5_burst, 1..=10, "a burst is", " rounds");
    slide(
        ui,
        &mut arms.mp5_burst_gap,
        0.02..=0.3,
        "between rounds",
        " s",
    );
    slide(
        ui,
        &mut arms.mp5_interval,
        0.1..=2.0,
        "between bursts",
        " s",
    );
    slide(ui, &mut arms.mp5_reload_seconds, 0.2..=15.0, "reload", " s");
    slide(
        ui,
        &mut arms.mp5_power,
        0.05..=3.0,
        "a round does",
        "× round",
    );
    slide(ui, &mut arms.mp5_range, 20.0..=600.0, "range", " m");
    slide(
        ui,
        &mut arms.mp5_speed,
        100.0..=900.0,
        "muzzle speed",
        " m/s",
    );
    slide(ui, &mut arms.mp5_zero, 0.0..=200.0, "sighted at", " m");
    slide(
        ui,
        &mut arms.mp5_climb_degrees,
        0.0..=1.0,
        "climbs a round",
        " deg",
    );
    slide(
        ui,
        &mut arms.mp5_report,
        0.0..=5.0,
        "heard",
        "× the gunfire radius",
    );
    ui.label("tranquiliser upgrades: the trophy hunt's one gun, improved — never a second gun");
    slide(
        ui,
        &mut arms.long_dart_unlock,
        0..=50,
        "long-range darts at",
        " trophies",
    );
    slide(
        ui,
        &mut arms.long_dart_speed,
        20.0..=500.0,
        "long-range dart speed",
        " m/s",
    );
    slide(
        ui,
        &mut arms.long_dart_range,
        10.0..=600.0,
        "long-range dart range",
        " m",
    );
    slide(
        ui,
        &mut arms.long_dart_zero,
        0.0..=150.0,
        "long-range dart sighted at",
        " m",
    );
    slide(
        ui,
        &mut arms.fast_dart_unlock,
        0..=50,
        "fast darts at",
        " trophies",
    );
    slide(
        ui,
        &mut arms.fast_dart_onset_seconds,
        0.1..=15.0,
        "fast darts take effect after",
        " s",
    );
    for (weapon, distance) in [
        (Weapon::Crossbow, 50.0),
        (Weapon::Crossbow, 80.0),
        (Weapon::Shotgun, 30.0),
    ] {
        let gun = arms.gun(weapon);
        ui.label(format!(
            "  {} at {distance:.0} m: hold {:.2} m high, {:.2} s in flight",
            weapon.name(),
            crate::weapons::holdover(gun, arms.gravity, distance),
            distance / gun.speed.max(1.0),
        ));
    }
}

/// Logarithmic variant, for values spanning orders of magnitude: noise
/// frequencies, illuminance, light intensity.
fn slide_log<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    label: &str,
) -> bool {
    ui.add(
        egui::Slider::new(value, range)
            .text(label)
            .logarithmic(true),
    )
    .drag_stopped()
}

/// A seed from the clock, so "random seed" does not need an RNG dependency.
fn fresh_seed() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() ^ d.as_secs() as u32)
        .unwrap_or(0x5EED)
}
