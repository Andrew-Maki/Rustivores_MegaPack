//! Rustivores MegaPack — entry point.
//!
//! Milestone M1: a procedurally generated island you can walk around, with a
//! live tuning panel on `F1`.

mod devpanel;
mod devtools;
mod hud;
mod player;
mod util;
mod world;

use bevy::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Rustivores MegaPack".into(),
                resolution: (1600u32, 900u32).into(),
                ..default()
            }),
            ..default()
        }))
        .add_plugins((
            world::WorldPlugin,
            player::PlayerPlugin,
            hud::HudPlugin,
            devtools::DevToolsPlugin,
            devpanel::DevPanelPlugin,
        ))
        .run();
}
