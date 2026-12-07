//! Climbing a tree, and being shaken out of one.
//!
//! Andrew, 2026-12-03: "a hunter can climb a tree to escape, but large dinos
//! can shake the tree and make you fall out." DESIGN.md's reading of it, which
//! this implements:
//!
//! * **A tree is the third escape**, beside terrain and water, and the only
//!   one that scales with what is chasing you. Up a tree, nothing can bite you.
//!   An animal that cannot shake the tree waits below for a while and then
//!   loses interest — see `BehaviourParams::give_up_seconds`.
//! * **A big one shakes the trunk, and you fall.** The shake telegraphs: the
//!   tree sways harder and harder for [`ClimbParams::shake_seconds`] before
//!   you come down, so a climb that was a mistake is one you watch arriving.
//!   You land at its feet, hurt and briefly stunned — a losing position, not
//!   an instant death.
//! * **Climbing takes time**, and is the exposed part. A bite can still reach
//!   you on the way up; only once perched are you out of reach.
//!
//! `E` climbs the nearest tree within reach, and `E` again climbs down.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::{Player, PlayerParams, PlayerVitals, UiFocus};
use crate::world::foliage::{Tree, TreeSpot, Trees};
use crate::world::heightfield::Heightfield;

/// Climbing tunables, for the dev panel.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClimbParams {
    /// How close to a trunk the player has to be to start climbing it.
    pub reach: f32,
    /// Eye height above the ground once perched. Above what an Allosaurus
    /// can reach standing at the trunk (hip 2 m plus a 3.2 m bite), which is
    /// what makes the tree an answer to it.
    pub perch_height: f32,
    /// Seconds from the ground to the perch. The exposed part: about what a
    /// charging Allosaurus needs to cover thirty metres, so a climb begun
    /// late is a climb that fails.
    pub climb_seconds: f32,
    pub descend_seconds: f32,
    /// How long a big animal has to shake the trunk before the player falls.
    /// Slower than a bite's telegraph, deliberately: being shaken out is a
    /// losing position, and the player should see it coming.
    pub shake_seconds: f32,
    /// What the fall costs.
    pub fall_damage: f32,
    /// How long the player lies there before they can move.
    pub stunned_seconds: f32,
}

impl Default for ClimbParams {
    fn default() -> Self {
        Self {
            reach: 2.5,
            perch_height: 6.0,
            climb_seconds: 3.0,
            descend_seconds: 1.2,
            shake_seconds: 4.0,
            fall_damage: 10.0,
            stunned_seconds: 1.5,
        }
    }
}

impl ClimbParams {
    /// The shortest tree worth climbing: a perch with a little trunk above it.
    pub fn min_tree_height(&self) -> f32 {
        self.perch_height + 1.0
    }
}

/// Where the player is with respect to trees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ClimbState {
    #[default]
    Ground,
    /// On the way up; `t` runs 0 at the foot to 1 at the perch.
    Climbing { tree: TreeSpot, t: f32 },
    /// Up the tree, out of reach of every bite.
    Perched { tree: TreeSpot },
    /// On the way down, `t` from where it started back to 0.
    Descending { tree: TreeSpot, t: f32 },
}

impl ClimbState {
    pub fn name(self) -> &'static str {
        match self {
            ClimbState::Ground => "on the ground",
            ClimbState::Climbing { .. } => "climbing",
            ClimbState::Perched { .. } => "up the tree",
            ClimbState::Descending { .. } => "climbing down",
        }
    }
}

/// The player's climbing state, and the shake being applied to their tree.
#[derive(Resource, Default)]
pub struct Climb {
    pub state: ClimbState,
    /// Which side of the trunk the player is on, so they hug it rather than
    /// standing inside it.
    pub side: Vec2,
    /// Seconds of shaking accumulated. Rises while a big animal is at the
    /// trunk, falls when it is not; at [`ClimbParams::shake_seconds`] the
    /// player falls. Also what the tree's sway is drawn from.
    pub shaken_for: f32,
    /// Seconds left lying stunned after a fall.
    pub stunned_for: f32,
    /// Seconds since the last fall, for the HUD.
    pub fell_for: f32,
}

impl Climb {
    pub fn tree(&self) -> Option<TreeSpot> {
        match self.state {
            ClimbState::Ground => None,
            ClimbState::Climbing { tree, .. }
            | ClimbState::Perched { tree }
            | ClimbState::Descending { tree, .. } => Some(tree),
        }
    }

    /// Up the tree and out of reach. Only the perch counts: on the way up or
    /// down, a bite reaches whoever it can reach.
    pub fn perched(&self) -> bool {
        matches!(self.state, ClimbState::Perched { .. })
    }

    /// Going up or down the trunk — the noisy part. Sitting on the perch is
    /// sitting still, and makes no sound.
    pub fn on_the_trunk(&self) -> bool {
        matches!(
            self.state,
            ClimbState::Climbing { .. } | ClimbState::Descending { .. }
        )
    }

    /// Whether the controller should stand down: anything but standing on
    /// the ground, plus lying stunned after a fall.
    pub fn holds_the_player(&self) -> bool {
        self.state != ClimbState::Ground || self.stunned_for > 0.0
    }

    /// How far up the trunk, 0 at the foot to 1 at the perch.
    pub fn progress(&self) -> f32 {
        match self.state {
            ClimbState::Ground => 0.0,
            ClimbState::Climbing { t, .. } | ClimbState::Descending { t, .. } => t,
            ClimbState::Perched { .. } => 1.0,
        }
    }

    /// Fall out of the tree, at the foot of it.
    pub fn shaken_out(&mut self, params: &ClimbParams, vitals: &mut PlayerVitals) {
        let Some(tree) = self.tree() else {
            return;
        };
        self.state = ClimbState::Ground;
        self.shaken_for = 0.0;
        self.stunned_for = params.stunned_seconds;
        self.fell_for = 0.0;
        vitals.health -= params.fall_damage;
        if vitals.health <= 0.0 {
            vitals.killed_by = Some("killed by the fall".into());
        }
        warn!(
            "Shaken out of the tree at {:.0}, {:.0} — on the ground, stunned, and it is right there",
            tree.base.x, tree.base.z,
        );
    }

    /// One frame of climbing, as a pure state change. `pressed` is the climb
    /// key this frame; `nearest` is the climbable tree in reach, if any.
    pub fn advance(
        &mut self,
        pressed: bool,
        nearest: Option<TreeSpot>,
        at: Vec2,
        dt: f32,
        params: &ClimbParams,
    ) {
        self.stunned_for = (self.stunned_for - dt).max(0.0);
        if self.fell_for < f32::MAX {
            self.fell_for += dt;
        }
        self.state = match self.state {
            ClimbState::Ground => match nearest {
                Some(tree) if pressed && self.stunned_for <= 0.0 => {
                    self.side = (at - tree.base.xz()).normalize_or(Vec2::X);
                    ClimbState::Climbing { tree, t: 0.0 }
                }
                _ => ClimbState::Ground,
            },
            ClimbState::Climbing { tree, t } => {
                if pressed {
                    ClimbState::Descending { tree, t }
                } else {
                    let t = t + dt / params.climb_seconds.max(0.05);
                    if t >= 1.0 {
                        ClimbState::Perched { tree }
                    } else {
                        ClimbState::Climbing { tree, t }
                    }
                }
            }
            ClimbState::Perched { tree } => {
                if pressed {
                    ClimbState::Descending { tree, t: 1.0 }
                } else {
                    ClimbState::Perched { tree }
                }
            }
            ClimbState::Descending { tree, t } => {
                let t = t - dt / params.descend_seconds.max(0.05);
                if t <= 0.0 {
                    ClimbState::Ground
                } else {
                    ClimbState::Descending { tree, t }
                }
            }
        };
        if self.state == ClimbState::Ground {
            self.shaken_for = 0.0;
        }
    }
}

/// Read the climb key and put the player where the climb says.
///
/// After the controller, which stands down while this holds the player, so
/// there is exactly one owner of the player's position each frame.
#[expect(
    clippy::too_many_arguments,
    reason = "a climb reads the key, the clock, the UI's claim on the keyboard, \
              its own numbers and the player's, the trees and the ground, and \
              moves the player"
)]
pub fn climb_trees(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    focus: Res<UiFocus>,
    params: Res<ClimbParams>,
    player_params: Res<PlayerParams>,
    trees: Res<Trees>,
    field: Res<Heightfield>,
    mut climb: ResMut<Climb>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    let (mut player, mut transform) = player.into_inner();
    if player.noclip {
        return;
    }
    let pressed = !focus.keyboard && keys.just_pressed(KeyCode::KeyE);
    let at = transform.translation.xz();
    // Only look for a tree when it could matter: ten thousand of them is cheap
    // once, and pointless every frame.
    let nearest = (pressed && climb.state == ClimbState::Ground)
        .then(|| trees.climbable_near(at, params.reach, params.min_tree_height()))
        .flatten();

    let was = climb.state;
    climb.advance(pressed, nearest, at, time.delta_secs(), &params);

    match (was, climb.state) {
        (ClimbState::Ground, ClimbState::Climbing { .. }) => info!("Climbing a tree"),
        (ClimbState::Climbing { .. }, ClimbState::Perched { .. }) => {
            info!("Up the tree — out of reach of every bite, but not of a shake")
        }
        _ => {}
    }

    let Some(tree) = climb.tree() else {
        // Just come down, by climbing or by falling: stand at the foot.
        if was != ClimbState::Ground {
            let foot = tree_of(was).base.xz() + climb.side * 1.2;
            transform.translation = Vec3::new(
                foot.x,
                field.height_at(foot.x, foot.y) + player_params.stand_eye_height,
                foot.y,
            );
            player.eye_height = player_params.stand_eye_height;
            player.vertical_velocity = 0.0;
            player.grounded = true;
        }
        return;
    };

    // Hugging the trunk, at a height that runs from standing to the perch.
    let hug = tree.base.xz() + climb.side * 0.7;
    let eye = player_params.stand_eye_height
        + (params.perch_height - player_params.stand_eye_height) * climb.progress();
    transform.translation = Vec3::new(hug.x, tree.base.y + eye, hug.y);
    player.vertical_velocity = 0.0;
    player.grounded = false;
}

fn tree_of(state: ClimbState) -> TreeSpot {
    match state {
        ClimbState::Climbing { tree, .. }
        | ClimbState::Perched { tree }
        | ClimbState::Descending { tree, .. } => tree,
        ClimbState::Ground => unreachable!("only called on a state that had a tree"),
    }
}

/// The shake, made visible: the player's tree sways, harder as the shake
/// builds. This is the telegraph — readability, not decoration — so the
/// player sees the fall coming rather than simply finding themselves on the
/// ground.
pub fn sway_the_tree(
    time: Res<Time>,
    climb: Res<Climb>,
    params: Res<ClimbParams>,
    mut trees: Query<(Entity, &Tree, &mut Transform)>,
    mut swaying: Local<Option<Entity>>,
) {
    let shaking = climb
        .tree()
        .filter(|_| climb.shaken_for > 0.0)
        .map(|tree| tree.entity);

    // Put a tree that has stopped being shaken back as it was planted.
    if let Some(previous) = *swaying
        && Some(previous) != shaking
        && let Ok((_, tree, mut transform)) = trees.get_mut(previous)
    {
        transform.rotation = tree.planted;
    }
    *swaying = shaking;

    let Some(entity) = shaking else {
        return;
    };
    let Ok((_, tree, mut transform)) = trees.get_mut(entity) else {
        return;
    };
    let build = (climb.shaken_for / params.shake_seconds.max(0.1)).clamp(0.0, 1.0);
    let t = time.elapsed_secs();
    // Two frequencies so it reads as a trunk being rocked, not a metronome.
    let lean = (t * 9.0).sin() * 0.05 + (t * 13.0).sin() * 0.03;
    transform.rotation = Quat::from_rotation_x(lean * (0.3 + build))
        * Quat::from_rotation_z(lean * 0.6 * (0.3 + build))
        * tree.planted;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> TreeSpot {
        TreeSpot {
            base: Vec3::new(10.0, 5.0, 0.0),
            height: 10.0,
            entity: Entity::PLACEHOLDER,
            kind: crate::world::foliage::TreeKind::Palm,
            radius: 0.3,
        }
    }

    /// Up takes `climb_seconds`, down takes `descend_seconds`, and the key
    /// does both. If climbing were instant the tree would be a free escape
    /// from anything; the time on the trunk is the cost.
    #[test]
    fn climbing_takes_time_and_the_key_goes_both_ways() {
        let params = ClimbParams::default();
        let mut climb = Climb::default();
        let at = Vec2::new(11.0, 0.0);

        // Nothing in reach: pressing does nothing.
        climb.advance(true, None, at, 0.1, &params);
        assert_eq!(climb.state, ClimbState::Ground);

        climb.advance(true, Some(tree()), at, 0.1, &params);
        assert!(matches!(climb.state, ClimbState::Climbing { .. }));
        assert!(!climb.perched(), "not out of reach until the top");

        let mut seconds = 0.0;
        while !climb.perched() && seconds < 10.0 {
            climb.advance(false, None, at, 0.1, &params);
            seconds += 0.1;
        }
        assert!(
            (seconds - params.climb_seconds).abs() < 0.25,
            "the climb took {seconds:.1} s, wanted {:.1}",
            params.climb_seconds,
        );

        climb.advance(true, None, at, 0.1, &params);
        assert!(matches!(climb.state, ClimbState::Descending { .. }));
        let mut seconds = 0.0;
        while climb.state != ClimbState::Ground && seconds < 10.0 {
            climb.advance(false, None, at, 0.1, &params);
            seconds += 0.1;
        }
        assert!((seconds - params.descend_seconds).abs() < 0.25);
    }

    /// Shaken out: on the ground, hurt, stunned — and stunned means no
    /// climbing straight back up, or the shake would be a delay rather than a
    /// losing position.
    #[test]
    fn being_shaken_out_hurts_and_stuns() {
        let params = ClimbParams::default();
        let mut vitals = PlayerVitals::default();
        let mut climb = Climb {
            state: ClimbState::Perched { tree: tree() },
            shaken_for: params.shake_seconds,
            ..Climb::default()
        };

        climb.shaken_out(&params, &mut vitals);
        assert_eq!(climb.state, ClimbState::Ground);
        assert_eq!(vitals.health, 100.0 - params.fall_damage);
        assert!(
            climb.holds_the_player(),
            "stunned, the controller stands down"
        );

        climb.advance(true, Some(tree()), Vec2::new(11.0, 0.0), 0.1, &params);
        assert_eq!(climb.state, ClimbState::Ground, "no climbing while stunned");
    }

    /// The perch has to be above what an Allosaurus can reach from the foot
    /// of the tree, or climbing answers nothing. Hip height plus bite, the
    /// same 3D reach `strike_the_hunter` measures.
    #[test]
    fn the_perch_is_out_of_an_allosaurus_reach() {
        let params = ClimbParams::default();
        let allosaurus = crate::creatures::Species::allosaurus();
        let reach = allosaurus.leg_length + allosaurus.strike_reach;
        assert!(
            params.perch_height > reach + 0.5,
            "perched at {:.1} m, an Allosaurus reaches {reach:.1} m",
            params.perch_height,
        );
    }
}
