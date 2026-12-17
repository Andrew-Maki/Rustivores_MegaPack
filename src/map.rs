//! The corner minimap, and the radar assist that turns it into a tutor.
//!
//! DESIGN.md specifies both, and Andrew settled the open parts on 2026-12-04:
//!
//! * **The map turns with the hunter** — up is the way you are facing — and
//!   shows ~600 m around you, with `M` to see the whole island.
//! * **It shows every animal for now.** DESIGN.md ties contacts to detection
//!   gear, and there is no gear yet; when there is, this is where fidelity
//!   gets earned.
//! * **The radar assist** (`F2`, off by default, saved) shows what the animals
//!   *know*: each one ringed by whether it sees, smells or hears you, your
//!   noise as a circle, and your scent as a trail of dots down the wind. That
//!   is DESIGN.md's point about it — a struggling player's question is "why
//!   does everything run from me", and this answers it. It is an
//!   accessibility setting: trophies count normally with it on.
//!
//! Bevy UI, not egui — shipped UI is Bevy UI (item 33). The island is a
//! texture painted once from the heightfield, the one authority on the
//! ground, so the map cannot disagree with the terrain.

use std::fs;
use std::path::PathBuf;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use serde::{Deserialize, Serialize};

use crate::creatures::behaviour::Temperament;
use crate::creatures::{Body, Creature, Species};
use crate::perception::{HunterSignals, Senses};
use crate::player::{Player, UiFocus};
use crate::session::{Obelisk, Session};
use crate::world::heightfield::{Heightfield, SEA_LEVEL, Surface, TerrainParams, WORLD_SIZE};
use crate::world::terrain::DropZone;
use crate::world::wind::Wind;

/// The map's settings. Saved to their own small file rather than with the dev
/// panel's tuning, because the radar assist is a player's choice and must
/// survive a restart without saving whatever sliders happen to be moved.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapParams {
    /// Off by default, per DESIGN.md.
    pub radar_assist: bool,
    /// The map's size on screen, in pixels.
    pub size: f32,
    /// How much island the local view spans, in metres.
    pub local_metres: f32,
}

impl Default for MapParams {
    fn default() -> Self {
        Self {
            radar_assist: false,
            size: 230.0,
            local_metres: 600.0,
        }
    }
}

const ASSISTS_FILE: &str = "userdata/assists.ron";

impl MapParams {
    fn load() -> Self {
        fs::read_to_string(ASSISTS_FILE)
            .ok()
            .and_then(|text| ron::from_str(text.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default()
    }

    /// Written by `F2` and by the dev panel, so both leave the same file.
    pub fn save(&self) {
        let path = PathBuf::from(ASSISTS_FILE);
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        match ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()) {
            Ok(text) => {
                if let Err(err) = fs::write(&path, text) {
                    warn!("Could not save {ASSISTS_FILE}: {err}");
                }
            }
            Err(err) => warn!("Could not save {ASSISTS_FILE}: {err}"),
        }
    }
}

/// Which view the map is in.
#[derive(Resource, Default)]
pub struct MapView {
    pub whole_island: bool,
    island: Handle<Image>,
    /// The drop zone the island texture was painted for, so a new island gets
    /// a new texture.
    painted_for: Option<Vec3>,
}

#[derive(Component)]
struct MapFrame;
#[derive(Component)]
struct MapPivot;
#[derive(Component)]
struct MapIsland;
#[derive(Component)]
struct MapMark(usize);
#[derive(Component)]
struct NoiseRing;

/// How many markers the map can show at once: animals, bodies, the obelisk
/// and the radar's scent trail.
const MARKS: usize = 72;
/// Texture resolution for the whole island.
const PAINT: u32 = 512;

pub struct MapPlugin;

impl Plugin for MapPlugin {
    fn build(&self, app: &mut App) {
        let mut params = MapParams::load();
        // `--radar` turns the assist on for this run without saving it, so a
        // screenshot can show it without changing anyone's settings.
        if std::env::args().any(|arg| arg == "--radar") {
            params.radar_assist = true;
        }
        app.insert_resource(params)
            .insert_resource(MapView {
                // `--map island` starts in the whole-island view, which is how
                // a screenshot checks the map turns the right way: the
                // volcano the camera is facing has to be straight up.
                whole_island: std::env::args()
                    .collect::<Vec<_>>()
                    .windows(2)
                    .any(|pair| pair[0] == "--map" && pair[1] == "island"),
                ..default()
            })
            .add_systems(Startup, build_the_map)
            .add_systems(Update, (toggle, paint_the_island, draw_the_map).chain());
    }
}

/// The compass bearing a forward vector points along, in radians clockwise
/// from north — the project compass: north +Z, east +X, `(sin, cos)`.
pub fn facing_bearing(forward: Vec3) -> f32 {
    forward.x.atan2(forward.z)
}

/// Colour of one point of island, as the map shows it.
///
/// Public and pure so a test can check the map tells water from land the way
/// the heightfield does.
pub fn map_colour(field: &Heightfield, terrain: &TerrainParams, x: f32, z: f32) -> [u8; 4] {
    let height = field.height_at(x, z);
    let rgb = if height <= SEA_LEVEL {
        // Deeper is darker, so the shelf the hunter can wade on reads apart
        // from water over their head.
        let depth = ((SEA_LEVEL - height) / 20.0).clamp(0.0, 1.0);
        Vec3::new(0.18, 0.36, 0.52).lerp(Vec3::new(0.05, 0.12, 0.25), depth)
    } else {
        let base = match field.surface_at_world(x, z, terrain) {
            Surface::Sand => Vec3::new(0.72, 0.66, 0.48),
            Surface::Grass => Vec3::new(0.36, 0.50, 0.26),
            Surface::Forest => Vec3::new(0.20, 0.36, 0.18),
            Surface::Rock => Vec3::new(0.50, 0.49, 0.46),
            // Snow reads as snow, or the glacier's map is one grey smear of
            // rock and snowfield.
            Surface::Alpine => Vec3::new(0.86, 0.88, 0.91),
            Surface::Tundra => Vec3::new(0.58, 0.56, 0.46),
            Surface::Basalt => Vec3::new(0.22, 0.21, 0.22),
            Surface::Lava => Vec3::new(0.95, 0.35, 0.08),
            Surface::Seabed => Vec3::new(0.30, 0.40, 0.45),
            Surface::Redrock => Vec3::new(0.66, 0.30, 0.18),
            Surface::Hardpan => Vec3::new(0.72, 0.52, 0.33),
            Surface::Wash => Vec3::new(0.82, 0.72, 0.56),
        };
        // Hill-shading from the north-west, so ridges and valleys — the
        // ground the whole wind mechanic is read off — show as shape.
        let normal = field.normal_at(x, z);
        let light = Vec3::new(-0.5, 0.7, 0.5).normalize();
        let shade = 0.55 + 0.6 * normal.dot(light).max(0.0);
        base * shade
    };
    let rgb = rgb.clamp(Vec3::ZERO, Vec3::ONE) * 255.0;
    [rgb.x as u8, rgb.y as u8, rgb.z as u8, 255]
}

/// The frame, the rotating pivot inside it, the island image, a pool of
/// markers, the hunter's arrow and the radar's noise ring.
fn build_the_map(
    mut commands: Commands,
    params: Res<MapParams>,
    mut images: ResMut<Assets<Image>>,
    mut view: ResMut<MapView>,
) {
    let image = Image::new_fill(
        Extent3d {
            width: PAINT,
            height: PAINT,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[20, 30, 40, 255],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    view.island = images.add(image);

    let size = params.size;
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(16.0),
                bottom: Val::Px(16.0),
                width: Val::Px(size),
                height: Val::Px(size),
                overflow: Overflow::clip(),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(Color::srgb(0.05, 0.1, 0.16)),
            BorderColor::all(Color::srgba(0.8, 0.9, 1.0, 0.6)),
            MapFrame,
        ))
        .with_children(|frame| {
            frame
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    UiTransform::IDENTITY,
                    MapPivot,
                ))
                .with_children(|pivot| {
                    pivot.spawn((
                        ImageNode::new(view.island.clone()),
                        Node {
                            position_type: PositionType::Absolute,
                            ..default()
                        },
                        MapIsland,
                    ));
                    for index in 0..MARKS {
                        pivot.spawn((
                            Node {
                                position_type: PositionType::Absolute,
                                border: UiRect::all(Val::Px(2.0)),
                                border_radius: BorderRadius::MAX,
                                ..default()
                            },
                            BackgroundColor(Color::WHITE),
                            BorderColor::all(Color::NONE),
                            Visibility::Hidden,
                            MapMark(index),
                        ));
                    }
                });
            // The hunter: fixed at the centre, pointing up, because the map
            // turns rather than the arrow.
            let centre = size * 0.5 - 2.0;
            frame.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(centre - 4.0),
                    top: Val::Px(centre - 4.0),
                    width: Val::Px(8.0),
                    height: Val::Px(8.0),
                    border_radius: BorderRadius::MAX,
                    ..default()
                },
                BackgroundColor(Color::WHITE),
            ));
            frame.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(centre - 1.0),
                    top: Val::Px(centre - 16.0),
                    width: Val::Px(2.0),
                    height: Val::Px(12.0),
                    ..default()
                },
                BackgroundColor(Color::WHITE),
            ));
            frame.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::MAX,
                    ..default()
                },
                BorderColor::all(Color::srgba(1.0, 0.95, 0.5, 0.8)),
                Visibility::Hidden,
                NoiseRing,
            ));
        });
}

/// `M` for the whole island, `F2` for the radar assist.
fn toggle(
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<UiFocus>,
    mut params: ResMut<MapParams>,
    mut view: ResMut<MapView>,
) {
    if focus.keyboard {
        return;
    }
    if keys.just_pressed(KeyCode::KeyM) {
        view.whole_island = !view.whole_island;
    }
    if keys.just_pressed(KeyCode::F2) {
        params.radar_assist = !params.radar_assist;
        params.save();
        info!(
            "Radar assist {}",
            if params.radar_assist { "on" } else { "off" }
        );
    }
}

/// Paint the island texture, once per island.
fn paint_the_island(
    field: Res<Heightfield>,
    terrain: Res<TerrainParams>,
    drop_zone: Res<DropZone>,
    mut view: ResMut<MapView>,
    mut images: ResMut<Assets<Image>>,
) {
    if view.painted_for == Some(drop_zone.0) {
        return;
    }
    view.painted_for = Some(drop_zone.0);
    let Some(mut image) = images.get_mut(&view.island) else {
        return;
    };
    let mut data = Vec::with_capacity((PAINT * PAINT * 4) as usize);
    for row in 0..PAINT {
        // Row 0 is north: +Z.
        let z = WORLD_SIZE * 0.5 - (row as f32 + 0.5) / PAINT as f32 * WORLD_SIZE;
        for column in 0..PAINT {
            let x = -WORLD_SIZE * 0.5 + (column as f32 + 0.5) / PAINT as f32 * WORLD_SIZE;
            data.extend_from_slice(&map_colour(&field, &terrain, x, z));
        }
    }
    image.data = Some(data);
}

/// One thing to put on the map.
struct Mark {
    at: Vec2,
    size: f32,
    fill: Color,
    ring: Color,
    /// Square rather than round, and held at the rim of the map rather than
    /// lost off it: the obelisk. It is the one place the hunter must always be
    /// able to find, and the local view is 600 m across — so when it is out
    /// of range it sits on the edge pointing home.
    beacon: bool,
    /// Square, but not held at the rim: a compound's walls.
    square: bool,
}

/// The island picture's node, kept apart from the markers and the noise ring.
type IslandNode = (With<MapIsland>, Without<MapMark>, Without<NoiseRing>);
/// Everything a marker in the pool needs changed each frame.
type MarkParts<'a> = (
    &'a MapMark,
    &'a mut Node,
    &'a mut BackgroundColor,
    &'a mut BorderColor,
    &'a mut Visibility,
);
/// The noise ring, kept apart from the island and the markers.
type RingNode = (With<NoiseRing>, Without<MapIsland>, Without<MapMark>);

/// Turn the map, slide the island under the hunter, and place the markers.
#[expect(
    clippy::too_many_arguments,
    reason = "the map draws the hunter, every animal and body, the obelisk, the \
              compounds, the wind and what the animals know, at the view's scale"
)]
fn draw_the_map(
    params: Res<MapParams>,
    view: Res<MapView>,
    signals: Res<HunterSignals>,
    wind: Res<Wind>,
    session: Res<Session>,
    compounds: Res<crate::world::compound::Compounds>,
    player: Single<(&Transform, &Player)>,
    animals: Query<(&Transform, &Species, &Senses), With<Creature>>,
    bodies: Query<&Transform, With<Body>>,
    obelisk: Query<&Transform, With<Obelisk>>,
    mut pivot: Single<&mut UiTransform, With<MapPivot>>,
    mut island: Single<&mut Node, IslandNode>,
    mut marks: Query<MarkParts, (Without<MapIsland>, Without<NoiseRing>)>,
    ring: Single<(&mut Node, &mut Visibility), RingNode>,
) {
    let (transform, _) = *player;
    let size = params.size;
    let centre = size * 0.5;
    let metres = if view.whole_island {
        WORLD_SIZE
    } else {
        params.local_metres
    };
    let per_pixel = metres / size;
    let here = transform.translation.xz();

    // Up is the way the hunter faces — read off the camera's own forward
    // vector rather than the controller's yaw, so it is right however the
    // camera was pointed. Turning that bearing to the top of the map is a turn
    // the other way by the same amount.
    let bearing = facing_bearing(*transform.forward());
    pivot.rotation = Rot2::radians(-bearing);

    // The island, placed so the hunter is at the centre. North is the top of
    // the texture.
    let width = WORLD_SIZE / per_pixel;
    island.width = Val::Px(width);
    island.height = Val::Px(width);
    island.left = Val::Px(centre + (-WORLD_SIZE * 0.5 - here.x) / per_pixel);
    island.top = Val::Px(centre - (WORLD_SIZE * 0.5 - here.y) / per_pixel);

    let radar = params.radar_assist;
    let mut list: Vec<Mark> = Vec::new();
    // The compounds, first so everything else draws over them: the walls as
    // a square to scale, and the gate as a dot, green while there is a gap
    // in it and red while it is shut. DESIGN.md's minimap shows "compound
    // locations"; the gate is what a hunter running for one needs to know.
    for site in &compounds.sites {
        list.push(Mark {
            at: site.centre,
            size: (site.half * 2.0 / per_pixel).max(6.0),
            fill: Color::NONE,
            ring: Color::srgb(0.95, 0.86, 0.62),
            beacon: false,
            square: true,
        });
        list.push(Mark {
            at: site.gate.centre,
            size: 5.0,
            fill: if site.gate.gap() > 0.0 {
                Color::srgb(0.35, 0.95, 0.4)
            } else {
                Color::srgb(0.95, 0.3, 0.25)
            },
            ring: Color::NONE,
            beacon: false,
            square: false,
        });
    }
    for body in &bodies {
        list.push(Mark {
            at: body.translation.xz(),
            size: 5.0,
            fill: Color::srgb(0.25, 0.2, 0.2),
            ring: Color::NONE,
            beacon: false,
            square: false,
        });
    }
    for (at, species, senses) in &animals {
        let fill = if species.temperament == Temperament::Dangerous {
            Color::srgb(0.95, 0.25, 0.2)
        } else {
            Color::srgb(0.9, 0.82, 0.55)
        };
        // What it knows about the hunter: the tutor's whole message.
        let ring = if !radar || session.over() {
            Color::NONE
        } else if senses.sees {
            Color::WHITE
        } else if senses.smells {
            Color::srgb(1.0, 0.55, 0.1)
        } else if senses.hears {
            Color::srgb(1.0, 0.95, 0.3)
        } else {
            Color::NONE
        };
        list.push(Mark {
            at: at.translation.xz(),
            size: if species.temperament == Temperament::Dangerous {
                8.0
            } else {
                6.0
            },
            fill,
            ring,
            beacon: false,
            square: false,
        });
    }
    // The radar's scent trail: where the hunter is being carried on the wind,
    // out to the range the wind where they stand gives it.
    if radar && signals.present {
        let flow = wind.flow();
        for step in 1..=6 {
            list.push(Mark {
                at: here + flow * signals.scent_range * step as f32 / 6.0,
                size: 4.0,
                fill: Color::srgba(1.0, 0.6, 0.2, 0.7),
                ring: Color::NONE,
                beacon: false,
                square: false,
            });
        }
    }
    // Its own slot, the last in the pool: always shown however crowded the
    // island gets, and drawn over everything because later UI siblings draw
    // on top.
    let beacon = obelisk.single().ok().map(|obelisk| Mark {
        at: obelisk.translation.xz(),
        size: 12.0,
        fill: Color::srgb(0.3, 0.95, 1.0),
        ring: Color::WHITE,
        beacon: true,
        square: false,
    });

    for (mark, mut node, mut fill, mut border, mut visibility) in &mut marks {
        let item = if mark.0 == MARKS - 1 {
            beacon.as_ref()
        } else {
            list.get(mark.0)
        };
        let Some(item) = item else {
            *visibility = Visibility::Hidden;
            continue;
        };
        let mut offset = (item.at - here) / per_pixel;
        if item.beacon {
            // Held inside a circle rather than the square frame, because the
            // map turns and a circle is what stays inside the frame at every
            // angle.
            offset = offset.clamp_length_max(centre - item.size);
        }
        node.left = Val::Px(centre + offset.x - item.size * 0.5);
        node.top = Val::Px(centre - offset.y - item.size * 0.5);
        node.width = Val::Px(item.size);
        node.height = Val::Px(item.size);
        node.border_radius = if item.beacon || item.square {
            BorderRadius::ZERO
        } else {
            BorderRadius::MAX
        };
        fill.0 = item.fill;
        *border = BorderColor::all(item.ring);
        *visibility = Visibility::Inherited;
    }

    // The noise ring: how far moving like this carries, right now.
    let (mut node, mut visibility) = ring.into_inner();
    let radius = signals.noise_radius / per_pixel;
    if radar && radius > 1.0 {
        node.left = Val::Px(centre - radius);
        node.top = Val::Px(centre - radius);
        node.width = Val::Px(radius * 2.0);
        node.height = Val::Px(radius * 2.0);
        *visibility = Visibility::Inherited;
    } else {
        *visibility = Visibility::Hidden;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bearing agrees with the project compass, which is the one thing a
    /// rotating map must not get backwards: a map that turns the wrong way is
    /// right when facing north or south and a mirror image the rest of the
    /// time.
    #[test]
    fn facing_bearing_uses_the_project_compass() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(close(facing_bearing(Vec3::Z), 0.0), "north");
        assert!(
            close(facing_bearing(Vec3::X), std::f32::consts::FRAC_PI_2),
            "east"
        );
        assert!(
            close(facing_bearing(-Vec3::Z).abs(), std::f32::consts::PI),
            "south"
        );
        let east = crate::world::wind::heading_vector(std::f32::consts::FRAC_PI_2);
        assert!(close(
            facing_bearing(Vec3::new(east.x, 0.0, east.y)),
            std::f32::consts::FRAC_PI_2
        ));
    }

    /// The map tells sea from land exactly where the heightfield does, since
    /// a hunter reading the coast off the map and walking into the sea would
    /// be reading a lie.
    #[test]
    fn the_map_shows_water_where_the_ground_is_under_the_sea() {
        let terrain = TerrainParams::default();
        let field = Heightfield::generate(&terrain);
        let mut checked = 0;
        for i in -10..=10 {
            for j in -10..=10 {
                let (x, z) = (i as f32 * 140.0, j as f32 * 140.0);
                let [r, g, b, _] = map_colour(&field, &terrain, x, z);
                let blue = b > r && b > g;
                let wet = field.height_at(x, z) <= SEA_LEVEL;
                if wet {
                    assert!(blue, "water at {x}, {z} drawn as {r},{g},{b}");
                }
                checked += 1;
            }
        }
        assert!(checked > 400);
    }
}
