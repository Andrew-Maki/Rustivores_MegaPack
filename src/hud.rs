//! Developer HUD.
//!
//! Temporary, and deliberately includes the selected render adapter: on this
//! machine the renderer can silently fall back from the discrete GPU to the
//! integrated one (on battery, or when the window lives on a DisplayLink
//! display), and without this readout that looks like an engine regression.

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;

use crate::perception::HunterSignals;
use crate::player::climb::ClimbState;
use crate::player::{Climb, ClimbParams, Player, PlayerParams, PlayerVitals};
use crate::session::{Extraction, Session};
use crate::weapons::{Armoury, Hunt, WeaponParams};
use crate::world::heightfield::{Heightfield, TerrainParams};
use crate::world::terrain::surface_name;
use crate::world::wind::{Wind, WindParams, compass_name};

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
    // A crosshair. Readability, not decoration: with no gun model on screen,
    // nothing else says where a shot will go.
    commands.spawn((
        Text::new("+"),
        TextFont {
            font_size: FontSize::Px(22.0),
            ..default()
        },
        TextColor(Color::srgba(1.0, 1.0, 1.0, 0.85)),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(50.0),
            top: Val::Percent(50.0),
            // Half the glyph, so the centre of the plus is the centre of the
            // screen rather than its top-left corner.
            margin: UiRect {
                left: Val::Px(-6.0),
                top: Val::Px(-13.0),
                ..default()
            },
            ..default()
        },
        // Moved off centre by the aim's sway, so it marks the shot.
        crate::aim::Crosshair,
    ));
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

/// What the weapon line reads: the hunt's gun, its state, what the trophies
/// have opened, and the gear in hand.
type WeaponLine<'w> = (
    Res<'w, Hunt>,
    Res<'w, Armoury>,
    Res<'w, WeaponParams>,
    Res<'w, crate::progression::Unlocked>,
    Res<'w, crate::gear::GearParams>,
    Res<'w, crate::thermal::Thermal>,
);

#[allow(clippy::too_many_arguments)]
fn update_hud(
    diagnostics: Res<DiagnosticsStore>,
    adapter: Res<RenderAdapterInfo>,
    field: Res<Heightfield>,
    terrain: Res<TerrainParams>,
    params: Res<PlayerParams>,
    vitals: Res<PlayerVitals>,
    wind: Res<Wind>,
    wind_params: Res<WindParams>,
    signals: Res<HunterSignals>,
    climb: Res<Climb>,
    climb_params: Res<ClimbParams>,
    weapons: WeaponLine,
    session: Res<Session>,
    player: Option<Single<(&Transform, &Player)>>,
    hud: Single<&mut Text, With<HudText>>,
) {
    let (hunt, armoury, weapon_params, unlocked, gear, thermal) = weapons;
    let fps = diagnostics
        .get(&FrameTimeDiagnosticsPlugin::FPS)
        .and_then(|d| d.smoothed())
        .unwrap_or(0.0);

    let mut out = format!(
        "{:>5.1} fps   |   {} ({:?}, {:?})\n",
        fps, adapter.name, adapter.device_type, adapter.backend
    );

    let swimming = player.as_ref().is_some_and(|it| it.1.swimming);
    if let Some(player) = player {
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

        // Direction *and* speed, because speed is what tells the player how
        // exposed they are right now and it changes as they walk — a direction
        // alone would be a fact learned once and then ignored. The scent range
        // is the same number in the units that matter: metres of island across
        // which standing here announces you.
        // Read from the shared signal rather than recomputed here. A readout
        // that disagrees with the simulation is worse than no readout, and the
        // only way to guarantee it cannot is to display the same number the
        // animals are using. It can lag by a frame depending on system order,
        // which does not matter for a readout and would for a detection.
        let speed = signals.wind_speed;
        // "deg" rather than a degree sign: Bevy's default font has no glyph for
        // `°` and draws a replacement box, which a screenshot caught. egui's
        // font does have it, so the dev panel spells it properly.
        out.push_str(&format!(
            "wind {:>5.1} m/s from {:<3} ({:>3.0} deg)   {:<9}   scent {:>4.0} m\n",
            speed,
            compass_name(wind.from_bearing),
            wind.from_bearing,
            wind_params.zone(speed).name(),
            signals.scent_range,
        ));

        // The other half of the player's exposure, and the half that answers
        // to what they are doing rather than to where they are: how far the
        // noise of moving carries. `SILENT` rather than `0 m` because zero is
        // a meaningfully different state — nothing to hear at all, not a small
        // radius — and the player needs to recognise it at a glance.
        // The gait is named because `hurry` is a *toggle*: the player tapped
        // Shift at some point and may well have forgotten. A mode with no
        // readout is a bug report waiting to happen — "it says I'm silent but
        // everything runs away" — so the pace they are in is on screen beside
        // what it costs them.
        out.push_str(&format!(
            "noise {:>8}   {:<7} {:>4.1} m/s\n",
            if signals.noise_radius > 0.0 {
                format!("{:.0} m", signals.noise_radius)
            } else {
                "SILENT".to_string()
            },
            player.gait.name(),
            signals.speed,
        ));
    }

    // Only shown once something has hurt you, so the readout stays quiet in
    // normal play but is unmissable while you are standing in lava.
    if vitals.health < params.max_health {
        // Nothing heals, so a health line that has appeared is a health line
        // that is staying — and the player needs to know what is one more bite
        // away. The warning on the end is the only feedback that a bite landed
        // at all, since there is no animation for it yet.
        out.push_str(&format!(
            "health {:>3.0}%{}\n",
            vitals.health / params.max_health * 100.0,
            if vitals.burning_for > 0.0 {
                "   *** BURNING ***"
            } else if vitals.last_bite_for < 2.0 {
                "   *** MAULED ***"
            } else {
                ""
            },
        ));
    }

    // Up a tree, and above all whether it is being shaken. The sway is the
    // telegraph in the world; this is the same warning where the player is
    // already looking, because the fall is the worst thing that can happen
    // short of a bite.
    let climb_line = match climb.state {
        ClimbState::Ground if climb.stunned_for > 0.0 => {
            Some("*** SHAKEN OUT — STUNNED ***".to_string())
        }
        ClimbState::Ground => None,
        ClimbState::Climbing { t, .. } => Some(format!("climbing {:>3.0}%", t * 100.0)),
        ClimbState::Descending { t, .. } => Some(format!("climbing down {:>3.0}%", t * 100.0)),
        ClimbState::Perched { .. } if climb.shaken_for > 0.0 => Some(format!(
            "UP A TREE   *** THE TREE IS SHAKING {:>3.0}% ***",
            climb.shaken_for / climb_params.shake_seconds.max(0.1) * 100.0,
        )),
        ClimbState::Perched { .. } => {
            Some("UP A TREE — out of reach.  E to climb down".to_string())
        }
    };
    if let Some(line) = climb_line {
        out.push_str(&line);
        out.push('\n');
    }

    // The weapon, which the hunt type chose, and whether it is ready. A
    // trophy hunter needs to know the dart is back in before they show
    // themselves; a survival hunter needs to know they are about to run dry.
    let weapon = hunt.weapon();
    let gun = unlocked.gun(&weapon_params, weapon);
    let ready = if weapon.flies_visibly() {
        // One on the string at a time and no end to them: what matters is
        // only whether the next is on yet.
        let (them, readying, ready) = if weapon == crate::weapons::Weapon::Crossbow {
            ("bolts", "spanning", "spanned")
        } else {
            ("arrows", "nocking", "nocked")
        };
        format!(
            "{them} unlimited, {}",
            if armoury.reloading_for > 0.0 {
                readying
            } else {
                ready
            }
        )
    } else if armoury.reloading_for > 0.0 {
        format!("RELOADING {:.1} s", armoury.reload_left())
    } else {
        format!(
            "{} / {} {}",
            armoury.rounds,
            gun.magazine,
            if weapon.is_lethal() {
                "rounds"
            } else {
                "darts"
            },
        )
    };
    out.push_str(&format!(
        "{}   {:<16} {ready}   kills {}   captures {}\n",
        hunt.name(),
        unlocked.label(&weapon_params, weapon),
        armoury.kills,
        armoury.captures,
    ));
    if let Some((text, age)) = &armoury.last_result
        && *age < 3.0
    {
        out.push_str(text);
        out.push('\n');
    }
    // The kit every hunter carries: the scent mask's sprays and its clock.
    out.push_str(&crate::gear::hud_line(&gear, &session));
    out.push('\n');
    if thermal.on {
        out.push_str("*** THERMAL - T to switch back ***\n");
    }
    // What a capture just opened, for long enough to read — the hunter's
    // from the next hunt (Andrew, 2026-12-15: "upgrades appear next hunt").
    if !session.unlocked.is_empty() && session.elapsed - session.unlocked_at < 10.0 {
        out.push_str(&format!(
            "*** UNLOCKED, from your next hunt: {} ***\n",
            session.unlocked.join(", ")
        ));
    }

    // The hunt itself: what is on the island that matters to this hunt, how
    // the pickup is going, and the last thing the island said. The quarry
    // stays on screen because the reassignment messages only make sense
    // beside it. See `session::island_lines` for what each hunt shows.
    for line in crate::session::island_lines(&session, hunt.kind, hunt.open()) {
        out.push_str(&line);
        out.push('\n');
    }
    match session.extraction {
        Extraction::Idle => {}
        Extraction::Called { left } => {
            out.push_str(&format!("PICKUP INBOUND — survive {left:.0} s\n"))
        }
        Extraction::Waiting => out.push_str("THE SHIP IS OVERHEAD — get into the beam\n"),
        Extraction::Beaming { .. } => out.push_str("in the beam\n"),
    }
    if swimming {
        out.push_str("SWIMMING — slow, and no shooting\n");
    }
    if let Some((text, age)) = &session.message
        && *age < 6.0
    {
        out.push_str(text);
        out.push('\n');
    }

    out.push_str(
        "WASD move   Shift: tap hurry / hold run   Ctrl crouch   Space jump   E climb   \
         LMB fire   RMB sights   B binoculars   G scent mask   R reload   M map   F2 radar   \
         Tab switch hunt   F1 dev panel   Esc release mouse",
    );

    hud.into_inner().0 = glyph_safe(&out);
}

/// Swap out characters Bevy's default font cannot draw.
///
/// It has no em-dash, middle dot or degree sign, and draws a replacement box
/// for each — which a screenshot of the hunt-over screen caught, after the
/// degree sign had already been caught once by hand. Applied where text meets
/// the screen rather than at every place a message is written, so a new
/// message cannot reintroduce it.
pub fn glyph_safe(text: &str) -> String {
    text.replace('—', "-")
        .replace('·', "|")
        .replace('°', " deg")
        .replace('×', "x")
}
