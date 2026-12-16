//! Trophy mounts: an animal rebuilt from its saved [`Species`], standing in
//! its rest pose on a plinth in the hub's trophy room.
//!
//! The same meshes and the same skeleton the island's animals are built from
//! ([`Parts`], [`skeleton`]), so a mount is the animal that was captured —
//! ornaments, coat, teeth and all — and a species tuned later still shows as
//! it was on the day. What a mount deliberately does **not** carry is any of
//! the living parts: no [`Creature`](super::Creature), no
//! [`Senses`](crate::perception::Senses), no `Behaviour`, `Body`, `Health`,
//! `Species`, `Joint` or `WorldEntity`. Every system that thinks, senses,
//! counts, calls, animates, shoots or rebuilds queries for one of those, so
//! none of them can see a mount, and a world rebuild does not take the room
//! down with the island.
//!
//! A child module of `creatures` so it can use the private builders without
//! making them public.

use std::collections::HashMap;

use bevy::camera::visibility::RenderLayers;
use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;

use super::{Hard, Part, Parts, Species, body, body_rotation, hide_colour, skeleton, skin};

/// The shared materials and textures mounts are made of, kept between visits
/// to the room so a scale texture is not regenerated every time.
#[derive(Resource, Default)]
pub struct MountMaterials {
    hard: Option<(Handle<StandardMaterial>, Handle<StandardMaterial>)>,
    textures: HashMap<skin::Pattern, Handle<Image>>,
}

/// A mount's meshes, built, and the box it fills.
pub struct Prepared {
    species: Species,
    parts: Parts,
    heading: f32,
    /// Corners of the box the animal fills, relative to its hips, unscaled,
    /// in the room's axes (it has already been turned to `heading`).
    pub min: Vec3,
    pub max: Vec3,
}

impl Prepared {
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    /// How high the hips ride above what the animal stands on: its leg
    /// length, exactly as on the island. Not the box's lowest point, which
    /// can be lower than the feet — a muskox's shag hangs past them — and
    /// would leave the animal standing on its fur.
    pub fn hips(&self) -> f32 {
        self.species.leg_length
    }

    /// The box the animal fills standing up: as wide and deep as
    /// [size](Self::size), and from its feet to its highest point.
    pub fn standing(&self) -> Vec3 {
        let size = self.size();
        Vec3::new(size.x, self.max.y + self.hips(), size.z)
    }
}

/// Build a species' meshes and measure the animal they make, turned to
/// `heading` (radians; 0 faces +Z). Measured from the real vertices in their
/// posed places, so the plinth fits what is drawn and the feet meet its top.
///
/// Must be called the frame the meshes are used: the body meshes are
/// render-world assets, and their vertices leave the main world once they
/// have been uploaded.
pub fn prepare(meshes: &mut Assets<Mesh>, species: &Species, heading: f32) -> Prepared {
    let skin = skin::Skin::new(species.pattern());
    let parts = Parts::build(meshes, species, &skin);
    let bones = skeleton(species);
    let root = body_rotation(heading, species.upright);

    let mut min = Vec3::splat(f32::MAX);
    let mut max = Vec3::splat(f32::MIN);
    let mut global: Vec<Mat4> = Vec::with_capacity(bones.len());
    for bone in &bones {
        let local = match bone.parent {
            None => Mat4::from_quat(root),
            Some(_) => Mat4::from_rotation_translation(bone.rest, bone.translation),
        };
        let at = match bone.parent {
            None => local,
            Some(parent) => global[parent] * local,
        };
        global.push(at);
        let mut worn = vec![mesh_for(&parts, bone.part)];
        if bone.part == Part::Head
            && let Some(teeth) = &parts.teeth
        {
            worn.push(teeth.clone());
        }
        let rides = rides_on(bone.part);
        worn.extend(
            parts
                .ornaments
                .iter()
                .filter(|(on, _, _)| Some(*on) == rides)
                .map(|(_, _, mesh)| mesh.clone()),
        );
        for handle in worn {
            let Some(VertexAttributeValues::Float32x3(points)) = meshes
                .get(&handle)
                .and_then(|mesh| mesh.attribute(Mesh::ATTRIBUTE_POSITION))
            else {
                continue;
            };
            for point in points {
                let p = at.transform_point3(Vec3::from_array(*point));
                min = min.min(p);
                max = max.max(p);
            }
        }
    }
    if min.x > max.x {
        // Nothing measurable: a box the size the species says it is.
        let half = Vec3::new(1.0, 0.0, 1.0) * species.total_length() * 0.5;
        min = -half - Vec3::Y * species.leg_length;
        max = half + Vec3::Y * species.body_radius * 2.0;
    }
    Prepared {
        species: species.clone(),
        parts,
        heading,
        min,
        max,
    }
}

fn mesh_for(parts: &Parts, part: Part) -> Handle<Mesh> {
    match part {
        Part::Torso => parts.torso.clone(),
        Part::Neck => parts.neck.clone(),
        Part::Head => parts.head.clone(),
        Part::Tail(segment) => parts.tail[segment].clone(),
        Part::Thigh => parts.thigh.clone(),
        Part::Shin => parts.shin.clone(),
        Part::Foot => parts.foot.clone(),
        Part::Arm => parts.arm.clone(),
    }
}

fn rides_on(part: Part) -> Option<body::OrnamentOn> {
    match part {
        Part::Head => Some(body::OrnamentOn::Head),
        Part::Torso => Some(body::OrnamentOn::Torso),
        Part::Tail(2) => Some(body::OrnamentOn::TailTip),
        _ => None,
    }
}

/// Spawn a prepared mount with its hips at `position`, scaled by `scale`,
/// every part of it on `layers` (render layers are not inherited by
/// children, so each part carries its own) and `marker` on the root.
/// Despawning the root takes the whole animal.
#[expect(
    clippy::too_many_arguments,
    reason = "a mount needs the three asset stores its parts and skin live in, \
              where it stands, how big, and which view sees it"
)]
pub fn spawn(
    commands: &mut Commands,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    cache: &mut MountMaterials,
    prepared: &Prepared,
    position: Vec3,
    scale: f32,
    layers: &RenderLayers,
    marker: impl Bundle,
) -> Entity {
    let species = &prepared.species;
    let parts = &prepared.parts;
    // The island's ivory and antler, as `maintain_herd` makes them.
    let (ivory, antler) = cache
        .hard
        .get_or_insert_with(|| {
            (
                materials.add(StandardMaterial {
                    base_color: Color::srgb(0.88, 0.84, 0.72),
                    emissive: LinearRgba::rgb(0.50, 0.46, 0.38),
                    perceptual_roughness: 0.55,
                    double_sided: true,
                    cull_mode: None,
                    ..default()
                }),
                materials.add(StandardMaterial {
                    base_color: Color::srgb(0.42, 0.33, 0.24),
                    perceptual_roughness: 0.75,
                    double_sided: true,
                    cull_mode: None,
                    ..default()
                }),
            )
        })
        .clone();
    let hard = Hard { ivory, antler };
    let pattern = species.pattern();
    let scales = cache
        .textures
        .entry(pattern)
        .or_insert_with(|| images.add(skin::scale_texture(pattern)))
        .clone();
    let hide = materials.add(StandardMaterial {
        base_color: hide_colour(species, 0),
        base_color_texture: Some(scales),
        perceptual_roughness: 0.80,
        ..default()
    });

    let bones = skeleton(species);
    let mut entities: Vec<Entity> = Vec::with_capacity(bones.len());
    for bone in &bones {
        let mesh = mesh_for(parts, bone.part);
        let entity = match bone.parent {
            None => commands
                .spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(hide.clone()),
                    Transform {
                        translation: position,
                        rotation: body_rotation(prepared.heading, species.upright),
                        scale: Vec3::splat(scale),
                    },
                    Visibility::default(),
                    layers.clone(),
                ))
                .id(),
            Some(parent) => commands
                .spawn((
                    ChildOf(entities[parent]),
                    Mesh3d(mesh),
                    MeshMaterial3d(hide.clone()),
                    Transform::from_translation(bone.translation).with_rotation(bone.rest),
                    layers.clone(),
                ))
                .id(),
        };
        if bone.part == Part::Head
            && let Some(teeth) = &parts.teeth
        {
            commands.spawn((
                ChildOf(entity),
                Mesh3d(teeth.clone()),
                MeshMaterial3d(hard.ivory.clone()),
                Transform::IDENTITY,
                layers.clone(),
            ));
        }
        let rides = rides_on(bone.part);
        for (on, material, mesh) in &parts.ornaments {
            if Some(*on) != rides {
                continue;
            }
            let material = match material {
                body::OrnamentMaterial::Hide => hide.clone(),
                body::OrnamentMaterial::Horn => hard.ivory.clone(),
                body::OrnamentMaterial::Antler => hard.antler.clone(),
            };
            commands.spawn((
                ChildOf(entity),
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material),
                Transform::IDENTITY,
                layers.clone(),
            ));
        }
        entities.push(entity);
    }
    commands.entity(entities[0]).insert(marker);
    entities[0]
}

/// How far along the torso a bite is taken, hips to shoulder: the belly and
/// ribs, where an animal feeding on a carcass starts.
const BITE_ALONG: f32 = 0.45;

/// A bite out of an animal: a wet red wound with a dark hollow in it on each
/// flank of the torso, children of `torso` (the root, whose mesh is the
/// torso) so they go wherever the animal does — lying on the island, or
/// standing on a plinth. Andrew, 2026-12-16: "a ruined recovery will just go
/// to the trophy room with a bite out of it." Each flank, because a jaw
/// closes from both sides, and because one side or the other always faces
/// the camera.
pub fn bite(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    torso: Entity,
    species: &Species,
    layers: Option<&RenderLayers>,
) {
    let r = species.body_radius;
    let flank = body::torso_radius(r, BITE_ALONG);
    let along = species.body_length * BITE_ALONG;
    let wound = materials.add(StandardMaterial {
        base_color: Color::srgb(0.46, 0.04, 0.03),
        perceptual_roughness: 0.3,
        ..default()
    });
    let hollow = materials.add(StandardMaterial {
        base_color: Color::srgb(0.1, 0.01, 0.01),
        perceptual_roughness: 0.9,
        ..default()
    });
    let ball = meshes.add(Sphere::new(1.0).mesh().uv(16, 10));
    for side in [-1.0f32, 1.0] {
        for (material, out, size) in [
            (wound.clone(), 0.9, Vec3::new(0.16, 0.42, 0.62)),
            (hollow.clone(), 0.97, Vec3::new(0.1, 0.27, 0.42)),
        ] {
            let mut part = commands.spawn((
                ChildOf(torso),
                Mesh3d(ball.clone()),
                MeshMaterial3d(material),
                Transform::from_xyz(side * flank * out, r * 0.12, along).with_scale(size * r),
            ));
            if let Some(layers) = layers {
                part.insert(layers.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mount's measured box is the animal's: as long as the species says
    /// it is from nose to tail (or as tall, standing up), reaching at least
    /// down to its feet a leg's length below the hips, which is where a
    /// mount stands on its plinth.
    #[test]
    fn a_mount_measures_as_the_animal_it_is() {
        let mut meshes = Assets::<Mesh>::default();
        for species in Species::island_pool()
            .into_iter()
            .chain(Species::glacier_pool())
        {
            let name = &species.name;
            // Facing +Z.
            let prepared = prepare(&mut meshes, &species, 0.0);
            let size = prepared.size();
            // The longest side is the animal's length, or its height for
            // one that stands up.
            assert!(
                size.max_element() > species.body_length * 0.9
                    && size.max_element() < species.total_length() * 1.6 + 3.0,
                "{name}: {size} against {:.1} m nose to tail",
                species.total_length()
            );
            assert!(
                -prepared.min.y > species.leg_length * 0.8,
                "{name}: lowest point {:.2} m below the hips, legs {:.2} m",
                -prepared.min.y,
                species.leg_length
            );
            assert!(prepared.standing().y > species.leg_length, "{name}");
            assert!(prepared.max.y > 0.0, "{name}: nothing above the hips");
        }
    }
}
