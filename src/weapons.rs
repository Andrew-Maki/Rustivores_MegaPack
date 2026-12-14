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
//! **Every gun fires one round per click**, and a gun reloads by itself only
//! when it is empty — a double with one barrel left keeps it until the second
//! is fired or the player presses `R`. The tranquiliser *is* the double
//! rifle firing darts, without the power. A survival hunter **picks one rifle
//! before the hunt and keeps it** — there is no switching in the field.
//! Faster, heavier guns are what the trophy-count armoury will unlock later.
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
//! There is no lodge to choose a hunt in yet (M5), so `--hunt trophy` and
//! `--rifle double` choose at launch, the dev panel can change either, and
//! `Tab` swaps hunt type for development.

use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use serde::{Deserialize, Serialize};

use crate::creatures::behaviour::{Act, Behaviour, BehaviourParams, Errand, Temperament};
use crate::creatures::{Body, Creature, Health, LETHAL_ROUND, Species, larger_than_a_polar_bear};
use crate::perception::Senses;
use crate::player::{Player, UiFocus};
use crate::util::{hash3, unit};
use crate::world::heightfield::{Heightfield, SEA_LEVEL};
use crate::world::wind::heading_vector;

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
}

impl HuntType {
    pub fn name(self) -> &'static str {
        match self {
            HuntType::Trophy => "trophy hunt",
            HuntType::Survival => "hunt and survive",
        }
    }
}

/// The survival hunter's weapon, chosen before the hunt. Named for the rifles
/// it started with; the bow (Andrew, 2026-12-14) is the third choice.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Rifle {
    #[default]
    SemiAuto,
    Double,
    /// Silent and lethal, survival hunts only. See [`Weapon::Bow`].
    Bow,
}

impl Rifle {
    /// Every survival weapon, in the order the hub's armoury lists them.
    pub const ALL: &[Rifle] = &[Rifle::SemiAuto, Rifle::Double, Rifle::Bow];

    pub fn name(self) -> &'static str {
        match self {
            Rifle::SemiAuto => "semi-auto rifle",
            Rifle::Double => "double rifle",
            Rifle::Bow => "bow",
        }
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
}

impl Weapon {
    pub fn name(self) -> &'static str {
        match self {
            Weapon::SemiAuto => "semi-auto rifle",
            Weapon::DoubleRifle => "double rifle",
            Weapon::Tranquiliser => "tranquiliser",
            Weapon::Bow => "bow",
        }
    }

    pub fn is_lethal(self) -> bool {
        self != Weapon::Tranquiliser
    }

    /// Whether firing it makes the report the gunfire rule hears — a
    /// [`Gunshot`]. The rifles do; the tranquiliser and the bow are silent,
    /// which is the whole of the bow's trade against the rifles.
    pub fn is_loud(self) -> bool {
        matches!(self, Weapon::SemiAuto | Weapon::DoubleRifle)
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
}

/// This session's hunt and the gun it is carrying. Not saved: it is chosen per
/// hunt, by the lodge once there is one.
#[derive(Resource, Default)]
pub struct Hunt {
    pub kind: HuntType,
    pub rifle: Rifle,
    /// A trophy hunt for **"any animal"** rather than a named species.
    /// DESIGN.md: the first capture of anything counts, the player may take
    /// as many as they like, and it **pays no trophies** — it is the free
    /// hunt, played with the armoury already owned. Meaningless on a
    /// survival hunt.
    pub any_animal: bool,
}

impl Hunt {
    /// The one gun this hunt carries.
    pub fn weapon(&self) -> Weapon {
        match (self.kind, self.rifle) {
            (HuntType::Trophy, _) => Weapon::Tranquiliser,
            (HuntType::Survival, Rifle::SemiAuto) => Weapon::SemiAuto,
            (HuntType::Survival, Rifle::Double) => Weapon::DoubleRifle,
            (HuntType::Survival, Rifle::Bow) => Weapon::Bow,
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
    /// trophy hunt, then an open one, then round again.
    pub fn cycle(&mut self) {
        (self.kind, self.any_animal) = match (self.kind, self.any_animal) {
            (HuntType::Survival, _) => (HuntType::Trophy, false),
            (HuntType::Trophy, false) => (HuntType::Trophy, true),
            (HuntType::Trophy, true) => (HuntType::Survival, false),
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
    /// What share of a round a hit in a leg or the tail does. DESIGN.md: "a
    /// badly placed shot produces a wounded animal that runs and must be
    /// tracked". The head is the absolute rule; the body is a round; this is
    /// the bad shot. Half is mine, a slider.
    pub limb_share: f32,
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
            limb_share: 0.5,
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
        }
    }
}

impl WeaponParams {
    pub fn gun(&self, weapon: Weapon) -> Gun {
        match weapon {
            Weapon::SemiAuto => Gun {
                magazine: self.semi_magazine.max(1),
                reload_seconds: self.semi_reload_seconds,
                interval: self.semi_interval,
                power: 1.0,
                range: self.rifle_range,
                speed: self.rifle_speed,
                zero: self.rifle_zero,
            },
            Weapon::DoubleRifle => Gun {
                magazine: self.double_magazine.max(1),
                reload_seconds: self.double_reload_seconds,
                interval: self.double_interval,
                power: self.double_power,
                range: self.rifle_range,
                speed: self.rifle_speed,
                zero: self.rifle_zero,
            },
            Weapon::Tranquiliser => Gun {
                magazine: self.dart_magazine.max(1),
                reload_seconds: self.dart_reload_seconds,
                interval: self.dart_interval,
                power: 0.0,
                range: self.dart_range,
                speed: self.dart_speed,
                zero: self.dart_zero,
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
}

/// An arrow left the bow. **Nothing on the island hears it** — no
/// creature system reads this; it is the hunter's own twang, for the audio,
/// and a count for `--bow-test`. The bow's silence is that this is not a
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

/// Where along a ray it first passes within `radius` of the segment `a`–`b`,
/// or `None`. The whole of hit detection: an animal is two capsules.
///
/// Closest points between the ray, as a segment of length `range`, and the
/// body segment; a hit if they come within the radius. Reports the distance
/// to the closest approach rather than to the capsule's surface, which is at
/// most a body radius out and does not matter for deciding which animal was
/// hit first.
pub fn ray_hits_capsule(
    origin: Vec3,
    dir: Vec3,
    range: f32,
    a: Vec3,
    b: Vec3,
    radius: f32,
) -> Option<f32> {
    let d1 = dir * range;
    let d2 = b - a;
    let r = origin - a;
    let aa = d1.dot(d1);
    let ee = d2.dot(d2);
    let f = d2.dot(r);
    let (s, t) = if ee <= f32::EPSILON {
        ((-d1.dot(r) / aa).clamp(0.0, 1.0), 0.0)
    } else {
        let c = d1.dot(r);
        let bb = d1.dot(d2);
        let denom = aa * ee - bb * bb;
        let mut s = if denom > f32::EPSILON {
            ((bb * f - c * ee) / denom).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut t = (bb * s + f) / ee;
        if t < 0.0 {
            t = 0.0;
            s = (-c / aa).clamp(0.0, 1.0);
        } else if t > 1.0 {
            t = 1.0;
            s = ((bb - c) / aa).clamp(0.0, 1.0);
        }
        (s, t)
    };
    let on_ray = origin + d1 * s;
    let on_body = a + d2 * t;
    let miss = on_ray.distance(on_body);
    // Where the ray *enters*, not where it passes closest: back off from the
    // closest approach by the half-chord at that depth. Without this a fat
    // torso and a thin skull side by side report nearly the same distance and
    // the torso wins a shot that was plainly through the head.
    (miss <= radius).then(|| (s * range - (radius * radius - miss * miss).sqrt()).max(0.0))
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

/// An animal's body for hit-testing: the **head** on its own, so a head shot
/// can be told apart, then the torso from hips to shoulders, the neck, hip to
/// ground for the legs, and the tail. Generous on purpose — a hunter who put
/// the crosshair on the animal should hit it.
///
/// Andrew, 2026-12-04: **a head shot kills outright**, whatever the size.
/// Since 2026-12-07 the legs and tail are the bad shot — see [`Region`].
pub fn body_capsules(
    at: Vec3,
    heading: f32,
    species: &Species,
    allowance: f32,
) -> [(Vec3, Vec3, f32); 5] {
    let forward = heading_vector(heading);
    let forward = Vec3::new(forward.x, 0.0, forward.y);
    // The torso's axis: level for nearly everything, close to vertical for an
    // animal that stands up (the Yeti), whose hips are where it stands and
    // whose shoulders are a body's length above them. At zero pitch these are
    // exactly the old capsules.
    let pitch = species.upright.max(0.0);
    let axis = forward * pitch.cos() + Vec3::Y * pitch.sin();
    let middle = at + Vec3::Y * (species.body_length * 0.5 * pitch.sin());
    let lift =
        Vec3::Y * (species.eye_height() - species.leg_length - species.body_length * pitch.sin());
    let shoulders = middle + axis * species.body_length * 0.5;
    let hips = middle - axis * species.body_length * 0.5;
    let tail = hips - axis * species.tail_length;
    // The neck's forward reach shortens as it rises: a Brachiosaurus's head
    // is far above its shoulders, not far in front of them. Exactly the
    // neck's length at the usual 0.42 rad, which every other species has.
    let reach = species.neck_length * (species.neck_rise.cos() / 0.42f32.cos()).min(1.0);
    let neck_top = shoulders + forward * reach + lift;
    let snout = neck_top + forward * species.head_length;
    let feet = at - Vec3::Y * species.leg_length;
    let radius = species.body_radius * allowance;
    [
        // The skull is narrower than the torso.
        (neck_top, snout, (radius * 0.45).max(0.35)),
        (hips, shoulders, radius),
        // The neck is its own, thinner capsule — the first version ran the
        // torso's full radius all the way to the skull, which swallowed every
        // head shot taken from the side.
        (shoulders, neck_top, radius * 0.5),
        (at, feet, radius * 0.6),
        // The tail tapers from the hips; half the torso's width is a fair
        // average along it.
        (tail, hips, radius * 0.5),
    ]
}

/// Which capsule of [`body_capsules`] is the head.
pub const HEAD: usize = 0;
/// And the tail.
pub const TAIL: usize = 4;

/// Where a round went in, which is what it costs the animal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// Andrew's absolute rule: a head shot kills outright.
    Head,
    /// Torso or neck: one round of the gun's power.
    Body,
    /// A leg or the tail: [`WeaponParams::limb_share`] of a round. The badly
    /// placed shot, which leaves an animal on its feet and bleeding.
    Leg,
    Tail,
}

impl Region {
    /// The capsule a ray entered first decides it, with two allowances for
    /// where capsules overlap at the joints: the skull wins if the ray reaches
    /// it within half a metre of first touching the animal — the first
    /// version lost a dead-centre head shot to the neck by a few centimetres
    /// — and the body beats a limb by the same margin, so a round into the
    /// flank just above the leg is not called a leg shot.
    pub fn of(entries: &[Option<f32>; 5]) -> Option<(Region, f32)> {
        let first = entries.iter().flatten().copied().reduce(f32::min)?;
        let within = |index: usize| entries[index].is_some_and(|it| it <= first + 0.5);
        let region = if within(HEAD) {
            Region::Head
        } else if within(1) || within(2) {
            Region::Body
        } else if entries[TAIL] == Some(first) {
            Region::Tail
        } else {
            Region::Leg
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
            } else {
                HuntType::Survival
            },
            rifle: if flag("--rifle", "double") {
                Rifle::Double
            } else if flag("--rifle", "bow") {
                Rifle::Bow
            } else {
                Rifle::SemiAuto
            },
            any_animal: flag("--hunt", "any"),
        })
        .init_resource::<WeaponParams>()
        .init_resource::<Armoury>()
        .init_resource::<InFlight>()
        .add_message::<Fire>()
        .add_message::<Gunshot>()
        .add_message::<Loosed>()
        .add_message::<ArrowLanded>()
        .add_plugins(crate::arrows::ArrowsPlugin)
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
    mut armoury: ResMut<Armoury>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    player: Single<(&Transform, &Player)>,
    session: Res<crate::session::Session>,
    sway: Res<crate::aim::AimSway>,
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
    let gun = params.gun(hunt.weapon());
    if !focus.keyboard
        && keys.just_pressed(KeyCode::KeyR)
        && armoury.rounds < gun.magazine
        && armoury.reloading_for <= 0.0
    {
        armoury.reloading_for = gun.reload_seconds;
    }
    if buttons.just_pressed(MouseButton::Left) {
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

/// Every trigger pull this frame: is the gun ready, and if so a round leaves
/// the barrel — and, from a rifle, the noise the gunfire rule hears, hit or
/// miss. A bow makes no such noise: only the hunter hears it go
/// ([`Loosed`]). Where it lands is [`fly_rounds`].
#[expect(
    clippy::too_many_arguments,
    reason = "a shot reads the hunt, the gun and the armoury, and tells the \
              flight, the island (a rifle) or only the hunter (a bow)"
)]
fn fire_rounds(
    time: Res<Time>,
    hunt: Res<Hunt>,
    params: Res<WeaponParams>,
    mut armoury: ResMut<Armoury>,
    mut in_flight: ResMut<InFlight>,
    mut fired: MessageReader<Fire>,
    mut gunshots: MessageWriter<Gunshot>,
    mut loosed: MessageWriter<Loosed>,
    mut next_id: Local<u32>,
) {
    let dt = time.delta_secs();
    let weapon = hunt.weapon();
    let gun = params.gun(weapon);
    armoury.tick(weapon, gun, dt);
    if let Some((_, age)) = &mut armoury.last_result {
        *age += dt;
    }

    for shot in fired.read() {
        if !armoury.fire(gun) {
            continue;
        }
        // The noise is the shot, hit or miss — that is the rule. A dart and
        // an arrow make none.
        if weapon.is_loud() {
            gunshots.write(Gunshot { at: shot.from });
        } else if weapon == Weapon::Bow {
            loosed.write(Loosed);
        }
        *next_id = next_id.wrapping_add(1);
        in_flight.0.push(Round {
            id: *next_id,
            weapon,
            power: gun.power,
            from: shot.from,
            at: shot.from,
            velocity: launch(shot.dir, gun.speed, gun.zero, params.gravity),
            travelled: 0.0,
            range: gun.range,
        });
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
) {
    let dt = time.delta_secs();
    let gravity = Vec3::NEG_Y * params.gravity;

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
        let arrow = round.weapon == Weapon::Bow;

        // The nearest animal the segment passes through before the ground,
        // and where on it the round went in. See `Region::of`.
        let hit = animals
            .iter()
            .filter_map(|(entity, transform, creature, species, ..)| {
                let entries = body_capsules(
                    transform.translation,
                    creature.heading,
                    species,
                    params.hit_allowance,
                )
                .map(|(a, b, r)| ray_hits_capsule(start, dir, length, a, b, r));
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
                // the arrow left standing is most of its mark.
                if into_ground {
                    missed.write(crate::impact::Missed {
                        at: stopped,
                        from: round.from,
                        size: if arrow { params.arrow_puff_share } else { 1.0 },
                    });
                }
                if arrow {
                    landed.write(ArrowLanded {
                        id: round.id,
                        at: stopped,
                        dir,
                        into: match (into_ground, into_water) {
                            (false, _) => Landing::Spent(round.velocity),
                            (true, true) => Landing::Water,
                            (true, false) => Landing::Ground,
                        },
                    });
                }
                armoury.last_result = Some(("missed".into(), 0.0));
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
                at: start + dir * along,
                dir,
                into: Landing::Animal(entity),
            });
        }

        match round.weapon {
            // An arrow wounds as a rifle round does, only weaker: the same
            // regions, the same blood, the same run — and the head is still
            // the head. What it does not do is tell the island.
            Weapon::SemiAuto | Weapon::DoubleRifle | Weapon::Bow => {
                // Seen and heard: a puff of blood where it went in, and the
                // thump that comes back from a hit (`impact`, `audio`).
                struck.write(crate::impact::Struck {
                    at: start + dir * along,
                    from: round.from,
                    dir,
                });
                // The gun's power off the same pool the animals' teeth draw
                // from — one round for the semi-auto, three for the double — or
                // all of it, through the skull. Andrew, 2026-12-04: "head shot
                // kills outright", whatever the size. A leg or the tail takes
                // a share of a round: the bad shot.
                match region {
                    Region::Head => health.current = 0.0,
                    Region::Body => health.current -= LETHAL_ROUND * round.power,
                    Region::Leg | Region::Tail => {
                        health.current -= LETHAL_ROUND * round.power * params.limb_share.max(0.0)
                    }
                }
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
                    let left = (health.current / (LETHAL_ROUND * round.power.max(0.01))).ceil();
                    let text = format!(
                        "HIT {} in the {} at {distance:.0} m — bleeding, {left:.0} more to drop \
                         it{}",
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
                behaviour.darts += 1;
                // The onset runs from the first dart and is not pushed back by
                // later ones. `--shoot-test` found the version that restarted
                // it: a hunter who kept firing kept the animal on its feet,
                // seven darts in, which turns a 4 s onset into a penalty for
                // shooting well. A dart into an animal whose onset has already
                // run out (one dart, not enough) starts a fresh one.
                if behaviour.dart_onset_left <= 0.0 {
                    behaviour.dart_onset_left = params.dart_onset_seconds;
                }
                let needed = darts_needed(species.total_length());
                // DESIGN.md: "anything not dangerous flees scores of metres";
                // a dangerous one "flees or attacks depending on whether it had
                // seen the hunter before the dart landed".
                let seen = senses.sees;
                if species.temperament == Temperament::Dangerous && seen {
                    behaviour.provoked_for = params.dart_onset_seconds;
                } else {
                    let roll = unit(hash3(behaviour.id, behaviour.darts, 0xDA27));
                    behaviour.errand = Some(bolt(
                        transform.translation.xz(),
                        round.from.xz(),
                        &behaviour_params,
                        roll,
                    ));
                }
                let text = format!(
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
                );
                info!("{text}");
                armoury.last_result = Some((text, 0.0));
            }
        }
    }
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
            let text = format!("CAPTURED a {}", species.name);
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

    /// A ray through the middle of a capsule hits it at the right distance; one
    /// that passes a body radius and more to the side misses.
    #[test]
    fn a_ray_hits_what_it_passes_through_and_nothing_beside_it() {
        let a = Vec3::new(-5.0, 2.0, 50.0);
        let b = Vec3::new(5.0, 2.0, 50.0);
        let hit = ray_hits_capsule(Vec3::new(0.0, 2.0, 0.0), Vec3::Z, 400.0, a, b, 1.0);
        let distance = hit.expect("straight through the middle");
        assert!(
            (distance - 49.0).abs() < 0.5,
            "should enter a one-metre body at 49 m, hit at {distance}",
        );

        assert_eq!(
            ray_hits_capsule(Vec3::new(0.0, 4.0, 0.0), Vec3::Z, 400.0, a, b, 1.0),
            None,
            "two metres above a one-metre body",
        );
        assert_eq!(
            ray_hits_capsule(Vec3::new(0.0, 2.0, 0.0), Vec3::Z, 30.0, a, b, 1.0),
            None,
            "out of range",
        );
        assert_eq!(
            ray_hits_capsule(Vec3::new(0.0, 2.0, 0.0), -Vec3::Z, 400.0, a, b, 1.0),
            None,
            "behind the muzzle",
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
        assert_eq!(Rifle::ALL.len(), 3);
        for &rifle in Rifle::ALL {
            for any_animal in [false, true] {
                let trophy = Hunt {
                    kind: HuntType::Trophy,
                    rifle,
                    any_animal,
                };
                assert_eq!(trophy.weapon(), Weapon::Tranquiliser, "{rifle:?}");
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
        // Loud is the rifles and only the rifles.
        assert!(Weapon::SemiAuto.is_loud() && Weapon::DoubleRifle.is_loud());
        assert!(!Weapon::Bow.is_loud() && !Weapon::Tranquiliser.is_loud());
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
                })
                .init_resource::<WeaponParams>()
                .init_resource::<BehaviourParams>()
                .init_resource::<Armoury>()
                .init_resource::<InFlight>()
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
            range::loose(&mut app, from, target);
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
        let body = from + Vec3::X * 30.0;
        let target = range::animal(&mut app, body);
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
        let species = Species::pachycephalosaurus();
        let at = from + Vec3::X * 30.0;
        let skull = body_capsules(at, 0.0, &species, WeaponParams::default().hit_allowance)[HEAD];
        let headed = range::animal(&mut app, at);
        range::loose(&mut app, from, (skull.0 + skull.1) * 0.5);
        range::step(&mut app, 0.7);
        assert!(!alive(&app, headed), "an arrow through the head kills");
        assert_eq!(range::tallied(&app).in_animals, 1, "with one arrow");

        // Seventy metres: held over exactly, it would hit — if it were not
        // spent at fifty.
        let mut app = range::app();
        let from = range::sky(&app);
        let far = from + Vec3::X * 70.0;
        let untouched = range::animal(&mut app, far);
        range::loose(&mut app, from, far);
        range::step(&mut app, 1.5);
        assert_eq!(range::tallied(&app).spent, 1, "the arrow was never spent");
        assert!(app.world().resource::<InFlight>().0.is_empty());
        let health = app.world().get::<Health>(untouched).expect("still there");
        assert_eq!(health.current, health.max, "a spent arrow did damage");
        assert_eq!(range::tallied(&app).struck, 0);
    }

    /// Where a round goes in decides what it costs, read off real capsules: a
    /// round through the skull from the side is the head, one into the flank
    /// is the body, one up the tail from behind is the tail and one low
    /// through the legs is a leg. An Allosaurus, for its long legs: a
    /// Stegosaurus shows barely 0.4 m of leg below its belly.
    #[test]
    fn a_round_is_judged_by_where_it_went_in() {
        let species = Species::allosaurus();
        let at = Vec3::new(0.0, species.leg_length, 0.0);
        // Facing +Z, so its flank faces -X.
        let capsules = body_capsules(at, 0.0, &species, 1.15);
        let judge = |from: Vec3, to: Vec3| {
            let dir = (to - from).normalize();
            let entries = capsules.map(|(a, b, r)| ray_hits_capsule(from, dir, 200.0, a, b, r));
            Region::of(&entries).map(|(region, _)| region)
        };
        let side = |point: Vec3| judge(point - Vec3::X * 40.0, point);

        let (skull_a, skull_b, _) = capsules[HEAD];
        assert_eq!(side((skull_a + skull_b) * 0.5), Some(Region::Head));
        assert_eq!(side(at + Vec3::Y * 0.2), Some(Region::Body));
        let feet = at - Vec3::Y * species.leg_length;
        assert_eq!(side(feet + Vec3::Y * 0.6), Some(Region::Leg));
        let (tip, hips, _) = capsules[TAIL];
        let tail = tip + (hips - tip) * 0.3;
        assert_eq!(judge(tail - Vec3::Z * 40.0, tail), Some(Region::Tail));
        assert_eq!(side(at + Vec3::Y * 20.0), None, "over its back is a miss");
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

    /// `Tab` visits all three hunts and comes back: survival, a named trophy
    /// hunt, an open one. "Any animal" is a trophy hunt — it carries the
    /// dart — and never leaks into a survival hunt.
    #[test]
    fn tab_visits_every_hunt_and_any_animal_is_a_trophy_hunt() {
        let mut hunt = Hunt::default();
        let mut seen = Vec::new();
        for _ in 0..3 {
            seen.push((hunt.kind, hunt.open()));
            hunt.cycle();
        }
        assert_eq!(
            seen,
            [
                (HuntType::Survival, false),
                (HuntType::Trophy, false),
                (HuntType::Trophy, true),
            ]
        );
        assert_eq!((hunt.kind, hunt.open()), (HuntType::Survival, false));
        let stray = Hunt {
            kind: HuntType::Survival,
            any_animal: true,
            ..default()
        };
        assert!(
            !stray.open(),
            "a survival hunt is never an open trophy hunt"
        );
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
