# Rustivores MegaPack — Design Record

A modern Rust remake that combines all four classic Carnivores games into a
single title: **Carnivores** (1998), **Carnivores 2** (1999), **Carnivores:
Ice Age** (2001) and **Carnivores: Cityscape** (2002).

Not a faithful port. No original game data is used, read, or redistributed —
every asset here is either authored procedurally or sourced from
public-domain (CC0) libraries. See [Art & Licensing](#art--licensing).

---

## Locked decisions

| Area | Decision |
|---|---|
| Language / engine | Rust + [Bevy](https://bevyengine.org) 0.20 |
| Physics | avian3d 0.8 |
| Dev tooling | bevy_egui + bevy-inspector-egui live tuning panel |
| View | First person, mouse + keyboard, single player. Third person for the playable dinosaur in Siege. |
| Structure | Lodge hub → choose world, area, objective, loadout |
| Progression | **How many** trophies a hunter has taken over time widens the weapon selection. No per-species point values — see "Trophies count, but they are not worth points". |
| Modes | **Hunt** (three islands, simulation rules) and **Siege** (Detroit, action rules — human *or* dinosaur) |
| Platform | Windows 10 / 11, native |
| Perf target | 1080p, 30 fps average on Intel UHD integrated graphics, no second below 24 |
| Perf ceiling | Scales up automatically on discrete GPUs |
| Tuning | Hot-reloaded data files + in-game panel. **Never** source edits. |
| Island size | 3 km square |
| Visual fidelity | Explicitly **not** a release gate. Gameplay completeness ships first; visuals are augmented afterwards. |
| Publication | **Public on GitHub** from 2026-12-02, at Andrew's instruction. Supersedes the earlier decision to stay local until all three settings were finalised. |

### Visuals are a second pass, not a gate

The first release is judged on whether the game *plays*: all three settings,
both modes, creatures that perceive and react, progression that persists.
Art and aesthetics get augmented after that, and no visual shortfall is
allowed to hold up a milestone.

This is a remake of games from 1998–2002. The bar for "good enough" is the
flat-shaded, fog-bounded look those games had, which the current renderer
already clears. Known visual debt — untextured terrain, flat sky, LOD seams,
a 4 m terrain grid — is recorded in RESUME_TOMORROW.md and stays recorded
rather than being worked on opportunistically.

Two things are **not** covered by this and remain real requirements, because
they are gameplay rather than decoration:

- **Audio.** Footstep noise by surface, scent and sound propagation and the
  SFX/music buses are perception mechanics in Hunt mode, not polish.
- **Readability.** Anything the player must be able to see to make a decision
  — a predator's silhouette against terrain, the edge of cover, where lava
  starts — is gameplay. Detail that merely looks nice is not.

### Two modes, one engine

The source games disagree about what kind of game this is. The three island
games are patient stalking simulators; Cityscape is an urban action shooter.
Rather than averaging them into something that is neither, the two rulesets
stay explicitly separate and share their underlying systems.

**Hunt mode** — islands. Slow and quiet. Wind direction carries your scent,
footstep noise propagates by surface type, animals perceive you through
sight/scent/sound and react by fleeing, posturing, or charging. Large
predators kill you in one or two hits. Success is measured by stealth and shot
placement, not kill count.

**Ammunition is unlimited**, and the mode still works, because the thing
shooting costs you is not supply but *attention*: every shot pulls every
dangerous creature within 300 m closer (see "Gunfire" below). That is a better
constraint than scarcity. A dwindling ammo counter is bookkeeping the player
manages in a menu; a predator that is 30 m nearer every time you pull the
trigger is the same restraint enforced by the world, legible at a glance, and
entirely under the player's control. Shot placement matters more than ever —
not because bullets are precious, but because a clean kill is quiet and a
sloppy one is a conversation.

**Siege mode** — Detroit. Same perception and locomotion systems, different
rules on top: tighter sightlines, verticality, more ammunition, objective
timers, civilian-evacuation and containment goals. Dinosaurs read as a
hazard loose in a city rather than as game animals.

---

## Worlds

### 1–2. The islands (Carnivores / Carnivores 2 era)

Two large islands of Mesozoic terrain, each with **two walled compounds**:
the tropical one, and **arid badlands** with one or two oases (Andrew,
2026-12-17; see M7 in the roadmap). Compounds are nominally safe: ammunition, a
re-outfit bench, and an extraction pad. But the gate seals imperfectly, and a
raptor that gets inside will hunt you through the compound until you reach
geometry it cannot follow you onto — a roof, a catwalk, a pipe gap too narrow
for its body. That "too small or too high" escape is a real mechanic, not a
scripted beat: predator navigation is driven by body-size volume tests
against the navmesh, so any sufficiently tight or elevated space is genuinely
safe, including ones we never explicitly designed as such.

**Andrew's calls for the compound, 2026-12-11** (built at M4, after a
gameplay polish pass and the M1 visual debt, in that order):

- **The raptor is a new procedural Velociraptor, hunting in packs of 2–4** —
  about 2 m, fast, three or four bites to kill you (the bite table below).
- **A gate leaks because it cycles.** It opens for the hunter and closes
  slowly; anything close behind can slip through. The incursion is caused by
  the player's own timing, not a dice roll.
- **Two escapes: a roof reached by ladder** (`E`, the same as a tree; a
  raptor cannot climb a ladder) **and a catwalk**, a raised walkway reached
  by stairs too steep or narrow for one.

#### The compound, as built (2026-12-14)

Code lives in `src/world/compound/`. The `Compounds` resource is **the single
authority on built geometry**, in the same way the heightfield is the single
authority on the ground. Walls, the building, the catwalk, the stair, the
ladders and the gate's current opening are all held there as plain
boxes and ramps. Player collision (`push_out`, `floor_under`), creature
steering (`Walls`, `steer_goal`), sight (`sight_blocked`), bullets
(`ray_stops`) and the minimap all ask it. Nothing re-derives a wall.

- **The ground is cut first, then built on.** `cut_compounds` runs in
  `build_world` straight after `find_drop_zone`. It levels each pad to
  its mean height, adds an apron, and blends the pad into the hillside.
  It cannot live inside `Heightfield::generate`, because siting has to
  avoid the lava flow and the flow needs `LavaParams`. For the same
  reason, `volcano::trace_flow` was split out of `build_flow`, so siting and
  the flow mesh read one trace. `find_drop_zone` skips anything near a pad,
  so the drop zone does not move after the cut. Foliage, grass and rocks are
  never placed on a pad.
- **Siting** (`CompoundSiting`): two per tropical island, none on the
  glacier for now (`on_glacier` defaults to false). Candidates are hashed
  points scored on relief and on distance from the drop zone (600 m
  preferred, 260 m minimum). Compounds are kept 450 m apart and 60 m from
  lava. `max_relief` is 24 m, not 12, because the default island is rugged
  and its flattest candidate measured 12.7 m. The cost is that some pads cut
  a visible bank into a hillside.
- **The gate faces the drop zone** on whichever axis is nearer. The door
  slides sideways: it opens in 2 s, holds 3 s after the hunter leaves its 5 m
  trigger, and closes over 9 s. It opens for the hunter only, and not
  in noclip or after the session ends. The slow close is the leak.
- **Who fits where** (`Body`): every animal and the hunter are tested as a
  body (radius × 1.5, plus how high they can step and climb). A gap admits
  a body if `width + clearance <= gap`. No animal climbs a ladder. A stair can
  be used by anything that climbs, or by a body that fits and can manage the
  pitch. The stair is 55° and 0.9 m wide, steeper than
  `SteeringParams::max_steepness` (about 46°), so it is closed to every
  animal for the reason the design gives, not because of a special case.
- **Being on the roof is being up a tree.** `Compounds::hunter_as_seen`
  gives each creature its own copy of `HunterSignals`. It is marked `treed`
  when the hunter stands somewhere that animal cannot follow and cannot bite
  up to (measured from the edge), or when a shut gate stands between them.
  The existing besiege-and-give-up rules then apply unchanged. An
  Allosaurus can still reach a hunter at the roof edge.
- **Routing is a one-portal-per-room graph.** An animal outside heads for the
  gate's outer waypoint, then the inner one, then the hunter, and the
  reverse on the way out. Local steering avoids walls with a penalty in
  `steer_with`. See "Why no navmesh yet": a compound did not need a navmesh.
- **Raptors come to the compound.** When an island has pads,
  `ensure_a_pack` swaps the last dangerous population for a pack hunter, and
  pack territories are anchored 90 m (`haunt_distance`) outside a pad.
- **The ladder** works like a tree: `E` within reach takes you up or down
  in 2.2 s.
- **The bite reach was fixed along the way.** `strike_the_hunter` used to
  measure to the hunter's eye, which meant a 2 m raptor could never bite a
  standing hunter. It now measures to the nearest point between the feet
  and the eye (`HunterSignals.feet`). This changes how small predators behave
  everywhere, not only at a compound.
- **No re-outfit bench, and extraction stays at the obelisk.** This
  follows the hub decision below.

Tunables: `CompoundSiting`, `CompoundShape` and `CompoundParams`, all in the
F1 panel's World section and saved with settings. Changing siting or shape
rebuilds the island. Self-tests: `--view-compound` (five screenshots) and
`--compound-test` (gate timing, wall shoulder, raptor incursion, ladder,
siege give-up, sight and a bullet against the palisade).

**Volcanoes are randomised per island.** Some seeds have one, some do not —
a landmark that is always present stops being a landmark. When one is placed
it is cut into the heightfield rather than dropped on as a prop, so terrain
collision, foliage exclusion, surface classification and the minimap all
understand it with no special cases. A molten crater and a lava flow traced
down the real downhill gradient sit on top. Siting is scored rather than
filtered — a volcano lost among the island's peaks is not a landmark, so
candidates are ranked on how far they tower over their surroundings.

**Lava is lethal.** Walking into the crater or across the flow kills you in
about a second and a half. It is the one environmental hazard on the islands,
and it exists partly to make the volcano mean something tactically: a predator
chasing you across the flank is a situation with two ways to die.

The Detroit generator never places one.

**Islands without a volcano get a lake instead,** so every island has one
feature worth walking towards. Like the volcano it is cut into the
heightfield, but unlike the volcano it needed no renderer, no material and no
new rules: the basin is simply dug below sea level, so the sea plane that
already spans twelve world widths fills it, surface classification already
calls the floor seabed and keeps foliage out of the water, and drop-zone
finding already refuses to put the player below the waterline. A lake *above*
sea level would have needed its own water surface, its own shoreline rule and
its own foliage exclusion.

Siting wants low, flat, enclosed ground — the one hard requirement is a dry
rim, so the lake has a shore of its own. Low flat ground on these islands is
usually coastal, so lakes often read as a lagoon or a cove rather than an
inland lake, which is fine and deliberate; forcing them inland bought nothing
a player would notice and added a siting rule that could start rejecting
seeds as the terrain parameters move.

**Island outlines are randomised too.** A quarter of seeds come out as a
crescent — a cookie with a bite taken out of it — rather than a disc, with a
deep bay in the bite. The shape costs almost nothing to produce: the island
mask takes the lesser of the outer coast's falloff and the bay's, which makes
the mask a rough distance to whichever shore is nearer, and since elevation
already scales with the mask, **the high ground ends up running along the arm
between the two shores by itself**, with no ridge to place or special case
anywhere. Both shores get the same shoreline width, so they read as the same
kind of beach, and the bay is given extra depth on top of the ocean floor so
it is plainly open water rather than something to wade across.

The payoff is tactical as much as visual: a bay means a shore you can be
cornered against, and a long arm means terrain that funnels a chase. Sample
seeds 3, 9, 14 and 15 are crescents; 9 and 15 also have volcanoes.

### Island size

3 km square, chosen as a compromise: 2 km read as smaller than the originals
felt, and cost scales quadratically with the edge length — grid memory,
generation time and foliage count all go up by the square. At 3 km an island
generates in roughly 200 ms, which keeps the dev panel's regenerate button
responsive enough to tune with.

### 2. The badlands, as built (2026-12-17)

M7's second dinosaur island, as Andrew shaped it on 2026-12-17: the same
dinosaurs and pterosaurs as the tropical island, on "red-rock canyons and
mesas, dry river beds, sparse scrub and cycads", with "patches of
flora/fauna around an oasis maybe one or two per map. about 50-100 hectares
in size each". It is picked in the hub, a third choice on the island row
(`Biome::Badlands`, `--island badlands`).

- **The land** (`Heightfield::shape_badlands`, `BadlandsParams`). The same
  hills as every island, then cut:
  - the hills pressed down into a desert floor;
  - tablelands rising from it on sheer red walls, mesas with buttes on the
    highest, and a share of their edges ramps instead of walls, so the
    tops are reachable;
  - a network of canyons cut through the tablelands to the floor, with a
    shallow dry bed down each one and on across the flats.

  It never has a volcano or a lake. The oases are its landmark.
- **The oases** (`find_oases`, `dig_ponds`). One or two per seed, each 50
  to 100 hectares of green.
  - **Siting:** on low ground in a hollow, as much of it on land as can be,
    with a pond whose shore is dry all round, and apart from each other.
  - **Inside:** calm ground, with no walls or canyons, sunk into a gentle
    hollow round a pond dug below sea level. The pond is a lake for every
    rule (`in_lake`: a predator follows you in, and there is no sea roll).
  - **The green's edge is ragged** (`oasis_green`).
  - **Size:** measured green is within 50% to 160% of the nominal hectares
    in the test.
- **The ground** (`badlands_surface`). Three new surfaces, each with a
  colour, a detail layer, a minimap colour, miss dust, a footfall and a
  noise:
  - `Redrock`: banded red sandstone on anything steeper than 0.30, which is
    every wall and canyon side;
  - `Hardpan`: cracked ochre clay, the commonest ground, where the animals
    live;
  - `Wash`: the dry beds' sand and cobbles.

  Oases are the tropical island's `Grass`, and `Forest` near the water, so
  its palms, ferns and grass grow there by its own rules. The shore is
  `Sand`.
- **The plants** (`foliage.rs`, `grass.rs`):
  - palms thick in the oases (`oasis_tree_density`);
  - cycads scattered on the hardpan and in the beds, too low to climb and
    cover for a crouching hunter;
  - dusty scrub bushes, the same;
  - red boulders;
  - a few straw tufts on the open ground.
- **The life:**
  - **Herds:** 65% of them make their territory at an oasis
    (`oasis_herds`), out of sight of where the hunter lands.
  - **Predators:** 30% keep theirs at one (`oasis_predators`), waiting at
    the water.
  - **Compounds:** two, as on the tropical island.
  - **Pterosaurs:** the tropical island's fly over it (`flyers::flies_over`),
    and Pteranodons fish the ponds.
- **The look** (`BiomeLook::badlands`): a strong sun against little sky
  light, so shadows fall hard off the mesas; a deep blue zenith; a warm dust
  haze; clearer air than the tropics. The sea, and so the ponds, a little
  greener.
- **Tunables:** `BadlandsParams` in the panel's terrain section when the
  island is the badlands, and the plant densities in `FoliageParams` and
  `GrassParams`.
- **Tests:**
  - `the_badlands_have_mesas_dry_beds_and_their_oases`, over five seeds:
    oasis count and size, ponds that are water and lakes, green area,
    surfaces, Hardpan commonest, tablelands present, no volcano or lake.
  - `--compound-test` and `--flyer-test` on the badlands.
  - `--view-lake` shows an oasis's pond when there is no lake.

### 3. The glacier island (Ice Age era)

A larger, harsher island. Pleistocene megafauna, period flora, snow and ice
surfaces that change footing and noise propagation, whiteout weather that
cuts visibility both ways. Cold is a resource: time away from shelter costs
you.

**Superseded in part.** Andrew's later calls removed three things from this
plan:
- cold and the whiteout rule (2026-12-15: glacier climate has no effect on
  play);
- footing (2026-12-17: no slipping on surfaces, so no ice footing and no
  frozen-lake surface).

Surfaces still change how far footsteps carry.

### 4. Detroit (Cityscape era)

A **procedurally generated downtown** on a Detroit-flavoured preset —
the I-75 highway trench, a riverfront edge, a stadium district, Greektown-ish
dense blocks and Corktown-ish low warehouse blocks. Parameterised and
regenerated per run rather than built from real map data, so it reads as the
place without being a replica.

---

## Species

Rosters follow the source games, per the lists at
[TV Tropes — Characters/Carnivores](https://tvtropes.org/pmwiki/pmwiki.php/Characters/Carnivores)
and [Wikipedia — Carnivores: Cityscape](https://en.wikipedia.org/wiki/Carnivores:_Cityscape).

**What we take and what we do not.** These are real extinct taxa —
*Ceratosaurus* is a fact, not anyone's intellectual property, and modelling
one ourselves from CC0 references is fine. The source games' invented proper
nouns are a different matter and are not used: not the planet's name, not the
hunting corporation, not map or character names. Our own naming throughout.

Each species is a data file, not code: body dimensions, mass, locomotion
speeds, senses (visual acuity and arc, scent sensitivity, hearing range),
temperament thresholds and herd behaviour.

### The island roster, as built (2026-12-11)

Andrew chose all eight island animals offered from the source games' roster
on top of the first four: **Velociraptor, Ceratosaurus, Spinosaurus**
(predators) and **Gallimimus, Parasaurolophus, Ankylosaurus,
Pachycephalosaurus, Brachiosaurus** (prey), each a real animal modelled here
from its own numbers. With his three other answers that day:

- **Ornaments.** Most of the roster is told apart by a feature, not by
  proportion, so the body plan gained them as data on the species: a crest,
  a nose horn, brow horns, a frill, a sail, back plates, a tail club, tail
  spikes, a skull dome. Horns are ivory like the teeth; the rest is hide.
  The Triceratops got its horns and frill and the Stegosaurus its plates and
  spikes. The roster test counts a different set of ornaments as a way two
  species differ — a Spinosaurus is a Tyrannosaur's size and shape with a
  sail on, and that is how it is recognised.
- **Groups.** Herbivores spawn in herds (3-6 for most, 1-3 Brachiosaurus,
  1-2 Ankylosaurus), Velociraptors in **packs of 2-4**, and the big
  predators alone. A group stands together and its territories overlap, so
  it grazes together.
- **A mix per island.** No island carries all twelve. Each rolls two or
  three predator species and three or four prey species, weighted (the
  Brachiosaurus and the Spinosaurus are rare, the Tyrannosaur less common),
  in whole groups, within the settled 2-5 dangerous and 10-20 benign. The
  roll is hashed from the island seed, so an island always has the same
  animals. A panel checkbox pins the roster instead, and the self-tests pin
  their own.

The numbers are mine, from the animals and the originals' descriptions: the
Velociraptor is the fastest predator (12 m/s), the Gallimimus the fastest
thing on the island (14 m/s), the Spinosaurus the largest at 14 m and the
Brachiosaurus a 22 m quadruped whose head stands eleven metres up. The
Ceratosaurus "gives no warning" in the originals; here it has the shortest
telegraph on the roster rather than none, because a fatal bite without one is
unfair rather than hard.

The **Ice Age roster is next** (Andrew: "pick up ice age shortly"). The
research for it is recorded under the glacier below.

### Ambient life, as built (2026-12-17)

This was Andrew's pick after M6 (his calls are in the roadmap under
2026-12-17). It covers the source roster's animals not yet built. Two of the
source games' ambient animals, the Gallimimus and the Brachiosaurus, are
already quarry here. Moschops and Dimetrodon are left off: they are Permian,
older than any dinosaur on the island by some 50 million years.

- **Chasmosaurus**, the thirteenth island species (`Species::chasmosaurus`).
  - **What it is.** Benign, in herds of 3-5, island weight 0.8, after the
    Triceratops in `island_pool()`.
  - **Its look is a new ornament, `Ornament::LongFrill`.** A long shield
    swept back over the neck and drooping at the sides, with a short nose
    horn and stubs over the eyes. The frill is what identifies it at range.
  - **It is the hardest herbivore on the numbers, not on a new rule.** It has
    the sharpest all-round senses of any plant-eater: 135 m sight over a 290°
    cone, scent ×1.8, hearing ×1.7. At 10.2 m/s it outruns the Allosaurus and
    the Ceratosaurus. Two darts, and it fights back when wounded, as every
    ceratopsian here does.
  - **Every tropical island's roll has shifted.** Putting it into the pool
    changed the roll for every seed. This was accepted. Self-tests that pin
    their roster are unaffected.
- **Flyers** (`src/creatures/flyers/`): four kinds, in flocks over their own
  island.

  | Kind | Island | Wingspan | Flocks × size | Circles over | Flushes at | Scavenger |
  |---|---|---|---|---|---|---|
  | Pteranodon | tropical | 6.2 m | 3 × 1-3 | the coast, 30-75 m up | 45 m | no |
  | Dimorphodon | tropical | 1.45 m | 3 × 3-5 | the lowland, 10-28 m up | 30 m | no |
  | Raven | glacier | 1.3 m | 4 × 2-4 | any land, 15-45 m up | 40 m | yes |
  | Golden eagle | glacier | 2.1 m | 2 × 1-2 | the high ground, 50-130 m up | 70 m | no |

  The raven and the golden eagle are the 2026-12-11 period-correct swaps
  for the source game's Archaeopteryx.

  - **They are ambient.** They are not `Creature`s, nothing on the island
    perceives them, the minimap does not show them, and a round passes
    through them. The thermal scope lights them (`FlyerPart`).
  - **Flight.** A flock circles one spot for 40-110 s, then picks another
    within its kind's range of home, over the ground it likes. Each member
    follows a vector field onto the circle, turns no tighter than its turn
    radius, banks into the turn, and flaps in bouts.
  - **Ground clearance.** Every flyer keeps `clearance` (6 m) above the
    highest ground under it and on its way, measured round the turn it is in
    12 s ahead. The first build looked along a straight line ahead. Ravens
    circling a kill in a valley then read the valley walls and held 57 m over
    it, when they were meant to circle at 16. Measured round the turn, they
    were down to 26 m in 21 s, which is the clearance over the valley floor
    under their circle.
  - **What flushes a flock:**
    - the hunter, within the kind's flush distance (half that crouched) or
      within the footsteps' noise radius;
    - a gunshot, when its report reaches the flock at the speed of sound,
      within `gunfire_radius` × loudness, as for the animals.

    The dev noclip camera flushes nothing. A flushed flock calls an alarm,
    flies away for 18 s climbing 30 m, and settles at least 300 m from what
    flushed it.
  - **Carrion.** A scavenger flock within 700 m of a kill less than 600 s old
    circles it, 16 m up on a 22 m circle, until the time runs out or the body
    is gone. A capture is asleep, not dead, and draws nothing.
  - **Calls.** Each kind has one synthesised call (`synth::flyer_call`),
    heard out to its call distance. They are more frequent from a flushed
    flock and one at a kill. Volume is `AudioParams::flyer_call_volume`
    (0.45), which is saved with the settings.
  - **Tunables.** `FlyerParams`, in the panel's Flyers section, holds every
    flock's rules and each kind's numbers. Like the roster, it is not saved.
    Changing a body or a count rebuilds the flocks
    (`FlyerParams::layout`), as a new island does (`CreatureGeneration`).
  - **`--flyer-test`** puts all four kinds over one island (`--island
    glacier` for the other) and checks, in turn, that:
    1. they fly and keep off the ground;
    2. each kind's portrait is taken from below (`flyer-<name>.png`);
    3. a shot flushes a flock 150 m off;
    4. the hunter flushes one brought low over their head;
    5. ravens come down low over a kill and the Pteranodons do not
       (`flyer-carrion.png`).

    The hunter stands on level ground (`recovery::level_stand`). On the
    hillside they land on, the circle brought over their head was held 29 m
    over their ground, out of reach.
  - **`--view-flyer NAME`** puts the camera under one flyer for a `--shot`.
- **Andrew's calls on it, 2026-12-17.** These settle the questions left open
  when it was built:
  - **Kills are circled as built.** Only the glacier's ravens come to them.
    The island's pterosaurs do not, and no more work goes into this. The
    Pteranodon was a fish-eater, and the evidence for pterosaur scavenging
    is thin.
  - **A flushed flock alarms nothing on the ground.** This was not built,
    and it is not to be built. Flyers change nothing on the ground.
  - **Rounds pass through flyers, as built.** That is acceptable, and there
    is no shooting one.
  - **Moschops and Dimetrodon stay off the roster.**

### Reference rosters: where to find more animals

Andrew, 2026-12-03, asked for "a couple of URLs listing sample creatures that
might be expected to be seen in the tropical / Ice Age / city siege
environments." These are the pick-lists. They are references for *which
animals exist*, not asset sources — every model is ours, per the licensing
section. All were fetched and checked to be free, list-shaped and currently
live; the caveats are the ones that would otherwise cost someone an afternoon.

**Tropical / Mesozoic island**

- [NHM London — Dino Directory, all dinosaurs A-Z](https://www.nhm.ac.uk/discover/dino-directory/name/name-az-all.html)
  — 300+ species, each with size, diet, period and country. The
  designer-friendly one: curated and illustrated. **Use this deep link**, not
  the Dino Directory landing page, whose browse widgets are JavaScript and
  return nothing to a plain fetch. The only link here with real five-year
  risk, since museums reorganise; `nhm.ac.uk/discover/dino-directory.html` is
  the parent to re-navigate from if it rots.
- [Wikipedia — List of dinosaur genera](https://en.wikipedia.org/wiki/List_of_dinosaur_genera)
  — ~1,424 valid genera with validity annotations. Too wide to use raw, but it
  is the authority for "is this name real."
- [Wikipedia — List of pterosaur genera](https://en.wikipedia.org/wiki/List_of_pterosaur_genera)
  and [list of mosasaur genera](https://en.wikipedia.org/wiki/List_of_mosasaur_genera)
  — the flyers, and the marine reptiles the ocean rule needs: the 1-in-5
  chance of being taken while swimming wants a period-correct animal to be
  taken *by*.

**Ice Age / glacier island**

- [Wikipedia — Mammoth steppe](https://en.wikipedia.org/wiki/Mammoth_steppe)
  — the best of the three, because it is a single coherent **biome** roster
  rather than a taxonomic list: which herbivores, carnivores and birds belong
  together in one place. That is the question a level needs answered.
- [Wikipedia — Late Pleistocene extinctions](https://en.wikipedia.org/wiki/Late_Pleistocene_extinctions)
  — organised by biogeographic realm, with binomials. Covers every animal on
  the glacier roster below and suggests plausible additions.
- [Wikipedia — Fossil species in the La Brea Tar Pits](https://en.wikipedia.org/wiki/List_of_fossil_species_in_the_La_Brea_Tar_Pits)
  — a species list **with individual counts**: 4,000+ dire wolves, 2,000+
  *Smilodon*, ~300 *Bos antiquus*. Those abundances are a free and defensible
  starting point for spawn weights and predator-to-prey ratios, which is
  otherwise a number someone has to invent.

**City siege**

This era needs two different lists, because it has two player roles — and the
dinosaur rosters above already serve the dinosaur half. What it actually lacks
is a way to *filter* them to urban-threat scale, and a pool of things that
would plausibly still be living in the city.

- [Wikipedia — Dinosaur size](https://en.wikipedia.org/wiki/Dinosaur_size)
  — the "big enough to fight a city" filter over the lists above, and the
  size tiers for a playable dinosaur. **Carries a maintenance banner for
  unreliable overestimates**: fine for relative ranking, do not carry the
  tonnages into tuning.
- [Wikipedia — Urban wildlife](https://en.wikipedia.org/wiki/Urban_wildlife)
  — 100+ species across mammals, birds and reptiles, with regional
  breakdowns. The strongest source for what a city already holds.
- [Wikipedia — Invasive species in North America](https://en.wikipedia.org/wiki/List_of_invasive_species_in_North_America)
  — specifically the feral and escaped fauna that would persist in an
  abandoned city: feral pig, nutria, feral cat and horse, Burmese python,
  green iguana, Nile monitor. An ambient-creature and minor-threat pool.
  **Banner: needs more citations**; some entries unsourced.

For formation-accurate rosters rather than global lists, the
[Paleobiology Database](https://paleobiodb.org/classic/displaySearchColls)
will filter by taxon, country, formation, interval and palaeoenvironment — but
it is a query tool, so there is nothing to paste from it without running a
search first.

Deliberately **not** listed: `List_of_prehistoric_mammals` (its own banners say
the classification is outdated and it may contain original research) and
`Synanthrope` (tagged a stub). Wikimedia Commons categories turned out not to
be dependable here — several plausible ones 404 — so the picks above are
Wikipedia and NHM only.

#### Trophies count, but they are not worth points

Andrew, 2026-12-03: "no trophy value other than successfully capturing/culling
creature", and then — "the more trophies the hunter has collected over time,
the more weapons they have available to choose from."

So the three parts are:

- **Every trophy is worth exactly one trophy.** No species is worth more than
  another, and a hunt is not scored — it is completed or it is not.
- **The cumulative count widens the armoury.** Weapons unlock on how many
  trophies a profile has taken over its lifetime, not on which ones and not on
  a points total.
- **Only a named-species trophy hunt pays.** Andrew, 2026-12-03: "any animal
  makes them just hunt with what you have available in your armory. Only
  trophy hunts give you skills and weapons." So an "any animal" hunt is played
  with the armoury the profile already has and **grants no progression at
  all**, and neither does hunt-and-survive or Siege.
- **Revised by Andrew, 2026-12-15: "any animal" pays too.** "I'd like the any
  animal hunt to be a trophy hunt as we are using tranquilizers." Every
  capture on an any-animal hunt is a trophy — a mount, and one towards the
  armoury and the perks — exactly as a named quarry's is. On a named hunt only
  the quarry still pays; hunt-and-survive and Siege still pay nothing. This
  supersedes the bullet above and the "free hunt" reasoning below it.
- **And on a named hunt, other species are culls** (Andrew, 2026-12-15:
  "named hunt other species no pay but can show up in list of culls"). Darting
  something other than the quarry pays nothing and gets no mount. It is
  announced as "CULLED". It is listed on the HUD and the summary
  (`Session::culled`), and it is kept in the profile's cull list
  (`Profile::culls`), which the trophy room shows under the mounts.

The distinction matters. A per-species points economy would quietly rank the
roster and push every player at whichever animal paid best, when the design's
intent is that the *choice* of quarry is a choice of which problem to solve: a
Velociraptor hunt and a Triceratops hunt should be different, not cheaper and
dearer. A flat count keeps that intact while still rewarding a long campaign —
the player who has taken forty animals has a wider armoury than the player who
has taken four, whatever those animals were.

And naming the species is what makes it a commitment. Declaring "Triceratops"
and then having to find and dart a Triceratops on an island that may hold two
of them and a Tyrannosaur is a different act from going out to take whatever
turns up; only the first is a wager, so only the first pays. That makes **"any
animal" the free hunt** — the one to play for its own sake, to learn an island,
or to practise a stalk with no profile at stake — and it means the mode needs
no separate difficulty setting to be approachable.

It also means the first pass at the species numbers below has one fewer
invented figure in it, and M5's progression is a counter and a list rather
than an economy.

### Islands (Carnivores 1998 / Carnivores 2 1999)

Herbivores, roughly in order of difficulty: **Stegosaurus**,
**Ankylosaurus**, **Pachycephalosaurus**, **Parasaurolophus**,
**Triceratops**, **Chasmosaurus**. The ceratopsians are the dangerous ones —
they charge when wounded rather than fleeing.

Predators: **Allosaurus** (the entry-level carnivore, and spawns whether or
not you are hunting it), **Velociraptor** (small, fast, the first real
threat), **Spinosaurus**, **Ceratosaurus** (attacks without warning), and
**Tyrannosaurus rex** as the apex — extreme senses, will cross an entire
island to reach you.

Ambient, unhuntable: **Moschops**, **Dimetrodon**, **Gallimimus**,
**Brachiosaurus**, **Dimorphodon**, **Pteranodon**.

Offshore, and never seen on land: **Mosasaurus** and **Cretoxyrhina**, the
period-correct marine predators behind the ocean's 1-in-5 roll. They need no
model, no AI and no navigation — the player who swims out either arrives or
does not, and the thing that took them is named in the message. That is the
cheapest possible implementation of a rule that stops the coastline being a
free escape.

### Glacier (Carnivores: Ice Age 2001)

Quarry: **Megacerops**, **wild boar**, **dire wolf**, **woolly rhinoceros**,
**Megaloceros**, **Smilodon**, **woolly mammoth**, **cave bear**,
**Gastornis**, and the **Yeti** as the bonus animal — a cryptid rather than
an extinct species, and the hardest hunt in the setting. The mobile ports add
**Titanis**, **Paraceratherium**, **Doedicurus**, **Hyaenodon** and
**Andrewsarchus**, which are a good second wave if the roster needs
extending.

Ambient: **Archaeopteryx**.

**Research for the glacier roster, 2026-12-11 — not yet decided.** Several
of the source game's animals are from the wrong age for a Pleistocene
glacier: Gastornis, Megacerops and Andrewsarchus are Eocene, Hyaenodon
Eocene–Miocene, Paraceratherium Oligocene, Titanis Pliocene,
Archaeopteryx Jurassic, and the domestic pig is Holocene. **The
roster-follows-the-source-games rule above and period-correctness disagree
here, and that is Andrew's call.** Candidate period-correct substitutes:

| Source animal | Swap for |
|---|---|
| Gastornis | East Asian ostrich *Struthio anderssoni* |
| Titanis | *Homotherium* |
| Megacerops | *Elasmotherium* |
| Paraceratherium | Columbian mammoth |
| Hyaenodon | cave hyena |
| Andrewsarchus | cut; the short-faced bear fills its role |
| Archaeopteryx | raven, golden eagle or *Teratornis* |
| Pig | folded into the wild boar |

The Yeti stays a declared cryptid; Gigantopithecus is no fix, being a
subtropical ape that died out 300,000 years earlier.

The mammoth steppe adds steppe bison, wild horse, reindeer, muskox, saiga
and cave lion. La Brea's counts set predator weights against each other
(dire wolf >4,000, Smilodon >2,000, American lion ~80, short-faced bear
~30), but not predator to prey, because a tar pit traps predators.

A starting mix, for discussion:
- **Dangerous:** dire wolves (pack of three), Smilodon, short-faced bear,
  and the Yeti as the bonus.
- **Benign:** a mammoth family of four, steppe bison (six), horses (five),
  Megaloceros (three), one or two woolly rhinos, a cave bear and wild boar.

Every real predator in it outruns the player's sprint, as the design wants;
the mammoth does not.

**Decided and built, 2026-12-11.** Andrew chose **period-correct** animals
over the source game's list, a first **glacier island now**, and **mammal
parts**:

- **Fourteen glacier species**, all furred quadrupeds:
  - *Predators:* dire wolf (packs of 3-5), Smilodon, cave lion and the
    short-faced bear.
  - *Prey:* woolly mammoth (families of 3-5), woolly rhinoceros,
    Megaloceros, steppe bison, wild horse, reindeer, muskox, cave bear, wild
    boar and Elasmotherium.
- **The Yeti waits** for an upright body plan.
- A glacier island rolls its mix from these the same way a tropical one
  rolls from the dinosaurs, so the two never share an animal.
- **Mammal ornaments:** tusks, a trunk, antlers, a shoulder hump, sabre
  teeth, curved horns, a forehead horn, ears and a shaggy skirt.
- **A fur skin:** neutral streaks that shade each species' own coat colour,
  where the dinosaurs wear painted scales.
- **The glacier island, as built.** The same generator and the same heights
  as a tropical island of that seed; only the ground, the scatter and the
  look change:
  - **Ground:** snow over the top 45% of the land (a share, not a height,
    like the gale band), lower on north faces. A shingle shore. Tundra
    everywhere else — a new surface, frosted straw-grey, which is where
    animals stand.
  - **Scatter:** no volcano, and always a lake. Sparse snow-capped conifers,
    more and larger boulders, short straw tufts.
  - **Look:** a grey sky, closer whiteish fog and a steel sea.
  - **Wind:** unchanged, because its numbers are Andrew's specification. He
    kept it as it is on 2026-12-17, so the glacier is no windier.
  - **How to choose it:** `--island glacier` or the panel's biome selector.

### Detroit (Carnivores: Cityscape 2002)

Cityscape's five dinosaurs are the ones loose in the city:
**Coelophysis** (fastest, weakest, attacks in numbers), **Oviraptor** (also
mobs the player), **Nanotyrannus** (fast and strong), **Suchomimus** (the
all-rounder), and **Giganotosaurus** (strongest and slowest).

Ambient: **Alphadon** at street and sewer level, **Tapejara** on the
rooftops, **Tylosaurus** in the water.

Cityscape also let you *play as* a dinosaur against human agents. That is a
mode decision rather than a species one, and it is deferred — noted here
because the roster above is exactly the set it would need.

## Weapons & gear

Weapons span the eras and modes: a sidearm, shotgun, bolt-action and
semi-automatic rifles, a crossbow for silent kills, and a tranquiliser rifle
for tag objectives. Hunt mode restricts loadout slots hard; Siege mode opens
them up.

Siege mode's armoury follows Cityscape's: a pistol with unlimited ammunition
as the fallback, shotgun, sniper rifle, assault rifle, a high-energy rifle,
and a grenade launcher, plus night-vision and thermal optics. Thermal is the
interesting one, because it interacts with our perception model in both
directions.

Gear is about information and survival: binoculars and rangefinder, a motion
tracker, scent masking, a thermal scope, and a
**corner minimap** showing your position, terrain, compound locations, and
detected animal contacts — contact fidelity depends on which detection gear
you brought, so the map is a reward for a loadout choice rather than free
omniscience. (A decoy caller and a flare were on this list until Andrew
de-scoped both on 2026-12-17.)

---

## Perception and behaviour

The three senses and what each one produces. These are Andrew's rules,
recorded as specification rather than as intent — everything below is meant to
be implementable without further invention, and every number named here lands
in a `Resource` with a `Default` and a dev-panel section.

### Wind and scent

**Wind direction is rolled once per session and then never changes.** It is
random, so the safe side of an animal is not knowable in advance, and it is
constant, so it is knowable *immediately* and stays true for the whole hunt.
That combination is deliberate: the player learns one fact early and then
plans every approach, every stalk and the route back to extraction around it,
instead of re-checking a drifting arrow and never being able to commit.

**Wind speed is a property of place, not of time.** It is read from the
terrain:

| Where | Speed |
| --- | --- |
| Inland | ~1 m/s |
| By the shore | up to ~5 m/s |
| On a mountain | up to ~20 m/s |

**Two separate gradients, not one combined figure.** Refined by Andrew
2026-12-03:

- **Sheltered to shore, 1 → 5 m/s, on distance to water alone. Elevation is
  not a factor in it.**
- **Sheltered to mountain top, 1 → 20 m/s, on altitude alone, and only the
  highest ~15% of the map gets the high wind — excluding shoreline cliffs.**

So a clifftop above the surf is a breezy shore and not a gale, which is the
reverse of the first implementation. It is the better rule because it makes
"gale" mean *the high interior* and nothing else: the player reads their
exposure off where they are on the island, not off a coincidence of local
relief at the water's edge.

An animal smells the player when the player is upwind of it, within a scent
range set by the wind speed where the player is standing, scaled by that
species' sensitivity. Being downwind of an animal is the safe approach;
walking in from upwind announces you.

**Scent range follows wind speed,** from about **25 m** at 1 m/s to about
**175 m** at 20 m/s, interpolated between. So the sheltered interior gives up
almost nothing, the shore is moderately exposed at roughly 55 m, and high
ground broadcasts the player across 175 m of island.

**A strong wind also masks sound.** Wind noise covers the player's own, so the
30–50 m rustling radius shrinks as the wind rises and is at its most
punishing in the still interior where there is nothing to hide it.

### Why this is the most important mechanic on the islands

Those two rules together mean **the terrain decides which sense you have to
play against**, and the player can read that off the landscape without being
told:

- **High ground** — scent reaches 175 m and your noise is covered. You can
  move fast, and you will be smelled from a long way off. Approach direction
  is everything; speed is nearly free.
- **Sheltered interior** — scent dies at 25 m, which is *shorter* than the
  rustling radius, and nothing masks the sound. Direction barely matters and
  patience is the whole skill. The careless sprint that cost nothing on the
  ridge is what loses the animal here.
- **The shore** — in between on both counts, which makes it the ambiguous
  ground where the player has to actually think.

This is the payoff for terrain being authoritative. Wind speed is derived from
the heightfield like everything else, so these zones are not placed, labelled
or authored: they fall out of altitude and distance from the coast on every
island that generates. A ridge is a fast, exposed route and a valley is a slow,
quiet one as a consequence of being a ridge and a valley.

It also means the same seeded island plays differently depending on the rolled
wind direction, because which slopes are approachable changes with it.

### Implementation notes

- **Wind speed is sampled at the player**, not at the animal and not along the
  path. The player is the scent source, they can see the terrain they are
  standing on, and it keeps the rule learnable: *where I am* decides how far I
  carry. Averaging along the path would be more physical and would make the
  mechanic unreadable.
- Distance-to-coast is wanted per grid sample, so it should be computed once
  per island at build time alongside the heights rather than searched at
  runtime. It will be useful for beach foliage and spawn rules too.
- The HUD needs wind **direction and speed**, since speed is now what tells
  the player their current exposure, and it changes as they walk.
- Scent and hearing detections want to be observable in the dev panel. An
  animal reacting to something 175 m away and out of sight is otherwise
  indistinguishable from a bug.

### The wind field, as built (2026-12-03)

`src/world/wind.rs`. All of the above holds; what was undetermined and is now
settled provisionally:

- **Distance-to-coast is a second grid beside the heights,** computed by a
  two-pass chamfer distance transform at island build time and carved *after*
  the lake, so a lake shore and a crescent's bay both count as coast. Measured
  at **11.8 ms** of a ~320 ms island build.
- **The two gradients are taken whichever is stronger,** and the mountain term
  is suppressed across the same shoreline strip the shore term occupies. That
  is what excludes shoreline cliffs, and it is why the two can be independent
  without fighting: inside the strip the shore term is the larger, beyond it
  the shore term has decayed to 1 m/s and the mountain term is free. The field
  stays continuous everywhere.
- **High ground is a share of the island, not a number of metres.** The
  heightfield keeps a histogram of its own land altitudes, so "the top 15%"
  resolves to whatever altitude that happens to be on *this* seed — 160 m on
  the default island, 144 m on a crescent — and it tracks the peak-altitude
  slider for free. This replaced a first attempt that set the band in metres,
  which worked on the island it was tuned against and meant nothing on the
  next one: the scale-dependent-constant trap this project has now been bitten
  by four times.
- The band runs from the top 25% of land, where the wind starts rising, to the
  top 15%, where it is a full gale; `shelter_distance` is 180 m. Measured land
  area on the default island: **59% sheltered, 21% shore, 21% exposed**, and
  46/35/19 on a crescent. "Exposed" reads above the 15% gale fraction because
  ground part-way up the climb is already windy enough to class as exposed
  without being a full gale.
- **North is +Z, east is +X**, and a bearing is degrees clockwise from north —
  `(sin, cos)` in world (x, z), which is what the sun already used. One
  function, `wind::compass_heading`, so nothing restates it.
- **The direction is rolled from the clock, never from the island seed.** A
  wind derived from the seed would let a player memorise the safe approach to
  a replayed island, which is the one thing rolling it exists to prevent.
  `--wind <degrees>` pins it for reproducing a bug.
- **The dev panel draws the field** as a north-up plan view of the island
  coloured by wind speed, with the flow arrow through the player, the gale
  band's resolved altitudes, and the land area share of each zone. The
  thresholds cannot be judged from a few numbers — this is what they were set
  against, and it is how any change to them should be judged.

Sound masking is **not** built: that it happens is settled, the curve is not,
and inventing one would have pre-empted the question.

What that detection produces depends on the animal:

- **Herbivores move slowly away.** Not a panicked sprint — they walk off,
  keeping their distance, and settle again once the scent fades. The player
  who announces themselves does not lose the animal, but loses the shot.
- **Dangerous species stalk the player instead.** Scent on the wind tells a
  predator where a meal is, and it closes in rather than leaving. This is the
  inversion that makes wind worth reading in both directions: the same mistake
  that costs you a herbivore brings a predator to you.

### Behaviour, as built (2026-12-03)

`src/creatures/behaviour.rs` and `src/creatures/steering.rs`. The rules above
are unchanged; what is worth recording is the shape they took.

**Utility scoring, not a state machine.** Every option is scored against the
current perception and the best wins. A transition table needs an edge per pair
of states and silently has holes; scoring cannot have a hole, and its worst
case is the wrong option winning, which is a number to tune rather than a case
to find. A new behaviour is a new candidate rather than a rewiring.

The states are **named** — idle, investigating, stalking, fleeing,
withdrawing, returning — because the dev panel has to answer "why is that
animal walking over there", and "utility 0.62" is not an answer anyone can act
on. The ordering of their scores *is* the design, which is why they are
constants rather than sliders: what matters is that a carnivore at 90 m
outranks a human at 30, not by how much.

**Steering is a scored fan of candidate headings** — slope, water, lava, the
goal, and a cost for turning — behind one function, `steer`, taking a `Goal`.
Nothing outside the module knows how the choice was made, so when compounds
need a navmesh there is one function to change. There is no separate "wander"
goal: holding a territory imposes nothing while inside it, so the turn cost
keeps the animal going straight and the hazard terms steer it off cliffs, which
is exactly a wander.

**Territory comes free from placement.** An animal's spawn point becomes the
middle of its patch, so "solitary and territorial" needed no spawn rule to
spread predators out — placement already keeps them apart and territoriality
keeps them there.

**Since built:** the 500 m scatter on an attack and the slow regroup
(2026-12-04, see "Prey behaviour around predators"), and the wounded-animal
rule (M3). The perception half of the latter is `Senses::can_place_hunter`,
which is see-or-smell and deliberately excludes hearing.

Measured: 25 animals with full perception, behaviour and steering hold 60 fps
with 0.0% late frames on the Intel UHD, ≥50% of the frame budget spare.

### Sight

Sight cones with occlusion, so cover and terrain genuinely hide the player.

**Trees are cover, as built 2026-12-07.** Andrew: "hiding behind a tree
should hide you from an animal." A sight line is blocked by any trunk or
conifer foliage it passes through at the height it passes, widened by 0.2 m
(a slider) for the body around the eye. Cover is what is drawn: a palm's
trunk, a conifer's trunk and skirts, and not the air under a skirt beside the
trunk — conifers gained a drawn trunk the same day so that this is true.

**Boulders and ferns, as built 2026-12-07.** A boulder hides what is behind it
as drawn — an ellipsoid, so crouching behind a 1.3 m rock hides you and
standing shows your head over it. **Ferns hide a crouched hunter only**
(Andrew's choice): crouched inside a fern, or with one within 2 m in front on
the sight line, you are not seen; standing in one, you are. A rule rather than
a height test on purpose — drawn ferns stand 0.5–1.4 m and a crouched eye is
at 1.05 m, so geometry would hide you in some ferns and not others for no
reason the player could see. Both are sliders.

- **Herbivores flee on sight**, and *how far* varies by individual, not just by
  species: some break and run a long way, some stop and resume feeding not far
  off. A single flee distance per species would make every encounter play the
  same, so the distance is rolled per animal within a species range.
- **Dangerous species close in**, per temperament — some posture first, some
  simply come.

**A carnivore shows its teeth, always.** Andrew, 2026-12-03: the hunter must be
able to "be sure that they want to eat the hunter". So the open, toothed mouth
is a permanent feature of a carnivore's model rather than an animation state —
not a snarl it enters when hostile, but how it looks at all times.

This is a readability requirement, not decoration, and it falls squarely in the
exception to the visuals-are-deferred rule: the player has to make a decision
on sight of an animal at 150 m — approach, back away, or run — and it has to be
decidable from the silhouette rather than from a wiki. Every mode depends on
it, because in a trophy hunt there is no weapon to correct the mistake with. A
toothed jaw is also almost free procedurally: the skull and jaw are already
separate parts with their own joint.

**As built (2026-12-07).** Every carnivore's lower jaw hangs open (Allosaurus
0.48 rad, Tyrannosaurus 0.42; herbivores 0.05) with 13 ivory teeth a side,
oversized and slightly self-lit so they read in the head's own shadow.

**Two skins, Andrew 2026-12-07,** from two chameleon close-ups he supplied as
reference ("it doesn't need to be perfect"): carnivores wear orange-red beaded
scale with a **broken teal stripe down each flank**, herbivores green and lime
beads of mixed sizes **washed with orange patches**. The first carnivore read
maroon; Andrew asked for "more orange or brighter red", and it is now a
bright orange-red with a narrower stripe. Generated in code, nothing
from the photographs shipped. Which skin is read off the same fact as the
teeth, so the two cannot disagree. The colour is a bonus to readability, not
the basis of it — the silhouette and the open mouth still are.

### What an attack is

Settled by Andrew 2026-12-03, and built the same day for the player-facing
half.

**The sequence is close, warn, charge, bite.** A predator that can see or smell
the hunter closes to about 13 m, then **rears up and calls and holds for a
beat** before committing. The roster already said *Ceratosaurus* "attacks
without warning", which only means anything if the others warn — so this is
that warning, and Ceratosaurus is the species that will skip it.

The telegraph is not politeness. With no lethal weapon in a trophy hunt and no
footrace to win, the window it opens is the only thing standing between "hard"
and "unfair". **Losing the hunter clears the commitment**, so breaking contact
does not merely interrupt a charge — the animal has to warn again before the
next one, which is what makes getting behind something a real answer rather
than a delay.

**Nothing commits to an attack on a sound.** Closing, warning and charging all
require sight or scent, never hearing alone — the same see-or-smell test the
wounded-animal rule uses, arrived at independently and agreeing.

#### Big ones kill, small ones maim

Bite damage scales on **body length**, the same figure hits-to-down is derived
from and for the same reason: mass goes as the cube and would put every
huntable animal in one bracket. The curve is steep at the top, because a
straight line cannot reach "fatal at twelve metres" while leaving a two-metre
raptor survivable.

| Animal | Length | One bite | Outcome |
| --- | --- | --- | --- |
| Velociraptor | ~2 m | ~32 | three or four bites |
| Allosaurus | 9.6 m | ~83 | survive one; the second kills |
| Tyrannosaurus | ~12 m | >100 | fatal outright |
| Spinosaurus | ~15 m | >100 | fatal outright |

**Health does not regenerate**, on the same logic as the island not refilling.
So the Allosaurus case is the interesting one: surviving a mauling is not a
reprieve, it is the rest of the hunt spent one bite from death.

#### A charge cannot be outrun

**A charging predator is faster than the player's 8 m/s sprint** — Andrew's
call, choosing "terrain is the answer" over winning a footrace. An Allosaurus
charges at 9.5 m/s and a Tyrannosaur will be faster still.

This is what makes DESIGN.md's existing claim true rather than aspirational:
"terrain is the weapon: lava and steep ground that creature steering already
avoids are real barriers". Running is how the player reaches cover; it is not
itself an escape. The escapes are breaking line of sight, putting lava or a
slope the animal will not take between you, reaching water — and climbing a
tree, below.

### A wounded animal is a dangerous animal — if it knows where you are

**Any** wounded creature attacks, herbivores included. There is no such thing
as a harmless animal once it is bleeding, and the ceratopsians charging when
wounded is no longer the exception — it is the rule, and they are simply the
ones best equipped for it.

**But it has to be able to find you.** Refined by Andrew 2026-12-03: a wounded
animal "may or may not fight you depending if they can see or smell you". So
being wounded does not grant an animal knowledge of the shooter — it reads the
same perception state everything else does, and attacks only while it has a
detection. Lose the detection and it is a wounded animal with nowhere to
direct its fury.

**Settled 2026-12-04 — size decides, and sight.** Andrew: "any wounded animal
larger than a polar bear should fight back if it can see its attacker." So
fighting back is neither universal nor a ceratopsian trait: it is the same
polar-bear line the hit scale uses, and **anything smaller runs**. And it is
narrower than see-or-smell: a wounded animal that can only *smell* you does
not charge until it turns and sees you. (Predators still stalk on scent for
their own reasons; this changes what a wounded herbivore does.)

This is a much better rule than unconditional retaliation, and it costs
nothing because perception already exists. It means **the shot that gives you
away is the mistake, not the shot that fails to kill.** Firing from cover,
downwind, at a range where neither sense reaches, leaves a wounded animal
thrashing at nothing; firing from the open puts it on a course towards you. It
also makes breaking contact a *mechanical* answer rather than merely waiting
out a timer — and it closes the loop with the gunfire rule, where every shot
pulls predators 30 m closer, because those arrivals will not know where you are
either unless you let them.

This is what gives the lethal hit scale its teeth. A Spinosaurus needs five
hits, and the four shots before the last one do not produce a dying animal —
they produce an angry one, closing, while each shot drags everything within
300 m 30 m nearer. The hit count is not a health bar to grind down; it is a
measure of how long you have to stand in the open with something that now
wants you dead.

It also means a missed or careless shot on a *herbivore* is a genuine threat
rather than a lost trophy. The player who fires at a Triceratops and does not
finish it has not wasted a bullet — ammunition is unlimited — they have made
a problem that is coming towards them.

**A wounded animal calms down after about a minute**, exhausted. So the threat
is real but bounded: breaking contact and staying hidden for a minute is a
legitimate answer to something you failed to put down, which rewards
disengaging instead of forcing every mistake to end in a fight.

That timer matters more than it looks, because nothing respawns and nothing
heals the island. Without it, every half-finished animal would stay hostile
for the rest of the session and a long hunt would silently accumulate
permanent enemies until the map became unplayable. A minute of fury followed
by exhaustion keeps mistakes expensive without making them cumulative.

### Sound

Noise is a function of how fast the player is moving and what they are moving
through, and the quiet end of the range is genuinely silent:

- **Moving fast through brush rustles**, and anything within **30–50 m** hears
  it. That radius is the mechanic: it is short enough that speed is usable
  when nothing is nearby, and punishing when something is.
- **Moving slowly makes no sound at all.** Not a reduced radius — nothing to
  hear. Patience has to be mechanically rewarded, not merely less bad.

Surface matters as well as speed, which is why the heightfield already
classifies ground into eight surface types.

#### Four gaits, four tiers

Andrew, 2026-12-03: "crouch/crawl silent. Walk, mostly quiet. Fast walk
footsteps and rustling, run/sprint — oh they can hear you if the sound reaches
them."

| Gait | Carries | Through forest |
| --- | --- | --- |
| Crouch / crawl | **nothing** | silent |
| Walk | mostly quiet | ~6 m |
| Fast walk | footsteps and rustling | ~21 m |
| Run / sprint | heard, if it reaches them | 45–50 m |

**Those four have to be four tiers, not an even slope,** which is why speed
enters the radius *squared*. A linear ramp put a walk at 37% of the full radius
— 18 m through forest — which is not "mostly quiet" by any reading, and it made
every speed a little worse than the last. That is not a decision. Squared, a
walk is near enough to free that patience is genuinely rewarded, a fast walk
roughly trebles it, and breaking into a run doubles it again.

The numbers in the table are the result of the sliders, not more constants:
the dev panel prints the four tiers for the ground the player is standing on
and the wind they are standing in, because the curve is three factors
multiplied and is not a sum to do in one's head.

**Open:** the controller has three gaits — crouch, walk, sprint — so "fast
walk" is currently a band the curve passes through rather than a pace the
player can choose. Adding it is a speed in `PlayerParams` and a binding. The
binding is the only real question, since `Shift` is already sprint; the
cleanest answer is probably **tap `Shift` to hurry, hold `Shift` to run**, but
that is Andrew's call and nothing depends on it yet.

And **wind masks it.** The 30–50 m figure is the still-air case; the radius
shrinks as wind speed rises, so the same movement that gives you away in the
sheltered interior is covered on an exposed ridge. Sound and scent therefore
trade off against each other across the island rather than stacking, which is
what stops high ground being simply worse than low ground.

**In a full gale the player makes no sound at all.** Andrew, 2026-12-03,
settling the one number that was open: "human noise free during a gale." Not a
small radius — nothing. So the masking curve runs from the full 30–50 m at
`inland_speed` down to **zero at `mountain_speed`**.

That is the strong version of the rule, and it is the right one because it
makes the two senses genuinely exclusive rather than merely weighted. On an
exposed ridge the player is *silent and visible to scent across 175 m*; in the
sheltered interior they are *invisible to scent beyond 25 m and audible at
30–50*. Neither place is safe, neither is simply better, and the choice between
them is a real decision rather than an optimisation. A half-masked ridge would
have been the worst of both: quieter *and* smellier, so the player would just
read the numbers and pick one.

It also makes high ground genuinely fast. Sprinting a ridge line costs nothing
in noise, which is the reward for taking the exposed route — and the scent
cone trailing 175 m downwind is the price.

### Audio, as built (2026-12-03)

`src/audio/`. Andrew's three calls, and what they produced.

**Synthesised, not sourced.** Every sound is generated at startup from noise
and oscillators — ~10 ms, no files, nothing to credit, nothing to download.
DESIGN.md sanctions both routes; this one puts no asset pipeline in front of
the mechanic, which is the same argument that made the creatures procedural
first. Recordings later are a different source behind the same code.

Not via a WAV in memory, either: Bevy's `wav` and `vorbis` decoders are off by
default, and enabling one to decode audio the game generated itself would be
absurd. `Synth` is a custom `Decodable`, which is how Bevy's own `Pitch` works.

#### The wind has no sound. It only takes sound away.

Settled over two passes, 2026-12-03. The first build had the wind rising from
silence to a roar and sweeping its pitch up as it went — Andrew: *"I'd hate to
have it whistling past my ears the entire game. It could make it
unplayable."* The second kept a quiet bed and a muted rustle. Then, plainly:

> *"I don't think I want to hear any wind noise. The wind would affect how the
> hunter hears the animals in the brush walking and vice versa, but wind noise
> .. not so much."*

**So there is no wind sound at all.** No loop, no bed, no rustle. The wind's
entire contribution to the audio is an attenuation on everything else, and both
of the earlier attempts were making the same mistake: adding sound in order to
express a rule about removing it.

- **A gale muffles everything else**, by the very same figure that decides
  whether the animals can hear the player. One quantity read in two
  directions, so the player cannot be misled about how loud the world is
  relative to how loud they are. It is the rule working in both directions, as
  Andrew put it: the wind changes how the hunter hears animals in the brush,
  *and vice versa*.
- **Hearing less is the cost of high ground.** The ridge already broadcast
  scent 175 m and covered the player's noise; now it also takes their hearing.
  A real third cost on the fast, exposed route, falling out of the existing
  rule rather than being bolted on.
- **What is left on an exposed ridge is near-silence**, which is a stronger
  piece of atmosphere than wind noise would have been, and costs nothing to
  produce.

The surf stays, because it is not wind noise: it is a located sound made by a
real thing, it is the cue that tells the player how near the coast is, and it
is muffled by a gale like everything else.

**But a roar carries where a rustle does not.** Calls keep most of their level
in a gale, which is physically true of low frequencies and mechanically
necessary: the call is the warning that makes evasion possible in a mode with
no weapon, so a gale must not be able to delete it — least of all on high
ground, where the wind is and the player is most exposed. Footfalls get no such
exemption.

#### What the player can hear

- **Animal footfalls**, spatial, fired on each half-stride from the animal's
  gait phase, voiced by the ground it is standing on, and audible only close
  to. Andrew asked for these directly — "I'd rather hear their muted footsteps
  rather than a wind whistling in my ear" — and they are what the silence
  exists to make room for: hearing a ten-tonne animal walking means it is
  already near.
- **Predator calls**, spatial, carrying further than the animal's own senses.
- **Their own footfalls**, voiced by the ground and silent at a crouch — the
  same four gait tiers the animals hear.
- **The surf**, driven off the distance-to-coast field, and muffled by wind
  like everything else: on an exposed headland the sea goes quiet too.

Both animal sounds are one-shots fired from where the animal was at the moment
it made them rather than sounds that follow it about, which is also more useful
— what the player wants is a bearing to a place.

That the player's own footfalls follow the same four gait tiers the animals
hear is the point rather than a detail: a footstep sound playing while the
hunter was mechanically silent would teach the player the wrong rule.

**No music in play.** The lodge only: the hub plays its own score (see
"Lodge music, as built" below), and the bus is silent on an island, because
music masks the exact cues the perception mechanic rests on.

**Unattended runs mute the master rather than skipping the plugin.** Skipping
would mean `--shot` and `--benchmark` never execute a line of audio code, so
the generators would be unexercised by every automated check and the benchmark
would be measuring a game with a system missing.

The honest limit: **none of this has been verified by listening.** The tests
assert no clipping, no click at a loop seam, that consecutive footfalls differ,
that the four surfaces are distinguishable, that durations match, and that
either mute silences its bus. Whether it *sounds* like wind is a judgement
only a person with speakers can make.

**Heard, 2026-12-04.** Andrew, in a development build: footsteps audible, and
fading at the mountain peaks as the wind rule intends; a Tyrannosaurus calling
("I think"). So the mix works in the direction that matters. Not yet judged:
whether the synthesised sounds are good enough, which is a polish question.

### Lodge music, as built (2026-12-17)

Andrew asked for it on 2026-12-17: the music "should be reminiscent of
Rammstein songs like Deutschland, Ich tu dir weh, Links 2 3 4". He first
allowed sampling the records he owns, then decided: "we will skip the
sampling .. let's just use original score you create". So
`src/audio/score/` is an original piece, synthesised in code like every
other sound in the game. No riff, melody or sample of theirs is in it. What
it takes is the genre's grammar (Neue Deutsche Härte).

- **The piece** (`score::sheet`). 32 bars at 116 bpm, 66 s, looping, in D
  minor, with the guitars in drop D.

  | Bars | Section |
  |---|---|
  | 1-4 | The sequencer synth alone, its filter opening; a side drum's cadence marches in, with the kick on the beat. |
  | 5-12 | The riff: palm-muted chugs on D answered by open F, E♭ and C chords; the kick doubles every attack. It ends on a held B♭ and a fill down the toms. |
  | 13-20 | The verse: the guitars only stab an open D, the bass keeps eighths, the kick stamps four to the bar, and the side drum creeps back in, rolling up. |
  | 21-28 | The chorus: Dm, B♭, F, C, Dm, B♭, Gm, A, each rung open and chugged half-muted in eighths. A choir of men on "ah" holds each chord, its top voice moving by step. |
  | 29-32 | The riff again, then a last open D that rings across the loop into bar 1 as the synth comes back. |
- **The sound** (`score::sounds`, `score::dsp`). Every distinct sound is
  rendered once and placed wherever the score has it.
  - **Guitars:** two takes, hard left and right, the right a few ms behind.
    Each is a Karplus–Strong power chord struck as a downstroke, through a
    tightened, lopsided high-gain drive and a cabinet's voice, then gated.
  - **Bass:** a picked bass an octave under the guitars.
  - **Drums:** a pitch-swept kick, a snare and a tighter side drum, cymbals
    from inharmonic square waves, and toms.
  - **Synth and choir:** a two-saw synth through a swept resonant filter,
    and a choir of detuned saws through three formants.
  - **The room and the master:** a Freeverb-style room under the snare, the
    synth and the choir, then a memoryless soft saturation into a 0.89
    ceiling.
- **No seam.** The score is rendered 4 s past its end and the tail is folded
  onto its start, so the loop plays as if the song went round twice. The
  test is that the jump at the seam is no bigger than the music's
  99.9th-percentile step.
- **Where it plays.** While the hub is open, and only then: never on a hunt,
  per "No music in play" above. It comes up over `music_fade_in` (2.5 s) and
  goes over `music_fade_out` (1.5 s) when the hub closes, and starts from
  the top each time the hub opens.
  - **Bus:** the music bus, so the settings page's music level and mute, and
    the master, govern it.
  - **Generation:** about 0.5 s of work on a thread of its own at startup,
    so the first frame does not wait for it.
  - **Format:** stereo at 32 kHz, so the cymbals keep their top. Every
    other sound is mono at 22 kHz.
- **`--music-wav`** writes it, twice round so the loop's seam can be heard,
  to `userdata/music/lodge-score.wav`, without opening the game.
- **Not yet heard.** The tests check that it:
  - is the right length and tempo;
  - never clips;
  - has no seam;
  - has a verse lighter than its chorus;
  - has guitars that stand left and right;
  - has a riff with weight under 150 Hz.

  Whether it is good is for Andrew's ears.

### Gunfire

A gunshot is by far the loudest thing in the game, and it is the only signal
the player emits deliberately.

**Every shot alerts dangerous creatures within 300 m, and each one moves 30 m
towards where the shot came from.** They investigate rather than charge — they
do not know what you are yet, only where the noise was.

**Every shot also scatters benign creatures within 300 m, each moving 50–75 m
away from it.** They do not investigate; they leave.

**Both are per shot** — one discrete step each time the trigger is pulled,
after which the creature resumes what it was doing. No single shot starts a
pursuit. That is what makes *repeated* fire the threat rather than any
individual round, and it is why a player who fires once and moves is in a
different situation from one who empties a magazine where they stand.

The arithmetic is deliberately legible: 300 m of alert radius closed 30 m at a
time means **ten shots bring a predator from the edge of its hearing all the
way to you**. Half a magazine. So rapid fire is not merely noisy in the
abstract, it is a countdown with a number the player can feel, and the
difference between one carefully placed shot and a panicked burst is the
difference between an animal that noticed something and an animal that is
standing in front of you.

And the two radii pull in opposite directions, which is the part worth having:
**gunfire empties the island of everything harmless and fills it with
everything dangerous.** A herbivore is 50–75 m further away per shot while a
predator is 30 m nearer — so the prey leaves faster than the hunter arrives,
and three or four rounds turn a living landscape into a funnel. For a
hunt-and-survive run that is exactly the right pressure: shooting your way
through the problem is an available strategy that visibly makes the island
worse.

This is what replaces scarce ammunition. Unlimited rounds with a 300 m price
tag per trigger pull enforces restraint far better than a dwindling counter,
because the cost is immediate, visible in the world, and caused by the player
rather than imposed on them.

It also sets the sense hierarchy. Gunfire reaches **300 m**, scent **25–175 m**
depending on where you stand, and your footsteps **30–50 m** at worst. The
loudest thing on the island is your own weapon, by a factor of two over the
next-longest sense — which is the correct answer for a game about stalking.

### What follows from this

Reading the wind, choosing an approach, and deciding whether to spend speed or
silence *is* the hunt. The systems above are not atmosphere around a shooting
gallery; they are the reason a shot is available or not.

The three ranges together give the intended rhythm, and the terrain decides
which of them dominates. On exposed high ground: scent at ~175 m decides
whether you get an encounter at all, the masked rustle barely matters, and
sight decides whether you get the shot. In the sheltered interior the order
inverts — scent dies at ~25 m, so the hunt starts at the unmasked noise radius
and patience replaces approach direction as the skill being tested. Each sense
takes over as the last one stops mattering, which is what makes a stalk a
sequence of decisions rather than one approach roll.

---

## A hunt, start to finish

There are two island hunt types and one city one. They share every system and
differ only in what populates the map and what ends the session.

### Trophy hunt

The classic. A species chosen at the start — **or "any animal"** — plus
**10–20 other creatures** sharing the island as context, hazard and
distraction.

Winning means **tranquilising a target**, not killing it:

| Target | Tranquiliser hits needed |
| --- | --- |
| Small species | 1 |
| Large or dangerous species | 2 |

Two hits on the big animals is the whole difficulty curve in one number. The
first dart commits you — it does not drop the animal, it tells the animal
something is happening, and now you need a second shot on a creature that is
leaving or coming for you. A single-dart kill-equivalent would make size
irrelevant.

#### Choosing the quarry, and taking more than one

Andrew, 2026-12-03: the player "should also have the choice of 'any animal' for
their targeted species and may hunt multiples if they want."

- **"Any animal" is a selectable quarry.** Whatever the island generated is
  fair game, and the first capture of anything counts.
- **A capture does not end the hunt unless the player says so.** They may keep
  going and take as many as they can.

On each capture the player **chooses**: finish the hunt there, carry on to the
extraction point, or carry on hunting.

**"Any animal" grants no progression** — see "Trophies count, but they are not
worth points". It is played with the armoury the profile already has, which is
what makes it the free hunt rather than the efficient one: a player who wants
to widen their armoury has to name a species and go and find that species.

Three things fall out of all this, and they are why it is a good change rather
than merely a permissive one:

1. **It is the difficulty dial the mode was missing.** A named species is a
   stalking problem with a fixed answer; "any animal" is an open hunt that a
   new player can complete and an experienced one can turn into a
   self-imposed challenge by going after the hardest thing on the island.
   Nothing had to be built to get that — the roster already varies by seed.
2. **The two choices do not compete.** Because "any animal" pays nothing, it
   cannot become the optimal way to farm the armoury, which it would have been
   if captures counted: take the easiest thing on the island, repeatedly. The
   player picks between a wager and a free hunt, not between a fast grind and
   a slow one.
3. **It sharpens the "nothing respawns" rule into a real cost.** Every capture
   permanently removes an animal from an island that does not refill, and a
   tranquilised animal never wakes. A greedy hunt strips the map it is
   happening on — which is the player's choice to make, and visible while they
   make it.

It also simplifies the reassignment case: with "any animal" selected there is
no single quarry to lose, so neither reassignment message applies and a
predator killing something is a lost opportunity rather than a changed
objective. Those messages are for a named-species hunt.

**The trophy hunter carries no lethal weapon. Evasion is the answer.**
"Tranquilise it or die trying" is literal: an Allosaurus that has decided to
come cannot be fought, because a dart is four seconds to onset, four to
reload and two of them on anything large. The tranquiliser remains *usable* on
a predator, but at eight seconds of committed exposure it is a desperate
measure rather than a defence.

A lethal sidearm was the obvious alternative and it was rejected, because it
would have quietly destroyed the mode. The trophy hunt's entire identity is
that **nothing can hear you** — a sidearm drags the 300 m alert radius into
the one hunt built on silence, and a player who can shoot their way out will,
every time, which turns a stalking game into a worse version of the survival
one.

What makes this work rather than merely punishing is that **evasion uses the
same knowledge as stalking.** Reading the wind to avoid being smelled is the
same skill as reading it to approach; knowing that the sheltered interior
carries no sound but holds your scent close is useful whether you are hunting
or hiding. The perception rules become survival tools without a single new
system, and the player who has learned them is rewarded in both directions.

Two consequences worth noting. **Terrain is the weapon** — lava the predators
steer around, water, ridgelines and distance are the tools available, and the
navigation design already avoids lava and steep ground, so those barriers are
real rather than scripted. And a trophy hunt is the **only** mode that leaves
the island as it found it: no gunfire means nothing is scattered or summoned,
so the population the player arrives to is the population they stalk through.

### Hunt and survive

No trophy. The island is populated with **2–5 dangerous creatures** and
**10–20 benign** ones, and the session is about getting off it.

It ends either by **reaching extraction while dangerous creatures are still
alive**, or by **eliminating the last dangerous creature** — at which point
the hunt is over wherever the player happens to be standing, because there is
nothing left to survive.

That gives the player two honest routes with different risk: run for the drop
zone with predators still hunting, or clear the island and walk out
unthreatened. Neither is the "correct" one.

### Siege — Detroit

Same structure, city counts: **10 dangerous and 10 benign creatures**, and the
win condition is **no dangerous creatures left**. Extraction is not the out —
the city has to be cleared. This is the action ruleset, and it shows in the
numbers: four times the predators of an island hunt.

**The player chooses a side: human or dinosaur.** Settled by Andrew
2026-12-03, closing the last scope question — Cityscape's playable dinosaurs
are in. Siege is therefore the only mode with a side to pick, and the only one
where the perception system is pointed back at the player: as a dinosaur, the
human agents are the ones with sight cones, and the player is the thing being
smelled.

It is affordable for the same reason creature-on-creature combat is. Perception
is observer-agnostic, so playing the predator means driving a creature body
with the player's controller rather than building a second game — and the
scent, sight and sound rules work unchanged with the roles swapped. The costs
that are real: a third-person camera, a dinosaur's melee attack as a player
verb, and the human agents needing to be worth fighting. All of it is M8, and
none of it is on M2's critical path.

### Weapons follow the hunt type

**A trophy hunt is a tranquiliser hunt. Everything else is lethal.** The
weapon is not a loadout preference, it is what the hunt type is *for*, and
the two play nothing alike.

**The tranquiliser is silent.** No report, and no 300 m alert — the gunfire
rule below simply does not exist on a trophy hunt. That completes the
separation between the two hunt types at the level of the weapon rather than
the rules: on a trophy hunt the only things that can give the player away are
scent, sight and their own footsteps, so it is a pure stalking problem. The
penalty for a bad dart is paid entirely by the animal that was hit — it runs,
and nothing else on the island is any the wiser.

The tranquiliser takes **4 seconds to take effect** and **4 seconds to
reload**. Darts needed:

| Target | Darts |
| --- | --- |
| Smaller than a polar bear or a yeti | 1 |
| Anything larger | 2 |

The dart count stops at two deliberately — it is a capture rule, not a damage
model, and the lethal scale below does not apply to it. What makes it hard is
the clock, not the count: a single dart does not drop the animal for four
seconds, during which it knows something has happened and is leaving or
coming. Two darts means a reload in the middle of that, so a large-animal
capture is at minimum **eight seconds of committed exposure** next to an
alarmed animal. That is the trophy hunt's entire difficulty, and it is why
patience before the shot pays: the shot itself cannot be rushed.

**What a darted animal does in those four seconds:**

- **Anything not dangerous flees** — scores of metres, not a token few steps.
  So the second dart has to land on a running animal, and the player has to
  watch where it finally drops rather than assuming it fell where it was hit.
- **A dangerous species either flees or attacks, depending on whether it had
  seen the hunter before the dart landed.** Unseen, it runs from something it
  cannot identify. Seen, it comes for the thing it knows is there.

That second rule is the one worth protecting in implementation, because it
makes stalking matter *at the moment of the shot* and not just before it. Two
players can land the same dart on the same Tyrannosaur and get a fleeing
animal or a charging one, decided entirely by whether they were spotted on the
way in. It is also a straight read of perception state that already exists —
"has this creature seen the player recently" — rather than a new system.

**Lethal weapons** hold **20 projectiles** and recharge a full 20 in **3
seconds**. Hits to put a creature down scale with its size:

| Size | Hits |
| --- | --- |
| Smaller than a polar bear | 1 |
| Up to elephant size | 2 |
| Elephant to the largest creature | linear, 2 → 10 |
| The largest creature | 10 |

**Interpolated on body length, not mass** — and that choice matters more than
it sounds. Mass scales as roughly the cube of length, so interpolating on mass
puts *every huntable animal* at 2 hits and reserves everything from 3 to 10
for the one unhuntable sauropod, i.e. the scale would have done nothing at all
where it is actually felt. On length it spreads properly:

| Species | Length | Hits |
| --- | --- | --- |
| Velociraptor, Smilodon, Yeti | ≤2.5 m | 1 |
| Ceratosaurus, Ankylosaurus, mammoth | 5–7 m | 2 |
| Allosaurus, Stegosaurus, Triceratops | ~9 m | 3 |
| Tyrannosaurus rex | ~12 m | 4 |
| Spinosaurus | ~14 m | 5 |
| Brachiosaurus | ~25 m | 10 |

Lengths come from the species data, so this is one function of a number each
species already carries rather than a hand-maintained table of hit points.

The asymmetry between the two weapons is the point, and it is total:

| | Tranquiliser (trophy hunt) | Lethal (everything else) |
| --- | --- | --- |
| Noise | **Silent** | 300 m alert, pulls predators 30 m in |
| Ammunition | — | Unlimited, 20 per magazine, 3 s recharge |
| Cadence | 4 s reload, 4 s onset | Effectively continuous |
| Shots on target | 1–2 | 1–10 by body length |
| What a bad shot costs | A fleeing animal | A wounded animal *and* an audience |

One careful shot every four seconds with no margin, against twenty rounds and
a three-second pause. So a trophy hunt is a silent stalking problem where the
only thing you can alarm is the animal in front of you, and a survival hunt is
a loud one where every trigger pull is an invitation. Both fall out of the
weapon rather than out of a rule telling the player how to behave, which is
the whole reason to specify tools rather than tactics.

### Weapons, as built (2026-12-04)

Andrew set the default armoury the same day it was built, and changed two
numbers above in doing so:

| Gun | Holds | Reload | One hit | Hunt |
| --- | --- | --- | --- | --- |
| Semi-auto rifle | 20 | 3 s | 1 round | survival |
| Double rifle | 2 | 4 s, once both are spent | **3 rounds** | survival |
| Tranquiliser | 2 darts | 4 s for the pair | a dart | trophy |
| Bow (2026-12-14) | 1 arrow, unlimited | 0.3 s | **0.6 of a round** | survival |

**Trophy-unlocked, as built 2026-12-14** (branch `guns`; Andrew's calls for
trophy progression, M5). Counts, magazines, powers, the crossbow's 80 m and
2 s are Andrew's; everything else is mine. All are sliders
(`WeaponParams`, the F1 panel's "trophy-unlocked weapons"):

| Gun | Opens at | Holds | Reload | Between shots | One hit | Heard (gunfire rule) |
| --- | --- | --- | --- | --- | --- | --- |
| Lever-action rifle | 2 trophies | 4 | 3.5 s | 0.35 s | 2 rounds | 300 m (1×) |
| Heavy semi-auto | 4 | 5 | 3.5 s | 0.25 s | 2 rounds | **450 m** (1.5×) |
| .600 Nitro double | 4 | 2 | **6 s** | 0.4 s | **6 rounds** | **750 m** (2.5×) |
| Crossbow | 4 | 1 bolt, unlimited | 2 s | — | 1.2 rounds, 80 m | silent |
| Shotgun | 6 | 5 shells | 4 s | 0.7 s (pump) | 9 pellets × 0.3, 40 m | 360 m (1.2×) |
| MP5 (2026-12-15) | 6 | 50 | 3 s | 0.45 s per burst | **5-round burst** × 0.4, 150 m | 240 m (0.8×) |

- **The MP5** (Andrew, 2026-12-15: "an MP5 with 50 rounds available after 6
  trophies", "5 round burst"). One pull fires a burst of five, the first at
  once and the rest 0.075 s apart, each climbing 0.15° above the last. It is
  **one report per pull**, because the gunfire rule moves animals one step
  "each time the trigger is pulled". The rest of the numbers are mine: 400
  m/s from a 50 m zero, 0.4 of a round each (so a burst in the body is two
  rounds), and a pistol round's quieter report. The model is a black receiver
  with a cocking tube, a curved magazine, a drum rear sight and a hooded front
  post.

- **Louder guns are heard further.** Each `Gunshot` carries its gun's
  `report`, and the gunfire rule's 300 m radius is multiplied by it — the
  same pull and push, from further off. The audio plays a deeper,
  longer boom (`synth::heavy_report`) from 1.15× up, a little louder with
  the report's reach.
- **The rifles share** the rifle's 400 m range, 760 m/s and 100 m zero.
- **The crossbow is the bow's kind:** no `Gunshot`, a quieter, harder
  twang for the hunter only (`Loosed`), and its bolts drawn by `arrows.rs`
  — 0.42 m, a bright alloy shaft with the orange vanes — in the air, in the
  ground, in an animal, and spent past 80 m. 95 m/s from a 30 m sight: two
  metres low at 80 m.
- **The shotgun's pellets are rounds.** Each goes through the same flight
  and hit rules, spread evenly over a 2° half-angle cone, and loses power
  in a straight line to 40% of it at its 40 m range. At 8 m a charge drops
  a Pachycephalosaurus; at 36 m it does less than one rifle round. A pellet
  through the skull is a head shot.
- **A head shot still kills outright with every lethal weapon** (a test
  fires each through a skull).
- **Viewmodels** (`viewmodel.rs`, primitives): the lever-action has a brass
  receiver, the tube magazine under the barrel and the lever's loop; the
  heavy semi-auto is the semi-auto made chunky — fat barrel, muzzle brake,
  steel handguard, deep box magazine, big scope; the .600 Nitro is the
  coach gun's bigger brother — 0.62 m barrels of 23 mm against the double's
  16.5, set wider, a raised rib with express leaves, a broad blacked action
  with bright side plates and a top lever, a beavertail forend; the crossbow
  has its prod across the front on a riser, a stirrup, a latch, and a string
  that is back on the latch with a bolt on the rail while loaded and forward
  against the prod once loosed; the shotgun is a pump with a short fat barrel,
  a magazine tube and a ribbed fore-end. Kick scales with the gun (Nitro
  1.7×, shotgun 1.35×, heavy 1.2×, lever 0.9×, crossbow 0.5×).
- **Reloads sound like the action:** cartridges into the lever's tube and the
  lever worked; the heavy semi-auto's magazine; the Nitro's break-action; the
  crossbow spanned (`Mechanism::Span`) and a bolt laid on; five shells and a
  pump (`Mechanism::Pump`).

- **The double rifle looks like a coach gun** (Andrew, 2026-12-14): "two
  barrels side by side like an old stage coach shotgun but with longer
  barrels, 0.6m in length". It has two barrels set apart, exposed twin
  hammers and a band at the muzzle (`viewmodel::DOUBLE_BARREL`).

- **Sighting, as built 2026-12-14** (branch `sights`; Andrew: "a key to bring
  up the scope to the eye like one was sighting through it. On
  rifles/crossbow the key would do the same like you were looking down the
  sights"). His calls: **the right mouse button toggles** (press to raise,
  press again to lower), **the scope zooms and the irons barely**, the aim is
  **steadier** and the hunter **walks slowly** while sighting. The numbers
  are mine, all sliders (`sights::SightParams`, the F1 panel's "Sights"
  section, saved with the settings):
  - **Toggle:** only with the mouse captured and the UI not under the
    pointer, so right-drag look with the cursor released still works.
    Raises or lowers in **0.2 s**, eased.
  - **Zoom:** the semi-auto and heavy semi-auto **4×** (70° → 19.9°
    vertical), every other weapon **1.3×** (→ 56.6°). True magnification —
    the half-angle's tangent divided by the zoom. The mouse turns by the
    same factor (a quarter as fast through the scope).
  - **Scoped rifles:** from 85% of the raise the gun gives way to the
    scope's view — a black surround, a round field 94% of the screen's
    height, a duplex reticle (1.5 px lines, 6 px posts stopping at 38% of
    the radius) and a vignette over the outer 14%, drawn with UI nodes and a
    mask texture made at startup (no asset).
  - **Open sights:** each gun has a line of sight, rear and front
    (`viewmodel::sight_picture`), and raising puts it through the eye with
    the cheek 15 cm behind the action: the bead (double, shotgun), the bead
    in a notch (lever-action and .600 Nitro — their rear sights are new), a
    post in a notch (the tranquiliser, new), or the crossbow's **reflex
    dot** in an open window (which replaces its red-dot tube) sits exactly
    on the screen's centre. A stock wrist was added behind each action so
    the eye looks down the wood into the breech. The view's near plane
    comes in from 10 cm to 5 cm at the eye so the stock is not sliced open.
    The **bow** is drawn to the cheek: at 62 cm arm, canted 0.3 rad, the
    arrow 6 cm under the eye running straight down the line of sight.
  - **Steadier:** the sway ×**0.5** at the eye, stacked with the crouch and
    the steadier-aim perk. The reticle, the sights and the shot all move
    with the same sway, so what you see is still where it goes.
  - **Slow:** walking (or hurrying) is capped at **2.0 m/s**. **Holding
    Shift to run drops the sights** and runs at full pace. That was my pick
    of the two options, and Andrew confirmed it on 2026-12-17, with the
    rest of these numbers as built.
  - **Dropped by itself** when the hunter starts to run, swims, climbs a
    trunk or a ladder (a perch is fine), is stunned, flies the dev camera,
    when the hunt ends or the hub opens, and when the weapon changes.
    **Lowered for a reload** and raised again after it, except on the bow,
    which nocks at full draw.
  - The HUD's crosshair hides while sighting; the HUD's text stays.
    `--sights-shots` photographs every weapon raised
    (`userdata/screenshots/sights-*.png`, plus the semi-auto unsighted and
    half-raised) and judges the zoom, the scope's view and the crosshair.

- **A gun reloads by itself only when it is empty** (Andrew, 2026-12-04): a
  double with one barrel fired keeps the other until it is fired or the
  player presses `R`, and a pair — darts or rounds — takes four seconds.

- **The survival hunter picks one rifle before the hunt and keeps it.** No
  switching in the field. Chosen in the hub's armoury, or `--rifle
  double|bow|lever|heavy|nitro|crossbow|shotgun` (which ignores the locks).
- **One round per click, on every gun.** Faster-firing, heavier-calibre guns
  are what the lifetime trophy count unlocks — the table above.
- **The tranquiliser is the double rifle firing darts**, without the power:
  two loaded, one per click, four seconds to reload the pair. **This
  replaces the 4 s reload between darts above**, and with it the "eight
  seconds of committed exposure" for a large capture: two darts can now land
  within a second of each other, and the large-animal capture is the 4 s
  onset. The onset runs from the *first* dart, so a hunter who keeps firing
  does not keep the animal on its feet.
- **A head shot kills outright**, whatever the size. The first and only hit
  region in this pass; everywhere else costs the gun's power off the shared
  health pool.
- **Shooting from a tree is allowed**, any weapon. A rifle in a tree beats an
  Allosaurus; a Tyrannosaurus still shakes you out.
- **A kill the player leaves attracts predators; a capture does not.** The
  first predator downwind of the body, within the range the wind carries
  scent there, makes it its carcass and comes to feed — so a careless kill is
  a feeding site on the walk back. Every kill and capture now leaves the body
  on its side for the session, which is also the carcass visual.
- First pass: **hitscan, no bullet drop** — replaced 2026-12-07, below. The
  HUD has a crosshair.
- **Ballistics, as built 2026-12-07.** A round leaves at **760 m/s** from a
  sight **zeroed at 100 m**: true at 100, two centimetres off at 40, a metre
  low and half a second out at 400. A dart leaves at **120 m/s, zeroed at
  30 m** (Andrew, 2026-12-11, raised from a first pass of 90 m/s that was
  "only usable inside ~50 m"): half a metre low at 60 m and half a second
  late, a metre low at 70, nearly four metres at its 120 m limit — so a dart
  is still a close weapon by physics, not only by its range number, but a
  60–70 m shot is a fair one. Holdover and lead are the
  player's; the dev panel prints both for four distances. Nothing is drawn in
  flight. My numbers, from real big-game rifles and gas dart guns, all
  sliders.
- **A miss shows where it landed, as built 2026-12-11** (Andrew's pick from
  the open list). With drop and flight time a miss used to leave no mark, so
  holdover could not be learned by shooting. Now a round that goes into the
  ground kicks up a **puff of dust tinted from that ground**, lighter than it
  so it reads, and one that goes into the water throws a **white splash** —
  a round stops at the water's surface, never the lake bed. A puff lasts
  1.8 s and is drawn true size within 100 m and larger beyond, so a far miss
  is still visible. A puff, not a decal: the ground keeps no marks. Sliders
  for size and seconds.
- **A hit is seen and heard, as built 2026-12-11** (Andrew's picks from a
  polish list). A rifle round going into an animal throws **a short burst of
  red mist** where it went in, sprayed back towards the shooter so it is on
  the side the hunter can see, gone in under a second. And a beat later the
  hunter hears **the thump of the hit** — a dull *thwop*, nothing like the
  gun — from where the round went in, late by the speed of sound (half a
  second back from 200 m), fainter with distance, muffled by wind like every
  sound in the world. It says *hit*, not where or how badly; the blood trail
  is still how you learn that. A miss sends nothing back. **Darts throw no
  mist and make no thump**: the animal bolting is the news.
- **A reload is heard part by part** (also 2026-12-11): magazine out,
  magazine in, the bolt for the semi-auto; open, a cartridge or a dart into
  each barrel, shut for the two break-actions. Timed as shares of the reload,
  so the reload-time sliders move the sounds with them. In the hunter's
  hands, so not spatial and not muffled; **the animals do not hear it**.
  Synthesised like the rest of the audio; the volumes, the hit's range and
  the speed of sound are sliders.
- **The gun is on screen, as built 2026-12-11.** Each weapon is a simple
  model held at the lower right — semi-auto, double rifle, tranquiliser with
  a dart showing in the breech while loaded. It kicks on a shot, drops and
  cants for a reload, and bobs with the stride. It is put away while
  swimming, climbing, stunned or after the hunt ends. Primitive shapes for
  now; a modelled gun is the visual pass, not a release gate. Offset, recoil
  and sway are sliders, plus a show/hide box.
- **Hit regions and the blood trail, as built 2026-12-07.** Five capsules now:
  skull, torso, neck, legs, tail. **The head kills outright** (Andrew's rule,
  unchanged); **the body takes a round**; **a leg or the tail takes half a
  round** — the badly placed shot, my number, a slider. Every rifle wound that
  does not kill **bleeds for three minutes**, and the animal **runs 60–120 m**
  from the shot (the dart's run, scored above the gunfire push so the shot
  that hit it cannot shorten it) — unless it saw the shooter and is a
  predator or bigger than a polar bear, in which case the wounded rule brings
  it at you. Andrew chose **a blood trail followed by eye**: a spatter where
  it was hit, then a drop every 2.5 m it travels, each gone after five
  minutes, so a trail goes cold. Nothing on the HUD or the map. The darts
  draw no blood. `--track-test` proves it and photographs the trail.
  **Bleeding out and blood trails, Andrew 2026-12-07:** "animals will bleed
  to death if wounded more than 75% of life. otherwise, they stop bleeding.
  predators might follow blood trail if they haven't fed in the past 30
  minutes." So a wound leaving an animal below a quarter of its health
  bleeds until it dies — over **two minutes**, my number, dripping heavier as
  it goes — and the body is the hunter's kill, left unclaimed for whatever
  smells it. Any lesser wound stops bleeding after three minutes. A predator
  unfed for **30 minutes** that is downwind of a drop within 40 m (times its
  scent sensitivity), or within 10 m of one whatever the wind, walks the
  trail towards the freshest blood — to the animal, which a wounded animal
  cannot outrun, or to its body. Which closes another loop: a careless shot
  that does not kill on the spot stocks the island with a predator's meal
  and leads the predator to it, along the same trail the hunter is
  following.
  **A bleed-out is not announced**, Andrew 2026-12-11: no HUD line and no
  map mark when a mortally wounded animal dies out of sight — only the kills
  counter moves. The trail is how the body is found.
- **Survival is the default hunt until the lodge exists**, so the gunfire rule
  is on show from the first click. `Tab` swaps hunt type during development.
- **The bow, as built 2026-12-14** (Andrew's hub call, M5 below). A survival
  weapon only; `--rifle bow` until the armoury exists. My numbers, all
  sliders:
  - **Silent.** No `Gunshot` is written, so nothing on the island hears it.
    The hunter hears the string (a low thrum) and the nock clicking on, like
    a reload — in his hands, not spatial, heard by nothing else.
  - **Weak per arrow: 0.6 of a round.** Two body arrows for anything below
    polar-bear size, four for a 200-point animal such as a Pachycephalosaurus,
    eight for a Stegosaurus. A leg or tail takes the same share of that as a
    rifle's. **The head is still the head**: one arrow kills.
  - **Range 50 m, 0.3 s between arrows, unlimited.** A one-arrow "magazine"
    that refills itself — the 0.3 s is the nock, not a reload to manage.
  - **Arrows fly visibly and drop.** 65 m/s from a sight zeroed at 20 m:
    ~0.35 m low at 30 m and ~1.7 m low and 0.77 s out at 50 m, so the 50 m
    shot needs holdover; the dev panel prints it. The arrow is drawn along
    the same arc the round flies (`arrows.rs`), with blaze-orange fletching
    so it can be followed.
  - **Arrows wound exactly like rifle rounds** — the same regions, the same
    blood mist, thump, bleed and run — only weaker.
  - **Where an arrow lands it stays.** A miss stands in the ground, tip buried,
    for two minutes and then sinks; into water it splashes (a smaller puff
    than a round's) and is gone. A hit stays in the animal and goes with the
    body. Capped: 40 in the ground, 8 per animal, oldest first.
  - **Past 50 m an arrow is spent**: no damage, it falls with drag and sticks
    wherever it lands.
  - `--bow-test` proves all of it through the click's `Fire` message and
    photographs an arrow in flight, the body hit and arrows in the ground.

### Rules common to all three

- **Spawn at the drop point.** `find_drop_zone` already picks one, and the
  extraction point is the same place, so the way out is a route the player
  already knows through terrain that has since noticed them.
- **Nothing respawns.** Every creature on the map is finite, which is what
  makes "eliminate the last one" reachable and makes ammunition decisions
  permanent.
- **A tranquilised animal stays down for the rest of the session.** It does
  not wake up. A dart is as final as a bullet, which is what makes
  tranquilising a legitimate alternative rather than a handicap.
- **No time limit.** Patience is the skill the perception rules reward, and a
  clock would undercut the one thing that makes slow movement valuable.
- **Death ends the hunt.**

### The session loop, as built (2026-12-04)

`src/session.rs`, with Andrew's answers to the parts above that were open:

- **Extraction is an obelisk at the drop zone with a call button.** Andrew:
  "an obelisk with a call button, survive 15 more seconds and a spaceship
  tractor-beams you up." `E` at the obelisk calls it; the ship comes down out
  of the sky over the fifteen seconds, so the countdown is visible as well as
  on the HUD; then it hovers with the beam on **until the hunter steps into
  it** — the beam does not come to you — and lifts them out. The obelisk has a
  glowing cap so it can be found again from across the island.
- **Death ends the hunt** — by teeth, lava, a fall from a shaken tree or the
  sea. A summary says what happened and what was taken; `Enter` starts a fresh
  hunt on a new island. There is no respawning at the drop zone any more.
- **A trophy hunt names a random species** from those on the island and tells
  the hunter on arrival. The quarry is the *species*: capturing any one of it
  is the trophy, which is simpler than designating an individual the player
  cannot tell apart from its herd-mates. One killed by anything else is
  `Main Quarry died .. selecting new`; the last one gone is
  `No trophies available .. survival mode now`. Capturing one offers the
  choice on the HUD: `F` to finish there, or carry on, or walk to the obelisk.
- **Hunt and survive ends when the last predator is down**, wherever the
  hunter is.
- **The sea:** "over your head", and not in a lake. The hunter **swims at the
  surface, slowly, and cannot shoot**; on going in there is a **one in five**
  chance of being taken by a *Mosasaurus* or *Cretoxyrhina*, named in the
  message, rolled once and re-armed on reaching dry land. Lakes are swum in the
  same way and carry no roll.
- **Built since:** a predator following the hunter into a lake (2026-12-07,
  "Water as an escape route"), and the **"any animal" quarry** (2026-12-07):
  `Tab` cycles survival → named trophy hunt → any animal, `--hunt any` starts
  in one, and the dev panel has the checkbox. The first capture of anything
  offers the finish; no quarry is named, so neither reassignment message
  fires; and only a named quarry's capture counts as a **trophy** — the
  summary says so.

### What the counts are actually for

A map holds at most about **25 creatures** — five dangerous and twenty benign
at the extreme. That is a budget, not a guess, and it is small enough to be
affordable: the floor spec leaves at least 43% of the Intel UHD's frame budget
spare, and only a fraction of those 25 are ever near the player at once.

The counts also set the pacing. 10–20 benign creatures means the island is
alive rather than a shooting range with one animal in it, and it means the
target is genuinely hidden among others — finding the right animal is part of
the hunt. 2–5 dangerous ones is few enough that each encounter is an event and
that clearing them is a real option, which is what makes the "eliminate the
last one" ending work.

### How creatures are distributed, and what the island does to itself

- **Herbivores can spawn singly or as a herd** of their own kind. So the trophy
  target may be one animal among several identical ones, and picking the right
  individual out of a group is part of the stalk.
- **Predators are solitary and territorial.** Andrew, 2026-12-03. Never packs,
  and each one holds a patch of the island rather than wandering it freely — so
  a predator met once is a predator that will still be roughly there later, and
  the player can learn and route around the island's dangerous ground. It also
  spreads the dangerous population out by construction rather than by a spawn
  rule that has to be tuned.
- **Herbivores never fight each other.** Only predators fight, and what they
  fight is prey.
- **Creatures fight each other.** The island is not staged for the player's
  benefit, and a predator will take a herbivore — including the one the player
  came for.

#### But a predator does not simply get its kill

Andrew, 2026-12-03: "A carnivore could kill a herbivore if it was unaware of
the carnivore and the predator could overtake it. Or if it was wounded and
unable to get away."

So predation has two routes and neither is automatic:

1. **Ambush** — the prey had not noticed, and the predator was fast enough.
2. **The wounded** — it noticed, but could not get away.

This is the rule that makes everything else pay off, and it does it without a
single new system:

- **Being alert is a herbivore's survival mechanism**, which is exactly what
  the perception system already models. An alert herd is a safe herd. The 100 m
  scatter stops being atmosphere and becomes the thing that keeps them alive.
- **Grazing is what makes an ambush possible.** A feeding animal has its head
  down and does not notice — so the two rules Andrew gave in consecutive
  breaths combine into the ambush mechanism, with nothing invented in between.
  A grazing animal is a vulnerable animal, which is also precisely what makes
  it a stalkable one for the player.
- **Relative speed decides the chase**, so the roster writes its own outcomes:
  the light fast herbivores outrun most things, and the heavy armoured ones —
  Stegosaurus, Ankylosaurus, Triceratops — cannot and must rely on being
  unkillable instead. Nobody has to script who eats whom.
- **And the player's careless shot rings a dinner bell.** A wounded animal is
  one that cannot get away, so wounding something and failing to finish it does
  not merely make an angry animal — it makes a predator's meal, while the shot
  itself has already pulled every predator within 300 m thirty metres closer.
  The hunter's mistakes are what stock the island with carcasses, and carcasses
  are what make predators predictable. That loop closes itself.

**Two derivations rather than instructions**, flagged as mine so they can be
overruled: that a **wounded animal moves slower** is how "unable to get away"
has to work mechanically; and that **some herbivores are faster than some
carnivores** is what makes the first route a real contest rather than a
formality.

**Andrew confirmed both on 2026-12-17, with a number:** "wounded animals move
at half speed and if they are strong enough, may still outrun the
carnivores". So `wounded_speed` is 0.5 (it was 0.55), and the wounded route
is no longer automatic.
- **How a kill is judged now.** A wounded quarry is taken only by a predator
  faster than its half speed (`behaviour::takes`, `top_speed`). A predator's
  own wound halves it too.
- **Examples:**
  - a hurt Triceratops, at 4.9 m/s, is run down by the Allosaurus it
    outran unhurt;
  - a hurt Gallimimus, at 7.0, still outruns a hurt Allosaurus, at 4.75.

#### Feeding, and what a carcass is

Andrew, 2026-12-03: "Herbivores do stop and eat on a regular basis. A carnivore
may eat at a kill several times a day until the carcass is consumed, and then
wanders off for its next meal."

- **Herbivores graze.** They stop regularly, head down, for a spell, then move
  on. Grazing is the default state of a benign animal rather than wandering.
- **A kill leaves a carcass**, which persists.
- **A predator returns to its carcass and feeds from it repeatedly**, over a
  long period, until it is consumed — and only then goes looking for its next
  meal.

This is the most valuable thing in the simulation for the smallest amount of
code, and the reason is that **a carcass is a place the player can learn**:

1. **It makes a predator predictable without making it stupid.** Find a kill
   and you know where the dangerous animal will be, repeatedly, for a long
   time. That is the single best piece of information a trophy hunter could
   have, and nobody authored it — it falls out of the feeding rule. It turns
   tracking from an abstraction into a thing with a destination.
2. **A feeding animal is a distracted animal**, which is the window a hunter
   with no weapon needs. Approaching a predator at its kill should be the most
   dangerous thing in the game and also the most *possible*.
3. **A grazing herbivore is a stationary target**, which is exactly what a
   trophy hunt wants — and because a grazing animal has its head down, the
   sight cone that usually protects it is pointed at the ground. The stalk is
   a race against it finishing its mouthful.
4. **It gives the island a clock that is not a timer.** DESIGN.md rules out a
   time limit, but a carcass being consumed over a session is a slow change
   the player can read, which is the good half of a clock without the bad.

The numbers — how long a feed lasts, how many feeds a carcass gives, how long
a graze lasts — are tunables with no settled values. What matters is that a
carcass outlasts several visits.

#### Carnivores against carnivores (2026-12-03)

Andrew, extending the predation rules the same day:

> Carnivores may prey on other carnivores if they are different species. Now if
> two trexes meet each other probably coming together after hearing gunshots or
> randomly as they transit the island .. they may fight eachother. They may both
> be wounded during the encounter or one dies after being bitten several times.
> Once the trex hits 50 percent life it will attempt to flee. Wounded carnivores
> do not flee the hunter if they can see/smell the hunter. Carnivores will prey
> on herbivores if they can ambush or run down if seen.

Six rules, and they turn the island from a food chain into a food web.

**Predation and fighting are different things, deliberately.** Predation is
decisive: the conditions are met and the quarry dies. A fight is attritional:
bites take health off and either animal may walk away hurt. That asymmetry is
not realism, it is load-bearing in both directions. Predation has to stay
decisive or the feeding loop never starts and there are no carcasses; a fight
between equals has to be survivable or an island strips itself of predators in
the first few minutes. Which of the two happens is decided by size: another
species close to your own length, or any animal of your own species, is a
fight. Anything meaningfully smaller is a meal.

**"Run down if seen" is the new third route to a kill**, beside ambush and the
wounded, and it is the one that makes the roster's charge speeds decide the
food web without anyone scripting it. An Allosaurus at 9.5 m/s runs down a
7.5 m/s Stegosaurus in the open; it cannot catch a 9.8 m/s Triceratops at all
and has to ambush one; a Tyrannosaurus at 11.0 catches everything that lives
here. Nobody wrote "Allosaurus eats Stegosaurus" — and moving either number in
the dev panel rewrites the web live.

It also sharpens what being alert is worth. Before, an alert herbivore was
safe. Now **an alert herbivore is safe only if it is also fast**, which is the
honest version: that is what being slow costs, and it is why the armoured slow
ones have to be unkillable instead.

**One health pool, shared with the player's weapons.** Andrew's call. Animal
health is DESIGN.md's own hits-to-down table — 1 round below polar-bear size, 2
to elephant, linear 2→10 to the largest — times the damage of one round, so a
bite and a bullet draw from the same number. The consequence is the point: a
Tyrannosaurus softened in a fight is genuinely easier for the player to drop,
and an animal wounded by anything is wounded for *everyone*. Two carnivores
fighting becomes an opportunity rather than scenery.

**Half health breaks off a fight — but never breaks off from the player.**
Those are two of Andrew's sentences in a row and they pull against each other.
The resolution is the scoring order: a hurt carnivore disengages from every
other animal, and the wounded-animal rule still outranks it where the hunter is
concerned. The consequence is the best thing in this whole section — a half-dead
Allosaurus fixated on the player while a Tyrannosaurus closes on it from
behind, and the player has to decide whether to run or let it happen.

**Every kill leaves a carcass, cannibalism included.** Andrew's call again, and
it means a carnivore carcass is a feeding site like any other — the most
attractive one on the island, and the most dangerous place to stand.

##### The pecking order, and why its exceptions matter more than it does

Asked what a smaller carnivore does when it meets a bigger one, Andrew did not
give one answer:

> Random due to environment. If the smaller is trapped by environment it will
> fight until it escapes. If there were a number/pack of velociraptors hunting
> they may attack a larger carnivore. Whatever is bigger than a trex ..
> everything flees from it.

So: flight by default, two exceptions, one absolute override. What matters is
that **both exceptions are situations rather than temperaments**. The same
Allosaurus runs or fights depending on where it is standing and who is with it,
which is the difference between an animal and a difficulty setting.

- **Trapped** is read off the terrain, through the same candidate fan the
  steering already uses to pick a heading. A ridge, a lake shore or a lava
  field at an animal's back is what makes it turn and fight, and none of it is
  authored — it is the same heightfield that decides everything else in this
  game. Terrain has been the answer to every question here: what the player
  uses to survive a charge, what stops a chase, where the carcasses end up.
  Now it is also what corners an animal.
- **Numbers** is a rule waiting for its animals. Nothing on the roster mobs
  yet — the small fast ones are still to come — but DESIGN.md's Detroit roster
  already has *Coelophysis* attacking in numbers and *Oviraptor* mobbing, so
  the rule belongs with the others rather than being retrofitted beside them.
- **Apex is absolute**, and the reason is readability rather than realism. The
  player has to be able to trust that when the island empties ahead of
  something, it is the worst thing on it. An exception to that would make the
  single most useful piece of information in the game unreliable.

**Whether two equals fight is rolled per pair, once they have noticed each
other.** Andrew, 2026-12-04: same-species carnivores that **see or smell each
other within 50 m** fight **40% of the time** and otherwise go their separate
ways — **65% for Tyrannosaurus and larger**. One roll per pair, seeded from
both animals so both reach the same answer (otherwise one stands there being
bitten, which is an execution rather than a fight), and stable for the island:
a given pair are the sort that fight or the sort that do not. Noticing reuses
perception's sight cone, terrain line of sight and scent plume rather than
restating them.

This replaced a per-animal "quarrelsome" flag with an either-of-them rule,
which was meant as a 67% share and actually produced 1 − 0.33² ≈ 89%. The
share is the rule, so a test now measures it over many pairs.

**A fight may end early.** Within about fifteen metres two animals notice each
other whatever their senses say, so a fight is not forgotten mid-bite — but
one that peters out before either is at half health is fine. Andrew,
2026-12-04, watching two Tyrannosaurus trade bites to 54% and part: "they can
fight and quit, that's acceptable."

**Not built: the gunshot half.** "Probably coming together after hearing
gunshots" needs weapons, which do not exist yet. DESIGN.md already specifies
gunfire pulling predators thirty metres closer from three hundred metres away,
so when weapons land this gets it for free — and the fights will cluster where
the player has been shooting, which is the right place for them.

#### A mixed roster on one island, as built (2026-12-03)

Andrew, first: "Herbivores and carnivores must exist in the same session
island. Otherwise it doesn't seem realistic. One eats plant, one eats meat."
Then, immediately after: "once we add additional animals we can have different
species of carnivores and herbivores mixed just like a normal environment. you
might have stegasaours and triceratops plus a couple trexes and a few
allosauruses. Mix and match."

So the island carries a **roster** — a list of species with a count each — and
not a dangerous/benign pair. The default is Andrew's own example: **3
Allosaurus, 1 Tyrannosaurus, 9 Stegosaurus, 5 Triceratops**, which is 18
animals, 3 dangerous and 15 benign, inside the 2-5 and 10-20 settled above.
Every count is a slider and species can be added and removed from the panel.

The *mixing* is not negotiable even though the counts are, because every rule
in the two sections above — ambush, grazing, relative speed, carcasses —
presupposes both kinds being present. Until this landed, those rules were only
observable through a development switch that made a fraction of one species
behave as prey, which is not the same thing as testing them.

**The pair was a halfway house that read as a design statement it was not** —
that an island has one predator and one prey. Nothing in the behaviour,
predation or perception rules ever assumed that; they all read each animal's
own species. What the pair did assume is that two sliders are enough, which
stops being true at the third animal.

And the mix is what makes the roster's difficulty ordering mean something.
Four species in, it already does: a Triceratops outruns an Allosaurus and not
a Tyrannosaurus, so on an island with both, the same animal is safe from one
predator and not the other. Nobody scripted that — it is two charge speeds.

**The interesting part is what had to change, not that there are two animals.**
Every behaviour, perception and audio system read a single global
`CreatureParams`, so an island was *necessarily* all one animal: there was
nowhere for a herbivore to differ from a carnivore. A species is now a
**component on each animal**, so a system asks the animal in front of it rather
than asking a resource what all animals are. That is the move that makes a
third species data rather than code, which is what the Species section above
promised and this is the first point at which it is true.

It also gives the animals genuinely different senses, which matters more than
it sounds: the Allosaurus sees 120 m through a 140° arc, the Tyrannosaurus
165 m with twice the nose, and the Stegosaurus only 85 m but across 280° and
with better ears. Forward eyes and a long nose against near-panoramic vision —
predator and prey, as anatomy rather than as a flag. The apex predator is not
a *better shape* of animal than the entry-level one, it is the same shape
turned up; being harder to hide from is the whole of the difference.

**Four species in, one inconsistency is worth recording.** A Triceratops is
`Benign`, and the island roster above calls the ceratopsians "the dangerous
ones — they charge when wounded rather than fleeing." No third temperament is
needed for that: the wounded rule already makes a hurt animal come for you.

But the roster says it as a *ceratopsian* trait, and the built rule applied it
to **every** animal. **Settled by Andrew 2026-12-04:** by size — anything
larger than a polar bear fights back if it can see you, anything smaller runs.
See "A wounded animal is a dangerous animal". Every species on the island
today is well over the line, so all four fight back.

**The silhouette is the readability requirement, and one number produces it.**
DESIGN.md asks for a carnivore recognisable on sight at 150 m, and at that
range nothing is legible except the stance: two legs or four. So the forelimb
is a species dimension in its own right rather than a fraction of the hind leg.
A Stegosaurus's forelegs are most of its hind leg, reach the ground and carry
weight; an Allosaurus's are a third of it and held clear. The rest angle falls
out of the ratio, so nothing else in the renderer or the skeleton has to know
which kind of animal it is drawing.

That requirement now has a test, for a specific reason: it would fail silently.
Raise the Allosaurus's foreleg slider to its hind leg and the island becomes
twenty-five indistinguishable quadrupeds, with nothing anywhere to report that
the game's one piece of visual safety information had stopped being conveyed.

The test checks **every pair on the roster**, not just one, and the four things
it checks are the four that are legible at range, in the order they become
legible as you approach: stance, gross size, height, then **proportion**. The
last one is in the list because the first version left it out and immediately
failed on Stegosaurus against Triceratops — both quadrupeds, 8.9 m against
8.5 m, eye 2.2 m against 2.4 m. That is a correct complaint about a real pair,
and the answer is what tells those two apart in life: a tiny head on a long
deep tail against an enormous head on a short one, 6% of the animal against
22%. Expect this test to be the first thing a new species breaks, because the
natural way to add one is to copy the nearest animal and change its name.

#### Prey behaviour around predators

Also Andrew, 2026-12-03, and it is the rule that makes an island feel inhabited
rather than populated:

- **A herbivore scatters when a carnivore comes within 100 m.** Not when
  attacked — on proximity. A predator crossing the island therefore pushes a
  bow wave of fleeing animals ahead of it.
- **On an actual attack a herd scatters up to 500 m**, and then **regroups
  slowly once the danger has gone.**

The 500 m figure is larger than any of the player's own senses and that is the
point: an attack visibly empties a region of the map, and the regrouping is
what refills it. Two consequences worth having written down, because both are
free and neither is obvious:

1. **Scattering prey is a predator detector.** Animals breaking and running
   away from something the player cannot see tells them a carnivore is within
   100 m of *those animals*, which is information worth more than a HUD icon
   and cost nothing to author. The player learns to read the island.
2. **It gives the slow regroup a job.** Without it, a single attack would
   permanently strip the island — nothing respawns. With it, the map recovers
   on its own timescale, so an early disturbance is a temporary cost rather
   than a permanent one, in exactly the way the wounded-animal timer is.

**As built (2026-12-04).** An *attack* is a pounce on an unaware animal, a
kill, a bite between carnivores, or a bite on the hunter — not gunfire, which
keeps its own smaller rule. Every herbivore within **200 m** of one (my
number; Andrew gave how far they run, not how far they hear) runs to a
per-animal **250–500 m**, then **waits 45 s** where it stopped, then **walks
home at a walk, grazing on the way**. Any fresh fright while waiting or walking
back restarts the wait — that is "once the danger has gone" as a rule, and it
needs nothing about carcasses: a herd whose patch is beside a predator's kill
simply takes a long time to come home. A full scatter takes the best part of
ten minutes to undo.

Terrain decides how far an animal actually gets. One that stops gaining ground
looks further along walkable rays for a way out and takes it; if there is none
it stops where it is, as a cornered animal would. On the default seed four
Stegosaurus sit in a bowl and stop at ~80 m — local steering's known limit
(see "Why no navmesh yet"), accepted rather than solved.

#### Climbing a tree, and being shaken out of it

Andrew, 2026-12-03: "A hunter can climb a tree to escape, but large dinos can
shake the tree and make you fall out."

So a tree is the third escape, alongside terrain and water, and it is the one
that scales with the thing chasing you:

- **Climbing works against anything that cannot reach or shake you** — a
  Velociraptor, a Ceratosaurus, an Allosaurus.
- **A large predator shakes the trunk and you fall out.** A Tyrannosaur or a
  Spinosaurus turns a tree from a refuge into a trap, because you are now on
  the ground, at its feet, having spent the time it took to climb.

This is the best of the three escapes, for a reason none of the others manage:
**it makes the roster legible through the escape routes.** Water is a flat 1-in-5
gamble and lava is a flat wall, but a tree asks the player to know *what is
chasing them* — and they can tell, because a carnivore always shows its teeth
and the species differ in silhouette. The right answer to a raptor is the wrong
answer to a Tyrannosaur, which is exactly the kind of knowledge a hunting game
should reward.

It also gives the foliage a mechanical job. Twenty thousand trees are currently
scenery that blocks nothing — not even line of sight. Making some of them
climbable turns the forest from decoration into terrain, and the hunter's
choice of route starts to include which trees are near.

**The shake should telegraph** like a bite does: the tree moves before the
player falls, so a climb that was a mistake is a mistake they watch arriving
rather than one that simply happens. And it should be slower than a bite —
being shaken out is a losing position, not an instant death.

**As built (2026-12-04).** `E` climbs any tree within 2.5 m that is tall
enough, and `E` climbs down. The climb takes **3 s** and is the exposed part:
a bite reaches whoever it can reach on the way up. **Perched at 6 m, nothing
bites** — above an Allosaurus's reach by construction, and a test pins that.
Anything that came for the hunter **stands at the trunk**. Under **12 m** long
it cannot shake the tree: it waits **25 s**, gives up and **ignores the hunter
for 60 s**, long enough to wander off — without that, a tree would be a prison
the player could never leave. At 12 m and over (the Tyrannosaurus) it
**shakes**: the tree sways harder for **4 s**, the HUD says so, and the hunter
falls at its feet, **10 health down and stunned for 1.5 s**. All of those are
sliders. `--climb-test` runs both halves on one tree.

**Revised by Andrew 2026-12-07:** "if you are up a tree to escape a carnivore
hunting you .. they can see you. After two minutes they will start to wander
away. but if they see, smell or hear you before they are out of range .. they
are coming back." So the wait is **120 s**, and the walk away is no longer
deafness: for its 60 s, anything the animal **sees, smells or hears** of the
hunter brings it back to the trunk to wait again (after 3 s to turn its back,
or it would give up and return in the same frame). Walking off with its back
to the tree, sight rarely does it; **the wind and a noisy climb down are what
give the hunter away**. The tree the hunter is in never hides them.

**Climbing is heard (2026-12-07).** Up or down the trunk carries **20 m** in
still air — a fast walk through brush, bark and a thrashing crown — and the
wind covers it as it covers footsteps. Sitting on the perch is silent. A
slider; until then the climb was silent, because noise was measured from
ground speed and a climb has none.

#### Water as an escape route

Settled 2026-12-03, and the two bodies of water behave differently on purpose:

- **A lake does not save you. The carnivore follows you in.**
- **The ocean does, but it might kill you instead: a 1 in 5 chance of being
  taken by a period-correct marine predator.** The land animal will not
  follow — but the sea is not empty.

This is a better answer than "water stops pursuit", which would have made every
island's coastline a free safety line, and better than "nothing stops
pursuit", which would have left evasion with no terrain to use. Instead the
coast is a **gamble the player chooses knowingly**: an 80% escape from
something otherwise certain to catch you. A lake, meanwhile, is simply a bad
place to be cornered, which gives the volcano-free islands' landmark a
gameplay meaning it did not have.

It also sits correctly beside lava, which kills the player in ~1.5 s: lava is
the hard wall that is lethal to touch, the ocean is the soft wall that is
*probably* survivable, and a lake is not a wall at all.

**As built (2026-12-07).** A predator charging, stalking or investigating the
hunter — or approaching anything in a lake — **wades in after them and swims**
at 0.35 of its pace once out of its depth, holding at the waterline. Nothing
ever steps deeper into the sea: steering refuses that step outright rather
than merely scoring it badly, which is what it used to do, and an animal
already in the sea may always leave it. `--lake-test` runs both halves on seed
2's lake and its coast.

**When the roll happens, confirmed by Andrew 2026-12-03:** once per commitment
to deep water, **re-armed on reaching dry land**. Not repeatedly while
swimming, which would make the ocean lethal with certainty given enough time
and turn a 1-in-5 gamble into a countdown. So a swim out and back is one roll;
so is a long swim. The tunable is the probability, not the cadence.

**The target is not protected.** If something else kills your trophy, a **new
target of the same species is assigned** from whatever is still alive. If the
species has been wiped out, there is no trophy left to take and **the hunt
becomes a survival run**: get to extraction.

**The player is told, in these words** (Andrew, 2026-12-03):

- another of the species is alive — `Main Quarry died .. selecting new`
- it was the last one — `No trophies available .. survival mode now`

Which answers the open question of how a silent reassignment avoids reading as
a bug. It is a HUD line, and it is readability rather than decoration.

Neither message applies to an **"any animal"** hunt: there is no single quarry
to lose, so a predator taking something is a lost opportunity rather than a
changed objective, and the hunt only becomes a survival run if the island runs
out of animals entirely.

#### The animal radar: an assist, off by default

Andrew, 2026-12-03: "Can we have a radar on the HUD that shows all the animals
if the user is new and struggling. I mean sure a skilled user could turn that
on but the only one they are cheating is themselves. It would be a toggle
somewhere."

**Yes, and it is an accessibility toggle rather than a game system.** It shows
every animal on the island regardless of loadout, it is **off by default**, and
turning it on costs the player nothing.

This supersedes nothing — it sits *outside* the rules below rather than
replacing them, and the distinction is worth being precise about because the
two would otherwise read as contradictory:

| | The minimap | The radar assist |
| --- | --- | --- |
| What it is | **Gear.** A loadout choice | **A difficulty setting.** Outside the game's economy |
| Contacts | Only what your detection gear earns | Everything, free |
| Default | You bring it or you do not | Off |

So "contact fidelity depends on which detection gear you brought" still governs
the *game*; the radar is a player deciding to turn the game's information
economy off. Both exist, and the gear path stays meaningful for anyone who
leaves the assist alone.

**"The only one they are cheating is themselves" is the governing principle,**
and it settles the questions that usually get this wrong: no achievement
gating, no "assists were used" marker, no separate progression. **Trophies
count normally with the radar on.** A player who needs it to finish a hunt has
finished a hunt.

**It should show what the animals *know*, not only where they are.** This is
the one place I would push beyond the request, because it is nearly free and it
changes what the feature is for. A struggling player's real problem is not
"where are the animals" — it is *"why does everything run away before I get
near it"*. A radar that marks which animals currently smell, hear or see the
player, next to the wind direction, answers that directly: you watch a
contact turn hostile as you cross the wind, and the rule teaches itself.

That makes it a tutor rather than a crutch, and a tutor is a thing players
switch off. The data already exists — `perception::Senses` holds exactly this
per animal — and the dev panel's wind map already draws it, so the
player-facing version is a reskin of a widget that works.

What it shows, then: every animal, dangerous ones marked, each coloured by what
it currently knows about the player, with the wind's flow across it.

**The architectural decision this forces, settled 2026-12-03** (Andrew left
the HUD calls to me): the radar is the project's first player-facing
*graphical* UI, and **shipped UI is Bevy UI. egui stays strictly a development
dependency.**

The reasons, in order of how much they matter:

1. **egui looks like a tool, because it is one.** It is excellent for the dev
   panel precisely because it is dense, uniform and instant to build, and
   every one of those properties is wrong for a game's own furniture.
   Restyling it into something that does not look like a debug overlay is more
   work than drawing the thing.
2. **The radar is a small image and a dozen markers.** Bevy UI does that
   natively — a generated texture for the terrain, nodes for the contacts —
   and the texture generation already exists in the dev panel's wind map.
3. **It keeps a shipping boundary that is currently free.** egui and
   `bevy-inspector-egui` are dev dependencies today. The moment the game's own
   HUD needs them they are shipping dependencies, with their fonts, their
   input handling and their styling in the release build forever.

That settles it for the minimap too, since they are the same widget.

Lands with the **corner minimap in M3**. It is not on M2's path, and it is
worth more once the animals actually react to being detected — a radar of
animals that do nothing teaches nothing.

#### The minimap and the radar, as built (2026-12-04)

Andrew's calls the same day, asked before building: **show all animals for
now**; the map **turns with the player**; **~600 m** local view with **`M`**
for the whole island; the radar on **`F2` plus a panel control, saved, off by
default**. Later, unprompted: **the obelisk must always be on the map.**

- **Always shown:** the hunter (centre, pointing up), the obelisk, bodies, and
  every living animal — dangerous ones red and larger. **This is an interim
  departure from the table above**, at Andrew's instruction: until the M5
  armoury exists there is no detection gear to earn contacts with, so the
  minimap shows everything. When the gear lands, this is the line that changes.
- **The radar adds what the animals know**, as designed above: a ring per
  animal (white sees, orange smells, yellow hears), the scent trail downwind
  out to the current scent range, and the noise ring for the current gait.
  The rings go off once the hunt is over.
- **The obelisk is a beacon, not a contact.** Square where every animal is
  round, given its own marker slot so a crowded island can never push it off,
  and in the local view held to the map's rim in its true direction when out
  of range. It is the one place the hunter must always be able to find.
- **Up is the way the camera faces**, through the project compass. A map that
  turns the wrong way is right facing north or south and mirrored everywhere
  else, so it is checked by screenshot facing the volcano and by a test.
- **The radar setting lives in `userdata/assists.ron`, apart from
  `settings.ron`**: an assist is a player's choice, not a quality preset, and
  the preset machinery must never overwrite it.
- **Not yet:** the dev-panel control (the key works), a HUD hint for `M` and
  `F2`, and the obelisk-on-the-rim case has not been seen on screen.

#### What the HUD shows on an "any animal" hunt

Andrew asked the question and left it to me, 2026-12-03. **The roster, not the
positions** — by default, with the radar assist above as the player's own
override: which species the island holds and how many of each are still alive,
with the dangerous ones marked, updating as animals are taken or killed. Plus
the count captured this session, since taking several is the point.

Three reasons that is the right line to draw:

- **Positions would gut the game — as a default.** Finding an animal by
  reading wind, ground and cover *is* the game; a list of where things are
  replaces all of it with navigation. So nothing on the HUD says where an
  animal is **unless the player has asked it to**, which is exactly what the
  radar assist is and why it being opt-in and off by default is the whole of
  the design.
- **The roster is information a hunter would plausibly have** — a survey of
  what was dropped where — and without it "any animal" is a wander rather than
  a choice. Knowing the island holds a Tyrannosaur *and* three Velociraptors
  is what shapes a route; "most dangerous animal only" throws away the half
  that does the shaping.
- **Marking the dangerous ones is decision-grade, not decoration.** The trophy
  hunter carries no lethal weapon, so "what here can kill me" has to be
  answerable before contact, not during it. It is the same requirement that
  makes a carnivore show its teeth, one scale up.

The counts falling as the session goes is worth having for free: it is the
feedback that makes "nothing respawns" legible, it shows a predator eating the
player's prospects, and it is how the player sees a survival run coming before
it arrives.

#### And on a named-species hunt

Andrew left this to me as well, 2026-12-03. **The quarry, and what can kill
you. Not the rest of the roster.**

The rule that decides it: *the HUD carries what the player has a decision to
make about, and nothing else.* On an "any animal" hunt choosing the quarry is
the task, so the whole roster is decision-grade. On a named hunt that choice
is already made, so the list of harmless species present is no longer
information — it is a distraction with a number next to it.

What survives the test:

- **The quarry**, named, with how many of that species are still alive. That
  last figure is load-bearing: it is what makes the reassignment messages
  intelligible, and it is the player watching their margin shrink as a
  predator works through the island.
- **The dangerous species present**, because the trophy hunter carries no
  lethal weapon and "what here can kill me" is decision-grade in every mode.
- **Nothing else.** Not positions, and not the benign roster.

It also gives the two hunt types different HUDs, which is worth having rather
than a cost: the named hunt reads as narrow and committed, the open hunt as a
survey. The mode's character shows up in the furniture.

**As built (2026-12-07)**, `session::island_lines`, one rule per hunt:

| Hunt | The HUD shows |
|---|---|
| Any animal | `DANGER` species with counts, then `harmless` species with counts |
| Named trophy | `quarry: X — n on the island`, then `DANGER` species with counts |
| Hunt and survive | `DANGER` species with counts — also what stands between you and the end |

A species with none left drops off the list. Counts, never positions.

The radar assist overrides this exactly as it overrides the open hunt — a
player who turns it on gets positions in both.

This is the best thing in the whole design, because it is a *failure state
that is not the player's fault and is still interesting*. A hunt can be taken
away by the world while the player is doing everything right — and the
response is not a loss screen but a change of objective mid-session. It also
makes the predators matter when the player is not hunting them: a Tyrannosaur
crossing the island is a threat to the hunt as well as to the hunter, so
racing it to the target is a real pressure.

It costs almost nothing to implement, too. Creature-on-creature perception is
the same perception system with a different observer, and "pick a new target
from the survivors" is a few lines. The emergence comes from the systems
already being built, which is the whole argument for building them properly.

**After a capture the player may walk out**, and does so at their own peril —
nothing is protecting them on the way back and the trophy is already won. The
earlier question of why anyone would bother is answered: they would not have
to, and choosing to is the risk.

---

## Systems architecture

Shared systems, mode-specific rules. Nothing is built twice.

- **Perception** — a single sense-resolution system (sight cones with
  occlusion, scent advected by wind, sound attenuated by surface and
  distance) consumed by both modes' AI.
- **AI** — utility-scored behaviour selection over perception state;
  temperament data decides whether a given stimulus produces flight,
  threat display, or pursuit.
- **Navigation** — creatures walk the heightfield directly on the islands: it
  already answers "how high is the ground here" and "how steep is it", which
  is all an animal on open terrain needs. Candidate headings are sampled and
  scored, the same pattern used to site volcanoes and lakes, so cliffs, water
  and lava are avoided without a precomputed map of walkable space. A
  **navmesh** — that precomputed map — is deferred until there is geometry the
  heightfield cannot describe: compound walls and doorways, and Detroit's
  streets and interiors. See "Why no navmesh yet" below.
- **Terrain** — procedural chunked heightmaps with splat-mapped PBR
  materials, LOD rings, and GPU-instanced foliage.
- **Weapons** — projectile ballistics with drop and travel time, hit regions,
  and wound modelling (a badly placed shot produces a wounded animal that
  runs and must be tracked, not an instant kill).
- **Audio** — separate SFX and music buses, each independently mutable and
  volume-adjustable, as required.

### Why no navmesh yet

A navmesh is a precomputed map of the walkable floor — the ground chopped into
polygons an animal is allowed to stand on, with the connections between them,
so pathfinding can plan a route through doorways and around obstacles without
testing the world geometry every step. It is the standard answer for levels
built out of walls and props, and it is genuinely needed for Detroit and for
the island compounds.

It is not needed for an open island, and adopting it now would cost real work
for no gameplay. The islands are a single heightfield with no overhangs, no
bridges and no interiors: every point has exactly one ground height, which the
heightfield already returns, along with the slope and the surface type. An
animal deciding where to step needs those three facts and nothing else. Local
steering — sample a handful of candidate headings, score them on slope, water,
lava and how directly they serve the current goal, take the best — gets a
creature across that terrain, and it is the same scored-candidate pattern
already proven in volcano and lake siting.

What that trades away is long-range planning: local steering can walk an
animal into a dead-end bay or a box canyon and leave it oscillating. On this
terrain, with 3 km of open ground and no concave structures sharper than a
crescent bay, the risk is low and the fallback is cheap. If it bites, a coarse
grid over the heightfield for long-range planning is a smaller, better-targeted
fix than a navmesh, and the fast way to find out is to put one animal on an
island and watch where it gets stuck.

The decision to revisit is therefore scheduled, not open-ended: compounds and
Detroit need a navmesh, and the creature code should keep pathfinding behind a
small interface so it can be swapped without touching behaviour.

**The compound turned out not to need one (2026-12-14).** A compound is a
single room with a single doorway, so its route graph is two waypoints per
gate: outside the gate, then inside it. `Compounds::steer_goal` replaces the
goal with the next waypoint, and local steering does the rest, with a wall
penalty so animals do not grind along the palisade. Detroit, with many
rooms and many doors, is still the case that needs a navmesh, and
`steer_goal` is the interface it will replace.

## Art & licensing

No original Carnivores assets. Nothing is extracted, converted, or shipped
from the retail games.

- **World** — terrain, water, sky, weather and foliage are generated in code
  and shaders. Entirely original.
- **Creatures** — built in code first, from the same `MeshBuilder` that
  produces the palms, ferns and conifers, and animated by moving jointed parts
  rather than by a skinned rig. CC0 model libraries remain the upgrade path and
  the licence policy is unchanged; what changed is the *order*. See "Creatures
  are procedural first" below.
- **Surfaces** — CC0 PBR texture sets.
- **Audio** — CC0 sound libraries plus procedural synthesis.

Every third-party asset is recorded in `assets/CREDITS.md` with its source
and licence, so the repository stays publishable.

### Creatures are procedural first

The milestone is one species behaving correctly end to end — perceiving,
deciding, moving, fleeing or stalking. Sourcing a CC0 model, verifying its
licence, picking a format, rigging it, authoring a clip set and writing the
first asset-loading code in the project is a substantial amount of work that
answers none of those questions, and it would sit on the critical path in
front of all of them.

So the first creatures are built the way the plants are: `MeshBuilder` already
assembles trunks, fronds and blades, and a theropod is a body, neck, head,
tail and four limbs — boxes and tapered segments, parented as a hierarchy and
animated by rotating the joints from code. No asset pipeline, no rigging, no
licence audit, no loader, and a walk cycle is a few sine waves. The originals
ran ~200-triangle creatures, so this is not even obviously a downgrade against
the source material.

It also sidesteps the thing that would otherwise go wrong: gameplay code
written around whatever a particular downloaded model happens to provide. A
creature here is a set of parts and dimensions the game owns, which is what
the species data file describes anyway, so a CC0 model later becomes a
different mesh behind the same joints rather than a rewrite. That is already
the stated plan — "individual creatures can be upgraded later without touching
any gameplay system" — and procedural meshes are simply the cheapest way to
hold that line while the behaviour is being built.

Visual quality is explicitly not a release gate (see above), which is what
makes this affordable. The bar is a recognisable silhouette that reads at
distance and animates convincingly enough to judge stalking and fleeing by.

### Why this will still look far better than the originals

The originals ran ~200-triangle creatures with 64×64 textures on a software
rasteriser. The visual leap here comes from real-time shadows, physically
based materials, volumetric fog and atmospheric scattering, dense instanced
vegetation, and coherent art direction — all of which is code and shader
work, and none of which depends on hand-sculpted hero assets.

## Performance

Target: **1080p / 30 fps on Intel UHD integrated graphics** as the
guaranteed floor.

30, not 60. These are games from 1998–2002 and 30 fps is what they ran at, so
holding 60 on the weakest supported hardware was a self-imposed constraint
with nothing behind it. It is not a licence to be slow — the game holds 60 on
the iGPU today at the low preset, and should keep doing so — but it decides
what counts as *failing*, and that matters now rather than later: animated
creatures are the next large cost and the 60 fps bar left nothing to pay for
them with. At the 30 fps bar the same machine has at least 43% of its frame
budget spare in play, measured, and that spare budget is what M2 spends.

### 30 fps is a target average, not a per-frame floor

Settled 2026-12-03. Andrew: *"30 fps is not a floor — if it could maintain that
average it would be great. If there are certain times where it drops to
averages of say 28, 27, 24.5 but then jumps back up to 30, 40, 60 that would be
acceptable for this remake. We are not making a movie quality game."*

So the benchmark judges **sustained** frame rate, in two parts:

- the phase has to average **30 fps**;
- and **no one-second window of it may fall below 24 fps**.

A sliding one-second window is the measure because it is the only one that
separates the two things apart: a single 100 ms frame — a shader compile, an
allocation spike — barely moves a one-second average, while a stretch that
settles at 20 fps moves it a lot. A hitch is acceptable; a stall is not.

The share of individually late frames is still reported and is **no longer
judged**. It used to fail a run at 11% late while that run averaged 35.7 fps,
which is not the failure this project needs protecting from. Both earlier
rules survive inside the new one: the 29.5 fps slideshow that passed a
late-frame test still fails the average, and a stutter bad enough to matter
still fails the one-second window.

### The measurement trap on this machine

The development machine has both an Intel UHD iGPU and an NVIDIA RTX A2000
Laptop GPU, with DisplayLink USB displays attached. DisplayLink outputs
cannot be driven by the discrete GPU directly, so frame rates measured on
those screens are not representative. The engine therefore requests a
discrete adapter explicitly and reports the adapter actually selected
on-screen, so performance work is never done against a phantom.

That is not sufficient, and 2026-12-03 proved it. The same binary on the same
reported adapter measured 35.7 fps with 11.1% late frames in one run and a
clean 60.0 fps with 0.0% late an hour later, with a DisplayLink display
attached at exactly the benchmark's 1920×1080 in between. The adapter line was
identical and correct both times.

**So the benchmark now reports the monitor as well**, for the same reason it
reports the adapter, and the expected value is recorded: the window belongs on
`\\.\DISPLAY1` at 2560×1600, the internal panel driven by the Intel UHD.
Anything else on that line means the numbers under it describe a DisplayLink
output rather than the machine the floor spec is written for.

Quality tiers are auto-detected from the adapter, overridable in settings,
and persisted to `userdata/settings.ron`. They change **rendering cost only**
— shadows, LOD distances, draw distances, fog — and never terrain shape,
foliage density, lava lethality or how the game plays, so a weaker machine
gets the same game rather than an easier one.

### What the floor spec actually costs

Measured at a true 1920×1080 on the 3 km island, by `--benchmark`, against
the 30 fps floor:

| Adapter | Preset | Result |
| --- | --- | --- |
| RTX A2000 | high (auto) | holds 60, 0.0% missed |
| Intel UHD | high | 29.5–38 fps — **fails**, below the floor at the crater rim |
| Intel UHD | medium | 38–53 fps, shadows on, ≥23% budget spare |
| Intel UHD | low (auto) | holds 60, ≥43% budget spare |

**Shadow maps are the entire cliff on integrated graphics.** The medium
preset's values hold 60 on the Intel UHD with shadows off and collapse to
38–53 fps with them on. Shortening the shadow distance from 350 m to 120 m
changed nothing; dropping from four cascades to one reached only 45–56 fps;
and removing all 13,000 fern shadow casters changed nothing measurable. So
the cost is fragment-side shadow sampling, not the casters or the range, and
no amount of tuning substitutes for turning shadows off at the bottom tier.

The 30 fps floor means **medium now passes on integrated graphics**, so an
iGPU could have shadows. Auto-detection still picks low for it on purpose:
nothing is alive in the world yet, and the difference between the two presets
is roughly the budget M2's creatures need. Revisit once their real cost is
known — the choice is one line in `Quality::for_adapter`, and `--quality
medium` tries it immediately.

Stutter is acceptable — this is a remake of an early-2000s game. The
benchmark's verdict therefore tolerates 5% missed frames and judges only
phases the player can actually reach on foot; an occasional hitch does not
fail a run, and a sustained average below the floor does.

### Detail belongs in the foreground

Nearby ground gets depth and detail; distance gets cheaper. Terrain LOD,
undergrowth draw distance, fog and a near-field grass layer all follow from
that one rule.

Grass is the exception to how every other scatter works. Scattering it
across the whole island at a density that reads as ground cover came to
366,000 entities, of which roughly 2,000 were ever within the draw distance;
the rest sat in the world being told every frame that they were too far away
to draw. It is now a patch of ~2,000 tufts that follows the camera, spawning
and despawning by lattice cell. Placement is still hashed from the cell
coordinate, so a tuft is in the same place every time the player returns and
the result is indistinguishable from having scattered the island.

---

## Roadmap

- **M0 — Boot.** ✅ Window, renderer, 3D pipeline, adapter readout, FPS overlay.
- **M1 — Island.** ✅ Procedural terrain with LOD, sea, sky and fog,
  first-person movement colliding against the heightfield, procedural palms /
  araucaria / fern undergrowth / boulders, and a volcano or a lake. Clears the
floor spec with budget to spare.
  Still outstanding before M1 is visually finished: splat-mapped PBR terrain
  textures in place of vertex colour, and atmospheric scattering in place of
  the flat sky and linear fog. **The hairline cracks between terrain LOD
  levels are closed** (2026-12-11): every chunk hangs a skirt round its edge,
  sized per chunk to the widest crack any two of its LODs can open there
  (centimetres on a beach, metres on a cliff), lit and coloured as the
  ground above it. A test reads the built meshes along a row and a column
  of the real island at every pair of LODs.

  **All three are done, 2026-12-11**, with Andrew's two choices:
  - **Ground textures are procedural**, generated at startup like the skins
    and the audio — nothing downloaded or credited. A detail layer per
    surface (sand ripples, grass blades, leaf litter, cracked rock, snow,
    pitted basalt, mud and pebbles, lava crust), splat-mapped by the
    heightfield's own classification baked into one texel per grid point,
    so a texture can never disagree with the footsteps or the foliage. Each
    layer averages to 1 and multiplies the vertex colour, so the island's
    colour from a distance is unchanged; detail fades out by 260 m.
  - **The sky is a gradient dome with fog matched to it**, not Bevy's
    physical atmosphere: the fog colour at the horizon deepening to a zenith
    blue overhead, and the same glow towards the sun in both the sky and the
    fog, computed by the fog shader's own formula. The fogged sea at the
    edge of the world now meets the sky with no line. Nearly free on an
    integrated GPU.
- **M2 — Life.** ✅ One species end to end, all of it landed 2026-12-02 and
  2026-12-03: a procedural Allosaurus ✅, wind ✅, perception ✅, utility-scored
  behaviour ✅, local steering over the heightfield ✅ and audio ✅. Each has a
  section above describing what it actually became: "The wind field, as
  built", "Behaviour, as built", "Audio, as built".

  Two rules are specified, tested where they can be, and **deliberately not
  built**, because both need an attack to exist and attacks are M3: the 500 m
  scatter on an attack with its slow regroup, and a wounded animal fighting
  only while it can see or smell the hunter. The perception half of the latter
  is built and tested.

  The Allosaurus landed
  2026-12-02 — body parts from the same `MeshBuilder` the plants use, a
  skeleton described as data and posed by rotating joints from a
  distance-driven gait phase. It also answered the cost question: **25
  creatures cost nothing measurable** — 50.0–56.2 fps on the Intel UHD at the
  low preset, 0.0% missed frames, ≥40% of the frame budget still spare. The
  budget for perception, behaviour and audio is therefore intact, and the
  bottleneck on integrated graphics remains shadow-map sampling rather than
  anything to do with creatures.
- **M3 — The hunt.** Weapons, ballistics, wounding, tracking, the corner
  minimap and the optional animal radar, the tranquiliser, extraction.
- **M4 — Vertical slice.** A compound with the raptor-incursion mechanic,
  3–4 species, two weapons, and both island hunt types in "A hunt, start to
  finish" — trophy, and hunt-and-survive.
- **M5 — Hub.** Lodge, mission and loadout selection, trophy progression,
  save profiles, settings including the audio toggles.

  **Andrew's calls for the hub, 2026-12-14.** The hub comes before landing.
  It is not the island compound, which stays as M4 specified it:
  - **The armoury.** Choose the double rifle, the semi-auto or the bow. The
    choice is made **only before the hunt**, and the rule "pick one and keep
    it" stands: there is no switching in the field and no bench in the compound.
  - **The bow is silent and lethal, for survival hunts only.** Its range is
    50 m, arrows are unlimited, and it reloads in 0.3 s. Trophy hunts keep the
    tranquiliser, so "trophy hunters carry no lethal weapon" is unchanged.
    Arrows fly visibly and drop, so aiming at 50 m means holding over. Each
    arrow hits weakly (several hits to drop an animal), which keeps the bow
    from beating the semi-auto outright. Its silence is the trade against the
    rifles' 300 m report.
  - **The trophy room.** Trophies are saved to `userdata` and kept between
    sessions. Each capture gets one mount: a model of the animal, labelled with
    its species, date and island. As before, only a named quarry's capture
    counts.
  - **Choose the quarry.** Picking a species starts a named trophy hunt for it
    and replaces the random pick. Only species that can live on the chosen
    island are offered, and at least one is guaranteed to spawn.

  **Andrew's calls for trophy progression, 2026-12-14** (finishing M5). The
  lifetime count of named-quarry trophies, and nothing else, opens:
  - **New survival weapons.** The semi-auto, the double rifle and the bow
    are open to a new profile. Trophies unlock, at these default counts (all
    sliders):

    | Weapon | Unlocks at | Notes |
    | --- | --- | --- |
    | Lever-action rifle | 2 trophies | 4 rounds, heavy (2× a round), quick to cycle |
    | Heavy semi-auto | 4 | 5 rounds, 2× a round, louder |
    | .600 Nitro double | 4 | 2 barrels, 6× a round, slow reload, an enormous report |
    | Crossbow | 4 | silent like the bow, 1.2× a round, 80 m, 2 s reload |
    | Shotgun | 6 (Andrew chose the gun; the count was mine, and he confirmed it on 2026-12-17) | short range, a spread of pellets |
  - **Tranquiliser upgrades**, because trophy hunts are the only way to earn
    unlocks and the dart is their only weapon: a longer-range dart rifle,
    then faster-acting darts.
  - **Skills: a few permanent perks by count.** Quieter footsteps, a slower
    scent spread, a steadier aim, faster reloads.
  - **Several named profiles.** Each hunter has their own trophies, unlocks
    and remembered hub choices, and is chosen in the hub.
  - **Gear waits for its own milestone:** binoculars, scent masking, a motion
    tracker, and minimap contacts that depend on gear.

  **Andrew's calls, 2026-12-15, all built (`src/gear.rs`, `weapons.rs`,
  `progression.rs`):**
  - **Gear, carried on every hunt** (trophy and survival; nothing to choose
    in the hub, which lists it):
    - **Binoculars on `B`, with a built-in rangefinder.** 8×, two round lenses,
      a box in the middle reading the range to whatever is under it (an
      animal, a trunk, a boulder, a wall, the ground, the water) to 1000 m,
      ten readings a second, with the bearing. The gun is lowered and will
      not fire while they are up. The walk is the sighted walk. Anything that
      drops the sights drops them, and the right mouse button swaps them for
      the sights.
    - **Scent mask on `G`: 20 sprays a hunt** (Andrew's number). One spray is
      **scent at a quarter of its reach for 30 s** (his pick of three).
      Sprays add up. They are applied in `perception::hunter_scent_range`
      beside the perk. The count lives on the `Session`, so a new hunt
      refills it. A hiss plays for the hunter only. **Swimming washes it
      off** (Andrew, later the same day), and it cannot be sprayed while
      swimming. The sprays already spent stay spent.
    - The 8× zoom and a rangefinder that reads continuously are confirmed
      (Andrew, the same day).
    - The motion tracker and gear-earned minimap contacts are still to come.
  - **Hits: "the main body from rump to base of skull" is the hit.** The hit
    shapes are now the drawn skeleton (`creatures::drawn_segments`), as
    flat-ended cylinders. The old capsules sat half a body behind the drawn
    animal, which answers the 2026-12-14 open question about a bolt at the
    tail base. Torso and neck are the body. A lethal round in the head still
    kills outright. A **dart counts in the body or the head** (Andrew's
    choice).
  - **"Tails and feet are minor wound of like 5-10 percent but max out at 30
    percent damage."** A tail or leg hit, from any weapon, takes a rolled
    5–10% of the animal's life. Once minor wounds have taken 30% in all,
    another takes nothing (`Health::minor`). A dart there does not count
    towards a capture, and never takes the last of an animal's life. This
    replaces `limb_share` (half a round).
  - **The tranquiliser looks like the double rifle**: the same model, with
    the same sights.
  - **"Upgrades appear next hunt"**: dart upgrades and perks alike (Andrew).
    A capture that crosses a threshold is announced at once ("from your next
    hunt"). The hunt carries on with the count it landed with
    (`Session::carried`, `progression::Unlocked`). The hub shows the count as
    it stands.

  **Andrew's calls, later on 2026-12-15, all built:**
  - **A thermal scope, a perk at 10 trophies** (`src/thermal.rs`). **`T`
    toggles a heat view anytime** (his choice over "only through the
    sights"). The view is "white hot": the island camera's colour grading
    takes the colour out and the light down 2.5 stops, and every animal's
    hide, standing or down, is lit from within to come out white. Ground and
    trees still hide an animal, and horn, ivory and antler stay dark. Like
    every perk it is the hunt's carried count, so one earned mid-hunt arrives
    next hunt.
  - **The MP5** at 6 trophies: see "Weapons, as built".
  - **The minimap stays as it is: it is the motion tracker.** It shows every
    animal, and no gear-earned contacts are coming. This supersedes "the line
    that changes" under the minimap and the gear plan for a motion tracker.
    The radar stays the assist it is.
  - **Glacier climate has no effect on play.** No cold and no whiteout rule;
    this drops those from M7.

  **M6 objectives, as Andrew defined them on 2026-12-15:**
  - **Cull: "remove a species from the island".** A fourth hunt in the hub
    (`HuntType::Cull`, `--hunt cull`). Pick the species, or let it be
    random; the island is guaranteed to hold it. Carry a survival weapon
    **or** the tranquiliser, chosen in the hub (his choice). When the last of
    the species is gone — by bullet, by dart, or in a predator's jaws — the
    cull is complete, and **pays one trophy**, a mount of the species. The
    HUD shows "cull: X — n left", and F offers to finish. Other species
    darted on a cull go on the cull list, as on a named hunt.
  - **Photograph: taken on every capture and kill** (`src/photos.rs`).
    Andrew: "photograph is captured upon the trophy capture or kill", and
    "photo is screen shot of the kill/capture site". When the hunter takes an
    animal, a camera is set side-on to where it fell, at a hunter's eye
    height, and a picture of the site is drawn into an image of its own, so
    it has no HUD in it. It is saved to `userdata/photos/<hunter>/`. The
    hunt's summary shows the latest four. Each trophy keeps the photograph of
    its taking (a cull's is the last of the species), which the trophy room
    shows beside the mount. A small camera draws for the first seconds of a
    run, so the first photograph is not taken before its pipelines are built:
    the first try photographed an empty sky.
  - **Recovery**: specimen extraction, defined by Andrew and built on
    2026-12-16. See "Andrew's calls, 2026-12-16" below.

  **Andrew's calls, 2026-12-16:**
  - **Recovery is specimen extraction** (his pick of four offered). Dart a
    named animal, and the ship comes to the body rather than to the obelisk:
    the hunter holds the capture site until it lifts the animal out. A
    capture becomes a stand against whatever smells it. His calls on it, the
    same day:
    - **The tranquiliser only.** A recovery is a capture, so the trophy
      hunter's rule holds: no lethal weapon. The site is held with darts,
      or by drawing a predator off.
    - **The ship comes 30 s after the capture.**
    - **A predator that reaches the specimen ruins it after 10 s of
      feeding**, so there is a window to dart it or draw it off first.
    - **"A ruined recovery will just go to the trophy room with a bite out
      of it"** (later the same day). So a ruined specimen is not lost: the
      ship still lifts it, it still pays, and its mount shows the bite.
      Holding the site wins a clean trophy.
    - **The ship lifts the specimen whether or not the hunter is there.**
      Staying is the hunter's choice, and the hunter's risk.
  - **Recovery, as built** (`src/recovery.rs`). `HuntType::Recovery`, the
    hub's fifth hunt (`--hunt recovery`, Tab and the dev panel too):
    - **The quarry is named or random**, as on a named hunt, and guaranteed
      on the island. Other species darted on the way are culls.
    - **A darted quarry becomes a specimen.** A ship spawns 400 m over it
      and comes down over the wait (the obelisk's curve), then beams the
      animal up over 3 s. Each specimen has its own ship, so several can
      wait at once. A lifted specimen pays a trophy and keeps the
      photograph taken where it was darted.
    - **A specimen smells.** Any other capture draws nothing, but a
      specimen is put on the wind like a kill the hunter left. The first
      predator downwind of it within its scent range claims it and comes
      to feed (`smell_carcasses`). As with any carcass, one predator claims
      it and no second comes.
    - **The bite:** after 10 s of feeding in all, a wet red wound with a
      dark hollow appears on each flank, on the island and on the mount
      (`mount::bite`). `Trophy::bitten` records it, and the trophy card
      says so.
    - **The HUD** shows the specimen's range and bearing, the ship's
      countdown, and when something is feeding on it, how long until the
      bite.
    - **Tunables:** `SessionParams::specimen_seconds` (30) and
      `specimen_ruined_after` (10), as sliders in the panel's hunt section.
    - **`--recovery-test`**: one specimen lifted and paid, then one an
      Allosaurus smells, feeds on and bites, which is lifted and paid with
      the bite. Photographs `recovery-lift.png` and `recovery-bitten.png`.
  - **A cull completes however the last one goes.** A predator taking the
    last of the species still completes the cull and pays its trophy, as
    built: the objective is the species gone from the island.
  - **The MP5's numbers stay as built** (0.4 of a round each, 150 m, heard
    at 240 m).
  - **Gunfire is heard at the speed of sound.** An animal answers a shot
    when the report reaches it (distance ÷ 343 m/s), not the moment it is
    fired. Found while fixing `--shoot-test`: every animal in 300 m turned
    the frame the trigger was pulled, so at 100 m an animal could swing its
    head about 0.9 m clear of a well-aimed round still in the air. The round
    always lands first, as it does in life. **Built:** `hear_gunfire` sends
    each shot's report out across the island and each animal takes its step
    as the report passes it: 0.3 s to 100 m, 0.9 s to the rule's 300 m, 2.2 s
    to the .600 Nitro's 750 m. The speed is `AudioParams::speed_of_sound`,
    the same number the hit's thump waits for. The rule is otherwise
    unchanged: one step per pull, for everything in earshot.

  **Andrew's calls, 2026-12-17:**
  - **Ambient life comes next**, ahead of M7 and M8. That means the source
    roster's animals not built yet: flying reptiles (Pteranodon,
    Dimorphodon) over the dinosaur islands, birds over the glacier, and
    Chasmosaurus.
  - **The second dinosaur island (M7) uses the same dinosaurs with a new
    landscape.** Both Mesozoic islands roll from one pool of species. Only
    the terrain, flora and look differ. There is no Jurassic/Cretaceous
    split.
  - **A specimen keeps the carcass rule.** One predator claims it and no
    second one comes, even if the first is darted.
  - **A bitten specimen still pays, as built.** The only stake in holding
    the site is a clean mount, and that is the weight he wants.
  - **On ambient life, once it was built**, he answered the four questions
    left open:
    - **Kill circling stays as written.** Only the glacier's ravens come to
      kills, and the island's pterosaurs do not. No extra effort goes into
      it.
    - **A flushed flock alarming the animals under it was not written, so
      it is not to be written.**
    - **Rounds passing through flyers is acceptable**, as written.
    - **Moschops and Dimetrodon left out is fine.**
  - **No slipping on surfaces.** There is no ice footing and no frozen-lake
    surface: no environment change alters how the hunter or an animal keeps
    its feet. Surfaces still change how far footsteps carry, as built.
  - **The questions left open since 12-11 and 12-14, answered:**
    - **Kept as built.** He confirmed these as they are, so they are not to
      be reopened:
      - aim sway, and its size;
      - running drops the sights;
      - a reload lowers them;
      - the 2 m/s sighted walk and the 1.3× open sights;
      - the shotgun at 6 trophies;
      - "slower scent spread" shortening only the distance, not the plume;
      - switching hunters saving their half-made choices;
      - the glacier's wind, unchanged;
      - the starting island being generated twice.
    - **Mouse look while walking** "looked good when tested last". This is
      closed.
    - **Delete removes the hunter's file** ("delete the file as well"). This
      was built the same day (see "Named profiles").
    - **The lodge's music** should be reminiscent of Rammstein, "songs like
      Deutschland, Ich tu dir weh, Links 2 3 4". On sampling the records he
      owns, his call was: "we will skip the sampling .. let's just use
      original score you create". So it is an original score in that style,
      synthesised in code like every other sound, with nothing of theirs in
      it. See "Lodge music, as built".
    - **The last three, answered the same evening:**
      - **The terrain panel's reset** stays as it is, whether or not it
        resets compound siting.
      - **The decoy caller and the flare are de-scoped.**
      - **A wounded animal moves at half speed**, and one strong enough may
        still outrun a carnivore. Built; see "Two derivations" under
        predation.
  - **M7 shaped, the same evening.**
    - **The second dinosaur island is arid badlands:** red-rock canyons and
      mesas, dry river beds, sparse scrub and cycads, hard bright light.
    - **Oases:** "add patches of flora/fauna around an oasis maybe one or
      two per map. about 50-100 hectares in size each".
    - **It is picked in the hub**, a third choice on the island row.
    - **The glacier is done as built.** No Ice Age rules are left to build.

  **Weapons and dart upgrades, built 2026-12-14 (branch `guns`):
  `src/progression.rs`, `src/gun_shots.rs`.** The numbers are in "Weapons,
  as built". How it was built:
  - **The count is `Profile::trophies.len()`**, read every frame into the
    `Unlocked { trophies }` resource. Nothing else reads the profile for
    progression.
  - **The rules are four functions:** `unlocks_at`, `rifle_unlocked`, the
    dart upgrades (`DartUpgrade`), and `newly_unlocked(before, after)`.
  - **The dart upgrades change the tranquiliser in place.** At 5 trophies
    the longer-range dart rifle fires a 170 m/s dart to 170 m from a 40 m
    sight (against 120 m/s, 120 m and 30 m). At 8 the faster-acting darts
    take effect in 2 s (against 4). Every system that builds the hunt's gun
    calls `Unlocked::gun`, and the onset is read through
    `Unlocked::dart_onset`. There is still one gun on a trophy hunt, so a
    trophy hunter never carries anything lethal; a test checks every count
    against every choice.
  - **The hub shows locked weapons but will not let them be chosen.** Each
    is an outlined, dimmed box ("lever-action rifle - 2 trophies to
    unlock") with nothing to click, and Left/Right skips it. The trophy
    hunt's weapon line shows each dart upgrade as a badge once it is on, and
    how far off it is until then; the card repeats both. The hub keeps an
    `Opened` view of all this, refreshed with the count. A remembered or
    chosen weapon the count does not cover (a profile with fewer trophies)
    falls back to the semi-auto. `--rifle` and the F1 panel ignore locks.
  - **Unlocks are announced.** When a capture on the island crosses a
    threshold, the HUD shows "*** UNLOCKED: lever-action rifle ***" for ten
    seconds and the summary gets an "unlocked:" line. This needs a rise in
    the count while the hub is closed, with a paid trophy on this hunt, so
    loading or switching a profile behind the hub announces nothing. The
    hook is two `Session` fields (`unlocked`, `unlocked_at`) written by
    `progression.rs`; `profile.rs` is untouched.
  - **`--gun-shots`** is an unattended self-test. A Triceratops stands
    broadside 16 m off on open ground, and each weapon in turn fires at it
    through `Fire`. The gun on screen is photographed 0.05 s after each shot
    (`userdata/screenshots/gun-<name>.png`). The crossbow is also
    photographed loaded, then side-on with the bolt in flight, then with the
    bolt in the animal. Each shot is judged: a gun is heard once at its own
    report, the bows are not, the shotgun sends nine pellets, and every
    lethal shot hits.
  - **`--demo` now shows the gun.** Its camera flies in noclip, which hid
    the viewmodel. `ViewmodelParams::in_flight` (on for `--demo`, with a
    panel checkbox) keeps it in hand.
  **Named profiles, built 2026-12-14 (branch `profiles`): `src/hunters.rs`
  (storage), `src/hub/hunters_page.rs` (the hub page).**
  - **File layout.** `userdata/profiles.ron` is the index: the hunters' order
    (slugs) and the last active one. `userdata/profiles/<slug>.ron` is one
    hunter, the existing `Profile` plus a `name`. The slug is made from the
    name when the hunter is created (lower-case ASCII letters and digits,
    anything else one `-`, at most 32, never a Windows-reserved name, `-2`,
    `-3`… if taken). It never changes after, so renaming moves no file. Each
    hunter's file is the authority. A `.ron` the index does not know is still
    listed, and an index slug with no file is dropped, so losing the index
    loses only the order.
  - **The active hunter is the `Profile` resource.** The trophy count (and so
    the unlocks), the trophy room and the remembered choices all follow a
    switch without knowing hunters exist. `ProfilePath` always names the
    active hunter's file, so trophy recording and the hub's landing save are
    unchanged. A switch saves the outgoing hunter (with the choices on screen
    as their `last_hunt`), reads the other **before** replacing anything,
    swaps the resource, bumps `Hunters::generation` (the trophy room rebuilds
    on it, even between two hunters with the same count) and restores their
    choices. A hunter with none gets the defaults.
  - **Migration.** On the first run that finds no index, an old
    `userdata/profile.ron` becomes the hunter "Hunter", trophies and choices
    intact. The old file is renamed `profile.ron.migrated`, never deleted,
    and is never migrated twice. A first launch with nothing creates "Hunter"
    silently.
  - **Nothing is lost by accident.** Writes go through `.partial` and a
    rename. A hunter file that will not read is renamed `.ron.unreadable`
    and never written over (a set-aside name that is taken gets `-2`,
    `-3`…).
  - **Delete removes the hunter's file** (Andrew, 2026-12-17: "delete the
    file as well"). It used to be renamed `.ron.deleted` and kept. The hub
    asks first ("Delete Ellie and their 2 trophies for good?"). Deleting the
    active hunter switches to the next one, and deleting the last leaves a
    fresh "Hunter".
  - **Stores** (`hunters::store_for`). `--profile <file>` is one hunter in one
    file, as before (rename works, new and delete do not). `--profiles-dir
    <dir>` is a whole set elsewhere. An automated run keeps its hunters in
    memory only. Anything else uses `userdata`.
  - **The page.** A HUNTERS page, reached from a `HUNTER: <NAME>` chip in the
    top bar or by Tab. It lists each hunter with their trophy count and marks
    the active one ("hunting now"). Enter or a click switches. N makes a new
    hunter (type a name, which then becomes active). E renames. Del deletes,
    after a confirmation line. While the page is up it reads the keyboard
    before the hub does and clears it, so a typed name can contain W, S or T.
    Names are ASCII letters, digits, spaces and `-'._` (what the font draws),
    at most 24 (`HunterParams`).
  - **`--profiles-shot`** seeds three sample hunters (9, 2 and 0 trophies,
    with different remembered choices) in a temp store. It photographs the
    page, switches to each hunter and photographs their room, types a new
    hunter on simulated key events, and deletes it. It checks the hunter,
    trophies, room, choices, index and set-aside file at every step, and
    exits non-zero if any check fails.

  **Perks, as built 2026-12-14 (branch `perks`): `src/perks.rs`, and
  `src/aim.rs` for the sway one of them steadies.** The active profile's
  lifetime trophy count opens each one; every number is a slider in
  `PerkParams` (F1, "Perks and aim sway"), saved with the settings:

  | Perk | Unlocks at | Strength | Applied in exactly one place |
  | --- | --- | --- | --- |
  | Quieter footsteps | 1 trophy | footstep radius ×0.75 | `perception::measure_hunter` (the noise the animals hear; the hunter's own footfall volume follows it) |
  | Slower scent spread | 3 | scent reach downwind ×0.8 | `perception::measure_hunter` (`hunter_scent_range`) |
  | Steadier aim | 5 | aim sway ×0.7 | `aim::update_sway` |
  | Faster reloads | 7 | reload time ×0.8 | `weapons::Armoury::tick` (the countdown runs faster) |

  - **Why these numbers.** Each trims a mechanic and none removes a rule. A
    sprint through forest still carries 37 m (not 50); scent still reaches
    140 m on a ridge (not 175) and 20 m inland (not 25); a dart still takes
    3.2 s to reload (not 4). The perks sit on the **odd counts** because the
    new weapons sit on the even ones (2, 4, 6), so each of the first seven
    trophies brings something. "Scent spread" is read as the **distance**
    downwind the hunter can be smelt, the one scent figure perception has;
    the plume's width is unchanged.
  - **No perk ever applies on 0 trophies.** A threshold slider of 0 is read
    as 1, and a multiplier is held to 0–1, so a perk only ever helps.
  - **Recomputed from `Profile` every frame**, so a profile switch in the hub
    changes the perks with no event to miss. A capture that crosses a
    threshold puts "NEW PERK: ..." on the HUD for 8 s and over the hunt
    summary; a count that rises while the hub is open (another hunter chosen)
    is not announced.
  - **The hub** shows a perks card under the hunt page: the four, the held
    ones lit, what each does, and "next: ... in N more trophies".
    `--perks-shot` photographs it for a sample hunter with five trophies.
  - **Aim sway, as built. Andrew kept it as it is on 2026-12-17**, having
    been asked to review it. There was no aim sway or
    spread before this, so "steadier aim" had nothing to steady. Added: the
    shot's direction wanders in a slow figure of eight with the breath.
    **0.05° rested and standing** (10 cm at 100 m), up to **0.3° more** at a
    sprint's pace, and up to **0.8° more when winded**. Running winds the
    hunter over 4 s, and the breath comes back over 6 s. **A crouch braces it
    to 0.6.** There is no random component. **The crosshair and the gun in
    hand move with it**, so the crosshair always marks where the shot goes;
    the skill is timing the shot as the drift crosses the animal, not
    guessing at an invisible spread. The effect: sprint up and fire at once
    and you pay for it, while stalk in and settle and you lose almost nothing.
    Self-tests and `--demo` write `Fire` directly and are untouched by it.
    Every number is a slider in `AimParams`; all zero turns it off.

  **Built 2026-12-14 (branch `hub`): `src/hub.rs`, `src/profile.rs`,
  `src/creatures/mount.rs`.** How it was built:
  - **A resource, not a Bevy State.** `Hub { open, .. }`. While it is open,
    virtual time is paused, the island camera is switched off, the cursor is
    free, and keyboard and mouse input are cleared every frame (only F12
    survives). The island waits behind it, unchanged. So the F1 dev panel
    does not work while the hub is up.
  - **The room is a scene of its own.** A second camera (order 1) on render
    layer 3 (`ROOM_LAYER`), with its own lights, ambient light and fog. The
    island's sun and fog never reach it. The HUD, map and summary are aimed
    at the island camera (`IsDefaultUiCamera`), so they disappear with it.
  - **When it opens.** On a bare launch (no arguments, or only
    `--profile <path>`), or with `--hub`, `--hub-shot` or `--trophy-shot`.
    `--no-hub` always wins. Any other flag (every self-test) goes straight to
    the island, as before.
  - **Landing applies everything in one frame.** Land fills
    `session::NextHunt` (seed, biome, quarry, hunt type, weapon) and sends
    `NewHunt`. `start_a_new_hunt` applies all of it at once. Applying them a
    frame apart rolled a herd on the old island and named the quarry from the
    old census.
  - **After a hunt.** On the summary, Enter opens the hub on a new seed and
    keeps the other choices. N is the same choices again on a new island.
    Without the hub, Enter is the old new-hunt path.
  - **The guaranteed quarry.** `roll_roster_with` swaps the quarry in for one
    species of the same temperament, so the dangerous (2–5) and benign
    (10–20) counts hold. It puts the quarry first in the roster. A species
    the island cannot hold leaves the roll alone.
  - **The profile.** `userdata/profile.ron`, or `--profile <path>` (since
    split into named hunters: see "Named profiles" above). It is
    saved through a `.ron.partial` file and a rename. A file that will not
    read is renamed `.ron.unreadable` rather than overwritten. Automated runs
    get no profile unless given `--profile`. A trophy is recorded when
    `Session::trophies` rises. It stores the whole `Species`, the date and
    time, the island (biome and seed) and how far into the hunt it was taken.
  - **Mounts** are built from the saved `Species` by the same parts as the
    living animal, with nothing that thinks or moves. They are life size up
    to 14 m (`HubParams::max_mount_size`). Larger animals are scaled down and
    the card says by how much ("shown at 85% of life size"). The hips stand a
    leg's length above the plinth, as on the island, not at the bottom of the
    model: shaggy coats hang below the feet.
  - **Settings page.** Quality preset, master/effects/music volume, mute. It
    saves through the existing `SettingsIo` path, never on an automated run.
    `SettingsIo` now records the preset in force, so the saved quality is
    the real one rather than always the default.
  - **Not yet.** The bow is on its own branch, so the armoury shows the two
    rifles. Hub choices are not remembered between sessions.
- **M6 — Objectives.** The variants beyond the two core hunt types: cull,
  photograph, recovery.
- **Ambient life** (Andrew's call, 2026-12-17: ahead of M7 and M8). The
  Chasmosaurus, and flyers over every island: Pteranodon and Dimorphodon
  over the dinosaur islands, ravens and golden eagles over the glacier.
  Built 2026-12-17; see "Ambient life, as built" under Species.
- **M7 — The second dinosaur island: badlands.** Built 2026-12-17; see "2.
  The badlands, as built" under Worlds. The same dinosaurs and pterosaurs
  as the first, with a new landscape (Andrew, 2026-12-17). The
  **glacier is done as built**: with cold, whiteout and slipping all cut,
  no Ice Age rules are left to build. His calls, 2026-12-17:
  - **Arid badlands:** red-rock canyons and mesas, dry river beds, sparse
    scrub and cycads, and hard, bright light.
  - **"Patches of flora/fauna around an oasis, maybe one or two per map,
    about 50-100 hectares in size each"** (0.5 to 1 km²): green ground and
    dense plants round water, and the animals drawn to them.
  - **Picked in the hub**, as a third choice on the island row beside
    tropical and glacier.
- **M8 — Detroit.** City generator and Siege mode.

The live tuning panel was pulled forward out of M4 and built on 2026-12-02:
`F1` in game, a slider for every tunable, and island regeneration in ~90 ms.
Tuning animal behaviour without it would have meant a rebuild per guess.

Current milestone: **M7, the badlands island**, built 2026-12-17; M8
(Detroit) is next. Ambient life was built the same day. M6
(Objectives) was the milestone from 2026-12-14, and all three objectives
(cull, photograph, recovery) were built by 2026-12-16. M4 (the compound) and
M5 (the hub: armoury, quarry pick, the saved trophy room, named hunters,
trophy progression with weapons, dart upgrades and perks, and settings) are
complete. Gear (binoculars, scent masking, a motion tracker, and minimap
contacts that depend on gear) waits for a milestone of its own, by Andrew's
call.
