//! Creatures: procedural bodies, jointed animation, and the herd the island
//! carries.
//!
//! This is the first half of M2. It puts animals on the island that are built,
//! placed, and animated — and deliberately *not yet* perceiving or deciding.
//! Behaviour arrives next, against a creature that already exists and can be
//! watched, rather than being debugged at the same time as the thing it moves.
//!
//! Why procedural rather than a CC0 model: see DESIGN.md, "Creatures are
//! procedural first". Briefly — sourcing, licence-checking, rigging and
//! clip-authoring a downloaded model answers none of the questions M2 asks, and
//! it would sit on the critical path in front of all of them. A creature here
//! is a set of parts and dimensions the game owns, so a model later becomes a
//! different mesh behind the same joints.
//!
//! Animation is code-driven joint rotation: no skinning, no `AnimationPlayer`,
//! no clips. Each part is an entity with a [`Joint`], and every frame its local
//! rotation is set to its rest pose composed with an offset derived from the
//! creature's gait phase. Bevy propagates the hierarchy in `PostUpdate`, so
//! rotating a thigh carries its shin and foot with it for free.

pub mod behaviour;
pub mod body;
pub mod flyers;
pub mod mount;
pub mod skin;
pub mod steering;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use std::f32::consts::TAU;

use crate::perception::{Senses, SpeciesSenses};
use crate::util::{hash3, unit};
use crate::world::WorldEntity;
use crate::world::heightfield::{Heightfield, Surface, TerrainParams, WORLD_SIZE};
use crate::world::terrain::DropZone;

/// One species: its body, its gait, its senses and what it does to you.
///
/// **Also a component.** Every creature carries a copy of its own species, so
/// a system asks the animal in front of it rather than a global resource. That
/// is what makes two species on one island possible at all: before this, every
/// behaviour, perception and audio system read a single `CreatureParams`, so
/// there was nowhere for a herbivore to differ from a carnivore and an island
/// was necessarily all one animal.
///
/// Lengths are metres and are not decoration: DESIGN.md derives hits-to-down
/// and bite damage from body length, so these numbers are gameplay.
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Species {
    /// What it is, for logs and the dev panel.
    pub name: String,
    /// Torso length, hip to shoulder.
    pub body_length: f32,
    /// Torso radius at the ribcage.
    pub body_radius: f32,
    pub neck_length: f32,
    pub head_length: f32,
    /// Total tail length, split across three segments.
    pub tail_length: f32,
    /// Hip height: how far the body rides above the ground.
    pub leg_length: f32,
    /// Ground speed when walking, in metres per second. The player walks at
    /// 4.2 and sprints at 8.0, so a wandering animal should be slower than
    /// both — being outrun is a decision for the behaviour pass, not a
    /// side effect of the idle gait.
    pub walk_speed: f32,
    /// Strides per second at `walk_speed`.
    pub stride_rate: f32,
    /// How far the legs swing, in radians.
    pub stride_swing: f32,
    /// How far the tail sways, in radians.
    pub tail_sway: f32,
    /// How much the head rises and falls over a stride, in radians.
    pub head_bob: f32,
    /// Length of the forelimbs.
    ///
    /// This is the one number that decides biped or quadruped, and therefore
    /// most of the silhouette. A carnivore's are short and held clear of the
    /// ground; a herbivore's reach it and carry weight. DESIGN.md wants a
    /// carnivore recognisable at 150 m, and the stance does more of that work
    /// than any amount of detail.
    pub foreleg_length: f32,
    /// How far the lower jaw hangs open, in radians, at all times.
    ///
    /// **A carnivore shows its teeth, always** — Andrew, 2026-12-03, so the
    /// hunter can "be sure that they want to eat the hunter" from the
    /// silhouette alone. Wide on a carnivore and all but shut on a herbivore;
    /// at 150 m the gape is what carries, and the teeth only once closer. The
    /// teeth themselves are drawn for every `Dangerous` species and nothing
    /// else, so they cannot be switched off independently of what the animal
    /// does. Baked into the head mesh, so a change respawns the herd.
    pub gape: f32,
    /// What this species can see, smell and hear. Nested rather than flattened
    /// because it is the unit that becomes per-species data when there is more
    /// than one species — the same shape `VolcanoParams` has inside
    /// `TerrainParams`.
    pub senses: SpeciesSenses,
    /// Flat-out speed, in m/s, for a charge or a panicked run.
    ///
    /// **Faster than the player's 8 m/s sprint.** Andrew, 2026-12-03, choosing
    /// deliberately that a footrace cannot be won: "terrain is the answer".
    /// That is also what DESIGN.md already says about the trophy hunt — lava
    /// and steep ground that creature steering avoids are the real barriers —
    /// and this number is what makes that true rather than aspirational. An
    /// Allosaurus at 9.5 catches a sprinter in the open, every time.
    pub charge_speed: f32,
    /// How close it has to be to bite, in metres.
    pub strike_reach: f32,
    /// How long it rears up and calls before committing, in seconds.
    ///
    /// The window the player has to get behind something. Zero would make a
    /// fatal bite unreadable, which is unfair rather than hard when the trophy
    /// hunter carries no weapon.
    pub threaten_seconds: f32,
    /// Seconds between one animal's strikes.
    pub strike_cooldown: f32,
    /// Whether this species hunts or is hunted.
    ///
    /// The Allosaurus is a predator, so `Dangerous` is the only setting the
    /// game will ship it with. It is a slider anyway, because flipping it to
    /// `Benign` is the only way to watch the prey rules — flee on sight,
    /// withdraw from scent, scatter from carnivores — before there is a
    /// herbivore to watch them on. A rule that cannot be seen is a rule that
    /// is probably wrong.
    pub temperament: behaviour::Temperament,
    /// How steeply the neck rises from the shoulder, in radians. 0.42 for
    /// almost everything; a Brachiosaurus carries its head high, and that
    /// one number is most of what makes it one. The head levels itself off
    /// against it, so it still looks ahead.
    pub neck_rise: f32,
    /// What the tube body plan cannot draw by itself: a crest, horns, a
    /// frill, a sail, plates, a tail club, a dome. Andrew, 2026-12-11: most
    /// of the roster is recognised by exactly these, so they are data on the
    /// species rather than code per animal. Baked into meshes.
    pub ornaments: Vec<body::Ornament>,
    /// How many spawn together, fewest to most. Andrew, 2026-12-11: herds
    /// of herbivores, packs of two to four raptors, the big predators alone.
    pub group: [u32; 2],
    /// How likely this species is to be rolled onto an island, against the
    /// others of its temperament. A Brachiosaurus is a sight, not a fixture.
    pub island_weight: f32,
    /// A mammal's coat colour, sRGB — and so whether it wears fur at all.
    /// `None` is scales, painted in the carnivore or herbivore pattern; a
    /// coat is the fur skin tinted this colour (Ice Age, 2026-12-11).
    pub coat: Option<[f32; 3]>,
    /// How far the torso is pitched up from level at rest, in radians: 0 for
    /// every animal on four legs or two with a tail behind, ~1.45 for one that
    /// stands upright (the Yeti). The legs, the neck and the arms are levelled
    /// back against it, so the body stands on its legs and looks ahead
    /// whatever the pitch — the upright plan Andrew asked for, 2026-12-14.
    pub upright: f32,
    /// How much further it rears up while it warns, in radians, on top of
    /// `upright`. A bear stands up on its hind legs before it charges
    /// (Andrew: the upright plan "could also be used as a bear"). Zero for
    /// anything that warns some other way.
    pub rear: f32,
}

impl Species {
    /// **Allosaurus** — DESIGN.md's entry-level carnivore, and the one that
    /// spawns whether or not you are hunting it.
    ///
    /// ~9.6 m nose to tail and 3.5 m to the head, which is a real Allosaurus
    /// and nearly twice the player's eye height. Judged against the player and
    /// against the palms, not in isolation.
    pub fn allosaurus() -> Self {
        Self {
            name: "Allosaurus".into(),
            body_length: 3.2,
            body_radius: 0.62,
            neck_length: 1.5,
            head_length: 1.05,
            tail_length: 3.8,
            leg_length: 2.0,
            walk_speed: 1.3,
            stride_rate: 0.75,
            stride_swing: 0.42,
            tail_sway: 0.20,
            head_bob: 0.09,
            // Short, held clear of the ground. A biped.
            foreleg_length: 0.75,
            // Wide open: a carnivore shows its teeth.
            gape: 0.48,
            // Comfortably over the player's 8 m/s sprint, and under the
            // ~11 m/s a Tyrannosaur will get: the entry-level carnivore should
            // catch you in the open but not instantly.
            charge_speed: 9.5,
            // Head length plus a bit: it bites with its mouth, not its chest.
            strike_reach: 3.2,
            threaten_seconds: 0.8,
            strike_cooldown: 2.2,
            senses: SpeciesSenses::allosaurus(),
            temperament: behaviour::Temperament::Dangerous,
            neck_rise: 0.42,
            ornaments: Vec::new(),
            // A territory each: the big predators hunt alone.
            group: [1, 1],
            island_weight: 1.0,
            coat: None,
            upright: 0.0,
            rear: 0.0,
        }
    }

    /// **Stegosaurus** — first of DESIGN.md's herbivores, which lists them
    /// "roughly in order of difficulty" with this one at the easy end.
    ///
    /// Chosen as the first plant-eater for a reason beyond that ordering: it
    /// is the least like an Allosaurus to look at. Long and low, four legs on
    /// the ground, a tiny head on a short neck, a deep tail. DESIGN.md wants a
    /// carnivore recognisable on sight at 150 m, and a silhouette this
    /// different is what makes that test meaningful rather than theoretical.
    ///
    /// Slower than an Allosaurus charges, which by Andrew's predation rule
    /// makes it genuinely catchable — "the predator could overtake it". The
    /// fast herbivores that escape by outrunning things come later.
    pub fn stegosaurus() -> Self {
        Self {
            name: "Stegosaurus".into(),
            // ~9 m nose to tail, and barely 2 m to the head: nearly as long as
            // the Allosaurus and half its height, which is the whole
            // silhouette difference.
            body_length: 4.0,
            body_radius: 0.95,
            neck_length: 0.9,
            head_length: 0.55,
            tail_length: 3.4,
            leg_length: 1.35,
            walk_speed: 0.9,
            stride_rate: 0.55,
            stride_swing: 0.30,
            tail_sway: 0.12,
            head_bob: 0.05,
            // Reaching the ground and carrying weight. A quadruped.
            foreleg_length: 1.05,
            // A grazer's mouth, shut.
            gape: 0.05,
            // Slower than the Allosaurus's 9.5, so it can be run down. It is
            // the armour that is supposed to save a Stegosaurus, not speed.
            charge_speed: 7.5,
            strike_reach: 2.6,
            threaten_seconds: 1.1,
            strike_cooldown: 3.0,
            senses: SpeciesSenses::stegosaurus(),
            temperament: behaviour::Temperament::Benign,
            neck_rise: 0.42,
            ornaments: vec![
                body::Ornament::Plates {
                    count: 9,
                    height: 0.95,
                },
                body::Ornament::TailSpikes { length: 0.85 },
            ],
            group: [3, 6],
            island_weight: 1.0,
            coat: None,
            upright: 0.0,
            rear: 0.0,
        }
    }

    /// **Tyrannosaurus** — DESIGN.md's apex island predator, and the first
    /// animal on the roster whose bite is simply fatal.
    ///
    /// ~12.5 m nose to tail and 4.6 m to the head. That length is not
    /// decoration: `bite_damage` is derived from it and crosses the player's
    /// full health at eleven metres, so this is the species that makes "big
    /// ones kill" true. There is no surviving-a-mauling with this one.
    ///
    /// Faster than an Allosaurus, as the roster's difficulty ordering wants —
    /// and the one place its numbers are *worse* is the turn. A charge you
    /// cannot outrun but can sidestep is a readable fight; one you can do
    /// neither against is just a death.
    pub fn tyrannosaurus() -> Self {
        Self {
            name: "Tyrannosaurus".into(),
            body_length: 4.4,
            body_radius: 0.95,
            neck_length: 1.5,
            head_length: 1.6,
            tail_length: 5.0,
            leg_length: 3.0,
            walk_speed: 1.5,
            stride_rate: 0.6,
            stride_swing: 0.40,
            tail_sway: 0.18,
            head_bob: 0.08,
            // Famously vestigial, and the clearest biped on the roster.
            foreleg_length: 0.7,
            gape: 0.42,
            // Comfortably the fastest thing on the island, and the number
            // DESIGN.md's "~11 m/s a Tyrannosaur will get" already named.
            charge_speed: 11.0,
            strike_reach: 4.2,
            // Longer than an Allosaurus's, deliberately. A fatal bite needs a
            // longer telegraph or it is unfair rather than hard, and the
            // trophy hunter carries no weapon.
            threaten_seconds: 1.2,
            strike_cooldown: 2.6,
            senses: SpeciesSenses::tyrannosaurus(),
            temperament: behaviour::Temperament::Dangerous,
            neck_rise: 0.42,
            ornaments: Vec::new(),
            group: [1, 1],
            // The apex predator is not on every island.
            island_weight: 0.6,
            coat: None,
            upright: 0.0,
            rear: 0.0,
        }
    }

    /// **Triceratops** — DESIGN.md's hard end of the herbivore ordering, and
    /// the roster's first argument that "benign" is the wrong word.
    ///
    /// ~8.5 m nose to tail on a short deep tail, with the bulk forward: a
    /// silhouette unlike either biped and unlike the Stegosaurus's long low
    /// taper. Four legs on the ground.
    ///
    /// **It is faster than an Allosaurus charges**, which under Andrew's
    /// predation rule is what makes it genuinely hard to take: the ambush
    /// route stays open, but "the predator could overtake it" stops being
    /// automatic. That is the ordering working as numbers rather than as a
    /// label.
    ///
    /// `Benign`, and no third temperament is needed for what DESIGN.md's
    /// roster says about ceratopsians — "they charge when wounded rather than
    /// fleeing" — because the wounded rule already makes a hurt animal come
    /// for you. What is *not* settled is whether that should be this species'
    /// trait or every animal's, which is how it currently works. See
    /// RESUME_TOMORROW.md, open question 9.
    pub fn triceratops() -> Self {
        Self {
            name: "Triceratops".into(),
            body_length: 3.6,
            body_radius: 1.05,
            neck_length: 0.7,
            // The skull is a third of the animal, which is the whole point of
            // one.
            head_length: 1.9,
            tail_length: 2.3,
            leg_length: 1.7,
            walk_speed: 1.1,
            stride_rate: 0.62,
            stride_swing: 0.32,
            tail_sway: 0.10,
            head_bob: 0.04,
            // Reaching the ground and carrying weight. A quadruped, and more
            // squarely one than the Stegosaurus.
            foreleg_length: 1.45,
            gape: 0.05,
            // Over the Allosaurus's 9.5 and under the Tyrannosaur's 11: it
            // outruns the entry-level carnivore and not the apex one.
            charge_speed: 9.8,
            strike_reach: 3.4,
            threaten_seconds: 0.9,
            strike_cooldown: 2.8,
            senses: SpeciesSenses::triceratops(),
            temperament: behaviour::Temperament::Benign,
            neck_rise: 0.42,
            // The three horns and the frill are the animal; without them it
            // was a big-headed Stegosaurus with no plates.
            ornaments: vec![
                body::Ornament::NoseHorn { length: 0.35 },
                body::Ornament::BrowHorns { length: 0.95 },
                body::Ornament::Frill { radius: 1.05 },
            ],
            group: [2, 4],
            island_weight: 1.0,
            coat: None,
            upright: 0.0,
            rear: 0.0,
        }
    }
}

impl Species {
    /// Every species the tropical islands can carry, in the order the dev
    /// panel offers them. Andrew, 2026-12-11: the eight from the source
    /// games' island rosters on top of the first four — each a real animal,
    /// modelled here from its numbers. And 2026-12-17, with the ambient life:
    /// the Chasmosaurus, the last of the source games' island herbivores.
    pub fn island_pool() -> Vec<Species> {
        vec![
            Self::allosaurus(),
            Self::tyrannosaurus(),
            Self::velociraptor(),
            Self::ceratosaurus(),
            Self::spinosaurus(),
            Self::stegosaurus(),
            Self::triceratops(),
            Self::chasmosaurus(),
            Self::gallimimus(),
            Self::parasaurolophus(),
            Self::ankylosaurus(),
            Self::pachycephalosaurus(),
            Self::brachiosaurus(),
        ]
    }

    /// **Velociraptor** — the source games' raptor, and the one that
    /// "requires good reflexes, very few missed shots". DESIGN.md's bite
    /// table already names it: about 2 m, three or four bites to kill you,
    /// one round to drop. Andrew, 2026-12-11: **hunts in packs of two to
    /// four**, which is also what lets the pack rule have it take on things
    /// far bigger than itself.
    ///
    /// Fast — the fastest predator on the island — and small enough to be
    /// mistaken at a distance for something harmless, which is the trap the
    /// originals were known for.
    pub fn velociraptor() -> Self {
        Self {
            name: "Velociraptor".into(),
            body_length: 0.6,
            body_radius: 0.17,
            neck_length: 0.35,
            head_length: 0.26,
            tail_length: 0.8,
            leg_length: 0.58,
            walk_speed: 1.4,
            stride_rate: 1.5,
            stride_swing: 0.50,
            tail_sway: 0.14,
            head_bob: 0.10,
            foreleg_length: 0.24,
            gape: 0.45,
            charge_speed: 12.0,
            strike_reach: 1.0,
            threaten_seconds: 0.6,
            strike_cooldown: 1.1,
            senses: SpeciesSenses::velociraptor(),
            temperament: behaviour::Temperament::Dangerous,
            neck_rise: 0.42,
            ornaments: Vec::new(),
            group: [2, 4],
            island_weight: 1.0,
            coat: None,
            upright: 0.0,
            rear: 0.0,
        }
    }

    /// **Ceratosaurus** — the horned predator, "impressive senses", and the
    /// one that gives the least warning. The warning is still there: a fatal
    /// bite without a telegraph is unfair rather than hard, so it is merely
    /// the shortest on the roster.
    pub fn ceratosaurus() -> Self {
        Self {
            name: "Ceratosaurus".into(),
            body_length: 2.9,
            body_radius: 0.56,
            neck_length: 1.3,
            head_length: 1.0,
            tail_length: 3.3,
            leg_length: 1.9,
            walk_speed: 1.4,
            stride_rate: 0.78,
            stride_swing: 0.42,
            tail_sway: 0.20,
            head_bob: 0.09,
            foreleg_length: 0.6,
            gape: 0.50,
            charge_speed: 10.0,
            strike_reach: 3.0,
            threaten_seconds: 0.55,
            strike_cooldown: 2.0,
            senses: SpeciesSenses::ceratosaurus(),
            temperament: behaviour::Temperament::Dangerous,
            neck_rise: 0.42,
            ornaments: vec![body::Ornament::NoseHorn { length: 0.34 }],
            group: [1, 1],
            island_weight: 0.9,
            coat: None,
            upright: 0.0,
            rear: 0.0,
        }
    }

    /// **Spinosaurus** — the sail-back, "as dangerous as the Allosaurus" in
    /// the originals and larger than it; here the largest predator there is,
    /// which DESIGN.md's tables were already pinned to at about 15 m. The
    /// sail is the animal: without it this is a long Tyrannosaurus.
    pub fn spinosaurus() -> Self {
        Self {
            name: "Spinosaurus".into(),
            body_length: 4.6,
            body_radius: 0.85,
            neck_length: 1.8,
            head_length: 1.8,
            tail_length: 6.0,
            leg_length: 2.6,
            walk_speed: 1.5,
            stride_rate: 0.58,
            stride_swing: 0.38,
            tail_sway: 0.18,
            head_bob: 0.08,
            foreleg_length: 1.1,
            gape: 0.40,
            // Slower than the Tyrannosaur, quicker than the Allosaurus.
            charge_speed: 10.5,
            strike_reach: 4.2,
            threaten_seconds: 1.2,
            strike_cooldown: 2.6,
            senses: SpeciesSenses::spinosaurus(),
            temperament: behaviour::Temperament::Dangerous,
            neck_rise: 0.42,
            ornaments: vec![body::Ornament::Sail { height: 1.9 }],
            group: [1, 1],
            island_weight: 0.5,
            coat: None,
            upright: 0.0,
            rear: 0.0,
        }
    }

    /// **Gallimimus** — the ostrich of the island: long legs, long neck, a
    /// small beaked head, and **the fastest thing there is**, so a startled
    /// one is simply gone. Harmless, and from a distance easily taken for a
    /// raptor — or a raptor taken for one.
    pub fn gallimimus() -> Self {
        Self {
            name: "Gallimimus".into(),
            body_length: 1.5,
            body_radius: 0.38,
            neck_length: 1.4,
            head_length: 0.36,
            tail_length: 2.6,
            leg_length: 1.75,
            walk_speed: 1.6,
            stride_rate: 0.95,
            stride_swing: 0.50,
            tail_sway: 0.08,
            head_bob: 0.12,
            foreleg_length: 0.5,
            gape: 0.04,
            charge_speed: 14.0,
            strike_reach: 1.2,
            threaten_seconds: 0.8,
            strike_cooldown: 2.0,
            senses: SpeciesSenses::gallimimus(),
            temperament: behaviour::Temperament::Benign,
            // Carried high, the way an ostrich carries its head.
            neck_rise: 0.75,
            ornaments: Vec::new(),
            group: [3, 6],
            island_weight: 1.0,
            coat: None,
            upright: 0.0,
            rear: 0.0,
        }
    }

    /// **Parasaurolophus** — the crested duckbill, the originals' first
    /// "hard" quarry: a nose good enough that it knows you are there before
    /// you know it is. Upright on its hind legs as the source games had it.
    pub fn parasaurolophus() -> Self {
        Self {
            name: "Parasaurolophus".into(),
            body_length: 3.2,
            body_radius: 0.74,
            neck_length: 1.2,
            head_length: 0.9,
            tail_length: 4.0,
            leg_length: 2.0,
            walk_speed: 1.3,
            stride_rate: 0.7,
            stride_swing: 0.38,
            tail_sway: 0.10,
            head_bob: 0.07,
            foreleg_length: 0.8,
            gape: 0.05,
            charge_speed: 10.0,
            strike_reach: 2.2,
            threaten_seconds: 1.0,
            strike_cooldown: 2.6,
            senses: SpeciesSenses::parasaurolophus(),
            temperament: behaviour::Temperament::Benign,
            neck_rise: 0.42,
            ornaments: vec![body::Ornament::Crest { length: 1.6 }],
            group: [3, 6],
            island_weight: 1.0,
            coat: None,
            upright: 0.0,
            rear: 0.0,
        }
    }

    /// **Ankylosaurus** — low, wide, armoured and clubbed; poor eyes and a
    /// good nose and ears. Slow by herbivore standards, and with nothing to
    /// fear from most of the island it does not need to be quick.
    pub fn ankylosaurus() -> Self {
        Self {
            name: "Ankylosaurus".into(),
            body_length: 3.0,
            body_radius: 1.0,
            neck_length: 0.5,
            head_length: 0.7,
            tail_length: 2.8,
            leg_length: 1.0,
            walk_speed: 0.8,
            stride_rate: 0.7,
            stride_swing: 0.30,
            tail_sway: 0.16,
            head_bob: 0.03,
            foreleg_length: 0.95,
            gape: 0.05,
            charge_speed: 7.8,
            strike_reach: 2.4,
            threaten_seconds: 1.0,
            strike_cooldown: 2.8,
            senses: SpeciesSenses::ankylosaurus(),
            temperament: behaviour::Temperament::Benign,
            neck_rise: 0.25,
            ornaments: vec![
                body::Ornament::Plates {
                    count: 8,
                    height: 0.32,
                },
                body::Ornament::TailClub { radius: 0.45 },
            ],
            group: [1, 2],
            island_weight: 0.8,
            coat: None,
            upright: 0.0,
            rear: 0.0,
        }
    }

    /// **Pachycephalosaurus** — the dome-head: small, sharp-sensed, and
    /// quick to run from a shot. The dome is the whole silhouette at range.
    pub fn pachycephalosaurus() -> Self {
        Self {
            name: "Pachycephalosaurus".into(),
            body_length: 1.5,
            body_radius: 0.42,
            neck_length: 0.6,
            head_length: 0.55,
            tail_length: 1.9,
            leg_length: 1.2,
            walk_speed: 1.3,
            stride_rate: 0.95,
            stride_swing: 0.45,
            tail_sway: 0.10,
            head_bob: 0.09,
            foreleg_length: 0.4,
            gape: 0.05,
            charge_speed: 9.0,
            strike_reach: 1.2,
            threaten_seconds: 0.8,
            strike_cooldown: 2.0,
            senses: SpeciesSenses::pachycephalosaurus(),
            temperament: behaviour::Temperament::Benign,
            neck_rise: 0.42,
            ornaments: vec![body::Ornament::Dome { radius: 0.26 }],
            group: [2, 4],
            island_weight: 0.9,
            coat: None,
            upright: 0.0,
            rear: 0.0,
        }
    }

    /// **Brachiosaurus** — the long-necked giant, an ambient animal in the
    /// originals and a sight here: over twenty metres nose to tail and its
    /// head higher than the palms. Rare on an island, never in a crowd.
    pub fn brachiosaurus() -> Self {
        Self {
            name: "Brachiosaurus".into(),
            body_length: 6.0,
            body_radius: 1.6,
            neck_length: 8.5,
            head_length: 1.0,
            tail_length: 7.0,
            leg_length: 3.6,
            walk_speed: 1.2,
            stride_rate: 0.32,
            stride_swing: 0.22,
            tail_sway: 0.08,
            head_bob: 0.02,
            // Front legs as long as the back: a quadruped, standing tall.
            foreleg_length: 3.6,
            gape: 0.04,
            charge_speed: 7.6,
            strike_reach: 4.5,
            threaten_seconds: 1.4,
            strike_cooldown: 3.5,
            senses: SpeciesSenses::brachiosaurus(),
            temperament: behaviour::Temperament::Benign,
            neck_rise: 1.0,
            ornaments: Vec::new(),
            group: [1, 3],
            island_weight: 0.35,
            coat: None,
            upright: 0.0,
            rear: 0.0,
        }
    }

    /// **Chasmosaurus** — the other ceratopsian, and the hard end of
    /// DESIGN.md's herbivore ordering ("Stegosaurus ... Triceratops,
    /// Chasmosaurus"). Built 2026-12-17 with the ambient life, Andrew's pick.
    ///
    /// Half a Triceratops's length, with its long shield swept back over the
    /// neck in place of the round frill, a short nose horn and stubs over the
    /// eyes: the frill is the animal at range, as the three horns are a
    /// Triceratops. What makes it the hardest herbivore is the numbers, not a
    /// rule: the sharpest all-round senses of any plant-eater on the island,
    /// and fast enough to outrun the Allosaurus and the Ceratosaurus but not
    /// the Spinosaurus, the Tyrannosaurus or a raptor pack. Over the
    /// polar-bear line, so two darts, and it fights back when wounded and it
    /// can see you, as every ceratopsian here does.
    pub fn chasmosaurus() -> Self {
        Self {
            name: "Chasmosaurus".into(),
            body_length: 2.0,
            body_radius: 0.62,
            neck_length: 0.45,
            head_length: 1.2,
            tail_length: 1.5,
            leg_length: 1.05,
            walk_speed: 1.2,
            stride_rate: 0.8,
            stride_swing: 0.36,
            tail_sway: 0.10,
            head_bob: 0.05,
            // On four legs, like the Triceratops.
            foreleg_length: 0.95,
            gape: 0.05,
            // Over the Allosaurus's 9.5 and the Ceratosaurus's 10, under the
            // Spinosaurus's 10.5.
            charge_speed: 10.2,
            strike_reach: 2.2,
            threaten_seconds: 0.8,
            strike_cooldown: 2.4,
            senses: SpeciesSenses::chasmosaurus(),
            temperament: behaviour::Temperament::Benign,
            neck_rise: 0.42,
            ornaments: vec![
                body::Ornament::NoseHorn { length: 0.16 },
                body::Ornament::BrowHorns { length: 0.22 },
                body::Ornament::LongFrill {
                    length: 1.25,
                    width: 1.2,
                },
            ],
            group: [3, 5],
            island_weight: 0.8,
            coat: None,
            upright: 0.0,
            rear: 0.0,
        }
    }
}

impl Species {
    /// Every species a glacier island can carry. Andrew, 2026-12-11, chose
    /// **period-correct** animals over the source game's list, seven of which
    /// lived tens of millions of years before any ice age: the Late
    /// Pleistocene mammoth steppe, from the research recorded in DESIGN.md
    /// under "Glacier". The Yeti is the one declared cryptid, and the one
    /// animal that stands upright (2026-12-14).
    pub fn glacier_pool() -> Vec<Species> {
        vec![
            Self::dire_wolf(),
            Self::smilodon(),
            Self::cave_lion(),
            Self::short_faced_bear(),
            Self::yeti(),
            Self::woolly_mammoth(),
            Self::woolly_rhinoceros(),
            Self::megaloceros(),
            Self::steppe_bison(),
            Self::wild_horse(),
            Self::reindeer(),
            Self::muskox(),
            Self::cave_bear(),
            Self::wild_boar(),
            Self::elasmotherium(),
        ]
    }

    /// The pool for a kind of island. Both dinosaur islands roll from the
    /// one pool (Andrew, 2026-12-17: "same dinosaurs, new landscape").
    pub fn pool_for(biome: crate::world::heightfield::Biome) -> Vec<Species> {
        match biome {
            crate::world::heightfield::Biome::Tropical
            | crate::world::heightfield::Biome::Badlands => Self::island_pool(),
            crate::world::heightfield::Biome::Glacier => Self::glacier_pool(),
        }
    }

    /// What every mammal shares before its own numbers: four legs, a short
    /// neck carried low, a quick stride, and a coat. A predator gapes, as
    /// every predator here does.
    fn mammal(name: &str, temperament: behaviour::Temperament, coat: [f32; 3]) -> Self {
        let dangerous = temperament == behaviour::Temperament::Dangerous;
        Self {
            name: name.into(),
            body_length: 1.5,
            body_radius: 0.4,
            neck_length: 0.4,
            head_length: 0.45,
            tail_length: 0.4,
            leg_length: 1.0,
            walk_speed: 1.3,
            stride_rate: 1.1,
            stride_swing: 0.48,
            tail_sway: 0.12,
            head_bob: 0.05,
            foreleg_length: 1.0,
            gape: if dangerous { 0.45 } else { 0.04 },
            senses: SpeciesSenses::default(),
            charge_speed: 12.0,
            strike_reach: 1.4,
            threaten_seconds: 0.8,
            strike_cooldown: 1.6,
            temperament,
            neck_rise: 0.30,
            ornaments: Vec::new(),
            group: [1, 1],
            island_weight: 1.0,
            coat: Some(coat),
            upright: 0.0,
            rear: 0.0,
        }
    }

    /// **Dire wolf** — the commonest predator of its age by far (over four
    /// thousand at La Brea alone), and a pack hunter: three to five, faster
    /// than anything it hunts but the horse and the reindeer.
    pub fn dire_wolf() -> Self {
        Self {
            body_length: 0.9,
            body_radius: 0.22,
            neck_length: 0.3,
            head_length: 0.3,
            tail_length: 0.5,
            leg_length: 0.8,
            foreleg_length: 0.8,
            stride_rate: 1.6,
            charge_speed: 15.0,
            strike_reach: 1.0,
            threaten_seconds: 0.6,
            strike_cooldown: 1.0,
            senses: SpeciesSenses {
                sight_range: 130.0,
                sight_cone: 200.0,
                scent_sensitivity: 2.0,
                hearing_sensitivity: 1.8,
            },
            ornaments: vec![body::Ornament::Ears { size: 0.12 }],
            group: [3, 5],
            ..Self::mammal(
                "Dire wolf",
                behaviour::Temperament::Dangerous,
                [0.55, 0.50, 0.44],
            )
        }
    }

    /// **Smilodon** — the sabre-tooth: a heavy ambush cat, short-tailed,
    /// with canines you can see before you can see much else.
    pub fn smilodon() -> Self {
        Self {
            body_length: 1.2,
            body_radius: 0.36,
            neck_length: 0.3,
            head_length: 0.35,
            tail_length: 0.3,
            leg_length: 0.85,
            foreleg_length: 0.85,
            gape: 0.75,
            charge_speed: 13.0,
            strike_reach: 1.2,
            threaten_seconds: 0.7,
            strike_cooldown: 1.4,
            senses: SpeciesSenses {
                sight_range: 140.0,
                sight_cone: 160.0,
                scent_sensitivity: 1.3,
                hearing_sensitivity: 1.4,
            },
            ornaments: vec![
                body::Ornament::SabreTeeth { length: 0.28 },
                body::Ornament::Ears { size: 0.08 },
            ],
            group: [1, 2],
            island_weight: 0.8,
            ..Self::mammal(
                "Smilodon",
                behaviour::Temperament::Dangerous,
                [0.72, 0.58, 0.38],
            )
        }
    }

    /// **Cave lion** — a maneless lion bigger than today's, alone or in a
    /// pair, hunting the reindeer.
    pub fn cave_lion() -> Self {
        Self {
            body_length: 1.4,
            body_radius: 0.38,
            neck_length: 0.35,
            head_length: 0.4,
            tail_length: 0.9,
            leg_length: 0.95,
            foreleg_length: 0.95,
            charge_speed: 14.0,
            strike_reach: 1.3,
            threaten_seconds: 0.8,
            senses: SpeciesSenses {
                sight_range: 150.0,
                sight_cone: 160.0,
                scent_sensitivity: 1.2,
                hearing_sensitivity: 1.3,
            },
            ornaments: vec![body::Ornament::Ears { size: 0.08 }],
            group: [1, 2],
            island_weight: 0.5,
            ..Self::mammal(
                "Cave lion",
                behaviour::Temperament::Dangerous,
                [0.78, 0.70, 0.55],
            )
        }
    }

    /// **Short-faced bear** — long-legged, short-faced and huge, the bear
    /// that hunted: rare, alone, with a nose for a carcass across a valley.
    pub fn short_faced_bear() -> Self {
        Self {
            body_length: 1.75,
            body_radius: 0.6,
            neck_length: 0.4,
            head_length: 0.5,
            tail_length: 0.15,
            leg_length: 1.5,
            foreleg_length: 1.55,
            stride_rate: 0.9,
            gape: 0.40,
            charge_speed: 12.0,
            strike_reach: 1.6,
            threaten_seconds: 1.0,
            strike_cooldown: 2.0,
            senses: SpeciesSenses {
                sight_range: 110.0,
                sight_cone: 170.0,
                scent_sensitivity: 2.2,
                hearing_sensitivity: 1.3,
            },
            ornaments: vec![body::Ornament::Ears { size: 0.10 }],
            island_weight: 0.4,
            // Stands up on its hind legs to warn: the upright plan, used
            // for a moment.
            rear: 1.35,
            ..Self::mammal(
                "Short-faced bear",
                behaviour::Temperament::Dangerous,
                [0.35, 0.26, 0.18],
            )
        }
    }

    /// **Woolly mammoth** — the animal the whole biome is named for: tusks,
    /// trunk, the hump and the shag, in matriarchal families. The one large
    /// animal here the player can outrun.
    pub fn woolly_mammoth() -> Self {
        Self {
            body_length: 3.6,
            body_radius: 1.3,
            neck_length: 0.6,
            head_length: 1.2,
            tail_length: 0.9,
            leg_length: 2.0,
            foreleg_length: 2.0,
            walk_speed: 1.1,
            stride_rate: 0.5,
            stride_swing: 0.30,
            head_bob: 0.03,
            charge_speed: 7.4,
            strike_reach: 2.6,
            threaten_seconds: 1.2,
            strike_cooldown: 2.8,
            senses: SpeciesSenses {
                sight_range: 90.0,
                sight_cone: 260.0,
                scent_sensitivity: 1.8,
                hearing_sensitivity: 1.6,
            },
            neck_rise: 0.15,
            ornaments: vec![
                body::Ornament::Tusks { length: 2.2 },
                body::Ornament::Trunk { length: 1.6 },
                body::Ornament::Hump { height: 0.5 },
                body::Ornament::Shag { length: 0.9 },
                body::Ornament::Ears { size: 0.2 },
            ],
            group: [3, 5],
            ..Self::mammal(
                "Woolly mammoth",
                behaviour::Temperament::Benign,
                [0.42, 0.30, 0.20],
            )
        }
    }

    /// **Woolly rhinoceros** — low and long, a great forward horn and a
    /// small one behind it, alone or in twos.
    pub fn woolly_rhinoceros() -> Self {
        Self {
            body_length: 2.0,
            body_radius: 0.75,
            neck_length: 0.4,
            head_length: 0.75,
            tail_length: 0.35,
            leg_length: 1.0,
            foreleg_length: 1.0,
            stride_rate: 0.8,
            charge_speed: 11.0,
            strike_reach: 1.8,
            threaten_seconds: 1.0,
            strike_cooldown: 2.4,
            senses: SpeciesSenses {
                sight_range: 60.0,
                sight_cone: 250.0,
                scent_sensitivity: 1.7,
                hearing_sensitivity: 1.6,
            },
            neck_rise: 0.05,
            ornaments: vec![
                body::Ornament::NoseHorn { length: 0.9 },
                body::Ornament::ForeheadHorn { length: 0.35 },
                body::Ornament::Hump { height: 0.25 },
                body::Ornament::Shag { length: 0.4 },
                body::Ornament::Ears { size: 0.12 },
            ],
            group: [1, 2],
            island_weight: 0.7,
            ..Self::mammal(
                "Woolly rhinoceros",
                behaviour::Temperament::Benign,
                [0.48, 0.38, 0.27],
            )
        }
    }

    /// **Megaloceros** — the giant deer, antlers three metres across; built
    /// to run.
    pub fn megaloceros() -> Self {
        Self {
            body_length: 1.6,
            body_radius: 0.45,
            neck_length: 0.7,
            head_length: 0.5,
            tail_length: 0.2,
            leg_length: 1.3,
            foreleg_length: 1.3,
            charge_speed: 15.0,
            strike_reach: 1.6,
            senses: SpeciesSenses {
                sight_range: 140.0,
                sight_cone: 290.0,
                scent_sensitivity: 1.5,
                hearing_sensitivity: 1.6,
            },
            neck_rise: 0.6,
            ornaments: vec![
                body::Ornament::Antlers { span: 3.0 },
                body::Ornament::Hump { height: 0.2 },
                body::Ornament::Ears { size: 0.1 },
            ],
            group: [3, 6],
            island_weight: 0.8,
            ..Self::mammal(
                "Megaloceros",
                behaviour::Temperament::Benign,
                [0.55, 0.42, 0.30],
            )
        }
    }

    /// **Steppe bison** — the steppe's commonest grazer: the hump, the
    /// horns, the shag, in herds.
    pub fn steppe_bison() -> Self {
        Self {
            body_length: 1.9,
            body_radius: 0.62,
            neck_length: 0.4,
            head_length: 0.6,
            tail_length: 0.4,
            leg_length: 1.05,
            foreleg_length: 1.1,
            charge_speed: 14.0,
            strike_reach: 1.6,
            senses: SpeciesSenses {
                sight_range: 110.0,
                sight_cone: 280.0,
                scent_sensitivity: 1.6,
                hearing_sensitivity: 1.5,
            },
            neck_rise: 0.10,
            ornaments: vec![
                body::Ornament::CurvedHorns { length: 0.6 },
                body::Ornament::Hump { height: 0.5 },
                body::Ornament::Shag { length: 0.5 },
                body::Ornament::Ears { size: 0.08 },
            ],
            group: [3, 6],
            ..Self::mammal(
                "Steppe bison",
                behaviour::Temperament::Benign,
                [0.36, 0.25, 0.17],
            )
        }
    }

    /// **Wild horse** — dun, upright-maned, in family bands; nearly the
    /// fastest thing on the island.
    pub fn wild_horse() -> Self {
        Self {
            body_length: 1.3,
            body_radius: 0.38,
            neck_length: 0.75,
            head_length: 0.55,
            tail_length: 0.6,
            leg_length: 1.2,
            foreleg_length: 1.2,
            charge_speed: 16.0,
            strike_reach: 1.6,
            senses: SpeciesSenses {
                sight_range: 150.0,
                sight_cone: 300.0,
                scent_sensitivity: 1.4,
                hearing_sensitivity: 1.7,
            },
            neck_rise: 0.75,
            ornaments: vec![body::Ornament::Ears { size: 0.12 }],
            group: [3, 6],
            ..Self::mammal(
                "Wild horse",
                behaviour::Temperament::Benign,
                [0.66, 0.52, 0.34],
            )
        }
    }

    /// **Reindeer** — small, pale, antlered and the fastest runner here.
    pub fn reindeer() -> Self {
        Self {
            body_length: 1.1,
            body_radius: 0.32,
            neck_length: 0.45,
            head_length: 0.4,
            tail_length: 0.15,
            leg_length: 0.95,
            foreleg_length: 0.95,
            charge_speed: 17.0,
            strike_reach: 1.2,
            senses: SpeciesSenses {
                sight_range: 140.0,
                sight_cone: 300.0,
                scent_sensitivity: 1.6,
                hearing_sensitivity: 1.5,
            },
            neck_rise: 0.55,
            ornaments: vec![
                body::Ornament::Antlers { span: 1.1 },
                body::Ornament::Ears { size: 0.09 },
            ],
            group: [4, 6],
            island_weight: 0.8,
            ..Self::mammal(
                "Reindeer",
                behaviour::Temperament::Benign,
                [0.62, 0.58, 0.52],
            )
        }
    }

    /// **Muskox** — low, dark and shaggy to the ground, horns curled down
    /// over the cheeks.
    pub fn muskox() -> Self {
        Self {
            body_length: 1.4,
            body_radius: 0.55,
            neck_length: 0.3,
            head_length: 0.55,
            tail_length: 0.15,
            leg_length: 0.75,
            foreleg_length: 0.75,
            charge_speed: 13.0,
            strike_reach: 1.4,
            senses: SpeciesSenses {
                sight_range: 100.0,
                sight_cone: 270.0,
                scent_sensitivity: 1.5,
                hearing_sensitivity: 1.4,
            },
            neck_rise: 0.05,
            ornaments: vec![
                body::Ornament::CurvedHorns { length: 0.45 },
                body::Ornament::Hump { height: 0.25 },
                body::Ornament::Shag { length: 0.7 },
            ],
            group: [3, 6],
            island_weight: 0.6,
            ..Self::mammal("Muskox", behaviour::Temperament::Benign, [0.28, 0.22, 0.17])
        }
    }

    /// **Yeti** — DESIGN.md's bonus animal on the glacier and the hardest
    /// hunt in the setting: a declared cryptid rather than an extinct
    /// species, so its numbers are ours. About 2.7 m standing, upright on
    /// two legs with long arms hanging, white, rare, alone — and sharper of
    /// eye, nose and ear than anything else on the ice.
    pub fn yeti() -> Self {
        Self {
            // Hip to shoulder, standing up: most of its height.
            body_length: 1.6,
            body_radius: 0.6,
            neck_length: 0.3,
            head_length: 0.42,
            // A stub, pointing down from the hips.
            tail_length: 0.12,
            leg_length: 1.7,
            // Long arms, hanging: the ape's silhouette.
            foreleg_length: 1.7,
            walk_speed: 1.2,
            stride_rate: 0.9,
            stride_swing: 0.42,
            tail_sway: 0.02,
            head_bob: 0.04,
            gape: 0.40,
            charge_speed: 10.5,
            strike_reach: 1.5,
            threaten_seconds: 1.1,
            strike_cooldown: 1.6,
            senses: SpeciesSenses {
                sight_range: 160.0,
                sight_cone: 190.0,
                scent_sensitivity: 2.2,
                hearing_sensitivity: 2.0,
            },
            // The head carried level on a short neck, looking ahead.
            neck_rise: 0.15,
            group: [1, 1],
            // A sight, not a fixture.
            island_weight: 0.25,
            // Nearly vertical, leaning a little into the walk.
            upright: 1.42,
            // And straightens to its full height to warn.
            rear: 0.12,
            ..Self::mammal(
                "Yeti",
                behaviour::Temperament::Dangerous,
                [0.88, 0.88, 0.86],
            )
        }
    }

    /// **Cave bear** — mostly a plant-eater, and so benign; a wounded one
    /// that can see you is another matter, as with anything this big.
    pub fn cave_bear() -> Self {
        Self {
            body_length: 2.2,
            body_radius: 0.6,
            neck_length: 0.35,
            head_length: 0.5,
            tail_length: 0.15,
            leg_length: 1.1,
            foreleg_length: 1.15,
            stride_rate: 0.9,
            charge_speed: 11.0,
            strike_reach: 1.4,
            threaten_seconds: 1.0,
            rear: 1.35,
            senses: SpeciesSenses {
                sight_range: 80.0,
                sight_cone: 220.0,
                scent_sensitivity: 2.0,
                hearing_sensitivity: 1.4,
            },
            ornaments: vec![body::Ornament::Ears { size: 0.1 }],
            island_weight: 0.5,
            ..Self::mammal(
                "Cave bear",
                behaviour::Temperament::Benign,
                [0.40, 0.30, 0.22],
            )
        }
    }

    /// **Wild boar** — small, wedge-headed and tusked, in sounders.
    pub fn wild_boar() -> Self {
        Self {
            body_length: 0.9,
            body_radius: 0.3,
            neck_length: 0.25,
            head_length: 0.45,
            tail_length: 0.2,
            leg_length: 0.55,
            foreleg_length: 0.55,
            stride_rate: 1.5,
            charge_speed: 11.0,
            strike_reach: 0.9,
            senses: SpeciesSenses {
                sight_range: 60.0,
                sight_cone: 260.0,
                scent_sensitivity: 2.0,
                hearing_sensitivity: 1.6,
            },
            neck_rise: 0.0,
            ornaments: vec![
                body::Ornament::Tusks { length: 0.2 },
                body::Ornament::Hump { height: 0.12 },
                body::Ornament::Ears { size: 0.08 },
            ],
            group: [2, 5],
            island_weight: 0.8,
            ..Self::mammal(
                "Wild boar",
                behaviour::Temperament::Benign,
                [0.30, 0.25, 0.20],
            )
        }
    }

    /// **Elasmotherium** — the "Siberian unicorn": a rhinoceros the size of
    /// a mammoth's calf with one great horn on its forehead. Rare.
    pub fn elasmotherium() -> Self {
        Self {
            body_length: 2.6,
            body_radius: 0.85,
            neck_length: 0.5,
            head_length: 0.9,
            tail_length: 0.5,
            leg_length: 1.3,
            foreleg_length: 1.35,
            stride_rate: 0.7,
            charge_speed: 10.0,
            strike_reach: 2.0,
            threaten_seconds: 1.0,
            strike_cooldown: 2.6,
            senses: SpeciesSenses {
                sight_range: 70.0,
                sight_cone: 250.0,
                scent_sensitivity: 1.9,
                hearing_sensitivity: 1.5,
            },
            neck_rise: 0.05,
            ornaments: vec![
                body::Ornament::ForeheadHorn { length: 1.5 },
                body::Ornament::Hump { height: 0.35 },
                body::Ornament::Shag { length: 0.4 },
            ],
            group: [1, 2],
            island_weight: 0.4,
            ..Self::mammal(
                "Elasmotherium",
                behaviour::Temperament::Benign,
                [0.40, 0.33, 0.26],
            )
        }
    }
}

impl Default for Species {
    fn default() -> Self {
        Self::allosaurus()
    }
}

/// The island's population: which species, and how many of each.
///
/// The counts are DESIGN.md's, settled long before this: **2-5 dangerous and
/// 10-20 benign**, so 25 is the worst case a map ever carries. The sliders go
/// past it on purpose, to find where the frame budget actually breaks.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreatureParams {
    /// Which species the island carries and how many of each, in spawn order.
    ///
    /// A **list rather than a dangerous/benign pair**, at Andrew's direction
    /// on 2026-12-03: "once we add additional animals we can have different
    /// species of carnivores and herbivores mixed just like a normal
    /// environment. you might have stegasaours and triceratops plus a couple
    /// trexes and a few allosauruses. Mix and match."
    ///
    /// The pair version was a halfway house that read as a design statement it
    /// was not — that an island has one predator and one prey. Nothing in the
    /// behaviour, predation or perception rules ever assumed that; they all
    /// read each animal's own [`Species`], so a roster of six works today with
    /// no further change. What the pair *did* assume is that two sliders are
    /// enough, which stops being true the moment there is a third animal.
    pub roster: Vec<Population>,
    pub enabled: bool,
    /// Roll a fresh mix of species for every island, from
    /// [`Species::island_pool`] — Andrew, 2026-12-11: with twelve species
    /// no island carries all of them, so islands differ and the frame budget
    /// holds. Off in the self-tests, which want the animals they name, and
    /// whenever the roster is pinned by hand.
    pub roll: bool,
}

/// One entry on the island's roster: a species and how many to place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Population {
    pub species: Species,
    pub count: usize,
}

impl Default for CreatureParams {
    fn default() -> Self {
        // Andrew's own example, as close as the four species that exist allow:
        // "a couple trexes and a few allosauruses" against "stegasaours and
        // triceratops". 18 animals, which is 3 dangerous and 15 benign and
        // therefore inside DESIGN.md's settled 2-5 and 10-20.
        Self {
            roster: vec![
                Population {
                    species: Species::allosaurus(),
                    count: 3,
                },
                Population {
                    species: Species::tyrannosaurus(),
                    count: 1,
                },
                Population {
                    species: Species::stegosaurus(),
                    count: 9,
                },
                Population {
                    species: Species::triceratops(),
                    count: 5,
                },
            ],
            enabled: true,
            roll: true,
        }
    }
}

/// The share of an island's dangerous animals, and of its benign ones, that
/// a roll aims for: DESIGN.md's settled 2-5 and 10-20.
const ROLL_DANGEROUS: [usize; 2] = [3, 5];
const ROLL_BENIGN: [usize; 2] = [12, 18];

/// An island's population, rolled from `pool` for island `seed`.
///
/// Two or three predator species and three or four prey species, picked by
/// [`Species::island_weight`] without repeats, then given whole groups —
/// a raptor pack is two to four or nothing — until the island holds
/// DESIGN.md's 2-5 dangerous and 10-20 benign. Hashed from the seed, so the
/// same island always has the same animals.
pub fn roll_roster(pool: &[Species], seed: u32) -> Vec<Population> {
    let roll = |salt: u32| unit(hash3(seed, salt, 0x5EED_F00D));
    let mut roster = Vec::new();
    for (temperament, kinds, [low, high], salt) in [
        (
            behaviour::Temperament::Dangerous,
            2 + (roll(1) > 0.5) as usize,
            ROLL_DANGEROUS,
            100,
        ),
        (
            behaviour::Temperament::Benign,
            3 + (roll(2) > 0.5) as usize,
            ROLL_BENIGN,
            200,
        ),
    ] {
        let mut candidates: Vec<&Species> = pool
            .iter()
            .filter(|it| it.temperament == temperament)
            .collect();
        let mut picked: Vec<&Species> = Vec::new();
        while picked.len() < kinds && !candidates.is_empty() {
            let total: f32 = candidates.iter().map(|it| it.island_weight.max(0.0)).sum();
            let mut aim = roll(salt + picked.len() as u32) * total;
            let mut at = candidates.len() - 1;
            for (i, it) in candidates.iter().enumerate() {
                aim -= it.island_weight.max(0.0);
                if aim <= 0.0 {
                    at = i;
                    break;
                }
            }
            picked.push(candidates.remove(at));
        }
        let target = low + (roll(salt + 50) * (high - low + 1) as f32) as usize;
        let target = target.min(high);
        // One group of each first, so every species picked is on the island,
        // then more groups, each to a species drawn by `island_weight`, while
        // there is room for a whole one. Weighted rather than round-robin
        // (2026-12-14): taking turns gave a rare Spinosaurus as many extra
        // animals as a common Allosaurus, so the rare one could end up with
        // a large share of the island.
        let mut counts = vec![0usize; picked.len()];
        let mut placed = 0usize;
        let mut turn = 0u32;
        let group = |species: &Species, turn: u32| {
            let [few, many] = species.group;
            let (few, many) = (few.max(1) as usize, many.max(few).max(1) as usize);
            few + (roll(salt + 1000 + turn) * (many - few + 1) as f32) as usize
        };
        for (i, species) in picked.iter().enumerate() {
            // Never below the species' smallest group: a raptor pack is two
            // to four, not one.
            let few = species.group[0].max(1) as usize;
            let size = group(species, turn).min(target.saturating_sub(placed).max(few));
            counts[i] += size;
            placed += size;
            turn += 1;
        }
        let mut stalled = 0;
        while placed < target && stalled < picked.len() * 2 {
            let total: f32 = picked.iter().map(|it| it.island_weight.max(0.0)).sum();
            let mut aim = roll(salt + 3000 + turn) * total;
            let mut i = picked.len() - 1;
            for (k, it) in picked.iter().enumerate() {
                aim -= it.island_weight.max(0.0);
                if aim <= 0.0 {
                    i = k;
                    break;
                }
            }
            let size = group(picked[i], turn);
            turn += 1;
            if placed + size <= high {
                counts[i] += size;
                placed += size;
                stalled = 0;
            } else {
                stalled += 1;
            }
        }
        // Whole groups can overshoot DESIGN.md's ceiling; take the excess off
        // the biggest, never below a group.
        while placed > high {
            let Some(i) = (0..picked.len())
                .filter(|&i| counts[i] > picked[i].group[0].max(1) as usize)
                .max_by_key(|&i| counts[i])
            else {
                break;
            };
            counts[i] -= 1;
            placed -= 1;
        }
        for (species, count) in picked.into_iter().zip(counts) {
            roster.push(Population {
                species: species.clone(),
                count,
            });
        }
    }
    roster
}

/// The species a named trophy hunt was set out for, chosen in the hub.
/// Andrew, 2026-12-14: picking a species "replaces the random pick", and "at
/// least one is guaranteed to spawn". `None` — a random quarry, an "any
/// animal" hunt, a survival hunt — rolls the island exactly as before.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct ChosenQuarry(pub Option<String>);

/// DESIGN.md's counts for one island, "2–5 dangerous creatures and 10–20
/// benign", which a guaranteed quarry must not break.
const DESIGN_DANGEROUS: [usize; 2] = [2, 5];
const DESIGN_BENIGN: [usize; 2] = [10, 20];

/// [`roll_roster`], with `quarry` guaranteed a place on the island.
///
/// The roll is made as usual. If it already holds the quarry, that is the
/// island; if not, the quarry **takes the place of one species of its own
/// temperament** rather than being added on top, so the island still holds
/// 2–5 dangerous and 10–20 benign animals, in whole groups. Either way the
/// quarry is moved to the front of the roster, so its groups are placed
/// first, while the island has the most room. A quarry that cannot live in
/// `pool` (the hub never offers one) leaves the roll alone.
pub fn roll_roster_with(pool: &[Species], seed: u32, quarry: Option<&str>) -> Vec<Population> {
    let mut roster = roll_roster(pool, seed);
    let Some(name) = quarry else {
        return roster;
    };
    let Some(wanted) = pool.iter().find(|it| it.name == name) else {
        warn!("Creatures: the chosen quarry {name} cannot live on this island; rolled without it");
        return roster;
    };
    let at = match roster
        .iter()
        .position(|it| it.species.name == name && it.count > 0)
    {
        Some(at) => at,
        None => swap_in(&mut roster, wanted, seed),
    };
    let entry = roster.remove(at);
    roster.insert(0, entry);
    roster
}

/// Put `wanted` on the island in place of one species of its temperament,
/// keeping DESIGN.md's counts. Returns where it went.
fn swap_in(roster: &mut Vec<Population>, wanted: &Species, seed: u32) -> usize {
    let [low, high] = if wanted.temperament == behaviour::Temperament::Dangerous {
        DESIGN_DANGEROUS
    } else {
        DESIGN_BENIGN
    };
    let few = wanted.group[0].max(1) as usize;
    let many = (wanted.group[1] as usize).max(few);
    let same: Vec<usize> = (0..roster.len())
        .filter(|&i| roster[i].species.temperament == wanted.temperament)
        .collect();
    if same.is_empty() {
        roster.push(Population {
            species: wanted.clone(),
            count: few.max(low).min(many.max(few)),
        });
        return roster.len() - 1;
    }
    let total: usize = same.iter().map(|&i| roster[i].count).sum();
    // Which one gives way is rolled from the seed, so the same island with
    // the same quarry is the same island.
    let start = (unit(hash3(seed, 0x0A44_7777, 7)) * same.len() as f32) as usize;
    let order: Vec<usize> = (0..same.len())
        .map(|k| same[(start + k) % same.len()])
        .collect();
    // First choice: a species whose place a whole group of the quarry can
    // take with the counts still inside DESIGN.md's.
    let fits = order.iter().find_map(|&i| {
        let others = total - roster[i].count;
        let lo = few.max(low.saturating_sub(others));
        let hi = many.min(high.saturating_sub(others));
        (lo <= hi).then(|| (i, roster[i].count.clamp(lo, hi)))
    });
    if let Some((i, count)) = fits {
        roster[i] = Population {
            species: wanted.clone(),
            count,
        };
        return i;
    }
    // Otherwise the quarry's smallest group goes in, and the others give or
    // take whole animals — never below their own smallest group — until the
    // counts are DESIGN.md's again.
    let i = order[0];
    roster[i] = Population {
        species: wanted.clone(),
        count: few,
    };
    let sum = |roster: &[Population]| same.iter().map(|&k| roster[k].count).sum::<usize>();
    while sum(roster) > high {
        let Some(k) = same
            .iter()
            .copied()
            .filter(|&k| k != i && roster[k].count > roster[k].species.group[0].max(1) as usize)
            .max_by_key(|&k| roster[k].count)
        else {
            break;
        };
        roster[k].count -= 1;
    }
    while sum(roster) < low {
        let Some(k) = same
            .iter()
            .copied()
            .filter(|&k| roster[k].count < (roster[k].species.group[1] as usize).max(1))
            .min_by_key(|&k| roster[k].count)
        else {
            break;
        };
        roster[k].count += 1;
    }
    i
}

/// The parts of [`CreatureParams`] that are baked into meshes and placement,
/// and therefore need the herd respawned when they change.
///
/// Everything *not* in here — the senses, the temperament, the gait numbers —
/// is read live and must not trigger a respawn. That distinction was missing
/// when senses and temperament were added to `CreatureParams`, and the symptom
/// was unpleasant: nudging a sight-range slider teleported all 25 animals back
/// to fresh positions, and `--behaviour-test` lost the animal it was testing
/// the moment it flipped the temperament.
///
/// It is the same live-versus-structural split the dev panel already makes for
/// the world; this is it applied one level down.
#[derive(Clone, PartialEq, Debug)]
pub struct HerdShape {
    enabled: bool,
    /// One entry per roster slot: how many, and the dimensions baked into
    /// their meshes. Adding, removing or reordering a species changes this and
    /// therefore respawns, which is correct — the slots are what
    /// [`SpeciesSlot`] indexes.
    slots: Vec<(usize, SpeciesShape)>,
}

/// One species' mesh-relevant dimensions.
#[derive(Clone, PartialEq, Debug)]
struct SpeciesShape {
    body_length: f32,
    body_radius: f32,
    neck_length: f32,
    head_length: f32,
    tail_length: f32,
    leg_length: f32,
    foreleg_length: f32,
    gape: f32,
    neck_rise: f32,
    /// The rest pitch is baked into every joint's rest pose.
    upright: f32,
    ornaments: Vec<body::Ornament>,
    /// The fur, or none: changes how the mesh is painted.
    coat: Option<[f32; 3]>,
    /// Whether it wears teeth. Read off the temperament, so flipping a
    /// species' temperament in the panel respawns it with or without them —
    /// the one live setting that changes the mesh, because the look of a
    /// carnivore is the readability rule. `--behaviour-test` flips the
    /// component, not this, and so never respawns.
    toothed: bool,
}

/// Damage a bite does at the shortest body length that bites at all, and at
/// the length where a bite is simply fatal.
///
/// Andrew, 2026-12-03: "big ones kill, small ones maim." Scaled on **body
/// length**, which is the same thing hits-to-down is derived from and for the
/// same reason DESIGN.md gives — mass scales as the cube and would put every
/// huntable animal in one bracket.
///
/// Squared rather than linear, because linear cannot do what the rule asks: to
/// reach 100 at twelve metres while leaving a two-metre raptor at thirty, a
/// straight line has to pass through negative damage. The curve makes the top
/// end steep, which is where the drama is.
const BITE_AT_SHORTEST: f32 = 30.0;
const BITE_AT_FATAL: f32 = 100.0;
/// Body length, in metres, at which a single bite kills an unhurt player
/// outright. A Tyrannosaur and a Spinosaurus are both past it; an Allosaurus
/// is not, quite.
const FATAL_BITE_LENGTH: f32 = 11.0;

/// The length breakpoints in DESIGN.md's hits-to-down table, as metres nose to
/// tail. "Polar bear" and "elephant" are the table's own landmarks; this is
/// what they are in the units the creatures are actually described in.
const POLAR_BEAR_LENGTH: f32 = 2.5;
const ELEPHANT_LENGTH: f32 = 6.0;
/// The largest creature the game will carry, which is what the table's top end
/// is pinned to. A Spinosaurus.
const LARGEST_LENGTH: f32 = 15.0;
/// Damage one lethal round does.
///
/// The conversion between DESIGN.md's hits-to-down table and a health pool in
/// points, and therefore the single number that ties the player's weapons to
/// the animals' teeth. 100 so that one round is one "hit" and the table reads
/// directly as hundreds of health.
pub const LETHAL_ROUND: f32 = 100.0;

/// An animal that is down: killed, or tranquilised and captured. It stays
/// where it fell, on its side, for the rest of the session.
///
/// DESIGN.md: "a tranquilised animal stays down for the rest of the session",
/// and a kill leaves a carcass — "a place the player can learn". Both used to
/// be invisible: a kill despawned the animal, leaving a carcass that was only
/// a position in a predator's memory. A body on the ground is the cheapest
/// readable version of that information, and the island not refilling becomes
/// something the player can *see*.
#[derive(Component, Clone, Copy, Debug)]
pub struct Body {
    pub captured: bool,
    /// A predator has made this its carcass. A predator's own kill is claimed
    /// from the moment it dies; one the *player* leaves lies unclaimed until a
    /// predator smells it — see [`behaviour::smell_carcasses`]. Andrew,
    /// 2026-12-04: kills attract predators, captures do not.
    pub claimed: bool,
}

/// Take an animal out of the living: no more deciding, sensing, calling or
/// walking, and lay it down where it is.
///
/// Removing [`Creature`] is what takes it out of every system at once —
/// perception, behaviour, audio and the animation all query for it — so this
/// is one line rather than a flag that every system would have to remember to
/// check.
pub fn fell(commands: &mut Commands, entity: Entity, body: Body) {
    commands
        .entity(entity)
        .remove::<(
            Creature,
            behaviour::Behaviour,
            crate::perception::Senses,
            crate::audio::CreatureVoice,
        )>()
        .insert(body);
}

/// Roll a newly fallen animal onto its side, on the ground.
fn lay_down(field: Res<Heightfield>, mut bodies: Query<(&mut Transform, &Species), Added<Body>>) {
    for (mut transform, species) in &mut bodies {
        // Heading only: an upright or rearing animal falls level, not at the
        // angle it was standing at.
        let heading = transform.rotation.to_euler(EulerRot::YXZ).0;
        transform.rotation =
            Quat::from_rotation_y(heading) * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let at = transform.translation;
        transform.translation.y = field.height_at(at.x, at.z) + species.body_radius * 0.9;
    }
}

/// The polar-bear line, by nose-to-tail length: below it one round drops an
/// animal and a wounded one runs rather than fights.
///
/// Andrew, 2026-12-04, closing open question 9: "any wounded animal larger
/// than a polar bear should fight back if it can see its attacker." So it is
/// neither universal nor a ceratopsian trait: it is size, on the same line
/// the hit scale already uses.
pub fn larger_than_a_polar_bear(length: f32) -> bool {
    length >= POLAR_BEAR_LENGTH
}

impl Species {
    /// Total nose-to-tail length, which is what the damage and hit scales both
    /// read. For an animal that stands up, its legs count too: a Yeti's size
    /// is its height, and three metres of it is not a one-round animal.
    pub fn total_length(&self) -> f32 {
        self.body_length
            + self.neck_length
            + self.head_length
            + self.tail_length
            + self.leg_length * self.upright.max(0.0).sin()
    }

    /// Whether it stands on its hind legs at rest — the upright plan, where
    /// the forelimbs are arms.
    pub fn stands_upright(&self) -> bool {
        self.upright > 0.8
    }

    /// What one bite from this animal takes off the player.
    ///
    /// The resulting table, which is the thing to check rather than the
    /// constants: a 2 m Velociraptor does ~32, so three bites; the 9.6 m
    /// Allosaurus does ~83, so you survive one and the second kills; a 12 m
    /// Tyrannosaur and a 15 m Spinosaurus are both over 100 and kill outright.
    ///
    /// **Nothing heals**, which is what makes the Allosaurus case the
    /// interesting one: surviving a mauling is not a reprieve, it is the rest
    /// of the hunt spent one bite from death.
    pub fn bite_damage(&self) -> f32 {
        let reach = (self.total_length() / FATAL_BITE_LENGTH).max(0.0);
        BITE_AT_SHORTEST + (BITE_AT_FATAL - BITE_AT_SHORTEST) * reach * reach
    }

    /// The parts of this species that are baked into meshes.
    fn shape(&self) -> SpeciesShape {
        SpeciesShape {
            body_length: self.body_length,
            body_radius: self.body_radius,
            neck_length: self.neck_length,
            head_length: self.head_length,
            tail_length: self.tail_length,
            leg_length: self.leg_length,
            foreleg_length: self.foreleg_length,
            gape: self.gape,
            neck_rise: self.neck_rise,
            upright: self.upright,
            ornaments: self.ornaments.clone(),
            coat: self.coat,
            toothed: self.shows_teeth(),
        }
    }

    /// A carnivore shows its teeth, always; nothing else does.
    pub fn shows_teeth(&self) -> bool {
        self.temperament == behaviour::Temperament::Dangerous
    }

    /// Which skin it wears — Andrew, 2026-12-07: one pattern for the
    /// carnivores and another for the herbivores. Read off the same fact as
    /// the teeth, so the two can never disagree about what an animal is.
    pub fn pattern(&self) -> skin::Pattern {
        if self.coat.is_some() {
            skin::Pattern::Fur
        } else if self.shows_teeth() {
            skin::Pattern::Carnivore
        } else {
            skin::Pattern::Herbivore
        }
    }

    /// How many lethal rounds it takes to put this animal down.
    ///
    /// Straight off DESIGN.md's table — 1 below polar-bear size, 2 to
    /// elephant, linear 2→10 from elephant to the largest — interpolated on
    /// **body length**, for the reason recorded there: mass scales as the cube
    /// and would put every huntable animal in one bracket.
    pub fn hits_to_down(&self) -> f32 {
        let length = self.total_length();
        if length < POLAR_BEAR_LENGTH {
            1.0
        } else if length <= ELEPHANT_LENGTH {
            2.0
        } else {
            let span = (LARGEST_LENGTH - ELEPHANT_LENGTH).max(0.001);
            let up = ((length - ELEPHANT_LENGTH) / span).clamp(0.0, 1.0);
            2.0 + 8.0 * up
        }
    }

    /// The animal's health pool, in the same points a bite takes off.
    ///
    /// **One pool, shared between the player's weapons and other animals'
    /// teeth** — Andrew's call, 2026-12-03. That is the whole reason this is
    /// expressed as hits-to-down × the damage of one round rather than as its
    /// own number: a Tyrannosaurus softened in a fight is genuinely easier for
    /// the player to drop, and an animal wounded by anything is wounded for
    /// everyone. Finding two carnivores fighting becomes an opportunity rather
    /// than scenery.
    ///
    /// The resulting table, which is the thing to check: a 2 m Velociraptor
    /// has 100 and dies to one Allosaurus bite; a 9 m Stegosaurus has ~450, so
    /// roughly five; a 9.6 m Allosaurus ~520; a 12.5 m Tyrannosaurus ~780,
    /// which is seven or eight bites from another Tyrannosaurus and four from
    /// nothing else on the island. "Several times", as asked for.
    pub fn max_health(&self) -> f32 {
        self.hits_to_down() * LETHAL_ROUND
    }

    /// Height of the animal's eye above the ground it stands on.
    ///
    /// Hip height plus the neck, which is where the posed skeleton puts the
    /// head to within a few centimetres — and there is a test that says so,
    /// because this is the third time a creature dimension has been stated in
    /// two places and the first two both ended in a bug. Perception runs every
    /// frame, so it cannot afford to walk the pose to find out.
    pub fn eye_height(&self) -> f32 {
        // The whole neck at the usual 0.42 rad rise and above — every
        // dinosaur, unchanged — and less of it for a head carried low and
        // level, as a rhinoceros or a boar carries one.
        let rise = (0.5 + 0.5 * self.neck_rise.max(0.0).sin() / 0.42f32.sin()).min(1.0);
        // And an upright torso puts the shoulders, and so the neck, a body's
        // length up. Zero for every animal that stands level.
        self.leg_length + self.body_length * self.upright.max(0.0).sin() + self.neck_length * rise
    }
}

impl CreatureParams {
    /// What the live herd would have to be rebuilt for.
    pub fn herd_shape(&self) -> HerdShape {
        HerdShape {
            enabled: self.enabled,
            slots: self
                .roster
                .iter()
                .map(|it| (it.count, it.species.shape()))
                .collect(),
        }
    }

    /// How many animals the roster asks for in total.
    pub fn total_count(&self) -> usize {
        self.roster.iter().map(|it| it.count).sum()
    }

    /// How many of them hunt.
    pub fn dangerous_count(&self) -> usize {
        self.roster
            .iter()
            .filter(|it| it.species.temperament == behaviour::Temperament::Dangerous)
            .map(|it| it.count)
            .sum()
    }

    /// A one-line summary of the island's population, for logs and the panel.
    pub fn summary(&self) -> String {
        if self.roster.is_empty() {
            return "no creatures".into();
        }
        self.roster
            .iter()
            .map(|it| format!("{} {}", it.count, it.species.name))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Which part of the body a joint is, and therefore how the gait moves it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Limb {
    Neck,
    Head,
    /// Tail segments, base first.
    Tail(u8),
    Thigh(Side),
    Shin(Side),
    Foot(Side),
    /// The small forelimbs.
    Arm(Side),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    /// Half a stride out of step, which is what makes it a walk rather than a
    /// hop.
    fn phase_offset(self) -> f32 {
        match self {
            Side::Left => 0.0,
            Side::Right => 0.5,
        }
    }

    fn sign(self) -> f32 {
        match self {
            Side::Left => -1.0,
            Side::Right => 1.0,
        }
    }
}

/// One animated part.
///
/// `rest` is composed with the animated offset rather than overwritten, so a
/// limb's built-in pose survives animation and the rotation never accumulates
/// drift from frame to frame.
#[derive(Component)]
pub struct Joint {
    pub limb: Limb,
    pub rest: Quat,
}

/// Points every joint at the creature it belongs to.
///
/// Joints are nested three deep — thigh, shin, foot — so walking up `ChildOf`
/// to find the root would mean a variable number of hops. A direct link is one
/// lookup from anywhere in the body.
#[derive(Component)]
pub struct JointOf(pub Entity);

/// A creature. Lives on the root entity, which also carries the torso mesh.
#[derive(Component)]
pub struct Creature {
    /// Gait phase in strides. Advances with distance travelled, not with time,
    /// so the feet keep up with the body instead of sliding.
    pub phase: f32,
    /// How much of the walk animation to apply, 0 standing to 1 walking. A
    /// creature that stops mid-stride should settle, not snap.
    pub gait: f32,
    /// Where it is heading, as a compass direction in radians.
    pub heading: f32,
    /// How far the torso is pitched up right now, in radians:
    /// [`Species::upright`] at rest, plus [`Species::rear`] while it warns.
    /// Eased towards its target, so a bear rises rather than snapping up.
    pub pitch: f32,
}

/// The root's rotation for a heading and a torso pitch. A positive X rotation
/// pitches +Z *down* (the sign that cost the first creature its head), so the
/// pitch goes in negated.
pub fn body_rotation(heading: f32, pitch: f32) -> Quat {
    Quat::from_rotation_y(heading) * Quat::from_rotation_x(-pitch)
}

/// Where a hip joint sits in the torso's own space, for a torso pitched up
/// `pitch`. Under the body for an upright animal, at the back of the belly
/// for a level one, and in the same place relative to the ground either way:
/// the root rides at hip height, so the legs reach the ground whatever the
/// torso is doing. At zero pitch, exactly where the hips always were.
fn hip_mount(species: &Species, side: Side, pitch: f32) -> Vec3 {
    let r = species.body_radius;
    let level = Vec3::new(
        side.sign() * body::torso_radius(r, 0.18) * 0.82,
        -r * 0.20,
        species.body_length * 0.18 * pitch.cos(),
    );
    Quat::from_rotation_x(pitch) * level
}

/// How much of a torso's *rear* the forelimbs follow: a bear stood up holds
/// its forepaws out in front rather than dangling them.
const ARMS_FOLLOW_THE_REAR: f32 = 0.4;

/// What an animal has left, in the same points the player's rifle and another
/// animal's teeth both take off.
///
/// Its own component rather than a field on [`Behaviour`] because it is not
/// behaviour: the HUD, the radar and eventually the trophy rules all want to
/// read it, and a wounded animal is a fact about the animal rather than about
/// what it is doing.
#[derive(Component, Clone, Copy, Debug)]
pub struct Health {
    pub current: f32,
    pub max: f32,
    /// What minor wounds — the tail, a leg — have taken so far, in the same
    /// points. Andrew, 2026-12-15: they "max out at 30 percent", so this is
    /// what [`crate::weapons::minor_wound`] holds to that share of `max`.
    pub minor: f32,
}

impl Health {
    pub fn full(species: &Species) -> Self {
        let max = species.max_health();
        Self {
            current: max,
            max,
            minor: 0.0,
        }
    }

    /// How much is left, 1 untouched to 0 dead.
    pub fn fraction(&self) -> f32 {
        if self.max <= 0.0 {
            0.0
        } else {
            (self.current / self.max).clamp(0.0, 1.0)
        }
    }

    pub fn alive(&self) -> bool {
        self.current > 0.0
    }
}

/// Bumped by the world builder so the herd knows its entities are gone.
#[derive(Resource, Default)]
pub struct CreatureGeneration(pub u32);

/// Cached meshes and material, plus what the herd was built from.
#[derive(Resource, Default)]
pub struct Herd {
    live: Vec<Entity>,
    /// Params the live creatures were built with. Changing any of them rebuilds
    /// the herd, because dimensions are baked into the meshes.
    built_with: Option<HerdShape>,
    generation: u32,
}

impl Herd {
    pub fn live_count(&self) -> usize {
        self.live.len()
    }
}

/// Keeping the herd, deciding what it does and posing it, as a set — so
/// `--behaviour-test` can judge a decision after it has been made rather than
/// before, which is the difference between reporting this frame's act and the
/// previous one's.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Deciding;

/// Which of the island's two populations an animal was spawned from.
///
/// Exists so a dev-panel edit can find its way back to the right animals.
/// Making [`Species`] a component is what lets a carnivore and a herbivore
/// coexist, but it also makes a *copy* of the tunables per animal — so without
/// this the panel's sliders would move `CreatureParams` and nothing on the
/// island would notice until the next respawn, which is exactly the
/// hand-editing-to-tune failure the working agreements rule out.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct SpeciesSlot(pub usize);

pub struct CreaturesPlugin;

impl Plugin for CreaturesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CreatureParams>()
            .init_resource::<CreatureGeneration>()
            .init_resource::<ChosenQuarry>()
            .init_resource::<Herd>()
            .init_resource::<behaviour::BehaviourParams>()
            .init_resource::<steering::SteeringParams>()
            .add_message::<behaviour::Attack>()
            // Chained, and in this order for a reason: the herd has to exist
            // before anything decides what it is doing, deciding has to come
            // before the legs are posed, and all of it reads the senses that
            // `PerceptionPlugin` filled in — which is why this set runs after
            // `perception::Sensing`.
            .add_systems(
                Update,
                (
                    roll_the_island,
                    maintain_herd,
                    refresh_species,
                    behaviour::decide_and_move,
                    behaviour::strike_the_hunter,
                    behaviour::hunt_the_herd,
                    behaviour::hear_gunfire,
                    behaviour::smell_carcasses,
                    behaviour::raise_the_alarm,
                    behaviour::shake_the_tree,
                    animate,
                    lay_down,
                )
                    .chain()
                    .in_set(Deciding)
                    .after(crate::perception::Sensing),
            );
    }
}

/// The island a roll was made for: its seed, its biome, its quarry.
type RolledFor = (u32, crate::world::heightfield::Biome, Option<String>);

/// A new island, a new mix of animals — see [`CreatureParams::roll`]. The
/// changed roster changes the herd's shape, which respawns it. A quarry
/// chosen in the hub is guaranteed a place ([`roll_roster_with`]).
fn roll_the_island(
    mut params: ResMut<CreatureParams>,
    terrain: Res<TerrainParams>,
    field: Res<Heightfield>,
    compounds: Res<crate::world::compound::CompoundParams>,
    quarry: Option<Res<ChosenQuarry>>,
    mut rolled_for: Local<Option<RolledFor>>,
) {
    let island = (
        terrain.seed,
        terrain.biome,
        quarry.and_then(|it| it.0.clone()),
    );
    if !params.roll || rolled_for.as_ref() == Some(&island) {
        return;
    }
    let pool = Species::pool_for(terrain.biome);
    params.roster = roll_roster_with(&pool, terrain.seed, island.2.as_deref());
    // An island with compounds has a raptor pack to leak into them - never
    // in place of the quarry the hub guaranteed.
    crate::world::compound::ensure_a_pack(
        &mut params.roster,
        &pool,
        &field,
        &compounds,
        island.2.as_deref(),
    );
    *rolled_for = Some(island);
    info!(
        "Creatures: {} island {} rolled {}",
        terrain.biome.name(),
        terrain.seed,
        params.summary()
    );
}

/// Spawn or respawn the herd when the island or the creature's shape changes.
#[expect(
    clippy::too_many_arguments,
    reason = "placing animals needs the terrain they stand on, the drop zone \
              they must keep clear of, their own parameters and asset storage; \
              a struct would only move the argument list somewhere less obvious"
)]
fn maintain_herd(
    mut commands: Commands,
    mut herd: ResMut<Herd>,
    params: Res<CreatureParams>,
    behaviour_params: Res<behaviour::BehaviourParams>,
    terrain: Res<TerrainParams>,
    field: Res<Heightfield>,
    drop_zone: Res<DropZone>,
    generation: Res<CreatureGeneration>,
    compounds: Res<crate::world::compound::CompoundParams>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut textures: Local<std::collections::HashMap<skin::Pattern, Handle<Image>>>,
) {
    // A rebuild despawned every creature along with the rest of the world, so
    // drop the stale ids rather than trying to despawn them again.
    if herd.generation != generation.0 {
        herd.generation = generation.0;
        herd.live.clear();
        herd.built_with = None;
    }

    let shape = params.herd_shape();
    if herd.built_with.as_ref() == Some(&shape) {
        return;
    }

    for entity in herd.live.drain(..) {
        // Despawning the root takes the whole body with it: `Children` is a
        // linked-spawn relationship, so the subtree goes too.
        commands.entity(entity).despawn();
    }
    herd.built_with = Some(shape);

    if !params.enabled {
        return;
    }

    // One mesh set and one hide per *species*, shared by every animal of it.
    // Six sides of tube is cheap, but 25 animals each with their own handles
    // would be 25 times the draw batches for identical geometry.
    let mut placed: Vec<Vec2> = Vec::new();
    let mut index = 0u32;
    // Groups whose territory is at an oasis, for the log: on the badlands
    // the island's life gathers at the water, and this says it did.
    let (mut at_oases, mut all_groups) = (0usize, 0usize);
    // Ivory, shared by every carnivore: the contrast against a dark hide is
    // what lets teeth read at all. Double-sided because each tooth is an open
    // three-sided spike, and a spike seen from inside would vanish. A little
    // self-lit, because teeth point down into the head's own shadow and the
    // first screenshot showed them sky-blue-grey in it: readability over
    // realism, which is the exception this rule lives under.
    let ivory = materials.add(StandardMaterial {
        base_color: Color::srgb(0.88, 0.84, 0.72),
        emissive: LinearRgba::rgb(0.50, 0.46, 0.38),
        perceptual_roughness: 0.55,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    // Antler is bone, not horn: a weathered grey-brown, darker towards
    // the base in life. Andrew, 2026-12-14: the ivory "may look too pale"
    // on a deer, so antlers have their own. Not self-lit, because unlike
    // teeth they stand up into the light.
    let antler = materials.add(StandardMaterial {
        base_color: Color::srgb(0.42, 0.33, 0.24),
        perceptual_roughness: 0.75,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let hard = Hard { ivory, antler };

    for (slot, population) in params.roster.iter().enumerate() {
        let species = &population.species;
        if population.count == 0 {
            continue;
        }
        let skin = skin::Skin::new(species.pattern());
        let parts = Parts::build(&mut meshes, species, &skin);
        // The scale texture, one per pattern and made once: a respawn reuses
        // it rather than regenerating 350 KB of pixels.
        let scales = textures
            .entry(skin.pattern)
            .or_insert_with(|| images.add(skin::scale_texture(skin.pattern)))
            .clone();
        let hide = materials.add(StandardMaterial {
            base_color: hide_colour(species, slot),
            base_color_texture: Some(scales),
            perceptual_roughness: 0.80,
            ..default()
        });

        // In groups — Andrew, 2026-12-11: herds of herbivores, packs of
        // raptors, the big predators alone. A group's first animal is placed
        // like any other, well clear of every animal already down; the rest
        // stand round it. Their territories are where they stand, so a herd
        // that was placed together grazes together.
        let mut remaining = population.count;
        let mut groups = 0u32;
        while remaining > 0 {
            let [few, many] = species.group;
            let (few, many) = (few.max(1) as usize, many.max(few).max(1) as usize);
            let roll = unit(hash3(0xBEA5_0004, slot as u32, groups));
            let size = (few + (roll * (many - few + 1) as f32) as usize).min(remaining);
            groups += 1;
            remaining -= size;
            // A pack hunter makes its territory by a compound's gate, so the
            // packs DESIGN.md has leaking in actually come by; on the
            // badlands most herds, and some predators, make theirs at an
            // oasis.
            let by_a_gate = crate::world::compound::haunt(&field, &compounds, species, groups);
            let by_water = by_a_gate
                .is_none()
                .then(|| oasis_haunt(&field, &terrain, species, slot, groups, drop_zone.0.xz()))
                .flatten();
            let haunt = by_a_gate
                .or(by_water)
                .and_then(|near| place_near(&field, &terrain, near, species, &[], index));
            let Some(anchor) =
                haunt.or_else(|| place(&field, &terrain, drop_zone.0, &placed, index))
            else {
                continue;
            };
            all_groups += 1;
            if by_water.is_some() && haunt.is_some() {
                at_oases += 1;
            }
            let mut members: Vec<Vec2> = Vec::new();
            for member in 0..size {
                let spot = if member == 0 {
                    Some(anchor)
                } else {
                    place_near(&field, &terrain, anchor, species, &members, index)
                };
                let Some(spot) = spot else {
                    continue;
                };
                members.push(spot);
                placed.push(spot);

                let heading = unit(hash3(0xBEA5_0001, index, 7)) * TAU;
                let ground = field.height_at(spot.x, spot.y);
                let entity = spawn_one(
                    &mut commands,
                    &parts,
                    &hide,
                    &hard,
                    species,
                    Vec3::new(spot.x, ground + species.leg_length, spot.y),
                    heading,
                );
                // Where it was placed becomes the middle of its territory,
                // which is how predators end up spread across the island
                // without a spawn rule that has to arrange it: placement
                // already keeps them apart, and being territorial keeps them
                // there.
                commands.entity(entity).insert((
                    behaviour::Behaviour::roll(&behaviour_params, spot, index),
                    species.clone(),
                    SpeciesSlot(slot),
                    Health::full(species),
                ));
                herd.live.push(entity);
                index += 1;
            }
        }
    }

    info!(
        "Creatures: {} placed of {} asked for — {}",
        herd.live.len(),
        params.total_count(),
        params.summary(),
    );
    if !field.oases().is_empty() {
        info!("Creatures: {at_oases} of {all_groups} groups make their territory at an oasis");
    }
}

/// A species' hide tint, laid over its skin pattern.
///
/// The colour itself is the pattern's — see [`skin`], one for carnivores and
/// one for herbivores — so this is only a light wash, enough that two species
/// sharing a pattern are not quite identical once seen. The silhouette is
/// still what readability rests on, not the colour.
///
/// The hue is hashed off the name rather than the slot: adding an animal to
/// the middle of the roster then does not recolour everything after it, and
/// the same species looks the same from session to session. The slot is
/// still mixed in, so two species that happened to hash alike are pulled
/// apart rather than left identical.
fn hide_colour(species: &Species, slot: usize) -> Color {
    // A mammal's coat is its colour; the fur skin only shades it.
    if let Some([r, g, b]) = species.coat {
        return Color::srgb(r, g, b);
    }
    let seed = species
        .name
        .bytes()
        .fold(0x9E37_79B9u32, |acc, b| acc.rotate_left(5) ^ u32::from(b));
    let shade = |salt: u32| 0.90 + 0.10 * unit(hash3(seed, slot as u32, salt));
    Color::srgb(shade(0x11), shade(0x22), shade(0x33))
}

/// Push dev-panel edits out to the animals that are already standing.
///
/// Only the tunables that are *read live* need this — the mesh dimensions are
/// baked at spawn and a change to one of those respawns the herd through
/// [`Herd::built_with`] instead. Copying the whole species anyway is simpler
/// than splitting it again, and the respawn has already happened by the time
/// this runs, so the two never disagree.
fn refresh_species(params: Res<CreatureParams>, mut animals: Query<(&SpeciesSlot, &mut Species)>) {
    if !params.is_changed() {
        return;
    }
    for (slot, mut species) in &mut animals {
        let Some(wanted) = params.roster.get(slot.0).map(|it| &it.species) else {
            continue;
        };
        // Guarded, because writing through a `Mut` marks the component changed
        // whether or not the value moved, and 25 animals' worth of false
        // change detection every frame is not free.
        if species.as_ref() != wanted {
            *species = (*wanted).clone();
        }
    }
}

/// Meshes for one species, built once and shared.
struct Parts {
    torso: Handle<Mesh>,
    neck: Handle<Mesh>,
    head: Handle<Mesh>,
    tail: [Handle<Mesh>; 3],
    thigh: Handle<Mesh>,
    shin: Handle<Mesh>,
    foot: Handle<Mesh>,
    arm: Handle<Mesh>,
    /// A carnivore's teeth, worn by the head in a pale material of their own.
    /// `None` on a herbivore.
    teeth: Option<Handle<Mesh>>,
    /// The species' ornaments: which bone each rides, in hide or in horn.
    ornaments: Vec<(body::OrnamentOn, body::OrnamentMaterial, Handle<Mesh>)>,
}

/// How wide each part is drawn, as fractions of the body radius: at its base
/// and at its far end. The tubes below are built from these, and the hit
/// shapes ([`drawn_segments`]) are measured from the same numbers, so a round
/// cannot land in a part that is not drawn there or miss one that is. The
/// torso's own profile — 0.86 at the hips swelling to ~1.06 and back to 0.72
/// at the shoulder — lives in [`body::torso_radius`].
const NECK_WIDTH: f32 = 0.52;
const HEAD_WIDTH: f32 = 0.40;
const TAIL_WIDTHS: [(f32, f32); 3] = [(0.66, 0.48), (0.48, 0.30), (0.30, 0.06)];
const THIGH_WIDTH: (f32, f32) = (0.40, 0.28);
const SHIN_WIDTH: (f32, f32) = (0.26, 0.17);
const FOOT_WIDTH: f32 = 0.17;
const ARM_WIDTH: (f32, f32) = (0.20, 0.12);

/// How far from its axis a part counts as hit, as a fraction of the body
/// radius: the widest the torso, neck and skull are drawn, and the middle of
/// the tail's and the limbs' tapers. The skull is given its jaw too — a
/// carnivore's hangs open below it — which is the old head capsule's figure.
pub fn hit_width(part: Part) -> f32 {
    let middle = |(base, tip): (f32, f32)| (base + tip) * 0.5;
    match part {
        // The ribcage's swell, at its widest.
        Part::Torso => (0..=16)
            .map(|step| body::torso_radius(1.0, step as f32 / 16.0))
            .fold(0.0, f32::max),
        Part::Neck => NECK_WIDTH,
        Part::Head => 0.45,
        Part::Tail(segment) => middle(TAIL_WIDTHS[segment.min(2)]),
        Part::Thigh => middle(THIGH_WIDTH),
        Part::Shin => middle(SHIN_WIDTH),
        Part::Foot => FOOT_WIDTH,
        Part::Arm => middle(ARM_WIDTH),
    }
}

/// One part of an animal as it is drawn, at rest, in its **heading frame**:
/// +Z the way it faces, +Y up, the origin at the hips where the root sits.
/// Turn by the heading and add the root's position for the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub part: Part,
    /// Where the part starts — its joint — and where it ends.
    pub from: Vec3,
    pub to: Vec3,
    /// How far from the line between them it counts as hit, metres:
    /// [`hit_width`] of the body radius.
    pub radius: f32,
}

/// Every part of an animal of `species` with its torso pitched `pitch` (its
/// [`Creature::pitch`]), at rest: the skeleton walked exactly as
/// [`spawn_one`] builds it, so a shot is judged against the body the hunter
/// sees. The torso runs **forward** from the hips — the rump — to the
/// shoulders, the neck from there to the base of the skull, the tail back
/// from the rump.
///
/// The first hit capsules were laid out by hand and centred the torso on the
/// root, which sits at the hips: they ran half a body behind the drawn
/// animal, so a round into the base of the tail was called a body shot and
/// one into the shoulder could miss (open question, 2026-12-14).
pub fn drawn_segments(species: &Species, pitch: f32) -> Vec<Segment> {
    let bones = skeleton_at(species, pitch);
    let mut placed: Vec<(Vec3, Quat)> = Vec::with_capacity(bones.len());
    let mut out = Vec::with_capacity(bones.len());
    for bone in &bones {
        let (parent_at, parent_turn) = match bone.parent {
            None => (Vec3::ZERO, Quat::IDENTITY),
            Some(index) => placed[index],
        };
        let at = parent_at + parent_turn * bone.translation;
        let turn = parent_turn * bone.rest;
        placed.push((at, turn));
        out.push(Segment {
            part: bone.part,
            from: at,
            to: at + turn * bone.tip,
            radius: species.body_radius * hit_width(bone.part),
        });
    }
    out
}

impl Parts {
    fn build(meshes: &mut Assets<Mesh>, species: &Species, skin: &skin::Skin) -> Self {
        let tail_piece = species.tail_length / 3.0;
        let r = species.body_radius;
        let head_radius = r * HEAD_WIDTH;
        // The same numbers the bones and the tubes below are built from, or
        // a horn floats above its head or sinks into it.
        let frame = body::OrnamentFrame {
            body_length: species.body_length,
            body_radius: r,
            head_length: species.head_length,
            head_radius,
            tail_piece,
            tail_tip_radius: r * TAIL_WIDTHS[2].0,
        };
        let ornaments = species
            .ornaments
            .iter()
            .flat_map(|&ornament| body::ornament_meshes(ornament, &frame, skin))
            .map(|(on, material, mesh)| (on, material, meshes.add(mesh)))
            .collect();

        Self {
            ornaments,
            torso: meshes.add(body::torso(species.body_length, r, skin)),
            neck: meshes.add(body::neck(species.neck_length, r * NECK_WIDTH, skin)),
            head: meshes.add(body::head(
                species.head_length,
                head_radius,
                species.gape,
                skin,
            )),
            teeth: species
                .shows_teeth()
                .then(|| meshes.add(body::teeth(species.head_length, head_radius, species.gape))),
            // Tapering down the tail, so it comes to a point rather than
            // stopping like a cut rope.
            tail: [0, 1, 2].map(|segment| {
                let (base, tip) = TAIL_WIDTHS[segment];
                meshes.add(body::tail_segment(
                    tail_piece,
                    r * base,
                    r * tip,
                    segment as u8,
                    skin,
                ))
            }),
            thigh: meshes.add(body::limb_segment(
                species.leg_length * THIGH_OF_LEG,
                r * THIGH_WIDTH.0,
                r * THIGH_WIDTH.1,
                skin,
            )),
            shin: meshes.add(body::limb_segment(
                species.leg_length * SHIN_OF_LEG,
                r * SHIN_WIDTH.0,
                r * SHIN_WIDTH.1,
                skin,
            )),
            foot: meshes.add(body::foot(r * 0.58, r * FOOT_WIDTH, skin)),
            arm: meshes.add(body::limb_segment(
                species.foreleg_length,
                r * ARM_WIDTH.0,
                r * ARM_WIDTH.1,
                skin,
            )),
        }
    }
}

/// Limb lengths as fractions of `CreatureParams::leg_length`.
///
/// These live in one place because the length of a limb is stated twice — once
/// as the mesh that is drawn and once as the bone `tip` the pose and the tests
/// measure — and the two silently disagreeing is not a visible crash, it is a
/// limb that renders at a fraction of the length everything else believes it
/// has. That is exactly how the forelimbs shipped at half size: the mesh said
/// 0.26 and the skeleton said 0.42, and the shorter of the two is what you see.
const THIGH_OF_LEG: f32 = 0.52;
const SHIN_OF_LEG: f32 = 0.48;
/// The forelimb is **not** a fraction of the hind leg: it is
/// [`Species::foreleg_length`] directly, because it is the one number that
/// decides biped or quadruped and a fraction cannot express both. An
/// Allosaurus's is a third of its hind leg and held clear of the ground; a
/// Stegosaurus's is most of it and carries weight.
///
/// Where the ratio *is* used: the rest angle, below. A forelimb that reaches
/// the ground hangs straight down; a short one is tucked up and forward.
/// Nothing else has to know which kind of animal it is.
fn forelimb_is_planted(species: &Species) -> f32 {
    // Standing up, the forelimbs are arms: nothing of them reaches the ground.
    if species.stands_upright() {
        return 0.0;
    }
    crate::util::smoothstep(
        0.5,
        0.8,
        species.foreleg_length / species.leg_length.max(0.01),
    )
}

/// One bone of the skeleton: what it is, what it hangs off, where it sits in
/// its parent's space, and its rest pose.
///
/// The skeleton is described as data rather than built inline with nested
/// spawn closures for two reasons. It can be walked by a test — a body whose
/// head ends up behind its hips or whose feet do not reach the ground is a
/// silent bug that a screenshot of a creature standing in long grass under a
/// palm will not reveal, which is exactly what happened on the first attempt.
/// And a second species becomes a different list, not different code.
struct Bone {
    limb: Limb,
    /// Index into the skeleton of the bone this hangs off, or `None` for the
    /// torso, which is the root.
    parent: Option<usize>,
    /// Position in the parent's local space.
    translation: Vec3,
    rest: Quat,
    /// Offset from this bone's origin to its far end, in its own local space.
    /// Carried as data so a test can measure the assembled animal rather than
    /// re-deriving where each part points. Read only by the tests, which is
    /// the point of it: the geometry becomes measurable instead of eyeballed.
    #[cfg_attr(not(test), allow(dead_code))]
    tip: Vec3,
    part: Part,
}

/// Which mesh a bone wears — and, read by [`drawn_segments`], which part of
/// the animal a round went into.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Torso,
    Neck,
    Head,
    Tail(usize),
    Thigh,
    Shin,
    Foot,
    Arm,
}

/// The whole animal, in order, parents before children.
///
/// Local +Z is forward and the root sits at the hips, so the torso runs forward
/// from the origin and the tail runs back from it.
fn skeleton(species: &Species) -> Vec<Bone> {
    skeleton_at(species, species.upright)
}

/// [`skeleton`], with the torso pitched `pitch` rather than at its rest: a
/// bear reared up to warn. What hangs off the torso is turned back by the
/// pitch, as [`animate`] turns it, so the legs stay under it.
fn skeleton_at(species: &Species, pitch: f32) -> Vec<Bone> {
    let r = species.body_radius;
    let piece = species.tail_length / 3.0;
    let thigh = species.leg_length * THIGH_OF_LEG;
    let shin = species.leg_length * SHIN_OF_LEG;
    // An upright torso, levelled back for what hangs off it: the neck, the
    // legs and the arms are posed as for a level animal and then turned back
    // by the pitch, so they keep their bearing on the world.
    let level = Quat::from_rotation_x(pitch);

    let mut bones = vec![
        Bone {
            limb: Limb::Neck,
            parent: None,
            translation: Vec3::ZERO,
            rest: Quat::from_rotation_x(-pitch),
            tip: Vec3::new(0.0, 0.0, species.body_length),
            part: Part::Torso,
        },
        // Neck, rising from the shoulder at the forward end of the torso.
        //
        // Sign convention, which cost a bug: a positive X rotation pitches
        // local +Z *downward*. So the neck rises on a negative angle and the
        // head levels off on a positive one. A test asserts the head ends up
        // above the hips, because getting this backwards produced an animal
        // staring at its own feet and nothing said so.
        Bone {
            limb: Limb::Neck,
            parent: Some(0),
            translation: Vec3::new(0.0, r * 0.22, species.body_length),
            rest: level * Quat::from_rotation_x(-species.neck_rise),
            tip: Vec3::new(0.0, 0.0, species.neck_length),
            part: Part::Neck,
        },
        // Head, levelled back off the neck's rise so it looks ahead rather
        // than at the sky.
        Bone {
            limb: Limb::Head,
            parent: Some(1),
            translation: Vec3::new(0.0, 0.0, species.neck_length),
            // 0.30 against the usual 0.42 rise: the same share for any neck.
            rest: Quat::from_rotation_x(species.neck_rise * (0.30 / 0.42)),
            tip: Vec3::new(0.0, 0.0, species.head_length),
            part: Part::Head,
        },
    ];

    // Tail: three segments, each hanging off the last, so a sway at the base
    // carries to the tip. Angled slightly up rather than down - a theropod
    // carries its tail clear of the ground as a counterweight, and a tail that
    // drags reads as a lizard.
    for segment in 0..3usize {
        bones.push(Bone {
            limb: Limb::Tail(segment as u8),
            parent: if segment == 0 {
                Some(0)
            } else {
                Some(bones.len() - 1)
            },
            translation: if segment == 0 {
                Vec3::ZERO
            } else {
                Vec3::new(0.0, 0.0, -piece)
            },
            rest: Quat::from_rotation_x(if segment == 0 { 0.06 } else { 0.10 }),
            tip: Vec3::new(0.0, 0.0, -piece),
            part: Part::Tail(segment),
        });
    }

    for side in [Side::Left, Side::Right] {
        // Hips and shoulders sit *on* the flank, not inside it. The torso
        // bulges to roughly 0.53 m at this body radius, so the first version's
        // 0.29 m offset put both limb pairs inside the mesh — the legs were
        // long enough to poke out below and looked fine, and the forelimbs were
        // swallowed whole. Asking the torso where its surface is removes the
        // guesswork, and a test holds the invariant.
        let shoulder_t = 0.86;
        let arm_x = side.sign() * body::torso_radius(r, shoulder_t) * 0.95;

        // Hip, then knee, then ankle. Thigh angled slightly forward and shin
        // back, which is the standing crouch a bipedal theropod holds.
        bones.push(Bone {
            limb: Limb::Thigh(side),
            parent: Some(0),
            translation: hip_mount(species, side, pitch),
            rest: level * Quat::from_rotation_x(0.22),
            tip: Vec3::new(0.0, -thigh, 0.0),
            part: Part::Thigh,
        });
        let hip_index = bones.len() - 1;

        bones.push(Bone {
            limb: Limb::Shin(side),
            parent: Some(hip_index),
            translation: Vec3::new(0.0, -thigh, 0.0),
            rest: Quat::from_rotation_x(-0.44),
            tip: Vec3::new(0.0, -shin, 0.0),
            part: Part::Shin,
        });
        let knee_index = bones.len() - 1;

        bones.push(Bone {
            limb: Limb::Foot(side),
            parent: Some(knee_index),
            translation: Vec3::new(0.0, -shin, 0.0),
            rest: Quat::from_rotation_x(0.22),
            tip: Vec3::new(0.0, 0.0, r * 0.58),
            part: Part::Foot,
        });

        bones.push(Bone {
            limb: Limb::Arm(side),
            parent: Some(0),
            translation: Vec3::new(arm_x, -r * 0.08, species.body_length * shoulder_t),
            // Tucked forward on a biped, straight down on a quadruped, and
            // hanging a little forward of straight on an upright animal —
            // the ape's long arms.
            rest: level
                * if species.stands_upright() {
                    Quat::from_rotation_x(-0.15)
                } else {
                    Quat::from_rotation_x(-0.55 * (1.0 - forelimb_is_planted(species)))
                },
            tip: Vec3::new(0.0, -species.foreleg_length, 0.0),
            part: Part::Arm,
        });
    }

    bones
}

/// The unpainted materials an animal's hard parts are made of, shared by the
/// whole island: ivory for teeth, horns and tusks, and antler.
struct Hard {
    ivory: Handle<StandardMaterial>,
    antler: Handle<StandardMaterial>,
}

/// Build one creature by walking its skeleton.
///
/// Each bone is spawned as its own entity carrying `ChildOf` its parent, which
/// is simpler than nesting spawn closures and means the hierarchy follows the
/// data rather than the shape of the code.
fn spawn_one(
    commands: &mut Commands,
    parts: &Parts,
    hide: &Handle<StandardMaterial>,
    hard: &Hard,
    species: &Species,
    position: Vec3,
    heading: f32,
) -> Entity {
    let ivory = &hard.ivory;
    let bones = skeleton(species);
    let mut entities: Vec<Entity> = Vec::with_capacity(bones.len());

    for bone in &bones {
        let mesh = match bone.part {
            Part::Torso => parts.torso.clone(),
            Part::Neck => parts.neck.clone(),
            Part::Head => parts.head.clone(),
            Part::Tail(segment) => parts.tail[segment].clone(),
            Part::Thigh => parts.thigh.clone(),
            Part::Shin => parts.shin.clone(),
            Part::Foot => parts.foot.clone(),
            Part::Arm => parts.arm.clone(),
        };

        let entity = match bone.parent {
            None => commands
                .spawn((
                    Creature {
                        phase: 0.0,
                        gait: 0.0,
                        heading,
                        pitch: species.upright,
                    },
                    // Starts knowing nothing. Only the root carries it, so
                    // `Query<&Senses>` is a query over animals, not parts.
                    Senses::default(),
                    Mesh3d(mesh),
                    MeshMaterial3d(hide.clone()),
                    Transform {
                        translation: position,
                        rotation: body_rotation(heading, species.upright),
                        ..default()
                    },
                    Visibility::default(),
                    // Only the root carries this. The world rebuild despawns
                    // every `WorldEntity`, and children go with their parent —
                    // tagging them too would mean despawning entities that are
                    // already gone.
                    WorldEntity,
                ))
                .id(),
            Some(parent) => commands
                .spawn((
                    Joint {
                        limb: bone.limb,
                        rest: bone.rest,
                    },
                    JointOf(entities[0]),
                    ChildOf(entities[parent]),
                    Mesh3d(mesh),
                    MeshMaterial3d(hide.clone()),
                    Transform::from_translation(bone.translation).with_rotation(bone.rest),
                ))
                .id(),
        };

        // The teeth ride on the head, so they nod, turn and fall with it.
        if bone.part == Part::Head
            && let Some(teeth) = &parts.teeth
        {
            commands.spawn((
                ChildOf(entity),
                Mesh3d(teeth.clone()),
                MeshMaterial3d(ivory.clone()),
                Transform::IDENTITY,
            ));
        }
        // And the ornaments ride on theirs, in the bone's own space.
        let rides = match bone.part {
            Part::Head => Some(body::OrnamentOn::Head),
            Part::Torso => Some(body::OrnamentOn::Torso),
            Part::Tail(2) => Some(body::OrnamentOn::TailTip),
            _ => None,
        };
        for (on, material, mesh) in &parts.ornaments {
            if Some(*on) != rides {
                continue;
            }
            let material = match material {
                body::OrnamentMaterial::Hide => hide.clone(),
                body::OrnamentMaterial::Horn => ivory.clone(),
                body::OrnamentMaterial::Antler => hard.antler.clone(),
            };
            commands.spawn((
                ChildOf(entity),
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material),
                Transform::IDENTITY,
            ));
        }

        entities.push(entity);
    }

    entities[0]
}

/// Where a group on the badlands makes its territory, if at an oasis: the
/// island's life gathers at the water (Andrew, 2026-12-17: "patches of
/// flora/fauna around an oasis"). `BadlandsParams::oasis_herds` of the herds
/// and `oasis_predators` of the predators, each group to an oasis hashed for
/// it, somewhere on its green clear of the pond, and as [`place`] keeps
/// everything, out of sight of where the hunter lands: the drop zone can be
/// in an oasis. `None` for the rest, and on an island with no oases.
fn oasis_haunt(
    field: &Heightfield,
    terrain: &TerrainParams,
    species: &Species,
    slot: usize,
    group: u32,
    drop_zone: Vec2,
) -> Option<Vec2> {
    let oases = field.oases();
    if oases.is_empty() {
        return None;
    }
    let share = if species.temperament == behaviour::Temperament::Dangerous {
        terrain.badlands.oasis_predators
    } else {
        terrain.badlands.oasis_herds
    };
    let slot = slot as u32;
    if unit(hash3(0x0A51_0010, slot, group)) >= share {
        return None;
    }
    let oasis = oases[hash3(0x0A51_0011, slot, group) as usize % oases.len()];
    let room = (oasis.radius * 0.85 - oasis.pond).max(10.0);
    (0..12u32).find_map(|attempt| {
        let salt = group * 16 + attempt;
        let angle = unit(hash3(0x0A51_0012, slot, salt)) * TAU;
        let distance = oasis.pond + unit(hash3(0x0A51_0013, slot, salt)).sqrt() * room;
        let spot = oasis.center + Vec2::from_angle(angle) * distance;
        (spot.distance(drop_zone) > 160.0).then_some(spot)
    })
}

/// Somewhere for the next member of a group, near the first: the same dry,
/// gentle ground [`place`] asks for, a few body-lengths from the others —
/// close enough to read as a herd or a pack, not so close they overlap.
pub fn place_near(
    field: &Heightfield,
    terrain: &TerrainParams,
    anchor: Vec2,
    species: &Species,
    members: &[Vec2],
    index: u32,
) -> Option<Vec2> {
    let spacing = species.total_length() * 0.5 + 2.0;
    let reach = spacing * (2.0 + members.len() as f32 * 0.6);
    for attempt in 0..96u32 {
        let angle = unit(hash3(0xBEA5_0005, index, attempt)) * TAU;
        let distance = spacing + unit(hash3(0xBEA5_0006, index, attempt)) * reach;
        let spot = anchor + Vec2::from_angle(angle) * distance;
        if !standable(field, terrain, spot) {
            continue;
        }
        if members.iter().any(|&other| other.distance(spot) < spacing) {
            continue;
        }
        return Some(spot);
    }
    None
}

/// Ground an animal can be put down on: dry, not too steep, not lava or snow,
/// and not inside a compound.
fn standable(field: &Heightfield, terrain: &TerrainParams, spot: Vec2) -> bool {
    let height = field.height_at(spot.x, spot.y);
    (3.0..90.0).contains(&height)
        && 1.0 - field.normal_at(spot.x, spot.y).y <= 0.22
        && !field.on_pad(spot)
        && !matches!(
            field.surface_at_world(spot.x, spot.y, terrain),
            Surface::Seabed | Surface::Lava | Surface::Alpine
        )
}

/// Find somewhere to put a creature: dry, gentle, not in the drop zone, and not
/// on top of another animal.
///
/// Scored by rejection rather than by ranking, unlike volcano and lake siting,
/// because any of hundreds of spots will do — there is no "best" place to stand.
fn place(
    field: &Heightfield,
    terrain: &TerrainParams,
    drop_zone: Vec3,
    placed: &[Vec2],
    index: u32,
) -> Option<Vec2> {
    for attempt in 0..256u32 {
        let angle = unit(hash3(0xBEA5_0002, index, attempt)) * TAU;
        let distance = unit(hash3(0xBEA5_0003, index, attempt)) * WORLD_SIZE * 0.42;
        let spot = Vec2::from_angle(angle) * distance;

        if !standable(field, terrain, spot) {
            continue;
        }
        // Not within sight of the player's landing spot, so the first thing a
        // hunt does is not walk into a predator.
        if spot.distance(drop_zone.xz()) < 120.0 {
            continue;
        }
        if placed.iter().any(|&other| other.distance(spot) < 40.0) {
            continue;
        }

        return Some(spot);
    }

    None
}

/// Pose every joint from its creature's gait phase.
///
/// One query over an enum marker rather than one query per limb: several
/// `Query<&mut Transform, With<..>>` in the same system cannot be proven
/// disjoint and panic at startup.
fn animate(
    time: Res<Time>,
    creatures: Query<(&Creature, &Species)>,
    mut joints: Query<(&mut Transform, &Joint, &JointOf)>,
) {
    // Idle motion runs on wall-clock time; gait runs on distance travelled.
    let idle = time.elapsed_secs_wrapped();

    for (mut transform, joint, owner) in &mut joints {
        let Ok((creature, species)) = creatures.get(owner.0) else {
            continue;
        };

        let stride = creature.phase * TAU;
        let gait = creature.gait;
        // How far the torso is pitched beyond its rest — a bear rearing to
        // warn. The joints hanging off it turn back by as much, so the legs
        // stay under it and the head looks ahead; the arms only partly, so
        // the forepaws come up.
        let extra = creature.pitch - species.upright;
        let level = Quat::from_rotation_x(extra);

        let offset = match joint.limb {
            Limb::Neck => {
                // Breathing while still, a slow nod in time with the stride
                // while walking.
                let breath = (idle * 0.7).sin() * 0.02;
                transform.rotation = level
                    * joint.rest
                    * Quat::from_rotation_x(
                        breath + (stride * 2.0).sin() * species.head_bob * gait,
                    );
                continue;
            }
            Limb::Head => {
                // Counter-rotates the neck's nod, so the head stays level
                // instead of being thrown around by it — which is what real
                // animals do and what makes the motion read as deliberate.
                let look = (idle * 0.31).sin() * 0.10;
                Quat::from_rotation_y(look)
                    * Quat::from_rotation_x(-(stride * 2.0).sin() * species.head_bob * 0.7 * gait)
            }
            Limb::Tail(segment) => {
                // The sway runs down the tail as a travelling wave rather than
                // every segment moving together, which is the difference
                // between a tail and a windscreen wiper.
                let lag = segment as f32 * 0.9;
                let amplitude = species.tail_sway * (0.6 + 0.4 * gait);
                Quat::from_rotation_y(((idle * 1.1 + stride) - lag).sin() * amplitude)
            }
            Limb::Thigh(side) => {
                let swing = (stride + side.phase_offset() * TAU).sin();
                transform.translation = hip_mount(species, side, creature.pitch);
                transform.rotation =
                    level * joint.rest * Quat::from_rotation_x(swing * species.stride_swing * gait);
                continue;
            }
            Limb::Shin(side) => {
                // Quarter-stride behind the thigh: the knee bends as the leg
                // comes forward and straightens as it takes weight.
                let bend = (stride + side.phase_offset() * TAU - 1.3).sin().max(0.0);
                Quat::from_rotation_x(bend * species.stride_swing * 1.1 * gait)
            }
            Limb::Foot(side) => {
                let lift = (stride + side.phase_offset() * TAU - 2.0).sin();
                Quat::from_rotation_x(-lift * species.stride_swing * 0.5 * gait)
            }
            Limb::Arm(side) => {
                let swing = (stride + side.phase_offset() * TAU).cos();
                transform.rotation = Quat::from_rotation_x(extra * (1.0 - ARMS_FOLLOW_THE_REAR))
                    * joint.rest
                    * Quat::from_rotation_x(swing * 0.12 * gait + (idle * 0.9).sin() * 0.02);
                continue;
            }
        };

        transform.rotation = joint.rest * offset;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where every bone's origin and far end end up, relative to the hips, with
    /// only the rest pose applied.
    fn rest_pose(species: &Species) -> Vec<(Limb, Part, Vec3, Vec3)> {
        let bones = skeleton(species);
        let mut global: Vec<(Vec3, Quat)> = Vec::with_capacity(bones.len());
        let mut out = Vec::with_capacity(bones.len());

        for bone in &bones {
            let (parent_position, parent_rotation) = match bone.parent {
                None => (Vec3::ZERO, Quat::IDENTITY),
                Some(index) => global[index],
            };
            let position = parent_position + parent_rotation * bone.translation;
            let rotation = parent_rotation * bone.rest;
            global.push((position, rotation));
            out.push((
                bone.limb,
                bone.part,
                position,
                position + rotation * bone.tip,
            ));
        }

        out
    }

    fn find(pose: &[(Limb, Part, Vec3, Vec3)], part: Part) -> (Vec3, Vec3) {
        pose.iter()
            .find(|(_, p, _, _)| *p == part)
            .map(|(_, _, base, tip)| (*base, *tip))
            .expect("every skeleton has one of each part")
    }

    /// Andrew, 2026-12-14: "the rearing bear/yeti need to be around 3.5m -
    /// 4m high". Measured off the posed skeleton at full height — the Yeti at
    /// its rest pitch plus its rear, a bear the same — to the crown of the
    /// head, standing on level ground.
    #[test]
    fn an_animal_stood_up_is_three_and_a_half_to_four_metres() {
        for species in [
            Species::yeti(),
            Species::short_faced_bear(),
            Species::cave_bear(),
        ] {
            assert!(species.rear > 0.0, "{} does not rear", species.name);
            let stood = Species {
                upright: species.upright + species.rear,
                ..species.clone()
            };
            let pose = rest_pose(&stood);
            let (base, nose) = find(&pose, Part::Head);
            let crown = species.leg_length + base.y.max(nose.y) + species.body_radius * 0.40;
            assert!(
                (3.5..=4.0).contains(&crown),
                "{} stands {crown:.2} m tall",
                species.name
            );
            // And still on its feet: the soles where the root says the
            // ground is.
            let (_, sole) = find(&pose, Part::Shin);
            assert!(
                (species.leg_length + sole.y).abs() < species.leg_length * 0.2,
                "{}'s feet are {:.2} m off the ground stood up",
                species.name,
                species.leg_length + sole.y,
            );
        }
    }

    /// A body whose head ends up behind its hips, or whose feet dangle above
    /// the ground, is the kind of bug a screenshot of an animal standing in
    /// long grass under a palm will not show you — which is exactly what
    /// happened on the first attempt at this.
    #[test]
    fn the_skeleton_is_assembled_the_right_way_round() {
        let species = Species::allosaurus();
        let pose = rest_pose(&species);

        let (_, nose) = find(&pose, Part::Head);
        let (_, tail_tip) = find(&pose, Part::Tail(2));

        assert!(
            nose.z > species.body_length,
            "the head should be forward of the shoulder, found z = {:.2} m",
            nose.z,
        );
        assert!(
            nose.y > 0.0,
            "the head should be above the hips, found y = {:.2} m",
            nose.y,
        );
        assert!(
            tail_tip.z < -species.tail_length * 0.7,
            "the tail should trail well behind the hips, found z = {:.2} m",
            tail_tip.z,
        );
    }

    /// The root is placed at `leg_length` above the ground, so the feet have to
    /// come back down to meet it. If they do not, the animal either floats or
    /// is buried — and both read as "the mesh is wrong" rather than "the
    /// placement is wrong", which sends you looking in the wrong file.
    #[test]
    fn the_feet_reach_the_ground() {
        let species = Species::allosaurus();
        let pose = rest_pose(&species);

        let (_, foot) = find(&pose, Part::Foot);
        let drop = -foot.y;

        assert!(
            (drop - species.leg_length).abs() < species.leg_length * 0.2,
            "feet should land within 20% of the hip height {:.2} m, found {:.2} m",
            species.leg_length,
            drop,
        );
    }

    /// The lethal hit scale in DESIGN.md is derived from body length, so the
    /// number in the params has to be the animal you actually get. An
    /// Allosaurus is about 9.5 m, and a creature that assembles to half that
    /// would be scored as something it is not.
    #[test]
    fn the_animal_is_the_length_the_params_claim() {
        let species = Species::allosaurus();
        let pose = rest_pose(&species);

        let (_, nose) = find(&pose, Part::Head);
        let (_, tail_tip) = find(&pose, Part::Tail(2));
        let nose_to_tail = nose.z - tail_tip.z;

        let claimed =
            species.body_length + species.neck_length + species.head_length + species.tail_length;

        // Not exact: the neck rises and the tail droops, so the horizontal
        // extent is a little shorter than the sum of the parts. Within 15% is
        // the test that a part has not been dropped or pointed backwards.
        assert!(
            (nose_to_tail - claimed).abs() < claimed * 0.15,
            "assembled length {nose_to_tail:.2} m should be within 15% of the \
             claimed {claimed:.2} m",
        );
        assert!(
            (8.0..11.0).contains(&nose_to_tail),
            "an Allosaurus should be 8-11 m nose to tail, found {nose_to_tail:.2} m",
        );
    }
    /// Head height is the figure a player judges an animal by before anything
    /// else, and DESIGN.md sizes the species against the player's 1.75 m eye
    /// line. An Allosaurus should look you down.
    #[test]
    fn the_head_is_at_the_height_the_species_should_be() {
        let species = Species::allosaurus();
        let pose = rest_pose(&species);
        let (_, nose) = find(&pose, Part::Head);

        // The root sits `leg_length` above the ground, so ground-relative
        // height is the hip height plus however far the head rises above it.
        let above_ground = species.leg_length + nose.y;

        assert!(
            (2.4..4.0).contains(&above_ground),
            "an Allosaurus's head should sit 2.4-4.0 m up, found {above_ground:.2} m",
        );
        assert!(
            above_ground > 1.75,
            "it should stand taller than the player's eye line, found {above_ground:.2} m",
        );
    }
    /// **"Big ones kill, small ones maim"** — Andrew, 2026-12-03. The scale is
    /// only right if it actually produces that, and the interesting case is
    /// the middle one: an Allosaurus bite you survive and then spend the rest
    /// of the hunt one bite from death, because nothing heals.
    #[test]
    fn the_bite_scale_kills_the_big_ones_and_maims_the_small() {
        let health = crate::player::PlayerParams::default().max_health;
        let bite = |length: f32| {
            // Length is distributed across the parts; only the total matters
            // to the scale, so pile it onto the tail.
            Species {
                tail_length: length - 3.2 - 1.5 - 1.05,
                ..Species::allosaurus()
            }
            .bite_damage()
        };

        // A 2 m Velociraptor: three or four bites.
        let raptor = bite(2.0);
        assert!(
            raptor > health * 0.2 && raptor < health * 0.45,
            "a raptor should take several bites, got {raptor} against {health}",
        );

        // The 9.6 m Allosaurus: survive one, die to the second.
        let allosaurus = Species::allosaurus().bite_damage();
        assert!(
            allosaurus < health,
            "one Allosaurus bite should be survivable, got {allosaurus}",
        );
        assert!(
            allosaurus * 2.0 > health,
            "but the second must kill: {allosaurus} twice against {health}",
        );

        // A 12 m Tyrannosaur and a 15 m Spinosaurus: outright.
        for (name, length) in [("Tyrannosaurus", 12.0), ("Spinosaurus", 15.0)] {
            let fatal = bite(length);
            assert!(
                fatal >= health,
                "{name} at {length} m should kill outright, got {fatal}",
            );
        }

        // Monotonic, or a bigger animal would somehow bite softer.
        let mut hardest = 0.0f32;
        for length in [2.0, 4.0, 6.0, 9.6, 12.0, 15.0, 25.0] {
            let damage = bite(length);
            assert!(
                damage > hardest,
                "{length} m bit softer than something smaller"
            );
            hardest = damage;
        }
    }

    /// **A charge has to beat a sprint.** Andrew chose "no, terrain is the
    /// answer" over winning a footrace, and this is the one number that makes
    /// that true. If it ever slips below the player's sprint, every encounter
    /// collapses into running in a straight line and the whole evasion design
    /// stops mattering — silently, because nothing would look wrong.
    #[test]
    fn a_charge_outruns_a_sprinting_player() {
        let animal = Species::allosaurus();
        let player = crate::player::PlayerParams::default();

        assert!(
            animal.charge_speed > player.sprint_speed,
            "a charge at {} must beat a sprint at {}",
            animal.charge_speed,
            player.sprint_speed,
        );
        // And a wander must not: an animal that patrols at sprint speed is
        // not an animal, it is a hazard.
        assert!(
            animal.walk_speed < player.walk_speed,
            "a wandering animal should be slower than a walking player",
        );
    }

    /// `eye_height` is a shortcut — hip height plus the neck — because
    /// perception runs every frame and cannot walk the pose to find the head.
    /// A shortcut that drifts from the thing it stands in for is the exact
    /// shape of the forelimb bug: two places stating one dimension, disagreeing
    /// silently. Here the animal would simply see over hills it is standing
    /// behind, or be blinded by ground it is standing on.
    #[test]
    fn the_eye_height_shortcut_agrees_with_the_posed_skeleton() {
        for species in [
            Species::allosaurus(),
            // Both shipping species, plus two invented extremes: the tall
            // long-necked thing the later herbivores will be, and something
            // squat and short-necked.
            Species::stegosaurus(),
            Species {
                leg_length: 3.4,
                neck_length: 2.8,
                head_length: 1.6,
                ..Species::allosaurus()
            },
            Species {
                leg_length: 0.8,
                neck_length: 0.5,
                ..Species::allosaurus()
            },
        ] {
            let pose = rest_pose(&species);
            let (_, nose) = find(&pose, Part::Head);
            let posed = species.leg_length + nose.y;
            let shortcut = species.eye_height();

            assert!(
                (posed - shortcut).abs() < species.neck_length * 0.5,
                "eye height {shortcut:.2} m should be within half a neck of the posed head at \
                 {posed:.2} m (legs {:.2}, neck {:.2})",
                species.leg_length,
                species.neck_length,
            );
            assert!(
                shortcut > species.leg_length,
                "the eye must be above the hip, got {shortcut:.2} m over {:.2} m",
                species.leg_length,
            );
        }
    }

    /// A limb attached inside the torso's surface is swallowed by it and simply
    /// does not appear — which is how the Allosaurus shipped without forelimbs
    /// for an hour. The mesh and the skeleton now agree about where the flank
    /// is, and this is what keeps them agreeing.
    #[test]
    fn the_limbs_emerge_from_the_body() {
        // Both species, because the Stegosaurus is nearly twice as thick
        // through the ribs and its limbs have to clear that too.
        for species in [Species::allosaurus(), Species::stegosaurus()] {
            for bone in &skeleton(&species) {
                let (fraction, name) = match bone.part {
                    Part::Thigh => (bone.translation.z / species.body_length, "thigh"),
                    Part::Arm => (bone.translation.z / species.body_length, "forelimb"),
                    _ => continue,
                };

                let flank = body::torso_radius(species.body_radius, fraction);
                let out = bone.translation.x.abs();

                assert!(
                    out > flank * 0.75,
                    "the {} {name} attaches {out:.2} m from the axis but the body is \
                     {flank:.2} m thick there, so it would be buried inside it",
                    species.name,
                );
            }
        }
    }

    /// A limb's length is stated twice: as the mesh handed to the renderer and
    /// as the bone `tip` the pose and these tests measure. When they disagree
    /// you get a limb that is drawn at a fraction of the length the rest of the
    /// code believes it has, which is a bug no assertion about position can
    /// see — the forelimbs were drawn at 0.52 m while the skeleton said 1.64 m.
    /// Both now come from the same constants, and this is what holds them
    /// there.
    #[test]
    fn a_limb_is_drawn_the_length_its_bone_claims() {
        for species in [Species::allosaurus(), Species::stegosaurus()] {
            // The lengths `Parts::build` hands to `body::limb_segment`, keyed
            // by the part that wears the mesh.
            let drawn = |part: Part| match part {
                Part::Thigh => Some(species.leg_length * THIGH_OF_LEG),
                Part::Shin => Some(species.leg_length * SHIN_OF_LEG),
                Part::Arm => Some(species.foreleg_length),
                _ => None,
            };

            for bone in &skeleton(&species) {
                let Some(mesh_length) = drawn(bone.part) else {
                    continue;
                };
                let bone_length = bone.tip.length();

                assert!(
                    (mesh_length - bone_length).abs() < 1e-4,
                    "a {} limb's mesh is {mesh_length:.2} m long but its bone claims \
                     {bone_length:.2} m, so it will be drawn the wrong size",
                    species.name,
                );
            }
        }
    }

    /// A forelimb shorter than the body is thick is a bump, not a limb. This is
    /// the shape of the complaint that caught the half-length arms: the part
    /// was present, attached and outside the flank, and still read as missing.
    #[test]
    fn the_forelimb_is_long_enough_to_read_as_a_limb() {
        for species in [Species::allosaurus(), Species::stegosaurus()] {
            let arm = species.foreleg_length;
            let flank = body::torso_radius(species.body_radius, 0.86);

            assert!(
                arm > flank * 0.75,
                "a {arm:.2} m forelimb on {}'s {flank:.2} m flank reads as a bump",
                species.name,
            );
        }
    }

    /// **The silhouette is the readability requirement.** DESIGN.md asks for a
    /// carnivore recognisable on sight at 150 m, and at that range the only
    /// thing legible is the stance — two legs or four. One number produces it,
    /// so one number can quietly stop producing it: set the Allosaurus's
    /// foreleg to its hind leg in the dev panel and the island becomes
    /// twenty-five indistinguishable quadrupeds with nothing to warn you.
    #[test]
    fn a_carnivore_stands_on_two_legs_and_a_herbivore_on_four() {
        let allosaurus = Species::allosaurus();
        let stegosaurus = Species::stegosaurus();

        assert!(
            forelimb_is_planted(&allosaurus) < 0.1,
            "an Allosaurus should be a biped, got {:.2}",
            forelimb_is_planted(&allosaurus),
        );
        assert!(
            forelimb_is_planted(&stegosaurus) > 0.8,
            "a Stegosaurus should be a quadruped, got {:.2}",
            forelimb_is_planted(&stegosaurus),
        );

        // And the quadruped's forefoot has to actually arrive at the ground,
        // or it is a quadruped that walks on tiptoe through the air. Measured
        // off the posed skeleton, which is the only thing that knows where the
        // shoulder ended up.
        let pose = rest_pose(&stegosaurus);
        let (_, hand) = find(&pose, Part::Arm);
        let gap = stegosaurus.leg_length + hand.y;
        assert!(
            gap.abs() < stegosaurus.leg_length * 0.25,
            "the forefoot should reach the ground within a quarter of the hip height, \
             found {gap:.2} m off it",
        );
    }

    /// Every species on the roster, checked against the rules that make a
    /// roster playable rather than just populated.
    ///
    /// This is the test that earns its keep as species are added, which is the
    /// point of the roster being a list: Andrew, 2026-12-03, "you might have
    /// stegasaours and triceratops plus a couple trexes and a few
    /// allosauruses. Mix and match." Each new animal is three numbers that can
    /// quietly break one of these, and none of them would look wrong on
    /// screen.
    #[test]
    fn every_species_is_a_playable_animal() {
        let sprint = crate::player::PlayerParams::default().sprint_speed;
        let island = Species::island_pool();
        assert_eq!(
            island.len(),
            13,
            "the four first species, Andrew's eight, and the Chasmosaurus"
        );
        // The glacier's mammals, held to the same rules among themselves:
        // a glacier island never carries a dinosaur to be confused with.
        let glacier = Species::glacier_pool();
        assert_eq!(glacier.len(), 15, "fourteen mammals and the Yeti");
        for animal in &glacier {
            assert!(animal.coat.is_some(), "{} has no fur", animal.name);
            // On four legs, or standing up on two with arms: never the
            // theropod's two legs and tucked forelimbs.
            assert!(
                forelimb_is_planted(animal) > 0.8 || animal.stands_upright(),
                "{} is a mammal on two legs",
                animal.name
            );
        }

        for species in [&island, &glacier] {
            for animal in species.iter() {
                let name = &animal.name;

                // **A carnivore's charge must beat a sprint.** Andrew chose
                // "terrain is the answer" over winning a footrace, and this is the
                // one number that makes that true rather than aspirational.
                //
                // A plant-eater is held to a weaker rule on purpose, because the
                // two cases are not the same question: the carnivore rule is about
                // whether the player can *escape*, the herbivore one about whether
                // they can *catch*. A herbivore need not outrun a sprint — the
                // Stegosaurus, at the easy end of DESIGN.md's ordering, does not,
                // and being slightly runnable-down is a fair thing for the
                // easiest animal to be. What it must not be is *trivially* caught,
                // because then the stalk, the wind and the scatter radius all stop
                // mattering and a trophy hunt is a footrace. Within a tenth of a
                // sprint means closing 100 m of flight distance takes minutes.
                let floor = if animal.temperament == behaviour::Temperament::Dangerous {
                    sprint
                } else {
                    sprint * 0.9
                };
                assert!(
                    animal.charge_speed > floor,
                    "{name} runs at {:.1} against a {sprint:.1} sprint, needing {floor:.1}",
                    animal.charge_speed,
                );
                // And a wander must not, or the island reads as permanently
                // alarmed.
                assert!(
                    animal.walk_speed < sprint * 0.5,
                    "{name} wanders at {:.1}, which is a sprint",
                    animal.walk_speed,
                );
                // It has to bite from outside its own head, or the strike lands
                // before the animal is in frame.
                assert!(
                    animal.strike_reach > animal.head_length,
                    "{name} reaches {:.1} m with a {:.1} m head",
                    animal.strike_reach,
                    animal.head_length,
                );
                // A fatal bite needs a telegraph, because the trophy hunter
                // carries no weapon and the warning is the whole of the answer.
                assert!(
                    animal.threaten_seconds > 0.5,
                    "{name} warns for only {:.1} s",
                    animal.threaten_seconds,
                );
                // A carnivore shows its teeth, always, and a herbivore does not
                // gape: the open mouth is the half of that rule that still reads
                // at 150 m, after the teeth are below a pixel. Copying a carnivore
                // to make a herbivore, or the reverse, would quietly break it.
                if animal.shows_teeth() {
                    assert!(
                        animal.gape > 0.3,
                        "{name} is a carnivore with its mouth all but shut ({:.2} rad)",
                        animal.gape,
                    );
                } else {
                    assert!(
                        animal.gape < 0.15,
                        "{name} is a herbivore gaping like a predator ({:.2} rad)",
                        animal.gape,
                    );
                }
            }

            // The roster's difficulty ordering has to be in the numbers, not just
            // in DESIGN.md's prose. The Tyrannosaur is the apex: faster than the
            // Allosaurus and the only one whose bite is outright fatal.
            let health = crate::player::PlayerParams::default().max_health;
            let (allo, rex) = (&Species::allosaurus(), &Species::tyrannosaurus());
            assert!(
                allo.bite_damage() < health,
                "an Allosaurus bite is survivable"
            );
            assert!(rex.bite_damage() >= health, "a Tyrannosaur bite is not");
            assert!(rex.charge_speed > allo.charge_speed, "and it is faster");

            // A Triceratops outruns the entry-level carnivore and not the apex
            // one, which is what puts it at the hard end of the herbivores
            // without needing a new rule.
            let trike = &Species::triceratops();
            assert!(
                trike.charge_speed > allo.charge_speed,
                "a Triceratops should outrun an Allosaurus",
            );
            assert!(
                trike.charge_speed < rex.charge_speed,
                "but not a Tyrannosaur",
            );

            // **Distinguishable on sight**, pair by pair. This is the readability
            // requirement applied to the whole roster rather than to one pair, and
            // it is the one that will break first as species are added, because
            // the natural thing to do with a new animal is copy the nearest one
            // and change its name.
            //
            // The four criteria are the four things legible at range, in the order
            // they become legible as you get closer: stance, then gross size, then
            // height, then **proportion**. Proportion is in the list because the
            // first version of this test left it out and immediately failed on
            // Stegosaurus versus Triceratops — both quadrupeds, 8.9 m against
            // 8.5 m, eye 2.2 m against 2.4 m. That is a correct complaint about a
            // real pair, and the answer is that what tells those two apart is
            // exactly what tells them apart in life: a tiny head on a long deep
            // tail against an enormous head on a short one, 6% of the animal
            // against 22%.
            let head_share = |it: &Species| it.head_length / it.total_length();
            let tail_share = |it: &Species| it.tail_length / it.total_length();
            // And since 2026-12-11, **what it wears**: a crest, a horn, a sail.
            // These are how most of the roster is told apart in life — a
            // Spinosaurus is a Tyrannosaur's size and shape with a sail on — and
            // they are drawn large enough to carry at range. Compared by kind,
            // not by size, because a bigger horn is not a different animal.
            let kinds = |it: &Species| {
                let mut kinds: Vec<_> = it.ornaments.iter().map(std::mem::discriminant).collect();
                kinds.sort_by_key(|kind| format!("{kind:?}"));
                kinds
            };

            for (i, a) in species.iter().enumerate() {
                for b in &species[i + 1..] {
                    let stance = (forelimb_is_planted(a) - forelimb_is_planted(b)).abs() > 0.5;
                    let length = (a.total_length() - b.total_length()).abs()
                        > a.total_length().min(b.total_length()) * 0.2;
                    let height = (a.eye_height() - b.eye_height()).abs()
                        > a.eye_height().min(b.eye_height()) * 0.25;
                    let shape = (head_share(a) - head_share(b)).abs() > 0.08
                        || (tail_share(a) - tail_share(b)).abs() > 0.08;
                    let worn = kinds(a) != kinds(b);
                    assert!(
                        stance || length || height || shape || worn,
                        "{} and {} are the same animal to look at: stance {:.2} vs {:.2}, \
                     {:.1} m vs {:.1} m long, eye {:.1} m vs {:.1} m, head {:.0}% vs \
                     {:.0}%, tail {:.0}% vs {:.0}%",
                        a.name,
                        b.name,
                        forelimb_is_planted(a),
                        forelimb_is_planted(b),
                        a.total_length(),
                        b.total_length(),
                        a.eye_height(),
                        b.eye_height(),
                        head_share(a) * 100.0,
                        head_share(b) * 100.0,
                        tail_share(a) * 100.0,
                        tail_share(b) * 100.0,
                    );
                }
            }
        }
    }

    /// The default island has to be the island DESIGN.md specifies: 2-5
    /// dangerous and 10-20 benign, settled long before there was a roster to
    /// get it wrong with. Easy to break by adding one more species and not
    /// rebalancing the counts, and nothing on screen would say so.
    #[test]
    fn the_default_roster_is_the_island_design_asks_for() {
        let params = CreatureParams::default();
        let dangerous = params.dangerous_count();
        let benign = params.total_count() - dangerous;

        assert!(
            (2..=5).contains(&dangerous),
            "{dangerous} dangerous animals, outside the specified 2-5: {}",
            params.summary(),
        );
        assert!(
            (10..=20).contains(&benign),
            "{benign} benign animals, outside the specified 10-20: {}",
            params.summary(),
        );
        // More than one of each kind, or the mix Andrew asked for is not a
        // mix. This is the assertion that would have failed before the roster
        // existed.
        let carnivores = params
            .roster
            .iter()
            .filter(|it| it.species.temperament == behaviour::Temperament::Dangerous)
            .count();
        assert!(
            carnivores >= 2,
            "a mixed island wants more than one carnivore species"
        );
        assert!(
            params.roster.len() - carnivores >= 2,
            "and more than one herbivore species",
        );
    }

    /// **Every island's roll is an island DESIGN.md allows** — 2-5
    /// dangerous, 10-20 benign, more than one species of each, none twice —
    /// over many seeds; groups come whole; the same seed rolls the same
    /// island; and across the seeds every species turns up somewhere.
    #[test]
    fn every_island_rolls_a_mix_design_allows() {
        for pool in [Species::island_pool(), Species::glacier_pool()] {
            rolls_a_mix_design_allows(&pool);
        }
    }

    fn rolls_a_mix_design_allows(pool: &[Species]) {
        let mut seen = std::collections::HashSet::new();
        for seed in 0..200u32 {
            let roster = roll_roster(pool, seed);
            let params = CreatureParams {
                roster: roster.clone(),
                enabled: true,
                roll: false,
            };
            let dangerous = params.dangerous_count();
            let benign = params.total_count() - dangerous;
            assert!(
                (2..=5).contains(&dangerous) && (10..=20).contains(&benign),
                "seed {seed}: {dangerous} dangerous, {benign} benign — {}",
                params.summary(),
            );
            let hunters = roster
                .iter()
                .filter(|it| it.species.temperament == behaviour::Temperament::Dangerous)
                .count();
            assert!(hunters >= 2 && roster.len() - hunters >= 2, "seed {seed}");
            for it in &roster {
                assert!(
                    seen.insert((seed, it.species.name.clone())),
                    "seed {seed}: {} twice",
                    it.species.name
                );
                assert!(
                    it.count >= it.species.group[0] as usize,
                    "seed {seed}: {} {} is less than a group",
                    it.count,
                    it.species.name
                );
            }
            assert_eq!(
                roster,
                roll_roster(pool, seed),
                "seed {seed} rolls the same"
            );
        }
        for species in pool {
            assert!(
                (0..200u32).any(|seed| seen.contains(&(seed, species.name.clone()))),
                "{} never turns up on an island",
                species.name
            );
        }
    }

    /// **A rare species gets a rare share.** Of two species with the same
    /// group size on one island, the commoner (by `island_weight`) holds more
    /// of it on average. Round-robin extras failed this: a Spinosaurus beside
    /// an Allosaurus got as many animals as the Allosaurus.
    #[test]
    fn a_rare_species_gets_a_smaller_share_than_a_common_one() {
        for pool in [Species::island_pool(), Species::glacier_pool()] {
            let mut pairs = 0;
            for a in &pool {
                for b in &pool {
                    if a.temperament != b.temperament
                        || a.group != b.group
                        || a.island_weight < b.island_weight + 0.3
                    {
                        continue;
                    }
                    let (mut common, mut rare, mut both) = (0usize, 0usize, 0usize);
                    for seed in 0..600u32 {
                        let roster = roll_roster(&pool, seed);
                        let count = |name: &str| {
                            roster
                                .iter()
                                .find(|it| it.species.name == name)
                                .map(|it| it.count)
                        };
                        if let (Some(x), Some(y)) = (count(&a.name), count(&b.name)) {
                            common += x;
                            rare += y;
                            both += 1;
                        }
                    }
                    if both < 10 {
                        continue;
                    }
                    pairs += 1;
                    assert!(
                        common > rare,
                        "{} (weight {}) and {} (weight {}) on {both} islands together: {common} against {rare}",
                        a.name,
                        a.island_weight,
                        b.name,
                        b.island_weight,
                    );
                }
            }
            assert!(pairs > 0, "no pair to compare in this pool");
        }
    }

    /// Every species stands up: head forward of the shoulder and above the
    /// hips, the hind feet on the ground, a quadruped's forefeet too, and the
    /// eye-height shortcut within half a neck of the posed head. The first
    /// four were checked one at a time; eight more at once is when one of
    /// them floats or kneels through the ground and nothing says so.
    #[test]
    fn every_species_stands_on_the_ground() {
        for species in Species::island_pool()
            .into_iter()
            .chain(Species::glacier_pool())
        {
            let name = &species.name;
            let pose = rest_pose(&species);
            let (_, nose) = find(&pose, Part::Head);
            let (_, foot) = find(&pose, Part::Foot);
            let (_, hand) = find(&pose, Part::Arm);
            // Forward of the shoulder, which on an upright animal is nearly
            // straight above the hips.
            assert!(
                nose.z > species.body_length * species.upright.cos() * 0.9,
                "{name}: head behind the shoulder"
            );
            assert!(nose.y > 0.0, "{name}: head below the hips");
            assert!(
                (-foot.y - species.leg_length).abs() < species.leg_length * 0.2,
                "{name}: feet {:.2} m down against legs {:.2} m",
                -foot.y,
                species.leg_length,
            );
            if forelimb_is_planted(&species) > 0.8 {
                let gap = species.leg_length + hand.y;
                assert!(
                    gap.abs() < species.leg_length * 0.25,
                    "{name}: forefoot {gap:.2} m off the ground",
                );
            }
            let posed = species.leg_length + nose.y;
            assert!(
                (posed - species.eye_height()).abs() < species.neck_length * 0.5,
                "{name}: eye {:.2} m against a posed head at {posed:.2} m",
                species.eye_height(),
            );
        }
    }

    /// The Brachiosaurus's head is higher than anything else's, and higher
    /// than a palm — its neck rise is what makes it one.
    #[test]
    fn the_brachiosaurus_carries_its_head_high() {
        let brachio = Species::brachiosaurus();
        let pose = rest_pose(&brachio);
        let (_, nose) = find(&pose, Part::Head);
        let head = brachio.leg_length + nose.y;
        assert!(head > 9.0, "its head is only {head:.1} m up");
        for other in Species::island_pool() {
            if other.name != brachio.name {
                let (_, theirs) = find(&rest_pose(&other), Part::Head);
                assert!(
                    other.leg_length + theirs.y < head,
                    "{} looks it in the eye",
                    other.name
                );
            }
        }
    }

    /// **A chosen quarry is on the island** — Andrew, 2026-12-14: "at least
    /// one is guaranteed to spawn" — for every species of both pools over
    /// many seeds, first in the roster so it is placed first, in at least a
    /// whole group, and without breaking anything else the roll promises:
    /// 2-5 dangerous, 10-20 benign, whole groups, no species twice, the same
    /// island for the same seed. No quarry is the plain roll.
    #[test]
    fn a_chosen_quarry_is_always_on_the_island() {
        for pool in [Species::island_pool(), Species::glacier_pool()] {
            for seed in 0..200u32 {
                assert_eq!(
                    roll_roster_with(&pool, seed, None),
                    roll_roster(&pool, seed)
                );
            }
            for quarry in &pool {
                for seed in 0..200u32 {
                    let roster = roll_roster_with(&pool, seed, Some(&quarry.name));
                    let params = CreatureParams {
                        roster: roster.clone(),
                        enabled: true,
                        roll: false,
                    };
                    let dangerous = params.dangerous_count();
                    let benign = params.total_count() - dangerous;
                    let what = format!("{} on seed {seed}: {}", quarry.name, params.summary());
                    assert_eq!(roster[0].species.name, quarry.name, "{what}");
                    assert!(roster[0].count >= quarry.group[0].max(1) as usize, "{what}");
                    assert!(
                        (2..=5).contains(&dangerous) && (10..=20).contains(&benign),
                        "{dangerous} dangerous, {benign} benign — {what}"
                    );
                    let mut names = std::collections::HashSet::new();
                    for it in &roster {
                        assert!(names.insert(it.species.name.clone()), "twice: {what}");
                        assert!(
                            it.count >= it.species.group[0].max(1) as usize,
                            "less than a group: {what}"
                        );
                        assert!(
                            pool.iter().any(|p| p.name == it.species.name),
                            "from another island: {what}"
                        );
                    }
                    assert_eq!(
                        roster,
                        roll_roster_with(&pool, seed, Some(&quarry.name)),
                        "{what}"
                    );
                }
            }
            // A species from the other island is not forced onto this one.
            let stranger = if pool[0].name == Species::island_pool()[0].name {
                Species::woolly_mammoth()
            } else {
                Species::tyrannosaurus()
            };
            assert_eq!(
                roll_roster_with(&pool, 7, Some(&stranger.name)),
                roll_roster(&pool, 7)
            );
        }
    }
}
