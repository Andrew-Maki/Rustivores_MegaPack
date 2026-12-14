//! Lava.
//!
//! The cone is terrain (see `heightfield`); this module adds what sits on top
//! of it: the molten crater, a flow running down one flank, and the light they
//! cast. The flow is traced along the heightfield's actual downhill gradient
//! rather than authored, so it always runs the way water would.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::util::{hash_grid, hash3, unit};

use super::WorldEntity;
use super::heightfield::{Heightfield, VolcanoSite};
use super::plants::MeshBuilder;

#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LavaParams {
    /// Half-width of the flow at the crater breach, in metres.
    pub flow_width: f32,
    pub flow_steps: usize,
    pub flow_step_length: f32,
    /// Metres per second the molten surface appears to travel.
    pub scroll_speed: f32,
    /// Emissive multiplier in post-exposure units, where 1.0 is clipping
    /// white. Keep red just above 1.0 for a hot core that still reads orange.
    pub glow: f32,
    /// Lumens for the crater's light.
    pub crater_light: f32,
    /// Whether standing in lava kills you.
    pub lethal: bool,
    /// Health per second lost while in contact with it. At the default health
    /// of 100 this kills in about a second and a half — long enough to read as
    /// a mistake you made, short enough that it is never survivable.
    pub damage_per_second: f32,
}

impl Default for LavaParams {
    fn default() -> Self {
        Self {
            flow_width: 7.0,
            flow_steps: 110,
            flow_step_length: 7.0,
            scroll_speed: 0.05,
            glow: 1.75,
            crater_light: 6_000_000.0,
            lethal: true,
            damage_per_second: 65.0,
        }
    }
}

/// Where the lava actually is, in queryable form.
///
/// The meshes alone cannot answer "am I standing in lava" — the crater pool is
/// a fan and the flow is a ribbon traced down the flank. Keeping the traced
/// centreline means the player's contact test, and later creature navigation
/// avoiding the flow, both read the same geometry the renderer drew.
#[derive(Resource, Default)]
pub struct LavaHazard {
    /// Crater centre and radius.
    pub crater: Option<(Vec2, f32)>,
    /// Flow centreline: sample position and half-width in metres.
    pub flow: Vec<(Vec2, f32)>,
}

impl LavaHazard {
    /// Whether a ground position is in contact with lava.
    pub fn touches(&self, p: Vec2) -> bool {
        if let Some((centre, radius)) = self.crater
            && p.distance_squared(centre) < radius * radius
        {
            return true;
        }

        self.flow
            .iter()
            .any(|&(point, width)| p.distance_squared(point) < width * width)
    }
}

/// Handles kept so the lava can be animated after spawn.
#[derive(Resource)]
struct LavaMaterials {
    pool: Handle<StandardMaterial>,
    flow: Handle<StandardMaterial>,
}

#[derive(Component)]
pub struct Lava;

/// A light cast by lava, with its share of the crater light budget, so the
/// brightness slider can drive both the crater and the flow from one value.
#[derive(Component)]
struct LavaLight {
    share: f32,
}

pub struct VolcanoPlugin;

impl Plugin for VolcanoPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LavaParams>()
            .init_resource::<LavaHazard>()
            .add_systems(
                Update,
                (
                    animate_lava,
                    apply_light_intensity.run_if(resource_changed::<LavaParams>),
                ),
            );
    }
}

/// Spawn the molten crater and its flow, and record where they are so the
/// player can be burned by them. Called by the world builder, since both are
/// traced from the heightfield the builder has just produced.
pub(super) fn spawn_lava(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    field: &Heightfield,
    params: &LavaParams,
) -> LavaHazard {
    let Some(site) = field.volcano().copied() else {
        info!("No volcano on this island");
        return LavaHazard::default();
    };

    let mut hazard = LavaHazard {
        // Slightly inside the drawn rim, so the kill volume never reaches
        // past the glow the player can see.
        crater: Some((site.center, site.crater_radius * 0.92)),
        flow: Vec::new(),
    };

    // `emissive_exposure_weight: 0.0` keeps the glow independent of the
    // camera's daylight exposure, which is what stops lava looking like flat
    // orange paint in full sun.
    let molten = |glow: f32| StandardMaterial {
        base_color: Color::srgb(0.18, 0.045, 0.02),
        emissive: LinearRgba::rgb(glow, glow * 0.21, glow * 0.035),
        emissive_exposure_weight: 0.0,
        perceptual_roughness: 0.55,
        double_sided: true,
        cull_mode: None,
        ..default()
    };

    let pool_material = materials.add(molten(params.glow));
    let flow_material = materials.add(molten(params.glow * 0.8));

    commands.spawn((
        Mesh3d(meshes.add(build_pool(&site))),
        MeshMaterial3d(pool_material.clone()),
        Lava,
        WorldEntity,
        Name::new("Crater lava"),
    ));

    // Light thrown by the crater. Shadows left off: a shadow-casting point
    // light here would cost several hundred draw calls for no visible gain at
    // this distance.
    commands.spawn((
        PointLight {
            color: Color::srgb(1.0, 0.42, 0.13),
            intensity: params.crater_light,
            range: 420.0,
            ..default()
        },
        Transform::from_xyz(site.center.x, site.crater_floor + 14.0, site.center.y),
        LavaLight { share: 1.0 },
        WorldEntity,
        Name::new("Crater light"),
    ));

    match build_flow(field, &site, params) {
        Some(flow) => {
            commands.spawn((
                Mesh3d(meshes.add(flow.mesh)),
                MeshMaterial3d(flow_material.clone()),
                Lava,
                WorldEntity,
                Name::new("Lava flow"),
            ));

            // A second, dimmer light partway down keeps the flow from going
            // dark once it leaves the crater's falloff.
            let end = flow.end;
            commands.spawn((
                PointLight {
                    color: Color::srgb(1.0, 0.38, 0.10),
                    intensity: params.crater_light * 0.35,
                    range: 220.0,
                    ..default()
                },
                Transform::from_xyz(end.x, field.height_at(end.x, end.y) + 8.0, end.y),
                LavaLight { share: 0.35 },
                WorldEntity,
                Name::new("Lava flow light"),
            ));

            hazard.flow = flow.path;
        }
        None => warn!("Volcano has no viable lava flow route"),
    }

    commands.insert_resource(LavaMaterials {
        pool: pool_material,
        flow: flow_material,
    });

    info!(
        "Volcano at {:.0}, {:.0} — rim {:.0} m, crater floor {:.0} m, \
         {} lava flow samples",
        site.center.x,
        site.center.y,
        site.rim_height,
        site.crater_floor,
        hazard.flow.len(),
    );

    hazard
}

/// Keep the lava lights in step with the brightness slider.
fn apply_light_intensity(
    params: Res<LavaParams>,
    mut lights: Query<(&mut PointLight, &LavaLight)>,
) {
    for (mut light, lava) in &mut lights {
        light.intensity = params.crater_light * lava.share;
    }
}

/// The lava lake: a fan with a deliberately uneven rim so it does not read as a
/// geometric disc.
fn build_pool(site: &VolcanoSite) -> Mesh {
    const SIDES: usize = 28;

    let mut builder = MeshBuilder::new();
    let y = site.crater_floor + 0.6;
    let centre = builder.push(
        Vec3::new(site.center.x, y + 0.5, site.center.y),
        Vec2::new(0.5, 0.5),
    );

    let rim: Vec<u32> = (0..SIDES)
        .map(|s| {
            let angle = s as f32 / SIDES as f32 * std::f32::consts::TAU;
            let wobble = 0.84 + 0.14 * unit(hash3(s as u32, 0, 0x1a7a));
            let r = site.crater_radius * wobble;
            builder.push(
                Vec3::new(
                    site.center.x + angle.cos() * r,
                    y,
                    site.center.y + angle.sin() * r,
                ),
                Vec2::new(angle.cos() * 0.5 + 0.5, angle.sin() * 0.5 + 0.5),
            )
        })
        .collect();

    for s in 0..SIDES {
        let next = (s + 1) % SIDES;
        builder.tri(centre, rim[next], rim[s]);
    }

    builder.build()
}

/// A traced lava flow: its mesh, the centreline for hazard queries, and where
/// it petered out so a light can be hung there.
struct Flow {
    mesh: Mesh,
    path: Vec<(Vec2, f32)>,
    end: Vec2,
}

/// Trace a ribbon down the steepest descent from a breach in the crater rim.
fn build_flow(field: &Heightfield, site: &VolcanoSite, params: &LavaParams) -> Option<Flow> {
    let trace = trace_flow(field, site, params)?;

    let mut builder = MeshBuilder::new();
    let mut previous: Option<[u32; 2]> = None;
    let mut v = 0.0;
    for step in &trace.steps {
        v += params.flow_step_length / 14.0;
        let row = [
            builder.push(step.left, Vec2::new(0.0, v)),
            builder.push(step.right, Vec2::new(1.0, v)),
        ];
        if let Some(prev) = previous {
            builder.quad(prev[0], prev[1], row[1], row[0]);
        }
        previous = Some(row);
    }

    Some(Flow {
        mesh: builder.build(),
        path: trace
            .steps
            .iter()
            .map(|step| (step.centre, step.width))
            .collect(),
        end: trace.end,
    })
}

/// One sample down a traced flow: the centreline point, its half-width, and
/// the two edges lifted onto the ground under each.
pub struct FlowStep {
    pub centre: Vec2,
    pub width: f32,
    left: Vec3,
    right: Vec3,
}

/// A flow's course, before anything is built from it.
pub struct FlowTrace {
    pub steps: Vec<FlowStep>,
    pub end: Vec2,
}

/// Where the lava will run: the one tracing of the flow, shared by the mesh
/// above and by compound siting, which has to know the course before it
/// levels ground for a stockade — a flow traced afterwards across a compound
/// would be the lava going through the walls. `None` for a flow too short to
/// be worth drawing.
pub fn trace_flow(
    field: &Heightfield,
    site: &VolcanoSite,
    params: &LavaParams,
) -> Option<FlowTrace> {
    let seed = hash_grid(site.center.x as i32, site.center.y as i32, 0xf103);
    let angle = unit(seed) * std::f32::consts::TAU;

    let mut dir = Vec2::from_angle(angle);
    let mut p = site.center + dir * site.crater_radius * 1.05;

    let mut steps: Vec<FlowStep> = Vec::with_capacity(params.flow_steps);
    let mut steps_taken = 0usize;

    for step in 0..params.flow_steps {
        let y = field.height_at(p.x, p.y);
        // Stop at the shoreline; lava meeting the sea needs steam and rock
        // that we do not generate yet.
        if y < 3.0 {
            break;
        }

        let normal = field.normal_at(p.x, p.y);
        let downhill = Vec2::new(-normal.x, -normal.z);
        if downhill.length() < 1e-4 {
            break;
        }

        // Blend toward downhill rather than snapping to it, so the flow
        // meanders down the flank instead of zig-zagging between grid cells.
        dir = (dir * 0.45 + downhill.normalize() * 0.55).normalize_or(dir);
        let across = Vec2::new(-dir.y, dir.x);

        let t = step as f32 / params.flow_steps as f32;
        let width = params.flow_width
            * (1.0 - t * 0.5)
            * (0.85 + 0.3 * unit(hash3(step as u32, 0, 0x5fed)));

        // Each edge follows the ground under *that edge*, not under the
        // centreline. Lifting both edges to the centre's height buries the
        // downhill one wherever the flow crosses a slope sideways, which is
        // most of the way down a cone.
        const LIFT: f32 = 0.8;
        let left_xz = p - across * width;
        let right_xz = p + across * width;
        let left = Vec3::new(
            left_xz.x,
            field.height_at(left_xz.x, left_xz.y) + LIFT,
            left_xz.y,
        );
        let right = Vec3::new(
            right_xz.x,
            field.height_at(right_xz.x, right_xz.y) + LIFT,
            right_xz.y,
        );

        steps.push(FlowStep {
            centre: p,
            width,
            left,
            right,
        });

        p += dir * params.flow_step_length;
        steps_taken = step;
    }

    // Too short to be worth drawing.
    if steps_taken < 4 {
        return None;
    }

    Some(FlowTrace { steps, end: p })
}

/// Scroll the lava's texture coordinates and breathe its glow. Cheap stand-in
/// for a proper flow shader, and enough to stop it reading as a static decal.
fn animate_lava(
    time: Res<Time>,
    params: Res<LavaParams>,
    lava: Option<Res<LavaMaterials>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(lava) = lava else {
        return;
    };

    let elapsed = time.elapsed_secs();
    let pulse = 0.86 + 0.14 * (elapsed * 1.7).sin();

    for (handle, rate) in [(&lava.pool, 0.35), (&lava.flow, 1.0)] {
        if let Some(mut material) = materials.get_mut(handle) {
            material.uv_transform.translation.y = -elapsed * params.scroll_speed * rate;

            let glow = params.glow * pulse * rate.max(0.8);
            material.emissive = LinearRgba::rgb(glow, glow * 0.21, glow * 0.035);
        }
    }
}
