//! Perks: small, permanent skills a hunter earns by the number of trophies
//! they have taken.
//!
//! Andrew, 2026-12-14 (DESIGN.md, "Andrew's calls for trophy progression"):
//! "a few permanent perks by count" — **quieter footsteps, a slower scent
//! spread, a steadier aim, faster reloads** — each a slider. The count is the
//! active [`Profile`]'s lifetime named-quarry trophies, the same count that
//! opens the armoury, and nothing else: "every trophy is worth exactly one
//! trophy".
//!
//! **Modest on purpose.** DESIGN.md wants a hunt's difficulty to come from
//! the island — the wind, the ground, the animal — and a perk that erased it
//! would make a veteran's hunt a different and lesser game. So each perk
//! trims one existing mechanic by a fraction and none of them removes a
//! rule: a sprint is still heard, a ridge still broadcasts you, a winded
//! hunter still shakes.
//!
//! **Each perk is applied in exactly one place,** reading [`ActivePerks`]:
//!
//! | Perk | Where | Default |
//! | --- | --- | --- |
//! | quieter footsteps | `perception::measure_hunter`, the footstep radius (and the hunter's own footfall volume, so they hear what the animals hear) | 1 trophy, ×0.75 |
//! | slower scent spread | `perception::measure_hunter`, how far downwind the scent carries | 3, ×0.8 |
//! | steadier aim | `aim::update_sway`, the sway's amplitude | 5, ×0.7 |
//! | faster reloads | `weapons::Armoury::tick`, the reload's countdown | 7, ×0.8 |
//!
//! The thresholds fall on the odd counts because the new weapons fall on
//! the even ones (2, 4, 6): from the first trophy to the seventh, every one
//! brings something.
//!
//! [`ActivePerks`] is recomputed every frame from the count the hunt was
//! landed with ([`crate::progression::Unlocked`]): **a perk a capture earns
//! appears next hunt** (Andrew, 2026-12-15), as the dart upgrades do. It is
//! announced at once, and the hub shows it held.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::hub::Hub;
use crate::profile::Profile;
use crate::session::Session;
use crate::weapons::Armoury;

/// The five perks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Perk {
    QuietFeet,
    FaintScent,
    SteadyAim,
    QuickHands,
    /// Andrew, 2026-12-15: "thermal scope as a perk earned after 10
    /// trophies" — `T` switches the view to heat, anywhere ([`crate::thermal`]).
    Thermal,
}

impl Perk {
    pub const ALL: [Perk; 5] = [
        Perk::QuietFeet,
        Perk::FaintScent,
        Perk::SteadyAim,
        Perk::QuickHands,
        Perk::Thermal,
    ];

    /// Andrew's words for them.
    pub fn name(self) -> &'static str {
        match self {
            Perk::QuietFeet => "quieter footsteps",
            Perk::FaintScent => "slower scent spread",
            Perk::SteadyAim => "steadier aim",
            Perk::QuickHands => "faster reloads",
            Perk::Thermal => "thermal scope",
        }
    }

    /// What it does, at a strength, in the player's terms.
    pub fn effect(self, scale: f32) -> String {
        let share = (strength(scale) * 100.0).round();
        match self {
            Perk::QuietFeet => format!("footsteps carry {share:.0}% as far"),
            Perk::FaintScent => format!("scent carries {share:.0}% as far downwind"),
            Perk::SteadyAim => format!("the aim sways {share:.0}% as much"),
            Perk::QuickHands => format!("reloads take {share:.0}% of the time"),
            Perk::Thermal => "T switches to a heat view: animals glow white-hot".to_string(),
        }
    }

    /// Whether it scales a mechanic — every perk but the thermal scope,
    /// which is a view to switch to, not a multiplier.
    pub fn scales(self) -> bool {
        self != Perk::Thermal
    }
}

/// One perk's terms: the lifetime trophy count it unlocks at, and what it
/// multiplies its mechanic by once it has.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerkTerms {
    /// Trophies needed. Never less than one, whatever the slider says:
    /// a new hunter starts with no perks (see [`unlocks_at`]).
    pub at: u32,
    /// The multiplier, 0 to 1. Lower is stronger; 1 is no effect.
    pub scale: f32,
}

/// The perks' numbers, for the dev panel, and saved with the settings.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerkParams {
    /// The hunter's footstep radius, as the animals hear it.
    pub quiet_feet: PerkTerms,
    /// How far downwind the hunter's scent carries.
    pub faint_scent: PerkTerms,
    /// The aim sway's amplitude ([`crate::aim`]).
    pub steady_aim: PerkTerms,
    /// How long a reload takes.
    pub quick_hands: PerkTerms,
    /// The thermal scope: only its count means anything.
    pub thermal: PerkTerms,
    /// How long the HUD announces a perk the capture just earned.
    pub announce_seconds: f32,
}

impl Default for PerkParams {
    fn default() -> Self {
        Self {
            // A quarter off the footsteps: a sprint through forest carries
            // 37 m rather than 50, a hurry 16 m rather than 22. Still heard;
            // the first trophy buys a little slack, not silence.
            quiet_feet: PerkTerms { at: 1, scale: 0.75 },
            // A fifth off the scent: 20 m in the sheltered interior instead
            // of 25, 140 m on a gale-swept ridge instead of 175. The approach
            // from upwind is still the one that announces you.
            faint_scent: PerkTerms { at: 3, scale: 0.8 },
            // Three tenths off the sway, which matters only after a run or on
            // the move: a hunter who sprints and shoots still pays for it.
            steady_aim: PerkTerms { at: 5, scale: 0.7 },
            // A fifth off every reload: the dart rifle's 4 s becomes 3.2 s,
            // the semi-auto's 3 s 2.4 s, the bow's 0.3 s 0.24 s.
            quick_hands: PerkTerms { at: 7, scale: 0.8 },
            // Andrew, 2026-12-15: "earned after 10 trophies".
            thermal: PerkTerms { at: 10, scale: 1.0 },
            announce_seconds: 8.0,
        }
    }
}

impl PerkParams {
    pub fn terms(&self, perk: Perk) -> PerkTerms {
        match perk {
            Perk::QuietFeet => self.quiet_feet,
            Perk::FaintScent => self.faint_scent,
            Perk::SteadyAim => self.steady_aim,
            Perk::QuickHands => self.quick_hands,
            Perk::Thermal => self.thermal,
        }
    }

    fn terms_mut(&mut self, perk: Perk) -> &mut PerkTerms {
        match perk {
            Perk::QuietFeet => &mut self.quiet_feet,
            Perk::FaintScent => &mut self.faint_scent,
            Perk::SteadyAim => &mut self.steady_aim,
            Perk::QuickHands => &mut self.quick_hands,
            Perk::Thermal => &mut self.thermal,
        }
    }
}

/// The trophy count a perk opens at. At least one: **no perk ever applies
/// to a hunter with no trophies**, so the island a new player meets is the
/// island as designed.
pub fn unlocks_at(terms: PerkTerms) -> usize {
    terms.at.max(1) as usize
}

/// A perk's multiplier, held to 0–1: a perk only ever helps.
fn strength(scale: f32) -> f32 {
    scale.clamp(0.0, 1.0)
}

/// What the hunter has, as multipliers on the four mechanics. Every one is
/// 1 — no effect — until its perk is earned.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct ActivePerks {
    /// The count they were worked out from.
    pub trophies: usize,
    /// On the footstep radius.
    pub footsteps: f32,
    /// On the scent's reach downwind.
    pub scent: f32,
    /// On the aim sway's amplitude.
    pub sway: f32,
    /// On a reload's length.
    pub reload: f32,
    /// The perks held, in [`Perk::ALL`] order.
    pub held: Vec<Perk>,
}

impl Default for ActivePerks {
    fn default() -> Self {
        active(0, &PerkParams::default())
    }
}

impl ActivePerks {
    pub fn has(&self, perk: Perk) -> bool {
        self.held.contains(&perk)
    }

    /// The share of a reload's time the perk saves, as
    /// [`Armoury::reload_haste`] takes it.
    pub fn reload_haste(&self) -> f32 {
        1.0 - self.reload
    }
}

/// The perks a trophy count earns. Pure, and the one place the rule lives.
pub fn active(trophies: usize, params: &PerkParams) -> ActivePerks {
    let earned = |perk: Perk| trophies >= unlocks_at(params.terms(perk));
    let scale = |perk: Perk| {
        if earned(perk) {
            strength(params.terms(perk).scale)
        } else {
            1.0
        }
    };
    ActivePerks {
        trophies,
        footsteps: scale(Perk::QuietFeet),
        scent: scale(Perk::FaintScent),
        sway: scale(Perk::SteadyAim),
        reload: scale(Perk::QuickHands),
        held: Perk::ALL.into_iter().filter(|it| earned(*it)).collect(),
    }
}

/// The next perk not yet held, and how many more trophies it needs. `None`
/// once all four are.
pub fn next(trophies: usize, params: &PerkParams) -> Option<(Perk, usize)> {
    Perk::ALL
        .into_iter()
        .map(|perk| (perk, unlocks_at(params.terms(perk))))
        .filter(|(_, at)| *at > trophies)
        .min_by_key(|(_, at)| *at)
        .map(|(perk, at)| (perk, at - trophies))
}

/// The perks a rise from `before` trophies to `after` earned.
pub fn newly_unlocked(before: usize, after: usize, params: &PerkParams) -> Vec<Perk> {
    Perk::ALL
        .into_iter()
        .filter(|perk| {
            let at = unlocks_at(params.terms(*perk));
            before < at && after >= at
        })
        .collect()
}

/// A perk earned on this hunt, for the HUD and the summary to announce.
#[derive(Resource, Clone, Debug, Default)]
pub struct PerkNews {
    /// What was earned, in the order it was.
    pub earned: Vec<Perk>,
    /// Seconds since the last one.
    pub age: f32,
    /// The hunt clock when it was, so a new hunt (whose clock starts again)
    /// clears it.
    at_elapsed: f32,
}

/// The line on screen announcing a new perk.
#[derive(Component)]
struct PerkBanner;

pub struct PerksPlugin;

impl Plugin for PerksPlugin {
    fn build(&self, app: &mut App) {
        // `--perks-shot`'s five-trophy hunter is set up with the hunters, in
        // `profile.rs`, so it is read by the real load path.
        app.init_resource::<PerkParams>()
            .init_resource::<ActivePerks>()
            .init_resource::<PerkNews>()
            .add_systems(Startup, spawn_banner)
            // First thing in the frame, so every system that applies a perk
            // reads this frame's — after the count in force is worked out.
            .add_systems(PreUpdate, refresh_perks.after(crate::progression::Carried))
            .add_systems(
                Update,
                (announce_perks, show_banner)
                    .chain()
                    .after(crate::creatures::Deciding),
            );
    }
}

/// Work the perks out from the count the hunt carried — the profile's as
/// the hunt began, or as it stands with the hub open — and hand the
/// reload's share to the armoury, which is where a reload counts down.
pub(crate) fn refresh_perks(
    carried: Res<crate::progression::Unlocked>,
    params: Res<PerkParams>,
    mut perks: ResMut<ActivePerks>,
    mut armoury: ResMut<Armoury>,
) {
    let now = active(carried.trophies, &params);
    if *perks != now {
        *perks = now;
    }
    let haste = perks.reload_haste();
    if armoury.reload_haste != haste {
        armoury.reload_haste = haste;
    }
}

/// A capture that takes the count over a threshold earns a perk, and the
/// hunter is told there and then. Only a rise during a hunt is news: the
/// hub switching to a hunter with more trophies is not an unlock.
fn announce_perks(
    time: Res<Time>,
    profile: Res<Profile>,
    params: Res<PerkParams>,
    hub: Res<Hub>,
    session: Res<Session>,
    mut news: ResMut<PerkNews>,
    mut seen: Local<Option<usize>>,
) {
    news.age += time.delta_secs();
    // A new hunt's clock starts from zero again: last hunt's news is old.
    if session.elapsed < news.at_elapsed {
        *news = PerkNews {
            age: f32::MAX,
            ..default()
        };
    }
    let count = profile.trophies.len();
    if let Some(before) = *seen
        && count > before
        && !hub.open
    {
        let earned = newly_unlocked(before, count, &params);
        for perk in &earned {
            info!(
                "Perk: {} earned at {count} trophies — {}",
                perk.name(),
                perk.effect(params.terms(*perk).scale)
            );
        }
        if !earned.is_empty() {
            news.earned.extend(earned);
            news.age = 0.0;
            news.at_elapsed = session.elapsed;
        }
    }
    *seen = Some(count);
}

fn spawn_banner(mut commands: Commands) {
    commands.spawn((
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(24.0),
            ..default()
        },
        TextColor(Color::srgb(0.93, 0.66, 0.24)),
        TextLayout::justify(Justify::Center),
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            top: Val::Percent(16.0),
            ..default()
        },
        // Over the hunt-over screen, which it is also part of.
        GlobalZIndex(5),
        Visibility::Hidden,
        PerkBanner,
    ));
}

/// The banner: for a few seconds after the capture that earned it, and on
/// the summary for the rest of that hunt.
fn show_banner(
    params: Res<PerkParams>,
    news: Res<PerkNews>,
    session: Res<Session>,
    banner: Single<(&mut Text, &mut Visibility), With<PerkBanner>>,
) {
    let (mut text, mut visibility) = banner.into_inner();
    let shown = !news.earned.is_empty() && (news.age < params.announce_seconds || session.over());
    let wanted = if shown {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    if *visibility != wanted {
        *visibility = wanted;
    }
    if shown {
        let line = banner_text(&news.earned, &params);
        if text.0 != line {
            text.0 = line;
        }
    }
}

/// "NEW PERK, from your next hunt: quieter footsteps - footsteps carry 75% as
/// far", one line each.
pub fn banner_text(earned: &[Perk], params: &PerkParams) -> String {
    earned
        .iter()
        .map(|perk| {
            format!(
                "NEW PERK, from your next hunt: {} - {}",
                perk.name(),
                perk.effect(params.terms(*perk).scale)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The hub's lines about the hunter's perks: each held one, then the next.
pub fn hub_lines(trophies: usize, params: &PerkParams) -> (Vec<String>, Option<String>) {
    let perks = active(trophies, params);
    let held = perks
        .held
        .iter()
        .map(|perk| {
            format!(
                "{} - {}",
                perk.name(),
                perk.effect(params.terms(*perk).scale)
            )
        })
        .collect();
    let next = next(trophies, params).map(|(perk, more)| {
        format!(
            "next: {} in {more} more troph{}",
            perk.name(),
            if more == 1 { "y" } else { "ies" }
        )
    });
    (held, next)
}

/// The dev panel's section: each perk's threshold and strength, and what the
/// active profile holds.
pub fn panel_section(
    ui: &mut bevy_egui::egui::Ui,
    params: &mut PerkParams,
    aim: &mut crate::aim::AimParams,
    perks: &ActivePerks,
    sway: &crate::aim::AimSway,
) {
    use bevy_egui::egui;
    let slide = |ui: &mut egui::Ui, value: &mut f32, range, label: &str, suffix: &str| {
        ui.add(egui::Slider::new(value, range).text(label).suffix(suffix));
    };
    egui::CollapsingHeader::new("Perks and aim sway  (live)").show(ui, |ui| {
        ui.label(format!(
            "this hunt carries {} trophies (a capture counts from the next), holding {}",
            perks.trophies,
            if perks.held.is_empty() {
                "no perks".to_string()
            } else {
                perks
                    .held
                    .iter()
                    .map(|it| it.name())
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        ));
        ui.label("each perk: the trophy count it opens at, and its multiplier (lower is stronger)");
        for perk in Perk::ALL {
            let terms = params.terms_mut(perk);
            ui.add(
                egui::Slider::new(&mut terms.at, 1..=30)
                    .text(format!("{} at", perk.name()))
                    .suffix(" trophies"),
            );
            if perk.scales() {
                slide(ui, &mut terms.scale, 0.25..=1.0, "  multiplier", "×");
            }
        }
        slide(
            ui,
            &mut params.announce_seconds,
            1.0..=30.0,
            "announce a new perk for",
            " s",
        );
        if ui.button("reset perks").clicked() {
            *params = PerkParams::default();
        }

        ui.add_space(4.0);
        ui.label(format!(
            "aim sway now {:.2} deg  ·  winded {:.0}%  ·  perk ×{:.2}",
            sway.amplitude.to_degrees(),
            sway.winded * 100.0,
            perks.sway,
        ));
        slide(
            ui,
            &mut aim.rested_degrees,
            0.0..=1.0,
            "sway standing, rested",
            " deg",
        );
        slide(
            ui,
            &mut aim.moving_degrees,
            0.0..=2.0,
            "more at a sprint's pace",
            " deg",
        );
        slide(
            ui,
            &mut aim.winded_degrees,
            0.0..=3.0,
            "more fully winded",
            " deg",
        );
        slide(
            ui,
            &mut aim.winded_build_seconds,
            0.5..=30.0,
            "running to be winded",
            " s",
        );
        slide(
            ui,
            &mut aim.winded_recover_seconds,
            0.5..=60.0,
            "to get the breath back",
            " s",
        );
        slide(ui, &mut aim.crouched, 0.0..=1.0, "crouched", "×");
        slide(ui, &mut aim.breath_hz, 0.05..=2.0, "breathing", " Hz");
        slide(
            ui,
            &mut aim.winded_breath_hz,
            0.05..=3.0,
            "breathing winded",
            " Hz",
        );
        slide(ui, &mut aim.ease, 0.5..=20.0, "settles at", " /s");
        if ui.button("reset sway").clicked() {
            *aim = crate::aim::AimParams::default();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0 holds nothing; 1, 3, 5 and 7 each add the next perk, and the counts
    /// between add nothing.
    #[test]
    fn perks_open_at_one_three_five_and_seven() {
        let params = PerkParams::default();
        let held = |n| active(n, &params).held;
        assert!(held(0).is_empty());
        assert_eq!(held(1), vec![Perk::QuietFeet]);
        assert_eq!(held(2), vec![Perk::QuietFeet]);
        assert_eq!(held(3), vec![Perk::QuietFeet, Perk::FaintScent]);
        assert_eq!(held(5).len(), 3);
        assert_eq!(held(6).len(), 3);
        assert_eq!(held(7), Perk::ALL[..4].to_vec());
        assert_eq!(held(9).len(), 4);
        // Andrew, 2026-12-15: the thermal scope at ten.
        assert_eq!(held(10), Perk::ALL.to_vec());
        assert_eq!(held(40), Perk::ALL.to_vec());

        assert_eq!(next(0, &params), Some((Perk::QuietFeet, 1)));
        assert_eq!(next(1, &params), Some((Perk::FaintScent, 2)));
        assert_eq!(next(5, &params), Some((Perk::QuickHands, 2)));
        assert_eq!(next(7, &params), Some((Perk::Thermal, 3)));
        assert_eq!(next(10, &params), None);

        assert_eq!(newly_unlocked(0, 1, &params), vec![Perk::QuietFeet]);
        assert_eq!(newly_unlocked(3, 4, &params), vec![]);
        assert_eq!(
            newly_unlocked(2, 7, &params),
            vec![Perk::FaintScent, Perk::SteadyAim, Perk::QuickHands]
        );
    }

    /// A new hunter has nothing, whatever the sliders say: a threshold of 0
    /// is read as 1, and every multiplier is exactly 1.
    #[test]
    fn no_perk_applies_on_no_trophies() {
        let mut params = PerkParams::default();
        for perk in Perk::ALL {
            params.terms_mut(perk).at = 0;
        }
        let none = active(0, &params);
        assert!(none.held.is_empty());
        assert_eq!(
            (none.footsteps, none.scent, none.sway, none.reload),
            (1.0, 1.0, 1.0, 1.0)
        );
        assert_eq!(none.reload_haste(), 0.0);
        assert_eq!(ActivePerks::default(), active(0, &PerkParams::default()));
        // And a perk only ever helps: a multiplier above 1 is held to 1.
        params.quiet_feet.scale = 3.0;
        assert_eq!(active(1, &params).footsteps, 1.0);
    }

    /// Quieter footsteps shrink the radius the animals hear, through the
    /// function `measure_hunter` calls, by exactly the perk's multiplier —
    /// and leave a silent crouch silent.
    #[test]
    fn quieter_footsteps_shrink_the_noise_radius() {
        use crate::perception::{PerceptionParams, noise_radius};
        use crate::world::wind::WindParams;
        let (perception, wind) = (PerceptionParams::default(), WindParams::default());
        let params = PerkParams::default();
        let still = wind.inland_speed;
        let heard = |trophies, speed| {
            let perks = active(trophies, &params);
            noise_radius(
                &perception,
                &wind,
                speed,
                1.0,
                still,
                false,
                perks.footsteps,
            )
        };
        let sprint = heard(0, 8.0);
        assert!(sprint > 20.0, "a sprint is heard: {sprint}");
        assert!((heard(1, 8.0) - sprint * 0.75).abs() < 1e-3);
        assert_eq!(heard(1, 1.0), 0.0, "a crouch stays silent");
        // The climb is not footsteps, and is not quietened.
        let climb = |trophies| {
            let perks = active(trophies, &params);
            noise_radius(&perception, &wind, 0.0, 1.0, still, true, perks.footsteps)
        };
        assert_eq!(climb(0), climb(7));
    }

    /// A slower scent spread shortens how far downwind the hunter carries, at
    /// every wind, and only from the third trophy.
    #[test]
    fn a_slower_scent_spread_shortens_the_scent() {
        use crate::perception::hunter_scent_range;
        use crate::world::wind::WindParams;
        let wind = WindParams::default();
        let params = PerkParams::default();
        for speed in [wind.inland_speed, wind.shore_speed, wind.mountain_speed] {
            let carries =
                |trophies| hunter_scent_range(&wind, speed, &active(trophies, &params), 1.0);
            assert_eq!(carries(2), wind.scent_range(speed));
            assert!((carries(3) - wind.scent_range(speed) * 0.8).abs() < 1e-3);
        }
    }

    /// A steadier aim takes the perk's share off the sway, rested or winded.
    #[test]
    fn a_steadier_aim_sways_less() {
        use crate::aim::{AimParams, amplitude};
        let aim = AimParams::default();
        let params = PerkParams::default();
        for (pace, winded) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)] {
            let sway =
                |trophies| amplitude(&aim, pace, winded, false, active(trophies, &params).sway);
            assert!(sway(4) > 0.0);
            assert!((sway(5) - sway(4) * 0.7).abs() < 1e-6);
        }
    }

    /// Faster reloads, through the armoury's own countdown: a reload from
    /// empty takes the perk's share of the gun's reload time, and none
    /// without it.
    #[test]
    fn faster_reloads_take_a_fifth_off() {
        use crate::weapons::{Weapon, WeaponParams};
        let params = PerkParams::default();
        let gun = WeaponParams::default().gun(Weapon::Tranquiliser);
        let reload = |trophies| {
            let mut armoury = Armoury {
                reload_haste: active(trophies, &params).reload_haste(),
                ..default()
            };
            let dt = 1.0 / 120.0;
            armoury.tick(Weapon::Tranquiliser, gun, dt);
            while armoury.rounds > 0 {
                armoury.fire(gun);
                armoury.tick(Weapon::Tranquiliser, gun, dt);
            }
            assert!(armoury.reloading_for > 0.0, "empty and reloading");
            let mut waited = 0.0;
            while armoury.reloading_for > 0.0 {
                armoury.tick(Weapon::Tranquiliser, gun, dt);
                waited += dt;
            }
            assert_eq!(armoury.rounds, gun.magazine);
            waited
        };
        assert!((reload(6) - gun.reload_seconds).abs() < 0.02);
        assert!((reload(7) - gun.reload_seconds * 0.8).abs() < 0.02);
    }

    /// The capture that crosses a threshold puts the perk on screen, through
    /// the real systems; a hunter switched to in the hub is not news.
    #[test]
    fn a_capture_that_earns_a_perk_announces_it() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<PerkParams>()
            .init_resource::<PerkNews>()
            .init_resource::<Profile>()
            .init_resource::<Session>()
            .insert_resource(Hub {
                open: false,
                page: crate::hub::Page::Hunt,
                row: 0,
                choices: crate::hub::Choices::default(),
                trophy: 0,
                typing: None,
                enabled: true,
                opened: default(),
            })
            .add_systems(Startup, spawn_banner)
            .add_systems(Update, (announce_perks, show_banner).chain());
        app.update();
        let banner = |app: &mut App| {
            let mut query = app
                .world_mut()
                .query_filtered::<(&Text, &Visibility), With<PerkBanner>>();
            let (text, shown) = query.single(app.world()).expect("one banner");
            (text.0.clone(), *shown != Visibility::Hidden)
        };
        assert!(!banner(&mut app).1, "nothing to say yet");

        let trophy = crate::profile::sample_profile().trophies[0].clone();
        app.world_mut()
            .resource_mut::<Profile>()
            .trophies
            .push(trophy.clone());
        app.update();
        let (text, shown) = banner(&mut app);
        assert!(shown);
        assert_eq!(
            text,
            "NEW PERK, from your next hunt: quieter footsteps - footsteps carry 75% as far"
        );

        // Two more trophies arriving while the hub is open — a different
        // hunter chosen — earn the scent perk without announcing it.
        app.world_mut().resource_mut::<Hub>().open = true;
        let mut profile = app.world_mut().resource_mut::<Profile>();
        profile.trophies.push(trophy.clone());
        profile.trophies.push(trophy);
        app.update();
        assert_eq!(
            app.world().resource::<PerkNews>().earned,
            vec![Perk::QuietFeet]
        );
    }

    /// The hub's card names what is held and how far off the next one is.
    #[test]
    fn the_hub_says_what_is_held_and_what_is_next() {
        let params = PerkParams::default();
        let (held, next) = hub_lines(0, &params);
        assert!(held.is_empty());
        assert_eq!(
            next.as_deref(),
            Some("next: quieter footsteps in 1 more trophy")
        );
        let (held, next) = hub_lines(5, &params);
        assert_eq!(held.len(), 3);
        assert!(held[0].starts_with("quieter footsteps - footsteps carry 75%"));
        assert_eq!(
            next.as_deref(),
            Some("next: faster reloads in 2 more trophies")
        );
        assert_eq!(
            hub_lines(9, &params).1.as_deref(),
            Some("next: thermal scope in 1 more trophy")
        );
        assert_eq!(hub_lines(10, &params).1, None);
        assert_eq!(
            banner_text(&[Perk::SteadyAim], &params),
            "NEW PERK, from your next hunt: steadier aim - the aim sways 70% as much"
        );
    }
}
