//! Rustivores MegaPack — entry point.
//!
//! Milestone M1: a procedurally generated island you can walk around, with a
//! live tuning panel on `F1`.

mod aim;
mod arrows;
mod audio;
mod creatures;
mod devpanel;
mod devtools;
mod gear;
mod gun_shots;
mod hub;
mod hud;
mod hunters;
mod impact;
mod map;
mod perception;
mod perks;
mod photos;
mod player;
mod profile;
mod progression;
mod recovery;
mod session;
mod settings;
mod sights;
mod sights_shots;
mod thermal;
mod tracking;
mod util;
mod viewmodel;
mod weapons;
mod world;

use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::settings::{PowerPreference, RenderCreation, WgpuSettings};
use bevy::window::{PresentMode, WindowResolution};

fn main() -> AppExit {
    // `--music-wav`: the lodge's score written to a file to be listened to,
    // with no window and no game.
    if devtools::has_flag("--music-wav") {
        return audio::score::export();
    }

    // A frame-rate measurement has to be taken at the resolution the target is
    // stated in, with the frame rate uncapped — behind vsync every result is
    // just the refresh rate, which says nothing about headroom.
    let benchmark = devtools::is_benchmark();
    let resolution = if benchmark {
        // `scale_factor_override` is the point: this display reports a 1.5×
        // scale factor, so asking for 1920×1080 logical pixels produced a
        // 2880×1620 surface — 2.25× the pixels the floor spec is written in,
        // which made the first measurement meaningless.
        let mut resolution: WindowResolution = (1920u32, 1080u32).into();
        resolution.set_scale_factor_override(Some(1.0));
        resolution
    } else {
        (1600u32, 900u32).into()
    };

    let window = Window {
        title: "Rustivores MegaPack".into(),
        resolution,
        // `Immediate` rather than `AutoNoVsync`, which silently falls back to
        // `Fifo` when the surface does not support tearing. The benchmark
        // prints the mode it ended up with.
        present_mode: if benchmark {
            PresentMode::Immediate
        } else {
            PresentMode::default()
        },
        // Unattended runs stay out of the way: no keyboard focus, and (see
        // `PlayerPlugin`) no cursor grab either, so a screenshot or a self-test
        // does not interrupt whatever is on screen.
        focused: !devtools::is_automated(),
        ..default()
    };

    App::new()
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(window),
                    ..default()
                })
                .set(RenderPlugin {
                    render_creation: RenderCreation::Automatic(Box::new(WgpuSettings {
                        // `--igpu` measures the performance floor on the Intel
                        // integrated GPU. Only a preference: wgpu may still
                        // hand back the discrete adapter, which is why the
                        // benchmark reports the adapter it actually got.
                        power_preference: if devtools::wants_integrated_gpu() {
                            PowerPreference::LowPower
                        } else {
                            PowerPreference::HighPerformance
                        },
                        ..default()
                    })),
                    ..default()
                }),
        )
        .add_plugins((
            settings::SettingsPlugin,
            world::WorldPlugin,
            player::PlayerPlugin,
            creatures::CreaturesPlugin,
            perception::PerceptionPlugin,
            weapons::WeaponsPlugin,
            impact::ImpactPlugin,
            viewmodel::ViewmodelPlugin,
            tracking::TrackingPlugin,
            session::SessionPlugin,
            audio::GameAudioPlugin,
            hud::HudPlugin,
            map::MapPlugin,
            devtools::DevToolsPlugin,
            devpanel::DevPanelPlugin,
        ))
        // M5: the trophies kept between sessions, and the screen before
        // landing that shows them — and the photographs of each one taken.
        .add_plugins((profile::ProfilePlugin, hub::HubPlugin, photos::PhotosPlugin))
        // Perks by trophy count, and the aim sway one of them steadies.
        // After the profile, whose path `--perks-shot` may set.
        .add_plugins((perks::PerksPlugin, aim::AimPlugin))
        // The right mouse button's sights: the zoom, the gun at the eye and
        // the scope's view. And the kit every hunter carries: binoculars
        // with a rangefinder, and the scent mask; and the thermal scope perk.
        .add_plugins((
            sights::SightsPlugin,
            gear::GearPlugin,
            thermal::ThermalPlugin,
        ))
        // M6's recovery: the ship sent to a darted specimen, and the stand
        // while it comes.
        .add_plugins(recovery::RecoveryPlugin)
        // Ambient life in the air: pterosaurs over the dinosaur islands,
        // ravens and eagles over the glacier (2026-12-17).
        .add_plugins(creatures::flyers::FlyersPlugin)
        // Returned, so a self-test that writes a failing AppExit fails the
        // process too, and a script can tell.
        .run()
}
