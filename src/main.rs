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
                // Unattended runs stay out of the way: no keyboard focus, and
                // (see `PlayerPlugin`) no cursor grab either, so a screenshot
                // or a self-test does not interrupt whatever is on screen.
                focused: !devtools::is_automated(),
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
