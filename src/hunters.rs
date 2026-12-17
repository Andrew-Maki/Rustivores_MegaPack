//! Several named hunters, each with a profile of their own (M5).
//!
//! Andrew, 2026-12-14 (DESIGN.md, "Andrew's calls for trophy progression"):
//! "**Several named profiles.** Each hunter has their own trophies, unlocks
//! and remembered hub choices, and is chosen in the hub."
//!
//! # On disk
//!
//! ```text
//! userdata/profiles.ron           the index: the hunters' order, the last active
//! userdata/profiles/<slug>.ron    one hunter: a `Profile`, name included
//! ```
//!
//! The slug is the file name, made from the name when the hunter is created
//! ([`slug`]) and never changed after, so renaming a hunter never moves a
//! file. A hunter's file is the authority on that hunter; the index only says
//! which come first and who was hunting last. A `.ron` in `profiles/` the
//! index does not know is still a hunter (listed after the known ones), and a
//! slug in the index with no file is dropped — so losing the index loses an
//! order, never a hunter.
//!
//! # Never risk a player's trophies
//!
//! * Every write goes through [`Profile::write`]'s `.partial` file and rename.
//! * A file that will not read is renamed aside (`.ron.unreadable`) and never
//!   written over.
//! * Deleting a hunter removes their file, once the hub has asked ("... for
//!   good?"). It used to rename it aside (`.ron.deleted`), until Andrew,
//!   2026-12-17: "delete the file as well". That is the one way a player's
//!   trophies leave the disk, and only on purpose.
//! * The old single `userdata/profile.ron` is migrated on the first run that
//!   finds no index: it becomes the hunter "Hunter" and is renamed
//!   `profile.ron.migrated`, never deleted.
//!
//! # Which store a run uses
//!
//! [`store_for`]: `--profile <file>` is one hunter in one file, as before (how
//! a test uses one); `--profiles-dir <dir>` is a whole set somewhere else; an
//! unattended run ([`crate::devtools::is_automated`]) keeps its hunters in
//! memory and never reads or writes the player's; anything else is the
//! player's, under `userdata`.
//!
//! The active hunter **is** the [`Profile`] resource, so everything that reads
//! it — the trophy count and the unlocks it opens, the trophy room, the
//! remembered hub choices — follows a switch without knowing hunters exist.
//! [`ProfilePath`] always names the active hunter's file, so the code that
//! saves a trophy or the hub's choices is unchanged too.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::profile::{Profile, ProfilePath};

/// Where the player's hunters live on a normal run.
pub const USERDATA: &str = "userdata";
/// The index, in the store's directory.
pub const INDEX_FILE: &str = "profiles.ron";
/// The hunters' own files, one each, under the store's directory.
pub const HUNTERS_DIR: &str = "profiles";
/// The single profile from before there were hunters.
pub const LEGACY_FILE: &str = "profile.ron";
/// The name a hunter is given when nobody has chosen one: the first launch,
/// the migrated profile, and the one that replaces the last hunter deleted.
pub const DEFAULT_NAME: &str = "Hunter";

/// The hunters' numbers, for a dev panel.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct HunterParams {
    /// The longest name that can be typed, in characters.
    pub max_name_chars: usize,
    /// The longest slug (file name) a name makes.
    pub max_slug_chars: usize,
}

impl Default for HunterParams {
    fn default() -> Self {
        Self {
            max_name_chars: 24,
            max_slug_chars: 32,
        }
    }
}

/// `userdata/profiles.ron`: the hunters' order, and who was hunting last.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Index {
    /// Slugs, in the order the hub lists them.
    pub order: Vec<String>,
    /// The slug of the hunter active when the game last ran.
    pub active: Option<String>,
}

impl Index {
    pub fn read(path: &Path) -> Result<Option<Self>, String> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.to_string()),
        };
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        ron::from_str::<Index>(text)
            .map(Some)
            .map_err(|err| err.to_string())
    }

    /// Atomically, as [`Profile::write`].
    pub fn write(&self, path: &Path) -> Result<(), String> {
        write_atomically(
            path,
            &ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
                .map_err(|err| err.to_string())?,
        )
    }
}

/// Write through a temporary file and a rename, so a crash mid-write cannot
/// leave half a file where the whole one was.
fn write_atomically(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|it| !it.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    }
    let partial = path.with_extension("ron.partial");
    fs::write(&partial, text).map_err(|err| err.to_string())?;
    fs::rename(&partial, path).map_err(|err| err.to_string())
}

/// Rename a file aside as `<file>.<why>` — or `<file>.<why>-2`, and so on,
/// so one set aside earlier is never replaced. Returns where it went.
pub fn set_aside(path: &Path, why: &str) -> Result<PathBuf, String> {
    for n in 1..1000 {
        let mut name = path.as_os_str().to_owned();
        if n == 1 {
            name.push(format!(".{why}"));
        } else {
            name.push(format!(".{why}-{n}"));
        }
        let aside = PathBuf::from(name);
        if !aside.exists() {
            return fs::rename(path, &aside)
                .map(|()| aside)
                .map_err(|err| err.to_string());
        }
    }
    Err(format!("no free name to set {} aside", path.display()))
}

/// Names Windows will not open as a file, whatever the extension.
const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// A file name from a hunter's name: lower-case ASCII letters and digits,
/// anything else a single `-`, none at either end, at most `max` long. No
/// path character can survive it. Never empty and never a name Windows
/// reserves.
pub fn slug(name: &str, max: usize) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    // ASCII only, so a byte count is a character count.
    out.truncate(max.max(1));
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        return "hunter".to_string();
    }
    if RESERVED.contains(&out.as_str()) {
        return format!("{out}-hunter");
    }
    out
}

/// [`slug`], made unique: `-2`, `-3`… until `taken` says no.
pub fn unique_slug(name: &str, max: usize, taken: impl Fn(&str) -> bool) -> String {
    let base = slug(name, max);
    if !taken(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|it| !taken(it))
        .unwrap_or(base)
}

/// Whether a character can be part of a name: what the hub's font draws.
pub fn name_char_ok(c: char) -> bool {
    c.is_ascii_alphanumeric() || " -'._".contains(c)
}

/// A name as typed, tidied: unknown characters dropped, spaces trimmed and
/// not doubled, cut to `max` characters. `None` if nothing is left.
pub fn clean_name(name: &str, max: usize) -> Option<String> {
    let mut out = String::new();
    for c in name.chars().filter(|it| name_char_ok(*it)) {
        if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        out.push(c);
    }
    let out: String = out.trim().chars().take(max.max(1)).collect();
    let out = out.trim().to_string();
    (!out.is_empty()).then_some(out)
}

/// Where a run's hunters are kept.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Store {
    /// In memory only: an unattended run, which must leave the player's
    /// hunters alone.
    #[default]
    Nowhere,
    /// `--profile <file>`: one hunter in one file, as before there were
    /// hunters.
    File(PathBuf),
    /// A directory holding [`INDEX_FILE`] and [`HUNTERS_DIR`]: `userdata`,
    /// or `--profiles-dir`.
    Directory(PathBuf),
}

/// The rule, as a function of the command line, so it can be tested without
/// running anything: `--profile` wins, then `--profiles-dir`; an automated
/// run keeps its hunters in memory; anything else is the player's.
pub fn store_for(args: &[String], automated: bool) -> Store {
    let value = |flag: &str| {
        args.iter()
            .position(|arg| arg == flag)
            .map(|at| args.get(at + 1).map(PathBuf::from))
    };
    match (value("--profile"), value("--profiles-dir")) {
        (Some(Some(file)), _) => Store::File(file),
        // A flag with nothing after it: nowhere, rather than the player's.
        (Some(None), _) | (_, Some(None)) => Store::Nowhere,
        (None, Some(Some(dir))) => Store::Directory(dir),
        (None, None) if automated => Store::Nowhere,
        (None, None) => Store::Directory(PathBuf::from(USERDATA)),
    }
}

/// One hunter, as the hub lists them.
#[derive(Clone, Debug, PartialEq)]
pub struct Hunter {
    /// The file name, without `.ron`. Fixed when the hunter is created.
    pub slug: String,
    pub name: String,
    /// Kept up to date for the inactive ones; for the active one the
    /// [`Profile`] resource is the truth.
    pub trophies: usize,
}

/// Every hunter, and which is hunting. The active one's profile is the
/// [`Profile`] resource, not kept here.
#[derive(Resource, Debug, Default)]
pub struct Hunters {
    pub store: Store,
    pub list: Vec<Hunter>,
    pub active: usize,
    /// Rises on every switch, so whatever was built from one hunter's profile
    /// — the trophy room — knows to rebuild for the next, even when the two
    /// have the same number of trophies.
    pub generation: u32,
    /// The inactive hunters' profiles on a [`Store::Nowhere`] run, which has
    /// nowhere else to keep them.
    kept: HashMap<String, Profile>,
    pub params: HunterParams,
}

impl Hunters {
    /// An empty set over a store, before [`load`](Self::load).
    pub fn over(store: Store, params: HunterParams) -> Self {
        Self {
            store,
            params,
            ..default()
        }
    }

    /// The directory the hunters' files are in, for a directory store.
    pub fn dir(&self) -> Option<PathBuf> {
        match &self.store {
            Store::Directory(root) => Some(root.join(HUNTERS_DIR)),
            _ => None,
        }
    }

    /// Where a hunter's profile is on disk. `None` on an unattended run.
    pub fn file_of(&self, slug: &str) -> Option<PathBuf> {
        match &self.store {
            Store::Nowhere => None,
            Store::File(file) => Some(file.clone()),
            Store::Directory(root) => Some(root.join(HUNTERS_DIR).join(format!("{slug}.ron"))),
        }
    }

    /// The active hunter's file: what [`ProfilePath`] should say.
    pub fn active_path(&self) -> Option<PathBuf> {
        self.list
            .get(self.active)
            .and_then(|it| self.file_of(&it.slug))
    }

    pub fn active_hunter(&self) -> Option<&Hunter> {
        self.list.get(self.active)
    }

    /// Whether hunters can be added and removed: not with `--profile`, which
    /// names one file.
    pub fn can_add(&self) -> bool {
        !matches!(self.store, Store::File(_))
    }

    fn index(&self) -> Index {
        Index {
            order: self.list.iter().map(|it| it.slug.clone()).collect(),
            active: self.active_hunter().map(|it| it.slug.clone()),
        }
    }

    fn write_index(&self) -> Result<(), String> {
        match &self.store {
            Store::Directory(root) => self.index().write(&root.join(INDEX_FILE)),
            _ => Ok(()),
        }
    }

    fn read(&self, slug: &str) -> Result<Option<Profile>, String> {
        match self.file_of(slug) {
            Some(file) => Profile::read(&file),
            None => Ok(self.kept.get(slug).cloned()),
        }
    }

    fn write(&mut self, slug: &str, profile: &Profile) -> Result<(), String> {
        match self.file_of(slug) {
            Some(file) => profile.write(&file),
            None => {
                self.kept.insert(slug.to_string(), profile.clone());
                Ok(())
            }
        }
    }

    /// Whether a slug is in use: by a hunter, or by any file at all.
    fn taken(&self, slug: &str) -> bool {
        self.list.iter().any(|it| it.slug == slug)
            || self.kept.contains_key(slug)
            || self.file_of(slug).is_some_and(|it| it.exists())
    }

    fn new_slug(&self, name: &str) -> String {
        unique_slug(name, self.params.max_slug_chars, |it| self.taken(it))
    }

    /// Read the store: the index, every hunter's file, migrating the old
    /// single profile if this is the first run with hunters. Returns the set
    /// and the active hunter's profile. Never fails: whatever cannot be read
    /// is set aside and reported, and a store with no hunters gets one,
    /// named [`DEFAULT_NAME`], without asking.
    pub fn load(store: Store, params: HunterParams) -> (Self, Profile) {
        let mut hunters = Self {
            store: store.clone(),
            params,
            ..default()
        };
        let profile = match store {
            Store::Nowhere => {
                info!("Hunters: none on file this run (unattended); kept in memory only");
                hunters.list.push(Hunter {
                    slug: slug(DEFAULT_NAME, hunters.params.max_slug_chars),
                    name: DEFAULT_NAME.to_string(),
                    trophies: 0,
                });
                Profile {
                    name: DEFAULT_NAME.to_string(),
                    ..default()
                }
            }
            Store::File(file) => hunters.load_file(&file),
            Store::Directory(root) => hunters.load_directory(&root),
        };
        (hunters, profile)
    }

    /// `--profile <file>`: one hunter, read as the profile always was.
    fn load_file(&mut self, file: &Path) -> Profile {
        let stem = file
            .file_stem()
            .map(|it| it.to_string_lossy().to_string())
            .unwrap_or_else(|| "hunter".into());
        let mut profile = match Profile::read(file) {
            Ok(Some(read)) => {
                info!(
                    "Profile: {} trophies from {}",
                    read.trophies.len(),
                    file.display()
                );
                read
            }
            Ok(None) => {
                info!("Profile: no {} yet, starting a new one", file.display());
                Profile::default()
            }
            Err(err) => {
                match set_aside(file, "unreadable") {
                    Ok(aside) => error!(
                        "Profile: {} could not be read ({err}); kept as {} and starting a new one",
                        file.display(),
                        aside.display()
                    ),
                    Err(move_err) => {
                        error!(
                            "Profile: {} could not be read ({err}) or set aside ({move_err}); \
                             trophies will not be saved this run",
                            file.display()
                        );
                        self.store = Store::Nowhere;
                    }
                }
                Profile::default()
            }
        };
        if profile.name.trim().is_empty() {
            profile.name = DEFAULT_NAME.to_string();
        }
        self.list.push(Hunter {
            slug: stem,
            name: profile.name.clone(),
            trophies: profile.trophies.len(),
        });
        profile
    }

    fn load_directory(&mut self, root: &Path) -> Profile {
        let index_path = root.join(INDEX_FILE);
        let dir = root.join(HUNTERS_DIR);
        let (mut index, had_index) = match Index::read(&index_path) {
            Ok(Some(index)) => (index, true),
            Ok(None) => (Index::default(), false),
            Err(err) => {
                match set_aside(&index_path, "unreadable") {
                    Ok(aside) => error!(
                        "Hunters: {} could not be read ({err}); kept as {}; the hunters are \
                         listed from {} instead",
                        index_path.display(),
                        aside.display(),
                        dir.display()
                    ),
                    Err(move_err) => error!(
                        "Hunters: {} could not be read ({err}) or set aside ({move_err})",
                        index_path.display()
                    ),
                }
                // It existed, so whatever migration there was to do is done.
                (Index::default(), true)
            }
        };
        let read_index = index.clone();

        if !had_index && let Some(migrated) = self.migrate(root) {
            index.order.insert(0, migrated.clone());
            index.active.get_or_insert(migrated);
        }

        // Every `.ron` in the directory is a hunter: those the index orders
        // first, in its order, then any others by name.
        let mut on_disk: Vec<String> = fs::read_dir(&dir)
            .map(|entries| {
                entries
                    .filter_map(|it| it.ok().map(|it| it.path()))
                    .filter(|it| it.is_file() && it.extension().is_some_and(|it| it == "ron"))
                    .filter_map(|it| it.file_stem().map(|it| it.to_string_lossy().to_string()))
                    .collect()
            })
            .unwrap_or_default();
        on_disk.sort();
        let mut order: Vec<String> = Vec::new();
        for slug in index.order.iter().chain(&on_disk) {
            if on_disk.contains(slug) && !order.contains(slug) {
                order.push(slug.clone());
            }
        }

        let mut profiles = Vec::new();
        for slug in order {
            let file = dir.join(format!("{slug}.ron"));
            match Profile::read(&file) {
                Ok(Some(mut profile)) => {
                    if profile.name.trim().is_empty() {
                        profile.name = DEFAULT_NAME.to_string();
                    }
                    self.list.push(Hunter {
                        slug: slug.clone(),
                        name: profile.name.clone(),
                        trophies: profile.trophies.len(),
                    });
                    profiles.push(profile);
                }
                Ok(None) => {}
                Err(err) => match set_aside(&file, "unreadable") {
                    Ok(aside) => error!(
                        "Hunters: {} could not be read ({err}); kept as {}",
                        file.display(),
                        aside.display()
                    ),
                    // Left where it is, unlisted, so nothing writes over it:
                    // its slug stays taken because the file exists.
                    Err(move_err) => error!(
                        "Hunters: {} could not be read ({err}) or set aside ({move_err}); \
                         left alone",
                        file.display()
                    ),
                },
            }
        }

        self.active = index
            .active
            .as_ref()
            .and_then(|active| self.list.iter().position(|it| &it.slug == active))
            .unwrap_or(0);
        let profile = if profiles.is_empty() {
            let fresh = self.add_default();
            info!(
                "Hunters: none yet in {}; starting \"{DEFAULT_NAME}\"",
                dir.display()
            );
            fresh
        } else {
            profiles.swap_remove(self.active)
        };
        if self.index() != read_index
            && let Err(err) = self.write_index()
        {
            error!("Hunters: could not write {}: {err}", index_path.display());
        }
        info!(
            "Hunters: {} in {}; hunting as {} ({} trophies)",
            self.list.len(),
            dir.display(),
            profile.name,
            profile.trophies.len()
        );
        profile
    }

    /// The single `profile.ron` from before there were hunters becomes the
    /// hunter "Hunter", and the old file is renamed aside — never deleted.
    /// Returns the new hunter's slug.
    fn migrate(&mut self, root: &Path) -> Option<String> {
        let legacy = root.join(LEGACY_FILE);
        let mut profile = match Profile::read(&legacy) {
            Ok(Some(profile)) => profile,
            Ok(None) => return None,
            Err(err) => {
                match set_aside(&legacy, "unreadable") {
                    Ok(aside) => error!(
                        "Hunters: the old {} could not be read ({err}); kept as {}",
                        legacy.display(),
                        aside.display()
                    ),
                    Err(move_err) => error!(
                        "Hunters: the old {} could not be read ({err}) or set aside ({move_err})",
                        legacy.display()
                    ),
                }
                return None;
            }
        };
        if profile.name.trim().is_empty() {
            profile.name = DEFAULT_NAME.to_string();
        }
        let slug = self.new_slug(&profile.name);
        if let Err(err) = self.write(&slug, &profile) {
            error!(
                "Hunters: could not move the old {} into a hunter ({err}); it is left as it was",
                legacy.display()
            );
            return None;
        }
        match set_aside(&legacy, "migrated") {
            Ok(aside) => info!(
                "Hunters: the old {} ({} trophies) is now the hunter \"{}\"; the old file is \
                 kept as {}",
                legacy.display(),
                profile.trophies.len(),
                profile.name,
                aside.display()
            ),
            // Harmless: the index now exists, so it is not migrated again.
            Err(err) => warn!(
                "Hunters: the old {} became \"{}\" but could not be renamed aside: {err}",
                legacy.display(),
                profile.name
            ),
        }
        Some(slug)
    }

    /// Add a hunter named [`DEFAULT_NAME`] and make it active. For a store
    /// with no hunters at all.
    fn add_default(&mut self) -> Profile {
        let fresh = Profile {
            name: DEFAULT_NAME.to_string(),
            ..default()
        };
        let slug = self.new_slug(DEFAULT_NAME);
        if let Err(err) = self.write(&slug, &fresh) {
            error!("Hunters: could not save the new hunter: {err}");
        }
        self.list.push(Hunter {
            slug,
            name: fresh.name.clone(),
            trophies: 0,
        });
        self.active = self.list.len() - 1;
        self.generation = self.generation.wrapping_add(1);
        fresh
    }

    /// Save the active hunter, then make another one active: `profile` is
    /// the active profile (the resource), and is replaced by theirs. The
    /// other hunter is read **first**, so one whose file cannot be read is
    /// not switched to and nothing is lost.
    pub fn switch(&mut self, to: usize, profile: &mut Profile) -> Result<(), String> {
        let Some(target) = self.list.get(to).cloned() else {
            return Err("no such hunter".into());
        };
        if to == self.active {
            return Ok(());
        }
        let mut incoming = match self.read(&target.slug) {
            Ok(Some(read)) => read,
            Ok(None) => return Err(format!("{}'s profile is missing", target.name)),
            Err(err) => {
                return Err(format!(
                    "{}'s profile could not be read: {err}",
                    target.name
                ));
            }
        };
        if incoming.name.trim().is_empty() {
            incoming.name = target.name.clone();
        }
        self.save_active(profile)?;
        self.list[to].trophies = incoming.trophies.len();
        *profile = incoming;
        self.active = to;
        self.generation = self.generation.wrapping_add(1);
        if let Err(err) = self.write_index() {
            error!("Hunters: could not write the index: {err}");
        }
        info!(
            "Hunters: now hunting as {} ({} trophies)",
            profile.name,
            profile.trophies.len()
        );
        Ok(())
    }

    /// Write the active hunter's profile where it belongs.
    pub fn save_active(&mut self, profile: &Profile) -> Result<(), String> {
        let Some(active) = self.list.get(self.active).cloned() else {
            return Ok(());
        };
        self.write(&active.slug, profile)?;
        self.list[self.active].trophies = profile.trophies.len();
        Ok(())
    }

    /// A new hunter, with nothing yet, made active. Returns where they are
    /// in the list.
    pub fn create(&mut self, name: &str, profile: &mut Profile) -> Result<usize, String> {
        if !self.can_add() {
            return Err("a --profile run keeps a single hunter".into());
        }
        let Some(name) = clean_name(name, self.params.max_name_chars) else {
            return Err("a hunter needs a name".into());
        };
        let slug = self.new_slug(&name);
        let fresh = Profile {
            name: name.clone(),
            ..default()
        };
        self.write(&slug, &fresh)?;
        self.list.push(Hunter {
            slug,
            name,
            trophies: 0,
        });
        let at = self.list.len() - 1;
        if let Err(err) = self.switch(at, profile) {
            // Listed and saved, just not active.
            let _ = self.write_index();
            return Err(err);
        }
        Ok(at)
    }

    /// A new name for a hunter. The file keeps its slug.
    pub fn rename(&mut self, at: usize, name: &str, profile: &mut Profile) -> Result<(), String> {
        let Some(hunter) = self.list.get(at).cloned() else {
            return Err("no such hunter".into());
        };
        let Some(name) = clean_name(name, self.params.max_name_chars) else {
            return Err("a hunter needs a name".into());
        };
        if at == self.active {
            let before = std::mem::replace(&mut profile.name, name.clone());
            if let Err(err) = self.write(&hunter.slug, profile) {
                profile.name = before;
                return Err(err);
            }
        } else {
            let mut other = match self.read(&hunter.slug) {
                Ok(Some(read)) => read,
                Ok(None) => return Err(format!("{}'s profile is missing", hunter.name)),
                Err(err) => {
                    return Err(format!(
                        "{}'s profile could not be read: {err}",
                        hunter.name
                    ));
                }
            };
            other.name = name.clone();
            self.write(&hunter.slug, &other)?;
        }
        info!("Hunters: {} is now {name}", hunter.name);
        self.list[at].name = name;
        Ok(())
    }

    /// Forget a hunter, and remove their file: Andrew, 2026-12-17, "delete
    /// the file as well". The hub asks first ("... for good?").
    /// Deleting the active one makes the next (or the one before) active;
    /// deleting the last of them leaves a fresh [`DEFAULT_NAME`] in their
    /// place.
    pub fn delete(&mut self, at: usize, profile: &mut Profile) -> Result<(), String> {
        if !self.can_add() {
            return Err("a --profile run keeps a single hunter".into());
        }
        let Some(hunter) = self.list.get(at).cloned() else {
            return Err("no such hunter".into());
        };
        if at == self.active && self.list.len() > 1 {
            let to = if at + 1 < self.list.len() {
                at + 1
            } else {
                at - 1
            };
            self.switch(to, profile)?;
        }
        match self.file_of(&hunter.slug) {
            Some(file) if file.exists() => {
                fs::remove_file(&file)
                    .map_err(|err| format!("could not remove {}: {err}", file.display()))?;
                info!(
                    "Hunters: {} deleted, and their file {}",
                    hunter.name,
                    file.display()
                );
            }
            Some(_) => {}
            None => {
                self.kept.remove(&hunter.slug);
            }
        }
        self.list.remove(at);
        if self.active > at {
            self.active -= 1;
        }
        if self.list.is_empty() {
            *profile = self.add_default();
        }
        self.active = self.active.min(self.list.len() - 1);
        if let Err(err) = self.write_index() {
            error!("Hunters: could not write the index: {err}");
        }
        Ok(())
    }
}

/// Read the hunters at startup, and make the active one the profile.
pub fn load_hunters(
    mut hunters: ResMut<Hunters>,
    mut profile: ResMut<Profile>,
    mut path: ResMut<ProfilePath>,
) {
    let store = hunters.store.clone();
    let params = hunters.params.clone();
    let (loaded, active) = Hunters::load(store, params);
    *hunters = loaded;
    *profile = active;
    path.0 = hunters.active_path();
}

/// The three hunters `--profiles-shot` photographs, with very different
/// records and remembered choices: the sample trophy room, a hunter with
/// two, and one with none and nothing remembered.
pub fn sample_hunters() -> Vec<Profile> {
    use crate::hub::{HuntChoice, Remembered};
    use crate::weapons::Rifle;
    use crate::world::heightfield::Biome;
    let full = crate::profile::sample_profile();
    let two = full.trophies[1..3].to_vec();
    vec![
        Profile {
            name: "Muldoon".into(),
            last_hunt: Some(Remembered {
                biome: Biome::Glacier,
                hunt: HuntChoice::Named,
                rifle: Rifle::default(),
                quarry: Some("Yeti".into()),
                darts: false,
            }),
            ..full
        },
        Profile {
            name: "Ellie".into(),
            trophies: two,
            last_hunt: Some(Remembered {
                biome: Biome::Tropical,
                hunt: HuntChoice::Survive,
                rifle: *Rifle::ALL.last().unwrap_or(&Rifle::default()),
                quarry: None,
                darts: false,
            }),
            ..default()
        },
        Profile {
            name: "Newcomer".into(),
            ..default()
        },
    ]
}

/// Write [`sample_hunters`] into a new store at `root`, the first active.
/// Refuses a directory that already holds hunters: this never writes over
/// anyone's.
pub fn seed_sample_store(root: &Path, params: &HunterParams) -> Result<(), String> {
    if root.join(INDEX_FILE).exists() || root.join(HUNTERS_DIR).exists() {
        return Err(format!("{} already holds hunters", root.display()));
    }
    let mut index = Index::default();
    for profile in sample_hunters() {
        let slug = slug(&profile.name, params.max_slug_chars);
        profile.write(&root.join(HUNTERS_DIR).join(format!("{slug}.ron")))?;
        index.order.push(slug);
    }
    index.active = index.order.first().cloned();
    index.write(&root.join(INDEX_FILE))
}

/// Where `--profiles-shot` keeps its hunters when not given a
/// `--profiles-dir`: a directory of its own under the system's temp, never
/// `userdata`.
pub fn shot_store_dir() -> PathBuf {
    std::env::temp_dir().join(format!("rustivores-profiles-shot-{}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::{Choices, HuntChoice, Remembered};
    use crate::world::heightfield::Biome;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|it| it.to_string()).collect()
    }

    /// A temporary store of a test's own.
    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "rustivores-hunters-test-{name}-{}",
            std::process::id()
        ));
        fs::remove_dir_all(&root).ok();
        root
    }

    /// Slugs are file names that cannot escape the directory, cannot collide
    /// and cannot be names Windows refuses.
    #[test]
    fn names_become_safe_unique_slugs() {
        assert_eq!(slug("Muldoon", 32), "muldoon");
        assert_eq!(slug("Ellie Sattler", 32), "ellie-sattler");
        assert_eq!(slug("  ../..\\evil:name*?  ", 32), "evil-name");
        assert_eq!(slug("C:\\Windows\\System32", 32), "c-windows-system32");
        assert_eq!(slug("///", 32), "hunter");
        assert_eq!(slug("", 32), "hunter");
        assert_eq!(slug("Ærøskøbing", 32), "r-sk-bing");
        assert_eq!(slug("CON", 32), "con-hunter");
        assert_eq!(
            slug("a very long name indeed, far too long", 10),
            "a-very-lon"
        );
        assert_eq!(slug("abcdefghi-jkl", 10), "abcdefghi");
        for name in ["../x", "a/b", "a\\b", "a:b", "a.b", "..", "."] {
            let it = slug(name, 32);
            assert!(
                it.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "{name} -> {it}"
            );
            assert!(!it.starts_with('-') && !it.ends_with('-'));
        }
        let taken = ["hunter", "hunter-2", "rex"];
        let is_taken = |it: &str| taken.contains(&it);
        assert_eq!(unique_slug("Hunter", 32, is_taken), "hunter-3");
        assert_eq!(unique_slug("Rex", 32, is_taken), "rex-2");
        assert_eq!(unique_slug("Grant", 32, is_taken), "grant");

        assert_eq!(
            clean_name("  Ellie   Sattler ", 24),
            Some("Ellie Sattler".into())
        );
        assert_eq!(clean_name("a/b\\c", 24), Some("abc".into()));
        assert_eq!(clean_name("   ", 24), None);
        assert_eq!(clean_name("abcdefgh", 4), Some("abcd".into()));

        // Two hunters with the same name get files of their own.
        let root = temp_root("unique");
        let (mut hunters, mut profile) =
            Hunters::load(Store::Directory(root.clone()), HunterParams::default());
        hunters.create("Rex", &mut profile).expect("first");
        hunters.create("rex", &mut profile).expect("second");
        let slugs: Vec<_> = hunters.list.iter().map(|it| it.slug.as_str()).collect();
        assert_eq!(slugs, ["hunter", "rex", "rex-2"]);
        fs::remove_dir_all(&root).ok();
    }

    /// The index survives the file, and a store read back lists the same
    /// hunters in the same order with the same one active.
    #[test]
    fn the_index_survives_the_round_trip() {
        let root = temp_root("index");
        let index = Index {
            order: vec!["b".into(), "a".into()],
            active: Some("a".into()),
        };
        index.write(&root.join(INDEX_FILE)).expect("write");
        assert_eq!(Index::read(&root.join(INDEX_FILE)), Ok(Some(index)));
        assert_eq!(Index::read(&root.join("nothing.ron")), Ok(None));
        fs::remove_dir_all(&root).ok();

        let params = HunterParams::default();
        seed_sample_store(&root, &params).expect("seed");
        let (mut hunters, mut profile) = Hunters::load(Store::Directory(root.clone()), params);
        let names: Vec<_> = hunters.list.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names, ["Muldoon", "Ellie", "Newcomer"]);
        let counts: Vec<_> = hunters.list.iter().map(|it| it.trophies).collect();
        assert_eq!(counts, [9, 2, 0]);
        assert_eq!(hunters.active, 0);
        assert_eq!(profile.name, "Muldoon");
        hunters.switch(2, &mut profile).expect("switch");
        let read = Index::read(&root.join(INDEX_FILE))
            .expect("read")
            .expect("there");
        assert_eq!(read.order, ["muldoon", "ellie", "newcomer"]);
        assert_eq!(read.active.as_deref(), Some("newcomer"));

        // Read again: the last active is active again.
        let (again, profile) =
            Hunters::load(Store::Directory(root.clone()), HunterParams::default());
        assert_eq!(again.active, 2);
        assert_eq!(profile.name, "Newcomer");

        // An index lost: the hunters are still all there, from their files.
        fs::remove_file(root.join(INDEX_FILE)).expect("remove");
        let (again, _) = Hunters::load(Store::Directory(root.clone()), HunterParams::default());
        assert_eq!(again.list.len(), 3);

        // An unreadable hunter is set aside, never written over.
        fs::write(root.join(HUNTERS_DIR).join("ellie.ron"), "not ron at all (").expect("x");
        let (again, _) = Hunters::load(Store::Directory(root.clone()), HunterParams::default());
        assert_eq!(again.list.len(), 2);
        assert!(root.join(HUNTERS_DIR).join("ellie.ron.unreadable").exists());
        fs::remove_dir_all(&root).ok();
    }

    /// The old single `profile.ron` becomes a hunter named "Hunter", trophies
    /// and remembered choices intact; the old file is renamed aside, not
    /// deleted; and it is migrated once only.
    #[test]
    fn the_old_profile_becomes_a_hunter() {
        let root = temp_root("migrate");
        let mut old = crate::profile::sample_profile();
        // From before there were hunters: no name.
        old.name = String::new();
        old.last_hunt = Some(Remembered {
            biome: Biome::Glacier,
            hunt: HuntChoice::Named,
            rifle: Default::default(),
            quarry: Some("Yeti".into()),
            darts: false,
        });
        old.write(&root.join(LEGACY_FILE)).expect("write");
        let (hunters, profile) =
            Hunters::load(Store::Directory(root.clone()), HunterParams::default());
        assert_eq!(hunters.list.len(), 1);
        assert_eq!(profile.name, DEFAULT_NAME);
        assert_eq!(profile.trophies, old.trophies);
        assert_eq!(profile.last_hunt, old.last_hunt);
        assert!(!root.join(LEGACY_FILE).exists());
        let kept = root.join("profile.ron.migrated");
        assert_eq!(Profile::read(&kept).expect("read").expect("kept"), old);
        assert!(root.join(HUNTERS_DIR).join("hunter.ron").exists());
        assert!(root.join(INDEX_FILE).exists());

        // A profile.ron that turns up again later is not migrated twice.
        old.write(&root.join(LEGACY_FILE)).expect("write");
        let (again, _) = Hunters::load(Store::Directory(root.clone()), HunterParams::default());
        assert_eq!(again.list.len(), 1);
        assert!(root.join(LEGACY_FILE).exists());

        // A first launch with nothing at all: one hunter, made silently.
        let empty = temp_root("first-launch");
        let (fresh, profile) =
            Hunters::load(Store::Directory(empty.clone()), HunterParams::default());
        assert_eq!(fresh.list.len(), 1);
        assert_eq!(profile.name, DEFAULT_NAME);
        assert!(profile.trophies.is_empty());
        assert!(empty.join(HUNTERS_DIR).join("hunter.ron").exists());
        fs::remove_dir_all(&root).ok();
        fs::remove_dir_all(&empty).ok();
    }

    /// Switching keeps each hunter's trophies and remembered choices their
    /// own, on disk and in memory alike.
    #[test]
    fn switching_keeps_each_hunters_own() {
        let root = temp_root("switch");
        let params = HunterParams::default();
        seed_sample_store(&root, &params).expect("seed");
        for store in [Store::Directory(root.clone()), Store::Nowhere] {
            let (mut hunters, mut profile) = Hunters::load(store.clone(), params.clone());
            if store == Store::Nowhere {
                // An unattended run starts with one; give it the samples.
                hunters.list.clear();
                for sample in sample_hunters() {
                    let slug = slug(&sample.name, 32);
                    hunters.kept.insert(slug.clone(), sample.clone());
                    hunters.list.push(Hunter {
                        slug,
                        name: sample.name.clone(),
                        trophies: sample.trophies.len(),
                    });
                }
                profile = sample_hunters().remove(0);
            }
            let samples = sample_hunters();
            // The first hunter changes their choices, then hands over.
            let mut choices = Choices::default();
            samples[0]
                .last_hunt
                .as_ref()
                .expect("remembered")
                .restore(&mut choices);
            choices.set_biome(Biome::Tropical);
            profile.last_hunt = Some(Remembered::of(&choices));
            let generation = hunters.generation;
            hunters.switch(1, &mut profile).expect("to Ellie");
            assert_ne!(hunters.generation, generation);
            assert_eq!(profile.name, "Ellie");
            assert_eq!(profile.trophies, samples[1].trophies);
            assert_eq!(profile.last_hunt, samples[1].last_hunt);
            hunters.switch(2, &mut profile).expect("to Newcomer");
            assert!(profile.trophies.is_empty());
            assert_eq!(profile.last_hunt, None);
            hunters.switch(0, &mut profile).expect("back");
            assert_eq!(profile.trophies, samples[0].trophies);
            assert_eq!(
                profile.last_hunt.as_ref().map(|it| it.biome),
                Some(Biome::Tropical),
                "the choices made before switching away were kept"
            );
            assert_eq!(
                hunters
                    .list
                    .iter()
                    .map(|it| it.trophies)
                    .collect::<Vec<_>>(),
                [9, 2, 0]
            );
            // Rename one that is not active, and the active one.
            hunters
                .rename(1, "Dr Sattler", &mut profile)
                .expect("rename");
            hunters.rename(0, "Robert", &mut profile).expect("rename");
            assert_eq!(profile.name, "Robert");
            hunters.switch(1, &mut profile).expect("to Ellie");
            assert_eq!(profile.name, "Dr Sattler");
            assert_eq!(hunters.list[1].slug, "ellie", "the file keeps its name");
        }
        fs::remove_dir_all(&root).ok();
    }

    /// Deleting: the active one hands over to another; the last one leaves
    /// a fresh default; the file goes too, with nothing set aside (Andrew,
    /// 2026-12-17: "delete the file as well").
    #[test]
    fn deleting_the_last_hunter_leaves_a_fresh_one() {
        let root = temp_root("delete");
        let params = HunterParams::default();
        seed_sample_store(&root, &params).expect("seed");
        let (mut hunters, mut profile) = Hunters::load(Store::Directory(root.clone()), params);
        let dir = root.join(HUNTERS_DIR);
        hunters
            .delete(0, &mut profile)
            .expect("delete the active one");
        assert_eq!(profile.name, "Ellie");
        assert_eq!(hunters.list.len(), 2);
        assert_eq!(hunters.active, 0);
        assert!(!dir.join("muldoon.ron").exists());
        assert!(
            !dir.join("muldoon.ron.deleted").exists(),
            "the file is removed, not set aside"
        );
        hunters
            .delete(1, &mut profile)
            .expect("delete an inactive one");
        assert_eq!(profile.name, "Ellie");
        hunters.delete(0, &mut profile).expect("delete the last");
        assert_eq!(hunters.list.len(), 1);
        assert_eq!(profile.name, DEFAULT_NAME);
        assert!(profile.trophies.is_empty());
        assert_eq!(hunters.active_path(), Some(dir.join("hunter.ron")));
        // Made again under the same name and deleted again: still nothing
        // left of either.
        hunters.create("Ellie", &mut profile).expect("again");
        let again = hunters.list.iter().position(|it| it.name == "Ellie");
        hunters
            .delete(again.expect("there"), &mut profile)
            .expect("delete again");
        let mut left: Vec<String> = fs::read_dir(&dir)
            .expect("the hunters' directory")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["hunter.ron"], "only the one hunter left has a file");
        let (read, _) = Hunters::load(Store::Directory(root.clone()), HunterParams::default());
        assert_eq!(read.list.len(), 1);
        fs::remove_dir_all(&root).ok();

        // In memory, the same.
        let (mut hunters, mut profile) = Hunters::load(Store::Nowhere, HunterParams::default());
        hunters.create("Rex", &mut profile).expect("create");
        hunters.delete(1, &mut profile).expect("delete");
        hunters.delete(0, &mut profile).expect("delete the last");
        assert_eq!(hunters.list.len(), 1);
        assert_eq!(profile.name, DEFAULT_NAME);
    }

    /// `--profile` keeps working, as one hunter in one file that cannot be
    /// added to or deleted.
    #[test]
    fn a_profile_flag_is_one_hunter_in_one_file() {
        let root = temp_root("single");
        let file = root.join("test.ron");
        crate::profile::sample_profile()
            .write(&file)
            .expect("write");
        let (mut hunters, mut profile) =
            Hunters::load(Store::File(file.clone()), HunterParams::default());
        assert_eq!(hunters.list.len(), 1);
        assert_eq!(profile.trophies.len(), 9);
        assert_eq!(hunters.active_path(), Some(file.clone()));
        assert!(hunters.create("Rex", &mut profile).is_err());
        assert!(hunters.delete(0, &mut profile).is_err());
        hunters.rename(0, "Rex", &mut profile).expect("rename");
        assert_eq!(
            Profile::read(&file).expect("read").expect("there").name,
            "Rex"
        );
        assert!(!root.join(INDEX_FILE).exists() && !root.join(HUNTERS_DIR).exists());
        fs::remove_dir_all(&root).ok();
    }

    /// An unattended run never touches the player's hunters: the rule sends
    /// it nowhere, and everything a run can do to hunters — create, rename,
    /// switch, delete — leaves `userdata/profiles*` exactly as it was.
    #[test]
    fn automated_runs_do_not_touch_the_real_hunters() {
        for flag in [
            "--session-test",
            "--shot",
            "--hub-shot",
            "--trophy-shot",
            "--profiles-shot",
        ] {
            assert_eq!(store_for(&args(&[flag]), true), Store::Nowhere, "{flag}");
        }
        assert_eq!(
            store_for(&args(&[]), false),
            Store::Directory(PathBuf::from(USERDATA))
        );
        assert_eq!(
            store_for(&args(&["--session-test", "--profile", "x/test.ron"]), true),
            Store::File(PathBuf::from("x/test.ron"))
        );
        assert_eq!(
            store_for(&args(&["--profile", "y.ron"]), false),
            Store::File(PathBuf::from("y.ron"))
        );
        assert_eq!(
            store_for(&args(&["--profiles-shot", "--profiles-dir", "d"]), true),
            Store::Directory(PathBuf::from("d"))
        );
        assert_eq!(store_for(&args(&["--profile"]), false), Store::Nowhere);
        assert_eq!(store_for(&args(&["--profiles-dir"]), false), Store::Nowhere);
        // The shot's own store is under the system's temp, not `userdata`.
        let shot = shot_store_dir();
        assert!(shot.starts_with(std::env::temp_dir()));
        assert!(!shot.starts_with(USERDATA));

        // And in practice: snapshot userdata/profiles*, do everything to an
        // unattended run's hunters, and find it unchanged.
        let snapshot = || {
            let mut seen = Vec::new();
            let mut visit = vec![PathBuf::from(USERDATA).join(INDEX_FILE)];
            visit.push(PathBuf::from(USERDATA).join(HUNTERS_DIR));
            visit.push(PathBuf::from(USERDATA).join(LEGACY_FILE));
            while let Some(path) = visit.pop() {
                let Ok(meta) = fs::metadata(&path) else {
                    seen.push((path, None));
                    continue;
                };
                if meta.is_dir()
                    && let Ok(entries) = fs::read_dir(&path)
                {
                    visit.extend(entries.filter_map(|it| it.ok().map(|it| it.path())));
                }
                seen.push((path, Some((meta.len(), meta.modified().ok()))));
            }
            seen.sort();
            seen
        };
        let before = snapshot();
        let (mut hunters, mut profile) = Hunters::load(Store::Nowhere, HunterParams::default());
        assert_eq!(hunters.active_path(), None);
        hunters.create("Rex", &mut profile).expect("create");
        hunters.rename(1, "Rexy", &mut profile).expect("rename");
        hunters.switch(0, &mut profile).expect("switch");
        hunters.save_active(&profile).expect("save");
        hunters.delete(1, &mut profile).expect("delete");
        hunters.delete(0, &mut profile).expect("delete");
        assert_eq!(snapshot(), before);
    }
}
