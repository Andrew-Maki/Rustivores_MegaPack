//! Weapons: the rifles, the tranquiliser, and what each shot does to the island.
//!
//! DESIGN.md, "Weapons follow the hunt type": **a trophy hunt is a
//! tranquiliser hunt, everything else is lethal**, and the two play nothing
//! alike. Andrew, 2026-12-04, set the default armoury:
//!
//! | Gun | Holds | Reload | One hit | Hunt |
//! | --- | --- | --- | --- | --- |
//! | Semi-auto rifle | 20 | 3 s | 1 round | survival |
//! | Double rifle | 2 | 4 s, once both are spent | **3 rounds** | survival |
//! | Tranquiliser | 2 darts | 4 s for the pair | a dart | trophy |
//! | Bow (2026-12-14) | 1 arrow, unlimited | 0.3 s | 0.6 of a round | survival |
//!
//! and the trophy count opens five more (Andrew, 2026-12-14; see
//! [`crate::progression`] for when, and DESIGN.md for whose numbers):
//!
//! | Gun | Opens at | Holds | Reload | One hit | Heard |
//! | --- | --- | --- | --- | --- | --- |
//! | Lever-action rifle | 2 | 4 | 3.5 s | 2 rounds | 300 m |
//! | Heavy semi-auto | 4 | 5 | 3.5 s | 2 rounds | 450 m |
//! | .600 Nitro double | 4 | 2 | 6 s | 6 rounds | 750 m |
//! | Crossbow | 4 | 1 bolt, unlimited | 2 s | 1.2 rounds, 80 m | silent |
//! | Shotgun | 6 | 5 shells | 4 s | 9 pellets × 0.3, 40 m | 360 m |
//!
//! "Heard" is the gunfire rule's 300 m times the gun's [`Gun::report`],
//! carried on each [`Gunshot`]. The crossbow is the bow's kind: [`Loosed`],
//! never a [`Gunshot`], and its bolts drawn by [`crate::arrows`]. The
//! shotgun's pellets are each a round of their own through the same flight
//! and hit rules ([`pellet_dirs`] spreads them over a cone), each losing
//! power to its range ([`power_at`]) — so close in a charge drops what a
//! rifle round only wounds, and a pellet through the skull is still a head
//! shot. The tranquiliser is upgraded in place by the count, never
//! replaced: [`crate::progression::Unlocked::gun`] is what every system
//! builds the hunt's gun from.
//!
//! **Every gun fires one round per click**, and a gun reloads by itself only
//! when it is empty — a double with one barrel left keeps it until the second
//! is fired or the player presses `R`. The tranquiliser *is* the double
//! rifle firing darts, without the power. A survival hunter **picks one rifle
//! before the hunt and keeps it** — there is no switching in the field.
//! Faster, heavier guns are what the trophy count opens, above.
//!
//! **The bow** (Andrew's hub call, 2026-12-14) is the silent survival weapon:
//! no [`Gunshot`], only [`Loosed`] for the hunter's own ears, so nothing on the
//! island hears it. Its arrows are rounds like any other in [`InFlight`] —
//! slower (65 m/s, zeroed at 20 m, so 50 m needs holdover), weaker, and drawn
//! in the air and where they land by [`crate::arrows`], which [`ArrowLanded`]
//! tells. Past its 50 m range an arrow is spent: it falls and harms nothing.
//!
//! **Rounds fly** (since 2026-12-07): a muzzle speed, gravity and a zeroed
//! sight, so a long shot needs holdover and a moving animal needs lead. Where
//! a round lands decides what it costs — see [`Region`]: Andrew made the head
//! absolute, **a head shot kills outright**, whatever the size; the body takes
//! the gun's power off the shared health pool; a leg or the tail takes half,
//! and bleeds a trail ([`crate::tracking`]). Every rifle shot makes the noise
//! the gunfire rule is built on.
//!
//! There is no switching in the field, so `--hunt trophy` and
//! `--rifle double|bow|lever|heavy|nitro|crossbow|shotgun` choose at launch
//! (ignoring the trophy locks the hub keeps), the dev panel can change
//! either, and `Tab` swaps hunt type for development.

use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use serde::{Deserialize, Serialize};

use crate::creatures::behaviour::{Act, Behaviour, BehaviourParams, Errand, Temperament};
use crate::creatures::{Body, Creature, Health, LETHAL_ROUND, Species, larger_than_a_polar_bear};
use crate::perception::Senses;
use crate::player::{Player, UiFocus};
use crate::util::{hash3, unit};
use crate::world::heightfield::{Heightfield, SEA_LEVEL};

/// Which hunt this is, which decides the weapon.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum HuntType {
    /// Take one alive. Tranquiliser only — DESIGN.md: "trophy hunters carry no
    /// lethal weapon; evasion is the answer."
    Trophy,
    /// Survive and get out, with the rifle chosen for it.
    ///
    /// The default until the lodge exists, Andrew 2026-12-04, so the gunfire
    /// rule is on show from the first click.
    #[default]
    Survival,
    /// Andrew, 2026-12-15: "cull objective is remove a species from the
    /// island". Every one of the named species gone — by bullet, by dart, or
    /// in a predator's jaws — completes it, for one trophy. With a survival
    /// weapon or the tranquiliser, chosen in the hub ([`Hunt::darts`]).
    Cull,
    /// Specimen extraction (Andrew, 2026-12-16): dart one of a named species
    /// and the ship comes to it, not to the obelisk; hold the site until it
    /// lifts the animal out. Tranquiliser only, as a trophy hunt. See
    /// [`crate::recovery`].
    Recovery,
}

impl HuntType {
    pub fn name(self) -> &'static str {
        match self {
            HuntType::Trophy => "trophy hunt",
            HuntType::Survival => "hunt and survive",
            HuntType::Cull => "cull",
            HuntType::Recovery => "recovery",
        }
    }
}

/// The survival hunter's weapon, chosen before the hunt. Named for the rifles
/// it started with; the bow (Andrew, 2026-12-14) is the third choice, and the
/// five after it are opened by the lifetime trophy count
/// ([`crate::progression`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Rifle {
    #[default]
    SemiAuto,
    Double,
    /// Silent and lethal, survival hunts only. See [`Weapon::Bow`].
    Bow,
    /// Trophy-unlocked, Andrew 2026-12-14. See [`Weapon::LeverAction`].
    Lever,
    /// See [`Weapon::HeavySemiAuto`].
    HeavySemi,
    /// See [`Weapon::Nitro`].
    Nitro,
    /// See [`Weapon::Crossbow`].
    Crossbow,
    /// See [`Weapon::Shotgun`].
    Shotgun,
    /// See [`Weapon::Mp5`].
    Mp5,
}

impl Rifle {
    /// Every survival weapon, in the order the hub's armoury lists them: the
    /// three every profile has, then the trophy-unlocked ones in the order
    /// they open.
    pub const ALL: &[Rifle] = &[
        Rifle::SemiAuto,
        Rifle::Double,
        Rifle::Bow,
        Rifle::Lever,
        Rifle::HeavySemi,
        Rifle::Nitro,
        Rifle::Crossbow,
        Rifle::Shotgun,
        Rifle::Mp5,
    ];

    pub fn name(self) -> &'static str {
        self.weapon().name()
    }

    /// The gun this choice is on a survival hunt.
    pub fn weapon(self) -> Weapon {
        match self {
            Rifle::SemiAuto => Weapon::SemiAuto,
            Rifle::Double => Weapon::DoubleRifle,
            Rifle::Bow => Weapon::Bow,
            Rifle::Lever => Weapon::LeverAction,
            Rifle::HeavySemi => Weapon::HeavySemiAuto,
            Rifle::Nitro => Weapon::Nitro,
            Rifle::Crossbow => Weapon::Crossbow,
            Rifle::Shotgun => Weapon::Shotgun,
            Rifle::Mp5 => Weapon::Mp5,
        }
    }

    /// `--rifle <name>`: the short names a launch flag uses.
    pub fn parse(name: &str) -> Option<Rifle> {
        Some(match name {
            "semi" | "semi-auto" | "semiauto" => Rifle::SemiAuto,
            "double" => Rifle::Double,
            "bow" => Rifle::Bow,
            "lever" | "lever-action" => Rifle::Lever,
            "heavy" | "heavy-semi" => Rifle::HeavySemi,
            "nitro" | "600" => Rifle::Nitro,
            "crossbow" => Rifle::Crossbow,
            "shotgun" => Rifle::Shotgun,
            "mp5" => Rifle::Mp5,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Weapon {
    SemiAuto,
    DoubleRifle,
    Tranquiliser,
    /// Andrew, 2026-12-14: 50 m, unlimited arrows, 0.3 s between them,
    /// **silent and lethal**, survival hunts only. Each arrow is weak — see
    /// [`WeaponParams::bow_power`] — and flies visibly ([`crate::arrows`]).
    Bow,
    /// Two trophies (Andrew, 2026-12-14): four rounds in a tube under the
    /// barrel, twice a round each, quick to work.
    LeverAction,
    /// Four trophies: five rounds in a box, twice a round each, and a louder
    /// report than the rifles' — [`WeaponParams::heavy_report`].
    HeavySemiAuto,
    /// Four trophies: a .600 Nitro Express double. Two barrels at six times a
    /// round, a slow reload and an enormous report.
    Nitro,
    /// Four trophies: silent like the bow — [`Loosed`], never a [`Gunshot`]
    /// — a bolt at 1.2× a round, 80 m, two seconds to span it again. Its
    /// bolts fly visibly and drop, drawn by [`crate::arrows`].
    Crossbow,
    /// Six trophies (Andrew chose the gun, the count is mine): a cone of
    /// weak pellets, each its own round, falling off in power to a short
    /// range. Loud.
    Shotgun,
    /// Six trophies (Andrew, 2026-12-15): "an MP5 with 50 rounds … 5 round
    /// burst". Each pull of the trigger is a burst of five light rounds a
    /// moment apart, climbing a little; ten bursts to a magazine. One pull,
    /// one report, as far as the gunfire rule is concerned.
    Mp5,
}

impl Weapon {
    /// Every weapon there is, survival and trophy: what the viewmodel builds
    /// a model for.
    pub const ALL: [Weapon; 10] = [
        Weapon::SemiAuto,
        Weapon::DoubleRifle,
        Weapon::Tranquiliser,
        Weapon::Bow,
        Weapon::LeverAction,
        Weapon::HeavySemiAuto,
        Weapon::Nitro,
        Weapon::Crossbow,
        Weapon::Shotgun,
        Weapon::Mp5,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Weapon::SemiAuto => "semi-auto rifle",
            Weapon::DoubleRifle => "double rifle",
            Weapon::Tranquiliser => "tranquiliser",
            Weapon::Bow => "bow",
            Weapon::LeverAction => "lever-action rifle",
            Weapon::HeavySemiAuto => "heavy semi-auto",
            Weapon::Nitro => ".600 Nitro double",
            Weapon::Crossbow => "crossbow",
            Weapon::Shotgun => "shotgun",
            Weapon::Mp5 => "MP5",
        }
    }

    pub fn is_lethal(self) -> bool {
        self != Weapon::Tranquiliser
    }

    /// Whether firing it makes the report the gunfire rule hears — a
    /// [`Gunshot`]. The guns do; the tranquiliser, the bow and the crossbow
    /// are silent, which is the whole of the bows' trade against the guns.
    pub fn is_loud(self) -> bool {
        !matches!(self, Weapon::Tranquiliser | Weapon::Bow | Weapon::Crossbow)
    }

    /// Whether its rounds are drawn in the air and where they land — the
    /// bow's arrows and the crossbow's bolts ([`crate::arrows`]). These are
    /// also the ones that are *spent* past their range rather than gone.
    pub fn flies_visibly(self) -> bool {
        matches!(self, Weapon::Bow | Weapon::Crossbow)
    }
}

/// How a gun handles: what it holds, how long to refill it, the shortest gap
/// between shots, and how many rounds of damage one hit does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Gun {
    pub magazine: u32,
    pub reload_seconds: f32,
    pub interval: f32,
    pub power: f32,
    pub range: f32,
    /// Muzzle velocity, m/s.
    pub speed: f32,
    /// The distance the sight is zeroed at, metres.
    pub zero: f32,
    /// How many rounds one shot sends: one, but for the shotgun's pellets.
    pub pellets: u32,
    /// The half-angle of the cone the pellets fill, radians.
    pub spread: f32,
    /// The share of a round's power it has lost by the end of its range,
    /// falling off in a straight line: the shotgun's pellets. Zero for the
    /// rest — a rifle round does what it does at any range it reaches.
    pub falloff: f32,
    /// How far the report carries, as a multiple of the gunfire rule's
    /// radius ([`crate::creatures::behaviour::BehaviourParams::gunfire_radius`]).
    /// One for the rifles; nothing hears a silent weapon at all.
    pub report: f32,
    /// Rounds a pull of the trigger fires: one, but for the MP5's burst of
    /// five — the first at once, the rest `burst_gap` seconds apart, each
    /// climbing `climb` radians above the last as the muzzle rises.
    pub burst: u32,
    pub burst_gap: f32,
    pub climb: f32,
}

/// What one round of `power` does at `distance`, in rounds: its power, less
/// the share `falloff` of it lost by the end of its `range`, in a straight
/// line. Only the shotgun's pellets fall off; for every other gun this is
/// its power.
pub fn power_at(power: f32, falloff: f32, range: f32, distance: f32) -> f32 {
    let through = (distance / range.max(1.0)).clamp(0.0, 1.0);
    power * (1.0 - falloff.clamp(0.0, 1.0) * through)
}

/// This session's hunt and the gun it is carrying. Not saved: it is chosen per
/// hunt, by the lodge once there is one.
#[derive(Resource, Default)]
pub struct Hunt {
    pub kind: HuntType,
    pub rifle: Rifle,
    /// A trophy hunt for **"any animal"** rather than a named species.
    /// DESIGN.md: the first capture of anything counts and the player may
    /// take as many as they like — and since Andrew, 2026-12-15, every one
    /// is a trophy, as a named quarry's is. Meaningless on a survival hunt.
    pub any_animal: bool,
    /// A cull with the tranquiliser rather than the survival weapon:
    /// Andrew, 2026-12-15, "either, chosen in the hub". Meaningless on any
    /// other hunt.
    pub darts: bool,
}

impl Hunt {
    /// The one gun this hunt carries. A trophy hunt carries the tranquiliser
    /// whatever was chosen for survival, so no trophy count can ever put a
    /// lethal weapon in a trophy hunter's hands; a cull carries whichever
    /// the hunter chose.
    pub fn weapon(&self) -> Weapon {
        match self.kind {
            HuntType::Trophy | HuntType::Recovery => Weapon::Tranquiliser,
            HuntType::Survival => self.rifle.weapon(),
            HuntType::Cull if self.darts => Weapon::Tranquiliser,
            HuntType::Cull => self.rifle.weapon(),
        }
    }

    /// Whether this is a trophy hunt for whatever turns up.
    pub fn open(&self) -> bool {
        self.kind == HuntType::Trophy && self.any_animal
    }

    /// The hunt as the player would say it.
    pub fn name(&self) -> &'static str {
        if self.open() {
            "trophy hunt, any animal"
        } else {
            self.kind.name()
        }
    }

    /// `Tab`, for development until the lodge chooses: survival, then a named
    /// trophy hunt, then an open one, then a cull, then a recovery, then round
    /// again.
    pub fn cycle(&mut self) {
        (self.kind, self.any_animal) = match (self.kind, self.any_animal) {
            (HuntType::Survival, _) => (HuntType::Trophy, false),
            (HuntType::Trophy, false) => (HuntType::Trophy, true),
            (HuntType::Trophy, true) => (HuntType::Cull, false),
            (HuntType::Cull, _) => (HuntType::Recovery, false),
            (HuntType::Recovery, _) => (HuntType::Survival, false),
        };
    }
}

/// Weapon tunables, for the dev panel.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeaponParams {
    /// DESIGN.md: 20 a magazine, a full 20 back in 3 s, and no limit beyond
    /// that. What restrains the player is the gunfire rule, not supply.
    pub semi_magazine: u32,
    pub semi_reload_seconds: f32,
    /// Shortest gap between shots: one per click, but not faster than this.
    pub semi_interval: f32,
    /// Andrew: two rounds, three times the power, three seconds to reload once
    /// both are spent.
    pub double_magazine: u32,
    pub double_reload_seconds: f32,
    pub double_interval: f32,
    pub double_power: f32,
    pub rifle_range: f32,
    /// The tranquiliser is the double rifle firing darts: two loaded, one per
    /// click, three seconds to reload the pair.
    pub dart_magazine: u32,
    pub dart_reload_seconds: f32,
    pub dart_interval: f32,
    /// DESIGN.md: 4 s before a dart takes effect.
    pub dart_onset_seconds: f32,
    /// A dart is a short-range weapon, which is most of why stalking matters.
    pub dart_range: f32,
    /// How generous a hit is, as a multiple of the animal's body radius.
    pub hit_allowance: f32,

    // --- Where a round lands, and the trail it leaves ---
    /// A minor wound — a round, an arrow or a dart in the tail or a leg —
    /// takes this share of the animal's life, rolled between the two. Andrew,
    /// 2026-12-15: "tails and feet are minor wound of like 5-10 percent".
    pub minor_wound_min: f32,
    pub minor_wound_max: f32,
    /// "But max out at 30 percent damage": once minor wounds have taken this
    /// share of an animal's life between them, another takes nothing.
    pub minor_wound_cap: f32,
    /// How long a rifle wound bleeds, in seconds. Long enough for the animal
    /// to run its distance and some way beyond, so the trail leads somewhere.
    pub bleed_seconds: f32,
    /// Metres the animal travels between drops of blood.
    pub blood_spacing: f32,
    /// How long a drop stays on the ground before it is gone. A trail goes
    /// cold: follow it now or lose it.
    pub blood_fade_seconds: f32,
    /// Andrew, 2026-12-07: "animals will bleed to death if wounded more than
    /// 75% of life. otherwise, they stop bleeding."
    pub bleed_out_fraction: f32,
    /// How long a mortal wound takes to kill, from the moment it became one.
    /// Long enough to run and be tracked; short enough that the trail ends in
    /// a body while it is still fresh.
    pub bleed_out_seconds: f32,

    // --- Ballistics ---
    /// DESIGN.md: "projectile ballistics with drop and travel time". A big-game
    /// rifle round leaves at about 760 m/s; at 400 m it is half a second out
    /// and, from a 100 m zero, a metre low — so a long shot needs holdover,
    /// and a moving animal needs lead.
    pub rifle_speed: f32,
    pub rifle_zero: f32,
    /// A dart is slow next to a rifle round. Andrew, 2026-12-11, chose
    /// **120 m/s** over the first pass's 90: half a metre low and half a
    /// second out at 60 m, usable to about 70 m, and still nearly four metres
    /// low at its full range — which is the ballistic half of why a trophy
    /// hunt is a stalk.
    pub dart_speed: f32,
    pub dart_zero: f32,
    pub gravity: f32,

    // --- Where a miss lands ---
    /// How big the puff of dirt (or the splash) a miss throws up is, as a
    /// multiple of the default — about three metres of cloud at 1.4, and
    /// drawn larger beyond 100 m ([`crate::impact::puff_scale`]). Big enough
    /// to see at rifle range, which is the whole point: a miss you cannot see
    /// teaches nothing about holdover.
    pub puff_size: f32,
    /// How long it hangs before it is gone.
    pub puff_seconds: f32,
    /// The burst of blood mist a rifle hit throws, Andrew's pick 2026-12-11,
    /// as a multiple of the default — about two metres of mist at 1.4, the
    /// dirt's figure, and drawn larger beyond 100 m like the dirt. At 1.0 it
    /// was a dot at 50 m in `hit.png`.
    pub blood_puff_size: f32,
    /// And how long that hangs: shorter than dirt, a hit is a flash.
    pub blood_puff_seconds: f32,

    // --- The bow (Andrew, 2026-12-14) ---
    /// "Range 50 m". Past it an arrow is **spent**: it can hurt nothing, and
    /// it bleeds its speed and falls to the ground ([`crate::arrows`]).
    pub bow_range: f32,
    /// "0.3 s reload", and unlimited arrows: one is nocked at a time, and the
    /// next is on the string this long after the last left it.
    pub bow_reload_seconds: f32,
    /// What one arrow in the body does, in rounds. Weak on purpose — my rule,
    /// recorded in DESIGN.md — so a silent bow at 0.3 s a shot does not beat
    /// the semi-auto outright. At 0.6: two arrows for anything under polar-
    /// bear size, **four** for a mid-sized animal (a Pachycephalosaurus, a
    /// Gallimimus), eight for a Stegosaurus. The head still kills outright.
    pub bow_power: f32,
    /// A hunting longbow or recurve throws a heavy arrow at 55–70 m/s. At 65,
    /// from a 20 m sight, an arrow is a third of a metre low at 30 m and
    /// **1.7 m low at 50 m**, three quarters of a second out: every shot past
    /// thirty metres is held over, and the arc is there to be seen.
    pub arrow_speed: f32,
    pub arrow_zero: f32,
    /// The dust (or the splash) an arrow throws, as a share of a round's
    /// [`Self::puff_size`]. An arrow in the dirt is a small thing; the arrow
    /// standing in the ground is most of the mark.
    pub arrow_puff_share: f32,
    /// How long an arrow stays standing in the ground before it is gone, and
    /// how long it takes to go — it sinks out of sight rather than vanishing.
    pub arrow_stays_seconds: f32,
    pub arrow_fade_seconds: f32,
    /// The most arrows left standing in the ground at once; the oldest goes
    /// first. And the most left in one animal.
    pub arrows_in_the_ground: u32,
    pub arrows_in_an_animal: u32,
    /// How fast a spent arrow loses its speed, per second, so it noses over
    /// and falls a few metres past its range rather than flying on.
    pub spent_arrow_drag: f32,

    // --- Trophy-unlocked weapons (Andrew, 2026-12-14) ---
    //
    // Each opens at a lifetime count of trophies (`crate::progression`). The counts and the headline numbers are
    // Andrew's; the rest are mine, recorded in DESIGN.md. The rifles share
    // `rifle_range`, `rifle_speed` and `rifle_zero`.
    /// The lever-action: "4 rounds, heavy (2× a round), quick to cycle".
    pub lever_unlock: u32,
    pub lever_magazine: u32,
    /// Four cartridges pushed into the tube one at a time.
    pub lever_reload_seconds: f32,
    /// Quick to work, but a lever is not a gas action: slower than the
    /// semi-auto's 0.15 s and faster than a bolt.
    pub lever_interval: f32,
    pub lever_power: f32,
    /// The heavy semi-auto: "5 rounds, 2× a round, louder".
    pub heavy_unlock: u32,
    pub heavy_magazine: u32,
    pub heavy_reload_seconds: f32,
    pub heavy_interval: f32,
    pub heavy_power: f32,
    /// Its report, as a multiple of the gunfire rule's 300 m: 1.5 is heard
    /// 450 m off.
    pub heavy_report: f32,
    /// The .600 Nitro double: "2 barrels, 6× a round, slow reload, an
    /// enormous report".
    pub nitro_unlock: u32,
    pub nitro_magazine: u32,
    pub nitro_reload_seconds: f32,
    pub nitro_interval: f32,
    pub nitro_power: f32,
    /// 2.5 × 300 m: everything within 750 m hears it.
    pub nitro_report: f32,
    /// The crossbow: "silent like the bow, 1.2× a round, 80 m, 2 s reload".
    /// One bolt at a time and no end to them, like the bow's arrows.
    pub crossbow_unlock: u32,
    pub crossbow_reload_seconds: f32,
    pub crossbow_power: f32,
    pub crossbow_range: f32,
    /// A hunting crossbow throws a bolt at 90–120 m/s. At 95 from a 30 m
    /// sight a bolt is two metres low at 80 m: faster and flatter than an
    /// arrow, and still a weapon that is held over.
    pub bolt_speed: f32,
    pub bolt_zero: f32,
    /// The shotgun: "short range, a spread of pellets". Six trophies is mine.
    pub shotgun_unlock: u32,
    pub shotgun_magazine: u32,
    pub shotgun_reload_seconds: f32,
    /// A pump: a shell a click, but the slide has to be worked between.
    pub shotgun_interval: f32,
    /// Pellets a shot, each a round of its own through the same flight and
    /// hit rules as any other — so a pellet through the skull is a head shot.
    pub shotgun_pellets: u32,
    /// What one pellet does in the body at the muzzle, in rounds.
    pub pellet_power: f32,
    /// The half-angle of the cone, degrees: at 2°, a metre and a half across
    /// at 20 m, so most of a charge finds a big animal there and few at 40.
    pub shotgun_spread_degrees: f32,
    pub shotgun_range: f32,
    /// The share of a pellet's power it has lost at the end of its range.
    pub shotgun_falloff: f32,
    pub shotgun_speed: f32,
    pub shotgun_zero: f32,
    pub shotgun_report: f32,
    /// The dust each pellet of a miss throws, as a share of a round's
    /// [`Self::puff_size`]: nine small puffs make a charge's pattern.
    pub pellet_puff_share: f32,

    // --- The MP5 (Andrew, 2026-12-15) ---
    /// "An MP5 with 50 rounds available after 6 trophies … 5 round burst."
    /// The rest are mine: a 9 mm round is light and slow next to a rifle's.
    pub mp5_unlock: u32,
    pub mp5_magazine: u32,
    pub mp5_burst: u32,
    /// Between the rounds of a burst: 800 a minute, the MP5's cyclic rate.
    pub mp5_burst_gap: f32,
    /// Between bursts: the trigger let go and pulled again.
    pub mp5_interval: f32,
    pub mp5_reload_seconds: f32,
    /// What one round in the body does, in rounds: a burst of five is two.
    pub mp5_power: f32,
    pub mp5_range: f32,
    pub mp5_speed: f32,
    pub mp5_zero: f32,
    /// How far the muzzle climbs each round of a burst, degrees.
    pub mp5_climb_degrees: f32,
    /// Its report: a pistol round is quieter than a rifle's.
    pub mp5_report: f32,

    // --- Tranquiliser upgrades (Andrew, 2026-12-14) ---
    //
    // Upgrades to the one gun a trophy hunt carries, not guns to switch
    // between: a trophy hunter still carries no lethal weapon.
    /// "A longer-range dart rifle": a faster dart that carries further.
    pub long_dart_unlock: u32,
    pub long_dart_speed: f32,
    pub long_dart_range: f32,
    pub long_dart_zero: f32,
    /// "Then faster-acting darts": a shorter onset.
    pub fast_dart_unlock: u32,
    pub fast_dart_onset_seconds: f32,
}

impl Default for WeaponParams {
    fn default() -> Self {
        Self {
            semi_magazine: 20,
            semi_reload_seconds: 3.0,
            semi_interval: 0.15,
            double_magazine: 2,
            // Andrew, 2026-12-04: four seconds to reload a pair, lethal or
            // darts, and only after both are fired — or on `R`.
            double_reload_seconds: 4.0,
            double_interval: 0.25,
            double_power: 3.0,
            rifle_range: 400.0,
            dart_magazine: 2,
            dart_reload_seconds: 4.0,
            dart_interval: 0.25,
            dart_onset_seconds: 4.0,
            dart_range: 120.0,
            hit_allowance: 1.15,
            minor_wound_min: 0.05,
            minor_wound_max: 0.10,
            minor_wound_cap: 0.30,
            bleed_seconds: 180.0,
            blood_spacing: 2.5,
            blood_fade_seconds: 300.0,
            bleed_out_fraction: 0.75,
            bleed_out_seconds: 120.0,
            rifle_speed: 760.0,
            rifle_zero: 100.0,
            dart_speed: 120.0,
            dart_zero: 30.0,
            gravity: 9.81,
            puff_size: 1.4,
            puff_seconds: 1.8,
            blood_puff_size: 1.4,
            blood_puff_seconds: 0.9,
            bow_range: 50.0,
            bow_reload_seconds: 0.3,
            bow_power: 0.6,
            arrow_speed: 65.0,
            arrow_zero: 20.0,
            arrow_puff_share: 0.3,
            arrow_stays_seconds: 120.0,
            arrow_fade_seconds: 1.5,
            arrows_in_the_ground: 40,
            arrows_in_an_animal: 8,
            spent_arrow_drag: 5.0,
            lever_unlock: 2,
            lever_magazine: 4,
            lever_reload_seconds: 3.5,
            lever_interval: 0.35,
            lever_power: 2.0,
            heavy_unlock: 4,
            heavy_magazine: 5,
            heavy_reload_seconds: 3.5,
            heavy_interval: 0.25,
            heavy_power: 2.0,
            heavy_report: 1.5,
            nitro_unlock: 4,
            nitro_magazine: 2,
            nitro_reload_seconds: 6.0,
            nitro_interval: 0.4,
            nitro_power: 6.0,
            nitro_report: 2.5,
            crossbow_unlock: 4,
            crossbow_reload_seconds: 2.0,
            crossbow_power: 1.2,
            crossbow_range: 80.0,
            bolt_speed: 95.0,
            bolt_zero: 30.0,
            shotgun_unlock: 6,
            shotgun_magazine: 5,
            shotgun_reload_seconds: 4.0,
            shotgun_interval: 0.7,
            shotgun_pellets: 9,
            pellet_power: 0.3,
            shotgun_spread_degrees: 2.0,
            shotgun_range: 40.0,
            shotgun_falloff: 0.6,
            shotgun_speed: 400.0,
            shotgun_zero: 25.0,
            shotgun_report: 1.2,
            pellet_puff_share: 0.35,
            mp5_unlock: 6,
            mp5_magazine: 50,
            mp5_burst: 5,
            mp5_burst_gap: 0.075,
            mp5_interval: 0.45,
            mp5_reload_seconds: 3.0,
            mp5_power: 0.4,
            mp5_range: 150.0,
            mp5_speed: 400.0,
            mp5_zero: 50.0,
            mp5_climb_degrees: 0.15,
            mp5_report: 0.8,
            long_dart_unlock: 5,
            long_dart_speed: 170.0,
            long_dart_range: 170.0,
            long_dart_zero: 40.0,
            fast_dart_unlock: 8,
            fast_dart_onset_seconds: 2.0,
        }
    }
}

impl WeaponParams {
    /// The gun as built, before any trophy upgrade: the tranquiliser here is
    /// the one a new profile carries. What a hunt actually fires is
    /// [`crate::progression::Unlocked::gun`], which applies the dart
    /// upgrades the profile has earned.
    pub fn gun(&self, weapon: Weapon) -> Gun {
        // Every gun is one round a shot, at full power to its range, heard
        // as far as the rifles are — unless it says otherwise below.
        let base = Gun {
            magazine: 1,
            reload_seconds: 1.0,
            interval: 0.0,
            power: 1.0,
            range: self.rifle_range,
            speed: self.rifle_speed,
            zero: self.rifle_zero,
            pellets: 1,
            spread: 0.0,
            falloff: 0.0,
            report: if weapon.is_loud() { 1.0 } else { 0.0 },
            burst: 1,
            burst_gap: 0.0,
            climb: 0.0,
        };
        match weapon {
            Weapon::SemiAuto => Gun {
                magazine: self.semi_magazine.max(1),
                reload_seconds: self.semi_reload_seconds,
                interval: self.semi_interval,
                ..base
            },
            Weapon::DoubleRifle => Gun {
                magazine: self.double_magazine.max(1),
                reload_seconds: self.double_reload_seconds,
                interval: self.double_interval,
                power: self.double_power,
                ..base
            },
            Weapon::Tranquiliser => Gun {
                magazine: self.dart_magazine.max(1),
                reload_seconds: self.dart_reload_seconds,
                interval: self.dart_interval,
                power: 0.0,
                range: self.dart_range,
                speed: self.dart_speed,
                zero: self.dart_zero,
                ..base
            },
            // One arrow on the string at a time, and another on it the
            // moment the last is gone: a magazine of one that refills itself,
            // which is "unlimited" without a counter to run down.
            Weapon::Bow => Gun {
                magazine: 1,
                reload_seconds: self.bow_reload_seconds,
                interval: self.bow_reload_seconds,
                power: self.bow_power,
                range: self.bow_range,
                speed: self.arrow_speed,
                zero: self.arrow_zero,
                ..base
            },
            Weapon::LeverAction => Gun {
                magazine: self.lever_magazine.max(1),
                reload_seconds: self.lever_reload_seconds,
                interval: self.lever_interval,
                power: self.lever_power,
                ..base
            },
            Weapon::HeavySemiAuto => Gun {
                magazine: self.heavy_magazine.max(1),
                reload_seconds: self.heavy_reload_seconds,
                interval: self.heavy_interval,
                power: self.heavy_power,
                report: self.heavy_report.max(0.0),
                ..base
            },
            Weapon::Nitro => Gun {
                magazine: self.nitro_magazine.max(1),
                reload_seconds: self.nitro_reload_seconds,
                interval: self.nitro_interval,
                power: self.nitro_power,
                report: self.nitro_report.max(0.0),
                ..base
            },
            // The bow's pattern: one bolt spanned at a time, the next ready
            // once the string is cocked again.
            Weapon::Crossbow => Gun {
                magazine: 1,
                reload_seconds: self.crossbow_reload_seconds,
                interval: self.crossbow_reload_seconds,
                power: self.crossbow_power,
                range: self.crossbow_range,
                speed: self.bolt_speed,
                zero: self.bolt_zero,
                ..base
            },
            Weapon::Shotgun => Gun {
                magazine: self.shotgun_magazine.max(1),
                reload_seconds: self.shotgun_reload_seconds,
                interval: self.shotgun_interval,
                power: self.pellet_power,
                range: self.shotgun_range,
                speed: self.shotgun_speed,
                zero: self.shotgun_zero,
                pellets: self.shotgun_pellets.max(1),
                spread: self.shotgun_spread_degrees.max(0.0).to_radians(),
                falloff: self.shotgun_falloff,
                report: self.shotgun_report.max(0.0),
                ..base
            },
            Weapon::Mp5 => Gun {
                magazine: self.mp5_magazine.max(1),
                reload_seconds: self.mp5_reload_seconds,
                interval: self
                    .mp5_interval
                    .max(self.mp5_burst_gap * self.mp5_burst.saturating_sub(1) as f32),
                power: self.mp5_power,
                range: self.mp5_range,
                speed: self.mp5_speed,
                zero: self.mp5_zero,
                report: self.mp5_report.max(0.0),
                burst: self.mp5_burst.max(1),
                burst_gap: self.mp5_burst_gap.max(0.0),
                climb: self.mp5_climb_degrees.to_radians(),
                ..base
            },
        }
    }
}

/// The player's gun state, and what the hunt has produced so far.
#[derive(Resource, Default)]
pub struct Armoury {
    /// Which gun the magazine below belongs to. If the hunt's weapon changes
    /// — the dev panel, `Tab` — the magazine is refilled for the new one.
    pub loaded_for: Option<Weapon>,
    /// Rounds or darts left.
    pub rounds: u32,
    /// Seconds left of a reload.
    pub reloading_for: f32,
    /// Seconds before the next shot is allowed at all.
    pub ready_in: f32,
    /// What the last shot did, and how long ago, for the HUD.
    pub last_result: Option<(String, f32)>,
    pub kills: u32,
    pub captures: u32,
    /// The share of every reload's time the "faster reloads" perk saves: 0
    /// without it. Written each frame by [`crate::perks`]; read only by
    /// [`Armoury::tick`], which runs the countdown that much faster. So
    /// `reloading_for` stays in the gun's own seconds and everything that
    /// reads a reload's progress from it agrees.
    pub reload_haste: f32,
    /// A burst still leaving the barrel: the MP5's, after its first round.
    pub burst: Option<Burst>,
}

/// The rest of a burst: how many rounds are still to go, how long until the
/// next, how many have gone (for the climb), and the aim it was fired along.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Burst {
    pub left: u32,
    pub next_in: f32,
    pub fired: u32,
    pub from: Vec3,
    pub dir: Vec3,
}

impl Armoury {
    /// A round for a burst already under way: taken from the magazine if
    /// there is one, starting the reload if it was the last.
    pub fn burst_round(&mut self, gun: Gun) -> bool {
        if self.rounds == 0 {
            return false;
        }
        self.rounds -= 1;
        if self.rounds == 0 {
            self.reloading_for = gun.reload_seconds;
        }
        true
    }
}

/// The aim of a burst's round `fired` after its first: tipped up by `climb`
/// a round, as the muzzle rises, with a little sideways wander hashed from
/// the round so a burst is a short string up the target and not a column.
pub fn burst_dir(aim: Vec3, climb: f32, fired: u32, seed: u32) -> Vec3 {
    let aim = aim.normalize_or(Vec3::NEG_Z);
    let right = aim.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = climb * fired as f32;
    let side = climb * 0.4 * (unit(hash3(seed, fired, 0x0B57)) * 2.0 - 1.0);
    (Quat::from_axis_angle(Vec3::Y, side) * Quat::from_axis_angle(right, up) * aim).normalize()
}

impl Armoury {
    /// A reload's real seconds left, with the perk taken into account.
    pub fn reload_left(&self) -> f32 {
        self.reloading_for * (1.0 - self.reload_haste.clamp(0.0, 0.9))
    }

    /// One frame of reloading, and refilling for a different gun.
    pub fn tick(&mut self, weapon: Weapon, gun: Gun, dt: f32) {
        if self.loaded_for != Some(weapon) {
            self.loaded_for = Some(weapon);
            self.rounds = gun.magazine;
            self.reloading_for = 0.0;
            self.ready_in = 0.0;
        }
        self.ready_in = (self.ready_in - dt).max(0.0);
        if self.reloading_for > 0.0 {
            self.reloading_for -= dt / (1.0 - self.reload_haste.clamp(0.0, 0.9));
            if self.reloading_for <= 0.0 {
                self.reloading_for = 0.0;
                self.rounds = gun.magazine;
            }
        }
    }

    /// Pull the trigger. True if a round went; empties start the reload.
    pub fn fire(&mut self, gun: Gun) -> bool {
        if self.ready_in > 0.0 || self.reloading_for > 0.0 {
            return false;
        }
        if self.rounds == 0 {
            self.reloading_for = gun.reload_seconds;
            return false;
        }
        self.rounds -= 1;
        self.ready_in = gun.interval;
        if self.rounds == 0 {
            self.reloading_for = gun.reload_seconds;
        }
        true
    }
}

/// The trigger, pulled. Written by the mouse — and by `--shoot-test`, which is
/// why it is a message: the self-test goes through exactly the path a click
/// does.
#[derive(Message, Clone, Copy, Debug)]
pub struct Fire {
    pub from: Vec3,
    /// Unit length.
    pub dir: Vec3,
}

/// A rifle went off here. The thing the gunfire rule and the audio both hear.
/// A dart raises nothing: the tranquiliser is silent. Nor does an arrow.
#[derive(Message, Clone, Copy, Debug)]
pub struct Gunshot {
    pub at: Vec3,
    /// How far it carries, as a multiple of the gunfire rule's radius: the
    /// gun's [`Gun::report`]. One for the rifles, 2.5 for the .600 Nitro.
    pub loudness: f32,
}

/// An arrow or a bolt left the bow. **Nothing on the island hears it** — no
/// creature system reads this; it is the hunter's own twang, for the audio,
/// and a count for `--bow-test`. The bows' silence is that this is not a
/// [`Gunshot`].
#[derive(Message, Clone, Copy, Debug)]
pub struct Loosed;

/// What an arrow came down in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Landing {
    /// It stands in the ground where it went in.
    Ground,
    /// Gone, with a splash.
    Water,
    /// It hit this animal, and stays in it.
    Animal(Entity),
    /// Past its range: harmless from here on, falling with this velocity.
    Spent(Vec3),
}

/// Where an arrow's flight ended, for [`crate::arrows`] to draw what is
/// left of it. `id` is the [`Round::id`] of the arrow.
#[derive(Message, Clone, Copy, Debug)]
pub struct ArrowLanded {
    pub id: u32,
    /// The bow's arrow or the crossbow's bolt: which is drawn where it lies.
    pub weapon: Weapon,
    pub at: Vec3,
    /// Its direction of travel at the end, unit length.
    pub dir: Vec3,
    pub into: Landing,
}

/// How many darts drop an animal of this length. DESIGN.md: 1 below a polar
/// bear or a yeti, 2 above, and never more — a capture rule, not a damage
/// model. Which is also why the tranquiliser holds two.
pub fn darts_needed(length: f32) -> u32 {
    if larger_than_a_polar_bear(length) {
        2
    } else {
        1
    }
}

/// Where along a ray it first enters a cylinder from `a` to `b` of `radius`,
/// **flat at both ends**, or `None`. The whole of hit detection: an animal is
/// a handful of these ([`hit_shapes`]).
///
/// Flat-ended because the parts are drawn flat-ended and meet at flat joints.
/// The capsules this replaced had a round cap the torso's radius across at
/// each end, which reached a metre down the tail of a large animal and called
/// a round there a body shot.
///
/// The distance is to where the ray goes **in** — through the curved side
/// or an end — not to its closest approach: with the closest approach a fat
/// torso and a thin skull side by side read nearly the same, and the torso
/// won a shot that was plainly through the head. From inside, it is zero.
pub fn ray_hits_cylinder(
    origin: Vec3,
    dir: Vec3,
    range: f32,
    a: Vec3,
    b: Vec3,
    radius: f32,
) -> Option<f32> {
    let axis = b - a;
    let length = axis.length();
    let r2 = radius * radius;
    let w = origin - a;
    if length <= 1e-5 {
        // No length to speak of: a ball, so a joint is not a hole.
        let along = w.dot(dir);
        let miss = (w - dir * along).length_squared();
        let s = -along - (r2 - miss).max(0.0).sqrt();
        return (miss <= r2 && s <= range && -along >= 0.0).then_some(s.max(0.0));
    }
    let u = axis / length;
    let (d_along, w_along) = (dir.dot(u), w.dot(u));
    let d_across = dir - u * d_along;
    let w_across = w - u * w_along;
    if (0.0..=length).contains(&w_along) && w_across.length_squared() <= r2 {
        return Some(0.0);
    }
    let mut first: Option<f32> = None;
    let mut entered = |s: f32| {
        if (0.0..=range).contains(&s) {
            first = Some(first.map_or(s, |it: f32| it.min(s)));
        }
    };
    // The curved side, where the ray comes within the radius of the axis
    // somewhere along the part's length.
    let across = d_across.length_squared();
    if across > 1e-12 {
        let half_b = w_across.dot(d_across);
        let c = w_across.length_squared() - r2;
        let discriminant = half_b * half_b - across * c;
        if discriminant >= 0.0 {
            let s = (-half_b - discriminant.sqrt()) / across;
            if (0.0..=length).contains(&(w_along + d_along * s)) {
                entered(s);
            }
        }
    }
    // And the two flat ends.
    if d_along.abs() > 1e-9 {
        for end in [0.0, length] {
            let s = (end - w_along) / d_along;
            if (w_across + d_across * s).length_squared() <= r2 {
                entered(s);
            }
        }
    }
    first
}

/// How far a ray goes before the ground or the water stops it. Every lake is
/// at sea level, so one surface covers them all: a round aimed at a wading
/// animal's legs goes into the lake, as it would.
pub fn terrain_stops(field: &Heightfield, origin: Vec3, dir: Vec3, range: f32) -> f32 {
    let step = 0.5;
    let mut travelled = step;
    while travelled <= range {
        let at = origin + dir * travelled;
        if at.y < field.height_at(at.x, at.z).max(SEA_LEVEL) {
            return travelled;
        }
        travelled += step;
    }
    range
}

/// One piece of an animal as a round sees it: a flat-ended cylinder from `a`
/// to `b`, and what a round into it costs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitShape {
    pub a: Vec3,
    pub b: Vec3,
    pub radius: f32,
    pub region: Region,
}

/// An animal for hit-testing, standing at `at` facing `heading` with its
/// torso pitched `pitch` ([`Creature::pitch`]): every part as it is drawn
/// ([`crate::creatures::drawn_segments`]), widened by `allowance` — a hunter
/// who put the crosshair on the animal should hit it.
///
/// Andrew, 2026-12-15: **"hits need to be in the main body from rump to base
/// of skull"** — the torso, from the hips to the shoulders, and the neck to
/// where the skull begins, are [`Region::Body`]. The skull is the head
/// (a lethal round there still kills outright, his rule of 2026-12-04). The
/// tail and the legs — "tails and feet" — are the minor wound.
pub fn hit_shapes(
    at: Vec3,
    heading: f32,
    pitch: f32,
    species: &Species,
    allowance: f32,
) -> Vec<HitShape> {
    use crate::creatures::Part;
    let turn = Quat::from_rotation_y(heading);
    crate::creatures::drawn_segments(species, pitch)
        .into_iter()
        .map(|segment| {
            let region = match segment.part {
                Part::Head => Region::Head,
                Part::Torso | Part::Neck => Region::Body,
                Part::Tail(_) => Region::Tail,
                Part::Thigh | Part::Shin | Part::Foot | Part::Arm => Region::Leg,
            };
            let radius = segment.radius * allowance.max(0.1);
            HitShape {
                a: at + turn * segment.from,
                b: at + turn * segment.to,
                // A skull is never less than a fair target, however small the
                // animal: the old capsule's floor.
                radius: if region == Region::Head {
                    radius.max(0.35)
                } else {
                    radius.max(0.05)
                },
                region,
            }
        })
        .collect()
}

/// Where to aim for a round into `region` of an animal: the middle of its
/// skull, of its torso, of its tail's middle segment, or of a hind shin —
/// for the self-tests and `--demo`, which aim as a hunter would.
pub fn aim_point(region: Region, at: Vec3, heading: f32, pitch: f32, species: &Species) -> Vec3 {
    use crate::creatures::Part;
    let wanted = match region {
        Region::Head => Part::Head,
        Region::Body => Part::Torso,
        Region::Tail => Part::Tail(1),
        Region::Leg => Part::Shin,
    };
    let turn = Quat::from_rotation_y(heading);
    crate::creatures::drawn_segments(species, pitch)
        .into_iter()
        .find(|it| it.part == wanted)
        .map_or(at, |it| at + turn * (it.from + it.to) * 0.5)
}

/// Where a hunter at `from` aims to put a round into `region` of an animal:
/// [`aim_point`] if a round there would be called that region, and otherwise
/// the first of a spread of points over the region's parts that would be —
/// over the rump rather than up the tail of an animal going away. For the
/// self-tests, which aim as a hunter would, judged by the same shapes and
/// [`Region::of`] as a round.
pub fn clear_aim(
    from: Vec3,
    region: Region,
    at: Vec3,
    heading: f32,
    pitch: f32,
    species: &Species,
    allowance: f32,
) -> Vec3 {
    let shapes = hit_shapes(at, heading, pitch, species, allowance);
    let judged = |point: Vec3| {
        let dir = (point - from).normalize_or_zero();
        let range = point.distance(from) + 50.0;
        let entries: Vec<(Region, Option<f32>)> = shapes
            .iter()
            .map(|it| {
                let entry = ray_hits_cylinder(from, dir, range, it.a, it.b, it.radius);
                (it.region, entry)
            })
            .collect();
        Region::of(&entries).map(|(region, _)| region)
    };
    let first = aim_point(region, at, heading, pitch, species);
    if judged(first) == Some(region) {
        return first;
    }
    for shape in shapes.iter().filter(|it| it.region == region) {
        let axis = shape.b - shape.a;
        let along = axis.normalize_or(Vec3::Z);
        let up = (Vec3::Y - along * along.y).normalize_or(Vec3::Y);
        for t in [0.5, 0.25, 0.75, 0.1, 0.9] {
            for lift in [0.0, 0.5, 0.8, -0.5] {
                let point = shape.a + axis * t + up * shape.radius * lift;
                if judged(point) == Some(region) {
                    return point;
                }
            }
        }
    }
    first
}

/// Where a round went in, which is what it costs the animal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// Andrew's absolute rule: a head shot kills outright. A dart there
    /// counts as one in the body (Andrew, 2026-12-15).
    Head,
    /// "The main body from rump to base of skull": the torso and the neck.
    /// One round of the gun's power, or a dart that counts.
    Body,
    /// A leg or the tail: "a minor wound of like 5-10 percent", no more than
    /// 30% of the animal's life in all ([`minor_wound`]), and a dart there
    /// does not count towards a capture. The badly placed shot, which leaves
    /// an animal on its feet and bleeding.
    Leg,
    Tail,
}

impl Region {
    /// The shape a ray entered first decides it — `entries` pairs each
    /// shape's region with where the ray went into it — with two allowances
    /// where parts meet: the skull wins if the ray reaches it within half a
    /// metre of first touching the animal (the first version lost a
    /// dead-centre head shot to the neck by a few centimetres), and the body
    /// beats a limb or the tail by the same margin, so a round into the flank
    /// just above the leg, or into the rump past the root of the tail, is not
    /// called a leg or a tail.
    pub fn of(entries: &[(Region, Option<f32>)]) -> Option<(Region, f32)> {
        let first = entries.iter().filter_map(|(_, at)| *at).reduce(f32::min)?;
        let within = |wanted: Region| {
            entries
                .iter()
                .any(|(region, at)| *region == wanted && at.is_some_and(|it| it <= first + 0.5))
        };
        let region = if within(Region::Head) {
            Region::Head
        } else if within(Region::Body) {
            Region::Body
        } else {
            entries
                .iter()
                .filter_map(|(region, at)| at.map(|it| (*region, it)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(Region::Leg, |(region, _)| region)
        };
        Some((region, first))
    }

    pub fn name(self) -> &'static str {
        match self {
            Region::Head => "head",
            Region::Body => "body",
            Region::Leg => "leg",
            Region::Tail => "tail",
        }
    }

    /// The tail and the legs: Andrew's minor wound.
    pub fn minor(self) -> bool {
        matches!(self, Region::Leg | Region::Tail)
    }
}

/// What a minor wound — a round, an arrow or a dart in the tail or a leg —
/// takes off an animal of `max` health that has already lost `taken` to
/// minor wounds, `roll` (0–1) of the way between the low and high shares.
///
/// Andrew, 2026-12-15: "tails and feet are minor wound of like 5-10 percent
/// but max out at 30 percent damage." So each is 5–10% of its life, whatever
/// the weapon, and once minor wounds have taken 30% of it, another takes
/// nothing: a hunter cannot whittle an animal down through its tail.
pub fn minor_wound(params: &WeaponParams, max: f32, taken: f32, roll: f32) -> f32 {
    let low = params.minor_wound_min.clamp(0.0, 1.0);
    let high = params.minor_wound_max.clamp(low, 1.0);
    let share = low + (high - low) * roll.clamp(0.0, 1.0);
    let room = (params.minor_wound_cap.clamp(0.0, 1.0) * max - taken).max(0.0);
    (share * max).min(room)
}

pub struct WeaponsPlugin;

impl Plugin for WeaponsPlugin {
    fn build(&self, app: &mut App) {
        let args: Vec<String> = std::env::args().collect();
        let flag = |name: &str, value: &str| {
            args.windows(2)
                .any(|pair| pair[0] == name && pair[1] == value)
        };
        app.insert_resource(Hunt {
            kind: if flag("--hunt", "trophy") || flag("--hunt", "any") {
                HuntType::Trophy
            } else if flag("--hunt", "cull") || flag("--hunt", "cull-darts") {
                HuntType::Cull
            } else if flag("--hunt", "recovery") {
                HuntType::Recovery
            } else {
                HuntType::Survival
            },
            // `--rifle double|bow|lever|heavy|nitro|crossbow|shotgun|mp5`: a
            // dev choice, so it ignores the trophy locks the hub keeps.
            rifle: args
                .windows(2)
                .find(|pair| pair[0] == "--rifle")
                .and_then(|pair| Rifle::parse(&pair[1]))
                .unwrap_or_default(),
            any_animal: flag("--hunt", "any"),
            darts: flag("--hunt", "cull-darts"),
        })
        .init_resource::<WeaponParams>()
        .init_resource::<Armoury>()
        .init_resource::<InFlight>()
        .init_resource::<crate::progression::Unlocked>()
        .add_message::<Fire>()
        .add_message::<Gunshot>()
        .add_message::<Loosed>()
        .add_message::<ArrowLanded>()
        .add_plugins(crate::arrows::ArrowsPlugin)
        .add_plugins(crate::progression::ProgressionPlugin)
        // After the senses, so "had it seen the hunter when the dart landed"
        // reads this frame; before the animals decide, so they hear the shot
        // the frame it is fired.
        .add_systems(
            Update,
            (pull_trigger, fire_rounds, fly_rounds, take_effect)
                .chain()
                .in_set(Shooting)
                .after(crate::perception::Sensing)
                .before(crate::creatures::Deciding),
        );
    }
}

/// The trigger, the flight and the darts taking effect: what reads a shot's
/// results — the puff a miss kicks up, the gun's recoil — runs after it.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Shooting;

/// The mouse. Left button fires, one round per click; `R` reloads early;
/// `Tab` swaps hunt type, for development only, until the lodge chooses it.
///
/// One round per click, Andrew 2026-12-04 — every shot a decision, which
/// suits a rule that charges for each one. There is deliberately no key to
/// change rifle: the survival hunter picks one before the hunt and keeps it.
#[expect(
    clippy::too_many_arguments,
    reason = "the trigger reads both input devices, the UI's claim on them, the \
              cursor, the hunt and the gun, and where the player is aiming"
)]
fn pull_trigger(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<UiFocus>,
    mut hunt: ResMut<Hunt>,
    params: Res<WeaponParams>,
    unlocked: Res<crate::progression::Unlocked>,
    mut armoury: ResMut<Armoury>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    player: Single<(&Transform, &Player)>,
    session: Res<crate::session::Session>,
    sway: Res<crate::aim::AimSway>,
    binoculars: Option<Res<crate::gear::Binoculars>>,
    mut fire: MessageWriter<Fire>,
) {
    let (player, hunter) = *player;
    if !focus.keyboard && keys.just_pressed(KeyCode::Tab) {
        hunt.cycle();
        info!("Switched to a {} — {}", hunt.name(), hunt.weapon().name());
    }
    // Only with the mouse captured: a free cursor is a cursor on the dev
    // panel, and clicking a slider must not shoot a Stegosaurus. Nor while
    // swimming — Andrew: "swim slowly, no shooting" — nor once it is over.
    if cursor.grab_mode == CursorGrabMode::None
        || focus.pointer
        || hunter.swimming
        || session.over()
    {
        return;
    }
    let gun = unlocked.gun(&params, hunt.weapon());
    if !focus.keyboard
        && keys.just_pressed(KeyCode::KeyR)
        && armoury.rounds < gun.magazine
        && armoury.reloading_for <= 0.0
    {
        armoury.reloading_for = gun.reload_seconds;
    }
    // The gun is lowered while the binoculars are up (`crate::gear`).
    let glassing = binoculars.is_some_and(|it| it.up);
    if buttons.just_pressed(MouseButton::Left) && !glassing {
        fire.write(Fire {
            from: player.translation,
            // Along the crosshair, which follows the breath (`crate::aim`).
            dir: sway.aim(player.rotation),
        });
    }
}

/// A round, a dart or an arrow in flight. Not an entity — a list is all there
/// is to step. Only arrows are drawn, by [`crate::arrows`], which finds each
/// one's mesh by its `id`.
#[derive(Clone, Copy, Debug)]
pub struct Round {
    /// Counts up from the first shot of the session; unique while in flight.
    pub id: u32,
    pub weapon: Weapon,
    pub power: f32,
    /// Where it was fired from: what the hit animal runs from.
    pub from: Vec3,
    pub at: Vec3,
    pub velocity: Vec3,
    pub travelled: f32,
    pub range: f32,
    /// The share of its power gone by the end of its range: [`Gun::falloff`].
    pub falloff: f32,
}

/// Everything in the air.
#[derive(Resource, Default)]
pub struct InFlight(pub Vec<Round>);

/// The velocity a round leaves the muzzle with, aimed along `aim` by a sight
/// **zeroed** at `zero` metres: tipped up just enough that, falling, it
/// crosses the line of sight again at that distance. So the crosshair is
/// true at the zero, a touch high short of it, and ever lower beyond —
/// which is what holdover is.
///
/// Small-angle and flat-fire, which is exact enough for a rifle and good to
/// a few centimetres for a dart inside its range.
pub fn launch(aim: Vec3, speed: f32, zero: f32, gravity: f32) -> Vec3 {
    let aim = aim.normalize_or_zero();
    let speed = speed.max(1.0);
    let rise = gravity * zero.max(0.0) / (2.0 * speed * speed);
    // "Up" as seen along the barrel: the world's up with the aim taken out.
    let up = (Vec3::Y - aim * aim.y).normalize_or_zero();
    (aim + up * rise).normalize_or_zero() * speed
}

/// How far below the line of sight a round from `gun` is at `distance` —
/// negative short of the zero, where it is still rising — and so how much
/// higher than the target to hold. The flat-fire form of [`launch`]'s arc.
pub fn holdover(gun: Gun, gravity: f32, distance: f32) -> f32 {
    let speed = gun.speed.max(1.0);
    let rise = gravity * gun.zero.max(0.0) / (2.0 * speed * speed);
    let t = distance / speed;
    0.5 * gravity * t * t - rise * distance
}

/// Where each of a shotgun's `pellets` goes, aimed along `aim`: spread over a
/// cone of half-angle `spread`, evenly by area — the square root keeps them
/// from bunching at the centre — and the same pattern for the same `seed`.
/// One pellet, or no spread, is the aim itself.
pub fn pellet_dirs(aim: Vec3, pellets: u32, spread: f32, seed: u32) -> Vec<Vec3> {
    let aim = aim.normalize_or(Vec3::NEG_Z);
    if pellets <= 1 || spread <= 0.0 {
        return vec![aim; pellets.max(1) as usize];
    }
    let right = aim.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(aim);
    (0..pellets)
        .map(|pellet| {
            let off = spread.min(1.2) * unit(hash3(seed, pellet, 0x5407)).sqrt();
            let around = std::f32::consts::TAU * unit(hash3(seed, pellet, 0x5408));
            (aim + (right * around.cos() + up * around.sin()) * off.tan()).normalize()
        })
        .collect()
}

/// Every trigger pull this frame: is the gun ready, and if so a round leaves
/// the barrel — a charge of pellets, from the shotgun — and, from a gun, the
/// noise the gunfire rule hears, hit or miss, as loud as that gun's report.
/// A bow or a crossbow makes no such noise: only the hunter hears it go
/// ([`Loosed`]). Where it lands is [`fly_rounds`].
#[expect(
    clippy::too_many_arguments,
    reason = "a shot reads the hunt, the gun, what the trophies have opened and \
              the armoury, and tells the flight, the island (a gun) or only the \
              hunter (a bow)"
)]
fn fire_rounds(
    time: Res<Time>,
    hunt: Res<Hunt>,
    params: Res<WeaponParams>,
    unlocked: Res<crate::progression::Unlocked>,
    mut armoury: ResMut<Armoury>,
    mut in_flight: ResMut<InFlight>,
    mut fired: MessageReader<Fire>,
    mut gunshots: MessageWriter<Gunshot>,
    mut loosed: MessageWriter<Loosed>,
    mut next_id: Local<u32>,
) {
    let dt = time.delta_secs();
    let weapon = hunt.weapon();
    let gun = unlocked.gun(&params, weapon);
    armoury.tick(weapon, gun, dt);
    if let Some((_, age)) = &mut armoury.last_result {
        *age += dt;
    }
    let send = |in_flight: &mut InFlight, next_id: &mut u32, from: Vec3, dir: Vec3| {
        *next_id = next_id.wrapping_add(1);
        in_flight.0.push(Round {
            id: *next_id,
            weapon,
            power: gun.power,
            from,
            at: from,
            velocity: launch(dir, gun.speed, gun.zero, params.gravity),
            travelled: 0.0,
            range: gun.range,
            falloff: gun.falloff,
        });
    };

    // A burst under way: each round at its moment, climbing as it goes,
    // until the burst or the magazine runs out. Silent to the gunfire rule —
    // the pull that started it was the report (DESIGN.md: one step "each
    // time the trigger is pulled").
    if let Some(mut burst) = armoury.burst.take() {
        burst.next_in -= dt;
        while burst.left > 0 && burst.next_in <= 0.0 && armoury.burst_round(gun) {
            let dir = burst_dir(burst.dir, gun.climb, burst.fired, *next_id);
            send(&mut in_flight, &mut next_id, burst.from, dir);
            burst.fired += 1;
            burst.left -= 1;
            burst.next_in += gun.burst_gap.max(1e-3);
        }
        if burst.left > 0 && armoury.rounds > 0 && armoury.reloading_for <= 0.0 {
            armoury.burst = Some(burst);
        }
    }

    for shot in fired.read() {
        if !armoury.fire(gun) {
            continue;
        }
        // The noise is the shot, hit or miss — that is the rule. A dart, an
        // arrow and a bolt make none.
        if weapon.is_loud() {
            gunshots.write(Gunshot {
                at: shot.from,
                loudness: gun.report,
            });
        } else if weapon.flies_visibly() {
            loosed.write(Loosed);
        }
        for dir in pellet_dirs(shot.dir, gun.pellets, gun.spread, next_id.wrapping_add(1)) {
            send(&mut in_flight, &mut next_id, shot.from, dir);
        }
        if gun.burst > 1 && armoury.rounds > 0 {
            armoury.burst = Some(Burst {
                left: gun.burst - 1,
                next_in: gun.burst_gap,
                fired: 1,
                from: shot.from,
                dir: shot.dir,
            });
        }
    }
}

/// Every animal a round might hit, and everything a hit changes on it.
type Targets<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Transform,
        &'static Creature,
        &'static Species,
        &'static mut Health,
        &'static mut Behaviour,
        &'static Senses,
        Option<&'static mut crate::tracking::Bleeding>,
    ),
>;

/// Every round in the air moves on by this frame's worth of flight, falling
/// as it goes, and stops in the first thing it meets: an animal, the ground,
/// or the end of its range.
#[expect(
    clippy::too_many_arguments,
    reason = "a round in flight reads the ground it travels over and every \
              animal it might hit, and what it does there"
)]
fn fly_rounds(
    mut commands: Commands,
    time: Res<Time>,
    field: Res<Heightfield>,
    params: Res<WeaponParams>,
    behaviour_params: Res<BehaviourParams>,
    mut armoury: ResMut<Armoury>,
    mut in_flight: ResMut<InFlight>,
    mut animals: Targets,
    mut missed: MessageWriter<crate::impact::Missed>,
    mut struck: MessageWriter<crate::impact::Struck>,
    compounds: Res<crate::world::compound::Compounds>,
    mut landed: MessageWriter<ArrowLanded>,
    unlocked: Res<crate::progression::Unlocked>,
) {
    let dt = time.delta_secs();
    let gravity = Vec3::NEG_Y * params.gravity;
    let onset = unlocked.dart_onset(&params);

    for mut round in std::mem::take(&mut in_flight.0) {
        // This frame's stretch of the arc, as a straight segment: at 800 m/s
        // that is thirteen metres, along which the curve is a millimetre.
        let start = round.at;
        let end = start + round.velocity * dt + gravity * (0.5 * dt * dt);
        round.velocity += gravity * dt;
        let span = end - start;
        let length = span.length();
        if length <= f32::EPSILON {
            continue;
        }
        let dir = span / length;
        // The ground, the water, or a compound's walls: whatever stops it
        // first. Rounds do not go through a palisade.
        let ground =
            terrain_stops(&field, start, dir, length).min(compounds.ray_stops(start, dir, length));
        let arrow = round.weapon.flies_visibly();
        let pellet = round.weapon == Weapon::Shotgun;

        // The nearest animal the segment passes through before the ground,
        // and where on it the round went in. See `Region::of`. One already
        // dead this frame — a charge's first pellets felled it — is a body
        // being taken down, not a target. Each animal's shapes are only
        // worked out if the segment comes within its length of it.
        let hit = animals
            .iter()
            .filter_map(|(entity, transform, creature, species, health, ..)| {
                if !health.alive() {
                    return None;
                }
                let root = transform.translation;
                let reach = species.total_length() + species.leg_length + 1.0;
                if !passes_within(start, dir, length, root, reach) {
                    return None;
                }
                let entries: Vec<(Region, Option<f32>)> = hit_shapes(
                    root,
                    creature.heading,
                    creature.pitch,
                    species,
                    params.hit_allowance,
                )
                .into_iter()
                .map(|it| {
                    let entry = ray_hits_cylinder(start, dir, length, it.a, it.b, it.radius);
                    (it.region, entry)
                })
                .collect();
                let (region, first) = Region::of(&entries)?;
                (first < ground).then_some((entity, first, region))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));

        let Some((entity, along, region)) = hit else {
            round.travelled += length;
            round.at = end;
            if ground < length || round.travelled >= round.range {
                let into_ground = ground < length;
                let stopped = if into_ground {
                    start + dir * ground
                } else {
                    end
                };
                let into_water = field.height_at(stopped.x, stopped.z) <= SEA_LEVEL;
                info!(
                    "Missed: the {} {} {:.0} m out",
                    round.weapon.name(),
                    if !into_ground {
                        if arrow {
                            "was spent"
                        } else {
                            "ran out of range"
                        }
                    } else if into_water {
                        "went into the water"
                    } else {
                        "went into the ground"
                    },
                    stopped.distance(round.from),
                );
                // Where it struck is what the hunter needs to see, to hold
                // differently next time. A round that ran out of range in
                // the air has nowhere to show. An arrow throws a smaller puff:
                // the arrow left standing is most of its mark. A pellet's is
                // one of a charge's worth, so each is smaller still.
                if into_ground {
                    missed.write(crate::impact::Missed {
                        at: stopped,
                        from: round.from,
                        size: if arrow {
                            params.arrow_puff_share
                        } else if pellet {
                            params.pellet_puff_share
                        } else {
                            1.0
                        },
                    });
                }
                if arrow {
                    landed.write(ArrowLanded {
                        id: round.id,
                        weapon: round.weapon,
                        at: stopped,
                        dir,
                        into: match (into_ground, into_water) {
                            (false, _) => Landing::Spent(round.velocity),
                            (true, true) => Landing::Water,
                            (true, false) => Landing::Ground,
                        },
                    });
                }
                // The pellets of a charge that hit said so; the ones that
                // missed beside them do not talk over it.
                let hit_just_now = armoury
                    .last_result
                    .as_ref()
                    .is_some_and(|(text, age)| text != "missed" && *age < 0.5);
                if !(pellet && hit_just_now) {
                    armoury.last_result = Some(("missed".into(), 0.0));
                }
            } else {
                in_flight.0.push(round);
            }
            continue;
        };
        let distance = round.travelled + along;
        let Ok((_, transform, _, species, mut health, mut behaviour, senses, bleeding)) =
            animals.get_mut(entity)
        else {
            continue;
        };
        if arrow {
            landed.write(ArrowLanded {
                id: round.id,
                weapon: round.weapon,
                at: start + dir * along,
                dir,
                into: Landing::Animal(entity),
            });
        }

        // What it still carries this far out: all of it, but for a pellet.
        let power = power_at(round.power, round.falloff, round.range, distance);

        match round.weapon {
            // An arrow wounds as a rifle round does, only weaker: the same
            // regions, the same blood, the same run — and the head is still
            // the head. What it does not do is tell the island. So does a
            // bolt, and so does each pellet of a charge.
            Weapon::SemiAuto
            | Weapon::DoubleRifle
            | Weapon::Bow
            | Weapon::LeverAction
            | Weapon::HeavySemiAuto
            | Weapon::Nitro
            | Weapon::Crossbow
            | Weapon::Shotgun
            | Weapon::Mp5 => {
                // Seen and heard: a puff of blood where it went in, and the
                // thump that comes back from a hit (`impact`, `audio`).
                struck.write(crate::impact::Struck {
                    at: start + dir * along,
                    from: round.from,
                    dir,
                    region,
                });
                // The gun's power off the same pool the animals' teeth draw
                // from — one round for the semi-auto, three for the double — or
                // all of it, through the skull. Andrew, 2026-12-04: "head shot
                // kills outright", whatever the size. The tail or a leg is
                // Andrew's minor wound of 2026-12-15, whatever the gun: 5–10%
                // of its life, and never more than 30% from minor wounds in all.
                let minor = match region {
                    Region::Head => {
                        health.current = 0.0;
                        None
                    }
                    Region::Body => {
                        health.current -= LETHAL_ROUND * power;
                        None
                    }
                    Region::Leg | Region::Tail => {
                        let took = minor_wound(
                            &params,
                            health.max,
                            health.minor,
                            unit(hash3(behaviour.id, round.id, 0x3140)),
                        );
                        health.minor += took;
                        health.current -= took;
                        Some(took)
                    }
                };
                behaviour.wounded_for = behaviour_params.wounded_seconds;
                if health.alive() {
                    // It bleeds, and — unless it is coming for you — it runs.
                    // DESIGN.md: "a badly placed shot produces a wounded
                    // animal that runs and must be tracked". The run is the
                    // dart's, for the same reason: an animal that was hit
                    // goes a long way; one that only heard a shot goes the
                    // gunfire rule's fifty metres.
                    let comes = senses.sees
                        && (species.temperament == Temperament::Dangerous
                            || larger_than_a_polar_bear(species.total_length()));
                    let here = transform.translation.xz();
                    if !comes {
                        behaviour.errand = Some(bolt(
                            here,
                            round.from.xz(),
                            &behaviour_params,
                            unit(hash3(behaviour.id, armoury.kills + armoury.rounds, 0xB1EE)),
                        ));
                    }
                    // A fresh wound, or a second one in an animal already
                    // bleeding: a new spatter and the clock restarted — but a
                    // mortal wound keeps its drain, so shooting it again does
                    // not buy it time.
                    if let Some(mut wound) = bleeding {
                        wound.left = params.bleed_seconds;
                        wound.splashed = false;
                        wound.last_drop = here;
                    } else {
                        commands.entity(entity).insert(crate::tracking::Bleeding {
                            left: params.bleed_seconds,
                            last_drop: here,
                            ..default()
                        });
                    }
                    let left = (health.current / (LETHAL_ROUND * power.max(0.01))).ceil();
                    let what = match minor {
                        Some(took) => format!(
                            "a minor wound ({:.0}%), {left:.0} body shots to drop it",
                            took / health.max.max(1.0) * 100.0
                        ),
                        None => format!("bleeding, {left:.0} more to drop it"),
                    };
                    let text = format!(
                        "HIT {} in the {} at {distance:.0} m — {what}{}",
                        species.name,
                        region.name(),
                        if comes {
                            ", and it saw you"
                        } else {
                            "; it runs"
                        },
                    );
                    info!("{text}");
                    armoury.last_result = Some((text, 0.0));
                } else {
                    let text = format!(
                        "KILLED {} at {distance:.0} m{}",
                        species.name,
                        if region == Region::Head {
                            " — head shot"
                        } else {
                            ""
                        },
                    );
                    info!("{text}");
                    armoury.last_result = Some((text, 0.0));
                    armoury.kills += 1;
                    // Unclaimed: it is the player's kill, and the first
                    // predator downwind of it will come and make it its own.
                    crate::creatures::fell(
                        &mut commands,
                        entity,
                        Body {
                            captured: false,
                            claimed: false,
                        },
                    );
                }
            }
            Weapon::Tranquiliser => {
                // Andrew, 2026-12-15: a dart counts "in the main body from
                // rump to base of skull" — and in the skull, which he chose
                // to count alike. In the tail or a leg it is the minor wound
                // and no part of a capture: no dart counted, no onset.
                let counts = !region.minor();
                let mut took = 0.0;
                if counts {
                    behaviour.darts += 1;
                    // The onset runs from the first dart and is not pushed
                    // back by later ones. `--shoot-test` found the version
                    // that restarted it: a hunter who kept firing kept the
                    // animal on its feet, seven darts in, which turns a 4 s
                    // onset into a penalty for shooting well. A dart into an
                    // animal whose onset has already run out (one dart, not
                    // enough) starts a fresh one.
                    if behaviour.dart_onset_left <= 0.0 {
                        behaviour.dart_onset_left = onset;
                    }
                } else {
                    // A needle in the foot, not a bullet: it never takes the
                    // last of an animal's life, so a tranquiliser cannot kill.
                    took = minor_wound(
                        &params,
                        health.max,
                        health.minor,
                        unit(hash3(behaviour.id, round.id, 0x3141)),
                    )
                    .min((health.current - 1.0).max(0.0));
                    health.minor += took;
                    health.current -= took;
                }
                let needed = darts_needed(species.total_length());
                // DESIGN.md: "anything not dangerous flees scores of metres";
                // a dangerous one "flees or attacks depending on whether it had
                // seen the hunter before the dart landed".
                let seen = senses.sees;
                if species.temperament == Temperament::Dangerous && seen {
                    behaviour.provoked_for = onset;
                } else {
                    let roll = unit(hash3(behaviour.id, round.id, 0xDA27));
                    behaviour.errand = Some(bolt(
                        transform.translation.xz(),
                        round.from.xz(),
                        &behaviour_params,
                        roll,
                    ));
                }
                let text = if counts {
                    format!(
                        "DART in {} at {distance:.0} m — {} of {needed}{}",
                        species.name,
                        behaviour.darts.min(needed),
                        if behaviour.darts >= needed {
                            ", watch where it drops"
                        } else if species.temperament == Temperament::Dangerous && seen {
                            ", and it saw you"
                        } else {
                            ""
                        },
                    )
                } else {
                    format!(
                        "DART in the {} of {} at {distance:.0} m — a minor wound ({:.0}%), it \
                         does not count: {} of {needed}{}",
                        region.name(),
                        species.name,
                        took / health.max.max(1.0) * 100.0,
                        behaviour.darts.min(needed),
                        if species.temperament == Temperament::Dangerous && seen {
                            ", and it saw you"
                        } else {
                            ""
                        },
                    )
                };
                info!("{text}");
                armoury.last_result = Some((text, 0.0));
            }
        }
    }
}

/// Whether a ray's stretch from `start` along `dir` for `length` passes
/// within `reach` of `centre`: the cheap test that spares working out the
/// shapes of every animal on the island for every round in the air.
fn passes_within(start: Vec3, dir: Vec3, length: f32, centre: Vec3, reach: f32) -> bool {
    let along = (centre - start).dot(dir).clamp(0.0, length);
    (start + dir * along).distance_squared(centre) <= reach * reach
}

/// The run an animal makes from something that hit it — a dart or a round —
/// away from where it came from, `roll` (0–1) of the way between
/// DESIGN.md's 60 and 120 m. Scored above the gunfire rule's push
/// ([`crate::creatures::behaviour::BOLT_SCORE`]), so the shot that hit it
/// cannot shorten the run to the fifty metres that hearing it would.
pub fn bolt(here: Vec2, from: Vec2, params: &BehaviourParams, roll: f32) -> Errand {
    let away = (here - from).normalize_or(Vec2::X);
    let run = params.dart_flee_min + roll * (params.dart_flee_max - params.dart_flee_min);
    Errand {
        to: here + away * run,
        act: Act::Flee,
        score: crate::creatures::behaviour::BOLT_SCORE,
        left: 20.0,
    }
}

/// Darts taking effect. When the onset runs out on an animal with enough of
/// them in it, it goes down — and stays down for the session.
fn take_effect(
    mut commands: Commands,
    time: Res<Time>,
    mut armoury: ResMut<Armoury>,
    mut animals: Query<(Entity, &mut Behaviour, &Species)>,
) {
    let dt = time.delta_secs();
    for (entity, mut behaviour, species) in &mut animals {
        if behaviour.dart_onset_left <= 0.0 {
            continue;
        }
        behaviour.dart_onset_left -= dt;
        if behaviour.dart_onset_left > 0.0 {
            continue;
        }
        behaviour.dart_onset_left = 0.0;
        if behaviour.darts >= darts_needed(species.total_length()) {
            armoury.captures += 1;
            let text = format!(
                "CAPTURED {} {}",
                crate::util::a_or_an(&species.name),
                species.name
            );
            info!("{text}");
            armoury.last_result = Some((text, 0.0));
            // Asleep, not dead: nothing will come to eat it.
            crate::creatures::fell(
                &mut commands,
                entity,
                Body {
                    captured: true,
                    claimed: true,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ray through the middle of a cylinder hits it where it goes in; one
    /// that passes a radius and more to the side misses; and the ends are
    /// flat — a ray a hand's breadth past an end misses, where a capsule's
    /// round cap would have caught it.
    #[test]
    fn a_ray_hits_what_it_passes_through_and_nothing_beside_it() {
        let a = Vec3::new(-5.0, 2.0, 50.0);
        let b = Vec3::new(5.0, 2.0, 50.0);
        let hit = ray_hits_cylinder(Vec3::new(0.0, 2.0, 0.0), Vec3::Z, 400.0, a, b, 1.0);
        let distance = hit.expect("straight through the middle");
        assert!(
            (distance - 49.0).abs() < 1e-3,
            "should enter a one-metre body at 49 m, hit at {distance}",
        );

        assert_eq!(
            ray_hits_cylinder(Vec3::new(0.0, 4.0, 0.0), Vec3::Z, 400.0, a, b, 1.0),
            None,
            "two metres above a one-metre body",
        );
        assert_eq!(
            ray_hits_cylinder(Vec3::new(0.0, 2.0, 0.0), Vec3::Z, 30.0, a, b, 1.0),
            None,
            "out of range",
        );
        assert_eq!(
            ray_hits_cylinder(Vec3::new(0.0, 2.0, 0.0), -Vec3::Z, 400.0, a, b, 1.0),
            None,
            "behind the muzzle",
        );
        assert_eq!(
            ray_hits_cylinder(Vec3::new(5.3, 2.0, 0.0), Vec3::Z, 400.0, a, b, 1.0),
            None,
            "thirty centimetres past its flat end",
        );
        // Along its axis, in through the end face.
        let end_on = ray_hits_cylinder(Vec3::new(-20.0, 2.3, 50.0), Vec3::X, 400.0, a, b, 1.0);
        assert!(
            end_on.is_some_and(|it| (it - 15.0).abs() < 1e-3),
            "{end_on:?}"
        );
        // Slanting in, through the side at the point the geometry says.
        let slant = Vec3::new(1.0, 0.0, 1.0).normalize();
        let entered = ray_hits_cylinder(Vec3::new(-49.0, 2.0, 0.0), slant, 400.0, a, b, 1.0)
            .expect("slanting through");
        let at = Vec3::new(-49.0, 2.0, 0.0) + slant * entered;
        assert!((at.z - 49.0).abs() < 1e-3 && at.x.abs() <= 5.0, "{at}");
        // From inside, at once.
        assert_eq!(
            ray_hits_cylinder(Vec3::new(1.0, 2.0, 50.0), Vec3::Z, 400.0, a, b, 1.0),
            Some(0.0)
        );
    }

    /// DESIGN.md's dart table: one below polar-bear size, two above, never
    /// more. Every animal on the island today is a two-darter.
    #[test]
    fn darts_needed_follows_the_polar_bear_line() {
        assert_eq!(darts_needed(2.0), 1);
        assert_eq!(darts_needed(9.6), 2);
        assert_eq!(darts_needed(25.0), 2, "capped at two, whatever the size");
        for species in [
            Species::allosaurus(),
            Species::stegosaurus(),
            Species::tyrannosaurus(),
            Species::triceratops(),
        ] {
            assert_eq!(darts_needed(species.total_length()), 2, "{}", species.name);
        }
    }

    /// The hunt type *is* the weapon. A trophy hunt with a rifle in it would
    /// be the mode DESIGN.md explicitly rejects — whichever rifle was chosen,
    /// and the bow too: it is lethal, and survival only (Andrew, 2026-12-14).
    #[test]
    fn a_trophy_hunt_carries_no_lethal_weapon() {
        assert_eq!(Rifle::ALL.len(), 9);
        for &rifle in Rifle::ALL {
            for any_animal in [false, true] {
                // A recovery is a capture, so it carries what a trophy hunt
                // does (Andrew, 2026-12-16: "tranquiliser only").
                for kind in [HuntType::Trophy, HuntType::Recovery] {
                    let trophy = Hunt {
                        kind,
                        rifle,
                        any_animal,
                        darts: false,
                    };
                    assert_eq!(trophy.weapon(), Weapon::Tranquiliser, "{kind:?} {rifle:?}");
                }
            }
        }
        let semi = Hunt {
            kind: HuntType::Survival,
            rifle: Rifle::SemiAuto,
            ..default()
        };
        let double = Hunt {
            kind: HuntType::Survival,
            rifle: Rifle::Double,
            ..default()
        };
        let bow = Hunt {
            kind: HuntType::Survival,
            rifle: Rifle::Bow,
            ..default()
        };
        assert_eq!(semi.weapon(), Weapon::SemiAuto);
        assert_eq!(double.weapon(), Weapon::DoubleRifle);
        assert_eq!(bow.weapon(), Weapon::Bow);
        assert!(Weapon::Bow.is_lethal());
        assert_eq!(Rifle::Bow.name(), Weapon::Bow.name());
        // Loud is the guns and only the guns: the bows and the dart are not.
        for weapon in Weapon::ALL {
            let silent = matches!(
                weapon,
                Weapon::Bow | Weapon::Crossbow | Weapon::Tranquiliser
            );
            assert_eq!(weapon.is_loud(), !silent, "{weapon:?}");
            assert_eq!(
                weapon.is_lethal(),
                weapon != Weapon::Tranquiliser,
                "{weapon:?}"
            );
        }
        // Every survival choice is its own lethal weapon, named alike.
        for &rifle in Rifle::ALL {
            let hunt = Hunt {
                kind: HuntType::Survival,
                rifle,
                ..default()
            };
            assert_eq!(hunt.weapon(), rifle.weapon());
            assert!(hunt.weapon().is_lethal());
            assert_eq!(rifle.name(), hunt.weapon().name());
        }
    }

    /// `--rifle` takes a short name for every survival weapon.
    #[test]
    fn every_rifle_has_a_launch_flag() {
        for (name, rifle) in [
            ("semi", Rifle::SemiAuto),
            ("double", Rifle::Double),
            ("bow", Rifle::Bow),
            ("lever", Rifle::Lever),
            ("heavy", Rifle::HeavySemi),
            ("nitro", Rifle::Nitro),
            ("crossbow", Rifle::Crossbow),
            ("shotgun", Rifle::Shotgun),
            ("mp5", Rifle::Mp5),
        ] {
            assert_eq!(Rifle::parse(name), Some(rifle), "{name}");
        }
        assert_eq!(Rifle::parse("bazooka"), None);
    }

    /// Andrew's numbers for the trophy-unlocked guns, 2026-12-14: the
    /// lever-action holds four, the heavy semi-auto five, both at twice a
    /// round; the .600 Nitro two at six times a round, slow to reload and
    /// heard furthest of anything; the crossbow 1.2 of a round to 80 m in
    /// silence, two seconds to span.
    #[test]
    fn the_unlocked_guns_have_andrews_numbers() {
        let params = WeaponParams::default();
        let lever = params.gun(Weapon::LeverAction);
        assert_eq!((lever.magazine, lever.power), (4, 2.0));
        assert!(lever.interval < params.gun(Weapon::DoubleRifle).interval * 2.0);
        let heavy = params.gun(Weapon::HeavySemiAuto);
        assert_eq!((heavy.magazine, heavy.power), (5, 2.0));
        let rifle = params.gun(Weapon::SemiAuto);
        assert!(heavy.report > rifle.report, "louder than the rifles");
        let nitro = params.gun(Weapon::Nitro);
        assert_eq!((nitro.magazine, nitro.power), (2, 6.0));
        assert!(nitro.reload_seconds > params.gun(Weapon::DoubleRifle).reload_seconds);
        for weapon in Weapon::ALL {
            if weapon != Weapon::Nitro {
                assert!(
                    nitro.report > params.gun(weapon).report,
                    "the Nitro is louder than the {weapon:?}"
                );
            }
        }
        let crossbow = params.gun(Weapon::Crossbow);
        assert_eq!((crossbow.magazine, crossbow.power), (1, 1.2));
        assert_eq!((crossbow.range, crossbow.reload_seconds), (80.0, 2.0));
        assert_eq!(crossbow.report, 0.0);
        // Its bolt drops: true at its sight, well over a metre low at 80 m.
        let (at_zero, _) = height_at(crossbow, params.gravity, crossbow.zero);
        assert!(at_zero.abs() < 0.03);
        let (at_80, _) = height_at(crossbow, params.gravity, 80.0);
        assert!(at_80 < -1.5, "a bolt only {at_80:.2} m low at 80 m");
        // The shotgun: a charge of weak pellets, a short range, loud.
        let shotgun = params.gun(Weapon::Shotgun);
        assert!(shotgun.pellets >= 6 && shotgun.spread > 0.0);
        assert!(shotgun.power < rifle.power * 0.5, "each pellet is weak");
        assert!(shotgun.range <= 50.0);
        assert!(shotgun.report >= rifle.report);
        for weapon in Weapon::ALL {
            if weapon != Weapon::Shotgun {
                assert_eq!(params.gun(weapon).pellets, 1, "{weapon:?}");
            }
        }
    }

    /// A pellet loses power with distance, to its range; nothing else does.
    #[test]
    fn a_pellet_falls_off_and_a_rifle_round_does_not() {
        let params = WeaponParams::default();
        let shotgun = params.gun(Weapon::Shotgun);
        let at = |gun: Gun, distance| power_at(gun.power, gun.falloff, gun.range, distance);
        assert_eq!(at(shotgun, 0.0), shotgun.power);
        assert!(at(shotgun, 20.0) < at(shotgun, 5.0));
        assert!(
            (at(shotgun, shotgun.range) - shotgun.power * (1.0 - params.shotgun_falloff)).abs()
                < 1e-5
        );
        let rifle = params.gun(Weapon::SemiAuto);
        assert_eq!(at(rifle, 390.0), rifle.power);
    }

    /// A charge fills its cone and no more: every pellet within the
    /// half-angle of the aim, spread across it rather than stacked, the same
    /// charge for the same seed and a different one for the next.
    #[test]
    fn a_shotgun_charge_fills_a_cone() {
        let params = WeaponParams::default();
        let gun = params.gun(Weapon::Shotgun);
        let aim = Vec3::new(0.3, -0.1, -1.0).normalize();
        let charge = pellet_dirs(aim, gun.pellets, gun.spread, 7);
        assert_eq!(charge.len(), gun.pellets as usize);
        let off: Vec<f32> = charge.iter().map(|dir| dir.angle_between(aim)).collect();
        assert!(off.iter().all(|it| *it <= gun.spread + 1e-4), "{off:?}");
        assert!(
            off.iter().copied().fold(0.0, f32::max) > gun.spread * 0.5,
            "spread out: {off:?}"
        );
        let mut seen = charge.clone();
        seen.dedup_by(|a, b| a.distance(*b) < 1e-5);
        assert_eq!(seen.len(), charge.len(), "no two pellets together");
        assert_eq!(pellet_dirs(aim, gun.pellets, gun.spread, 7), charge);
        assert_ne!(pellet_dirs(aim, gun.pellets, gun.spread, 8), charge);
        assert_eq!(pellet_dirs(aim, 1, gun.spread, 7), vec![aim]);
    }

    /// The gunfire rule hears a gun as far as its report carries: a
    /// herbivore 600 m off ignores a rifle and runs from the .600 Nitro.
    #[test]
    fn the_nitro_is_heard_where_a_rifle_is_not() {
        let params = WeaponParams::default();
        let behaviour_params = BehaviourParams::default();
        let reaches = |weapon: Weapon| behaviour_params.gunfire_radius * params.gun(weapon).report;
        assert!(reaches(Weapon::SemiAuto) < 600.0 && reaches(Weapon::Nitro) > 600.0);
        assert!(reaches(Weapon::HeavySemiAuto) > reaches(Weapon::SemiAuto));

        // Three seconds is long enough for any report to reach 600 m.
        let runs =
            |loudness: f32| fled_after(Vec3::new(600.0, 0.0, 0.0), loudness, &[1.0, 1.0, 1.0]).1;
        assert!(
            !runs(params.gun(Weapon::SemiAuto).report),
            "a rifle at 600 m"
        );
        assert!(runs(params.gun(Weapon::Nitro).report), "the Nitro at 600 m");
    }

    /// Andrew, 2026-12-16: an animal answers a shot when its report reaches
    /// it, at the speed of sound — 200 m off, that is 0.58 s after the shot,
    /// and not a frame before. Long after a round at 760 m/s has landed.
    #[test]
    fn an_animal_answers_a_shot_when_the_report_reaches_it() {
        let speed = crate::audio::AudioParams::default().speed_of_sound;
        let at = Vec3::new(0.0, 0.0, 200.0);
        let arrives = 200.0 / speed;
        let round = 200.0 / WeaponParams::default().rifle_speed;
        assert!(round < arrives * 0.5, "the round lands first");
        let steps = [0.1, 0.2, arrives - 0.31, 0.02, 0.1];
        let (when, fled) = fled_after(at, 1.0, &steps);
        assert!(fled, "it heard the shot");
        let heard_at: f32 = steps[..=when.unwrap()].iter().sum();
        assert!(
            heard_at >= arrives && heard_at - arrives < 0.11,
            "heard at {heard_at:.2} s, the report arriving at {arrives:.2}"
        );
    }

    /// A Triceratops at `at`, a gun of `loudness` going off at the origin, and
    /// time passing in `steps` (seconds a frame): the frame it ran from the
    /// shot, if it did.
    fn fled_after(at: Vec3, loudness: f32, steps: &[f32]) -> (Option<usize>, bool) {
        let mut app = App::new();
        app.init_resource::<BehaviourParams>()
            .init_resource::<crate::audio::AudioParams>()
            .init_resource::<Time>()
            .add_message::<Gunshot>()
            .add_systems(Update, crate::creatures::behaviour::hear_gunfire);
        let animal = app
            .world_mut()
            .spawn((
                Transform::from_translation(at),
                Behaviour::roll(&BehaviourParams::default(), at.xz(), 3),
                Species::triceratops(),
            ))
            .id();
        app.world_mut().write_message(Gunshot {
            at: Vec3::ZERO,
            loudness,
        });
        for (frame, step) in steps.iter().enumerate() {
            app.world_mut()
                .resource_mut::<Time>()
                .advance_by(std::time::Duration::from_secs_f32(*step));
            app.update();
            let fled = app
                .world()
                .get::<Behaviour>(animal)
                .and_then(|it| it.errand)
                .is_some_and(|it| it.act == Act::Flee);
            if fled {
                return (Some(frame), true);
            }
        }
        (None, false)
    }

    /// Andrew, 2026-12-14: unlimited arrows, 0.3 s apart. One click is one
    /// arrow, the next is ready 0.3 s later and not before, and a minute of
    /// shooting as fast as the bow allows never runs dry.
    #[test]
    fn the_bow_looses_an_arrow_every_three_tenths_and_never_runs_out() {
        let params = WeaponParams::default();
        let gun = params.gun(Weapon::Bow);
        assert_eq!(gun.range, 50.0);
        assert!((gun.reload_seconds - 0.3).abs() < 1e-6);
        let mut armoury = Armoury::default();
        armoury.tick(Weapon::Bow, gun, 0.0);
        let dt = 0.01;
        let mut loosed = Vec::new();
        let mut t = 0.0f32;
        while t < 60.0 {
            if armoury.fire(gun) {
                loosed.push(t);
            }
            armoury.tick(Weapon::Bow, gun, dt);
            t += dt;
        }
        let gaps: Vec<f32> = loosed.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(
            gaps.iter().all(|gap| (gap - 0.3).abs() < 0.015),
            "gaps {:?}",
            &gaps[..5]
        );
        assert!(loosed.len() >= 190, "{} arrows in a minute", loosed.len());
    }

    /// A 50 m shot needs holdover: true at the 20 m sight, and well over a
    /// metre low at 50 — the arc the arrows are drawn along is the one the
    /// hunter has to aim over.
    #[test]
    fn an_arrow_drops_a_long_way_by_fifty_metres() {
        let params = WeaponParams::default();
        let bow = params.gun(Weapon::Bow);
        let g = params.gravity;
        let (at_zero, _) = height_at(bow, g, bow.zero);
        assert!(at_zero.abs() < 0.03, "{at_zero:.3} m off at its zero");
        let (at_30, _) = height_at(bow, g, 30.0);
        assert!((-0.6..-0.2).contains(&at_30), "{at_30:.2} m at 30 m");
        let (at_50, flight) = height_at(bow, g, bow.range);
        assert!(at_50 < -1.2, "only {at_50:.2} m low at 50 m");
        assert!(flight > 0.6, "{flight:.2} s to 50 m");
        let held = holdover(bow, g, bow.range);
        assert!(held > 1.2, "hold {held:.2} m high at 50 m");
        assert!((at_50 + held).abs() < 0.05);
    }

    /// Each arrow is weak — my rule, recorded in DESIGN.md — so a
    /// mid-sized animal takes three or four body hits, and anything big
    /// takes many more. The head is the head: one arrow.
    #[test]
    fn an_arrow_is_weak_but_the_head_is_still_the_head() {
        let params = WeaponParams::default();
        let bow = params.gun(Weapon::Bow);
        let arrows = |species: &Species| (species.max_health() / (LETHAL_ROUND * bow.power)).ceil();
        let mid = Species::pachycephalosaurus();
        assert_eq!(mid.hits_to_down(), 2.0, "a mid-sized animal");
        assert!(
            (3.0..=4.0).contains(&arrows(&mid)),
            "{} arrows",
            arrows(&mid)
        );
        assert!(arrows(&Species::stegosaurus()) > arrows(&mid));
        assert!(
            arrows(&Species::velociraptor()) >= 2.0,
            "even a raptor is not one arrow"
        );
        // Weaker a hit than the semi-auto's round, which is the point.
        assert!(bow.power < params.gun(Weapon::SemiAuto).power);
    }

    /// The flight, run for real: `fire_rounds` and `fly_rounds` in a bare app
    /// with an animal hung in the air a long way above the island, so only
    /// the animal and the range can stop an arrow.
    mod range {
        use super::*;
        use std::time::Duration;

        pub fn app() -> App {
            let field = Heightfield::generate(&crate::world::heightfield::TerrainParams::default());
            let mut app = App::new();
            app.insert_resource(field)
                .init_resource::<Time>()
                .insert_resource(Hunt {
                    kind: HuntType::Survival,
                    rifle: Rifle::Bow,
                    any_animal: false,
                    darts: false,
                })
                .init_resource::<WeaponParams>()
                .init_resource::<BehaviourParams>()
                .init_resource::<Armoury>()
                .init_resource::<InFlight>()
                .init_resource::<crate::progression::Unlocked>()
                .init_resource::<crate::world::compound::Compounds>()
                .add_message::<Fire>()
                .add_message::<Gunshot>()
                .add_message::<Loosed>()
                .add_message::<ArrowLanded>()
                .add_message::<crate::impact::Missed>()
                .add_message::<crate::impact::Struck>()
                .init_resource::<Tally>()
                .add_systems(Update, (fire_rounds, fly_rounds, tally).chain());
            app
        }

        /// Everything the flight told anyone, added up over the run.
        #[derive(Resource, Default)]
        pub struct Tally {
            pub gunshots: usize,
            pub loosed: usize,
            pub struck: usize,
            pub spent: usize,
            pub in_animals: usize,
        }

        fn tally(
            mut tally: ResMut<Tally>,
            mut gunshots: MessageReader<Gunshot>,
            mut loosed: MessageReader<Loosed>,
            mut struck: MessageReader<crate::impact::Struck>,
            mut landed: MessageReader<ArrowLanded>,
        ) {
            tally.gunshots += gunshots.read().count();
            tally.loosed += loosed.read().count();
            tally.struck += struck.read().count();
            for landing in landed.read() {
                match landing.into {
                    Landing::Spent(_) => tally.spent += 1,
                    Landing::Animal(_) => tally.in_animals += 1,
                    _ => {}
                }
            }
        }

        pub fn tallied(app: &App) -> &Tally {
            app.world().resource::<Tally>()
        }

        /// Up where nothing grows: no ground for an arrow to find.
        pub fn sky(app: &App) -> Vec3 {
            app.world().resource::<Heightfield>().find_drop_zone() + Vec3::Y * 800.0
        }

        pub fn step(app: &mut App, seconds: f32) {
            let frames = (seconds * 60.0).round() as u32;
            for _ in 0..frames {
                app.world_mut()
                    .resource_mut::<Time>()
                    .advance_by(Duration::from_secs_f64(1.0 / 60.0));
                app.update();
            }
        }

        /// A Pachycephalosaurus side-on at `offset` from `from`, facing +Z.
        pub fn animal(app: &mut App, at: Vec3) -> Entity {
            let species = Species::pachycephalosaurus();
            let behaviour = Behaviour::roll(&BehaviourParams::default(), at.xz(), 7);
            app.world_mut()
                .spawn((
                    Transform::from_translation(at),
                    Creature {
                        phase: 0.0,
                        gait: 0.0,
                        heading: 0.0,
                        pitch: 0.0,
                    },
                    Health::full(&species),
                    behaviour,
                    Senses::default(),
                    species,
                ))
                .id()
        }

        /// The middle of `region` of the Pachycephalosaurus [`animal`] put
        /// at `at`: where a hunter aims to put a round there.
        pub fn on(region: Region, at: Vec3) -> Vec3 {
            aim_point(region, at, 0.0, 0.0, &Species::pachycephalosaurus())
        }

        /// Loose one arrow from `from` at `point`, held over for the drop.
        pub fn loose(app: &mut App, from: Vec3, point: Vec3) {
            let params = app.world().resource::<WeaponParams>().clone();
            let gun = params.gun(Weapon::Bow);
            let held = point + Vec3::Y * holdover(gun, params.gravity, point.distance(from));
            app.world_mut().write_message(Fire {
                from,
                dir: (held - from).normalize(),
            });
        }

        /// Fire the hunt's own weapon from `from` at `point`, held over for
        /// that gun's drop.
        pub fn shoot(app: &mut App, from: Vec3, point: Vec3) {
            let params = app.world().resource::<WeaponParams>().clone();
            let gun = params.gun(app.world().resource::<Hunt>().weapon());
            let held = point + Vec3::Y * holdover(gun, params.gravity, point.distance(from));
            app.world_mut().write_message(Fire {
                from,
                dir: (held - from).normalize(),
            });
        }

        pub fn arm(app: &mut App, rifle: Rifle) {
            app.world_mut().resource_mut::<Hunt>().rifle = rifle;
        }
    }

    /// The crossbow is as silent as the bow: a bolt loosed and a hit made,
    /// the hunter's own [`Loosed`], and not one [`Gunshot`]. Its bolt is
    /// drawn as the bow's arrows are, and says it is a bolt when it lands.
    #[test]
    fn the_crossbow_is_silent_and_its_bolt_lands_visibly() {
        let mut app = range::app();
        range::arm(&mut app, Rifle::Crossbow);
        let from = range::sky(&app);
        let target = from + Vec3::X * 40.0;
        let animal = range::animal(&mut app, target);
        range::shoot(&mut app, from, range::on(Region::Body, target));
        range::step(&mut app, 0.8);
        let tally = range::tallied(&app);
        assert_eq!(tally.gunshots, 0, "the crossbow went off loud");
        assert_eq!(tally.loosed, 1);
        assert_eq!(tally.struck, 1, "the bolt hit");
        assert_eq!(tally.in_animals, 1, "and is left in it");
        let health = app.world().get::<Health>(animal).expect("alive");
        let took = health.max - health.current;
        assert!(
            (took - LETHAL_ROUND * 1.2).abs() < 1.0,
            "a bolt took {took}, wanted 1.2 rounds"
        );
    }

    /// One pull of the shotgun's trigger sends its whole charge, heard once:
    /// nine pellets in the air, one report at the shotgun's loudness. Close
    /// in, the charge drops a mid-sized animal that one rifle round only
    /// wounds; at the edge of its range the same charge barely scratches it.
    #[test]
    fn the_shotgun_sends_a_charge_and_is_deadly_only_close() {
        let params = WeaponParams::default();
        let mut app = range::app();
        range::arm(&mut app, Rifle::Shotgun);
        let from = range::sky(&app);
        let near = from + Vec3::X * 8.0;
        let close = range::animal(&mut app, near);
        range::shoot(&mut app, from, range::on(Region::Body, near));
        // One frame: the charge is out and has not reached the animal.
        range::step(&mut app, 1.0 / 60.0);
        assert_eq!(
            app.world().resource::<InFlight>().0.len(),
            params.shotgun_pellets as usize
        );
        range::step(&mut app, 0.5);
        let tally = range::tallied(&app);
        assert_eq!(tally.gunshots, 1, "one report for the charge");
        assert!(
            tally.struck >= 6,
            "most of a charge hits at 8 m: {}",
            tally.struck
        );
        assert!(
            app.world().get::<Creature>(close).is_none(),
            "a charge at 8 m should drop a mid-sized animal"
        );

        let mut app = range::app();
        range::arm(&mut app, Rifle::Shotgun);
        let from = range::sky(&app);
        let far = from + Vec3::X * 36.0;
        let distant = range::animal(&mut app, far);
        range::shoot(&mut app, from, range::on(Region::Body, far));
        range::step(&mut app, 0.5);
        let health = app.world().get::<Health>(distant).expect("still standing");
        let took = health.max - health.current;
        assert!(
            took < LETHAL_ROUND,
            "at 36 m the charge took {took}, more than a rifle round"
        );
    }

    /// Andrew's absolute rule, for every lethal weapon there is: through the
    /// skull is dead, whatever the gun does in the body.
    #[test]
    fn a_head_shot_kills_outright_with_every_lethal_weapon() {
        for &rifle in Rifle::ALL {
            let mut app = range::app();
            range::arm(&mut app, rifle);
            let from = range::sky(&app);
            let at = from + Vec3::X * 10.0;
            let animal = range::animal(&mut app, at);
            range::shoot(&mut app, from, range::on(Region::Head, at));
            range::step(&mut app, 0.5);
            assert!(
                app.world().get::<Creature>(animal).is_none(),
                "{rifle:?}: a head shot left it standing"
            );
        }
    }

    /// The dart upgrades reach the dart in flight: at eight trophies a dart
    /// starts the faster-acting onset, before them the old one — and the
    /// longer-range dart rifle's dart still finds the animal.
    #[test]
    fn an_upgraded_dart_starts_its_shorter_onset() {
        let params = WeaponParams::default();
        for (trophies, onset) in [
            (0, params.dart_onset_seconds),
            (8, params.fast_dart_onset_seconds),
        ] {
            let mut app = range::app();
            app.world_mut().resource_mut::<Hunt>().kind = HuntType::Trophy;
            app.world_mut()
                .resource_mut::<crate::progression::Unlocked>()
                .trophies = trophies;
            let from = range::sky(&app);
            let at = from + Vec3::X * 20.0;
            let animal = range::animal(&mut app, at);
            range::shoot(&mut app, from, range::on(Region::Body, at));
            range::step(&mut app, 0.4);
            let behaviour = app.world().get::<Behaviour>(animal).expect("there");
            assert_eq!(behaviour.darts, 1, "{trophies} trophies: the dart missed");
            assert!(
                (behaviour.dart_onset_left - onset).abs() < 1e-4,
                "{trophies} trophies: onset {} wanted {onset}",
                behaviour.dart_onset_left
            );
        }
    }

    /// The bow is silent: arrows loosed, hits made, and not one [`Gunshot`]
    /// — the message the gunfire rule's 300 m alert and the rifle's report
    /// are both read off. The semi-auto, the same way, makes one a shot.
    #[test]
    fn the_bow_makes_no_gunshot() {
        let mut app = range::app();
        let from = range::sky(&app);
        let target = from + Vec3::X * 25.0;
        range::animal(&mut app, target);
        for _ in 0..3 {
            range::loose(&mut app, from, range::on(Region::Body, target));
            // 25 m is 0.39 s of flight.
            range::step(&mut app, 0.5);
        }
        let tally = range::tallied(&app);
        assert_eq!(tally.loosed, 3, "three arrows");
        assert_eq!(tally.struck, 3, "three hits");
        assert_eq!(tally.gunshots, 0, "the bow went off loud");

        let mut rifle = range::app();
        rifle.world_mut().resource_mut::<Hunt>().rifle = Rifle::SemiAuto;
        let from = range::sky(&rifle);
        range::loose(&mut rifle, from, from + Vec3::X * 25.0);
        range::step(&mut rifle, 0.1);
        assert_eq!(range::tallied(&rifle).gunshots, 1, "a rifle is heard");
        assert_eq!(range::tallied(&rifle).loosed, 0);
    }

    /// In range an arrow hits, and four in the body drop a mid-sized animal
    /// where three do not; one through the skull drops another outright.
    /// Past fifty metres the same, perfectly held shot is spent and does
    /// nothing at all.
    #[test]
    fn arrows_wound_in_range_and_are_spent_beyond_it() {
        let mut app = range::app();
        let from = range::sky(&app);
        // Side-on: facing +Z, broadside to a shot along +X.
        let at = from + Vec3::X * 30.0;
        let body = range::on(Region::Body, at);
        let target = range::animal(&mut app, at);
        let alive = |app: &App, entity: Entity| app.world().get::<Creature>(entity).is_some();
        for shot in 1..=4 {
            assert!(alive(&app, target), "down after {} arrows", shot - 1);
            range::loose(&mut app, from, body);
            range::step(&mut app, 0.6);
        }
        assert!(!alive(&app, target), "four body arrows should drop it");
        assert_eq!(range::tallied(&app).in_animals, 4);

        let mut app = range::app();
        let from = range::sky(&app);
        let at = from + Vec3::X * 30.0;
        let headed = range::animal(&mut app, at);
        range::loose(&mut app, from, range::on(Region::Head, at));
        range::step(&mut app, 0.7);
        assert!(!alive(&app, headed), "an arrow through the head kills");
        assert_eq!(range::tallied(&app).in_animals, 1, "with one arrow");

        // Seventy metres: held over exactly, it would hit — if it were not
        // spent at fifty.
        let mut app = range::app();
        let from = range::sky(&app);
        let far = from + Vec3::X * 70.0;
        let untouched = range::animal(&mut app, far);
        range::loose(&mut app, from, range::on(Region::Body, far));
        range::step(&mut app, 1.5);
        assert_eq!(range::tallied(&app).spent, 1, "the arrow was never spent");
        assert!(app.world().resource::<InFlight>().0.is_empty());
        let health = app.world().get::<Health>(untouched).expect("still there");
        assert_eq!(health.current, health.max, "a spent arrow did damage");
        assert_eq!(range::tallied(&app).struck, 0);
    }

    /// Judge a ray against an animal's real shapes, as `fly_rounds` does.
    fn judge(shapes: &[HitShape], from: Vec3, to: Vec3) -> Option<Region> {
        let dir = (to - from).normalize();
        let entries: Vec<(Region, Option<f32>)> = shapes
            .iter()
            .map(|it| {
                (
                    it.region,
                    ray_hits_cylinder(from, dir, 200.0, it.a, it.b, it.radius),
                )
            })
            .collect();
        Region::of(&entries).map(|(region, _)| region)
    }

    /// Where a round goes in decides what it costs, read off the real shapes:
    /// a round through the skull from the side is the head, one into the
    /// flank is the body, one up the tail from behind is the tail and one low
    /// through the legs is a leg. An Allosaurus, for its long legs: a
    /// Stegosaurus shows barely 0.4 m of leg below its belly.
    #[test]
    fn a_round_is_judged_by_where_it_went_in() {
        let species = Species::allosaurus();
        let at = Vec3::new(0.0, species.leg_length, 0.0);
        // Facing +Z, so its flank faces -X.
        let shapes = hit_shapes(at, 0.0, species.upright, &species, 1.15);
        let side = |point: Vec3| judge(&shapes, point - Vec3::X * 40.0, point);
        let on = |region| aim_point(region, at, 0.0, species.upright, &species);

        assert_eq!(side(on(Region::Head)), Some(Region::Head));
        assert_eq!(side(on(Region::Body)), Some(Region::Body));
        assert_eq!(side(on(Region::Leg)), Some(Region::Leg));
        let foot = crate::creatures::drawn_segments(&species, species.upright)
            .into_iter()
            .find(|it| it.part == crate::creatures::Part::Foot)
            .expect("feet");
        assert_eq!(
            side(at + (foot.from + foot.to) * 0.5),
            Some(Region::Leg),
            "the foot"
        );
        let tail = on(Region::Tail);
        assert_eq!(side(tail), Some(Region::Tail));
        assert_eq!(
            judge(&shapes, tail - Vec3::Z * 40.0, tail),
            Some(Region::Tail)
        );
        assert_eq!(side(at + Vec3::Y * 20.0), None, "over its back is a miss");
    }

    /// Andrew, 2026-12-15: **"hits need to be in the main body from rump to
    /// base of skull."** For every animal on both islands, the body runs
    /// from the rump — the hips the root sits at — forward to the shoulders
    /// and up the neck to the skull, where the drawn animal is, side-on:
    /// just in front of the rump is the body, just behind it the tail, the
    /// shoulder and the middle of the neck are the body, and the skull is
    /// the head. Half a body behind the rump, where the first capsules put
    /// the torso's back end, is no longer the body.
    #[test]
    fn the_body_runs_from_the_rump_to_the_base_of_the_skull() {
        let mut all = Species::island_pool();
        all.extend(Species::glacier_pool());
        for species in all {
            let name = species.name.clone();
            let pitch = species.upright;
            let at = Vec3::new(0.0, species.leg_length, 0.0);
            let shapes = hit_shapes(at, 0.0, pitch, &species, 1.15);
            let segments = crate::creatures::drawn_segments(&species, pitch);
            let part = |wanted: crate::creatures::Part| {
                segments
                    .iter()
                    .find(|it| it.part == wanted)
                    .copied()
                    .expect("every animal has one")
            };
            let torso = part(crate::creatures::Part::Torso);
            let neck = part(crate::creatures::Part::Neck);
            let head = part(crate::creatures::Part::Head);
            // The torso begins at the rump the root sits at, and the neck
            // ends where the skull begins.
            assert!(torso.from.length() < 1e-4, "{name}: rump {}", torso.from);
            assert!(neck.to.distance(head.from) < 1e-4, "{name}");
            let axis = (torso.to - torso.from).normalize();
            let side = |local: Vec3| {
                let point = at + local;
                judge(&shapes, point - Vec3::X * 60.0, point)
            };
            let length = torso.from.distance(torso.to);
            assert_eq!(
                side(torso.from + axis * length * 0.08),
                Some(Region::Body),
                "{name}: just in front of the rump"
            );
            assert_eq!(
                side(torso.from + axis * length * 0.95),
                Some(Region::Body),
                "{name}: the shoulder"
            );
            assert_eq!(
                side((neck.from + neck.to) * 0.5),
                Some(Region::Body),
                "{name}: the neck"
            );
            assert_eq!(
                side((head.from + head.to) * 0.5),
                Some(Region::Head),
                "{name}: the skull"
            );
            if species.tail_length > 1.0 {
                let tail = part(crate::creatures::Part::Tail(0));
                let behind = tail.from + (tail.to - tail.from) * 0.6;
                assert_eq!(
                    side(behind),
                    Some(Region::Tail),
                    "{name}: the base of the tail"
                );
            }
            if pitch.abs() < 0.3 {
                let old_back_end = torso.from - axis * length * 0.45;
                assert_ne!(
                    side(old_back_end),
                    Some(Region::Body),
                    "{name}: half a body behind the rump"
                );
            }
        }
    }

    /// Andrew, 2026-12-15: "tails and feet are minor wound of like 5-10
    /// percent but max out at 30 percent damage." Each is 5–10% of the
    /// animal's life whatever the roll, and once minor wounds have taken 30%
    /// between them another takes nothing.
    #[test]
    fn a_minor_wound_is_five_to_ten_percent_and_stops_at_thirty() {
        let params = WeaponParams::default();
        let max = 450.0;
        assert!((minor_wound(&params, max, 0.0, 0.0) - max * 0.05).abs() < 1e-3);
        assert!((minor_wound(&params, max, 0.0, 1.0) - max * 0.10).abs() < 1e-3);
        let mut taken = 0.0;
        for wound in 0..12 {
            let took = minor_wound(&params, max, taken, unit(hash3(wound, 3, 9)));
            assert!(took <= max * 0.10 + 1e-3, "wound {wound} took {took}");
            taken += took;
        }
        assert!(
            (taken - max * 0.30).abs() < 1e-3,
            "twelve minor wounds took {taken} of {max}"
        );
        assert_eq!(minor_wound(&params, max, taken, 1.0), 0.0);
    }

    /// The rule run for real: ten rifle rounds up the tail of a mid-sized
    /// animal take 30% of its life and no more, and leave it standing; a
    /// round in the body takes a whole round.
    #[test]
    fn rounds_in_the_tail_take_no_more_than_thirty_percent() {
        let mut app = range::app();
        range::arm(&mut app, Rifle::SemiAuto);
        let from = range::sky(&app);
        let at = from + Vec3::X * 25.0;
        let animal = range::animal(&mut app, at);
        let mut last = Species::pachycephalosaurus().max_health();
        for _ in 0..10 {
            range::shoot(&mut app, from, range::on(Region::Tail, at));
            range::step(&mut app, 0.3);
            let health = app.world().get::<Health>(animal).expect("there");
            let took = last - health.current;
            assert!(
                took <= health.max * 0.10 + 1e-3,
                "one tail round took {took}"
            );
            last = health.current;
        }
        let health = *app.world().get::<Health>(animal).expect("there");
        assert!(app.world().get::<Creature>(animal).is_some(), "still up");
        assert!(
            (health.max - health.current - health.max * 0.30).abs() < 1e-2,
            "ten tail rounds took {} of {}",
            health.max - health.current,
            health.max
        );
        range::shoot(&mut app, from, range::on(Region::Body, at));
        range::step(&mut app, 0.3);
        let after = app
            .world()
            .get::<Health>(animal)
            .map_or(0.0, |it| it.current);
        assert!((health.current - after - LETHAL_ROUND).abs() < 1.0);
    }

    /// Andrew, 2026-12-15: a dart counts in the body, and in the head; in the
    /// tail or a leg it is a minor wound that does not count — no dart in
    /// the tally and no onset started — and it cannot kill.
    #[test]
    fn a_dart_counts_in_the_body_and_the_head_but_not_the_tail_or_a_leg() {
        let params = WeaponParams::default();
        for (region, counts) in [
            (Region::Body, true),
            (Region::Head, true),
            (Region::Tail, false),
            (Region::Leg, false),
        ] {
            let mut app = range::app();
            app.world_mut().resource_mut::<Hunt>().kind = HuntType::Trophy;
            let from = range::sky(&app);
            let at = from + Vec3::X * 15.0;
            let animal = range::animal(&mut app, at);
            app.world_mut()
                .get_mut::<Health>(animal)
                .expect("there")
                .current = 1.0;
            range::shoot(&mut app, from, range::on(region, at));
            range::step(&mut app, 0.3);
            let behaviour = app.world().get::<Behaviour>(animal).expect("standing");
            assert_eq!(behaviour.darts, u32::from(counts), "{region:?}");
            assert_eq!(behaviour.dart_onset_left > 0.0, counts, "{region:?}");
            let health = app.world().get::<Health>(animal).expect("there");
            assert!(health.alive(), "{region:?}: a dart killed it");
            let text = &app
                .world()
                .resource::<Armoury>()
                .last_result
                .as_ref()
                .expect("a result")
                .0;
            assert_eq!(text.contains("does not count"), !counts, "{text}");
        }
        assert!(params.minor_wound_cap > 0.0);
    }

    /// Fly a round from a level aim the way `fly_rounds` does, at 60 fps, and
    /// report how far above or below the line of sight it is at `distance`.
    fn height_at(gun: Gun, gravity: f32, distance: f32) -> (f32, f32) {
        let mut at = Vec3::ZERO;
        let mut velocity = launch(Vec3::X, gun.speed, gun.zero, gravity);
        let dt = 1.0 / 60.0;
        let mut t = 0.0;
        while at.x < distance {
            let next = at + velocity * dt + Vec3::NEG_Y * gravity * 0.5 * dt * dt;
            velocity += Vec3::NEG_Y * gravity * dt;
            if next.x >= distance {
                let f = (distance - at.x) / (next.x - at.x);
                return (at.y + (next.y - at.y) * f, t + dt * f);
            }
            at = next;
            t += dt;
        }
        (at.y, t)
    }

    /// DESIGN.md: "projectile ballistics with drop and travel time". The sight
    /// is true at its zero; a rifle shot at 400 m is half a second out and
    /// about a metre low; a dart at its 120 m limit is metres low — so the
    /// dart is a close weapon by physics, not only by a range number.
    #[test]
    fn rounds_fall_and_take_time_and_the_sight_is_true_at_its_zero() {
        let params = WeaponParams::default();
        let rifle = params.gun(Weapon::SemiAuto);
        let dart = params.gun(Weapon::Tranquiliser);
        let g = params.gravity;

        let (at_zero, _) = height_at(rifle, g, rifle.zero);
        assert!(
            at_zero.abs() < 0.02,
            "rifle {at_zero:.3} m off at its own zero"
        );
        let (at_40, _) = height_at(rifle, g, 40.0);
        assert!(
            at_40.abs() < 0.1,
            "a 40 m rifle shot should land where it is aimed"
        );
        let (at_400, flight) = height_at(rifle, g, 400.0);
        assert!(
            (-1.6..-0.6).contains(&at_400),
            "a 400 m rifle shot is {at_400:.2} m off, wanted about a metre low"
        );
        assert!((0.45..0.65).contains(&flight), "{flight:.2} s to 400 m");

        let (dart_zero, _) = height_at(dart, g, dart.zero);
        assert!(
            dart_zero.abs() < 0.05,
            "dart {dart_zero:.3} m off at its own zero"
        );
        let (dart_far, dart_flight) = height_at(dart, g, dart.range);
        assert!(
            dart_far < -3.0,
            "a dart at {} m is only {dart_far:.1} m low",
            dart.range
        );
        assert!(
            dart_flight > 0.9,
            "a dart takes {dart_flight:.2} s to {} m",
            dart.range
        );
        // Andrew, 2026-12-11: a faster dart, usable out to about 70 m. At
        // 60 m it is under a metre low and well under a second out — a shot a
        // hunter can make by holding on the back.
        let (dart_60, dart_60_flight) = height_at(dart, g, 60.0);
        assert!(
            (-0.8..-0.3).contains(&dart_60),
            "a 60 m dart is {dart_60:.2} m off"
        );
        assert!(dart_60_flight < 0.6, "{dart_60_flight:.2} s to 60 m");

        // And the holdover a hunter — or a self-test — would use agrees with
        // the flight, within a few centimetres.
        for (gun, distance) in [(rifle, 300.0), (dart, 70.0)] {
            let (flown, _) = height_at(gun, g, distance);
            let held = holdover(gun, g, distance);
            assert!(
                (flown + held).abs() < 0.05,
                "at {distance} m it flies {flown:.2} m off and the holdover says {held:.2}"
            );
        }
    }

    /// A round stops at the water, not the seabed under it — so a miss over
    /// the sea or a lake splashes where it was seen to land, rather than
    /// vanishing and kicking up dust from the bottom.
    #[test]
    fn a_round_stops_at_the_water_surface() {
        let field = Heightfield::generate(&crate::world::heightfield::TerrainParams::default());
        let corner = crate::world::heightfield::WORLD_MIN + 30.0;
        assert!(
            field.height_at(corner, corner) < SEA_LEVEL - 2.0,
            "the corner should be open sea"
        );
        let from = Vec3::new(corner, SEA_LEVEL + 10.0, corner);
        let stopped = terrain_stops(&field, from, Vec3::NEG_Y, 100.0);
        assert!(
            (stopped - 10.0).abs() <= 0.5,
            "straight down from 10 m, stopped after {stopped} m"
        );
    }

    /// `Tab` visits all five hunts and comes back: survival, a named trophy
    /// hunt, an open one, a cull, a recovery. "Any animal" is a trophy hunt —
    /// it carries the dart — and never leaks into a survival hunt; a cull
    /// carries the survival weapon, or the dart if that was the choice; a
    /// recovery carries the dart whatever was chosen.
    #[test]
    fn tab_visits_every_hunt_and_any_animal_is_a_trophy_hunt() {
        let mut hunt = Hunt::default();
        let mut seen = Vec::new();
        for _ in 0..5 {
            seen.push((hunt.kind, hunt.open()));
            hunt.cycle();
        }
        assert_eq!(
            seen,
            [
                (HuntType::Survival, false),
                (HuntType::Trophy, false),
                (HuntType::Trophy, true),
                (HuntType::Cull, false),
                (HuntType::Recovery, false),
            ]
        );
        assert_eq!((hunt.kind, hunt.open()), (HuntType::Survival, false));
        let recovery = Hunt {
            kind: HuntType::Recovery,
            rifle: Rifle::Nitro,
            any_animal: true,
            ..default()
        };
        assert_eq!(recovery.weapon(), Weapon::Tranquiliser);
        assert!(!recovery.open(), "a recovery is for a named species");
        let stray = Hunt {
            kind: HuntType::Survival,
            any_animal: true,
            ..default()
        };
        assert!(
            !stray.open(),
            "a survival hunt is never an open trophy hunt"
        );
        let cull = Hunt {
            kind: HuntType::Cull,
            rifle: Rifle::Nitro,
            ..default()
        };
        assert_eq!(cull.weapon(), Weapon::Nitro);
        let darts = Hunt {
            darts: true,
            ..cull
        };
        assert_eq!(darts.weapon(), Weapon::Tranquiliser);
        let survival = Hunt {
            kind: HuntType::Survival,
            darts: true,
            ..cull
        };
        assert_eq!(survival.weapon(), Weapon::Nitro, "darts are a cull's only");
    }

    /// Andrew, 2026-12-15: an MP5, "50 rounds", "5 round burst". One pull is
    /// one report and five rounds out over the burst, climbing; ten pulls
    /// empty the magazine.
    #[test]
    fn the_mp5_fires_a_burst_of_five_from_fifty() {
        let mut app = range::app();
        range::arm(&mut app, Rifle::Mp5);
        let from = range::sky(&app);
        app.world_mut().write_message(Fire { from, dir: Vec3::X });
        range::step(&mut app, 1.0 / 60.0);
        assert_eq!(app.world().resource::<InFlight>().0.len(), 1, "one at once");
        range::step(&mut app, 0.4);
        let tally = range::tallied(&app);
        assert_eq!(tally.gunshots, 1, "one report a burst");
        let armoury = app.world().resource::<Armoury>();
        assert_eq!(armoury.rounds, 45, "five from the fifty");
        assert!(armoury.burst.is_none(), "the burst is done");
        let params = WeaponParams::default();
        let gun = params.gun(Weapon::Mp5);
        assert_eq!((gun.magazine, gun.burst), (50, 5));
        // Each round climbs above the last.
        let aims: Vec<Vec3> = (1..5)
            .map(|fired| burst_dir(Vec3::X, gun.climb, fired, 3))
            .collect();
        assert!(
            aims.windows(2).all(|pair| pair[1].y > pair[0].y),
            "{aims:?}"
        );
        assert!(aims.iter().all(|it| it.angle_between(Vec3::X) < 0.02));
        // Ten pulls, and the magazine is out.
        let mut armoury = Armoury::default();
        armoury.tick(Weapon::Mp5, gun, 0.0);
        let mut pulls = 0;
        while armoury.rounds > 0 && pulls < 20 {
            assert!(armoury.fire(gun));
            for _ in 1..gun.burst {
                armoury.burst_round(gun);
            }
            armoury.ready_in = 0.0;
            pulls += 1;
        }
        assert_eq!(pulls, 10);
        assert!(armoury.reloading_for > 0.0, "and reloading");
    }

    /// Andrew's three guns, 2026-12-04. The double rifle: two rounds at three
    /// times the power, then four seconds before it fires again. The
    /// tranquiliser: the same gun firing darts, two per load, no power. The
    /// semi-auto: twenty at one round each, three seconds to refill. **One
    /// round per click on all of them** — firing twice in a frame must not
    /// empty a double — and **no reload until empty**: one barrel fired and
    /// the other is still there.
    #[test]
    fn each_gun_fires_one_round_a_click_and_reloads_when_empty() {
        let params = WeaponParams::default();
        for (weapon, holds, power, reload) in [
            (Weapon::SemiAuto, 20, 1.0, 3.0),
            (Weapon::DoubleRifle, 2, 3.0, 4.0),
            (Weapon::Tranquiliser, 2, 0.0, 4.0),
            (Weapon::LeverAction, 4, 2.0, 3.5),
            (Weapon::HeavySemiAuto, 5, 2.0, 3.5),
            (Weapon::Nitro, 2, 6.0, 6.0),
            (Weapon::Shotgun, 5, 0.3, 4.0),
        ] {
            let gun = params.gun(weapon);
            assert_eq!(gun.magazine, holds, "{}", weapon.name());
            assert_eq!(gun.power, power, "{}", weapon.name());
            assert_eq!(gun.reload_seconds, reload, "{}", weapon.name());

            // One shot, then a long wait: still one left, no reload.
            let mut armoury = Armoury::default();
            armoury.tick(weapon, gun, 0.0);
            assert!(armoury.fire(gun));
            for _ in 0..200 {
                armoury.tick(weapon, gun, 0.05);
            }
            assert_eq!(
                armoury.rounds,
                holds - 1,
                "{} reloaded early",
                weapon.name()
            );
            assert_eq!(armoury.reloading_for, 0.0);

            let mut armoury = Armoury::default();
            armoury.tick(weapon, gun, 0.0);
            let mut fired = 0;
            let mut seconds = 0.0;
            // Click as fast as the gun allows until it runs dry.
            while armoury.reloading_for <= 0.0 && seconds < 60.0 {
                if armoury.fire(gun) {
                    fired += 1;
                }
                assert!(!armoury.fire(gun), "one round per click, not two");
                armoury.tick(weapon, gun, 0.05);
                seconds += 0.05;
            }
            assert_eq!(fired, holds, "{} should empty after {holds}", weapon.name());

            // Then nothing for the reload, and a full load after it.
            let mut waited = 0.0;
            while armoury.reloading_for > 0.0 {
                assert!(
                    !armoury.fire(gun),
                    "{} fired while reloading",
                    weapon.name()
                );
                armoury.tick(weapon, gun, 0.05);
                waited += 0.05;
            }
            assert!((waited - gun.reload_seconds).abs() < 0.1);
            assert_eq!(armoury.rounds, holds);
        }
    }
}
