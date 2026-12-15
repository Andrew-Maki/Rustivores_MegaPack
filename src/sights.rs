//! Aiming down the sights: the right mouse button brings the gun to the eye.
//!
//! Andrew, 2026-12-14: "a key to bring up the scope to the eye like one was
//! sighting through it. On rifles/crossbow the key would do the same like you
//! were looking down the sights." His choices:
//!
//! * **Right mouse button toggles** — press to raise, press again to lower.
//!   Only with the mouse captured and the UI not under the pointer, so the
//!   right-drag look with a released cursor (the dev panel) keeps working.
//! * **The scope zooms, the irons barely.** The semi-auto and the heavy
//!   semi-auto magnify [`SightParams::scope_zoom`] (4×) and, at full raise,
//!   the gun gives way to a scope's view: a round field in a black surround,
//!   a duplex reticle and a vignette, drawn with UI nodes and a texture made
//!   here at startup (no asset). Every other weapon zooms
//!   [`SightParams::iron_zoom`] (1.3×) with the gun raised so its sights sit
//!   on the screen's centre ([`crate::viewmodel`]).
//! * **Steadier while sighting** — the sway times [`SightParams::sway`],
//!   stacked with the crouch and the perk ([`crate::aim`]) — **and slow**:
//!   no faster than [`SightParams::walk_speed`]. Running (holding `Shift`)
//!   drops the sights and runs; the hurry toggle is allowed but capped.
//!
//! The sights drop by themselves when the hunter starts to run, swims, climbs
//! a trunk or a ladder, is stunned, or flies the dev camera; when the hunt
//! ends or the hub opens; and when the weapon changes. They lower for a
//! reload and come back up after it, except on the bow, which nocks at full
//! draw.
//!
//! **What you see is where it goes**, as with the crosshair: the shot leaves
//! along the swayed aim, the iron sights are turned by the same sway as the
//! gun, and the scope's field and reticle are moved by it on screen exactly
//! as the crosshair is — so the reticle's centre is the shot.

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use serde::{Deserialize, Serialize};

use crate::player::{Climb, Gait, Player, UiFocus};
use crate::weapons::{Armoury, Hunt, Weapon};

/// Every number the sights use. Sliders in the F1 panel's player section,
/// saved with the rest of the tuning.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SightParams {
    /// Seconds from the hip to the eye, and back.
    pub raise_seconds: f32,
    /// Magnification through a scope, and over open sights.
    pub scope_zoom: f32,
    pub iron_zoom: f32,
    /// The view's vertical field of view with nothing raised, degrees.
    pub base_fov_degrees: f32,
    /// The view's near plane at the hip and at the eye, metres. Closer at the
    /// eye, where the stock runs back past the cheek: at the hip's 10 cm the
    /// plane slices through it and the inside of the gun shows.
    pub near: f32,
    pub sighted_near: f32,
    /// How closely the mouse's turn follows the zoom: 1 keeps the picture
    /// moving across the screen at the same speed at any zoom (a quarter of
    /// the turn at 4×), 0 leaves the sensitivity alone.
    pub sensitivity_follows_zoom: f32,
    /// The aim's sway while sighting, as a multiplier (stacked with the
    /// crouch and the steadier-aim perk).
    pub sway: f32,
    /// The fastest the hunter walks with the sights up, m/s.
    pub walk_speed: f32,
    /// How far up the raise the gun gives way to the scope's view.
    pub scope_at: f32,
    /// Lower the sights while reloading, and bring them back after.
    pub lower_to_reload: bool,
    /// How far behind the gun's own origin the eye sits when sighting, m:
    /// where the cheek rests on the stock.
    pub cheek: f32,
    /// The scope's round field, as a share of the screen's height.
    pub scope_diameter: f32,
    /// The darkening round the field's edge, as a share of its radius.
    pub vignette: f32,
    /// The reticle's fine lines and its thick posts, pixels.
    pub reticle_px: f32,
    pub post_px: f32,
    /// Where the thick posts stop, as a share of the radius from the
    /// centre: the fine cross is all that is left inside it.
    pub post_gap: f32,
}

impl Default for SightParams {
    fn default() -> Self {
        Self {
            raise_seconds: 0.2,
            scope_zoom: 4.0,
            iron_zoom: 1.3,
            base_fov_degrees: 70.0,
            near: 0.1,
            sighted_near: 0.05,
            sensitivity_follows_zoom: 1.0,
            sway: 0.5,
            // A slow walk: a little over the crouch's 1.6, well under the
            // walk's 4.2.
            walk_speed: 2.0,
            scope_at: 0.85,
            lower_to_reload: true,
            cheek: 0.15,
            scope_diameter: 0.94,
            vignette: 0.14,
            reticle_px: 1.5,
            post_px: 6.0,
            post_gap: 0.38,
        }
    }
}

/// What a weapon is sighted with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    /// A telescopic sight: magnified, and seen through rather than past.
    Scope,
    /// Open sights, a bead, a reflex dot or the arrow itself.
    Iron,
}

pub fn sight_of(weapon: Weapon) -> Sight {
    match weapon {
        Weapon::SemiAuto | Weapon::HeavySemiAuto => Sight::Scope,
        Weapon::DoubleRifle
        | Weapon::Tranquiliser
        | Weapon::Bow
        | Weapon::LeverAction
        | Weapon::Nitro
        | Weapon::Crossbow
        | Weapon::Shotgun
        | Weapon::Mp5 => Sight::Iron,
    }
}

/// The sights' state this frame.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Sighting {
    /// Asked for: toggled up and not dropped since.
    pub up: bool,
    /// 0 at the hip to 1 at the eye.
    pub raised: f32,
    /// The weapon they were last held on, to drop them when it changes.
    pub weapon: Option<Weapon>,
    /// Development: hold the raise here whatever the input (`--sights-shots`).
    pub pinned: Option<f32>,
    /// This frame's multiplier on the mouse's look sensitivity.
    pub look_scale: f32,
}

impl Default for Sighting {
    fn default() -> Self {
        Self {
            up: false,
            raised: 0.0,
            weapon: None,
            pinned: None,
            look_scale: 1.0,
        }
    }
}

/// What is keeping the hunter's hands off the sights. Any one drops them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hands {
    pub running: bool,
    pub swimming: bool,
    /// On a trunk or a ladder. Sitting on a perch is not climbing: a tree is
    /// a fine rest to shoot from.
    pub climbing: bool,
    pub stunned: bool,
    /// The hunt is over.
    pub over: bool,
    pub hub: bool,
    /// The dev camera's flight mode.
    pub flying: bool,
}

impl Hands {
    pub fn free(&self) -> bool {
        !(self.running
            || self.swimming
            || self.climbing
            || self.stunned
            || self.over
            || self.hub
            || self.flying)
    }
}

/// Whether the sights are up after this frame's input. `clicked` is the
/// right button pressed this frame; it counts only with the cursor `locked`
/// and the UI not under the `pointer`. Anything taking the hands, or the
/// weapon changing, drops them. Pure, for the tests.
pub fn toggle(
    up: bool,
    clicked: bool,
    locked: bool,
    pointer: bool,
    hands: Hands,
    weapon_changed: bool,
) -> bool {
    if !hands.free() || weapon_changed {
        return false;
    }
    if clicked && locked && !pointer {
        !up
    } else {
        up
    }
}

/// Where the raise is heading: to the eye while the sights are up, but down
/// for a reload — not on the bow, which nocks the next arrow at full draw.
pub fn raise_target(up: bool, weapon: Weapon, reloading: bool) -> f32 {
    if up && !(reloading && weapon != Weapon::Bow) {
        1.0
    } else {
        0.0
    }
}

/// One frame of the raise: a steady move towards `target`, the whole way
/// taking `seconds`.
pub fn approach(raised: f32, target: f32, dt: f32, seconds: f32) -> f32 {
    let step = dt / seconds.max(1e-3);
    if target > raised {
        (raised + step).min(target)
    } else {
        (raised - step).max(target)
    }
    .clamp(0.0, 1.0)
}

/// The raise eased in and out, which is what the view and the gun follow.
pub fn ease(raised: f32) -> f32 {
    let t = raised.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn zoom_of(params: &SightParams, sight: Sight) -> f32 {
    match sight {
        Sight::Scope => params.scope_zoom,
        Sight::Iron => params.iron_zoom,
    }
    .max(1.0)
}

/// The field of view that magnifies `base` by `zoom`: the half-angle's
/// tangent divided by it, so 4× really is four times the size on screen.
pub fn zoomed_fov(base: f32, zoom: f32) -> f32 {
    2.0 * ((base * 0.5).tan() / zoom.max(1.0)).atan()
}

/// The view's vertical field of view, radians, at a raise.
pub fn fov_at(params: &SightParams, sight: Sight, raised: f32) -> f32 {
    let base = params.base_fov_degrees.clamp(20.0, 150.0).to_radians();
    let full = zoomed_fov(base, zoom_of(params, sight));
    base + (full - base) * ease(raised)
}

/// The view's near plane at a raise.
pub fn near_at(params: &SightParams, raised: f32) -> f32 {
    let (hip, eye) = (params.near.max(0.005), params.sighted_near.max(0.005));
    hip + (eye - hip) * ease(raised)
}

/// The look sensitivity's multiplier at a field of view: how much smaller
/// the picture's angle is than with nothing raised, to the power
/// [`SightParams::sensitivity_follows_zoom`].
pub fn look_scale(params: &SightParams, fov: f32) -> f32 {
    let base = params.base_fov_degrees.clamp(20.0, 150.0).to_radians();
    let ratio = (fov * 0.5).tan() / (base * 0.5).tan();
    ratio
        .max(1e-3)
        .powf(params.sensitivity_follows_zoom.max(0.0))
}

/// The sway's multiplier at a raise: 1 at the hip, [`SightParams::sway`] at
/// the eye.
pub fn sway_factor(params: &SightParams, raised: f32) -> f32 {
    1.0 + (params.sway.clamp(0.0, 1.0) - 1.0) * ease(raised)
}

/// The hunter's speed with the sights up: no more than the sighted walk.
pub fn speed_cap(params: &SightParams, speed: f32, up: bool) -> f32 {
    if up {
        speed.min(params.walk_speed.max(0.0))
    } else {
        speed
    }
}

/// Whether the gun has given way to the scope's view.
pub fn scope_shown(params: &SightParams, weapon: Weapon, raised: f32) -> bool {
    sight_of(weapon) == Sight::Scope && raised >= params.scope_at.clamp(0.0, 1.0)
}

/// Running the sights: the toggle, the raise and the zoom, before the sway.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Sighted;

pub struct SightsPlugin;

impl Plugin for SightsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SightParams>()
            .init_resource::<Sighting>()
            .add_systems(Startup, build_the_scope)
            .add_systems(
                Update,
                raise_the_sights.in_set(Sighted).before(crate::aim::Swaying),
            )
            .add_systems(
                Update,
                look_through_the_scope
                    .after(crate::aim::Swaying)
                    .before(crate::weapons::Shooting),
            );
    }
}

/// The hunter's state the sights read.
type Hunter<'w, 's> = Single<'w, 's, (&'static Player, &'static mut Projection)>;

#[expect(
    clippy::too_many_arguments,
    reason = "the toggle reads the mouse, the cursor and the UI's claim on it, \
              everything that can take the hunter's hands, the gun, and the \
              binoculars it swaps with"
)]
fn raise_the_sights(
    time: Res<Time>,
    buttons: Res<ButtonInput<MouseButton>>,
    focus: Res<UiFocus>,
    params: Res<SightParams>,
    weapons: (Res<Hunt>, Res<Armoury>),
    climbs: (Res<Climb>, Res<crate::world::compound::LadderClimb>),
    ended: (Res<crate::session::Session>, Option<Res<crate::hub::Hub>>),
    cursor: Option<Single<&CursorOptions, With<PrimaryWindow>>>,
    mut sighting: ResMut<Sighting>,
    hunter: Option<Hunter>,
    gear: (
        Option<ResMut<crate::gear::Binoculars>>,
        Option<Res<crate::gear::GearParams>>,
    ),
) {
    let Some(hunter) = hunter else {
        return;
    };
    let (hunt, armoury) = weapons;
    let (climb, ladder) = climbs;
    let (session, hub) = ended;
    let (mut binoculars, gear_params) = gear;
    let (player, mut projection) = hunter.into_inner();
    let weapon = hunt.weapon();

    if let Some(pinned) = sighting.pinned {
        sighting.raised = pinned.clamp(0.0, 1.0);
        sighting.up = pinned > 0.0;
    } else {
        let hands = Hands {
            running: player.gait == Gait::Running,
            swimming: player.swimming,
            climbing: climb.on_the_trunk() || ladder.holds_the_player(),
            stunned: climb.stunned_for > 0.0,
            over: session.over(),
            hub: hub.is_some_and(|hub| hub.open),
            flying: player.noclip,
        };
        let locked = cursor.is_some_and(|it| it.grab_mode != CursorGrabMode::None);
        let changed = sighting.weapon.is_some_and(|was| was != weapon);
        let was = sighting.up;
        sighting.up = toggle(
            was,
            buttons.just_pressed(MouseButton::Right),
            locked,
            focus.pointer,
            hands,
            changed,
        );
        // Up to the sights puts the binoculars down (`crate::gear`).
        if sighting.up
            && !was
            && let Some(binoculars) = binoculars.as_mut()
            && binoculars.up
            && binoculars.pinned.is_none()
        {
            binoculars.up = false;
        }
        let reloading = params.lower_to_reload && armoury.reloading_for > 0.0;
        let target = raise_target(sighting.up, weapon, reloading);
        sighting.raised = approach(
            sighting.raised,
            target,
            time.delta_secs(),
            params.raise_seconds,
        );
    }
    sighting.weapon = Some(weapon);

    // The lens: the sights' zoom, or the binoculars' while they are raised
    // further — whichever magnifies more, so a swap from one to the other
    // passes smoothly through both.
    let sighted = fov_at(&params, sight_of(weapon), sighting.raised);
    let fov = match (binoculars.as_deref(), gear_params.as_deref()) {
        (Some(binoculars), Some(gear)) => {
            sighted.min(crate::gear::binocular_fov(gear, &params, binoculars.raised))
        }
        _ => sighted,
    };
    let near = near_at(&params, sighting.raised);
    if let Projection::Perspective(lens) = &mut *projection
        && ((lens.fov - fov).abs() > 1e-6 || (lens.near - near).abs() > 1e-6)
    {
        lens.fov = fov;
        lens.near = near;
    }
    sighting.look_scale = look_scale(&params, fov);
}

/// The scope's parts on screen.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum ScopePart {
    /// Twice the screen each way, centred on the shot: what moves.
    Root,
    /// The row holding the field between its black sides.
    Row,
    /// The round field itself, the vignette texture over it.
    Field,
    /// The fine cross.
    Across,
    Down,
    /// The thick posts, in from the edge.
    Left,
    Right,
    Top,
    Bottom,
}

/// The vignette's texture and the width it was drawn at.
#[derive(Resource)]
struct ScopeTexture {
    image: Handle<Image>,
    vignette: f32,
}

/// The texture's size, pixels each way.
const SCOPE_TEXELS: u32 = 512;

/// The field's mask: clear inside, darkening over the last `vignette` of
/// the radius, black outside the circle. Alpha only; the colour is black.
/// Pure, for the test.
pub fn scope_mask(texels: u32, vignette: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity((texels * texels * 4) as usize);
    let half = texels as f32 * 0.5;
    let soft = vignette.clamp(0.0, 0.9);
    // A pixel and a half of edge either way, so the circle is smooth.
    let edge = 1.5 / half;
    for y in 0..texels {
        for x in 0..texels {
            let dx = (x as f32 + 0.5 - half) / half;
            let dy = (y as f32 + 0.5 - half) / half;
            let r = (dx * dx + dy * dy).sqrt();
            let outside = ((r - (1.0 - edge)) / edge).clamp(0.0, 1.0);
            let shade = if soft > 0.0 {
                let t = ((r - (1.0 - soft)) / soft).clamp(0.0, 1.0);
                t * t * 0.85
            } else {
                0.0
            };
            let alpha = outside.max(shade);
            out.extend_from_slice(&[0, 0, 0, (alpha * 255.0).round() as u8]);
        }
    }
    out
}

fn scope_image(vignette: f32) -> Image {
    Image::new(
        Extent3d {
            width: SCOPE_TEXELS,
            height: SCOPE_TEXELS,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        scope_mask(SCOPE_TEXELS, vignette),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

/// The scope's view, hidden until it is looked through: black above and
/// below, black either side, the round field between, and the reticle in
/// it. Behind the HUD's text, which stays readable over it.
fn build_the_scope(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    params: Res<SightParams>,
) {
    let image = images.add(scope_image(params.vignette));
    commands.insert_resource(ScopeTexture {
        image: image.clone(),
        vignette: params.vignette,
    });
    let black = BackgroundColor(Color::BLACK);
    let reticle = BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.95));
    let grow = || Node {
        flex_grow: 1.0,
        ..default()
    };
    commands
        .spawn((
            ScopePart::Root,
            scope_node(ScopePart::Root, &params, (0.0, 0.0)),
            Visibility::Hidden,
            GlobalZIndex(-1),
            Name::new("Scope"),
        ))
        .with_children(|root| {
            root.spawn((grow(), black));
            root.spawn((
                ScopePart::Row,
                scope_node(ScopePart::Row, &params, (0.0, 0.0)),
            ))
            .with_children(|row| {
                row.spawn((grow(), black));
                row.spawn((
                    ScopePart::Field,
                    scope_node(ScopePart::Field, &params, (0.0, 0.0)),
                    ImageNode::new(image),
                ))
                .with_children(|field| {
                    for part in [
                        ScopePart::Across,
                        ScopePart::Down,
                        ScopePart::Left,
                        ScopePart::Right,
                        ScopePart::Top,
                        ScopePart::Bottom,
                    ] {
                        field.spawn((part, scope_node(part, &params, (0.0, 0.0)), reticle));
                    }
                });
                row.spawn((grow(), black));
            });
            root.spawn((grow(), black));
        });
}

/// How each part of the scope is laid out, for the field's size and the
/// reticle's numbers, with the whole moved to `at` (−1 to 1 across and up
/// from the screen's centre, as [`crate::aim::on_screen`]).
fn scope_node(part: ScopePart, params: &SightParams, at: (f32, f32)) -> Node {
    let diameter = params.scope_diameter.clamp(0.1, 2.0) * 100.0;
    let thin = params.reticle_px.max(0.5);
    let thick = params.post_px.max(thin);
    // The posts run in from the edge to this share of the field's width.
    let post = 50.0 * (1.0 - params.post_gap.clamp(0.0, 1.0));
    let absolute = |left, top, width, height| Node {
        position_type: PositionType::Absolute,
        left,
        top,
        width,
        height,
        ..default()
    };
    let centred = |size: f32| Val::Px(-size * 0.5);
    match part {
        ScopePart::Root => Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(-50.0 + 50.0 * at.0),
            top: Val::Percent(-50.0 - 50.0 * at.1),
            width: Val::Percent(200.0),
            height: Val::Percent(200.0),
            flex_direction: FlexDirection::Column,
            ..default()
        },
        // Each a couple of pixels into its neighbours, so no seam of the
        // world shows between the field and the black round it where the
        // layout rounds. The field's own edge is black there anyway.
        ScopePart::Row => Node {
            width: Val::Percent(100.0),
            height: Val::Vh(diameter),
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Row,
            margin: UiRect::vertical(Val::Px(-2.0)),
            ..default()
        },
        ScopePart::Field => Node {
            width: Val::Vh(diameter),
            height: Val::Vh(diameter),
            flex_shrink: 0.0,
            margin: UiRect::horizontal(Val::Px(-2.0)),
            ..default()
        },
        ScopePart::Across => Node {
            margin: UiRect::top(centred(thin)),
            ..absolute(
                Val::Percent(0.0),
                Val::Percent(50.0),
                Val::Percent(100.0),
                Val::Px(thin),
            )
        },
        ScopePart::Down => Node {
            margin: UiRect::left(centred(thin)),
            ..absolute(
                Val::Percent(50.0),
                Val::Percent(0.0),
                Val::Px(thin),
                Val::Percent(100.0),
            )
        },
        ScopePart::Left => Node {
            margin: UiRect::top(centred(thick)),
            ..absolute(
                Val::Percent(0.0),
                Val::Percent(50.0),
                Val::Percent(post),
                Val::Px(thick),
            )
        },
        ScopePart::Right => Node {
            margin: UiRect::top(centred(thick)),
            ..absolute(
                Val::Percent(100.0 - post),
                Val::Percent(50.0),
                Val::Percent(post),
                Val::Px(thick),
            )
        },
        ScopePart::Top => Node {
            margin: UiRect::left(centred(thick)),
            ..absolute(
                Val::Percent(50.0),
                Val::Percent(0.0),
                Val::Px(thick),
                Val::Percent(post),
            )
        },
        ScopePart::Bottom => Node {
            margin: UiRect::left(centred(thick)),
            ..absolute(
                Val::Percent(50.0),
                Val::Percent(100.0 - post),
                Val::Px(thick),
                Val::Percent(post),
            )
        },
    }
}

/// The scope's parts' layout.
type ScopeNodes<'w, 's> = Query<'w, 's, (&'static ScopePart, &'static mut Node)>;
/// The scope's root and the crosshair, shown and hidden.
type Shown<'w, 's> = Query<
    'w,
    's,
    (&'static mut Visibility, Option<&'static ScopePart>),
    Or<(With<crate::aim::Crosshair>, With<ScopePart>)>,
>;

/// Show the scope's view at full raise, moved by the sway as the crosshair
/// is so its centre marks the shot; hide the crosshair while sighting,
/// where the sights or the reticle replace it; redraw the vignette if its
/// slider moved.
#[expect(
    clippy::too_many_arguments,
    reason = "the scope reads the sights, the gun, the sway and the lens, and \
              lays out, shows and repaints its parts"
)]
fn look_through_the_scope(
    params: Res<SightParams>,
    sighting: Res<Sighting>,
    hunt: Res<Hunt>,
    sway: Res<crate::aim::AimSway>,
    camera: Option<Single<&Projection, With<Player>>>,
    texture: Option<ResMut<ScopeTexture>>,
    mut images: ResMut<Assets<Image>>,
    mut nodes: ScopeNodes,
    mut shown: Shown,
    binoculars: Option<Res<crate::gear::Binoculars>>,
) {
    let scoped = scope_shown(&params, hunt.weapon(), sighting.raised);
    // Sighting, or looking through the binoculars: either replaces it.
    let sighting_now = sighting.raised > 0.25 || binoculars.is_some_and(|it| it.raised > 0.25);
    for (mut visibility, part) in &mut shown {
        let want = match part {
            // The crosshair: hidden while sighting.
            None => {
                if sighting_now {
                    Visibility::Hidden
                } else {
                    Visibility::Inherited
                }
            }
            Some(ScopePart::Root) if scoped => Visibility::Inherited,
            Some(ScopePart::Root) => Visibility::Hidden,
            Some(_) => continue,
        };
        if *visibility != want {
            *visibility = want;
        }
    }
    if let Some(mut texture) = texture
        && (texture.vignette - params.vignette).abs() > 1e-4
        && let Some(mut image) = images.get_mut(&texture.image)
    {
        image.data = Some(scope_mask(SCOPE_TEXELS, params.vignette));
        texture.vignette = params.vignette;
    }
    if !scoped {
        return;
    }
    let at = camera
        .and_then(|camera| match &**camera {
            Projection::Perspective(lens) => Some(crate::aim::on_screen(
                sway.rotation() * Vec3::NEG_Z,
                lens.fov,
                lens.aspect_ratio,
            )),
            _ => None,
        })
        .unwrap_or((0.0, 0.0));
    for (part, mut node) in &mut nodes {
        let want = scope_node(*part, &params, at);
        if *node != want {
            *node = want;
        }
    }
}

/// The dev panel's section: every sight number, and what the sights are
/// doing now. Each range holds its default (egui clamps a value to its
/// slider's range when it draws it).
pub fn panel_section(ui: &mut bevy_egui::egui::Ui, params: &mut SightParams, sighting: &Sighting) {
    use bevy_egui::egui;
    let slide = |ui: &mut egui::Ui, value: &mut f32, range, label: &str, suffix: &str| {
        ui.add(egui::Slider::new(value, range).text(label).suffix(suffix));
    };
    egui::CollapsingHeader::new("Sights  (RMB, live)").show(ui, |ui| {
        ui.label(format!(
            "sights {}  ·  raised {:.0}%  ·  look ×{:.2}",
            if sighting.up { "up" } else { "down" },
            sighting.raised * 100.0,
            sighting.look_scale,
        ));
        slide(
            ui,
            &mut params.raise_seconds,
            0.05..=1.0,
            "raise takes",
            " s",
        );
        slide(ui, &mut params.scope_zoom, 1.0..=10.0, "scope zoom", "×");
        slide(
            ui,
            &mut params.iron_zoom,
            1.0..=2.5,
            "open sights zoom",
            "×",
        );
        slide(
            ui,
            &mut params.base_fov_degrees,
            40.0..=110.0,
            "field of view, unsighted",
            " deg",
        );
        slide(
            ui,
            &mut params.near,
            0.02..=0.5,
            "near plane at the hip",
            " m",
        );
        slide(
            ui,
            &mut params.sighted_near,
            0.005..=0.2,
            "near plane at the eye",
            " m",
        );
        slide(
            ui,
            &mut params.sensitivity_follows_zoom,
            0.0..=1.5,
            "look slows with the zoom",
            "",
        );
        slide(ui, &mut params.sway, 0.0..=1.0, "sway sighted", "×");
        slide(
            ui,
            &mut params.walk_speed,
            0.5..=6.0,
            "walk sighted, at most",
            " m/s",
        );
        ui.checkbox(&mut params.lower_to_reload, "lower the sights to reload");
        slide(
            ui,
            &mut params.cheek,
            0.0..=0.3,
            "eye behind the action",
            " m",
        );
        slide(ui, &mut params.scope_at, 0.5..=1.0, "scope's view from", "");
        slide(
            ui,
            &mut params.scope_diameter,
            0.4..=1.2,
            "scope field",
            " of height",
        );
        slide(
            ui,
            &mut params.vignette,
            0.0..=0.5,
            "vignette",
            " of radius",
        );
        slide(
            ui,
            &mut params.reticle_px,
            0.5..=6.0,
            "reticle lines",
            " px",
        );
        slide(ui, &mut params.post_px, 1.0..=20.0, "reticle posts", " px");
        slide(
            ui,
            &mut params.post_gap,
            0.05..=0.9,
            "posts stop at",
            " of radius",
        );
        if ui.button("reset sights").clicked() {
            *params = SightParams::default();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The right button raises and lowers the sights with the mouse
    /// captured; with the cursor released (the dev panel, right-drag to
    /// look) or the UI under the pointer it does nothing.
    #[test]
    fn the_right_button_toggles_only_with_the_mouse_captured() {
        let free = Hands::default();
        assert!(toggle(false, true, true, false, free, false), "raised");
        assert!(!toggle(true, true, true, false, free, false), "lowered");
        assert!(toggle(true, false, true, false, free, false), "and stays");
        assert!(!toggle(false, false, true, false, free, false));
        assert!(
            !toggle(false, true, false, false, free, false),
            "released cursor: right-drag looks"
        );
        assert!(
            toggle(true, true, false, false, free, false),
            "nor lowers them"
        );
        assert!(!toggle(false, true, true, true, free, false), "UI pointer");
    }

    /// Running, swimming, climbing, a stun, the hunt ending, the hub and a
    /// change of weapon each drop the sights, and none lets them be raised.
    #[test]
    fn the_sights_drop_on_a_run_a_swim_a_climb_and_the_rest() {
        let cases = [
            Hands {
                running: true,
                ..default()
            },
            Hands {
                swimming: true,
                ..default()
            },
            Hands {
                climbing: true,
                ..default()
            },
            Hands {
                stunned: true,
                ..default()
            },
            Hands {
                over: true,
                ..default()
            },
            Hands {
                hub: true,
                ..default()
            },
            Hands {
                flying: true,
                ..default()
            },
        ];
        for hands in cases {
            assert!(!hands.free());
            assert!(!toggle(true, false, true, false, hands, false), "{hands:?}");
            assert!(!toggle(false, true, true, false, hands, false), "{hands:?}");
        }
        assert!(!toggle(true, false, true, false, Hands::default(), true));
    }

    /// The scoped rifles magnify four times and the rest barely: the field
    /// of view at full raise really is a quarter (or 1/1.3) of the angle's
    /// tangent, and the raise runs from the plain view to it.
    #[test]
    fn the_scope_zooms_and_the_irons_barely() {
        let params = SightParams::default();
        assert_eq!(sight_of(Weapon::SemiAuto), Sight::Scope);
        assert_eq!(sight_of(Weapon::HeavySemiAuto), Sight::Scope);
        for weapon in [
            Weapon::DoubleRifle,
            Weapon::Nitro,
            Weapon::LeverAction,
            Weapon::Shotgun,
            Weapon::Crossbow,
            Weapon::Bow,
            Weapon::Tranquiliser,
        ] {
            assert_eq!(sight_of(weapon), Sight::Iron, "{}", weapon.name());
        }
        let base = 70f32.to_radians();
        let magnification = |fov: f32| (base * 0.5).tan() / (fov * 0.5).tan();
        for (sight, zoom) in [(Sight::Scope, 4.0), (Sight::Iron, 1.3)] {
            assert!((fov_at(&params, sight, 0.0) - base).abs() < 1e-6);
            let full = fov_at(&params, sight, 1.0);
            assert!((magnification(full) - zoom).abs() < 1e-4, "{sight:?}");
            let half = fov_at(&params, sight, 0.5);
            assert!(half < base && half > full, "between: {half}");
        }
        // And the look slows with it, a quarter as fast through the scope.
        let scoped = look_scale(&params, fov_at(&params, Sight::Scope, 1.0));
        assert!((scoped - 0.25).abs() < 1e-4, "{scoped}");
        assert!((look_scale(&params, base) - 1.0).abs() < 1e-6);
        // The near plane comes in at the eye, so the stock is not sliced.
        assert_eq!(near_at(&params, 0.0), params.near);
        assert!((near_at(&params, 1.0) - params.sighted_near).abs() < 1e-7);
        assert!(scope_shown(&params, Weapon::SemiAuto, 1.0));
        assert!(!scope_shown(&params, Weapon::SemiAuto, 0.5));
        assert!(!scope_shown(&params, Weapon::DoubleRifle, 1.0));
    }

    /// The raise takes its fifth of a second, both ways, and a reload lowers
    /// it except on the bow.
    #[test]
    fn the_raise_takes_its_time_and_a_reload_lowers_it() {
        let params = SightParams::default();
        let mut raised = 0.0;
        let mut frames = 0;
        while raised < 1.0 {
            raised = approach(raised, 1.0, 1.0 / 60.0, params.raise_seconds);
            frames += 1;
        }
        assert!((11..=13).contains(&frames), "{frames} frames");
        assert_eq!(approach(1.0, 0.0, 1.0, params.raise_seconds), 0.0);
        assert_eq!(raise_target(true, Weapon::SemiAuto, false), 1.0);
        assert_eq!(raise_target(true, Weapon::SemiAuto, true), 0.0);
        assert_eq!(raise_target(true, Weapon::Bow, true), 1.0);
        assert_eq!(raise_target(false, Weapon::Bow, false), 0.0);
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
    }

    /// The sway halves at the eye, and the walk is capped while the sights
    /// are up — a crouch's pace stays a crouch's.
    #[test]
    fn sighting_steadies_the_sway_and_slows_the_walk() {
        let params = SightParams::default();
        assert_eq!(sway_factor(&params, 0.0), 1.0);
        assert!((sway_factor(&params, 1.0) - 0.5).abs() < 1e-6);
        let aim = crate::aim::AimParams::default();
        let plain = crate::aim::amplitude(&aim, 0.3, 0.2, false, 1.0);
        let sighted = crate::aim::amplitude(&aim, 0.3, 0.2, false, sway_factor(&params, 1.0));
        assert!((sighted - plain * 0.5).abs() < 1e-7);
        // Stacked with the crouch and the perk.
        let all = crate::aim::amplitude(&aim, 0.3, 0.2, true, 0.75 * sway_factor(&params, 1.0));
        assert!((all - plain * 0.5 * 0.75 * aim.crouched).abs() < 1e-7);

        let walk = crate::player::PlayerParams::default();
        assert_eq!(speed_cap(&params, walk.walk_speed, true), params.walk_speed);
        assert_eq!(
            speed_cap(&params, walk.fast_walk_speed, true),
            params.walk_speed
        );
        assert_eq!(speed_cap(&params, walk.walk_speed, false), walk.walk_speed);
        assert_eq!(
            speed_cap(&params, walk.crouch_speed, true),
            walk.crouch_speed
        );
        assert!(params.walk_speed < walk.walk_speed);
    }

    /// The scope's mask is clear in the middle, black outside the circle and
    /// in the corners, and darker towards the edge inside it.
    #[test]
    fn the_scope_is_a_round_field_in_black() {
        let texels = 64;
        let mask = scope_mask(texels, 0.2);
        let alpha = |x: u32, y: u32| mask[((y * texels + x) * 4 + 3) as usize];
        assert_eq!(alpha(32, 32), 0, "clear in the middle");
        assert_eq!(alpha(0, 0), 255, "black in the corner");
        assert!(alpha(32, 0) > 150, "nearly black at the rim");
        assert!(alpha(32, 2) > alpha(32, 4), "darker towards the edge");
        assert!(alpha(32, 4) > 0 && alpha(32, 10) == 0, "clear well inside");
    }
}
