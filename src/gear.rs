//! Gear: what every hunter carries besides the gun.
//!
//! Andrew, 2026-12-15: "I'd like binoculars with a range finder built in,
//! scent mask with limited 20 uses per hunt." Both are **standard kit on every
//! hunt**, trophy and survival alike (his choice), so there is nothing to pick
//! in the hub; it lists them.
//!
//! * **Binoculars**, on `B`: up to the eye in a quarter of a second, an 8×
//!   view through two round lenses, and a **rangefinder** in the middle that
//!   reads the distance to whatever is under its box — an animal, a trunk, a
//!   boulder, a compound's wall, the ground or the water — out to a
//!   kilometre, with the bearing beside it. While they are up the gun is
//!   lowered and will not fire, and the hunter walks no faster than with the
//!   sights up. Anything that takes the hands drops them, as it drops the
//!   sights ([`crate::sights::Hands`]), and the right mouse button swaps
//!   them for the sights.
//! * **Scent mask**, on `G`: one spray makes the hunter's scent carry **a
//!   quarter as far for thirty seconds** (his pick) — about 6 m in the
//!   sheltered interior instead of 25, 44 m on a ridge instead of 175 — and
//!   there are **twenty sprays a hunt**. Sprays add up: one with ten seconds
//!   left on the last makes forty. **Swimming washes it off** (Andrew, the
//!   same day), and it cannot be sprayed in the water. It is applied where the
//!   perks are, in
//!   [`crate::perception`]'s scent range, so every reader — the animals, the
//!   HUD, the map — sees the same figure. What a hunt has used is on its
//!   [`Session`], so a new hunt starts with the bottle full.
//!
//! Every number is a slider in [`GearParams`] (F1, "Gear"), saved with the
//! settings.

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use serde::{Deserialize, Serialize};

use crate::creatures::{Creature, Health, Species};
use crate::player::{Climb, Gait, Player, UiFocus};
use crate::session::Session;
use crate::sights::{Hands, SightParams, Sighting};
use crate::world::foliage::{Cover, Trees};
use crate::world::heightfield::{Heightfield, SEA_LEVEL};

/// The gear's numbers.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GearParams {
    /// Magnification through the binoculars: 8×, the hunter's classic.
    pub binocular_zoom: f32,
    /// Seconds from the hip to the eye, and back.
    pub raise_seconds: f32,
    /// How far up the raise the lenses' view takes over the screen.
    pub view_at: f32,
    /// The furthest the rangefinder reads, metres. Past it, `---`.
    pub range_limit: f32,
    /// How often it takes a reading, seconds: a few times a second, as a
    /// rangefinder in its scan mode does.
    pub range_every: f32,
    /// Each lens's round field, as a share of the screen's height, and how
    /// far apart their centres are, as a share of that.
    pub lens_diameter: f32,
    pub lens_spacing: f32,
    /// The darkening round each lens's edge, as a share of its radius.
    pub vignette: f32,
    /// Andrew: "limited 20 uses per hunt".
    pub scent_mask_uses: u32,
    /// How long one spray lasts, and what it leaves the scent's reach at.
    pub scent_mask_seconds: f32,
    pub scent_mask_scale: f32,
    /// The thermal scope's view ([`crate::thermal`]): how far the world is
    /// darkened, in stops, and how hot an animal glows, in post-exposure
    /// units (1 is white).
    pub thermal_exposure: f32,
    pub thermal_heat: f32,
}

impl Default for GearParams {
    fn default() -> Self {
        Self {
            binocular_zoom: 8.0,
            raise_seconds: 0.25,
            view_at: 0.85,
            range_limit: 1000.0,
            range_every: 0.1,
            lens_diameter: 0.92,
            lens_spacing: 0.62,
            vignette: 0.12,
            scent_mask_uses: 20,
            scent_mask_seconds: 30.0,
            scent_mask_scale: 0.25,
            thermal_exposure: -2.5,
            thermal_heat: 2.5,
        }
    }
}

/// The binoculars this frame.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Binoculars {
    /// Asked for: toggled up and not dropped since.
    pub up: bool,
    /// 0 at the chest to 1 at the eye.
    pub raised: f32,
    /// Development: hold the raise here whatever the input (`--gear-shots`).
    pub pinned: Option<f32>,
    /// What the rangefinder last read: metres to what is under its box, and
    /// what that was. `None` past its limit, or into the sky.
    pub range: Option<(f32, Ranged)>,
    /// Seconds since that reading.
    since_reading: f32,
}

impl Binoculars {
    /// Whether the lenses' view is up, and the gun out of sight below it.
    pub fn viewing(&self, params: &GearParams) -> bool {
        self.raised >= params.view_at.clamp(0.0, 1.0)
    }
}

/// What the rangefinder's laser came back off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ranged {
    Ground,
    Water,
    Animal,
    Tree,
    Rock,
    Wall,
}

/// A request for a spray of the scent mask: `G`, or a self-test.
#[derive(Message, Clone, Copy, Debug)]
pub struct Spray;

/// A spray, made: for the hunter's ears, and the self-test.
#[derive(Message, Clone, Copy, Debug)]
pub struct Sprayed;

/// Sprays the hunt has left.
pub fn sprays_left(params: &GearParams, session: &Session) -> u32 {
    params.scent_mask_uses.saturating_sub(session.sprays)
}

/// One spray of the scent mask, if the bottle has one: thirty seconds more
/// of masking, added to whatever is left. Pure, for the tests.
pub fn spray(params: &GearParams, session: &mut Session) -> bool {
    if session.over() || sprays_left(params, session) == 0 {
        return false;
    }
    session.sprays += 1;
    session.masked_for += params.scent_mask_seconds.max(0.0);
    true
}

/// What the scent mask leaves the hunter's scent reach at this frame: a
/// quarter while it lasts, all of it otherwise.
pub fn mask_scale(params: &GearParams, session: &Session) -> f32 {
    if session.masked_for > 0.0 {
        params.scent_mask_scale.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// The view's field of view through the binoculars at a raise: the sights'
/// unraised view narrowed by the zoom, eased in as they come up.
pub fn binocular_fov(params: &GearParams, sights: &SightParams, raised: f32) -> f32 {
    let base = sights.base_fov_degrees.clamp(20.0, 150.0).to_radians();
    let full = crate::sights::zoomed_fov(base, params.binocular_zoom.max(1.0));
    base + (full - base) * crate::sights::ease(raised)
}

/// The lenses' mask, `width` by `height` texels: clear inside either of two
/// circles the height across, one hard against each end, darkening over the
/// last `vignette` of each radius, black outside both. Alpha only. Pure, for
/// the test.
pub fn binocular_mask(width: u32, height: u32, vignette: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    let radius = height as f32 * 0.5;
    let centres = [radius, (width as f32 - radius).max(radius)];
    let soft = vignette.clamp(0.0, 0.9);
    let edge = 1.5 / radius;
    for y in 0..height {
        for x in 0..width {
            let alpha = centres
                .iter()
                .map(|cx| {
                    let dx = (x as f32 + 0.5 - cx) / radius;
                    let dy = (y as f32 + 0.5 - radius) / radius;
                    let r = (dx * dx + dy * dy).sqrt();
                    let outside = ((r - (1.0 - edge)) / edge).clamp(0.0, 1.0);
                    let shade = if soft > 0.0 {
                        let t = ((r - (1.0 - soft)) / soft).clamp(0.0, 1.0);
                        t * t * 0.85
                    } else {
                        0.0
                    };
                    outside.max(shade)
                })
                .fold(1.0f32, f32::min);
            out.extend_from_slice(&[0, 0, 0, (alpha * 255.0).round() as u8]);
        }
    }
    out
}

/// The texture's size: twice as wide as tall, near enough the lenses' own
/// shape at the default spacing.
const MASK_HEIGHT: u32 = 320;

fn mask_width(params: &GearParams) -> u32 {
    (MASK_HEIGHT as f32 * (1.0 + params.lens_spacing.clamp(0.0, 2.0))).round() as u32
}

/// Everything solid the rangefinder can see.
pub struct Solid<'a> {
    pub field: &'a Heightfield,
    pub compounds: &'a crate::world::compound::Compounds,
    pub trees: &'a Trees,
    pub cover: &'a Cover,
}

/// What the rangefinder reads from `eye` along `dir` (unit length), out to
/// `limit`: the distance to the first thing the line meets and what it was,
/// or `None` if it meets nothing in range. `animals` are each one standing,
/// as `(position, heading, pitch, species)`.
pub fn range_along(
    solid: &Solid,
    eye: Vec3,
    dir: Vec3,
    limit: f32,
    animals: &[(Vec3, f32, f32, &Species)],
) -> Option<(f32, Ranged)> {
    let limit = limit.max(1.0);
    let mut best: Option<(f32, Ranged)> = None;
    let nearer = |best: &mut Option<(f32, Ranged)>, distance: f32, what: Ranged| {
        if distance < limit && best.is_none_or(|(was, _)| distance < was) {
            *best = Some((distance, what));
        }
    };
    let ground = crate::weapons::terrain_stops(solid.field, eye, dir, limit);
    if ground < limit {
        let at = eye + dir * ground;
        let wet = solid.field.height_at(at.x, at.z) <= SEA_LEVEL;
        nearer(
            &mut best,
            ground,
            if wet { Ranged::Water } else { Ranged::Ground },
        );
    }
    nearer(
        &mut best,
        solid.compounds.ray_stops(eye, dir, limit),
        Ranged::Wall,
    );
    // Trees and rocks only out to what has stopped the line already.
    let reach = best.map_or(limit, |(at, _)| at);
    let end = eye + dir * reach;
    if let Some(share) = solid.trees.first_along(eye, end) {
        nearer(&mut best, share * reach, Ranged::Tree);
    }
    if let Some(share) = solid.cover.first_rock_along(eye, end) {
        nearer(&mut best, share * reach, Ranged::Rock);
    }
    for &(at, heading, pitch, species) in animals {
        let near = species.total_length() + species.leg_length + 1.0;
        let along = (at - eye).dot(dir).clamp(0.0, limit);
        if (eye + dir * along).distance(at) > near {
            continue;
        }
        // As drawn, without the hit allowance: a laser has no generosity.
        for shape in crate::weapons::hit_shapes(at, heading, pitch, species, 1.0) {
            if let Some(entry) =
                crate::weapons::ray_hits_cylinder(eye, dir, limit, shape.a, shape.b, shape.radius)
            {
                nearer(&mut best, entry, Ranged::Animal);
            }
        }
    }
    best
}

/// The binoculars' parts on screen.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum LensPart {
    /// The whole view: black round the lenses, the lenses, the box and the
    /// readout.
    Root,
    /// The row holding the lenses between their black sides.
    Row,
    /// The two lenses' field, the mask texture over it.
    Field,
    /// The rangefinder's readout.
    Readout,
}

/// The lenses' texture and what it was drawn for.
#[derive(Resource)]
struct LensTexture {
    image: Handle<Image>,
    drawn_for: (u32, f32),
}

pub struct GearPlugin;

impl Plugin for GearPlugin {
    fn build(&self, app: &mut App) {
        // `--binoculars` holds them up for the whole run: with `--shot`, a
        // photograph of the view to judge it by.
        let pinned = crate::devtools::has_flag("--binoculars").then_some(1.0);
        app.init_resource::<GearParams>()
            .insert_resource(Binoculars {
                pinned,
                ..default()
            })
            .add_message::<Spray>()
            .add_message::<Sprayed>()
            .add_systems(Startup, build_the_lenses)
            .add_systems(
                Update,
                (
                    use_the_binoculars.before(crate::sights::Sighted),
                    (press_to_spray, spray_the_mask)
                        .chain()
                        .before(crate::perception::Sensing),
                    (range_the_view, show_the_lenses)
                        .chain()
                        .after(crate::sights::Sighted),
                ),
            );
    }
}

/// `B`: up to the eye, or down. Dropped by anything that takes the hands, as
/// the sights are; raising them puts the sights down.
#[expect(
    clippy::too_many_arguments,
    reason = "the binoculars read the key, the UI's claim on it, everything \
              that can take the hunter's hands and the sights they swap with"
)]
fn use_the_binoculars(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<UiFocus>,
    params: Res<GearParams>,
    climbs: (Res<Climb>, Res<crate::world::compound::LadderClimb>),
    ended: (Res<Session>, Option<Res<crate::hub::Hub>>),
    mut binoculars: ResMut<Binoculars>,
    mut sighting: ResMut<Sighting>,
    player: Option<Single<&Player>>,
) {
    let Some(player) = player else {
        return;
    };
    if let Some(pinned) = binoculars.pinned {
        binoculars.raised = pinned.clamp(0.0, 1.0);
        binoculars.up = pinned > 0.0;
        return;
    }
    let (climb, ladder) = climbs;
    let (session, hub) = ended;
    let hands = Hands {
        running: player.gait == Gait::Running,
        swimming: player.swimming,
        climbing: climb.on_the_trunk() || ladder.holds_the_player(),
        stunned: climb.stunned_for > 0.0,
        over: session.over(),
        hub: hub.is_some_and(|hub| hub.open),
        flying: player.noclip,
    };
    let pressed = !focus.keyboard && keys.just_pressed(KeyCode::KeyB);
    binoculars.up = hands.free() && (binoculars.up != pressed);
    if binoculars.up && pressed {
        sighting.up = false;
    }
    let target = if binoculars.up { 1.0 } else { 0.0 };
    binoculars.raised = crate::sights::approach(
        binoculars.raised,
        target,
        time.delta_secs(),
        params.raise_seconds,
    );
}

/// `G`: a spray.
fn press_to_spray(
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<UiFocus>,
    mut sprays: MessageWriter<Spray>,
) {
    if !focus.keyboard && keys.just_pressed(KeyCode::KeyG) {
        sprays.write(Spray);
    }
}

/// What the water does to the scent mask: Andrew, 2026-12-15, "swim wash
/// off". Over the hunter's head, whatever masking is left is gone — the
/// sprays spent stay spent — and the bottle cannot be used until they are out
/// again. True if this washed some off. Pure, for the test.
pub fn wash_off(session: &mut Session, swimming: bool) -> bool {
    let washed = swimming && session.masked_for > 0.0;
    if swimming {
        session.masked_for = 0.0;
    }
    washed
}

/// The sprays asked for, and the mask wearing off — or washing off.
fn spray_the_mask(
    time: Res<Time>,
    params: Res<GearParams>,
    mut session: ResMut<Session>,
    mut asked: MessageReader<Spray>,
    mut sprayed: MessageWriter<Sprayed>,
    player: Option<Single<&Player>>,
) {
    let swimming = player.is_some_and(|it| it.swimming);
    if !session.over() {
        session.masked_for = (session.masked_for - time.delta_secs()).max(0.0);
        if wash_off(&mut session, swimming) {
            info!("Scent mask: washed off in the water");
            session.message = Some(("The water has washed the scent mask off.".into(), 0.0));
        }
    }
    for _ in asked.read() {
        if session.over() {
            continue;
        }
        if swimming {
            session.message = Some((
                "No scent mask while swimming: the water takes it straight off.".into(),
                0.0,
            ));
        } else if spray(&params, &mut session) {
            info!(
                "Scent mask: sprayed, {:.0} s of it, {} sprays left",
                session.masked_for,
                sprays_left(&params, &session)
            );
            sprayed.write(Sprayed);
        } else {
            session.message = Some(("The scent mask is empty.".into(), 0.0));
        }
    }
}

/// The animals the rangefinder can read off, and the solid world.
type Standing<'w, 's> = Query<
    'w,
    's,
    (
        &'static Transform,
        &'static Creature,
        &'static Species,
        &'static Health,
    ),
>;

/// A reading every so often while the lenses are up, along the middle of
/// the view.
#[expect(
    clippy::too_many_arguments,
    reason = "a reading reads the binoculars, the eye, and everything solid \
              on the island a laser can stop on"
)]
fn range_the_view(
    time: Res<Time>,
    params: Res<GearParams>,
    mut binoculars: ResMut<Binoculars>,
    field: Res<Heightfield>,
    compounds: Res<crate::world::compound::Compounds>,
    trees: Res<Trees>,
    cover: Res<Cover>,
    animals: Standing,
    eye: Option<Single<&Transform, With<Player>>>,
) {
    if !binoculars.viewing(&params) {
        binoculars.range = None;
        binoculars.since_reading = f32::MAX;
        return;
    }
    binoculars.since_reading += time.delta_secs();
    if binoculars.since_reading < params.range_every.max(0.0) {
        return;
    }
    let Some(eye) = eye else {
        return;
    };
    binoculars.since_reading = 0.0;
    let standing: Vec<(Vec3, f32, f32, &Species)> = animals
        .iter()
        .filter(|(.., health)| health.alive())
        .map(|(at, creature, species, _)| {
            (at.translation, creature.heading, creature.pitch, species)
        })
        .collect();
    let solid = Solid {
        field: &field,
        compounds: &compounds,
        trees: &trees,
        cover: &cover,
    };
    binoculars.range = range_along(
        &solid,
        eye.translation,
        eye.forward().as_vec3(),
        params.range_limit,
        &standing,
    );
}

/// The lenses' view: black round two overlapping round fields, the
/// rangefinder's box in the middle and its reading under it. Hidden until
/// the binoculars are up, and behind the HUD's text.
fn build_the_lenses(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    params: Res<GearParams>,
) {
    let image = images.add(lens_image(&params));
    commands.insert_resource(LensTexture {
        image: image.clone(),
        drawn_for: (mask_width(&params), params.vignette),
    });
    let black = BackgroundColor(Color::BLACK);
    let grow = || Node {
        flex_grow: 1.0,
        ..default()
    };
    let amber = Color::srgb(1.0, 0.42, 0.16);
    commands
        .spawn((
            LensPart::Root,
            lens_node(LensPart::Root, &params),
            Visibility::Hidden,
            GlobalZIndex(-1),
            Name::new("Binoculars"),
        ))
        .with_children(|root| {
            root.spawn((grow(), black));
            root.spawn((LensPart::Row, lens_node(LensPart::Row, &params)))
                .with_children(|row| {
                    row.spawn((grow(), black));
                    row.spawn((
                        LensPart::Field,
                        lens_node(LensPart::Field, &params),
                        ImageNode::new(image),
                    ));
                    row.spawn((grow(), black));
                });
            root.spawn((grow(), black));
            // The rangefinder's box: four thin sides round the middle.
            for (left, top, width, height) in [
                (-18.0, -12.0, 36.0, 1.5),
                (-18.0, 10.5, 36.0, 1.5),
                (-18.0, -12.0, 1.5, 24.0),
                (16.5, -12.0, 1.5, 24.0),
            ] {
                root.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Percent(50.0),
                        top: Val::Percent(50.0),
                        width: Val::Px(width),
                        height: Val::Px(height),
                        margin: UiRect {
                            left: Val::Px(left),
                            top: Val::Px(top),
                            ..default()
                        },
                        ..default()
                    },
                    BackgroundColor(amber),
                ));
            }
            root.spawn((
                LensPart::Readout,
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(22.0),
                    ..default()
                },
                TextColor(amber),
                TextLayout::justify(Justify::Center),
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.0),
                    top: Val::Percent(50.0),
                    margin: UiRect::top(Val::Px(24.0)),
                    ..default()
                },
            ));
        });
}

fn lens_image(params: &GearParams) -> Image {
    let width = mask_width(params);
    Image::new(
        Extent3d {
            width,
            height: MASK_HEIGHT,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        binocular_mask(width, MASK_HEIGHT, params.vignette),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

fn lens_node(part: LensPart, params: &GearParams) -> Node {
    let diameter = params.lens_diameter.clamp(0.1, 1.5) * 100.0;
    let width = diameter * (1.0 + params.lens_spacing.clamp(0.0, 2.0));
    match part {
        LensPart::Root => Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            ..default()
        },
        // A couple of pixels into the black either side, so no seam of the
        // world shows where the layout rounds; the mask is black there.
        LensPart::Row => Node {
            width: Val::Percent(100.0),
            height: Val::Vh(diameter),
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Row,
            margin: UiRect::vertical(Val::Px(-2.0)),
            ..default()
        },
        LensPart::Field => Node {
            width: Val::Vh(width),
            height: Val::Vh(diameter),
            flex_shrink: 0.0,
            margin: UiRect::horizontal(Val::Px(-2.0)),
            ..default()
        },
        LensPart::Readout => Node::default(),
    }
}

/// "RANGE 143 m   BRG 214 SW", or the dashes a rangefinder shows when
/// nothing comes back.
pub fn readout(range: Option<(f32, Ranged)>, bearing_degrees: f32) -> String {
    let bearing = bearing_degrees.rem_euclid(360.0);
    let range = match range {
        Some((metres, _)) => format!("RANGE {:>4.0} m", metres),
        None => "RANGE  --- m".to_string(),
    };
    format!(
        "{range}     BRG {bearing:03.0} {}",
        crate::world::wind::compass_name(bearing)
    )
}

/// The lenses shown while the binoculars are up and the reading on them;
/// redrawn if a slider moved their shape.
#[expect(
    clippy::too_many_arguments,
    reason = "the view reads the binoculars, their numbers and where the eye \
              faces, and lays out, shows and repaints its parts"
)]
fn show_the_lenses(
    params: Res<GearParams>,
    binoculars: Res<Binoculars>,
    texture: Option<ResMut<LensTexture>>,
    mut images: ResMut<Assets<Image>>,
    mut parts: Query<(&LensPart, &mut Node, &mut Visibility)>,
    mut reading: Query<&mut Text, With<LensPart>>,
    eye: Option<Single<&Transform, With<Player>>>,
) {
    let shown = binoculars.viewing(&params);
    if let Some(mut texture) = texture {
        let wanted = (mask_width(&params), params.vignette);
        if texture.drawn_for != wanted
            && let Some(mut image) = images.get_mut(&texture.image)
        {
            *image = lens_image(&params);
            texture.drawn_for = wanted;
        }
    }
    for (part, mut node, mut visibility) in &mut parts {
        if *part == LensPart::Root {
            let want = if shown {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            };
            if *visibility != want {
                *visibility = want;
            }
        }
        if matches!(part, LensPart::Row | LensPart::Field) {
            let want = lens_node(*part, &params);
            if *node != want {
                *node = want;
            }
        }
    }
    if !shown {
        return;
    }
    let bearing = eye.map_or(0.0, |eye| {
        crate::map::facing_bearing(eye.forward().as_vec3()).to_degrees()
    });
    let line = readout(binoculars.range, bearing);
    for mut text in &mut reading {
        if text.0 != line {
            text.0 = line.clone();
        }
    }
}

/// The hub's line about the kit: what every hunter carries.
pub fn kit_line(params: &GearParams) -> String {
    format!(
        "Carried on every hunt: binoculars with a rangefinder (B), and a scent mask — {} \
         sprays, each {:.0} s of scent carrying {:.0}% as far (G).",
        params.scent_mask_uses,
        params.scent_mask_seconds,
        params.scent_mask_scale.clamp(0.0, 1.0) * 100.0,
    )
}

/// The HUD's line about the scent mask.
pub fn hud_line(params: &GearParams, session: &Session) -> String {
    let left = sprays_left(params, session);
    let bottle = format!("scent mask {left}/{} (G)", params.scent_mask_uses);
    if session.masked_for > 0.0 {
        format!(
            "*** SCENT MASKED {:.0} s ***   {bottle}",
            session.masked_for.ceil()
        )
    } else {
        bottle
    }
}

/// The dev panel's section.
pub fn panel_section(
    ui: &mut bevy_egui::egui::Ui,
    params: &mut GearParams,
    binoculars: &Binoculars,
) {
    use bevy_egui::egui;
    let slide = |ui: &mut egui::Ui, value: &mut f32, range, label: &str, suffix: &str| {
        ui.add(egui::Slider::new(value, range).text(label).suffix(suffix));
    };
    egui::CollapsingHeader::new("Gear  (B binoculars, G scent mask, live)").show(ui, |ui| {
        ui.label(format!(
            "binoculars {}  ·  raised {:.0}%  ·  {}",
            if binoculars.up { "up" } else { "down" },
            binoculars.raised * 100.0,
            match binoculars.range {
                Some((metres, what)) => format!("ranged {metres:.0} m off {what:?}"),
                None => "no reading".into(),
            }
        ));
        slide(
            ui,
            &mut params.binocular_zoom,
            1.0..=15.0,
            "binoculars zoom",
            "×",
        );
        slide(
            ui,
            &mut params.raise_seconds,
            0.05..=1.0,
            "raise takes",
            " s",
        );
        slide(ui, &mut params.view_at, 0.5..=1.0, "lenses' view from", "");
        slide(
            ui,
            &mut params.range_limit,
            100.0..=3000.0,
            "rangefinder reads to",
            " m",
        );
        slide(
            ui,
            &mut params.range_every,
            0.0..=1.0,
            "a reading every",
            " s",
        );
        slide(
            ui,
            &mut params.lens_diameter,
            0.4..=1.2,
            "each lens",
            " of height",
        );
        slide(
            ui,
            &mut params.lens_spacing,
            0.0..=1.2,
            "lenses apart",
            " of a lens",
        );
        slide(
            ui,
            &mut params.vignette,
            0.0..=0.5,
            "vignette",
            " of radius",
        );
        ui.add(
            egui::Slider::new(&mut params.scent_mask_uses, 0..=100)
                .text("scent mask sprays a hunt"),
        );
        slide(
            ui,
            &mut params.scent_mask_seconds,
            1.0..=300.0,
            "each spray lasts",
            " s",
        );
        slide(
            ui,
            &mut params.scent_mask_scale,
            0.0..=1.0,
            "scent carries, masked",
            "× as far",
        );
        ui.label("thermal scope (a perk at 10 trophies; T)");
        slide(
            ui,
            &mut params.thermal_exposure,
            -6.0..=0.0,
            "the world darkened by",
            " stops",
        );
        slide(
            ui,
            &mut params.thermal_heat,
            0.2..=20.0,
            "an animal glows at",
            "",
        );
        if ui.button("reset gear").clicked() {
            *params = GearParams::default();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Andrew, 2026-12-15: twenty sprays a hunt, each a quarter of the scent
    /// for thirty seconds — and they add up rather than wasting what was
    /// left of the last. The twenty-first does nothing.
    #[test]
    fn the_scent_mask_has_twenty_sprays_of_thirty_seconds() {
        let params = GearParams::default();
        let mut session = Session::default();
        assert_eq!(sprays_left(&params, &session), 20);
        assert_eq!(mask_scale(&params, &session), 1.0);
        assert!(spray(&params, &mut session));
        assert_eq!(session.masked_for, 30.0);
        assert_eq!(mask_scale(&params, &session), 0.25);
        session.masked_for = 10.0;
        assert!(spray(&params, &mut session));
        assert_eq!(session.masked_for, 40.0, "a spray adds to what is left");
        for _ in 2..20 {
            assert!(spray(&params, &mut session));
        }
        assert_eq!(sprays_left(&params, &session), 0);
        let before = session.masked_for;
        assert!(!spray(&params, &mut session), "a twenty-first spray");
        assert_eq!(session.masked_for, before);
        // A new hunt is a fresh session, and a full bottle.
        assert_eq!(sprays_left(&params, &Session::default()), 20);
        // And none once the hunt is over.
        let mut over = Session {
            ending: Some(crate::session::Ending::Extracted),
            ..default()
        };
        assert!(!spray(&params, &mut over));
    }

    /// Andrew, 2026-12-15: "swim wash off". Over the hunter's head the
    /// masking left is gone at once; the sprays spent stay spent; on dry land
    /// nothing washes.
    #[test]
    fn swimming_washes_the_scent_mask_off() {
        let params = GearParams::default();
        let mut session = Session::default();
        assert!(spray(&params, &mut session));
        assert!(!wash_off(&mut session, false), "dry land");
        assert_eq!(session.masked_for, 30.0);
        assert!(wash_off(&mut session, true));
        assert_eq!(session.masked_for, 0.0);
        assert_eq!(mask_scale(&params, &session), 1.0);
        assert_eq!(sprays_left(&params, &session), 19, "the spray is spent");
        assert!(!wash_off(&mut session, true), "nothing left to wash");
    }

    /// The mask shortens the scent through the one function every reader
    /// of it uses: a quarter as far, at every wind.
    #[test]
    fn a_masked_hunter_carries_a_quarter_as_far() {
        use crate::perception::hunter_scent_range;
        use crate::world::wind::WindParams;
        let wind = WindParams::default();
        let params = GearParams::default();
        let perks = crate::perks::ActivePerks::default();
        let mut session = Session::default();
        for speed in [wind.inland_speed, wind.shore_speed, wind.mountain_speed] {
            let open = hunter_scent_range(&wind, speed, &perks, mask_scale(&params, &session));
            assert_eq!(open, wind.scent_range(speed));
            session.masked_for = 5.0;
            let masked = hunter_scent_range(&wind, speed, &perks, mask_scale(&params, &session));
            assert!(
                (masked - open * 0.25).abs() < 1e-3,
                "{speed} m/s: {masked} of {open}"
            );
            session.masked_for = 0.0;
        }
    }

    /// 8× through the binoculars: the field's tangent an eighth of the
    /// plain view's at full raise, the plain view at none.
    #[test]
    fn the_binoculars_magnify_eight_times() {
        let params = GearParams::default();
        let sights = SightParams::default();
        let base = sights.base_fov_degrees.to_radians();
        assert!((binocular_fov(&params, &sights, 0.0) - base).abs() < 1e-6);
        let full = binocular_fov(&params, &sights, 1.0);
        let magnification = (base * 0.5).tan() / (full * 0.5).tan();
        assert!((magnification - 8.0).abs() < 1e-3, "{magnification}");
    }

    /// The lenses' mask: clear in the middle of each lens and where they
    /// overlap, black in the corners and above the join, darker towards
    /// each rim.
    #[test]
    fn the_lenses_are_two_round_fields_in_black() {
        let (width, height) = (160, 100);
        let mask = binocular_mask(width, height, 0.2);
        let alpha = |x: u32, y: u32| mask[((y * width + x) * 4 + 3) as usize];
        assert_eq!(alpha(50, 50), 0, "the left lens");
        assert_eq!(alpha(110, 50), 0, "the right lens");
        assert_eq!(alpha(80, 50), 0, "where they overlap");
        assert_eq!(alpha(0, 0), 255, "a corner");
        assert_eq!(alpha(80, 1), 255, "above the join");
        assert!(alpha(50, 2) > alpha(50, 8), "darker towards the rim");
    }

    /// The readout: metres and a bearing, or dashes for no reading.
    #[test]
    fn the_rangefinder_reads_metres_and_a_bearing() {
        assert_eq!(
            readout(Some((143.4, Ranged::Animal)), 214.0),
            "RANGE  143 m     BRG 214 SW"
        );
        assert_eq!(readout(None, -10.0), "RANGE  --- m     BRG 350 N");
    }

    /// The rangefinder over the real island: the ground where the line
    /// meets it, an animal standing in the way nearer, its distance to the
    /// animal's flank, and nothing at all into the sky.
    #[test]
    fn the_rangefinder_reads_the_first_thing_in_the_way() {
        let field = Heightfield::generate(&crate::world::heightfield::TerrainParams::default());
        let compounds = crate::world::compound::Compounds::default();
        let (trees, cover) = (Trees::default(), Cover::default());
        let solid = Solid {
            field: &field,
            compounds: &compounds,
            trees: &trees,
            cover: &cover,
        };
        let stand = field.find_drop_zone();
        let eye = stand + Vec3::Y * 1.75;
        // Down at the ground eight metres off.
        let ground = Vec3::new(
            stand.x + 8.0,
            field.height_at(stand.x + 8.0, stand.z),
            stand.z,
        );
        let dir = (ground - eye).normalize();
        let (metres, what) = range_along(&solid, eye, dir, 1000.0, &[]).expect("the ground");
        assert_eq!(what, Ranged::Ground);
        assert!((metres - ground.distance(eye)).abs() < 0.6, "{metres}");
        // Into the sky.
        assert_eq!(range_along(&solid, eye, Vec3::Y, 1000.0, &[]), None);
        // An animal broadside forty metres up in the air ahead, read off its
        // flank — the drawn body, not the root.
        let species = Species::triceratops();
        let at = eye + Vec3::X * 40.0 + Vec3::Y * 300.0;
        let body = crate::weapons::aim_point(crate::weapons::Region::Body, at, 0.0, 0.0, &species);
        let from = body - Vec3::X * 40.0;
        let (metres, what) =
            range_along(&solid, from, Vec3::X, 1000.0, &[(at, 0.0, 0.0, &species)])
                .expect("the animal");
        assert_eq!(what, Ranged::Animal);
        let flank =
            40.0 - species.body_radius * crate::creatures::hit_width(crate::creatures::Part::Torso);
        assert!((metres - flank).abs() < 0.3, "{metres} against {flank}");
    }
}
