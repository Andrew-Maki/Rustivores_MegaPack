//! Trophy progression: what a profile's lifetime count of trophies opens.
//!
//! DESIGN.md, "Trophies count, but they are not worth points": every trophy
//! is worth exactly one, and **how many** a profile has taken over its
//! lifetime — [`Profile::trophies`]`.len()`, and nothing else — widens the
//! armoury. Andrew's calls for trophy progression, 2026-12-14, set what opens
//! and when (every count a slider in [`WeaponParams`]):
//!
//! | Opens | At | |
//! | --- | --- | --- |
//! | Lever-action rifle | 2 | survival |
//! | Heavy semi-auto, .600 Nitro double, crossbow | 4 | survival |
//! | Longer-range dart rifle | 5 | the tranquiliser |
//! | Shotgun | 6 | survival |
//! | Faster-acting darts | 8 | the tranquiliser |
//!
//! The semi-auto, the double rifle and the bow are every profile's from the
//! start. The dart upgrades are **upgrades to the one gun a trophy hunt
//! carries**, applied wherever the tranquiliser is built for a hunt
//! ([`Unlocked::gun`]) — never a second gun to switch to, so a trophy hunter
//! still carries nothing lethal, whatever the count.
//!
//! **Upgrades appear next hunt** (Andrew, 2026-12-15). A capture that
//! crosses a threshold is announced at once, but the hunt goes on with what
//! the hunter landed with: [`Unlocked`] is the count **carried into this
//! hunt** ([`Session::carried`]), and the perks read the same figure. The
//! hub, where the next hunt is chosen, shows the count as it stands.
//!
//! Locks are the hub's business: it shows a locked weapon and will not let it
//! be chosen. The dev panel and `--rifle` are development and ignore them.

use bevy::prelude::*;

use crate::hub::Hub;
use crate::profile::Profile;
use crate::session::Session;
use crate::weapons::{Gun, Rifle, Weapon, WeaponParams};

/// The trophy count a survival weapon opens at, or `None` for the three
/// every profile has from the start.
pub fn unlocks_at(rifle: Rifle, params: &WeaponParams) -> Option<usize> {
    let at = match rifle {
        Rifle::SemiAuto | Rifle::Double | Rifle::Bow => return None,
        Rifle::Lever => params.lever_unlock,
        Rifle::HeavySemi => params.heavy_unlock,
        Rifle::Nitro => params.nitro_unlock,
        Rifle::Crossbow => params.crossbow_unlock,
        Rifle::Shotgun => params.shotgun_unlock,
        Rifle::Mp5 => params.mp5_unlock,
    };
    Some(at as usize)
}

/// Whether a profile with `trophies` may take this weapon on a survival hunt.
pub fn rifle_unlocked(rifle: Rifle, trophies: usize, params: &WeaponParams) -> bool {
    unlocks_at(rifle, params).is_none_or(|at| trophies >= at)
}

/// The tranquiliser's two upgrades, in the order they open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DartUpgrade {
    /// "A longer-range dart rifle": a faster, flatter dart that carries
    /// further.
    LongRange,
    /// "Then faster-acting darts": a shorter onset.
    FastActing,
}

impl DartUpgrade {
    pub const ALL: [DartUpgrade; 2] = [DartUpgrade::LongRange, DartUpgrade::FastActing];

    pub fn name(self) -> &'static str {
        match self {
            DartUpgrade::LongRange => "longer-range dart rifle",
            DartUpgrade::FastActing => "faster-acting darts",
        }
    }

    pub fn unlocks_at(self, params: &WeaponParams) -> usize {
        match self {
            DartUpgrade::LongRange => params.long_dart_unlock as usize,
            DartUpgrade::FastActing => params.fast_dart_unlock as usize,
        }
    }

    pub fn unlocked(self, trophies: usize, params: &WeaponParams) -> bool {
        trophies >= self.unlocks_at(params)
    }
}

/// The tranquiliser a profile with `trophies` carries: the base gun, with the
/// longer-range dart rifle's speed, range and sight once that is open.
pub fn tranquiliser(trophies: usize, params: &WeaponParams) -> Gun {
    let base = params.gun(Weapon::Tranquiliser);
    if DartUpgrade::LongRange.unlocked(trophies, params) {
        Gun {
            speed: params.long_dart_speed,
            range: params.long_dart_range,
            zero: params.long_dart_zero,
            ..base
        }
    } else {
        base
    }
}

/// How long a dart takes to work for a profile with `trophies`.
pub fn dart_onset(trophies: usize, params: &WeaponParams) -> f32 {
    if DartUpgrade::FastActing.unlocked(trophies, params) {
        params.fast_dart_onset_seconds
    } else {
        params.dart_onset_seconds
    }
}

/// Everything that opened between `before` and `after` trophies — weapons
/// and dart upgrades, by name, in the order they open — for the hunt's
/// "Unlocked:" line.
pub fn newly_unlocked(before: usize, after: usize, params: &WeaponParams) -> Vec<&'static str> {
    let mut opened: Vec<(usize, &'static str)> = Rifle::ALL
        .iter()
        .filter_map(|&rifle| unlocks_at(rifle, params).map(|at| (at, rifle.name())))
        .chain(
            DartUpgrade::ALL
                .iter()
                .map(|&upgrade| (upgrade.unlocks_at(params), upgrade.name())),
        )
        .filter(|&(at, _)| at > before && at <= after)
        .collect();
    // Stable, so weapons that open together keep the armoury's order.
    opened.sort_by_key(|&(at, _)| at);
    opened.into_iter().map(|(_, name)| name).collect()
}

/// The lifetime trophy count **this hunt was landed with**: what every system
/// that builds the hunt's gun reads, through [`Unlocked::gun`] and
/// [`Unlocked::dart_onset`], and what the perks are worked out from. A
/// capture mid-hunt does not move it — upgrades appear next hunt — and while
/// the hub is open it follows the profile, since the hub is choosing the
/// next one. Kept by [`carry_the_count`].
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unlocked {
    pub trophies: usize,
}

impl Unlocked {
    /// The gun as this profile carries it: the tranquiliser with whatever
    /// upgrades its trophies have opened, every other gun as built.
    pub fn gun(&self, params: &WeaponParams, weapon: Weapon) -> Gun {
        if weapon == Weapon::Tranquiliser {
            tranquiliser(self.trophies, params)
        } else {
            params.gun(weapon)
        }
    }

    pub fn dart_onset(&self, params: &WeaponParams) -> f32 {
        dart_onset(self.trophies, params)
    }

    /// The weapon's name as the HUD gives it: the tranquiliser says which
    /// upgrades it carries.
    pub fn label(&self, params: &WeaponParams, weapon: Weapon) -> String {
        let mut label = weapon.name().to_string();
        if weapon == Weapon::Tranquiliser {
            if DartUpgrade::LongRange.unlocked(self.trophies, params) {
                label.push_str(", long-range");
            }
            if DartUpgrade::FastActing.unlocked(self.trophies, params) {
                label.push_str(", fast darts");
            }
        }
        label
    }
}

/// What the hub's armoury shows: which weapons are locked and how far off
/// each is, and how the tranquiliser's upgrades stand. Worked out by
/// [`follow_the_trophies`] and kept on [`Hub`], so the hub draws it without
/// knowing the rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub trophies: usize,
    /// Each locked weapon and the count it opens at.
    pub locked: Vec<(Rifle, usize)>,
    /// Each dart upgrade, the count it opens at, and whether it is on.
    pub darts: Vec<(DartUpgrade, usize, bool)>,
}

impl Default for Opened {
    fn default() -> Self {
        Self::of(0, &WeaponParams::default())
    }
}

impl Opened {
    pub fn of(trophies: usize, params: &WeaponParams) -> Self {
        Self {
            trophies,
            locked: Rifle::ALL
                .iter()
                .filter(|&&rifle| !rifle_unlocked(rifle, trophies, params))
                .filter_map(|&rifle| unlocks_at(rifle, params).map(|at| (rifle, at)))
                .collect(),
            darts: DartUpgrade::ALL
                .iter()
                .map(|&it| (it, it.unlocks_at(params), it.unlocked(trophies, params)))
                .collect(),
        }
    }

    pub fn open(&self, rifle: Rifle) -> bool {
        !self.locked.iter().any(|(it, _)| *it == rifle)
    }

    /// Every weapon this profile may choose, in the armoury's order.
    pub fn open_rifles(&self) -> Vec<Rifle> {
        Rifle::ALL
            .iter()
            .copied()
            .filter(|&it| self.open(it))
            .collect()
    }

    /// A locked weapon's line in the armoury: "lever-action rifle — 2
    /// trophies to unlock". `None` if it is open.
    pub fn lock_label(&self, rifle: Rifle) -> Option<String> {
        let (_, at) = self.locked.iter().find(|(it, _)| *it == rifle)?;
        Some(format!(
            "{} — {}",
            rifle.name(),
            to_go(at.saturating_sub(self.trophies))
        ))
    }

    /// The tranquiliser's upgrades, one line each: on, or how far off.
    pub fn dart_lines(&self) -> Vec<String> {
        self.darts
            .iter()
            .map(|&(upgrade, at, on)| {
                if on {
                    format!("{}: on", upgrade.name())
                } else {
                    format!(
                        "{}: {}",
                        upgrade.name(),
                        to_go(at.saturating_sub(self.trophies))
                    )
                }
            })
            .collect()
    }
}

fn to_go(left: usize) -> String {
    match left {
        1 => "1 trophy to unlock".into(),
        n => format!("{n} trophies to unlock"),
    }
}

pub struct ProgressionPlugin;

/// Working out the count in force, first thing in the frame, so every system
/// that applies an upgrade or a perk reads this frame's.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Carried;

impl Plugin for ProgressionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Unlocked>()
            .add_systems(PreUpdate, carry_the_count.in_set(Carried))
            .add_systems(
                Update,
                follow_the_trophies.after(crate::creatures::Deciding),
            );
    }
}

/// The count the hunt was landed with, which the upgrades and perks are
/// worked out from: the profile's as the hunt began — a new hunt resets the
/// [`Session`], and the first frame of it with the hub shut takes the count
/// — and the profile's as it stands while the hub is open. The rule, pure.
pub fn in_force(live: usize, carried: Option<usize>, hub_open: bool) -> usize {
    if hub_open {
        live
    } else {
        carried.unwrap_or(live)
    }
}

/// Andrew, 2026-12-15: **"upgrades appear next hunt."** Every frame: the
/// count the hunt carried into [`Unlocked`], taking it from the profile on
/// the hunt's first frame on the island.
fn carry_the_count(
    profile: Option<Res<Profile>>,
    hub: Option<Res<Hub>>,
    session: Option<ResMut<Session>>,
    mut unlocked: ResMut<Unlocked>,
) {
    let live = profile.map_or(0, |it| it.trophies.len());
    let hub_open = hub.is_some_and(|it| it.open);
    let carried = match session {
        Some(mut session) => {
            if !hub_open && session.carried.is_none() {
                session.carried = Some(live);
            }
            session.carried
        }
        None => None,
    };
    unlocked.set_if_neq(Unlocked {
        trophies: in_force(live, carried, hub_open),
    });
}

/// Every frame: the hub's [`Opened`] from the profile as it stands; a hub
/// choice that is locked — a remembered choice on a profile with fewer
/// trophies — back to the semi-auto; and when a capture on the island
/// crosses a threshold, the news, on the HUD and the summary: unlocked, for
/// the next hunt.
///
/// The news is only for a rise **on the island** with a paid trophy this
/// hunt behind it. A profile loaded or switched behind the hub is a
/// different hunter, not a capture.
fn follow_the_trophies(
    profile: Option<Res<Profile>>,
    params: Res<WeaponParams>,
    hub: Option<ResMut<Hub>>,
    session: Option<ResMut<Session>>,
    mut seen: Local<Option<usize>>,
) {
    let trophies = profile.map_or(0, |it| it.trophies.len());

    let mut on_the_island = true;
    if let Some(mut hub) = hub {
        on_the_island = !hub.open;
        let opened = Opened::of(trophies, &params);
        if hub.opened != opened {
            hub.opened = opened;
        }
        if hub.enabled && !hub.opened.open(hub.choices.rifle) {
            info!(
                "Hub: the {} is not unlocked for this hunter; the semi-auto instead",
                hub.choices.rifle.name()
            );
            hub.choices.rifle = Rifle::SemiAuto;
        }
    }

    let Some(before) = seen.replace(trophies) else {
        return;
    };
    let Some(mut session) = session else {
        return;
    };
    if trophies <= before || !on_the_island || session.trophies == 0 {
        return;
    }
    let names = newly_unlocked(before, trophies, &params);
    if names.is_empty() {
        return;
    }
    for name in names {
        info!("Unlocked: {name}");
        session.unlocked.push(name.to_string());
    }
    session.unlocked_at = session.elapsed;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weapons::{Hunt, HuntType};

    fn open_at(trophies: usize) -> Vec<Rifle> {
        let params = WeaponParams::default();
        Rifle::ALL
            .iter()
            .copied()
            .filter(|&it| rifle_unlocked(it, trophies, &params))
            .collect()
    }

    /// Andrew's table, 2026-12-14: a new profile has the three; two trophies
    /// add the lever-action; four the heavy semi-auto, the .600 Nitro and the
    /// crossbow; six the shotgun.
    #[test]
    fn weapons_unlock_at_their_trophy_counts() {
        let three = vec![Rifle::SemiAuto, Rifle::Double, Rifle::Bow];
        assert_eq!(open_at(0), three);
        assert_eq!(open_at(1), three);
        let mut two = three.clone();
        two.push(Rifle::Lever);
        assert_eq!(open_at(2), two);
        assert_eq!(open_at(3), two);
        let mut four = two.clone();
        four.extend([Rifle::HeavySemi, Rifle::Nitro, Rifle::Crossbow]);
        assert_eq!(open_at(4), four);
        assert_eq!(open_at(5), four);
        let mut six = four.clone();
        six.extend([Rifle::Shotgun, Rifle::Mp5]);
        assert_eq!(open_at(6), six);
        assert_eq!(open_at(60), Rifle::ALL.to_vec());

        let params = WeaponParams::default();
        assert_eq!(unlocks_at(Rifle::Bow, &params), None);
        assert_eq!(unlocks_at(Rifle::Lever, &params), Some(2));
        assert_eq!(unlocks_at(Rifle::Shotgun, &params), Some(6));
        // A slider moves it.
        let sooner = WeaponParams {
            shotgun_unlock: 1,
            ..default()
        };
        assert!(rifle_unlocked(Rifle::Shotgun, 1, &sooner));
    }

    /// The hub's view of the same rules: what is locked, how far off, and
    /// that only open weapons are offered.
    #[test]
    fn the_armoury_shows_what_is_locked_and_how_far_off() {
        let params = WeaponParams::default();
        let opened = Opened::of(1, &params);
        assert_eq!(
            opened.open_rifles(),
            vec![Rifle::SemiAuto, Rifle::Double, Rifle::Bow]
        );
        assert_eq!(
            opened.lock_label(Rifle::Lever).as_deref(),
            Some("lever-action rifle — 1 trophy to unlock")
        );
        assert_eq!(
            Opened::of(0, &params).lock_label(Rifle::Lever).as_deref(),
            Some("lever-action rifle — 2 trophies to unlock")
        );
        assert_eq!(opened.lock_label(Rifle::Bow), None);
        assert_eq!(
            Opened::of(5, &params).dart_lines(),
            vec![
                "longer-range dart rifle: on".to_string(),
                "faster-acting darts: 3 trophies to unlock".to_string(),
            ]
        );
        assert_eq!(Opened::of(9, &params).locked, Vec::new());
    }

    /// The tranquiliser is upgraded, not replaced: at five trophies a faster
    /// dart that carries further, at eight a shorter onset. Before five it
    /// is the gun a new profile has; every other gun is untouched by the
    /// count.
    #[test]
    fn dart_upgrades_apply_at_five_and_eight() {
        let params = WeaponParams::default();
        let base = params.gun(Weapon::Tranquiliser);
        for trophies in [0, 4] {
            let hunter = Unlocked { trophies };
            assert_eq!(hunter.gun(&params, Weapon::Tranquiliser), base);
            assert_eq!(hunter.dart_onset(&params), params.dart_onset_seconds);
        }
        let five = Unlocked { trophies: 5 };
        let long = five.gun(&params, Weapon::Tranquiliser);
        assert!(long.speed > base.speed && long.range > base.range);
        assert_eq!(long.range, params.long_dart_range);
        assert_eq!(long.power, 0.0, "still a dart: no power");
        assert_eq!(long.magazine, base.magazine);
        assert_eq!(five.dart_onset(&params), params.dart_onset_seconds);
        let eight = Unlocked { trophies: 8 };
        assert_eq!(eight.gun(&params, Weapon::Tranquiliser), long);
        assert!(eight.dart_onset(&params) < params.dart_onset_seconds);
        assert_eq!(eight.dart_onset(&params), params.fast_dart_onset_seconds);
        // The long dart is flatter where the old one fell away: at 100 m.
        let gravity = params.gravity;
        assert!(
            crate::weapons::holdover(long, gravity, 100.0)
                < crate::weapons::holdover(base, gravity, 100.0) * 0.6
        );
        for weapon in Weapon::ALL {
            if weapon != Weapon::Tranquiliser {
                assert_eq!(eight.gun(&params, weapon), params.gun(weapon), "{weapon:?}");
            }
        }
    }

    /// However many trophies, a trophy hunt carries the tranquiliser and
    /// nothing that can kill — for every survival choice there is.
    #[test]
    fn no_trophy_count_arms_a_trophy_hunt() {
        let params = WeaponParams::default();
        for trophies in [0, 5, 8, 100] {
            for &rifle in Rifle::ALL {
                let hunt = Hunt {
                    kind: HuntType::Trophy,
                    rifle,
                    any_animal: false,
                    darts: false,
                };
                let weapon = hunt.weapon();
                assert_eq!(weapon, Weapon::Tranquiliser);
                assert!(!weapon.is_lethal());
                assert_eq!(Unlocked { trophies }.gun(&params, weapon).power, 0.0);
            }
        }
    }

    /// The announcements: whatever opened between the counts, in the order
    /// it opened, and nothing for a step that crossed no threshold.
    #[test]
    fn newly_unlocked_names_what_a_capture_opened() {
        let params = WeaponParams::default();
        assert_eq!(newly_unlocked(1, 2, &params), vec!["lever-action rifle"]);
        assert!(newly_unlocked(2, 3, &params).is_empty());
        assert!(newly_unlocked(4, 4, &params).is_empty());
        assert_eq!(
            newly_unlocked(3, 4, &params),
            vec!["heavy semi-auto", ".600 Nitro double", "crossbow"]
        );
        assert_eq!(
            newly_unlocked(4, 5, &params),
            vec!["longer-range dart rifle"]
        );
        assert_eq!(newly_unlocked(5, 6, &params), vec!["shotgun", "MP5"]);
        assert_eq!(newly_unlocked(7, 8, &params), vec!["faster-acting darts"]);
        // Several at once — a profile that jumped — in threshold order.
        assert_eq!(
            newly_unlocked(0, 8, &params),
            vec![
                "lever-action rifle",
                "heavy semi-auto",
                ".600 Nitro double",
                "crossbow",
                "longer-range dart rifle",
                "shotgun",
                "MP5",
                "faster-acting darts",
            ]
        );
    }

    /// The hook, run for real: a capture that takes a profile from one
    /// trophy to two puts "lever-action rifle" on the hunt; a profile
    /// arriving with trophies — a load, a switch — announces nothing.
    #[test]
    fn a_capture_over_a_threshold_is_announced_and_a_load_is_not() {
        let mut app = App::new();
        app.init_resource::<WeaponParams>()
            .init_resource::<Profile>()
            .init_resource::<Session>()
            .add_plugins(ProgressionPlugin);
        let trophy = crate::profile::Trophy::default();
        app.world_mut().resource_mut::<Profile>().trophies = vec![trophy.clone(); 3];
        app.update();
        app.update();
        assert!(app.world().resource::<Session>().unlocked.is_empty());
        assert_eq!(app.world().resource::<Unlocked>().trophies, 3);

        // Three to four, by a capture on this hunt.
        app.world_mut().resource_mut::<Session>().trophies = 1;
        app.world_mut()
            .resource_mut::<Profile>()
            .trophies
            .push(trophy);
        app.update();
        let session = app.world().resource::<Session>();
        assert_eq!(
            session.unlocked,
            vec!["heavy semi-auto", ".600 Nitro double", "crossbow"]
        );
        // Announced, and the hunter's from the next hunt: this one carries on
        // with the three it landed with.
        assert_eq!(app.world().resource::<Unlocked>().trophies, 3);
    }

    /// Andrew, 2026-12-15: **"upgrades appear next hunt."** A capture that
    /// takes a hunter from four trophies to five mid-hunt — the longer-range
    /// dart rifle and the steadier-aim perk — is announced, but changes
    /// neither the dart nor the perks until the next hunt lands; with the
    /// hub open between hunts, the new count shows.
    #[test]
    fn upgrades_earned_mid_hunt_appear_next_hunt() {
        use crate::perks::{ActivePerks, Perk, PerkParams};
        let params = WeaponParams::default();
        let mut app = App::new();
        app.init_resource::<WeaponParams>()
            .init_resource::<Profile>()
            .init_resource::<Session>()
            .init_resource::<PerkParams>()
            .init_resource::<ActivePerks>()
            .init_resource::<crate::weapons::Armoury>()
            .add_plugins(ProgressionPlugin)
            .add_systems(PreUpdate, crate::perks::refresh_perks.after(Carried));
        let trophy = crate::profile::Trophy::default();
        app.world_mut().resource_mut::<Profile>().trophies = vec![trophy.clone(); 4];
        app.update();
        let base = params.gun(Weapon::Tranquiliser);
        let dart = |app: &App| {
            app.world()
                .resource::<Unlocked>()
                .gun(&WeaponParams::default(), Weapon::Tranquiliser)
        };
        let steady = |app: &App| app.world().resource::<ActivePerks>().has(Perk::SteadyAim);
        assert_eq!(dart(&app), base);
        assert!(!steady(&app));

        // The fifth, captured on this hunt.
        app.world_mut().resource_mut::<Session>().trophies = 1;
        app.world_mut()
            .resource_mut::<Profile>()
            .trophies
            .push(trophy);
        app.update();
        app.update();
        assert_eq!(
            app.world().resource::<Session>().unlocked,
            vec!["longer-range dart rifle"]
        );
        assert_eq!(dart(&app), base, "the dart changed mid-hunt");
        assert!(!steady(&app), "the perk arrived mid-hunt");

        // The next hunt: a fresh session, which takes the count again.
        *app.world_mut().resource_mut::<Session>() = Session::default();
        app.update();
        assert_eq!(app.world().resource::<Unlocked>().trophies, 5);
        assert_eq!(dart(&app).range, params.long_dart_range);
        assert!(steady(&app));
        // The rule itself: the hub shows the count as it stands.
        assert_eq!(in_force(5, Some(4), true), 5);
        assert_eq!(in_force(5, Some(4), false), 4);
        assert_eq!(in_force(5, None, false), 5);
    }
}
