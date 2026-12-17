//! The thermal scope: a perk at 10 trophies (Andrew, 2026-12-15: "thermal
//! scope as a perk earned after 10 trophies"), and **`T` toggles the heat view
//! anytime** — his choice of three — not only through the sights.
//!
//! The view is the "white hot" palette of a real thermal sight: the world goes
//! grey and dark, and every animal — standing, or down and still warm —
//! glows white. It is done with what the renderer already has: the island
//! camera's colour grading takes the colour out and the light down, and the
//! animals' hides are lit from within, bright enough to clip through it. So
//! the ground and the trees still hide an animal as they do in daylight — the
//! scope shows heat, it does not see through hills — and what it is good for
//! is the animal in shade, in the forest's gloom or at the edge of sight.
//! Horn, ivory and antler stay dark: they are cold.
//!
//! Like the other perks it is the count the hunt carried
//! ([`crate::progression::Unlocked`]), so one earned on a hunt is the next
//! hunt's. It switches off when the hunt ends or the hub opens.

use std::collections::HashSet;

use bevy::prelude::*;
use bevy::render::view::ColorGrading;

use crate::creatures::{Body, Creature, JointOf};
use crate::gear::GearParams;
use crate::perks::{ActivePerks, Perk};
use crate::player::{Player, UiFocus};
use crate::session::Session;

/// Whether the heat view is on.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Thermal {
    pub on: bool,
    /// Development: held on (or off) whatever the perk and the key
    /// (`--thermal`).
    pub pinned: Option<bool>,
}

/// The emissive an animal's hide is given in the heat view: the heat asked
/// for, raised by however many stops the world is darkened, so that it comes
/// out of the colour grading at the heat asked for.
pub fn glow(params: &GearParams) -> f32 {
    params.thermal_heat.max(0.0) * 2f32.powf(-params.thermal_exposure.min(0.0))
}

/// The island camera's grading for a view: grey and dark in heat, untouched
/// otherwise.
pub fn grading(on: bool, params: &GearParams) -> ColorGrading {
    let mut grading = ColorGrading::default();
    if on {
        grading.global.exposure = params.thermal_exposure.min(0.0);
        grading.global.post_saturation = 0.0;
    }
    grading
}

pub struct ThermalPlugin;

impl Plugin for ThermalPlugin {
    fn build(&self, app: &mut App) {
        let pinned = crate::devtools::has_flag("--thermal").then_some(true);
        app.insert_resource(Thermal { on: false, pinned })
            .add_systems(Update, (switch_the_view, see_the_heat).chain());
    }
}

/// `T`, with the perk held, while a hunt is on.
fn switch_the_view(
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<UiFocus>,
    perks: Res<ActivePerks>,
    session: Res<Session>,
    hub: Option<Res<crate::hub::Hub>>,
    mut thermal: ResMut<Thermal>,
) {
    if let Some(pinned) = thermal.pinned {
        thermal.on = pinned;
        return;
    }
    let allowed = perks.has(Perk::Thermal) && !session.over() && !hub.is_some_and(|it| it.open);
    if !allowed {
        thermal.on = false;
        return;
    }
    if !focus.keyboard && keys.just_pressed(KeyCode::KeyT) {
        thermal.on = !thermal.on;
        info!("Thermal scope {}", if thermal.on { "on" } else { "off" });
    }
}

/// Every animal part's material, alive or down, and every flyer's: what
/// glows. Birds and pterosaurs are warm too.
type Hides<'w, 's> = Query<
    'w,
    's,
    &'static MeshMaterial3d<StandardMaterial>,
    Or<(
        With<Creature>,
        With<JointOf>,
        With<Body>,
        With<crate::creatures::flyers::FlyerPart>,
    )>,
>;

/// The island camera, and the grading it carries now.
type Eye<'w, 's> = Option<Single<'w, 's, (Entity, Option<&'static ColorGrading>), With<Player>>>;

/// The view: the camera's grading, and the hides lit or put out. Hides are
/// shared by a species, so lighting one lights every animal of it; a herd
/// built while the view is on is caught the next frame.
#[expect(
    clippy::too_many_arguments,
    reason = "the view grades the camera and lights the hides, and remembers \
              which hides it lit and at what heat so it can put them out"
)]
fn see_the_heat(
    mut commands: Commands,
    thermal: Res<Thermal>,
    params: Res<GearParams>,
    camera: Eye,
    hides: Hides,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut lit: Local<HashSet<AssetId<StandardMaterial>>>,
    mut lit_at: Local<f32>,
) {
    if let Some(camera) = camera {
        let (entity, graded) = *camera;
        let wanted = grading(thermal.on, &params);
        if graded != Some(&wanted) {
            commands.entity(entity).insert(wanted);
        }
    }
    let heat = glow(&params);
    if thermal.on {
        // A slider moved: every hide again at the new heat.
        if (*lit_at - heat).abs() > 1e-4 {
            lit.clear();
            *lit_at = heat;
        }
        for hide in &hides {
            let id = hide.0.id();
            if lit.contains(&id) {
                continue;
            }
            if let Some(mut material) = materials.get_mut(id) {
                material.emissive = LinearRgba::rgb(heat, heat, heat);
                material.emissive_exposure_weight = 0.0;
            }
            lit.insert(id);
        }
    } else if !lit.is_empty() {
        let plain = StandardMaterial::default();
        for id in lit.drain() {
            if let Some(mut material) = materials.get_mut(id) {
                material.emissive = plain.emissive;
                material.emissive_exposure_weight = plain.emissive_exposure_weight;
            }
        }
        *lit_at = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The heat view takes the colour out and the light down, and an animal
    /// is lit to come out of that at the heat asked for; off, the camera is
    /// left as it was.
    #[test]
    fn the_heat_view_greys_the_world_and_lights_the_animals() {
        let params = GearParams::default();
        let on = grading(true, &params);
        assert_eq!(on.global.post_saturation, 0.0);
        assert!(on.global.exposure < -1.0);
        assert_eq!(grading(false, &params), ColorGrading::default());
        let through = glow(&params) * 2f32.powf(on.global.exposure);
        assert!((through - params.thermal_heat).abs() < 1e-3);
        assert!(through >= 1.0, "an animal comes out white: {through}");
    }

    /// Ten trophies, and not nine: Andrew's count.
    #[test]
    fn the_thermal_scope_comes_at_ten_trophies() {
        let params = crate::perks::PerkParams::default();
        assert!(!crate::perks::active(9, &params).has(Perk::Thermal));
        assert!(crate::perks::active(10, &params).has(Perk::Thermal));
    }
}
