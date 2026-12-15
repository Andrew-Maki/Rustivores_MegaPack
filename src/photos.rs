//! Photographs of the hunt.
//!
//! Andrew, 2026-12-15: "photograph is captured upon the trophy capture or
//! kill", and "photo is screen shot of the kill/capture site". So every animal
//! the hunter takes — a capture, or a kill (one of their rounds, or a wound
//! they gave it that it bled out from) — is photographed where it fell: a
//! camera is set a few metres off, side-on to the body at a hunter's eye
//! height, looking at it, and a picture of the site is taken a few frames
//! later, once the body is down. No HUD is in it: the camera draws into an
//! image of its own, which is what lets the summary and the trophy room show
//! it.
//!
//! * **Saved** to `userdata/photos/<hunter>/`, named for when and what
//!   (`userdata/screenshots/photos/` on an unattended run, which must not
//!   write into the player's photographs).
//! * **On the summary**: the hunt's photographs, the latest four.
//! * **In the trophy room**: each trophy keeps the photograph of its taking
//!   ([`crate::profile::Trophy::photo`]) — a cull's, the photograph of the last
//!   of the species — shown beside its mount.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy::asset::RenderAssetUsages;
use bevy::camera::{Exposure, RenderTarget};
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

use crate::creatures::{Body, Species};
use crate::profile::{Profile, ProfilePath};
use crate::session::Session;
use crate::world::WorldEntity;
use crate::world::compound::Compounds;
use crate::world::foliage::{Cover, Trees};
use crate::world::heightfield::Heightfield;

/// How the animal was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    Kill,
    Capture,
}

impl Taken {
    pub fn name(self) -> &'static str {
        match self {
            Taken::Kill => "killed",
            Taken::Capture => "captured",
        }
    }
}

/// One photograph.
#[derive(Clone, Debug)]
pub struct Photo {
    pub species: String,
    pub taken: Taken,
    /// Where it is saved, from the working directory.
    pub file: String,
    /// The picture itself, drawn by its camera.
    pub image: Handle<Image>,
    /// How far into the hunt, seconds.
    pub hunt_seconds: f32,
}

/// The photographs' numbers.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct PhotoParams {
    pub width: u32,
    pub height: u32,
    pub fov_degrees: f32,
    /// Frames between the camera going up and the picture: long enough for
    /// the body to be laid down and the view drawn.
    pub settle_frames: u32,
    /// How far off the body the camera stands, as a share of the animal's
    /// length, within these bounds, metres.
    pub distance_share: f32,
    pub nearest: f32,
    pub furthest: f32,
    /// The camera's height above the ground under it: a hunter's eye.
    pub eye_height: f32,
}

impl Default for PhotoParams {
    fn default() -> Self {
        Self {
            width: 640,
            height: 360,
            fov_degrees: 50.0,
            settle_frames: 6,
            distance_share: 0.8,
            nearest: 4.0,
            furthest: 20.0,
            eye_height: 1.7,
        }
    }
}

/// The camera that takes a photograph. Kept out of the systems that follow
/// the hunter's camera.
#[derive(Component)]
pub struct PhotoCamera;

/// A photograph being taken.
struct Pending {
    animal: Entity,
    photo: usize,
    frames: u32,
    camera: Option<Entity>,
}

#[derive(Resource, Default)]
struct Darkroom {
    pending: Vec<Pending>,
    /// Photographs taken this run, for names that cannot collide.
    counter: u32,
}

/// The trophies' photographs, read from disk for the trophy room.
#[derive(Resource, Default)]
pub struct Album {
    pub loaded: HashMap<String, Handle<Image>>,
    /// Files tried and not there yet, and when they were last tried.
    tried: HashMap<String, f32>,
}

pub struct PhotosPlugin;

impl Plugin for PhotosPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PhotoParams>()
            .init_resource::<Darkroom>()
            .init_resource::<Album>()
            .add_systems(PostStartup, warm_up)
            .add_systems(
                Update,
                (
                    cool_down,
                    (notice_the_fallen, take_the_photographs, develop_the_album)
                        .chain()
                        .after(crate::creatures::Deciding),
                ),
            );
    }
}

/// A camera drawing into a postage stamp for the first seconds of a run,
/// so the pipelines a photograph's camera needs are built before the first
/// photograph wants them. New pipelines compile in the background and what
/// they draw is skipped until they are ready, so without this the first kill
/// of a run was photographed as an empty sky.
#[derive(Component)]
struct WarmUp {
    left: f32,
}

fn warm_up(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    drop_zone: Res<crate::world::terrain::DropZone>,
) {
    let image = images.add(Image::new_target_texture(
        64,
        36,
        TextureFormat::Bgra8UnormSrgb,
        None,
    ));
    let eye = drop_zone.0 + Vec3::Y * 1.75;
    commands.spawn((
        Camera3d::default(),
        Camera {
            order: -11,
            ..default()
        },
        RenderTarget::Image(image.into()),
        Exposure::SUNLIGHT,
        Transform::from_translation(eye).looking_at(eye + Vec3::new(0.0, -0.2, -1.0), Vec3::Y),
        PhotoCamera,
        WarmUp { left: 6.0 },
        Name::new("Photo camera, warming up"),
    ));
}

fn cool_down(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut cameras: Query<(Entity, &mut WarmUp)>,
) {
    for (entity, mut warm) in &mut cameras {
        warm.left -= time.delta_secs();
        if warm.left <= 0.0 {
            commands.entity(entity).despawn();
        }
    }
}

/// Where this hunter's photographs go: their own folder, or the
/// screenshots' on an unattended run.
pub fn photo_dir(path: &ProfilePath) -> PathBuf {
    match path.0.as_ref().and_then(|it| it.file_stem()) {
        Some(stem) => Path::new("userdata/photos").join(stem),
        None => PathBuf::from("userdata/screenshots/photos"),
    }
}

/// A photograph's file name: when, which, and what.
pub fn photo_name(taken_at: u64, counter: u32, species: &str, taken: Taken) -> String {
    let what: String = species
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    format!("{taken_at}-{counter:03}-{what}-{}.png", taken.name())
}

/// Where the camera stands for an animal down at `body`, and what it looks
/// at: side-on to it, `distance` off, a hunter's eye above the ground — the
/// first of four places round it with a clear view, by `clear`. A body lies
/// with its torso running forward from its root, so the middle of it is
/// half a body forward of where it lies.
pub fn vantage(
    body: &Transform,
    species: &Species,
    field: &Heightfield,
    params: &PhotoParams,
    clear: impl Fn(Vec3, Vec3) -> bool,
) -> (Vec3, Vec3) {
    let forward = (body.rotation * Vec3::Z).with_y(0.0).normalize_or(Vec3::Z);
    let middle = body.translation + forward * species.body_length * 0.5;
    let target = middle + Vec3::Y * species.body_radius * 0.4;
    let distance =
        (species.total_length() * params.distance_share).clamp(params.nearest, params.furthest);
    let side = forward.cross(Vec3::Y).normalize_or(Vec3::X);
    let quarter = |turn: f32| Quat::from_rotation_y(turn) * side;
    let places: Vec<Vec3> = [side, -side, quarter(0.6), -quarter(-0.6)]
        .iter()
        .map(|dir| {
            let at = middle + *dir * distance;
            Vec3::new(
                at.x,
                field.height_at(at.x, at.z).max(0.0) + params.eye_height,
                at.z,
            )
        })
        .collect();
    let eye = places
        .iter()
        .copied()
        .find(|eye| clear(*eye, target))
        .unwrap_or(places[0]);
    (eye, target)
}

/// Every animal the hunter has just taken: a capture, or a kill left
/// unclaimed — the hunter's, which a predator has not yet made its carcass.
/// A predator's own kill is claimed from the moment it dies.
fn notice_the_fallen(
    fallen: Query<(Entity, &Species, &Body), Added<Body>>,
    params: Res<PhotoParams>,
    path: Res<ProfilePath>,
    mut session: ResMut<Session>,
    mut darkroom: ResMut<Darkroom>,
    mut images: ResMut<Assets<Image>>,
) {
    for (entity, species, body) in &fallen {
        let taken = if body.captured {
            Taken::Capture
        } else if !body.claimed {
            Taken::Kill
        } else {
            continue;
        };
        darkroom.counter += 1;
        let taken_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |it| it.as_secs());
        let file =
            photo_dir(&path).join(photo_name(taken_at, darkroom.counter, &species.name, taken));
        let image = images.add(Image::new_target_texture(
            params.width.max(16),
            params.height.max(16),
            TextureFormat::Bgra8UnormSrgb,
            None,
        ));
        let hunt_seconds = session.elapsed;
        session.photos.push(Photo {
            species: species.name.clone(),
            taken,
            file: file.to_string_lossy().replace('\\', "/"),
            image,
            hunt_seconds,
        });
        darkroom.pending.push(Pending {
            animal: entity,
            photo: session.photos.len() - 1,
            frames: 0,
            camera: None,
        });
    }
}

/// The photographs under way: the camera put up at the site, the picture
/// taken once it has settled and saved, the trophy given it, and the camera
/// taken down.
#[expect(
    clippy::too_many_arguments,
    reason = "a photograph reads the body, the ground and what could block the \
              view, puts up a camera, and saves the picture and the profile"
)]
fn take_the_photographs(
    mut commands: Commands,
    params: Res<PhotoParams>,
    mut darkroom: ResMut<Darkroom>,
    session: Res<Session>,
    bodies: Query<(&Transform, &Species), With<Body>>,
    field: Res<Heightfield>,
    blockers: (Res<Trees>, Res<Cover>, Res<Compounds>),
    path: Res<ProfilePath>,
    mut profile: ResMut<Profile>,
) {
    let (trees, cover, compounds) = blockers;
    let settle = params.settle_frames.max(2);
    let mut done = Vec::new();
    for (index, pending) in darkroom.pending.iter_mut().enumerate() {
        pending.frames += 1;
        let Some(photo) = session.photos.get(pending.photo) else {
            done.push(index);
            continue;
        };
        if pending.frames == 2 {
            let Ok((body, species)) = bodies.get(pending.animal) else {
                done.push(index);
                continue;
            };
            let clear = |eye: Vec3, target: Vec3| {
                crate::perception::line_of_sight_clear(&field, eye, target, 1.0)
                    && !trees.hides(eye, target, 0.0, None)
                    && !cover.rock_hides(eye, target, 0.0)
                    && !compounds.sight_blocked(eye, target)
            };
            let (eye, target) = vantage(body, species, &field, &params, clear);
            let camera = commands
                .spawn((
                    Camera3d::default(),
                    Camera {
                        order: -10,
                        ..default()
                    },
                    RenderTarget::Image(photo.image.clone().into()),
                    Exposure::SUNLIGHT,
                    Projection::from(PerspectiveProjection {
                        fov: params.fov_degrees.clamp(10.0, 120.0).to_radians(),
                        far: 4000.0,
                        ..default()
                    }),
                    Transform::from_translation(eye).looking_at(target, Vec3::Y),
                    PhotoCamera,
                    WorldEntity,
                    Name::new("Photo camera"),
                ))
                .id();
            pending.camera = Some(camera);
        } else if pending.frames == 2 + settle {
            if let Some(dir) = Path::new(&photo.file).parent() {
                std::fs::create_dir_all(dir).ok();
            }
            info!(
                "Photo: a {} {}, saved to {}",
                photo.species,
                photo.taken.name(),
                photo.file
            );
            commands
                .spawn(Screenshot::image(photo.image.clone()))
                .observe(save_to_disk(photo.file.clone()));
            // The trophy (or the cull) it is the photograph of: the latest of
            // its species taken within a few seconds of it with none yet.
            let near = |trophy: &crate::profile::Trophy| {
                trophy.species.name == photo.species
                    && trophy.photo.is_none()
                    && (trophy.hunt_seconds - photo.hunt_seconds).abs() < 20.0
            };
            let profile = &mut *profile;
            let record = match profile.trophies.iter_mut().rev().find(|it| near(it)) {
                Some(trophy) => Some(trophy),
                None => profile.culls.iter_mut().rev().find(|it| near(it)),
            };
            if let Some(record) = record {
                record.photo = Some(photo.file.clone());
                if let Some(at) = &path.0 {
                    match profile.write(at) {
                        Ok(()) => {
                            info!("Photo: kept with the {} in {}", photo.species, at.display())
                        }
                        Err(err) => error!("Photo: could not save {}: {err}", at.display()),
                    }
                }
            }
        } else if pending.frames >= 2 + settle + 4 {
            if let Some(camera) = pending.camera {
                commands.entity(camera).try_despawn();
            }
            done.push(index);
        }
    }
    for index in done.into_iter().rev() {
        let pending = darkroom.pending.swap_remove(index);
        if pending.frames < 2 + settle + 4
            && let Some(camera) = pending.camera
        {
            commands.entity(camera).try_despawn();
        }
    }
}

/// The trophy room's photographs, read from disk as they are wanted: this
/// hunt's straight from the pictures in hand, older ones from their files —
/// tried again now and then, since a picture just taken may still be being
/// written.
fn develop_the_album(
    time: Res<Time<Real>>,
    hub: Option<Res<crate::hub::Hub>>,
    profile: Res<Profile>,
    session: Res<Session>,
    mut album: ResMut<Album>,
    mut images: ResMut<Assets<Image>>,
) {
    if !hub.is_some_and(|it| it.open) {
        return;
    }
    let now = time.elapsed_secs();
    let wanted: HashSet<&String> = profile
        .trophies
        .iter()
        .filter_map(|it| it.photo.as_ref())
        .collect();
    for file in wanted {
        if album.loaded.contains_key(file) {
            continue;
        }
        if let Some(photo) = session.photos.iter().find(|it| it.file == *file) {
            album.loaded.insert(file.clone(), photo.image.clone());
            continue;
        }
        if album.tried.get(file).is_some_and(|at| now - at < 2.0) {
            continue;
        }
        album.tried.insert(file.clone(), now);
        let Ok(bytes) = std::fs::read(file) else {
            continue;
        };
        match Image::from_buffer(
            &bytes,
            ImageType::Extension("png"),
            CompressedImageFormats::NONE,
            true,
            ImageSampler::Default,
            RenderAssetUsages::default(),
        ) {
            Ok(image) => {
                album.loaded.insert(file.clone(), images.add(image));
            }
            Err(err) => warn!("Photo: {file} would not read: {err}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Named for when and what, folder by hunter, and the unattended run's
    /// kept apart.
    #[test]
    fn a_photograph_is_named_for_when_and_what() {
        assert_eq!(
            photo_name(1_797_300_000, 7, "Woolly mammoth", Taken::Capture),
            "1797300000-007-woolly-mammoth-captured.png"
        );
        let hunter = ProfilePath(Some(PathBuf::from("userdata/profiles/muldoon.ron")));
        assert_eq!(photo_dir(&hunter), Path::new("userdata/photos/muldoon"));
        assert_eq!(
            photo_dir(&ProfilePath(None)),
            Path::new("userdata/screenshots/photos")
        );
    }

    /// The camera stands side-on to the body, off its middle — half a body
    /// forward of where it lies — at a hunter's eye over the ground, looking
    /// at it; and it moves round to the far side when the near one is
    /// blocked.
    #[test]
    fn the_camera_frames_the_body_from_the_side() {
        let field = Heightfield::generate(&crate::world::heightfield::TerrainParams::default());
        let params = PhotoParams::default();
        let species = Species::stegosaurus();
        let ground = field.find_drop_zone();
        let body = Transform::from_translation(ground + Vec3::Y * 0.8)
            .with_rotation(Quat::from_rotation_y(0.0) * Quat::from_rotation_z(1.57));
        let (eye, target) = vantage(&body, &species, &field, &params, |_, _| true);
        let middle = body.translation + Vec3::Z * species.body_length * 0.5;
        assert!(
            target.xz().distance(middle.xz()) < 1e-3,
            "{target} against {middle}"
        );
        let off = eye.xz() - middle.xz();
        assert!(off.normalize().dot(Vec2::Y).abs() < 0.05, "side-on: {off}");
        let distance =
            (species.total_length() * params.distance_share).clamp(params.nearest, params.furthest);
        assert!((off.length() - distance).abs() < 1e-3);
        assert!((eye.y - field.height_at(eye.x, eye.z) - params.eye_height).abs() < 1e-3);
        let near = eye;
        let (far, _) = vantage(&body, &species, &field, &params, |eye, _| {
            eye.distance(near) > 1.0
        });
        assert!(
            (far.xz() - middle.xz()).dot(near.xz() - middle.xz()) < 0.0,
            "the far side"
        );
    }
}
