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
    heading_vector(bearing_degrees.to_radians())
}

/// The same compass in radians, which is how a creature stores its heading.
///
/// **The one definition of which way a bearing points.** `creatures::wander`
/// restated it and that was one copy too many: it is the mapping that has
/// already cost this project an hour, when `Vec2::from_angle`'s `(cos, sin)`
/// met `Quat::from_rotation_y`'s `(sin, cos)` and six Allosaurus walked
/// sideways. Anything that turns an angle into a direction in world XZ comes
/// here.
#[inline]
pub fn heading_vector(bearing_radians: f32) -> Vec2 {
    let (sin, cos) = bearing_radians.sin_cos();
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
    /// Share of the island's land, highest first, that gets the full
    /// `mountain_speed` — the top 0.15 of it by default. A share rather than an
    /// altitude so that it means the same thing on every seed; see
    /// [`Heightfield::top_land_altitude`].
    pub gale_land_fraction: f32,
    /// Share of the island's land, highest first, at which altitude begins to
    /// lift the wind at all. Everything below this line gets no mountain wind
    /// whatever, so the gradient runs across the slice of land between this
    /// fraction and `gale_land_fraction`.
    pub high_ground_fraction: f32,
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
    /// The two land fractions are Andrew's too, 2026-12-03: **the highest 15%
    /// of the map gets the high wind**, and shoreline cliffs are excluded from
    /// counting as mountain. That replaced a first attempt that set the band in
    /// metres of altitude, which worked on the island it was tuned against and
    /// meant nothing on the next one.
    ///
    /// Only `shelter_distance` is still a bare distance, and it is the one
    /// number here worth arguing with on the map.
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
            gale_land_fraction: 0.15,
            // Roughly a fifth of the island between the two, which is the slice
            // the wind climbs across. Starting the lift at the top third rather
            // than at sea level is what keeps the great bulk of the island
            // genuinely still: below this line altitude contributes nothing at
            // all, so a wooded hill is as sheltered as the valley beside it.
            high_ground_fraction: 0.25,
            scent_range_still: 25.0,
            scent_range_gale: 175.0,
        }
    }
}

/// The altitudes one island's mountain gradient runs between, resolved from
/// that island's own distribution of land heights.
///
/// Carried as a value rather than looked up per sample because resolving it
/// walks an altitude histogram, and the wind map evaluates the field 4096 times
/// in a row against the same island.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GaleBand {
    /// Altitude at which altitude starts lifting the wind at all. Below this,
    /// the only wind is the shore gradient.
    pub foot: f32,
    /// Altitude at which the wind reaches `mountain_speed`. At and above it,
    /// inland, the wind is a full gale.
    pub summit: f32,
}

impl WindParams {
    /// Resolve this island's gale band from its land-area altitude
    /// distribution.
    pub fn gale_band(&self, field: &Heightfield) -> GaleBand {
        GaleBand {
            foot: field.top_land_altitude(self.high_ground_fraction),
            summit: field.top_land_altitude(self.gale_land_fraction),
        }
    }

    /// Wind speed at a world position, in m/s.
    ///
    /// Sampled at the player and nowhere else — see DESIGN.md. Averaging along
    /// the path to the animal would be more physical and would make the mechanic
    /// unreadable, because the player can see the ground they are standing on
    /// and not the ground between them and something they have not spotted yet.
    ///
    /// Resolves the gale band on every call. Fine for the once-a-frame HUD
    /// sample; anything sweeping the island should hoist
    /// [`WindParams::gale_band`] out and call [`WindParams::speed_in`].
    pub fn speed_at(&self, field: &Heightfield, x: f32, z: f32) -> f32 {
        self.speed_in(
            field.height_at(x, z),
            field.coast_distance_at(x, z),
            self.gale_band(field),
        )
    }

    /// The field itself: **two independent gradients, whichever is stronger.**
    ///
    /// * **Distance to water drives the shore gradient,** `inland_speed` up to
    ///   `shore_speed`, and **elevation is not a factor in it.** A cliff at the
    ///   waterline is a breezy shore, not a gale — Andrew's rule, 2026-12-03,
    ///   replacing a first version in which altitude won outright and every sea
    ///   cliff howled. It is the better rule for a reason worth keeping: it
    ///   makes "gale" mean *the high interior* and nothing else, so a player
    ///   can read their exposure off where they are rather than off a
    ///   coincidence of local relief.
    /// * **Altitude drives the mountain gradient,** `inland_speed` up to
    ///   `mountain_speed` across the gale band, and it is **suppressed across
    ///   the same shoreline strip** the shore gradient occupies. That is what
    ///   excludes shoreline cliffs, and it is why the two gradients can be
    ///   independent without fighting: in the strip the shore term is the
    ///   larger one, beyond it the shore term has decayed to `inland_speed`
    ///   and the mountain term is free.
    ///
    /// The result is continuous everywhere, and both ends of the island read
    /// the way the design describes: a sheltered valley at 1 m/s, a beach at 5,
    /// an inland ridge at 20, and a clifftop above the surf at 5 rather than 20.
    pub fn speed_in(&self, altitude: f32, coast_distance: f32, band: GaleBand) -> f32 {
        let openness = 1.0 - smoothstep(0.0, self.shelter_distance.max(1.0), coast_distance);
        let shore = self.inland_speed + (self.shore_speed - self.inland_speed) * openness;

        let height = smoothstep(
            band.foot,
            // Guarded: the two fraction sliders are independent, and dragging
            // them past each other must not divide by zero.
            band.summit.max(band.foot + 1.0),
            altitude,
        );
        let mountain = self.inland_speed
            + (self.mountain_speed - self.inland_speed) * height * (1.0 - openness);

        shore.max(mountain)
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

    /// How completely the wind covers the player's own noise, 0 to 1.
    ///
    /// **1 means silent.** Andrew, 2026-12-03: "human noise free during a
    /// gale" — not a reduced radius, nothing at all. So this reaches 1 at
    /// `mountain_speed` and the footstep radius it scales goes to zero with it.
    ///
    /// Linear rather than curved, deliberately: it is the inverse of the same
    /// 0-to-1 ramp [`WindParams::scent_range`] runs along, so the two senses
    /// cross over exactly halfway and the trade-off is one the player can feel
    /// out rather than one they have to learn by surprise.
    pub fn noise_masking(&self, speed: f32) -> f32 {
        let span = (self.mountain_speed - self.inland_speed).max(0.001);
        ((speed - self.inland_speed) / span).clamp(0.0, 1.0)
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

    /// A band for the tests that do not want to generate an island, standing in
    /// for one whose high ground runs from 100 m to 150 m.
    const TEST_BAND: GaleBand = GaleBand {
        foot: 100.0,
        summit: 150.0,
    };

    /// The three rows of DESIGN.md's wind table, as a test. These are Andrew's
    /// numbers; the field is only correct if it actually produces them.
    #[test]
    fn the_field_produces_the_three_specified_speeds() {
        let params = WindParams::default();

        let inland = params.speed_in(20.0, params.shelter_distance * 2.0, TEST_BAND);
        assert!(
            (inland - params.inland_speed).abs() < 0.05,
            "deep inland lowland should be still, got {inland} m/s",
        );

        let shore = params.speed_in(2.0, 0.0, TEST_BAND);
        assert!(
            (shore - params.shore_speed).abs() < 0.05,
            "the waterline should be breezy, got {shore} m/s",
        );

        let mountain = params.speed_in(TEST_BAND.summit + 40.0, 900.0, TEST_BAND);
        assert!(
            (mountain - params.mountain_speed).abs() < 0.05,
            "an inland peak should be a gale, got {mountain} m/s",
        );
    }

    /// **A shoreline cliff is a shore, not a mountain.** Andrew's rule, and the
    /// reversal of the first version of this field, in which altitude won
    /// outright and every sea cliff on every island howled at 20 m/s. It is the
    /// single most reversible-looking line in the file and the one most worth a
    /// test: nothing about the game would look wrong if it broke, the player
    /// would just quietly be broadcasting their scent 175 m up and down every
    /// coast.
    #[test]
    fn a_clifftop_above_the_surf_is_a_shore_and_not_a_gale() {
        let params = WindParams::default();

        // High enough for a full gale, standing at the waterline.
        let cliff = params.speed_in(TEST_BAND.summit + 60.0, 0.0, TEST_BAND);
        assert!(
            (cliff - params.shore_speed).abs() < 0.05,
            "a clifftop at the waterline should read as shore ({} m/s), got {cliff}",
            params.shore_speed,
        );

        // The same height, inland, is the gale it should be — so the rule is
        // about the shoreline and not about ignoring altitude.
        let ridge = params.speed_in(
            TEST_BAND.summit + 60.0,
            params.shelter_distance * 2.0,
            TEST_BAND,
        );
        assert!(
            (ridge - params.mountain_speed).abs() < 0.05,
            "the same height inland should be a gale, got {ridge} m/s",
        );

        // And nothing in between dips below the shore gradient or spikes past
        // the gale, which is what taking the stronger of the two buys.
        for step in 0..=60 {
            let coast = step as f32 / 60.0 * params.shelter_distance * 2.0;
            let speed = params.speed_in(TEST_BAND.summit + 60.0, coast, TEST_BAND);
            assert!(
                (params.inland_speed - 0.01..=params.mountain_speed + 0.01).contains(&speed),
                "walking the cliff edge inland gave {speed} m/s at {coast} m",
            );
        }
    }

    /// Walking inland from the beach gets quieter the whole way **on low
    /// ground**, with no step backwards, because a player reading the landscape
    /// relies on that. Climbing as you go inland does the opposite, which is
    /// the inversion the whole mechanic turns on, so both directions are pinned
    /// here rather than just the one that looks tidy.
    #[test]
    fn low_ground_calms_inland_and_high_ground_does_not() {
        let params = WindParams::default();

        let mut previous = f32::MAX;
        for step in 0..=40 {
            let coast = step as f32 / 40.0 * params.shelter_distance * 1.5;
            let speed = params.speed_in(10.0, coast, TEST_BAND);
            assert!(
                speed <= previous + 1e-6,
                "on low ground the wind rose from {previous} to {speed} m/s at {coast} m inland",
            );
            previous = speed;
        }

        // Same walk, but climbing out of the gale band's foot to its summit.
        let beach = params.speed_in(0.0, 0.0, TEST_BAND);
        let summit = params.speed_in(TEST_BAND.summit, params.shelter_distance * 1.5, TEST_BAND);
        assert!(
            summit > beach,
            "climbing inland should end windier than the beach: {beach} to {summit} m/s",
        );
    }

    /// "Only the highest 15% of the map has the high wind" has to be true of
    /// the land area, not just of the altitude number, or the slider is
    /// measuring something other than what it says.
    #[test]
    fn the_gale_band_covers_the_land_fraction_it_claims() {
        use crate::world::heightfield::{GRID_VERTS, Heightfield, SEA_LEVEL, TerrainParams};

        let params = WindParams::default();

        for seed in [0xC0FFEE, 2, 3] {
            let field = Heightfield::generate(&TerrainParams {
                seed,
                ..TerrainParams::default()
            });
            let band = params.gale_band(&field);

            let mut land = 0.0f32;
            let mut above = 0.0f32;
            for j in 0..GRID_VERTS {
                for i in 0..GRID_VERTS {
                    let altitude = field.at(i, j);
                    if altitude <= SEA_LEVEL {
                        continue;
                    }
                    land += 1.0;
                    if altitude >= band.summit {
                        above += 1.0;
                    }
                }
            }

            assert!(land > 0.0, "seed {seed} generated no land");
            let share = above / land;
            // Within a percentage point: the histogram's buckets are 2 m, so
            // the line lands on a bucket edge rather than exactly on the
            // fraction.
            assert!(
                (share - params.gale_land_fraction).abs() < 0.01,
                "seed {seed}: the gale line at {:.0} m has {:.1}% of the land above it, \
                 not {:.1}%",
                band.summit,
                share * 100.0,
                params.gale_land_fraction * 100.0,
            );
            assert!(
                band.foot < band.summit,
                "seed {seed}: the gale band is inverted, {:.0} m to {:.0} m",
                band.foot,
                band.summit,
            );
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

            let band = params.gale_band(&field);
            let mut counts = [0usize; 3];
            for j in (0..GRID_VERTS).step_by(3) {
                for i in (0..GRID_VERTS).step_by(3) {
                    let altitude = field.at(i, j);
                    if altitude <= SEA_LEVEL {
                        continue;
                    }
                    let speed = params.speed_in(altitude, field.coast_distance_at_grid(i, j), band);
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
