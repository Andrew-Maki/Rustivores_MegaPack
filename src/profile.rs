//! The player's profile: the trophies they have brought back, kept between
//! sessions.
//!
//! Andrew, 2026-12-14: "trophies are saved to `userdata` and kept between
//! sessions", one mount per capture, labelled with its species, date and
//! island. A capture pays on a named hunt when it is the quarry, and on an
//! "any animal" hunt always (Andrew, 2026-12-15: "I'd like the any animal
//! hunt to be a trophy hunt"). So a trophy is written exactly when
//! [`Session::paid`] grows.
//!
//! Each hunter has one (`userdata/profiles/<slug>.ron`, see
//! [`crate::hunters`], which reads, switches and keeps them); the active
//! hunter's is the [`Profile`] resource. Each trophy keeps the **whole
//! species** as it was on the day, so the mount in the trophy room is the
//! animal that was taken even if the species is retuned later. Unattended
//! runs never read or write the player's: a self-test that captured a quarry
//! must not hang a mount in the player's room. `--profile <path>` points a
//! run at one file of its own, which is how a test uses one.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::creatures::{CreatureParams, Species};
use crate::session::Session;
use crate::world::WorldRebuild;
use crate::world::heightfield::{Biome, TerrainParams};

/// Everything a profile keeps.
#[derive(Resource, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// The hunter's name, as the hub shows it. Empty in a profile from
    /// before there were hunters, which [`crate::hunters`] names "Hunter".
    pub name: String,
    /// Every capture that paid, oldest first. Each is one mount. DESIGN.md:
    /// every trophy is worth exactly one trophy, so the count is the score.
    pub trophies: Vec<Trophy>,
    /// Captures that did not pay: other species darted on a named hunt
    /// (Andrew, 2026-12-15, "can show up in list of culls"). Kept as trophies
    /// are, and counted towards nothing.
    pub culls: Vec<Trophy>,
    /// The hub's choices when it last landed, restored on the next launch
    /// (Andrew, 2026-12-14). `None` for a new player.
    pub last_hunt: Option<crate::hub::Remembered>,
}

/// One capture: enough to rebuild the mount exactly and to label it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trophy {
    /// The species as it was when it was taken, every number of it.
    pub species: Species,
    /// The day it was taken, in UTC.
    pub date: CivilDate,
    /// When, in seconds since 1970 — for ordering, and for any later need.
    pub taken_at: u64,
    pub island: Island,
    /// How far into the hunt it was taken, in seconds.
    pub hunt_seconds: f32,
    /// The photograph of the site where it was taken, a file under
    /// `userdata/photos` ([`crate::photos`]). `None` for a trophy from
    /// before there were photographs, or one whose photograph failed.
    pub photo: Option<String>,
    /// A recovery's specimen a predator fed on before the ship came. Andrew,
    /// 2026-12-16: "a ruined recovery will just go to the trophy room with a
    /// bite out of it." Its mount shows the bite ([`crate::creatures::mount::bite`]).
    pub bitten: bool,
}

impl Default for Trophy {
    fn default() -> Self {
        Self {
            species: Species::default(),
            date: CivilDate::from_days(0),
            taken_at: 0,
            island: Island::default(),
            hunt_seconds: 0.0,
            photo: None,
            bitten: false,
        }
    }
}

impl Trophy {
    /// A trophy taken now.
    pub fn taken_now(species: Species, island: Island, hunt_seconds: f32) -> Self {
        let taken_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            species,
            date: CivilDate::from_unix_seconds(taken_at),
            taken_at,
            island,
            hunt_seconds,
            photo: None,
            bitten: false,
        }
    }
}

/// Which island a trophy was taken on: the kind and the seed, which together
/// rebuild it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Island {
    pub biome: Biome,
    pub seed: u32,
}

impl Island {
    pub fn label(&self) -> String {
        format!("{} island {}", self.biome.name(), self.seed)
    }
}

/// A calendar date in the proleptic Gregorian calendar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CivilDate {
    pub year: i32,
    /// 1 to 12.
    pub month: u32,
    /// 1 to 31.
    pub day: u32,
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

impl CivilDate {
    /// The date `days` days after 1 January 1970.
    ///
    /// Howard Hinnant's `civil_from_days`: shift the epoch to 1 March 0000
    /// so the leap day is the last day of the year, then count 400-year eras
    /// (146,097 days each, exactly), years within the era, and months within
    /// the year from March. Exact for every date `i64` days can reach, which
    /// is why it is used rather than a crate: the standard library has the
    /// clock but no calendar.
    pub fn from_days(days: i64) -> Self {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097); // [0, 146096]
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365], from 1 March
        let mp = (5 * doy + 2) / 153; // [0, 11], March = 0
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        Self {
            year: year as i32,
            month: month as u32,
            day: day as u32,
        }
    }

    pub fn from_unix_seconds(seconds: u64) -> Self {
        Self::from_days((seconds / 86_400) as i64)
    }

    /// "14 December 2026".
    pub fn label(&self) -> String {
        let month = MONTHS
            .get((self.month as usize).wrapping_sub(1))
            .copied()
            .unwrap_or("?");
        format!("{} {month} {}", self.day, self.year)
    }
}

impl Profile {
    /// Read a profile. `Ok(None)` if there is no file yet — a new player.
    pub fn read(path: &Path) -> Result<Option<Self>, String> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.to_string()),
        };
        // The same byte-order mark `settings.rs` strips, for the same reason.
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        ron::from_str::<Profile>(text)
            .map(Some)
            .map_err(|err| err.to_string())
    }

    /// Write it, through a temporary file and a rename, so a crash mid-write
    /// cannot leave half a profile where the whole one was.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent().filter(|it| !it.as_os_str().is_empty()) {
            fs::create_dir_all(dir).map_err(|err| err.to_string())?;
        }
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|err| err.to_string())?;
        let partial = path.with_extension("ron.partial");
        fs::write(&partial, text).map_err(|err| err.to_string())?;
        fs::rename(&partial, path).map_err(|err| err.to_string())
    }
}

/// Where the active hunter's profile is read from and written to. `None`:
/// nowhere — an unattended run, which must leave the player's trophies alone.
/// Kept pointing at the active hunter by [`crate::hunters`], so whatever
/// saves the profile need not know which hunter it is.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct ProfilePath(pub Option<PathBuf>);

/// The made-up profile `--trophy-shot` photographs: animals of very
/// different sizes and builds from both islands, so the room's layout and
/// framing are seen at their extremes.
pub fn sample_profile() -> Profile {
    let tropical = |seed| Island {
        biome: Biome::Tropical,
        seed,
    };
    let glacier = |seed| Island {
        biome: Biome::Glacier,
        seed,
    };
    let trophy = |species: Species, island, days: i64, minutes: f32| Trophy {
        species,
        date: CivilDate::from_days(days),
        taken_at: days as u64 * 86_400,
        island,
        hunt_seconds: minutes * 60.0,
        photo: None,
        bitten: false,
    };
    Profile {
        name: "Muldoon".into(),
        trophies: vec![
            trophy(Species::velociraptor(), tropical(1201), 20_790, 7.0),
            trophy(Species::tyrannosaurus(), tropical(88), 20_791, 23.0),
            trophy(Species::triceratops(), tropical(3), 20_791, 11.0),
            trophy(Species::brachiosaurus(), tropical(512), 20_794, 31.0),
            trophy(Species::stegosaurus(), tropical(9), 20_795, 14.0),
            trophy(Species::dire_wolf(), glacier(40), 20_796, 9.0),
            trophy(Species::woolly_mammoth(), glacier(41), 20_796, 26.0),
            trophy(Species::yeti(), glacier(77), 20_799, 18.0),
            trophy(Species::megaloceros(), glacier(6), 20_801, 12.0),
        ],
        // Two taken on named hunts for something else.
        culls: vec![
            trophy(Species::gallimimus(), tropical(88), 20_791, 19.0),
            trophy(Species::stegosaurus(), tropical(3), 20_791, 8.0),
        ],
        last_hunt: None,
    }
}

/// A stand-in photograph of a kill site for `--trophy-shot`: sky, ground and
/// a body lying on it, drawn rather than shipped like every other picture in
/// the game, at a photograph's size.
fn sample_photo(at: &Path) -> Result<(), String> {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let defaults = crate::photos::PhotoParams::default();
    let (width, height) = (defaults.width, defaults.height);
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
            let body = ((u - 0.5) / 0.22).powi(2) + ((v - 0.7) / 0.07).powi(2) < 1.0;
            let colour = if body {
                [0.55, 0.3, 0.18]
            } else if v < 0.5 {
                let k = v / 0.5;
                [0.5 + 0.3 * k, 0.65 + 0.22 * k, 0.88 + 0.07 * k]
            } else {
                let k = (v - 0.5) / 0.5;
                [0.45 - 0.17 * k, 0.52 - 0.2 * k, 0.28 - 0.1 * k]
            };
            data.extend(colour.map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8));
            data.push(255);
        }
    }
    Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
    .try_into_dynamic()
    .map_err(|err| err.to_string())?
    .save(at)
    .map_err(|err| err.to_string())
}

pub struct ProfilePlugin;

impl Plugin for ProfilePlugin {
    fn build(&self, app: &mut App) {
        use crate::hunters::{self, HunterParams, Hunters, Store};
        let args: Vec<String> = std::env::args().skip(1).collect();
        let params = HunterParams::default();
        let mut store = hunters::store_for(&args, crate::devtools::is_automated());
        // `--trophy-shot` photographs the sample profile, written to a file
        // of its own so the load path it takes is the real one. Its first
        // mount has a photograph of its taking beside it, as a hunt leaves
        // one (`crate::photos`) — a drawn stand-in, so the room is seen with
        // one in it — and its last has a bite out of it, as a recovery a
        // predator got to first leaves one.
        if store == Store::Nowhere && crate::devtools::has_flag("--trophy-shot") {
            let sample = std::env::temp_dir().join("rustivores-trophy-shot.ron");
            let photo = std::env::temp_dir().join("rustivores-trophy-shot-photo.png");
            let mut profile = sample_profile();
            match sample_photo(&photo) {
                Ok(()) => {
                    profile.trophies[0].photo = Some(photo.to_string_lossy().replace('\\', "/"))
                }
                Err(err) => warn!("--trophy-shot: no sample photograph: {err}"),
            }
            if let Some(last) = profile.trophies.last_mut() {
                last.bitten = true;
            }
            match profile.write(&sample) {
                Ok(()) => store = Store::File(sample),
                Err(err) => error!("--trophy-shot: could not write a sample profile: {err}"),
            }
        }
        // `--perks-shot` the same, for a hunter with five trophies: three
        // perks held, the fourth two away.
        if store == Store::Nowhere && crate::devtools::has_flag("--perks-shot") {
            let mut sample = sample_profile();
            sample.trophies.truncate(5);
            let at = std::env::temp_dir().join("rustivores-perks-shot.ron");
            match sample.write(&at) {
                Ok(()) => store = Store::File(at),
                Err(err) => error!("--perks-shot: could not write a sample profile: {err}"),
            }
        }
        // `--profiles-shot` photographs three sample hunters, in a store of
        // its own under the system's temp — or in `--profiles-dir`, seeded
        // only if it holds no hunters yet (never written over).
        if crate::devtools::has_flag("--profiles-shot") {
            let root = match &store {
                Store::Directory(root) => Some(root.clone()),
                Store::Nowhere => {
                    let own = hunters::shot_store_dir();
                    // The shot's own, by process id: anything there is a
                    // leftover of an earlier one.
                    fs::remove_dir_all(&own).ok();
                    Some(own)
                }
                Store::File(_) => None,
            };
            if let Some(root) = root {
                match hunters::seed_sample_store(&root, &params) {
                    Ok(()) => info!("--profiles-shot: sample hunters in {}", root.display()),
                    Err(err) => warn!("--profiles-shot: not seeding sample hunters: {err}"),
                }
                store = Store::Directory(root);
            }
        }
        app.insert_resource(ProfilePath(None))
            .insert_resource(Hunters::over(store, params.clone()))
            .insert_resource(params)
            .init_resource::<Profile>()
            .add_systems(Startup, hunters::load_hunters)
            .add_systems(Update, record_trophies.after(crate::creatures::Deciding));
    }
}

/// A capture that paid becomes a trophy, and one that did not — another
/// species on a named hunt — a cull; the profile is saved there and then.
/// Watches [`Session::paid`] and [`Session::culled`], so the rule of what pays
/// lives in one place (`session.rs`), and each record is the species that was
/// taken.
#[expect(
    clippy::too_many_arguments,
    reason = "a record reads the hunt, the roster and the island it was taken \
              on, and writes the profile where the hunter keeps it"
)]
fn record_trophies(
    session: Res<Session>,
    hunt: Res<crate::weapons::Hunt>,
    roster: Res<CreatureParams>,
    terrain: Res<TerrainParams>,
    rebuild: Res<WorldRebuild>,
    path: Res<ProfilePath>,
    mut profile: ResMut<Profile>,
    mut recorded: Local<usize>,
    mut recorded_culls: Local<usize>,
) {
    // A new hunt starts the lists again.
    if session.paid.len() < *recorded {
        *recorded = 0;
    }
    if session.culled.len() < *recorded_culls {
        *recorded_culls = 0;
    }
    if session.paid.len() == *recorded && session.culled.len() == *recorded_culls {
        return;
    }
    // Each new trophy with whether it was bitten, by its place in the list.
    let first = *recorded;
    let new: Vec<(String, bool)> = session.paid[first..]
        .iter()
        .enumerate()
        .map(|(k, name)| (name.clone(), session.bitten.contains(&(first + k))))
        .collect();
    let new_culls: Vec<String> = session.culled[*recorded_culls..].to_vec();
    *recorded = session.paid.len();
    *recorded_culls = session.culled.len();
    // The island as built, which is what was hunted on, rather than what the
    // panel might have been changed to since.
    let built = rebuild
        .built_from
        .as_ref()
        .map(|it| &it.terrain)
        .unwrap_or(&terrain);
    let island = Island {
        biome: built.biome,
        seed: built.seed,
    };
    let taken = |name: &str| {
        roster
            .roster
            .iter()
            .map(|it| &it.species)
            .find(|it| it.name == name)
            .cloned()
            .or_else(|| {
                Species::pool_for(built.biome)
                    .into_iter()
                    .find(|it| it.name == name)
            })
    };
    for (name, cull, bitten) in new
        .iter()
        .map(|(it, bitten)| (it, false, *bitten))
        .chain(new_culls.iter().map(|it| (it, true, false)))
    {
        let Some(species) = taken(name) else {
            warn!("Profile: a {name} was captured but no such species is known");
            continue;
        };
        let mut record = Trophy::taken_now(species, island, session.elapsed);
        record.bitten = bitten;
        // A recovery pays when the ship lifts the specimen out, long after
        // its photograph was taken where it was darted — too long for
        // `crate::photos` to pair the two — so its trophy takes that
        // photograph here: the latest capture of its species this hunt that
        // no record has yet.
        if !cull && hunt.kind == crate::weapons::HuntType::Recovery {
            record.photo = session
                .photos
                .iter()
                .rev()
                .filter(|it| it.species == *name && it.taken == crate::photos::Taken::Capture)
                .map(|it| it.file.clone())
                .find(|file| {
                    !profile
                        .trophies
                        .iter()
                        .chain(&profile.culls)
                        .any(|it| it.photo.as_ref() == Some(file))
                });
        }
        if cull {
            profile.culls.push(record);
            info!(
                "Profile: a {name} on the cull list — {} culls",
                profile.culls.len()
            );
        } else {
            profile.trophies.push(record);
            info!(
                "Profile: a {name} for the trophy room — {} trophies",
                profile.trophies.len()
            );
        }
    }
    if let Some(at) = &path.0 {
        match profile.write(at) {
            Ok(()) => info!("Profile: saved {}", at.display()),
            Err(err) => error!("Profile: could not save {}: {err}", at.display()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Known dates, including both sides of a leap day, a century that is
    /// not a leap year and one that is, and before 1970.
    #[test]
    fn days_become_the_right_dates() {
        let date = |year, month, day| CivilDate { year, month, day };
        assert_eq!(CivilDate::from_days(0), date(1970, 1, 1));
        assert_eq!(CivilDate::from_days(31), date(1970, 2, 1));
        assert_eq!(CivilDate::from_days(59), date(1970, 3, 1));
        assert_eq!(CivilDate::from_days(-1), date(1969, 12, 31));
        assert_eq!(CivilDate::from_days(10_957), date(2000, 1, 1));
        assert_eq!(CivilDate::from_days(11_016), date(2000, 2, 29));
        assert_eq!(CivilDate::from_days(11_017), date(2000, 3, 1));
        assert_eq!(CivilDate::from_days(19_782), date(2024, 2, 29));
        assert_eq!(CivilDate::from_days(20_436), date(2025, 12, 14));
        assert_eq!(CivilDate::from_days(20_801), date(2026, 12, 14));
        assert_eq!(CivilDate::from_days(-25_508), date(1900, 3, 1));
        assert_eq!(
            CivilDate::from_unix_seconds(1_797_292_799),
            date(2026, 12, 14)
        );
        assert_eq!(
            CivilDate::from_unix_seconds(1_797_292_800),
            date(2026, 12, 15)
        );
        assert_eq!(date(2026, 12, 14).label(), "14 December 2026");
    }

    /// Against a slow, obviously correct calendar walked a day at a time,
    /// from 1900 to 2100.
    #[test]
    fn every_day_from_1900_to_2100_agrees_with_counting() {
        let leap = |y: i32| (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
        let length = |y: i32, m: u32| match m {
            2 if leap(y) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        let mut walked = CivilDate {
            year: 1900,
            month: 1,
            day: 1,
        };
        // 1900-01-01 is 25,567 days before the epoch; 2100-01-01 is 47,482
        // after it.
        for days in -25_567..47_482 {
            assert_eq!(CivilDate::from_days(days), walked, "day {days}");
            walked.day += 1;
            if walked.day > length(walked.year, walked.month) {
                walked.day = 1;
                walked.month += 1;
                if walked.month > 12 {
                    walked.month = 1;
                    walked.year += 1;
                }
            }
        }
        assert_eq!(walked.year, 2100);
    }

    /// A profile written and read back is the same profile, species and
    /// all — the mount is rebuilt from what was read, so anything lost here
    /// is a different animal on the plinth.
    #[test]
    fn a_profile_survives_the_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "rustivores-profile-test-{}.ron",
            std::process::id()
        ));
        let profile = sample_profile();
        profile.write(&path).expect("write");
        let read = Profile::read(&path).expect("read").expect("there");
        assert_eq!(read, profile);
        assert!(
            read.trophies
                .iter()
                .any(|it| !it.species.ornaments.is_empty())
        );
        assert!(read.trophies.iter().any(|it| it.species.coat.is_some()));
        fs::remove_file(&path).ok();
        // No file is a new player, not an error.
        assert_eq!(Profile::read(&path), Ok(None));
        // An older or partial file still reads, with what it has.
        let old: Profile = ron::from_str("(trophies: [(species: (name: \"Allosaurus\"))])")
            .expect("a sparse profile reads");
        assert_eq!(old.trophies[0].species.name, "Allosaurus");
    }

    /// The hub's last choices survive the file and come back as they went
    /// in, bar the seed; a quarry that cannot live on the remembered island
    /// is dropped rather than offered.
    #[test]
    fn the_last_hunt_is_remembered() {
        use crate::hub::{Choices, HuntChoice, Remembered};
        use crate::weapons::Rifle;
        let path = std::env::temp_dir().join(format!(
            "rustivores-remember-test-{}.ron",
            std::process::id()
        ));
        let chosen = Choices {
            biome: Biome::Glacier,
            hunt: HuntChoice::Named,
            rifle: Rifle::Bow,
            darts: false,
            quarry: Some("Yeti".into()),
            seed: 7,
        };
        let profile = Profile {
            last_hunt: Some(Remembered::of(&chosen)),
            ..sample_profile()
        };
        profile.write(&path).expect("write");
        let read = Profile::read(&path).expect("read").expect("there");
        fs::remove_file(&path).ok();
        let mut restored = Choices::default();
        read.last_hunt
            .as_ref()
            .expect("kept")
            .restore(&mut restored);
        assert_eq!(
            Choices {
                seed: chosen.seed,
                ..restored.clone()
            },
            chosen
        );

        let stale = Remembered {
            biome: Biome::Tropical,
            ..Remembered::of(&chosen)
        };
        stale.restore(&mut restored);
        assert_eq!(restored.quarry, None, "no Yeti on a tropical island");
    }

    // That an unattended run never touches the player's profiles, and that
    // `--profile` still points a run at one file, is
    // `hunters::tests::automated_runs_do_not_touch_the_real_hunters`.
}
