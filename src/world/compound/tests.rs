use super::*;
use crate::creatures::{Population, Species};
use crate::world::heightfield::{Biome, SEA_LEVEL};

/// A compound on a made-up pad at the origin, gate to the south (-Z), so the
/// geometry tests do not depend on where any island put one.
fn test_compound() -> Compounds {
    let pad = Pad {
        centre: Vec2::ZERO,
        half: 26.0,
        blend: 20.0,
        level: 10.0,
    };
    Compounds::lay_out(
        &[pad],
        &CompoundShape::default(),
        Vec2::new(0.0, -500.0),
        36.0,
    )
}

fn raptor() -> Body {
    Body::of(&Species::velociraptor(), &SteeringParams::default())
}

fn allosaurus() -> Body {
    Body::of(&Species::allosaurus(), &SteeringParams::default())
}

fn hunter() -> Body {
    Body::hunter(&PlayerParams::default())
}

/// The island and its drop zone, as the world builder makes them.
fn island(seed: u32) -> (Heightfield, TerrainParams, Vec3) {
    let terrain = TerrainParams {
        seed,
        ..TerrainParams::default()
    };
    let mut field = Heightfield::generate(&terrain);
    let drop = field.find_drop_zone();
    cut_compounds(&mut field, &terrain, &LavaParams::default(), drop);
    (field, terrain, drop)
}

/// Same seed, same compounds: they are hashed from the seed, like the
/// volcano, so an island is always the island it was.
#[test]
fn siting_is_deterministic_and_finds_both_compounds() {
    let terrain = TerrainParams::default();
    let field = Heightfield::generate(&terrain);
    let drop = field.find_drop_zone();
    let lava = LavaParams::default();
    let first = site_compounds(&field, &terrain, &lava, drop);
    let second = site_compounds(&field, &terrain, &lava, drop);
    assert_eq!(first, second);
    assert_eq!(first.len(), 2, "the default island should carry two");
    assert!(
        first[0].centre.distance(first[1].centre) >= terrain.compounds.separation,
        "two compounds {:.0} m apart",
        first[0].centre.distance(first[1].centre),
    );
}

/// The hard rules, over a run of seeds: off the drop zone, clear of the
/// volcano, its lava, the lake and the sea, and the yard actually level.
#[test]
fn compounds_keep_off_the_drop_zone_the_lava_and_the_water() {
    let lava = LavaParams::default();
    let mut placed = 0;
    for seed in 0..10u32 {
        let (field, terrain, drop) = island(seed);
        let siting = &terrain.compounds;
        let flow = field
            .volcano()
            .and_then(|site| crate::world::volcano::trace_flow(&field, site, &lava));
        for pad in field.pads() {
            placed += 1;
            assert!(
                pad.centre.distance(drop.xz()) >= siting.drop_zone_clearance,
                "seed {seed}: a compound {:.0} m from the drop zone",
                pad.centre.distance(drop.xz()),
            );
            if let Some(volcano) = field.volcano() {
                assert!(
                    pad.centre.distance(volcano.center) > volcano.radius + pad.half,
                    "seed {seed}: a compound on the volcano",
                );
            }
            if let Some(trace) = &flow {
                for step in &trace.steps {
                    assert!(
                        step.centre.distance(pad.centre) > pad.half + pad.blend + step.width,
                        "seed {seed}: lava runs through a compound",
                    );
                }
            }
            // Dry and level: every point of the square at the pad's level,
            // every point of the blend above the water.
            for i in -10..=10 {
                for j in -10..=10 {
                    let reach = pad.half + pad.blend;
                    let at = pad.centre + Vec2::new(i as f32, j as f32) * (reach / 10.0);
                    let h = field.height_at(at.x, at.y);
                    assert!(h > SEA_LEVEL + 1.0, "seed {seed}: water at {at:?}");
                    if (at - pad.centre).abs().max_element() <= pad.half - 4.0 {
                        assert!(
                            (h - pad.level).abs() < 1e-3,
                            "seed {seed}: the yard is {h} at {at:?}, not {}",
                            pad.level,
                        );
                    }
                }
            }
        }
    }
    assert!(placed >= 12, "only {placed} compounds over ten islands");
}

/// Cutting the pads changes nothing anyone has already read: the drop zone
/// found again is the same spot, and the lava traced again runs the same way.
#[test]
fn cutting_the_pads_moves_neither_the_drop_zone_nor_the_lava() {
    let lava = LavaParams::default();
    for seed in [0xC0FFEE, 9, 15] {
        let terrain = TerrainParams {
            seed,
            ..TerrainParams::default()
        };
        let mut field = Heightfield::generate(&terrain);
        let drop = field.find_drop_zone();
        let before = field
            .volcano()
            .and_then(|site| crate::world::volcano::trace_flow(&field, site, &lava))
            .map(|trace| trace.steps.iter().map(|s| s.centre).collect::<Vec<_>>());
        cut_compounds(&mut field, &terrain, &lava, drop);
        assert_eq!(field.find_drop_zone(), drop, "seed {seed}");
        let after = field
            .volcano()
            .and_then(|site| crate::world::volcano::trace_flow(&field, site, &lava))
            .map(|trace| trace.steps.iter().map(|s| s.centre).collect::<Vec<_>>());
        assert_eq!(before, after, "seed {seed}: the lava changed course");
    }
}

/// The glacier gets them by default (Andrew, 2026-12-14) and none when told
/// not to, and zero means zero.
#[test]
fn the_glacier_and_a_count_of_zero_get_no_compounds() {
    for terrain in [
        TerrainParams {
            biome: Biome::Glacier,
            compounds: CompoundSiting {
                on_glacier: false,
                ..CompoundSiting::default()
            },
            ..TerrainParams::default()
        },
        TerrainParams {
            compounds: CompoundSiting {
                count: 0,
                ..CompoundSiting::default()
            },
            ..TerrainParams::default()
        },
    ] {
        let field = Heightfield::generate(&terrain);
        let drop = field.find_drop_zone();
        assert!(site_compounds(&field, &terrain, &LavaParams::default(), drop).is_empty());
    }
    let glacier = TerrainParams {
        biome: Biome::Glacier,
        compounds: CompoundSiting {
            on_glacier: true,
            ..CompoundSiting::default()
        },
        ..TerrainParams::default()
    };
    let field = Heightfield::generate(&glacier);
    let drop = field.find_drop_zone();
    assert!(!site_compounds(&field, &glacier, &LavaParams::default(), drop).is_empty());
}

/// The gate faces the drop zone, so the walk from the landing ends at it.
#[test]
fn the_gate_faces_the_drop_zone() {
    let compounds = test_compound();
    let gate = compounds.sites[0].gate;
    assert!(
        gate.centre.y < -10.0,
        "gate at {:?} with the drop zone south",
        gate.centre
    );
    assert_eq!(inward_from(Vec2::ZERO, Vec2::new(300.0, 20.0)), Vec2::NEG_X);
}

/// Walls stop a body, whichever side it comes from, and what it walks under
/// does not.
#[test]
fn walls_push_a_body_out_and_the_catwalk_is_walked_under() {
    let compounds = test_compound();
    let site = &compounds.sites[0];
    let body = hunter();
    let feet = site.level;
    // In the east wall's centre, from inside and from outside.
    for x in [17.5, 18.4] {
        let out = compounds.push_out(Vec2::new(x, 0.0), feet, &body, 0.0);
        let inner = site.half - site.wall_thickness * 0.5;
        let outer = site.half + site.wall_thickness * 0.5;
        assert!(
            out.x <= inner - body.radius + 1e-3 || out.x >= outer + body.radius - 1e-3,
            "a hunter at x = {x} was left at {out:?}, in the wall",
        );
    }
    // Under the deck: the deck is 2.55 m up and the hunter is shorter.
    let under = Vec2::new(
        (site.deck.min.x + site.deck.max.x) * 0.5,
        (site.deck.min.z + site.deck.max.z) * 0.5 - 0.3,
    );
    let moved = compounds.push_out(under, feet, &body, 0.0);
    assert!(
        moved.distance(under) < 0.35,
        "walked under the catwalk and was pushed {:.2} m",
        moved.distance(under)
    );
    // The building is solid.
    let b = site.building;
    let middle = Vec2::new((b.min.x + b.max.x) * 0.5, (b.min.z + b.max.z) * 0.5);
    let out = compounds.push_out(middle, feet, &body, 0.0);
    assert!(
        !(out.x > b.min.x + 0.3
            && out.x < b.max.x - 0.3
            && out.y > b.min.z + 0.3
            && out.y < b.max.z - 0.3),
        "left inside the building at {out:?}"
    );
}

/// What is underfoot: the roof for someone on it, the ground for someone
/// below it, the stair's tread for the hunter and nothing for a raptor.
#[test]
fn floors_are_the_roof_the_deck_and_the_stair_for_whoever_can_stand_there() {
    let compounds = test_compound();
    let site = &compounds.sites[0];
    let roof = site.ladder.roof;
    let top = site.ladder.top;
    assert_eq!(
        compounds.floor_under(top, roof, &hunter(), 0.0),
        Some(roof),
        "standing on the roof"
    );
    assert_eq!(
        compounds.floor_under(top, site.level, &hunter(), 0.0),
        None,
        "the roof is no floor to someone on the ground below it",
    );
    // Halfway up the stair.
    let stair = site.stair;
    let middle = (stair.min + stair.max) * 0.5;
    let tread = stair.height_at(middle);
    assert!((tread - (stair.low + stair.high) * 0.5).abs() < 0.05);
    assert_eq!(
        compounds.floor_under(middle, tread - 0.1, &hunter(), 0.0),
        Some(tread)
    );
    assert_eq!(
        compounds.floor_under(middle, tread - 0.1, &raptor(), 0.1),
        None,
        "a raptor has no business on the stair"
    );
    // The top of the stair meets the deck.
    let deck = site.deck.max.y;
    assert!((stair.high - deck).abs() < 1e-4);
}

/// The gate's cycle, by the clock: open in `gate_open_seconds`, held
/// `gate_hold_seconds` after the hunter goes, shut `gate_close_seconds` after
/// that — and open again if they come back while it is closing.
#[test]
fn the_gate_opens_holds_and_closes_slowly() {
    let params = CompoundParams::default();
    let mut gate = test_compound().sites[0].gate;
    let dt = 0.05;
    let mut t = 0.0;
    while gate.open < 1.0 && t < 30.0 {
        gate.advance(true, dt, &params);
        t += dt;
    }
    assert!(
        (t - params.gate_open_seconds).abs() < 0.11,
        "opened in {t:.2} s"
    );
    assert!((gate.gap() - gate.width).abs() < 1e-4);

    let mut t = 0.0;
    while gate.open >= 1.0 && t < 30.0 {
        gate.advance(false, dt, &params);
        t += dt;
    }
    assert!((t - params.gate_hold_seconds).abs() < 0.16, "held {t:.2} s");
    // Half closed, the hunter comes back: it opens again.
    let mut t = 0.0;
    while gate.open > 0.5 {
        gate.advance(false, dt, &params);
        t += dt;
    }
    assert!((t - params.gate_close_seconds * 0.5).abs() < 0.2);
    gate.advance(true, dt, &params);
    assert!(gate.opening, "the hunter came back and it did not reopen");
    // A raptor at the gate is not the hunter: it never opens for one.
    let mut shut = test_compound().sites[0].gate;
    for _ in 0..200 {
        shut.advance(false, dt, &params);
    }
    assert_eq!(shut.open, 0.0);
    assert_eq!(shut.gap(), 0.0);
}

/// DESIGN.md's body-size tests: a raptor through an open gate and not a
/// crack; nothing without hands up a ladder or a 55° stair; a gentler stair
/// lets it up, and a wide body cannot squeeze up a narrow one at any pitch.
#[test]
fn body_size_decides_who_passes_and_who_climbs() {
    let params = CompoundParams::default();
    let mut gate = test_compound().sites[0].gate;
    gate.open = 1.0;
    assert!(gate.lets_through(&raptor(), params.body_clearance));
    assert!(gate.lets_through(&allosaurus(), params.body_clearance));
    gate.open = 0.15;
    assert!(gate.gap() < raptor().width());
    assert!(!gate.lets_through(&raptor(), params.body_clearance));
    assert!(gate.lets_through(&hunter(), 0.0) == (gate.gap() >= hunter().width()));

    let stair = test_compound().sites[0].stair;
    assert!(hunter().takes_stair(&stair, 0.0));
    assert!(
        !raptor().takes_stair(&stair, params.body_clearance),
        "55° is too steep"
    );
    let gentle = Ramp {
        pitch: 35f32.to_radians(),
        ..stair
    };
    assert!(raptor().takes_stair(&gentle, params.body_clearance));
    let tyrannosaur = Body::of(&Species::tyrannosaurus(), &SteeringParams::default());
    assert!(
        !tyrannosaur.takes_stair(&gentle, params.body_clearance),
        "too wide"
    );
    assert!(!raptor().climbs && hunter().climbs);
}

/// On the roof, the raptor cannot follow and cannot reach: treed, and the
/// foot of the "tree" is under the hunter. An Allosaurus cannot follow either,
/// but bites the hunter at the roof's edge and waits while they are in the
/// middle of it.
#[test]
fn the_roof_is_out_of_a_raptors_reach_and_an_allosaurus_needs_the_edge() {
    let compounds = test_compound();
    let site = &compounds.sites[0];
    let eye_height = PlayerParams::default().stand_eye_height;
    let on_roof = |at: Vec2| {
        let feet = Vec3::new(at.x, site.ladder.roof, at.y);
        (feet, feet + Vec3::Y * eye_height)
    };
    let below = site.ladder.foot;
    let b = site.building;
    let middle = Vec2::new((b.min.x + b.max.x) * 0.5, (b.min.z + b.max.z) * 0.5);
    let edge = Vec2::new(b.max.x - 0.2, middle.y);

    for at in [middle, edge, site.ladder.top] {
        let (feet, eye) = on_roof(at);
        assert_eq!(
            compounds.out_of_reach(feet, eye, below, &raptor(), 0.1),
            Some(at),
            "a raptor reached the hunter at {at:?} on the roof",
        );
    }
    let (feet, eye) = on_roof(middle);
    assert!(
        compounds
            .out_of_reach(feet, eye, below, &allosaurus(), 0.1)
            .is_some()
    );
    let (feet, eye) = on_roof(edge);
    assert!(
        compounds
            .out_of_reach(feet, eye, below, &allosaurus(), 0.1)
            .is_none(),
        "an Allosaurus should bite at the roof's edge"
    );

    // On the catwalk: the raptor cannot take the stair, and the deck is
    // above its bite.
    let deck = site.deck;
    let on_deck = Vec3::new(
        (deck.min.x + deck.max.x) * 0.5,
        deck.max.y,
        (deck.min.z + deck.max.z) * 0.5,
    );
    assert!(
        compounds
            .out_of_reach(
                on_deck,
                on_deck + Vec3::Y * eye_height,
                below,
                &raptor(),
                0.1
            )
            .is_some()
    );
    // On the yard floor, nothing is out of reach of anything inside.
    let yard = Vec3::new(5.0, site.level, 0.0);
    assert_eq!(
        compounds.out_of_reach(yard, yard + Vec3::Y * eye_height, below, &raptor(), 0.1),
        None
    );
}

/// A shut gate between them is a tree too: wait at the gate. Open, the
/// raptor is routed through it.
#[test]
fn a_shut_gate_keeps_a_raptor_out_and_an_open_one_routes_it_in() {
    let mut compounds = test_compound();
    let inside = Vec3::new(4.0, 10.0, 4.0);
    let eye = inside + Vec3::Y * 1.75;
    let outside = Vec2::new(0.0, -60.0);
    let gate = compounds.sites[0].gate;
    assert_eq!(
        compounds.out_of_reach(inside, eye, outside, &raptor(), 0.1),
        Some(gate.outer()),
    );
    assert_eq!(
        compounds.route(outside, inside.xz(), &raptor(), 0.1),
        Route::Blocked(gate.outer())
    );
    compounds.sites[0].gate.open = 1.0;
    let gate = compounds.sites[0].gate;
    assert_eq!(
        compounds.out_of_reach(inside, eye, outside, &raptor(), 0.1),
        None
    );
    assert_eq!(
        compounds.route(outside, inside.xz(), &raptor(), 0.1),
        Route::Via(gate.outer())
    );
    assert_eq!(
        compounds.route(gate.outer(), inside.xz(), &raptor(), 0.1),
        Route::Via(gate.inner()),
        "at the gap, it goes on through"
    );
    assert_eq!(
        compounds.route(
            gate.inner() + Vec2::new(0.0, 2.0),
            inside.xz(),
            &raptor(),
            0.1
        ),
        Route::Direct
    );
    // And out again, from inside, to somewhere outside.
    assert_eq!(
        compounds.route(inside.xz(), outside, &raptor(), 0.1),
        Route::Via(gate.inner())
    );
}

/// Rounds stop in the palisade; a line over it is clear; a line through it
/// is not.
#[test]
fn rounds_and_sight_stop_at_the_walls() {
    let compounds = test_compound();
    let site = &compounds.sites[0];
    let outer = site.half + site.wall_thickness * 0.5;
    let from = Vec3::new(30.0, site.level + 1.6, 0.0);
    let stop = compounds.ray_stops(from, Vec3::NEG_X, 100.0);
    assert!(
        (stop - (30.0 - outer)).abs() < 0.01,
        "stopped after {stop:.2} m, the wall is {:.2} m off",
        30.0 - outer
    );
    let inside = Vec3::new(5.0, site.level + 1.0, 0.0);
    assert!(compounds.sight_blocked(from, inside));
    let high = Vec3::new(30.0, site.level + 30.0, 0.0);
    let over = Vec3::new(30.0, site.level + 30.0, 60.0);
    assert!(!compounds.sight_blocked(high, over));
    // Shooting down into the yard over the wall, from a height.
    assert_eq!(
        compounds.ray_stops(high, Vec3::NEG_Y, 10.0),
        10.0,
        "nothing built at 30 m east"
    );
}

/// Steering sees the wall: a heading straight into it is a hit, one along
/// it is not, and one away from it while touching it is not either.
#[test]
fn steering_sees_a_wall_ahead() {
    let compounds = test_compound();
    let body = raptor();
    let from = Vec2::new(10.0, 0.0);
    let hit = compounds.walks_into(from, Vec2::X, 10.0, 10.0, &body, 0.1);
    assert!(
        hit.is_some_and(|t| (t - (17.7 - 10.0 - body.radius)).abs() < 0.05),
        "{hit:?}"
    );
    assert_eq!(
        compounds.walks_into(from, Vec2::Y, 5.0, 10.0, &body, 0.1),
        None
    );
    let touching = Vec2::new(17.7 - body.radius + 0.01, 0.0);
    assert_eq!(
        compounds.walks_into(touching, Vec2::NEG_X, 5.0, 10.0, &body, 0.1),
        None
    );
}

/// `E` at the foot climbs, taking `ladder_seconds`; `E` on the way turns
/// round; `E` at the top climbs down.
#[test]
fn the_ladder_takes_time_and_e_goes_both_ways() {
    let seconds = CompoundParams::default().ladder_seconds;
    let mut ladder = LadderClimb::default();
    assert_eq!(ladder.advance(true, None, None, 0.1, seconds), None);
    assert!(!ladder.holds_the_player());
    ladder.advance(true, Some(0), None, 0.1, seconds);
    assert!(ladder.holds_the_player());
    let mut t = 0.0;
    let mut landed = None;
    while landed.is_none() && t < 10.0 {
        landed = ladder.advance(false, None, None, 0.05, seconds);
        t += 0.05;
    }
    assert_eq!(landed, Some(ladder::Landing::Roof(0)));
    assert!((t - seconds).abs() < 0.1, "climbed in {t:.2} s");

    ladder.advance(true, None, Some(0), 0.1, seconds);
    ladder.advance(false, None, None, 0.3, seconds);
    // Turn round half way down and go back up.
    ladder.advance(true, None, None, 0.05, seconds);
    let mut landed = None;
    while landed.is_none() {
        landed = ladder.advance(false, None, None, 0.05, seconds);
    }
    assert_eq!(landed, Some(ladder::Landing::Roof(0)));
}

/// An island with compounds and no pack gets one, in place of a predator, at
/// a pack's size; an island that already has raptors keeps its roll.
#[test]
fn an_island_with_compounds_always_has_a_pack() {
    let (field, _, _) = island(0xC0FFEE);
    assert!(!field.pads().is_empty());
    let pool = Species::island_pool();
    let mut roster = vec![
        Population {
            species: Species::allosaurus(),
            count: 1,
        },
        Population {
            species: Species::tyrannosaurus(),
            count: 1,
        },
        Population {
            species: Species::stegosaurus(),
            count: 6,
        },
    ];
    ensure_a_pack(&mut roster, &pool, &field, &CompoundParams::default(), None);
    let pack = roster
        .iter()
        .find(|it| it.species.name == "Velociraptor")
        .expect("a raptor pack")
        .clone();
    assert!((2..=4).contains(&pack.count));
    assert_eq!(roster.len(), 3);

    let before = roster.clone();
    ensure_a_pack(&mut roster, &pool, &field, &CompoundParams::default(), None);
    assert_eq!(roster, before);
    // And the pack's territory starts by a compound.
    let haunt = haunt(&field, &CompoundParams::default(), &pack.species, 1).expect("a haunt");
    let nearest = field
        .pads()
        .iter()
        .map(|pad| pad.centre.distance(haunt))
        .fold(f32::MAX, f32::min);
    assert!(nearest < 250.0, "a pack {nearest:.0} m from any compound");
}
