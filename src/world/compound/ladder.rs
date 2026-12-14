//! The ladder up the blockhouse, and the line on screen that says what `E`
//! will do.
//!
//! DESIGN.md, Andrew 2026-12-11: "a roof reached by ladder (`E`, the same as
//! a tree; a raptor cannot climb a ladder)". So it is the tree's key and the
//! tree's shape of rule — climbing takes time and is the exposed part, and
//! `E` again on the way turns you round — but what is at the top is
//! different: not a perch the climb holds you on, but a roof you walk about
//! on with the ordinary controller, standing on the floor
//! [`Compounds::floor_under`] gives it. Whether anything can get at you up
//! there is the bite's business, not the ladder's.

use bevy::prelude::*;

use super::{CompoundParams, Compounds};
use crate::player::{Climb, Player, PlayerParams, UiFocus};

/// Where the hunter is with respect to a ladder.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LadderState {
    #[default]
    Off,
    /// On the ladder of compound `site`; `t` runs 0 at the foot to 1 at the
    /// roof, and `up` is which way they are going.
    On { site: usize, t: f32, up: bool },
}

/// Where a climb just ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landing {
    Roof(usize),
    Foot(usize),
}

/// The hunter's ladder, if they are on one.
#[derive(Resource, Default)]
pub struct LadderClimb {
    pub state: LadderState,
    /// How many times a climb has reached a roof, for the self-test.
    pub reached_roof: u32,
}

impl LadderClimb {
    /// The controller stands down while this has the hunter.
    pub fn holds_the_player(&self) -> bool {
        self.state != LadderState::Off
    }

    /// One frame of climbing, as a pure state change. `pressed` is `E` this
    /// frame; `foot` and `top` are the ladder within reach of where the
    /// hunter stands, if any. Returns where a climb finished, if one did.
    pub fn advance(
        &mut self,
        pressed: bool,
        foot: Option<usize>,
        top: Option<usize>,
        dt: f32,
        seconds: f32,
    ) -> Option<Landing> {
        let rate = dt / seconds.max(0.05);
        match self.state {
            LadderState::Off => {
                if pressed {
                    if let Some(site) = foot {
                        self.state = LadderState::On {
                            site,
                            t: 0.0,
                            up: true,
                        };
                    } else if let Some(site) = top {
                        self.state = LadderState::On {
                            site,
                            t: 1.0,
                            up: false,
                        };
                    }
                }
                None
            }
            LadderState::On { site, t, up } => {
                let up = if pressed { !up } else { up };
                let t = if up { t + rate } else { t - rate };
                if t >= 1.0 {
                    self.state = LadderState::Off;
                    self.reached_roof += 1;
                    Some(Landing::Roof(site))
                } else if t <= 0.0 {
                    self.state = LadderState::Off;
                    Some(Landing::Foot(site))
                } else {
                    self.state = LadderState::On { site, t, up };
                    None
                }
            }
        }
    }
}

/// `E` at the foot of a ladder or at its head on the roof climbs it, and the
/// climb puts the hunter where it says.
#[expect(
    clippy::too_many_arguments,
    reason = "a climb reads the key, the clock, the UI's claim on the keyboard, \
              its own numbers and the player's, the ladders, and whether a \
              tree already has the hunter"
)]
pub fn climb_ladders(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    focus: Res<UiFocus>,
    params: Res<CompoundParams>,
    player_params: Res<PlayerParams>,
    compounds: Res<Compounds>,
    climb: Res<Climb>,
    mut ladder: ResMut<LadderClimb>,
    player: Option<Single<(&mut Player, &mut Transform)>>,
) {
    let Some(player) = player else {
        return;
    };
    let (mut player, mut transform) = player.into_inner();
    if player.noclip || compounds.sites.is_empty() {
        ladder.state = LadderState::Off;
        return;
    }
    let pressed = !focus.keyboard && keys.just_pressed(KeyCode::KeyE) && !climb.holds_the_player();
    let feet = transform.translation - Vec3::Y * player.eye_height;
    let (foot, top) = if pressed && ladder.state == LadderState::Off {
        reachable(&compounds, feet, params.ladder_reach)
    } else {
        (None, None)
    };

    let landing = ladder.advance(pressed, foot, top, time.delta_secs(), params.ladder_seconds);
    let stand = player_params.stand_eye_height;
    let put = |transform: &mut Transform, at: Vec2, feet: f32| {
        transform.translation = Vec3::new(at.x, feet + stand, at.y);
    };
    match (ladder.state, landing) {
        (LadderState::On { site, t, .. }, _) => {
            let rungs = &compounds.sites[site].ladder;
            put(
                &mut transform,
                rungs.on,
                rungs.bottom + (rungs.roof - rungs.bottom) * t,
            );
            player.vertical_velocity = 0.0;
            player.grounded = false;
            player.eye_height = stand;
        }
        (LadderState::Off, Some(Landing::Roof(site))) => {
            let rungs = &compounds.sites[site].ladder;
            put(&mut transform, rungs.top, rungs.roof);
            player.vertical_velocity = 0.0;
            player.grounded = true;
            info!("Up the ladder and onto the roof — out of reach of anything without hands");
        }
        (LadderState::Off, Some(Landing::Foot(site))) => {
            let rungs = &compounds.sites[site].ladder;
            put(&mut transform, rungs.foot, rungs.bottom);
            player.vertical_velocity = 0.0;
            player.grounded = true;
        }
        (LadderState::Off, None) => {}
    }
}

/// The ladder whose foot, and the ladder whose head, a hunter standing here
/// could take.
fn reachable(compounds: &Compounds, feet: Vec3, reach: f32) -> (Option<usize>, Option<usize>) {
    let foot = compounds.sites.iter().position(|site| {
        site.ladder.foot.distance(feet.xz()) <= reach && (feet.y - site.ladder.bottom).abs() < 0.7
    });
    let top = compounds.sites.iter().position(|site| {
        site.ladder.top.distance(feet.xz()) <= reach + 0.4
            && (feet.y - site.ladder.roof).abs() < 0.7
    });
    (foot, top)
}

#[derive(Component)]
struct CompoundPrompt;

pub(super) fn register_prompt(app: &mut App) {
    app.add_systems(Startup, spawn_prompt)
        .add_systems(Update, update_prompt);
}

/// A line under the crosshair. Its own node rather than a line in the HUD,
/// so the compound does not reach into the HUD's layout.
fn spawn_prompt(mut commands: Commands) {
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(57.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_child((
            Text::new(""),
            TextFont {
                font_size: FontSize::Px(16.0),
                ..default()
            },
            TextColor(Color::srgba(1.0, 0.96, 0.85, 0.92)),
            CompoundPrompt,
        ));
}

/// What `E` does here, or what the gate is doing.
fn update_prompt(
    compounds: Res<Compounds>,
    params: Res<CompoundParams>,
    ladder: Res<LadderClimb>,
    player: Option<Single<(&Transform, &Player)>>,
    text: Single<&mut Text, With<CompoundPrompt>>,
) {
    let mut text = text.into_inner();
    let line = player
        .filter(|player| !player.1.noclip)
        .map(|player| {
            let (transform, hunter) = *player;
            let feet = transform.translation - Vec3::Y * hunter.eye_height;
            prompt(&compounds, &params, &ladder, feet)
        })
        .unwrap_or_default();
    if text.0 != line {
        text.0 = line;
    }
}

fn prompt(
    compounds: &Compounds,
    params: &CompoundParams,
    ladder: &LadderClimb,
    feet: Vec3,
) -> String {
    if let LadderState::On { up, .. } = ladder.state {
        return if up {
            "climbing the ladder  ·  E to go back down".into()
        } else {
            "climbing down  ·  E to go back up".into()
        };
    }
    let (foot, top) = reachable(compounds, feet, params.ladder_reach);
    if foot.is_some() {
        return "E  climb the ladder to the roof".into();
    }
    if top.is_some() {
        return "ON THE ROOF  ·  E  climb down".into();
    }
    let Some(site) = compounds
        .sites
        .iter()
        .find(|site| site.gate.centre.distance(feet.xz()) < 12.0)
    else {
        return String::new();
    };
    let gate = &site.gate;
    if gate.opening {
        "the gate is opening".into()
    } else if gate.open >= 1.0 {
        "the gate is open".into()
    } else if gate.open > 0.0 {
        "the gate is closing".into()
    } else {
        "the gate is shut".into()
    }
}
