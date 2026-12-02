//! Developer HUD.
//!
//! Temporary, and deliberately includes the selected render adapter: on this
//! machine the renderer can silently fall back from the discrete GPU to the
//! integrated one (on battery, or when the window lives on a DisplayLink
//! display), and without this readout that looks like an engine regression.

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;

use crate::player::Player;
use crate::world::heightfield::{Heightfield, TerrainParams};
use crate::world::terrain::surface_name;

#[derive(Component)]
struct HudText;

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FrameTimeDiagnosticsPlugin::default())
            .add_systems(Startup, spawn_hud)
            .add_systems(Update, update_hud);
    }
}

fn spawn_hud(mut commands: Commands) {
    commands.spawn((
        Text::new("initialising..."),
        TextFont {
            font_size: FontSize::Px(13.0),
            ..default()
        },
        TextColor(Color::srgb(0.95, 0.97, 1.0)),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(10.0),
            left: Val::Px(12.0),
            ..default()
        },
        HudText,
    ));
}

fn update_hud(
    diagnostics: Res<DiagnosticsStore>,
    adapter: Res<RenderAdapterInfo>,
    field: Option<Res<Heightfield>>,
    terrain: Res<TerrainParams>,
    player: Option<Single<(&Transform, &Player)>>,
    hud: Single<&mut Text, With<HudText>>,
) {
    let fps = diagnostics
        .get(&FrameTimeDiagnosticsPlugin::FPS)
        .and_then(|d| d.smoothed())
        .unwrap_or(0.0);

    let mut out = format!(
        "{:>5.1} fps   |   {} ({:?}, {:?})\n",
        fps, adapter.name, adapter.device_type, adapter.backend
    );

    if let (Some(field), Some(player)) = (field, player) {
        let (transform, player) = *player;
        let p = transform.translation;
        let ground = field.height_at(p.x, p.z);
        let surface = field.surface_at_world(p.x, p.z, &terrain);

        out.push_str(&format!(
            "pos {:>7.0} {:>7.0}   altitude {:>6.1} m   ground {:>6.1} m   {}{}\n",
            p.x,
            p.z,
            p.y,
            ground,
            surface_name(surface),
            if player.grounded { "" } else { "   [airborne]" },
        ));
    }

    out.push_str("WASD move   Shift sprint   Ctrl crouch   Space jump   Esc release mouse");

    hud.into_inner().0 = out;
}
