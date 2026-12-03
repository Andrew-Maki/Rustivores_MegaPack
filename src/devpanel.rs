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
use crate::player::{self, PlayerParams, PlayerVitals, UiFocus};
use crate::settings::{Quality, SettingsIo};
use crate::world::foliage::FoliageParams;
use crate::world::grass::{GrassParams, GrassPatch};
use crate::world::heightfield::{LakeParams, TerrainParams, VolcanoParams, WORLD_SIZE};
use crate::world::sky::SkyParams;
use crate::world::terrain::{DropZone, TerrainRenderParams};
use bevy::ecs::system::SystemParam;

use crate::creatures::{CreatureParams, Herd};

/// The creature section's resources, bundled because panel_ui is at Bevy's
/// sixteen-parameter ceiling and a SystemParam struct counts as one.
#[derive(SystemParam)]
struct CreaturePanel<'w> {
    params: ResMut<'w, CreatureParams>,
    herd: Res<'w, Herd>,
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
    mut rebuild: ResMut<WorldRebuild>,
    mut terrain: ResMut<TerrainParams>,
    mut foliage: ResMut<FoliageParams>,
    mut grass: ResMut<GrassParams>,
    patch: Res<GrassPatch>,
    mut creatures: CreaturePanel,
    mut lava: ResMut<LavaParams>,
    mut sky: ResMut<SkyParams>,
    mut movement: ResMut<PlayerParams>,
    mut vitals: ResMut<PlayerVitals>,
    mut render: ResMut<TerrainRenderParams>,
    mut io: ResMut<SettingsIo>,
    drop_zone: Res<DropZone>,
) -> Result {
    let ctx = contexts.ctx_mut()?.clone();

    egui::Window::new("Dev panel  ·  F1")
        .default_pos([16.0, 96.0])
        .default_width(380.0)
        .vscroll(true)
        .show(&ctx, |ui| {
            // Anything the island on screen was not built from needs a rebuild
            // before it means anything.
            let stale =
                rebuild.built_from.as_ref() != Some(&BuiltFrom::capture(&terrain, &foliage, &lava));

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
                    rebuild.requested = true;
                }
                ui.checkbox(&mut panel.auto_rebuild, "auto");
                if ui.button("random seed").clicked() {
                    terrain.seed = fresh_seed();
                    rebuild.requested = true;
                }
            });

            let stats = rebuild.stats;
            ui.label(format!(
                "last build {:.2?}  ·  {} chunks  ·  {} trees  ·  {} ferns  ·  {} boulders  ·  \
                 landmark: {}",
                rebuild.last_build,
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
                            let seed = terrain.seed;
                            *terrain = TerrainParams {
                                seed,
                                ..TerrainParams::default()
                            };
                        }
                    });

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
            // camera, so every slider here takes effect without a rebuild.
            egui::CollapsingHeader::new("Near-field grass  (live)").show(ui, |ui| {
                ui.checkbox(&mut grass.enabled, "grass");
                slide(ui, &mut grass.spacing, 0.5..=6.0, "spacing", " m");
                slide(ui, &mut grass.density, 0.0..=1.0, "density", "");
                slide(
                    ui,
                    &mut grass.draw_distance,
                    5.0..=120.0,
                    "draw distance",
                    " m",
                );
                slide(ui, &mut grass.height, 0.05..=1.2, "tuft height", " m");
                slide(ui, &mut grass.max_steepness, 0.0..=1.0, "max steepness", "");

                // The live count is the thing worth watching: it grows with the
                // square of the draw distance and is the entire cost of the
                // layer.
                ui.label(format!(
                    "{} tufts live around the camera",
                    patch.live_count()
                ));

                if ui.button("reset section").clicked() {
                    *grass = GrassParams::default();
                }
            });

            // Creatures respawn themselves whenever any of this changes, since
            // the dimensions are baked into the meshes — so no island rebuild
            // is needed, but the herd does jump back to fresh positions.
            egui::CollapsingHeader::new("Creatures  (live, respawns the herd)").show(ui, |ui| {
                ui.checkbox(&mut creatures.params.enabled, "creatures");
                slide(ui, &mut creatures.params.count, 0..=60, "count", "");

                ui.label("body — lengths are gameplay: hits-to-down comes from total length");
                slide(
                    ui,
                    &mut creatures.params.body_length,
                    0.5..=8.0,
                    "torso",
                    " m",
                );
                slide(
                    ui,
                    &mut creatures.params.body_radius,
                    0.1..=2.0,
                    "torso radius",
                    " m",
                );
                slide(
                    ui,
                    &mut creatures.params.neck_length,
                    0.2..=5.0,
                    "neck",
                    " m",
                );
                slide(
                    ui,
                    &mut creatures.params.head_length,
                    0.2..=3.0,
                    "head",
                    " m",
                );
                slide(
                    ui,
                    &mut creatures.params.tail_length,
                    0.5..=12.0,
                    "tail",
                    " m",
                );
                slide(
                    ui,
                    &mut creatures.params.leg_length,
                    0.3..=6.0,
                    "hip height",
                    " m",
                );

                ui.label("gait");
                slide(
                    ui,
                    &mut creatures.params.walk_speed,
                    0.0..=12.0,
                    "walk speed",
                    " m/s",
                );
                slide(
                    ui,
                    &mut creatures.params.stride_rate,
                    0.1..=4.0,
                    "strides",
                    "/s",
                );
                slide(
                    ui,
                    &mut creatures.params.stride_swing,
                    0.0..=1.2,
                    "leg swing",
                    " rad",
                );
                slide(
                    ui,
                    &mut creatures.params.tail_sway,
                    0.0..=1.0,
                    "tail sway",
                    " rad",
                );
                slide(
                    ui,
                    &mut creatures.params.head_bob,
                    0.0..=0.5,
                    "head bob",
                    " rad",
                );

                // Total length is what the lethal hit scale reads, so show it
                // rather than making anyone add up five sliders.
                let total = creatures.params.tail_length
                    + creatures.params.body_length
                    + creatures.params.neck_length
                    + creatures.params.head_length;
                ui.label(format!(
                    "{} alive  —  {:.1} m nose to tail, {} entities",
                    creatures.herd.live_count(),
                    total,
                    creatures.herd.live_count() * 14,
                ));

                if ui.button("reset section").clicked() {
                    *creatures.params = CreatureParams::default();
                }
            });

            egui::CollapsingHeader::new("Sky and light  (live)").show(ui, |ui| {
                slide(ui, &mut sky.sun_elevation, 0.0..=90.0, "sun elevation", "°");
                slide(ui, &mut sky.sun_bearing, 0.0..=360.0, "sun bearing", "°");
                slide_log(
                    ui,
                    &mut sky.sun_illuminance,
                    100.0..=130_000.0,
                    "sun illuminance",
                );
                slide_log(ui, &mut sky.ambient_brightness, 10.0..=30_000.0, "ambient");

                ui.add_space(4.0);
                ui.checkbox(&mut sky.shadows_enabled, "shadows");
                slide(
                    ui,
                    &mut sky.shadow_distance,
                    100.0..=2000.0,
                    "shadow distance",
                    " m",
                );
                slide(ui, &mut sky.shadow_cascades, 1..=4, "shadow cascades", "");

                ui.add_space(4.0);
                slide(ui, &mut sky.fog_start, 0.0..=3000.0, "fog start", " m");
                slide(ui, &mut sky.fog_end, 100.0..=6000.0, "fog end", " m");

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.color_edit_button_rgb(&mut sky.sky_color);
                    ui.label("sky");
                    ui.color_edit_button_rgb(&mut sky.fog_color);
                    ui.label("fog");
                    ui.color_edit_button_rgb(&mut sky.ambient_color);
                    ui.label("ambient");
                });

                if ui.button("reset section").clicked() {
                    *sky = SkyParams::default();
                }
            });

            egui::CollapsingHeader::new("Terrain rendering  (live)").show(ui, |ui| {
                ui.label(
                    "distance at which each terrain LOD takes over; closer is cheaper \
                          but shows seams",
                );
                let [near, mid, far] = &mut render.lod_distances;
                slide(ui, near, 60.0..=600.0, "LOD 1 from", " m");
                slide(ui, mid, 100.0..=1200.0, "LOD 2 from", " m");
                slide(ui, far, 200.0..=2500.0, "LOD 3 from", " m");

                if ui.button("reset section").clicked() {
                    *render = TerrainRenderParams::default();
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
                    movement.max_health / lava.damage_per_second.max(0.001),
                    movement.max_health,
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
                slide(ui, &mut movement.walk_speed, 1.0..=20.0, "walk", " m/s");
                slide(ui, &mut movement.sprint_speed, 1.0..=30.0, "sprint", " m/s");
                slide(ui, &mut movement.crouch_speed, 0.3..=10.0, "crouch", " m/s");
                slide(ui, &mut movement.jump_speed, 1.0..=16.0, "jump", " m/s");
                slide(ui, &mut movement.gravity, 1.0..=40.0, "gravity", " m/s²");
                slide(
                    ui,
                    &mut movement.stand_eye_height,
                    0.5..=3.0,
                    "eye height",
                    " m",
                );
                slide(
                    ui,
                    &mut movement.crouch_eye_height,
                    0.3..=2.0,
                    "crouch eye",
                    " m",
                );
                slide_log(
                    ui,
                    &mut movement.look_sensitivity,
                    0.0002..=0.02,
                    "look sensitivity",
                );

                ui.add_space(4.0);
                slide(ui, &mut movement.max_health, 10.0..=500.0, "max health", "");
                ui.horizontal(|ui| {
                    ui.label(format!("health now {:.0}", vitals.health));
                    if ui.button("heal").clicked() {
                        vitals.health = movement.max_health;
                        vitals.burning_for = 0.0;
                    }
                });

                if ui.button("reset section").clicked() {
                    *movement = PlayerParams::default();
                }
            });

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("to drop zone").clicked() {
                    rebuild.reposition_player = true;
                }
                if ui.button("screenshot").clicked() {
                    devtools::capture_timestamped(&mut commands);
                }
                ui.checkbox(&mut panel.show_inspector, "world inspector");
            });
            ui.label(format!(
                "drop zone {:.0}, {:.0}, {:.0}   ·   F8 flight   F12 screenshot",
                drop_zone.0.x, drop_zone.0.y, drop_zone.0.z
            ));
            ui.label(
                "the panel holds the cursor: WASD still moves, right-drag to look, \
                 F1 or Esc hands the mouse back",
            );

            if released
                && panel.auto_rebuild
                && rebuild.built_from.as_ref()
                    != Some(&BuiltFrom::capture(&terrain, &foliage, &lava))
            {
                rebuild.requested = true;
            }
        });

    Ok(())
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
