//! Wind: one bearing for the whole session, and a speed that is a property of
//! place.
//!
//! This is the foundation every sense sits on, which is why it exists before any
//! of them. DESIGN.md, "Wind and scent", settles the rules; the short version:
//!
//! * **Direction is rolled once and then never changes.** Random, so the safe
//!   side of an animal cannot be known in advance; constant, so it can be
//!   learned in the first minute and committed to for the whole hunt.
//! * **Speed comes from the terrain, not from a clock.** ~1 m/s in the sheltered
//!   interior, up to ~5 at the shore, up to ~20 on a mountain — read off
//!   altitude and distance to the nearest water, both of which the heightfield
//!   already knows.
//!
//! The consequence is the point: the terrain decides which sense the player has
//! to play against. A ridge broadcasts scent 175 m but covers the sound of
//! moving; the sheltered interior kills scent at 25 m but hides nothing. Neither
//! zone is authored or placed — they fall out of the island's shape, on every
//! seed.
//!
//! What is here is the field and the exposure it produces. Detection itself —
//! which animal smells what, sight cones, and how hard wind masks footsteps —
//! is the perception pass, and the masking curve in particular is still an open
//! question in RESUME_TOMORROW.md rather than something to invent here.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::util::smoothstep;

use super::heightfield::Heightfield;

/// The project's compass, as a single function so nothing has to restate it.
///
/// **North is +Z, east is +X**, and a bearing is degrees clockwise from north,
/// which makes the horizontal unit vector `(sin, cos)` in world (x, z). This is
/// the same mapping [`SkyParams::sun_bearing`](super::sky::SkyParams) already
/// uses for the sun, and it is deliberately in one place: the creature pass lost
/// an hour to `Vec2::from_angle` giving `(cos, sin)` while `Quat::from_rotation_y`
/// points +Z at `(sin, cos)`, and animals walked sideways for it.
pub fn compass_heading(bearing_degrees: f32) -> Vec2 {
    let (sin, cos) = bearing_degrees.to_radians().sin_cos();
    Vec2::new(sin, cos)
}

/// Sixteen-point compass name for a bearing, for the HUD and the dev panel.
pub fn compass_name(bearing_degrees: f32) -> &'static str {
    const POINTS: [&str; 16] = [
        "N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW",
        "NW", "NNW",
    ];
    // +0.5 so each name covers the 22.5° centred on it rather than starting at
    // it: 350° should read N, not NNW.
    let sector = (bearing_degrees.rem_euclid(360.0) / 22.5 + 0.5).floor() as usize;
    POINTS[sector % 16]
}

/// This session's wind direction.
///
/// Runtime state rather than a tunable, which is why it is not in
/// [`WindParams`] and not saved to `userdata/settings.ron`: a saved wind
/// direction would defeat the whole point of rolling one.
#[derive(Resource, Clone, Copy, Debug)]
pub struct Wind {
    /// Compass bearing the wind blows **from**, in degrees — the meteorological
    /// convention, and the one the HUD reads out, because "a northerly" is what
    /// a player means. Use [`Wind::flow`] for the direction things actually
    /// travel.
    pub from_bearing: f32,
}

impl Default for Wind {
    /// Due north. Immediately overwritten by the roll in [`WindPlugin`]; this
    /// exists so the resource is valid from the moment the app is built.
    fn default() -> Self {
        Self { from_bearing: 0.0 }
    }
}

impl Wind {
    /// Unit vector in world XZ along which the air — and therefore the player's
    /// scent — actually travels. The opposite of the bearing it blows from.
    ///
    /// An animal at `animal` can smell a player at `player` when it lies along
    /// this direction from them, which is the "downwind approach is the safe
    /// approach" rule in one vector.
    pub fn flow(&self) -> Vec2 {
        -compass_heading(self.from_bearing)
    }
}

/// The numbers behind the wind field. Every one of them is a dev-panel slider,
/// because where "the shore" ends and "a mountain" begins decides how much of
/// any given island plays as which zone, and that is a judgement to make by eye
/// on a generated island rather than a figure to guess in source.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindParams {
    /// Speed deep inland, sheltered. The still case, where sound is the sense
    /// that catches the player out.
    pub inland_speed: f32,
    /// Speed at the waterline on low ground.
    pub shore_speed: f32,
    /// Speed on high exposed ground. The gale case, where scent is.
    pub mountain_speed: f32,
    /// How far inland the shore's exposure reaches before it has faded to
    /// `inland_speed`. Expressed in metres because it is a real distance the
    /// player walks, but it wants checking against the island's width: on a
    /// 3 km island the land ring is only a few hundred metres wide in places,
    /// so a large value leaves nowhere genuinely sheltered.
    pub shelter_distance: f32,
    /// Altitude at which height starts adding exposure at all.
    pub exposed_altitude: f32,
    /// Altitude at which `mountain_speed` is reached in full.
    pub mountain_altitude: f32,
    /// Scent range at `inland_speed`, in metres. Shorter than the footstep
    /// radius on purpose: in the sheltered interior, being heard is the risk.
    pub scent_range_still: f32,
    /// Scent range at `mountain_speed`, in metres.
    pub scent_range_gale: f32,
}

impl Default for WindParams {
    /// The speeds and scent ranges are Andrew's, recorded in DESIGN.md, so they
    /// are specification rather than taste.
    ///
    /// The three thresholds are not: they were never stated, and they are the
    /// open question these numbers answer only provisionally. They were set by
    /// eye against the dev panel's wind map, which reports what share of an
    /// island's land each zone covers, and they land at roughly **42%
    /// sheltered, 46% shore, 12% exposed** on the default island and 43/49/8 on
    /// a crescent. That shape is deliberate:
    ///
    /// * the sheltered interior is the common case, because it is where the
    ///   hunting happens and where patience is the skill;
    /// * the shore band is nearly as large, because it is the ambiguous ground
    ///   the player has to think on, and an island is mostly coast;
    /// * exposed ridges are a small minority, so finding one is a decision
    ///   rather than the default state. A third of the island howling, which
    ///   the first guess produced, made the gale ordinary and nothing felt
    ///   sheltered.
    ///
    /// Judge any change to them the same way — on the map, over several seeds —
    /// and not by whether the metres sound plausible.
    fn default() -> Self {
        Self {
            inland_speed: 1.0,
            shore_speed: 5.0,
            mountain_speed: 20.0,
            // A few hundred metres of coastal band. Worth checking against the
            // island's width rather than reading as a distance: the land ring
            // is only a few hundred metres across in places, and a crescent's
            // arm is narrower still — which is why a crescent comes out as the
            // more exposed kind of island without anyone arranging that.
            shelter_distance: 180.0,
            // Above the forest band and below the 149 m at which the default
            // terrain starts calling ground alpine, so the gale broadly
            // coincides with bare rock and the player can read their exposure
            // off what they are standing on.
            exposed_altitude: 100.0,
            // Just under the 240 m default peak: a full gale is the summit,
            // not the hillside.
            mountain_altitude: 215.0,
            scent_range_still: 25.0,
            scent_range_gale: 175.0,
        }
    }
}

impl WindParams {
    /// Wind speed at a world position, in m/s.
    ///
    /// Sampled at the player and nowhere else — see DESIGN.md. Averaging along
    /// the path to the animal would be more physical and would make the mechanic
    /// unreadable, because the player can see the ground they are standing on
    /// and not the ground between them and something they have not spotted yet.
    pub fn speed_at(&self, field: &Heightfield, x: f32, z: f32) -> f32 {
        self.speed_from(field.height_at(x, z), field.coast_distance_at(x, z))
    }

    /// The field itself, as a function of the only two things it depends on.
    ///
    /// Split out from [`WindParams::speed_at`] so it can be reasoned about and
    /// tested without generating an island.
    ///
    /// Altitude wins where the two disagree: a cliff above the sea is a gale,
    /// not a 5 m/s beach. That is why this interpolates *towards* the mountain
    /// speed from whatever the low-ground speed came out as, rather than taking
    /// a maximum or a sum.
    pub fn speed_from(&self, altitude: f32, coast_distance: f32) -> f32 {
        let openness = 1.0 - smoothstep(0.0, self.shelter_distance.max(1.0), coast_distance);
        let low_ground = self.inland_speed + (self.shore_speed - self.inland_speed) * openness;

        let height = smoothstep(
            self.exposed_altitude,
            // Guarded, because the two altitude sliders are independent and
            // dragging them past each other must not divide by zero.
            self.mountain_altitude.max(self.exposed_altitude + 1.0),
            altitude,
        );
        low_ground + (self.mountain_speed - low_ground) * height
    }

    /// How far the player's scent carries at a given wind speed, in metres.
    ///
    /// ~25 m at 1 m/s to ~175 m at 20 m/s, interpolated — so the sheltered
    /// interior gives up almost nothing, the shore is moderately exposed at
    /// roughly 55 m, and high ground broadcasts the player across 175 m.
    ///
    /// Per-species sensitivity scales this; that lives with the species data,
    /// not here.
    pub fn scent_range(&self, speed: f32) -> f32 {
        let span = (self.mountain_speed - self.inland_speed).max(0.001);
        let t = ((speed - self.inland_speed) / span).clamp(0.0, 1.0);
        self.scent_range_still + (self.scent_range_gale - self.scent_range_still) * t
    }

    /// Which of the three zones a speed falls in, for readouts. The boundaries
    /// are the midpoints between the three named speeds, so the names always
    /// mean something however the sliders are set.
    pub fn zone(&self, speed: f32) -> WindZone {
        if speed < (self.inland_speed + self.shore_speed) * 0.5 {
            WindZone::Sheltered
        } else if speed < (self.shore_speed + self.mountain_speed) * 0.5 {
            WindZone::Shore
        } else {
            WindZone::Exposed
        }
    }
}

/// The three kinds of ground the wind field produces, named so the dev panel
/// can report how much of an island is each.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WindZone {
    /// Still. Scent dies close in and nothing covers the sound of moving.
    Sheltered,
    /// In between on both counts.
    Shore,
    /// A gale. Scent carries a long way and footsteps are covered.
    Exposed,
}

impl WindZone {
    pub fn name(self) -> &'static str {
        match self {
            WindZone::Sheltered => "sheltered",
            WindZone::Shore => "shore",
            WindZone::Exposed => "exposed",
        }
    }
}

pub struct WindPlugin;

impl Plugin for WindPlugin {
    fn build(&self, app: &mut App) {
        // Rolled here rather than in a `Startup` system so that the direction is
        // settled before anything can read it, including the first frame's HUD.
        //
        // Once per process, which is once per session for as long as a session
        // *is* a process. When the hunt loop arrives this roll moves to the
        // start of a hunt — the rule is "once per session and then never", and
        // the dev panel's reroll button is the only thing that may break it.
        let from_bearing = crate::devtools::forced_wind_bearing().unwrap_or_else(roll_bearing);

        info!(
            "Wind: {:.0}° from the {} ({})",
            from_bearing,
            compass_name(from_bearing),
            if crate::devtools::forced_wind_bearing().is_some() {
                "--wind"
            } else {
                "rolled for this session"
            },
        );

        app.insert_resource(Wind { from_bearing })
            .init_resource::<WindParams>();
    }
}

/// A bearing from the clock.
///
/// The same trick the dev panel's "random seed" button uses, and for the same
/// reason: this is the one value in the game that must *not* be reproducible
/// from the island seed. A wind derived from the seed would mean replaying a
/// seed replays the wind, and the player could learn the safe approach to an
/// island by heart — which is exactly what rolling it is meant to prevent.
pub fn roll_bearing() -> f32 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    // Hashed rather than taken modulo directly: the low bits of a clock reading
    // are not uniform enough to trust for the one roll that matters.
    crate::util::unit(crate::util::hash3(nanos, 0x3B1D_7E55, 0x0C5E_0A17)) * 360.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The compass is one function precisely so that it can be pinned down
    /// here. Getting this wrong is silent: the wind would simply blow the wrong
    /// way for the whole project and every sense built on it would agree with
    /// itself while being wrong.
    #[test]
    fn the_compass_points_where_it_says() {
        for (bearing, expected) in [
            (0.0, Vec2::new(0.0, 1.0)),
            (90.0, Vec2::new(1.0, 0.0)),
            (180.0, Vec2::new(0.0, -1.0)),
            (270.0, Vec2::new(-1.0, 0.0)),
        ] {
            let heading = compass_heading(bearing);
            assert!(
                heading.distance(expected) < 1e-6,
                "{bearing}° gave {heading:?}, expected {expected:?}",
            );
        }

        assert_eq!(compass_name(0.0), "N");
        assert_eq!(compass_name(350.0), "N");
        assert_eq!(compass_name(90.0), "E");
        assert_eq!(compass_name(225.0), "SW");
    }

    /// Scent travels *with* the wind, so it goes the opposite way to the
    /// bearing the wind is named for. A sign error here inverts the central
    /// mechanic of the islands — the safe approach would become the one that
    /// announces you — while everything still looked plausible.
    #[test]
    fn scent_travels_the_opposite_way_to_the_named_bearing() {
        for bearing in [0.0, 37.0, 90.0, 183.0, 300.0] {
            let wind = Wind {
                from_bearing: bearing,
            };
            assert!((wind.flow().length() - 1.0).abs() < 1e-6);
            assert!(wind.flow().distance(-compass_heading(bearing)) < 1e-6);
        }

        // A northerly blows towards the south, and south is -Z.
        let northerly = Wind { from_bearing: 0.0 };
        assert!(
            northerly.flow().y < -0.99,
            "a northerly must blow southward"
        );
    }

    /// The three rows of DESIGN.md's wind table, as a test. These are Andrew's
    /// numbers; the field is only correct if it actually produces them.
    #[test]
    fn the_field_produces_the_three_specified_speeds() {
        let params = WindParams::default();

        let inland = params.speed_from(20.0, params.shelter_distance * 2.0);
        assert!(
            (inland - params.inland_speed).abs() < 0.05,
            "deep inland lowland should be still, got {inland} m/s",
        );

        let shore = params.speed_from(2.0, 0.0);
        assert!(
            (shore - params.shore_speed).abs() < 0.05,
            "the waterline should be breezy, got {shore} m/s",
        );

        let mountain = params.speed_from(params.mountain_altitude + 40.0, 900.0);
        assert!(
            (mountain - params.mountain_speed).abs() < 0.05,
            "a peak should be a gale, got {mountain} m/s",
        );

        // And altitude has to win over shelter, or a sea cliff would read as a
        // sheltered valley.
        let cliff = params.speed_from(params.mountain_altitude + 40.0, 0.0);
        assert!(
            (cliff - params.mountain_speed).abs() < 0.05,
            "a clifftop above the sea should be a gale, got {cliff} m/s",
        );
    }

    /// Walking inland from the beach must get quieter the whole way, with no
    /// step backwards — a player reading the landscape is relying on that.
    #[test]
    fn exposure_falls_off_monotonically_walking_inland() {
        let params = WindParams::default();
        let mut previous = f32::MAX;

        for step in 0..=40 {
            let coast = step as f32 / 40.0 * params.shelter_distance * 1.5;
            let speed = params.speed_from(10.0, coast);
            assert!(
                speed <= previous + 1e-6,
                "wind rose from {previous} to {speed} m/s at {coast} m inland",
            );
            previous = speed;
        }
    }

    /// The thresholds are only worth anything if a real island actually
    /// produces all three zones. Defaults that left an island entirely
    /// sheltered, or entirely exposed, would collapse the mechanic into one
    /// sense everywhere — and would look completely normal on screen.
    ///
    /// Deliberately a weak assertion on the shares: what counts as a good
    /// balance is Andrew's call with the dev panel's wind map, not a number to
    /// freeze here. This only catches a zone that never happens at all.
    #[test]
    fn a_generated_island_produces_all_three_zones() {
        use crate::world::heightfield::{GRID_VERTS, Heightfield, SEA_LEVEL, TerrainParams};

        let params = WindParams::default();

        for seed in [0xC0FFEE, 2, 3, 7919] {
            let field = Heightfield::generate(&TerrainParams {
                seed,
                ..TerrainParams::default()
            });

            let mut counts = [0usize; 3];
            for j in (0..GRID_VERTS).step_by(3) {
                for i in (0..GRID_VERTS).step_by(3) {
                    let altitude = field.at(i, j);
                    if altitude <= SEA_LEVEL {
                        continue;
                    }
                    let speed = params.speed_from(altitude, field.coast_distance_at_grid(i, j));
                    counts[match params.zone(speed) {
                        WindZone::Sheltered => 0,
                        WindZone::Shore => 1,
                        WindZone::Exposed => 2,
                    }] += 1;
                }
            }

            let land: usize = counts.iter().sum();
            assert!(land > 0, "seed {seed} generated no land");
            for (zone, count) in [WindZone::Sheltered, WindZone::Shore, WindZone::Exposed]
                .into_iter()
                .zip(counts)
            {
                assert!(
                    count > 0,
                    "seed {seed} has no {} ground at all: {:.1}% sheltered, {:.1}% shore, \
                     {:.1}% exposed",
                    zone.name(),
                    counts[0] as f32 / land as f32 * 100.0,
                    counts[1] as f32 / land as f32 * 100.0,
                    counts[2] as f32 / land as f32 * 100.0,
                );
            }
        }
    }

    /// The scent range endpoints, which are also Andrew's numbers.
    #[test]
    fn scent_range_spans_the_specified_window() {
        let params = WindParams::default();

        assert!((params.scent_range(params.inland_speed) - 25.0).abs() < 0.5);
        assert!((params.scent_range(params.mountain_speed) - 175.0).abs() < 0.5);
        // The shore, which DESIGN.md puts at "roughly 55 m".
        let shore = params.scent_range(params.shore_speed);
        assert!(
            (45.0..65.0).contains(&shore),
            "the shore should give up roughly 55 m of scent, got {shore} m",
        );

        // Clamped outside the window, so a slider dragged past the ends cannot
        // produce a negative or runaway range.
        assert!((params.scent_range(-5.0) - 25.0).abs() < 0.5);
        assert!((params.scent_range(500.0) - 175.0).abs() < 0.5);
    }
}
