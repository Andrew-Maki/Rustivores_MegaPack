# Resume tomorrow

Working notes for picking this up cold. Design rationale lives in
[DESIGN.md](DESIGN.md); this file is state, gotchas and next actions.

## 2026-12-17 — pick up here

**Testing is set aside for the time being** (Andrew, the evening of 12-17:
"let's skip the testing. We will revert to user acceptance"). He tests by
playing. The run brought forward from Friday got this far:
- **`cargo test`:** 304 passed, 1 ignored (the mix measurement).
- **`cargo fmt --check`:** clean.
- **`cargo clippy --all-targets`:** 11 warnings fixed (the score's
  `is_multiple_of`, the flyer and recovery tests' complex types, an
  `#[expect]` and a collapsed `if`). Clean now.
- **Self-test sweep, tropical:** all 26 flags exit 0.
  - `--perception-test` failed about one run in three. The animal walked to
    the tree it was turned to, and the control stand landed on top of it.
    The test now holds the animal in place and runs after `Deciding`: 6 of
    6 runs pass.
- **On the badlands:**
  - **Passing:** `--shot`, `--perception-test`, `--predation-test`,
    `--climb-test`, `--session-test`, `--recovery-test`, `--scatter-test`,
    `--compound-test`, `--flyer-test`, and `--lake-test`, which now uses an
    oasis's pond when there is no lake.
  - **Still failing, left for later:**
    - **`--behaviour-test`:** its first animal, made a predator, stands by a
      herd at an oasis and charges it with the hunter nowhere near. That is
      the test's isolation, not the rule.
    - **`--shoot-test`:** the double rifle's rounds go "into the ground 4 m
      out" in phase 2. On the badlands the test now stands on level ground,
      which fixed phase 1. The miss comes just as phase 1's kill
      photograph is taken; `photos.rs` was being looked at.
- Not run: `--benchmark`, and the glacier sweep.

**Friday 2026-12-18 is the full test run** (the 12-16 agreement below):
the full `cargo test`, `cargo clippy --all-targets` and the whole
self-test sweep, now including `--flyer-test`. Until then, only what is new
or touched.

**Ambient life is built, committed locally and not pushed.** Andrew picked
it on 12-17, ahead of M7. DESIGN.md has his calls under "Andrew's calls,
2026-12-17" and the as-built record under "Ambient life, as built" in
Species.
- **Chasmosaurus**, the thirteenth island species: benign, in herds of 3-5,
  with a new `Ornament::LongFrill`. It has the sharpest senses of any
  plant-eater. It sits after the Triceratops in `island_pool()`, which
  shifts every tropical seed's roll (accepted; self-tests that pin their
  roster are unaffected).
- **Flyers** (`src/creatures/flyers/`): Pteranodon and Dimorphodon over the
  dinosaur islands, ravens and golden eagles over the glacier, six flocks
  on each. They circle, flush from the hunter and from gunshots (at the
  speed of sound), call, and the ravens circle fresh kills. They are
  ambient: not `Creature`s, nothing perceives them, they are not on the
  map, and rounds pass through them. `FlyerParams` is in the panel's
  Flyers section. `AudioParams::flyer_call_volume` is saved.

**Bugs found today, all fixed:**
- **Flyers read the ground along a straight line ahead.** Ravens circling a
  kill in a valley held 57 m over it, when they were meant to circle at
  16, because the line ran up the valley walls. They now read the ground
  round the turn they are in (`flight::along_the_turn`), and come down to
  26 m in 21 s, which is the clearance over the ground under their circle.
  This was found through the carrion photograph, in which the ravens could
  not be seen. It is a gameplay fix, not a test fix.
- **`--flyer-test` ran its setups on every frame of their first 0.1 s.** On
  one frame it killed the Stegosaurus, and on the next it found nothing to
  kill. Each setup now runs once (`FlyerTest::ready`).
- **The hunter flushed nothing from the hillside they land on.** The circle
  brought over their head was held over the highest ground under it, 29 m
  over theirs and 40 m from their eye, beyond the Dimorphodon's 30 m. The
  test now stands on level ground, using `recovery::level_stand` (now
  `pub(crate)`).
- **A seam at the pterosaur wing's wrist** (`mesh::hand_edges`).
- **The portraits were unreadable.** Shot from above, the dark wings were
  lost against the sea and the forest; shot level, the wings were edge on.
  They are now shot from below, against the sky, as a hunter sees them.

**Tested, per the agreement:**
- 32 targeted unit tests:
  - the 13 flyer tests, including the new `the_way_ahead_follows_the_turn`;
  - the frill and ornament tests;
  - the two flyer-call synth tests;
  - the 12 existing tests that iterate over `island_pool()` (hub, roster
    roll, mount, weapons, compound).
- `--flyer-test` passes on both islands (`--island glacier`).
- `cargo build` has no warnings, and `cargo fmt` is clean.
- A normal `--shot` run on each island logs 6 flocks: 17 flyers on the
  tropical island and 11 on the glacier.
- `synth::note` now uses `#[expect(.., reason)]` instead of `#[allow]`.

**Looked at:**
- The Chasmosaurus from the side and the front
  (`chasmo-side.png`, `chasmo-front.png`).
- All four flyer portraits from below. The Pteranodon and the Dimorphodon
  read well. The raven's and the eagle's arm sections are rectangular,
  which is blocky up close but fine at hunting range; they are a later
  polish.
- `flyer-carrion.png` on both islands. On the glacier the body is clear in
  a snowy hollow. On the tropical test seed the kill lies in a valley: no
  spot on the ground has the sky behind the ravens, and at 50 m they are
  specks against the slope. The test's numbers are what verify the
  behaviour there, not the photograph.

**Andrew answered all four ambient-life questions the same day.** They are
recorded in DESIGN.md and are not to be reopened:
- **Kill circling is fine as written.** Only the glacier's ravens circle
  kills, and no extra effort goes into it.
- **A flushed flock alarming the animals under it was not written, so do
  not write it.**
- **Rounds passing through flyers is acceptable as written.**
- **Leaving out Moschops and Dimetrodon is fine.**

Nothing about ambient life is waiting on him.

**No slipping on surfaces** (Andrew, the same day). There is no ice
footing and no frozen-lake surface, and no environment change of that
kind. This is recorded in DESIGN.md's 12-17 calls, and the glacier plan and
M7 now say so.

**The questions still open from before were put to Andrew on 12-17, and he
answered the first twelve.** An earlier draft of this note said only the
trophy-room bite was open. That was wrong: a sweep of both files found
questions from 12-11 and 12-14 that were never answered. His answers are in
DESIGN.md's 12-17 calls.
- **Kept as built**, not to be reopened:
  - aim sway, and its size;
  - running drops the sights;
  - a reload lowers them;
  - the 2 m/s sighted walk and the 1.3× open sights;
  - the shotgun at 6 trophies;
  - the scent perk shortening only the distance;
  - switching hunters saving their half-made choices;
  - the glacier's wind, unchanged;
  - the startup island being built twice.
- **Mouse look while walking:** "looked good when tested last". Closed.
- **Delete removes the hunter's file.** Built (`31ad1bc`). The prompt asks
  "... for good?".
- **Lodge music:** "reminiscent of Rammstein songs like Deutschland, Ich tu
  dir weh, Links 2 3 4". He first allowed sampling his own records, then
  decided: "we will skip the sampling .. let's just use original score you
  create". **Built** (`src/audio/score/`; DESIGN.md, "Lodge music, as
  built"). It is an original drop-D score: 32 bars at 116 bpm, looping,
  synthesised at startup on its own thread, and playing only while the hub
  is open. `cargo run -- --music-wav` writes it to
  `userdata/music/lodge-score.wav` for him to listen to.
  - **Tested:** 16 unit tests (length and tempo, no clipping, no seam, verse
    lighter than chorus, stereo guitars, low end, the sheet's structure, the
    instruments, the DSP, the WAV). `--hub-shot` logs it starting, fading
    out for the hunt and starting again.
  - **Not yet heard by anyone.** The first thing to ask him is how it
    sounds.
- **The last three, answered the same evening:**
  - The terrain panel's reset stays as it is.
  - The decoy caller and the flare are de-scoped.
  - **A wounded animal moves at half speed**, "and if they are strong
    enough, may still outrun the carnivores". Built:
    - `wounded_speed` 0.55 → 0.5;
    - `behaviour::takes` and `top_speed`: a wounded quarry is taken only by
      a predator faster than its half speed, and a hurt predator is halved
      too;
    - tested by the new `a_wounded_animal_runs_at_half_speed_and_may_still_get_away`,
      the 27 behaviour tests, and `--predation-test`, `--behaviour-test` and
      `--attack-test`, all exiting 0.

Nothing is waiting on Andrew now except how the lodge music sounds.

**M7, the badlands island, is built** (Andrew, 2026-12-17; DESIGN.md, "2.
The badlands, as built"):
- **The landscape:** the same dinosaurs and pterosaurs as the tropical
  island, on arid badlands. The desert floor has red-walled tablelands,
  canyons cut through them and dry beds on.
- **Oases:** one or two per seed, each 50-100 ha of green round a pond that
  is a lake for every rule. Palms, ferns and grass grow there; most herds
  and some predators make their territory there.
- **Ground and plants:** three new surfaces (`Redrock`, `Hardpan`, `Wash`),
  with cycads, scrub and red boulders.
- **Look:** hard bright light.
- **The hub:** a third choice on its island row (`--island badlands`).
- **The glacier is done as built.** No Ice Age rules are left.
- **Tested:**
  - 115 unit tests, including the new badlands test over five seeds;
  - `--compound-test` (8 checks) and `--flyer-test` on the badlands, all
    passing;
  - `--hub-shot`.
- **Looked at:**
  - an aerial view;
  - the hardpan with mesas behind (seed 3);
  - the oasis from its edge and from its pond (`--view-lake` now finds a
    pond);
  - the hub's island row.
- **Not yet:**
  - The scrub is the fern mesh in a dusty green, and a cycad is a short
    palm.
  - The drop zone can fall in an oasis, as it did on the default seed.
  - Only two seeds have been looked at.
- **Next is M8, Detroit.** The full test run is Friday; it should include
  `--island badlands` runs.
- Pushed through `f9aad6a`. The M7 work is committed locally.

Deferred, not questions: the trophy-room bite (`trophy-3.png`) and the
full test run are for Friday.

**Not for Andrew:** `flattest_near` is a self-test helper in `devtools.rs`
that finds level ground for a test's shots. It does not avoid compound
pads. That is a caveat for whoever reuses it, and it is now in its doc
comment. It was never a question for Andrew, and the 12-16 list below
should not have put it there.

## 2026-12-16 — pick up here

**Testing agreement (Andrew, 2026-12-16): "only run tests for newly created
items for a few days. We will run a full test on friday."** Until Friday
2026-12-18, run only the unit tests and self-tests for what is new, plus
any existing test an edit touches, along with `cargo build` with no
warnings and `cargo fmt`. The full `cargo test`, `cargo clippy
--all-targets` and the whole self-test sweep are for Friday, as on 12-15.

**End of the day: M6 is complete, committed and pushed** (Andrew: "commit
and push and wrap it up for the day"). After the morning's test run, two
things were built. DESIGN.md has both under "Andrew's calls, 2026-12-16".

- **Gunfire is heard at the speed of sound** (`5bfad09`).
  `behaviour::hear_gunfire` sends each shot's report outward, and an
  animal takes its step as the report passes it. The speed is
  `AudioParams::speed_of_sound`, the same number the hit thump uses. A
  round always lands before its report. `--shoot-test` waits for the last
  report before judging each phase.
- **Recovery, the third M6 objective: specimen extraction**
  (`src/recovery.rs`). The hub's fifth hunt, `--hunt recovery`. Dart the
  quarry, and a ship comes down over it for 30 s and then lifts it out,
  which pays a trophy. While it waits, the specimen is on the wind like a
  kill, so a predator downwind comes to feed. Andrew's rules: tranquiliser
  only, 30 s, the ship lifts it whether or not the hunter is there, and
  after 10 s of feeding **"a ruined recovery will just go to the trophy
  room with a bite out of it"**. So a bitten specimen still goes up and
  still pays; `Trophy::bitten` and `mount::bite` put the wound on the
  mount, and the card says so.

**Tested, per the agreement (only what is new or touched):**
- 9 targeted unit tests: the 2 new ones in `recovery`, plus the hub, Tab,
  trophy-hunt weapon and HUD tests the edits touched.
- `--recovery-test`: 7 clean runs in a row, across 6 winds.
- `--hub-shot`, which now photographs the recovery card
  (`hub-recovery.png`).
- Looked at: the recovery card, the specimen in the beam
  (`recovery-lift.png`), and the Allosaurus at a bitten specimen
  (`recovery-bitten.png`).

**Not yet seen: the bite on a trophy-room mount.** `--trophy-shot`'s
sample hunter now has a bitten last trophy (the Megaloceros,
`trophy-3.png`), but the shot has not been run since. On the island the
wound reads at 20 m, though small. Look at `trophy-3.png` on Friday.

**`--recovery-test` found a steering limit, and the test works round it.**
On some winds the site was 12 m up the 30° slope where the hunter lands,
and the Allosaurus stood below it for the whole test, never climbing to
feed. That is local steering's known limit ("Why no navmesh yet"), not the
recovery. The test now stands on level ground (`recovery::level_stand`). In
play, a specimen darted at the top of a steep bank is safer than one on the
flat. It also logs what the predator is doing every 3 s until it feeds.

**Open for Andrew:**
- Once one predator claims a specimen, no second one comes, even if the
  first is darted. That is the carcass rule. Should a darted claimant free
  the specimen for the next predator downwind?
- Since a bitten specimen still pays, the only stake in holding the site
  is a clean mount. Is that the weight he wants?
- `flattest_near` does not avoid compound pads (found this morning). It is
  harmless for the tests that use it now.

**The deferred test run (the morning) is done, and everything passed.** 269 tests;
clippy and fmt clean; all 23 self-tests exit 0 with no FAIL line in any
log. Correction to the 12-15 notes below: `9d74747` *was* pushed (the
remote's reflog says so), so "not pushed" there is stale.

**What the run found and fixed:**
- **Clippy had 7 warnings** from 12-15 (clippy was not run that day): two
  complex types, a missed `too_many_arguments`, two `&mut *` derefs, an
  `#[expect]` no longer needed. Fixed with type aliases and the usual
  `#[expect(.., reason)]`.
- **`--shoot-test` failed about half its runs while exiting 0.** Two
  causes:
  - The head shot. The hunter lands on a 30° hillside, and phase 3's
    Stegosaurus stood above with its low skull carried against the slope.
    It also arrived still fleeing from phase 2's gunfire, turning at full
    rate. So the round, passing within 0.3 m of the skull, went into the
    bank short of it about half the time. A probe of the round's flight
    showed this.
  - The darts. The Triceratops faced away. Its bolt after the first dart
    lifted its tail into the second dart, which no longer counts since
    12-15, so the capture fell to a third dart over the brow of the hill.
  - The fix, in the test only: `place` calms each animal (gait, act,
    flight, scatter), and the double-rifle and dart targets stand broadside
    and unaware. Ten runs in a row passed.
  - Tried and dropped: a stand chosen by `flattest_near`. It picked a
    compound's pad, where the palisade stops every round. Refusing pads
    then put the stand on 14 m of relief once the dart's run had to stay
    in view. All of it was reverted. **Worth knowing if `flattest_near` is
    reused:** it does not avoid compound pads, and a pad is the flattest
    ground on the island.
- **Every self-test in `devtools.rs` exited `Success` whatever it found**,
  so a FAIL showed only in the log. That is how the shoot test's failures
  passed the sweep. `devtools::verdict(passed)` now gives an error exit for
  each of them (track, miss, bow, benchmark, perception, behaviour, clash,
  scatter, climb, lake, shoot, session, predation, attack, lava). **An
  exit code from a self-test can now be trusted.** Before today it could
  not, for these.
- **"killed by a Allosaurus"** on the death screen, and the same on the
  HUD and summary ("CAPTURED a", "TROPHY — a", "CULLED — a", photo
  captions). `util::a_or_an` fixes it.
- **The photograph beside a mount had never been seen.** `--trophy-shot`'s
  sample hunter now has a drawn stand-in photograph on the first trophy,
  so `trophy-0.png` shows it. It sits left of the label in the card, at
  the card's height, and reads well.

**Andrew's answers today** (DESIGN.md, "Andrew's calls, 2026-12-16"):
- Recovery is **specimen extraction**: the ship comes to the darted body,
  and you hold the site until it lifts it out. *Built that afternoon (see
  above).*
- A cull that a predator completes still pays (as built).
- The MP5 numbers stay.
- **Gunfire waits for the speed of sound.** *Built that afternoon.*
- Push today's sweep fixes: yes.

## 2026-12-15 — earlier state

**Latest, the same evening — built, committed locally, not pushed.** The
details are in DESIGN.md under M5, "Andrew's calls, later on 2026-12-15", and
"M6 objectives":
- **MP5** at 6 trophies: 50 rounds, a 5-round burst per pull, one report per
  pull (`Gun::burst`, `Armoury::burst`, `weapons::burst_dir`). `--rifle mp5`.
- **Thermal scope perk** at 10 trophies: `T` toggles a white-hot heat view
  anytime (`src/thermal.rs`). `--thermal` pins it on for a `--shot`.
- **Cull hunt** (`HuntType::Cull`, hub choice "cull", `--hunt cull` or
  `--hunt cull-darts`). Remove every one of a species, with a survival weapon
  or the tranquiliser. A completed cull pays one trophy.
- **Photographs** of every capture and hunter kill, a camera at the site
  (`src/photos.rs`). Shown on the summary and in the trophy room.
- **Decisions recorded:** the minimap *is* the motion tracker, and stays as it
  is. Glacier climate has no gameplay effect.

**Tested for these (Andrew: "tests for items created today"):**
- 37 unit tests pass.
- `--gun-shots` passes with the MP5 added. It now ends on a summary and
  photographs it as `gun-summary.png`, showing three kill photographs.
- `--session-test` passes with a new cull leg (2c).
- Looked at: the heat view, the MP5 in hand, a kill photograph, and the
  summary.

**Found on the way:** the first photograph of a run was an empty sky,
because the camera's pipelines were still compiling. A small warm-up camera
now draws for the first six seconds (`photos::warm_up`).

**Earlier the same day:** Andrew's six asks, then swimming washing the
scent mask off, and culls on named hunts. The notes below cover those.

**State:** Andrew's six asks are built and committed locally. Not pushed.
The details are in DESIGN.md under M5, "Andrew's calls, 2026-12-15":
- any-animal captures pay trophies;
- the tranquiliser looks like the double rifle;
- binoculars with a rangefinder (`B`);
- a scent mask with 20 sprays a hunt (`G`);
- rump to base of skull is the hit, and tails and feet are 5–10% minor
  wounds, capped at 30%;
- upgrades appear next hunt.

**Testing was cut short at Andrew's request** ("only test new tests for now…
we need to get to game play"). Then he asked for "the tests for items created
in this session today", with the full run deferred, "maybe tomorrow". What
was run:
- 28 unit tests for today's work, all passing;
- `cargo build` with no warnings;
- `cargo fmt`;
- today's self-tests, all passing: `--session-test` (now with a cull leg,
  2a), `--track-test`, `--gun-shots`, `--shoot-test`, `--bow-test` and
  `--sights-shots`;
- three screenshots looked at: the binoculars, the tranquiliser in hand, and
  the tranquiliser sighted.

**Andrew's answers, later the same day, all built:**
- The 8× zoom stays, and the rangefinder stays continuous.
- Swimming washes the scent mask off (`gear::wash_off`).
- On a named hunt, other species pay nothing but go on a cull list. That
  list is `Session::culled`, which shows on the HUD and the summary.
  `Profile::culls` keeps it, and the trophy room lists it.

**`--shoot-test` found one thing on the way.** A dart aimed at the middle of
the body of an animal running away went up its tail. Under the new rules it
no longer counted, so phase 4 could not capture. `weapons::clear_aim` now
aims the self-tests at a point a round from where the hunter stands would
call that region (over the rump, not up the tail).

**Still to run, at a later time (tomorrow, per Andrew):**
- the full `cargo test`;
- `cargo clippy --all-targets`;
- the rest of the self-test sweep: `--perks-shot`, `--hub-shot`,
  `--trophy-shot` (the sample hunter now has two culls), `--profiles-shot`,
  `--compound-test`, `--miss-test`, `--climb-test`, `--perception-test`,
  `--regen-test`, `--lake-test` and the others.

**Things to know:**
- `weapons::body_capsules` is gone. Use `hit_shapes` and `aim_point`.
  `Region::of` takes `(Region, Option<f32>)` pairs.
- `impact::Struck` carries the `region`. `--gun-shots` now fails a shot
  aimed at the body that is called anything else.
- `perception::hunter_scent_range` takes a fourth argument, the mask's
  share.
- New `Session` fields: `paid` (the species of each paid capture, which
  `profile::record_trophies` records), `carried`, `sprays` and
  `masked_for`.
- `--binoculars` pins them up for a `--shot`.

**Open for Andrew:**
- The MP5's numbers are mine: each round is 0.4 of a rifle round (a burst in
  the body is two), 150 m range, and heard at 240 m.
- Should a predator wiping out the cull species count as a completed cull?
  As built it does: the species is gone, whoever took it.
- Recovery, the third M6 objective, still needs defining.

## 2026-12-14 — earlier state

**State: M4 and M5 are complete and pushed** (Andrew's go-ahead: "finish
off M5 and then push to github"). 249 tests pass, and clippy and fmt are
clean. Every self-test exits 0 on the final tree: `--session-test`,
`--compound-test`, `--bow-test`, `--shoot-test`, `--miss-test`,
`--track-test`, `--climb-test`, `--perception-test`, `--regen-test`,
`--gun-shots`, `--sights-shots`, `--hub-shot`, `--trophy-shot`,
`--profiles-shot` and `--perks-shot`. Andrew watched them run and has
approved the visuals ("I think we are good"). There are no worktrees
left.

**Next:** M6, the objectives (cull, photograph, recovery), or gear (its
own milestone, by Andrew's call: binoculars, scent masking, a motion
tracker, and minimap contacts that depend on gear). Andrew picks.

**Late in the day, after the notes below, M5 was finished:**

- **Trophy progression** (`progression.rs`, `gun_shots.rs`):
  - five survival weapons unlock with the active hunter's lifetime trophy
    count: lever-action at 2, heavy semi-auto, .600 Nitro and crossbow at
    4, shotgun at 6;
  - two tranquiliser upgrades: longer-range darts at 5, faster-acting
    darts at 8;
  - locked weapons show in the hub, and an unlock is announced during the
    hunt and on the summary.
- **Perks** (`perks.rs`, `aim.rs`):
  - quieter footsteps at 1, slower scent spread at 3, steadier aim at 5,
    faster reloads at 7;
  - aim sway is new, so the steadier-aim perk has something to steady. It
    is a breathing figure-of-eight that grows when winded.
- **Named hunters** (`hunters.rs`, `hub/hunters_page.rs`):
  - `userdata/profiles/<slug>.ron` plus an index; the old `profile.ron`
    migrates;
  - create, rename and delete (delete sets the file aside rather than
    removing it), and switch in the hub.
- **Sights** (`sights.rs`, `sights_shots.rs`):
  - the right mouse button toggles them;
  - the scoped semi-autos zoom 4× behind a drawn scope view, and every
    other weapon zooms 1.3× with its sights centred;
  - sway is steadier and walking slower while sighted.
- **Merge fix:** `--perks-shot`'s sample hunter is now set up in
  `profile.rs` beside `--trophy-shot`'s, because the hunters' loader
  replaced the override that `perks.rs` set.
- **Open questions from the four agents, not yet put to Andrew:**
  - Guns: is 6 right for the shotgun, and should an upgrade earned
    mid-hunt wait until the next hunt?
  - Hit zones may sit about half a body behind the drawn torso; a bolt
    counted as a body hit was seen at the tail base.
  - Hunters: should delete really remove the file, and should switching
    save half-made choices?
  - Perks: is the aim sway wanted at that size, and should "slower scent"
    also narrow the plume?
  - Sights: should running drop the sights, and should reloading?

## 2026-12-14 — earlier in the day

**State at that point:** merged into `main` locally, through `929fc9b`. 200
tests passed, and clippy and fmt were clean.

The session's work, in order:

1. **Upright body plan** (`9a28b8a`). The Yeti stands on two legs.
   `Species::upright` sets the rest torso pitch and `Species::rear` adds
   extra pitch while threatening. Andrew's spec is that a stood-up
   bear or Yeti is **3.5–4 m** tall. `an_animal_stood_up_is_three_and_a_half_to_four_metres`
   holds that for the Yeti, short-faced bear and cave bear, and their body
   sizes were raised to meet it. `--rear` holds a `--view-creature` subject
   stood up. Dead animals fall level.
2. **Parallel build of compound, bow and hub.** Three agents each worked in
   their own worktree, and the branches were merged here. One merge fix: the
   compound's `ensure_a_pack` never replaces the quarry the hub guaranteed.
   Each branch's own notes follow below.
3. **The double rifle is a coach gun** (`929fc9b`). Andrew asked for two
   barrels side by side, like an old stagecoach shotgun but longer, with
   0.6 m barrels. It now has two blued barrels set apart, twin hammers and a
   muzzle band. `viewmodel::DOUBLE_BARREL` holds the length, and a test pins
   it.

**Andrew's answers, later the same day, all built (202 tests):**

- **Wounded herbivores bite and stomp.** They already charged and struck as
  predators do. Now the strike is named by size (`behaviour::strike_of`): one
  whose back stands over the hunter's eye stomps ("trampled by a
  Triceratops"), and a smaller one bites. Both do the same damage.
  `a_herbivore_fighting_back_stomps_or_bites_the_hunter` runs the real
  system.
- **Bow:** 0.6 of a round is right, and a spent arrow falls and sticks, as
  built.
- **Compound:**
  - The Allosaurus biting at the roof edge stays.
  - A raptor left inside stays.
  - The banks are fine.
  - **Compounds are on the glacier too** (`on_glacier` defaults to true).
    `--compound-test --island glacier` passes.
- **The hub remembers its choices** between launches: island, hunt, weapon
  and quarry, but not the seed. They are saved on landing as
  `Profile::last_hunt` in `profile.ron` and restored on a launch that shows
  the hub. A quarry that cannot live on the remembered island is dropped. The
  14 m mount cap and the F1 panel staying unusable under the hub are fine as
  they are.
- **No change wanted** to the muskox coat, the rump ring or the mammoth tusk.
- **`--demo`** (with `--view-creature`) fires the hunt's weapon at the framed
  animal every 2 s (every 1 s with the bow), with the gun on screen. It is a
  review aid only.
- **Push:** not yet asked. Do not push until Andrew says so.
- **Reviewed by eye:** Andrew watched the `--demo` windows (each weapon),
  both compounds, the hub and the trophy room. "looks good to me."

**Trophy-unlocked weapons (branch `guns`, 2026-12-14, not merged, not
pushed).** Built in `C:\tools\rustivores-guns` alongside the profiles and
perks branches. DESIGN.md has the numbers ("Weapons, as built") and how it
was built (M5, after "Andrew's calls for trophy progression").
- **What it adds:** five survival weapons that the lifetime trophy count
  opens. Lever-action at 2; heavy semi-auto, .600 Nitro and crossbow at 4;
  shotgun at 6. Two tranquiliser upgrades: longer-range darts at 5,
  faster-acting at 8. The rules are in `src/progression.rs`, and every count
  is a slider.
- **Where it shows:** the hub shows locked weapons as outlined boxes that
  cannot be clicked, plus the state of the dart upgrades. When a capture
  crosses a threshold, the HUD and the summary say "Unlocked: …".
- **Testing:** 223 tests. Clippy and fmt are clean. `--gun-shots`,
  `--bow-test`, `--shoot-test`, `--miss-test`, `--track-test`,
  `--session-test` and `--hub-shot` all exit 0. `--gun-shots` writes a
  `gun-*.png` screenshot for each weapon.
- **Fixed on the way:** `--demo` hid the gun, because its noclip camera
  hides the viewmodel. On this tree, a `--shot --view-creature triceratops
  --demo` screenshot showed no gun before the fix. `ViewmodelParams::in_flight`
  keeps it in hand.
- **Merge notes:**
  - `Hub` gains an `opened` field.
  - `Session` gains `unlocked` and `unlocked_at`.
  - `Gunshot` gains `loudness`, and `ArrowLanded` gains `weapon`.
  - `WeaponParams::gun` is now built from a shared base. A reload perk
    multiplier would go there or in `progression::Unlocked::gun`.
  - `profile.rs` is untouched. Progression reads `Profile::trophies.len()`
    in one place, `follow_the_trophies`.
- **Open questions for Andrew:**
  - The shotgun's count (6) and every number marked "mine" in DESIGN.md.
  - Dart upgrades take effect the moment a capture earns them, mid-hunt.
    Should they wait for the next hunt instead?
  - Aiming at an animal's root (`Transform.translation`, the middle of the
    hit capsules) puts the crosshair over the Triceratops's hips. A bolt
    called "in the body" was seen in its tail base. The hit capsules may sit
    behind the drawn torso. Worth a look with `--gun-shots`.
**Named profiles, 2026-12-14 (branch `profiles`, worktree
`..\rustivores-profiles`, not merged yet):** there are now several named
hunters, each with their own trophies, unlocks and remembered choices.
Each hunter is stored in `userdata/profiles/<slug>.ron`, and
`userdata/profiles.ron` holds the order and the last active hunter. The old
`userdata/profile.ron` becomes "Hunter" on first run and is kept as
`profile.ron.migrated`. You choose a hunter on the hub's HUNTERS page (the
`HUNTER: NAME` chip in the top bar), where you can switch, create, rename,
or delete (with a confirmation). A deleted hunter's file is renamed
`.ron.deleted`, not removed. The active hunter *is* the `Profile` resource,
so the guns and perks branches follow it with no change. `--profiles-shot`
checks it end to end and exits 0. The test count is 209. The details are in
DESIGN.md under "Named profiles". Merge notes for `hub.rs`: there is a
`Page::Hunters` variant, a `HubAction::Hunter(..)` variant with a no-op arm
in `act`, the hunter chip in `top_bar` (before QUIT), `HubScene::built_for`
is now `(count, generation)`, two new `MenuInputs` fields, and two systems
added to the plugin's chains.

**Open questions for Andrew**, gathered from the three branches below
(since answered, above):

- **Bow:** is 0.6 of a round per arrow the right damage? An arrow in a body
  is only a small tick at 30 m. Should a spent arrow past 50 m fall and
  stick, or vanish?
- **Compound:** should an Allosaurus be able to bite at the roof edge? A
  raptor left inside a shut gate stays there. The pad is allowed 24 m of
  relief, so it can cut a visible bank into a hillside. The glacier has no
  compounds yet.
- **Hub:** should hub choices be remembered between launches? Is the 14 m
  life-size cap for mounts right? The muskox's coat hangs below its feet.
  The F1 panel is unusable while the hub is open.
- **Mouse look while walking** is with Andrew, to check on his other
  machine. The suspect is the touchpad setting `AAPThreshold` (palm
  rejection).
- Still unexamined: the "bullseye" ring on the rump end-cap, and a right
  mammoth tusk that may bend inward.

**Perks by trophy count (branch `perks`, worktree `rustivores-perks`, not
pushed), 2026-12-14.** 212 tests; clippy and fmt clean. `--perception-test`,
`--shoot-test`, `--track-test`, `--bow-test`, `--miss-test`, `--session-test`,
`--hub-shot` and the new `--perks-shot` all exit 0. The perks are quieter
footsteps at 1 trophy (×0.75), a slower scent spread at 3 (×0.8), a steadier
aim at 5 (×0.7) and faster reloads at 7 (×0.8). They live in `src/perks.rs`;
DESIGN.md's progression entry has the table and the reasons. **New: aim sway**
(`src/aim.rs`), because there was nothing for "steadier aim" to steady. It is
small at rest, grows on the move and after a run, and the crosshair and the
gun follow it. It is flagged in DESIGN.md as a decision for Andrew.
Hooks in shared files, for merging:
- `perception::noise_radius` takes a footstep scale, and `hunter_scent_range`
  is new.
- `Armoury` has `reload_haste`, which `tick` reads, and `reload_left()`,
  which the HUD reads.
- `pull_trigger` aims with `AimSway`.
- `hold_the_gun` turns the hold by the sway.
- The HUD's crosshair carries `aim::Crosshair`, and its scent readout now
  reads `HunterSignals`.
- The footfall volume takes the perk.
- `Settings` gains `perks` and `aim`.
- The hub's `MenuInputs` gains `perks`, and `perks_card` is new.
- `--perks-shot` is added to `is_automated` and `hub::wanted`.

**Open questions for Andrew:**
- Is the aim sway wanted at all, and is its size right?
- Should a perk's announcement wait for the summary rather than show during
  the hunt?
- Should "slower scent spread" also narrow the plume?

**Aim down the sights (branch `sights`, worktree `rustivores-sights`, not
pushed), 2026-12-14.** 249 tests; clippy and fmt clean. `--sights-shots` (new),
`--gun-shots`, `--shoot-test`, `--bow-test`, `--miss-test`, `--track-test`,
`--climb-test`, `--session-test` and `--hub-shot` all exit 0. The right mouse
button toggles the sights (with the mouse captured only); the scoped rifles
zoom 4× behind a drawn scope view, everything else 1.3× with its sights on
the screen's centre; sway ×0.5 and a 2 m/s walk while sighting; running drops
them. All in `src/sights.rs`; numbers in DESIGN.md's "Sighting, as built".
Hooks in shared files, for merging:
- `aim::update_sway` multiplies the perk's steadiness by `sights::sway_factor`.
- `player::look` scales the sensitivity by `Sighting::look_scale`;
  `player::movement` caps the speed with `sights::speed_cap` unless running.
- `viewmodel`: `hold_raised`, `at_the_eye`, `sight_picture`,
  `bow_at_anchor`; `hold_the_gun` hides the gun behind the scope and draws the
  bow to the cheek. New sight parts: notches on the lever-action, the Nitro
  and the tranquiliser, a post on the tranquiliser, a reflex window and dot on
  the crossbow (its red-dot tube is gone), and a stock wrist behind every
  open-sighted action.
- `Settings` gains `sights`; the dev panel's player bundle gains `sights` and
  `sighting`; `--sights-shots` is in `is_automated`.
- The camera's field of view and near plane are now written every frame by
  `sights::raise_the_sights` (70°, 10 cm at the hip), so anything else that
  wants to change them must go through `SightParams`.

**Open questions for Andrew (sights):**
- Running drops the sights (my pick); would you rather Shift do nothing
  while they are up?
- Should a reload lower the sights (as built), or stay at the eye?
- Is 2 m/s the right sighted walk, and 1.3× enough on open sights?
- The bow at the cheek puts its riser just right of the centre and the
  string across the right of the view. Fine, or hold it further out?

## 2026-12-14 — M4's compound (branch `compound`, merged)

Built in the worktree `C:\tools\rustivores-compound` on `compound`, off
`357b62b`. Commits: `403fa4e` (the compound), `ab3712b` (its views; the stair
and rails drawn properly), `b373cf5` (an audio `try_insert` fix), then the
docs commit. Since merged into `main`, not pushed.
DESIGN.md has the as-built write-up ("The compound, as built") and a note
under "Why no navmesh yet".

- **What there is.** Two walled compounds per tropical island, sited and
  cut into the heightfield after the drop zone. Each has a palisade, a
  sliding gate that cycles open for the hunter, a building with a roof
  reached by ladder (`E`), and a catwalk on a 55° stair that no animal can
  climb. Raptor packs are anchored near them. They show on the minimap as a
  square with a gate dot, green when open and red when shut.
- **`Compounds` is the authority on built geometry.** Everything else
  asks it: player collision, creature steering, sight, bullets and the map.
  Code is in `src/world/compound/` (mod, build, ladder, panel, selftest,
  tests).
- **The bite fix.** `strike_the_hunter` measured to the eye, so a raptor
  could never bite a standing hunter. It now measures to the feet-to-eye
  segment. This changes small predators everywhere, so watch for it in play.
- **The `try_insert` fix.** `voice_the_animals` could insert on an animal
  that an island rebuild had despawned in the same frame, which panicked
  `--regen-test`.
- **`main` returns `AppExit`,** so a failing self-test now exits non-zero.
- **New flags:** `--view-compound` writes `compound_{aerial,gate,inside,
  ladder,catwalk}.png`. `--compound-test` checks gate timing, the wall
  shoulder, a raptor slipping in, the ladder, a siege that gives up, and
  sight and a bullet stopped by the palisade.
- **State.** 180 tests (15 new), clippy and fmt clean. `--compound-test`,
  `--climb-test`, `--session-test`, `--shoot-test`, `--perception-test` and
  `--regen-test` pass. Checked by eye on seeds 0 and 9. The benchmark held
  on the A2000 (52.9 / 44.7 / 54.0 fps) on its second run; the first was
  under CPU contention from parallel builds.

**Known issues and open calls for Andrew:**

1. A raptor shut inside a closed compound stays there until the gate next
   opens, which only happens for the hunter.
2. `max_relief` is 24 m, so on rugged seeds a pad cuts a visible bank into
   the hillside.
3. The yard is bare, with no grass on the pad.
4. The terrain panel's reset also resets compound siting.
5. An Allosaurus can bite you at the roof edge. Is that wanted?
6. No compounds on the glacier yet (`on_glacier` is off).
7. Some interior views are dark in the building's shade.

## 2026-12-14 — the bow (branch `bow`, committed locally, not pushed)

Andrew's hub call: a silent, lethal, survival-only bow whose weak arrows
fly visibly and drop. Built in full and recorded in DESIGN.md under
"Weapons, as built". 173 tests, clippy and fmt clean; `--bow-test`,
`--shoot-test`, `--miss-test`, `--track-test` and `--session-test` pass.

- **What it is:** `Rifle::Bow` → `Weapon::Bow` on a survival hunt
  (`--rifle bow`, the dev panel's rifle selector). Trophy hunts are
  unchanged. Every number is in `WeaponParams` (`bow_*`, `arrow_*`) or
  `AudioParams::bow_volume`, with dev-panel sliders.
- **Silent:** `Weapon::is_loud()` gates `Gunshot`; the bow writes `Loosed`,
  which only `audio::play_bow` reads.
- **Arrows on screen:** new `src/arrows.rs` draws each bow round in the air,
  stands it in the ground, drops it into the animal (`ChildOf` the body) or
  splashes it in water, all off `ArrowLanded` from `fly_rounds`. A bow and
  string-drawing viewmodel is in `viewmodel.rs`.
- **Seen:** `--bow-test` writes `bow_flight`, `bow_hit`, `bow_body` and
  `bow_stuck` to `userdata/screenshots`. The arrow reads in flight and in
  the ground; in the body it is a small orange tick at 30 m. 59–60 fps on
  the RTX A2000 at the `--shot` vantage, the same as the rifle.
- **The default drop zone is too ridged for a level 30 m shot,** so the test
  looks for the flattest stand near it (`flattest_near`).
- **Open for Andrew:** is 0.6 of a round (four arrows to drop a
  Pachycephalosaurus, eight for a Stegosaurus) the right weakness? Is the
  arrow in a body visible enough? Is a spent arrow (past 50 m: harmless,
  falls, sticks) what he wants, or should it simply vanish?

## 2026-12-14 — the M5 hub (branch `hub`, worktree `rustivores-hub`, not pushed)

The hub is built: armoury, quarry pick, a trophy room of 3D mounts saved to
`userdata/profile.ron`, and a settings page. How it works and why is in
DESIGN.md under M5 ("Built 2026-12-14"). 176 tests, clippy and fmt clean.
`--session-test` and `--shot` are unchanged.

- **See it:** `cargo run` (a bare launch opens the hub). Self-tests:
  `cargo run -- --hub-shot` (menu, settings, empty room, landing, back to
  the hub) and `cargo run -- --trophy-shot` (a made-up nine-mount profile
  in `%TEMP%`, which never touches yours). Both write
  `userdata/screenshots/hub*.png` and `trophy-*.png`.
- **Merging:** it touches shared files. `creatures/mod.rs` (`ChosenQuarry`,
  `roll_roster_with`, `roll_the_island`), `session.rs` (`NextHunt`,
  `start_a_new_hunt`, `named_quarry`, summary text), `settings.rs`
  (`SettingsIo.quality`), `devtools.rs` (`is_automated`), `weapons.rs` and
  `main.rs`. The bow branch's weapon will need adding to the armoury rows
  (`hub::Armoury`).
- **Questions for Andrew:**
  - The Muskox's shag hangs about 0.44 m below its feet. It shows on the
    plinth, and on the island too.
  - The F1 dev panel cannot be used while the hub is open. Input is
    swallowed so the paused island cannot be played.
  - The music slider has no music behind it yet.
  - Mounts are life size up to 14 m. Only the Brachiosaurus is shrunk (85%).
  - Hub choices are not remembered between launches. Should they be?
  - The startup island is built behind the hub and then rebuilt on Land.
    That is about a second of wasted work on launch.

---

Previous notes follow.

Last session: **2026-12-11**, a long one, **all pushed** (through `a2d1fff`,
at Andrew's go-ahead at the end of the day). In order: misses and the gun
on screen; a polish pass on hits and reloads; the M1 visual debt (LOD
skirts, procedural ground textures, a gradient sky with matched fog);
eight more island dinosaurs with ornaments, herds and a per-island roll;
and a first glacier island with fourteen period-correct Ice Age mammals.
Each is written up below in the order it happened.

**Pick up here.** 162 tests, clippy and fmt clean, every self-test passes
(one intermittent, below). Nothing Andrew asked for is outstanding.
Candidates, none chosen yet:

1. **Look at what has not been seen.**
   - The mammoth's tusks and trunk: its portrait faced away.
   - A Triceratops frill: an old `tube` end-cap winding bug was fixed, so
     its faces now draw for the first time.
   - Listen to the hit thump and the reload sounds: every automated run is
     muted.
2. **`--perception-test` failed once in four runs** (the wind is rolled per
   run). Find which placement and why.
3. **Re-run `cargo run --release -- --benchmark --igpu`.** It has not been
   run since the textured ground (four array samples per terrain pixel) and
   the sky dome. Andrew rated it low priority, so ask before spending long.
4. **Andrew's open calls:**
   - Antlers are ivory like the horns and may look too pale.
   - Should the glacier be windier? The wind numbers are his.
   - The Yeti needs an upright body plan the tubes cannot do yet.
5. **The roll is round-robin.** A "solitary" species can get two separate
   individuals, and a rare one can get a large share. Weight the extra
   groups by `island_weight` if it shows.
6. **M4's compound**, whose answers are recorded in DESIGN.md under the
   islands: a Velociraptor pack, a gate that leaks because it cycles, and a
   roof and catwalk to escape to. Velociraptors exist now.
7. The Cityscape roster (Coelophysis, Giganotosaurus, ...) for M8.

The rest of this section is the day as it happened.

The first block: Andrew answered three of the open candidates and picked two
to build:

- **The dart goes 120 m/s** (was 90), still zeroed at 30 m. Half a metre
  low at 60 m and there in half a second; still a stalking weapon, no longer
  a punishing one. `WeaponParams::dart_speed`.
- **A bleed-out is not announced** — no HUD line, no map mark. Only the
  kills counter moves; the blood trail is how you find the body. Recorded in
  DESIGN.md.
- **A puff where a miss lands** (`src/impact.rs`). `fly_rounds` writes
  `Missed` when a round goes into the ground or the water; `kick_up` spawns
  a dust puff tinted from the surface it hit (lighter than the ground, so it
  reads) or a white splash at sea level. It fades over `puff_seconds` (1.8 s)
  and is drawn at true size within 100 m, larger beyond so a far miss is
  still visible. `terrain_stops` now stops at the water's surface, not the
  lake bed. Sliders: puff size and seconds.
- **The gun on screen** (`src/viewmodel.rs`). A camera child built from
  primitives for each gun — semi-auto, double rifle, tranquiliser with a
  dart in the breech while loaded. `hold()` is the pure pose: kick, lowered
  and canted for a reload, stride bob. Hidden while swimming, climbing,
  stunned, in noclip, and after the hunt ends; hidden by default under the
  camera dev views. `ViewmodelParams` in the panel's Player section.
- **`--miss-test`**: three misses (60 m dirt, a far shot landing ~131 m,
  the sea), each photographed, plus the reload pose; checks every puff is
  where the round went and that they clear. Screenshots
  `miss.png`, `miss_far.png`, `splash.png`, `reload.png`.
- New `weapons::Shooting` system set, so the impact and viewmodel systems
  run after a shot is resolved.

**At that point** 118 tests, clippy and fmt clean, `--miss-test`,
`--shoot-test`, `--track-test`, `--session-test`, `--climb-test` pass;
the iGPU benchmark still holds a 30 fps average. Committed (`b1db94d`).

**Then, the same day, a gameplay polish pass** — Andrew picked three from a
list of six (not chosen: muzzle flash, a dart pop, aim down sights):

- **A hit thumps back.** `impact::Struck` is written by `fly_rounds` for
  every rifle hit; `audio::hear_hits` queues `synth::hit_thump` at the entry
  point as an `OnItsWay` entity that becomes an `AudioPlayer` after
  `AudioParams::heard_after(distance)` (speed of sound, 343 m/s). Fainter
  with distance (`hit_level`, to 450 m), wind-masked. Darts: nothing.
- **Reload sounds.** `audio::reload_cues(weapon)` lists the parts of each
  reload as shares of its length; `play_reloads` sweeps the reload's
  progress each frame and `cues_between` plays each part exactly once
  (tested over 1 to 1000 frames). Six `synth::Mechanism` sounds.
- **Blood mist on a hit.** `Kick::Blood` in `impact.rs`, from the same
  `Struck`; `blood_puff_size` 1.4 (at 1.0 it was a dot at 50 m) and
  `blood_puff_seconds` 0.9. `Puff::splash` became `Puff::kick`.
- `audio::Heard` counts hits and reload parts for the self-tests, which
  run muted. `--track-test` checks one blood puff and one hit heard after
  the tail shot and photographs it to `hit.png` (the hunter now stands 12 m
  north of the drop zone, because the obelisk was filling that frame);
  `--miss-test` checks the reload's three parts sound and no hit is heard.
- **Nobody has listened to the new sounds yet.** Every automated run is
  muted. Fire at something and press `R` in a normal `cargo run`; the
  levels are in the panel's audio section.

121 tests; clippy and fmt clean; `--miss-test`, `--track-test`,
`--shoot-test`, `--session-test` pass. Next by Andrew's order: **the M1
visual debt** (LOD cracks, splat-mapped terrain textures, sky and fog), then
M4's compound, whose answers are in DESIGN.md under the islands.

**M1 visual debt, first item: the LOD cracks are closed.** Skirts, not
stitching: `terrain::skirt_depth` measures, per chunk, the widest gap any
two of its four LODs can open along its edges, and `build_chunk_mesh`
hangs a strip that deep from every edge, both windings, coloured and lit
as the ground. Stitching would have meant meshes per neighbour-LOD
combination; a skirt is 4 × 33 vertices and indifferent to its neighbour.
`a_skirt_closes_every_crack_between_lods` reads the real meshes (a row and
a column through the island, every pair of LODs) and fails at a 0.41 m
crack with the skirt cut to its margin. Before/after at `--quality low
--view-volcano` showed no visible difference at that vantage — the cracks
were sub-pixel there — so the test is the evidence. **`lod_distances` can
now be pulled in for performance without seams**; not done, as that is a
quality-preset decision. 122 tests. Next: splat-mapped terrain textures.

**M1 visual debt, the other two — done the same day** (Andrew: procedural
textures; a gradient sky with matched fog rather than Bevy's atmosphere):

- **`world/ground.rs` + `world/ground.wesl`.** An `ExtendedMaterial` on the
  standard material. **Bevy 0.20 shaders are WESL, not WGSL**: a `.wgsl`
  file is handed to the GPU unprocessed, with no imports, so anything that
  imports `bevy_pbr` must be `.wesl` — `import bevy_pbr::render::...`,
  `@if(PREPASS_PIPELINE)` in place of `#ifdef`, and
  `@group(constants::MATERIAL_BIND_GROUP)`. The shader is
  `embedded_asset!`'d and referenced as
  `embedded://rustivores/world/ground.wesl`. The default fragment it copies
  is `bevy_pbr-0.20.1/src/render/pbr.wesl`.
- Eight 256² layers in one mip-mapped array texture (~100 ms to generate),
  a 769² `R8Unorm` splat map per island from `surface_at_grid`, four
  layer samples blended bilinearly per pixel. `GroundParams` (strength,
  tile size, fade distances) in the panel's Terrain rendering section; 0
  strength is the old look exactly. Tests: every layer averages to 1, tiles
  without a seam, the splat map is the heightfield's word, the array has
  every mip. The forest layer's first pass read as **crazy paving** on
  screen (30 cm cells with dark gaps) and was redone as soft overlapping
  leaves — found only by looking.
- **`world/sky.rs`: the dome.** A 64×32 vertex-coloured sphere, unlit,
  unfogged, following the camera; colour from `sky_colour`, which adds the
  sun glow with the same formula Bevy's fog uses, and `fog_glow` sets the
  fog's `directional_light_color` so the two match (tested). `sky_color` is
  gone, replaced by `zenith_color`, `sky_gradient` and three sun-glow
  fields; no saved `settings.ron` existed to break.
- **Two traps from this.** The dome's first winding was clockwise from
  inside, so all of it was culled and the screenshot showed the clear
  colour — which is the fog colour, so it looked plausible. And **`--shot`
  came out with no trees** because new pipelines compile asynchronously and
  anything not yet compiled is silently not drawn; `AUTO_SHOT_DELAY` is now
  4 s. If a shot is missing something with nothing in the log, suspect this.
- 128 tests, clippy and fmt clean, `--miss-test` and `--regen-test` fine.
  **The iGPU benchmark has not been re-run** for the textured ground (four
  array samples per terrain pixel); Andrew said the benchmark is not a
  priority, but it is the first thing to check if the Intel UHD feels slow.

**Next, Andrew's ask: more creatures** from the two roster pages DESIGN.md
names under "Species" (TV Tropes' Carnivores characters page and Wikipedia's
Carnivores: Cityscape).

**Done the same day — twelve species, ornaments, herds, a mix per island**
(Andrew picked all eight offered, ornaments, group spawning and a per-island
roll; DESIGN.md "The island roster, as built"):

- `Species` gained `neck_rise`, `ornaments: Vec<body::Ornament>`,
  `group: [min, max]` and `island_weight`; `Species::island_pool()` is all
  twelve. New: `velociraptor`, `ceratosaurus`, `spinosaurus`, `gallimimus`,
  `parasaurolophus`, `ankylosaurus`, `pachycephalosaurus`, `brachiosaurus`,
  each with a `SpeciesSenses` constructor. `body.rs` is `pub` now.
- **`body::ornament_meshes`** (a subagent wrote it, tested against the real
  meshes): nine kinds, each riding the head, the torso or the tail tip in
  that bone's space, in hide or in horn (the teeth's ivory). `Parts::build`
  makes them and `spawn_one` hangs them on the bone.
- **`roll_roster(pool, seed)`** and the `roll_the_island` system: a new mix
  whenever `TerrainParams::seed` changes, if `CreatureParams::roll` (default
  on; a panel checkbox). Every devtools roster literal says `roll: false`;
  `--perception-test`, `--behaviour-test`, `--predation-test`,
  `--attack-test` and `--benchmark` pin the old default roster;
  `--view-creature NAME` makes an island of three of that species.
- **Groups** in `maintain_herd`: the first of a group placed as before, the
  rest by `place_near` a few body-lengths off.
- `body_capsules` shortens the neck's reach for a steep neck (Brachiosaurus);
  every other species is unchanged.
- Tests: the playable-roster test runs over all twelve, with ornaments as a
  way to differ; every island over 200 seeds is a legal mix with whole groups
  and every species turns up; every species stands on the ground; the
  Brachiosaurus's head is the highest. 142 tests.
- **Looked at**: portraits of all twelve (`--shot --view-creature NAME
  --bare`). The ornaments read — sail, crest, plates, frill and horns, club,
  dome, the Brachiosaurus's neck. The raptors are small at 15 m, as they
  should be. **The rock texture read as hexagonal paving** behind the
  Pachycephalosaurus; its cracks are now warped and faint.
- `--perception-test`'s "dead ahead" placement now turns the animal to a
  bearing clear of trees (herds stand in forest), and every self-test
  passes: perception, behaviour, predation, attack, shoot, track, session,
  climb, scatter, lake.

**Next: the Ice Age roster.** The research is in DESIGN.md under "Glacier"
— and it needs Andrew's decision first: seven of the source game's glacier
animals are from the wrong period, so "follow the source games" and
"period-correct" disagree. Ask before building.

**Decided and built the same day** (Andrew: period-correct swaps, start the
glacier island too, mammal parts and ornaments). Two subagents wrote the
glacier biome (all of `src/world/**`, plus small edits elsewhere) and the
mammal ornaments + fur skin (`body.rs`, `skin.rs`); I wrote the species
and the wiring. Commits `7e012da` (biome, ornaments, fur) and `a2d1fff`
(species):

- **`heightfield::Biome { Tropical, Glacier }`** on `TerrainParams.biome`,
  `Surface::Tundra`, `GlacierParams`, `sky::BiomeLooks` (sky/sea switch
  only when the built island's biome changes), `plants::snowy_conifer`,
  `--island glacier|tropical` (`devtools::forced_biome`) and a panel
  selector. The tropical island classifies exactly as before (tested
  against a copy of the old rules).
- **The subagent fixed an old `tube` bug**: both end caps were wound inward,
  so they were culled — the Triceratops frill's faces never drew. Worth a
  look at a Triceratops.
- **Species:** `Species::coat: Option<[f32; 3]>` (some → `Pattern::Fur`, the
  material's base colour); `Species::glacier_pool()` (14) and
  `pool_for(biome)`; `roll_the_island` keys on (seed, biome). A shared
  `Species::mammal(..)` base. `eye_height` now takes less of the neck for a
  head carried low (`neck_rise` < 0.42) — unchanged for every dinosaur.
  `--view-creature` and the panel's add row cover both pools.
- Tests: both pools held to the playable-animal rules; every glacier island
  over 200 seeds is a legal mix; every species stands on the ground. 162.
- **Looked at**: the glacier island (tundra, snowy conifers, snowfields,
  grey haze) and portraits of all 14 mammals (`--shot --island glacier
  --view-creature NAME --bare`): the antlers, the sabres, the horns, the
  muskox and the wolves read. The mammoth's tusks and trunk were on the
  side facing away in its portrait — not yet seen.
- Known: antlers use the ivory horn material and may look too pale; a
  round-robin roll can give a "solitary" species two separate individuals
  and can give a rare species a big share; `--perception-test` failed once
  in four runs (rolled wind) — it passes on rerun, but find which placement.
- Every other self-test passes (behaviour, shoot, track, session, miss,
  climb).

Before that, **2026-12-07**, a long one. The three minimap loose ends and
every small item queued behind them landed, plus what Andrew asked for on the
day:

- **Minimap loose ends** (`e184382`). The obelisk pinned to the rim was looked
  at on screen and is right. A radar checkbox and a local-range slider
  (150–1500 m) are in the dev panel's Player section, saved on change; `M map`
  and `F2 radar` are on the HUD's controls line.
- **A carnivore shows its teeth** (`c2c389a`). Open lower jaw, 13 ivory teeth
  a side, a "mouth open" slider per species. `SpeciesShape` carries `gape`
  and `toothed`, so flipping temperament in the panel respawns the herd —
  intentional.
- **A lake does not save you** (`b4f17e9`). Predators after the hunter wade
  and swim into a lake and never step deeper into the sea.
  `steering::may_step` is the refusal; `--lake-test` proves both halves.
- **Two skin patterns** (`3485f10`), Andrew's request with two chameleon
  photographs: carnivores orange-red with a broken teal flank stripe,
  herbivores green with orange patches. `creatures/skin.rs`. Tubes went from
  6 sides to 12 to carry it. A thin light line shows where tail segments
  join (the end caps) — Andrew: fine for MVP.
- **Climbing makes noise** (`c4905e9`): 20 m on the trunk, silent on the
  perch, `PerceptionParams::climb_noise`.
- **Trees are cover, and the treed rule revised** (Andrew's three asks, one
  commit after `2aba9fe`):
  - `Trees::hides` in `world/foliage.rs` — a 16 m grid over every tree,
    tested after terrain in `sense_hunter`. The tree the hunter is in never
    hides them (`HunterSignals::in_tree`). Conifers got a drawn trunk, painted
    per vertex so it costs no entity. `--perception-test` now has six
    placements, two of them behind and beside a real tree.
  - Treed: waits **120 s**, then `Behaviour::leaving_tree` — walks away
    (`Withdraw` from the trunk) and **any sight, scent or sound brings it
    back**, after a 3 s `turn_away_seconds`. `--climb-test` proves it: the
    hunter shifts on the trunk, the Allosaurus hears and returns, gives up a
    second time, leaves. The test pins the wind from the east so scent does
    not decide it.
  - Carnivore skin brighter. **The real cause of the maroon** was the scale
    texture being stored `Rgba8UnormSrgb`: brightness multipliers decoded as
    colour, halving the hide. Now `Rgba8Unorm`, plus brighter colours and a
    narrower teal stripe (its blend into orange was brown).

**Then, the same day, the five open M3 items Andrew chose**, in his order:

- **The HUD per hunt type, and "any animal"** (`42b290a`).
  `session::island_lines` is the one rule: open hunt = `DANGER` and
  `harmless` species with counts; named hunt = the quarry plus `DANGER`;
  survival = `DANGER`. `Session::census` is the count everything reads. `Tab`
  cycles survival → named → any; `--hunt any`; a checkbox in the panel. Only a
  named quarry's capture is a trophy (`Session::trophies`).
  `--session-test` has a 2b leg for it.
- **Boulders and ferns as cover** (`87bee27`). `foliage::Cover` beside
  `Trees`, sharing one `Grid` type; the decision is
  `perception::cover_hides`. Boulders block as drawn (ellipsoids). **Ferns
  hide a crouched hunter only** — Andrew's choice — inside one or with one
  within 2 m in front. `HunterSignals::crouched`.
- **Hit regions and a blood trail** (`dd3e66a`). `weapons::Region`: head
  kills, body a round, leg or tail half (`limb_share`). A wound runs 60–120 m
  (`weapons::bolt`, `BOLT_SCORE` above the gunfire push) and bleeds:
  `tracking::Bleeding` lays `BloodDrop`s every 2.5 m, gone after 5 min.
- **Ballistics** (`e18b360`). `fire_rounds` → `InFlight` → `fly_rounds`
  stepping under gravity. Rifle 760 m/s zeroed at 100 m; dart 90 m/s zeroed
  at 30 m. `launch` and `holdover` are the maths; the panel prints holdover
  and flight time at four distances. `--shoot-test` holds over, leads, and
  counts darts *landed*.
- **Andrew's two answers on blood** (the last commit of the day):
  - **"Animals will bleed to death if wounded more than 75% of life.
    Otherwise, they stop bleeding."** `tracking::bleeds_out`; a mortal wound
    drains what is left over `bleed_out_seconds` (120 s), drips heavier, and
    the body counts as the hunter's kill, unclaimed so predators smell it.
    A second hit does not reset a mortal wound's clock.
  - **"Predators might follow blood trail if they haven't fed in the past 30
    minutes."** `Behaviour::since_fed` (rolled 0–60 min at spawn so some are
    hungry from the start), `Act::Trail` ("on a blood trail"),
    `tracking::follow_blood` / `next_drop`: smells a drop downwind within
    40 m × scent sensitivity, or any within 10 m once nose-down, and walks to
    the freshest. Never its own blood.
  - `--track-test` now runs five legs: tail shot, the trail (photographed to
    `userdata/screenshots/track.png`), body shot, a mortal wound bleeding out,
    and an unfed Allosaurus following the blood 67 m to the body.

**Picked up from there (2026-12-07).** Items 1–4 below were settled or built on
2026-12-11, item 5 re-run. Nothing Andrew asked for was outstanding; 111 tests, every
self-test passed, all pushed. Candidates, none chosen by Andrew yet:

1. **A puff of dirt where a miss lands.** With drop and travel time, a miss
   leaves no mark, so holdover cannot be learned by shooting. Readability.
2. **The dart's numbers.** At 90 m/s it is a metre low at 60 m and two-thirds
   of a second late; usable only inside ~50 m. Ask Andrew if that is the
   stalk he wants or too punishing.
3. **Whether the HUD should announce a bleed-out.** It does not (only the
   kills counter ticks up), so the trail is the only way to find the body.
4. **The trophy count feeding an armoury** is M5 (the lodge); a gun or dart
   model on screen is visual debt.
5. Re-run `cargo run --release -- --benchmark --igpu` — cover tests and the
   trail now run every frame; the A2000 benchmark passed with half the
   budget spare, the Intel UHD has not been re-measured today.

Before that, **2026-12-04**. Seven things landed, and with them **a hunt is
now playable from drop to departure**:

- **The corner minimap and the radar assist** (`86fc49d`), the last large
  piece of M3. Turns with the hunter, 600 m across, `M` for the whole island,
  `F2` for the radar (off by default, saved to `userdata/assists.ron`), which
  adds what each animal knows of you. **The obelisk is always on it**, a square
  beacon pinned to the rim when out of
  range — Andrew asked for that explicitly. See "The minimap" in section 3.
- **The session loop.** An obelisk at the drop zone calls a ship: survive 15 s,
  step into the tractor beam, extracted. Death ends the hunt with a summary,
  and `Enter` starts a new one. A trophy hunt names a random species; the
  reassignment messages; `F` to finish on a capture; survival ends when the
  last predator falls; swimming and the sea's 1-in-5. `--session-test`.
- **Weapons.** Semi-auto and double rifles for a survival hunt (pick one,
  locked), the tranquiliser for a trophy hunt, one round per click, head shots
  kill outright, the gunfire rule, darts, and bodies that stay down and draw
  predators. `--shoot-test`. See "Weapons" in section 3.
- **Herds scatter up to 500 m on an attack and regroup slowly** — the oldest
  unbuilt rule on the list. Verify with `cargo run -- --scatter-test`. See
  "The scatter on an attack" in section 3.
- **Rival carnivores fight or part, per Andrew 2026-12-04:** same species,
  seen or smelled within 50 m, 40% of pairs fight, 65% for T. rex and larger.
- **Tree climbing.** `E` to climb, nothing bites the perch, an Allosaurus
  waits and gives up, a Tyrannosaurus shakes you out. `--climb-test`.
- **Wounded animals fight back by size**, Andrew 2026-12-04: larger than a
  polar bear and it can *see* you, it comes; smaller, it runs.

Andrew also closed the last two open questions and the audio item that day:
the Stegosaurus being slower than a sprint **is correct**, and he has **heard
the audio** — footsteps, fading at the peaks as intended, and a Tyrannosaurus
calling.

Andrew's steer the same day, worth keeping in front of everything: **"perfection
is the enemy of progress. Game play is more important than aesthetics."** A
terrain edge case in the scatter (animals boxed into a bowl) was accepted and
recorded rather than chased.

**Then on 2026-12-04 the pick-up list was — all three done 2026-12-07:**

1. **Look at the obelisk pinned to the rim.** Not yet seen on screen: every
   screenshot so far had it within 300 m. Walk or noclip (`F8`) well away
   from the drop zone with `--radar`, `F12`, and check it sits on the map's
   edge pointing home.
2. **A radar checkbox in the dev panel**, calling `MapParams::save` on change.
   `panel_ui` is at Bevy's 16-parameter cap — put `MapParams` inside the
   existing `PlayerPanel` SystemParam bundle, do not add a parameter.
3. **`M map` and `F2 radar` on the HUD's controls line** (`hud.rs`). Both
   keys work; nothing tells the player they exist.

Then the small items that can go in anywhere — **also all done 2026-12-07**:
the carnivore's permanent toothed jaw (readability), predators following the
hunter into a lake, and climbing making some noise.

Previous session, **2026-12-03**, closed **M1 and M2**: the island, the dev
tuning panel, randomised volcanoes or lakes, lethal lava, four procedural
dinosaurs, wind, perception, behaviour and steering, and audio. M3 began the
same day with attacks, predation, feeding, carnivore fights and a mixed roster
of 3 Allosaurus, 1 Tyrannosaurus, 9 Stegosaurus and 5 Triceratops.

**The audio has been heard** (Andrew, 2026-12-04): footsteps, fading at the
peaks as intended, and a Tyrannosaurus call. Whether the synthesised sounds
are *good* is a polish question for later, not a blocker.

**Before touching perception or behaviour, run both self-tests** and read the
two notes in section 3 about what they caught: an inverted scent vector that
would have reversed the whole stalking mechanic, and a memory that never
expired. Neither was visible on screen or in a log.

```sh
cargo run -- --perception-test
cargo run -- --behaviour-test
```

Also settled on 2026-12-03: the wind field is **two independent gradients**
with the gale on the highest 15% of the map and shoreline cliffs excluded; the
benchmark judges a **30 fps average with no second below 24**; a trophy hunt
can target **"any animal"** with as many captures as the player likes; noise
has **four gait tiers** with `Shift` tapping to hurry and holding to run; and
there is an **animal radar** assist, off by default. Andrew closed every
remaining design question that day — items 18–33 in section 6.

---

## 1. Where things stand

Local commits on `main`:

| Commit | What |
|---|---|
| `ed6a56c` | Scaffold: Bevy 0.20 app, design record, licence policy |
| `61eb445` | M1: procedural island, plants, volcano, dev tooling |
| `3b2f62a` | Resume notes, line-ending normalisation |
| `933d870` | CLAUDE.md |
| `ebfddc2` | Dev tuning panel, rebuildable world, input ownership fix |
| `0629a6d` | 3 km island, randomised volcanoes, lethal lava, verified rosters |
| `f17b205` | Quality presets, saved settings, benchmark, near-field grass |
| `ee03c0c` | Crescent islands, broad ground colour variation |
| `772d077` | Record that visuals are a second pass, not a release gate |
| `0f11073` | 30 fps floor spec, lakes on volcano-free islands |
| `5712777` | Specify perception, the hunt loop, navigation and creature assets |
| `47dc514` | Scent range scales with wind speed |
| `f675823` | Wind speed from terrain, fixed direction, wind masks sound |
| `3247503` | Hunt types, populations and end conditions |
| `cc79001` | Weapon rules per hunt type, herds, and trophy reassignment |
| `6a5a8be` | Unlimited ammo, gunshot attention, wounded animals, silent darts |
| `ab1de56` | Gunfire scatters prey, wounded animals tire after a minute |
| `564d6da` | Trophy hunters have no lethal weapon; evasion is the answer |
| `a4b0ac6` | M2: a procedural Allosaurus that walks the island |
| `17e1e37` | Resume notes for the formatting question and wind |
| `e88afee` | Format the whole repo with rustfmt — mechanical, no behaviour |
| `094e42f` | Unblock rustfmt on the dev panel; name the landmark honestly |
| `f0bc0ac` | Wind: a rolled direction, and a speed read off the terrain |
| `588c95a` | Measured distance-transform cost in place of a guessed one |
| `c174dfe` | Two wind gradients; frame-rate rule about stalls, not hitches |
| `5ac4e26` | Record the design answers: every open question closed |
| `f8a9f8b` | Trophies count without being worth points; the sea rolls once |
| `3f29e5c` | Perception: the three senses, and the self-test that found them inverted |
| `cf5e612` | "Any animal" pays nothing; the benchmark names its monitor |
| `e20a55f` | An animal radar, off by default, showing what the animals know |
| `151e2a0` | Four gait tiers for noise, via a squared speed term |
| `1d470cb` | The hurry gait; shipped UI is Bevy UI, egui stays dev-only |
| `9e27c95` | Behaviour and steering: the animals act on what they know |
| `e6aeb72` | Audio, synthesised in code — and M2 is complete |
| `3d647a1` | Wind takes sound away rather than adding it; animal footfalls |
| `3832499` | The wind has no sound at all; it only takes sound away |
| `79236b9` | Attacks: close, warn, charge, bite — and death means something |
| `159c7e9` | Predation, grazing and carcasses; the wounded rule |
| `55fe462` | Correct the test count and log the attack and predation commits |
| `5fbafd3` | Two species on one island: Species becomes a per-animal component |
| `3f52e90` | A mixed roster of four dinosaurs; a list instead of a pair |
| `875dfa3` | Log the two-species and mixed-roster commits in the resume table |
| `2a89878` | Carnivores fight and prey on each other, over one shared health pool |
| `b22beea` | Log the carnivore-combat commit and set tomorrow's breakpoint |
| `fd8a60d` | Herds scatter up to 500 m on an attack and regroup slowly; `--scatter-test` |
| `78188be` | Rivals fight or part: 40% of pairs, 65% for T. rex and larger, within 50 m |
| `377ac2e` | Record the attack scatter and the rival-fight rule |
| `fc6b25b` | Tree climbing; wounded animals fight back by size, on sight |
| `dd9cf75` | Record tree climbing, the wounded rule, and Andrew's answers |
| `70206b5` | Weapons: two rifles, the tranquiliser, gunfire, head shots, bodies |
| `6706ef2` | Record the weapons as built |
| `19381a1` | Double rifle and tranquiliser: 4 s to reload a pair |
| `027df81` | The session loop: obelisk and ship, death ends the hunt, quarry, the sea |
| `428cf2b` | Record the session loop as built |
| `86fc49d` | Minimap: turns with the hunter, `M` island view, `F2` radar, obelisk beacon |
| `e184382` | Radar checkbox and map range in the dev panel; `M map` `F2 radar` on the HUD |
| `c2c389a` | A carnivore shows its teeth: open jaw, ivory teeth, "mouth open" slider |
| `b4f17e9` | A lake does not save you: predators wade and swim in, never the sea; `--lake-test` |
| `3485f10` | Two skins: orange-red with a teal stripe, green with orange patches |
| `c4905e9` | Climbing makes noise: 20 m on the trunk, silent on the perch |
| `2aba9fe` | Record the 2026-12-07 session so far |
| `0058f98` | Trees are cover; a treed carnivore leaves after 2 min and comes back; brighter skin |
| `42b290a` | The HUD per hunt type, and an "any animal" trophy hunt that pays nothing |
| `87bee27` | Boulders are cover as drawn; ferns hide a crouched hunter |
| `dd3e66a` | Hit regions and a blood trail; `--track-test` |
| `e18b360` | Ballistics: rounds fall and take time from a zeroed sight |
| `50f6b22` | Bleeding out past 75%, and hungry predators following blood |
| `b1db94d` | A puff where a miss lands, the gun on screen, a 120 m/s dart; `--miss-test` |
| `f64df8e` | A hit thumps back and throws blood mist; reloads are heard part by part |
| `5071f4c` | Terrain skirts sized per chunk close the cracks between LOD levels |
| `5bf1aa4` | Procedural ground detail per surface, splat-mapped from the heightfield |
| `e3b063a` | A gradient sky dome with the fog matched to it; `--shot` waits 4 s for pipelines |
| `14ec9b3` | Eight more island species with ornaments, herds and packs, a mix rolled per island |
| `7e012da` | A glacier island biome; mammal ornaments and a fur skin; outward end caps |
| `a2d1fff` | Fourteen period-correct Ice Age mammals for the glacier island |

`git remote` is set to
`https://github.com/Andrew-Maki/Rustivores_MegaPack.git` and the repo is
**public**, at Andrew's instruction on 2026-12-02. That supersedes the earlier
"nothing is pushed until all three settings play" decision, which is still
recorded in DESIGN.md's locked decisions with the date it changed. Commit
locally freely; **ask before pushing**. Pushed through `f8a9f8b` on 2026-12-03
and through the minimap and these notes on 2026-12-04, and twice on
2026-12-07 (through `0058f98`, then everything to the end of the day), and at
the end of 2026-12-11 (through `a2d1fff`), all at Andrew's go-ahead.

**`cargo fmt --check` is now part of the routine**, decided 2026-12-03: the
whole repo was reformatted once in `e88afee` and the check is clean. Run it
alongside `cargo clippy --all-targets`, which stays at zero warnings. Do not
hand-format against rustfmt; it wins, including on import order inside braces
(`{hash_grid, hash3}`, version-sorted).

**A trap worth knowing, because `fmt --check` passing does not mean a file is
formatted.** rustfmt abandons an *entire expression* it cannot fit rather than
formatting part of it, and reports success. `panel_ui` in `devpanel.rs` is one
enormous `egui::Window::new(..).show(..)` chain containing a 104-column string
literal, and that single line suppressed formatting for the whole function
through `e88afee` — which reported itself clean. The giveaway was slider lines
sitting at four different indentations. Wrapping the string let rustfmt finish
(`094e42f`). If a file looks unformatted after a clean `fmt --check`, look for
one over-long line inside a large expression rather than doubting the check.

### Verify it still works

```sh
cd C:\tools\rustivores
cargo run
```

Expect a window, a green 3 km island with palms and conifers, 60–70 fps, and
an NVIDIA RTX A2000 adapter line in the HUD. The island builds in **260–380 ms**
— 576 chunks, around 20,000 foliage entities and the distance-to-coast field,
of which the distance transform is a measured 11.8 ms. The recorded figure was
~220 ms before today, and the spread between runs of the same seed is wider
than the difference, so do not read a regression into it without measuring
repeatedly; see the DisplayLink note above for the state this machine is in.
Rebuilds of our own code take ~15 s; Bevy itself is cached. `cargo test` runs
**162** tests as of the end of 2026-12-11 (118 earlier that day, 111 at the
end of 2026-12-07). The day's additions cover:
- hits and reloads;
- LOD skirts, ground layers and the sky matching the fog;
- ornaments, the per-island roll and every species standing up;
- the glacier's ground and its look.

Earlier that day: the puff and splash, a round stopping at the water's
surface, and the gun's pose. Before them: teeth and gape, a
wading predator taking the lake and never the sea, the skin texture and the
carnivore's stripe, a climb being heard, trees, boulders and ferns hiding the
hunter, what each hunt's HUD shows, `Tab`'s cycle, where a round goes in,
rounds falling from a zeroed sight, the blood trail's spacing and lie, the
75% bleed-out line, and a predator walking a trail. The breakdown below is as of
2026-12-04, when there were 96 —
the two newest then on the minimap's compass and its water colour —
9 on island generation and its coast field, 13 on the creature's
anatomy, proportions, stance, bite scale and the roster's playability, 8 on
wind, 8 on perception, 25 on behaviour, predation, carnivore fights, rival
noticing, the attack scatter, the wounded rule, the tree and gunfire, 5 on
steering, 6 on the player's gaits and climbing, 4 on weapons, 2 on the session,
7 on synthesised audio and the mix, and 4 on how the benchmark decides a run
passed.

The HUD's third and fourth lines are the player's exposure: wind speed where
they are standing, the bearing it blows from, which zone that is, how far their
scent carries, and how far the noise of moving reaches. Walk uphill or towards
the sea and watch the wind line change; crouch and watch the noise line read
`SILENT`. Those readouts *are* the mechanic, so if they never move something is
wrong.

Six Allosaurus walk the island, placed away from the drop zone, so you will
have to go and find one. `--view-creature --bare` is the fast way to look at
one deliberately.

Controls: `WASD` move, `Shift` tap-to-hurry / hold-to-run, `Ctrl` crouch, `Space` jump,
`E` climb a tree / climb down / call the ship at the obelisk, left mouse fire,
`R` reload, `F` finish the hunt after capturing the quarry, `Enter` a new hunt
after one ends, `M` minimap local / whole island, `F2` radar assist on/off,
`Tab` swap hunt type (dev only), `F8` noclip flight, `F1` dev panel, `F12`
screenshot, `Esc` release mouse.
With the panel open, **right-drag to look** — see Input ownership below.

```sh
cargo run -- --shot            # screenshot to userdata/screenshots/auto.png, then exits
cargo run -- --view-volcano    # airborne, overlooking the volcano
cargo run -- --aerial          # the whole island from above, fog pushed back
cargo run -- --dev-panel       # start with the tuning panel open
cargo run -- --regen-test      # regenerate the island 3× with shots, then exits
cargo run -- --lava-test       # stand in the crater and verify lava kills
cargo run -- --seed 2          # pin a specific island (2 and 3 have no volcano)
cargo run -- --seed 3          # a crescent island; 9, 14 and 15 are too
cargo run -- --shot --view-lake # the lake on a volcano-free island (2, 3, 6, 11, 12)
cargo run -- --benchmark       # fly a fixed path, report frame times, then exits
cargo run -- --igpu            # force the Intel UHD, to test the 30 fps floor spec
cargo run -- --quality low     # force a preset, ignoring the save file
cargo run -- --shot --view-creature --bare       # side-on portrait of one animal
cargo run -- --shot --view-creature steg --bare  # ... of a named species
cargo run -- --creatures 25    # scale the whole roster to 25, for benchmarking
cargo run -- --wind 225        # pin the wind, which is otherwise rolled per run
cargo run -- --shot --dev-panel --seed 3   # the wind map over a crescent island
cargo run -- --perception-test  # prove the three senses still work, then exit
cargo run -- --behaviour-test   # prove predators close and prey leaves, then exit
cargo run -- --attack-test     # close, warn, charge, bite, until dead
cargo run -- --predation-test  # the kill loop: carnivores against the herd
cargo run -- --clash-test      # carnivores against each other: fights, retreat, rank
cargo run -- --scatter-test    # an attack in a herd: scatter, wait, drift home
cargo run -- --climb-test      # up a tree: an Allosaurus gives up, a T. rex shakes you out
cargo run -- --lake-test       # seed 2: an Allosaurus swims the lake after you, never the sea
cargo run -- --shoot-test      # every weapon rule in turn; add --bare to see the bodies
cargo run -- --track-test      # tail shot (blood mist, a hit heard), trail, body shot, a bleed-out, a predator on the blood
cargo run -- --session-test    # every ending: cleared, quarry rules, the sea, extraction
cargo run -- --miss-test       # misses into dirt, far dirt and the sea leave a puff; the reload pose
cargo run -- --lava-test       # stand in the crater: lava kills and ends the hunt
cargo run -- --hunt trophy     # start with the tranquiliser rather than a rifle
cargo run -- --hunt any        # a trophy hunt for "any animal": whole roster on the HUD
cargo run -- --rifle double    # the double rifle for a survival hunt
cargo run -- --shot --radar    # radar assist on for this run only, not saved
cargo run -- --shot --view-volcano --map island  # start in the whole-island map
```

`--shot --view-volcano --map island` is the check that **the map turns the
right way**: the camera faces the volcano, so the volcano must be straight up
from the hunter's marker. A mirrored rotation looks entirely plausible from
anywhere else.

`--perception-test` is the `--lava-test` of perception: it stands the hunter
upwind, downwind, in front of and behind one animal and reports PASS or FAIL
per placement with the geometry that produced it. A screenshot of an animal and
a hunter says nothing about whether the animal *knows*, which is exactly how
the inverted scent bug survived its first screenshot.

`--wind <degrees>` exists because the wind bearing is the one value in the game
deliberately *not* derived from the island seed, so `--seed 2` alone is not a
reproducible situation. `--seed 2 --wind 90` is.

`--benchmark` now judges a **30 fps average with no second below 24**, not a
missed-frame count — see section 5.

`--view-creature` stands side-on to the animal on the flattest ground it could
find, 15 m out, on the sun-facing side — a front-lit silhouette is the only
view in which a wrong joint is obvious. `--bare` strips foliage and grass,
because an animal standing in long grass hides exactly the bugs you are
looking for: the first pass shipped with its forelimbs buried inside its own
torso and a screenshot under a palm did not show it.

It takes an optional species name — `--view-creature steg` — matched as a
case-insensitive substring. Needed from the moment two species shared an
island: fourteen Stegosaurus against four Allosaurus means the flattest-ground
rule mostly picks a Stegosaurus, so checking the carnivore meant re-rolling
seeds until one turned up.

**It also follows its subject rather than latching a position**, which is a
bug worth knowing about because of how it reads. The first version aimed the
camera once, at the first frame the herd existed — and the herd is respawned
wholesale when the island finishes building, and animals walk. The result was
a log line saying "a Stegosaurus at 15 m" over a picture of a speck a hundred
metres away, which looks exactly like a broken camera transform and is a stale
target. If a dev view ever disagrees with its own log, suspect this shape of
bug first.

`--benchmark --igpu` is the floor-spec check, and it should report **holds 60
fps in play**. Judge it by the `missed` column, never the average: Windows
composites windowed apps, so the average sits near 60 whatever happens. The
airborne phase is marked `[stress]` and excluded from the verdict, being a
vantage the player cannot reach on foot.

`--shot --view-volcano` together is the fastest way to eyeball a terrain or
lighting change without flying there by hand; `--shot --aerial` is the one for
judging terrain shape and coastline.

**Two rules these flags exist to enforce, both learned the hard way:**

1. **`--shot` exits on its own.** It used to leave the window open forever,
   turning an "automated" check into a babysitting job — twelve minutes of one
   session went to watching an idle window.
2. **Unattended runs (`--shot`, `--regen-test`, `--lava-test`) never take the
   mouse or the keyboard focus.** They skip the cursor grab and spawn the
   window unfocused. Before that, every automated run locked the pointer away
   from whatever the human was doing until the process exited.

---

## 2. Environment gotchas that will waste your morning

**All TLS fails by default on this machine.** The network blocks certificate
revocation endpoints, so Windows schannel rejects every handshake with
`CRYPT_E_NO_REVOCATION_CHECK` and cargo cannot reach crates.io at all. Fixed
by `[http] check-revoke = false` in `~/.cargo/config.toml` — already in
place. If a build suddenly fails on network, check that file still exists.
For `curl`, pass `--ssl-no-revoke`.

**Hybrid graphics.** The laptop has an RTX A2000 (4 GB) *and* an Intel UHD
iGPU, with DisplayLink USB displays attached. Bevy picks the A2000 unaided,
but it can fall back on battery or when the window sits on a DisplayLink
screen — and a DisplayLink output cannot be driven by the discrete GPU at
all. **This is why the HUD prints the adapter name.** Before trusting any
frame-rate measurement, read that line, and test on the internal or a
directly-connected display.

**This bit on 2026-12-03, and it is now proven rather than suspected.** The
same binary, on the same reported adapter, measured both of these within an
hour:

| | avg fps | late frames |
|---|---|---|
| First runs | 35.7 | 11.1% — verdict FAILED |
| Later run | 60.0 | 0.0% — verdict passed, ≥50% budget spare |

Nothing in the game changed between them; `git stash`-ing the session's work
and benchmarking the previous commit gave the same failure, 9.6%, so it was
never a code regression. The machine was on AC power (96%) throughout and the
adapter line read Intel UHD as asked **both times**.
`Get-CimInstance Win32_VideoController` showed an active DisplayLink display at
exactly the benchmark's 1920×1080 while the Intel UHD drove the internal panel
at 2560×1600, so the window opened on the DisplayLink output for the bad runs.

**So the adapter line was not enough, and the benchmark now prints the
monitor too.** Built the same day:

```
Benchmark — 1920x1080 Immediate, Intel(R) UHD Graphics (IntegratedGpu)
Displayed on: \\.\DISPLAY1 2560x1600 @60Hz, primary
```

**That second line is the one to check first.** Andrew, 2026-12-03: the window
should be on "internal display 1 on the intel uhd graphics", which is
`\\.\DISPLAY1` at 2560x1600 — so the run above is measuring the right machine.
Anything else on that line and the numbers below it are measuring a
DisplayLink output, whatever the adapter says. Note the window renders at
1920x1080 inside a 2560x1600 monitor, which is correct and is the point: the
floor spec is written at 1080p.

The trap is self-diagnosing now, but the habit still pays: if a run comes back
much worse than the last one, re-run it before believing it. That cost two
minutes and turned a "regression" into nothing.

**Bevy 0.20 postdates the assistant's knowledge cutoff.** Do not trust recall
of its API. Read the real source at
`~/.cargo/registry/src/index.crates.io-*/bevy_*-0.20.1/src/`. Confirmed by
reading the source rather than guessing: `AmbientLight` is a component with
`GlobalAmbientLight` as the resource; `CursorOptions` split out of `Window`;
`CascadeShadowConfigBuilder` moved to `bevy::light`; `TextFont::font_size`
takes a `FontSize` enum; `DirectionalLight` uses `shadow_maps_enabled`;
buffered events are **messages** now (`MessageWriter<AppExit>`,
`.write(..)`); `Single<'w, 's, D, F>` takes two lifetimes; `ApplyDeferred` is
a system you can order against.

**egui versions that work with Bevy 0.20:** `bevy_egui` 0.43 and
`bevy-inspector-egui` 0.38, which bring in `egui` 0.36. UI systems go in the
`EguiPrimaryContextPass` schedule, not `Update`, and may return `Result` so
`contexts.ctx_mut()?` works.

**Verify build success by exit code, not by eye.** `cargo build | tail` gives
you `tail`'s exit code, which is always 0. Use `${PIPESTATUS[0]}`.

---

## 3. What exists

```
src/
  main.rs              app + plugin registration
  util.rs              position hashing (deterministic variation)
  devpanel.rs          F1 tuning panel: a slider for every tunable
  devtools.rs          screenshots, benchmark, self-driving verification flags
  settings.rs          quality presets, adapter auto-detection, RON persistence
  hud.rs               fps / adapter / position / surface / wind / noise readout
  map.rs               corner minimap, the whole-island view, the radar assist
  session.rs           the hunt: obelisk and ship, endings, quarry, the sea
  weapons.rs           rifles, the tranquiliser, hit-testing, gunfire
  impact.rs            the puff of dirt or splash where a miss lands
  viewmodel.rs         the gun held on screen: kick, reload, sway
  audio/
    mod.rs             the mix; wind muffles everything and makes no sound,
                       the player's footfalls, the animals' feet and voices
    synth.rs           sounds generated in code: surf, footfalls, a growl
  perception.rs        the three senses: what the hunter emits, what each animal
                       knows, scent plumes, terrain line of sight
  player/mod.rs        first-person controller, heightfield collision, noclip,
                       UiFocus (what the UI has taken), PlayerVitals, lava burns
  creatures/
    mod.rs             Species as a per-animal component, the two populations,
                       the skeleton as data, herd maintenance, placement,
                       joint animation
    behaviour.rs       named states scored over perception: stalk, investigate,
                       flee, withdraw, hold a territory
    steering.rs        the scored fan of candidate headings; the one seam a
                       navmesh would replace
    body.rs            procedural body parts: tapered tubes, torso, neck, skull
                       and jaw, tail segments, limbs, feet; the ornaments
                       (horns, crests, sails, plates, tusks, antlers, humps...)
    skin.rs            scale and fur textures, the three painted patterns
  world/
    mod.rs             build_world: the one place the island is generated
    heightfield.rs     THE source of truth: island generation, volcano, lake
                       carving, surface classification (and the Biome),
                       distance to coast, drop-zone finding
    wind.rs            the compass, the session's rolled bearing, the speed
                       field read off altitude and coast distance, scent range
    terrain.rs         chunked meshing, 4 LODs with skirts, DropZone resource
    ground.rs/.wesl    procedural detail layers per surface, the splat map,
                       the terrain's WESL material extension
    plants.rs          procedural meshes: MeshBuilder, palm, fern, conifer,
                       snowy conifer, grass tuft
    foliage.rs         scatter rules and placement (trees, ferns, boulders)
    grass.rs           near-field grass: a tuft patch that follows the camera
    volcano.rs         crater lava, flow tracing, emissive animation, LavaHazard
    sky.rs             sun, ambient, fog, the sky dome, the per-biome look
    water.rs           sea plane
```

**The architectural rule worth preserving:** `heightfield.rs` is the single
authority on where the ground is. Terrain meshing, player collision, foliage
placement, volcano siting and (later) creature navigation and the minimap all
read it. Nothing re-derives terrain independently. This is what prevents chunk
seams, players falling through the world, and trees floating.

### How the world gets built, after this session

Generation used to be spread across `Startup` and `PostStartup` in three
plugins, each waiting on the previous one's command flush. It is now a single
system, `world::build_world`, registered in both `Startup` and `Update`
(behind `WorldRebuild::requested`). It generates the heightfield, picks the
drop zone, then calls plain functions in `terrain`, `foliage` and `volcano` in
dependency order, all inside one system body. Consequences worth knowing:

- `Heightfield` and `DropZone` are ordinary resources with `Default`, updated
  in place. No consumer needs `Option<Res<..>>`, and a rebuild is visible to
  everything immediately, with no flush hazard.
- Everything generated carries the `WorldEntity` marker. A rebuild despawns
  all of them first. **Anything you spawn from terrain data must carry it**
  or it will survive as a ghost of the previous island.
- A full rebuild — 22,000-odd entities cleared, 576 chunks remeshed at 4 LODs,
  forest rescattered, lava re-traced — takes **~200 ms** at 3 km. Cheap enough
  that the panel can regenerate on slider release.

### Live versus structural parameters

The panel distinguishes the two, and so should any new tunable:

- **Live:** `SkyParams`, `PlayerParams`, and lava glow/scroll/light. Read every
  frame, or applied by a `resource_changed` system. The slider moves the game.
- **Structural:** `TerrainParams` (including `VolcanoParams`, `LakeParams`, the island
  outline and the bay), `FoliageParams`, and the lava flow's geometry. Baked
  into meshes, so they need a rebuild. `WorldRebuild::built_from` records what
  the island on screen was generated from, which is how the panel knows to
  mark the regenerate button.
- **`GrassParams` is live despite being a scatter,** because the patch is
  rebuilt around the camera continuously anyway. Changing spacing or tuft
  height drops the whole patch and regrows it; the other sliders take effect
  as cells come into range.

### Wind, and what it deliberately is not yet

Built 2026-12-03. `src/world/wind.rs` plus a second grid in `heightfield.rs`.
Rules and chosen numbers are in DESIGN.md under "The wind field, as built";
what matters for picking the work up:

- **`Wind` is the rolled bearing and nothing else** — runtime state, not a
  tunable, and **not saved to `settings.ron`**, because a persisted wind
  direction defeats the point of rolling one. `WindParams` is the numbers and
  *is* saved.
- **`Wind::flow()` is the direction scent travels**, the opposite of the
  bearing the wind is named for. A sign error there inverts the central island
  mechanic while everything still looks plausible, so there is a test on it.
- **`compass_heading` is the project's only compass.** North is +Z, east is +X,
  bearing is degrees clockwise from north, `(sin, cos)` in world (x, z) — the
  mapping the sun already used. Do not restate it anywhere; the creature pass
  lost an hour to exactly this kind of duplicated convention.
- **Two independent gradients, whichever is stronger.** Distance to water
  alone drives the shore wind, 1 → 5 m/s, with **elevation no factor in it**;
  altitude alone drives the mountain wind, 1 → 20 m/s. The mountain term is
  switched off across the same shoreline strip, which is what makes **a
  clifftop above the surf a shore and not a gale** — Andrew's rule, and the
  reverse of the first version. There is a test on it, because nothing on
  screen would look wrong if it broke; the player would just quietly be
  broadcasting scent 175 m up and down every coast.
- **"High ground" is a share of the island, not an altitude.** The heightfield
  keeps a 2 m histogram of its own land altitudes, and
  `top_land_altitude(0.15)` resolves "the top 15% of the land" to whatever
  that is on this seed — 160 m on the default island, 144 m on a crescent.
  The first version set the band in metres and meant nothing on the second
  island it saw. **Prefer this shape for anything similar**: it is the same
  trap as the metre-based distances in section 4, item 10.
- **Coast distance is a chamfer distance transform**, two sweeps over the
  768² grid at build time (measured at 11.8 ms), computed *after* the lake is
  dug so a lake shore and a crescent's bay count as coast. Both sweeps are
  needed — the forward one
  alone only sees water up and to the left, which would report every
  west-facing beach as deep inland. There is a test for that, too.
- **The dev panel's wind map is a cached texture, not drawn each frame.** The
  first version painted 4096 coloured rectangles per frame and cost **30 fps**
  with the section open, which would have made the panel's own fps readout lie.
  It is rebuilt only when the wind numbers or the terrain params change.
- **Not built, on purpose: sound masking.** That a strong wind covers the
  player's noise is settled; the curve is not (section 6, question 4), and
  guessing one would have pre-empted the question. Nothing reads the wind yet
  except the HUD and the panel — no animal perceives anything.

### Perception, and the bug that proves why it has a self-test

Built 2026-12-03. `src/perception.rs`, detection only — nothing reacts to a
detection yet.

- **`HunterSignals` is computed once a frame and read by everything.** The HUD
  displays the same numbers the animals use, which is the only way a readout
  cannot drift from the simulation.
- **`Senses` keeps the three senses apart** rather than collapsing them into
  one "alerted" flag, because the rules distinguish them: a wounded animal
  fights only while it can **see or smell** you, and hearing alone is what
  makes something investigate. `Senses::can_place_hunter` is that rule.
- **`--perception-test` is the verification**, and it is not optional. It
  stands the hunter in four positions around one animal — downwind, upwind,
  in front, behind — and judges each against a stated expectation. Run it over
  a few seeds.

**Read this before touching the scent rule.** The first implementation had the
vector backwards: it tested the direction from *animal to hunter* against the
wind, so animals smelled everything upwind of them and the central mechanic of
the islands was inverted. Nothing looked wrong — the animals detected things,
just the wrong half of the map. **A unit test asserting the correct geometry
passed against it**, because the test did the arithmetic itself instead of
calling the code. `--perception-test` caught it on the first run.

The fix was structural, not just a sign flip: the rule is now
`perception::scent_reaches`, one pure function that both the simulation and the
test call. **If you find yourself re-deriving a geometric rule inside a test,
that test cannot catch the bug you are worried about.**

### Behaviour and steering, and two bugs they turned up

Built 2026-12-03, immediately after perception. Rules and rationale in
DESIGN.md, "Behaviour, as built"; what matters for picking it up:

- **`--behaviour-test` is the verification.** Four situations against one
  animal — predator with and without the hunter in sight, then the *same
  animal flipped to prey* for both. It flips `CreatureParams::temperament`
  mid-run, which is the only way to exercise the prey rules while the
  Allosaurus is the only species.
- **Steering is one function.** `steering::steer` takes a `Goal` and returns a
  heading. Do not reach around it; when compounds need a navmesh this is the
  seam.
- **Scores are constants, not sliders, and that is deliberate.** Their
  *ordering* is the design — a carnivore at 90 m outranks a human at 30 — and
  a slider on each would invite tuning the thing that should not move. The
  distances and radii they compare are all sliders.

**Two bugs this work exposed, both of the invisible kind:**

1. **`PerceptionParams::memory_seconds` was not wired to anything.** `Senses::
   last_known` was set on detection and never cleared, so the first animal to
   smell the player would walk to that spot for the rest of the session — and
   with nothing else to search towards, a stale memory is indistinguishable
   from a fresh one. The island would slowly fill with predators converging on
   a place the player left ten minutes ago. It now expires.
2. **The herd respawned on *any* `CreatureParams` change.** Harmless when the
   struct held only dimensions; adding senses and temperament to it meant
   nudging a sight-range slider teleported all 25 animals to fresh positions.
   `CreatureParams::herd_shape` is now the subset that is actually baked into
   meshes, and only that triggers a rebuild — the same live-versus-structural
   split the world params already make, one level down. `--behaviour-test`
   found it by losing the animal it was testing the moment it flipped the
   temperament.

### Predation, and three ways I got Andrew's rule wrong

Built 2026-12-03. The rule: "a carnivore could kill a herbivore if it was
unaware of the carnivore and the predator could overtake it. Or if it was
wounded and unable to get away." Simple to read, and it took four runs of
`--predation-test` to actually produce a kill. **Read this before touching
any of these numbers**, because each failure looked like working code.

1. **A grazing animal still scattered at the full 100 m**, so being head-down
   never made it unaware and no unwounded animal was ever catchable.
   `grazing_alertness` is the fix: head down, it notices at a tenth of that.
2. **Unawareness was tested at the moment of contact.** By then every
   ambushed animal is sprinting and alert, so the check could never pass —
   "could overtake it" only means anything if the prey is *running*. So
   unawareness is tested when the predator commits and `ambushed_for` carries
   it through the chase.
3. **Predators stalked their prey at 2.3 m/s.** An alert herbivore bolts at
   100 m, so the predator has to cross most of that *inside* a twelve-second
   graze — forty seconds at a stalk, nine at a charge. It **runs at prey and
   creeps at people**, which is also the right behaviour: a human's attention
   is the thing being managed, a herbivore's head start is not.

The symptom of all three was identical and misleading: predators trailing
1.1 m behind prey indefinitely, which reads as a broken strike rule. What
found it was adding a periodic activity tally and a closest-pair distance to
the test — two runs were wasted theorising first.

**The loop now runs**: hunt, pounce, kill, carcass, feed, and the carcass
outlasting several visits. A carcass is deliberately longer-lived than the
70 s test window, so the test checks kills and feeding rather than a carcass
being finished.

`--prey-share` and its panel slider are **gone**, replaced the same day by two
real species — see below. They existed only because with one animal there was
nowhere for a herbivore to differ from a carnivore.

### Carnivores against carnivores, and the three bugs `--clash-test` found

Built 2026-12-03 from Andrew's six rules — cross-species predation, same-species
fights, break off at half health, never break off from the hunter, run down if
seen, cannibalism. Rationale in DESIGN.md, "Carnivores against carnivores".
What matters for picking it up:

**Animals have health now**, in `Health`, and it is **one pool shared with the
player's weapons**: `Species::max_health()` is DESIGN.md's hits-to-down table
times `LETHAL_ROUND`. So a bite and a bullet take off the same points. Do not
give animal combat its own scale — the shared pool is the feature, and it is
what makes finding two carnivores fighting an opportunity.

**Predation kills; a fight does damage.** That asymmetry is load-bearing in
both directions and is easy to "tidy up" into one mechanism. Predation has to
stay decisive or the feeding loop never starts; fights have to be survivable or
the island strips itself of predators. Size decides which: own species, or
another within `bully_margin` of your length, is a fight.

**Run it with `--clash-test`**, which gathers two Tyrannosaurus and two
Allosaurus with no herbivores to distract them. A good run reads: the rexes
close to a metre, trade down to ~50%, break off and separate to 100 m+. It
found three bugs, all of which looked like working code:

1. **Nothing fought.** Two matched carnivores twenty metres apart had no reason
   to close — the pecking order only covered *bigger* animals, so a fight was
   unreachable and the test reported two Tyrannosaurus standing around idle.
   A fight needs a *motive*; that is `rival_notice` and the squaring-up rule.
2. **They charged forever and never connected.** Distance oscillated 21 → 9 →
   22 m for a full minute with no bite. Two animals closing at 11 m/s each have
   a turn circle far wider than the four metres one needs to reach the other,
   so they orbit. **A stationary player is easy to hit; another charging animal
   is not.** Fixed two ways, both independently right: they slow to a stalk
   inside the commit distance, and reach between two animals now allows for the
   quarry's own bulk (`BODY_ALLOWANCE`) because these are *hip* positions and
   two 12.5 m animals nine metres apart are already nose to nose.
3. **They fought to the death.** 84, 68, 52, 36, 20, 4, dead — the retreat was
   scored *below* the cornered stand, so both animals were facing the
   Tyrannosaurus bearing down on them while the animal actually killing them
   chewed away. The retreat now outranks it.

All three were invisible in a position log and obvious in a health one. The
periodic report prints health **and distance to the nearest of the same
species** for exactly that reason.

**The scoring order is the design**, and it is where this will break next:

| Score | Act |
|---|---|
| 9.0 | charge the hunter, warning given |
| 8.5 | wounded, and the hunter is placeable — **never breaks off** |
| 8.0 | hurt below `retreat_health`, break off from an animal |
| 7.8 | cornered or in a pack, stand and fight something bigger |
| 7.5 | flee something bigger (the pecking order) |
| 7.0 | herbivore scatters from a carnivore |
| 4.5 | square up to an equal |
| 2.5 | hunt the herd |

**Rivals, as of 2026-12-04:** squaring up (4.5) only happens once the two
have **seen or smelled each other within 50 m** (`Neighbour::noticed`, via
perception's own cone / line-of-sight / plume functions), and then only if
`pair_fights` says this pair is the fighting sort — 40%, or 65% when both are
≥ 12 m. `--clash-test` forces both shares to 1.0, because it tests what a
fight does, not how often one starts. If clash-test ever reports nothing
fighting, check that override first.

### The scatter on an attack, and what `--scatter-test` found

Built 2026-12-04; rules in DESIGN.md, "Prey behaviour around predators — as
built". The shape: an `Attack` **message** (pounce, kill, fight bite, bite on
the hunter) → `raise_the_alarm` puts every herbivore within 200 m into
`Scatter::Running` → `Wary` → `Regrouping` → `Settled`. `Scatter::advance` is
a pure function and carries the whole cycle; read it first.

- **Scored 6.8**: above the hunter in sight, below a carnivore within 100 m,
  so a fleeing animal swerves round the next predator rather than through it.
- **While running or waiting, the idle goal's home is "here".** Otherwise
  `Goal::Hold` quietly tows a scattered animal straight back to the kill.
- **`--scatter-test` is herbivores only with a staged attack**, settle cut to
  8 s. `--predation-test` now also reports that real attacks scatter things.
- **What it found:** four Stegosaurus in a bowl on the default seed sprinting
  along the rim for the full 90 s cap, every way out too steep. Now a stalled
  animal tries `steering::escape_waypoint` (rays over walkable ground) and,
  failing that, stops. They still stop at ~80 m on that seed — accepted, per
  Andrew's "perfection is the enemy of progress". The test judges "nobody ran
  out the clock on the spot", and only *reports* who fell short of their
  rolled distance.
- **Also fixed:** a committed flight used to run from the hunter's last known
  position rather than from what it fled (`Behaviour::fled_from`).

### Up a tree

Built 2026-12-04; rules and numbers in DESIGN.md, "Climbing a tree — as
built". What matters for picking it up:

- **`player/climb.rs` owns the player while climbing.** `Climb::advance` is
  the pure state machine (Ground → Climbing → Perched → Descending) and is
  where to start. `movement` stands down whenever `Climb::holds_the_player()`,
  which includes lying stunned after a fall.
- **Trees are a `Trees` resource built at scatter time**, plus a `Tree`
  component on each trunk. **A palm's crown is now a child of its trunk** so
  the shake sways the whole tree; a screenshot confirmed crowns still sit on
  trunks.
- **`HunterSignals::treed`** is how the animals know. `strike_the_hunter`
  returns early on it; `choose` scores `Act::Besiege` (9.5) at the trunk.
- **Losing interest is `Behaviour::ignoring_hunter_for`**: while it runs, the
  animal is handed blank senses and an absent hunter, so every rule behaves as
  if it never noticed. Cancelled if the hunter comes down and walks within
  the warning distance — and, since 2026-12-07, when it was set by giving up
  on a tree (`leaving_tree`), by any real detection after the turn-away.
  Self-tests also set it to park animals; those are not called back.
- **`--climb-test`** runs an Allosaurus (comes, waits, gives up, hears the
  hunter shift on the trunk, comes back, gives up again, leaves) then a
  Tyrannosaurus (comes, shakes, tree sways, hunter falls) on one tree, with
  the wait cut to 10 s.
- **Climbing makes noise since 2026-12-07** — 20 m on the trunk, nothing on
  the perch (`noise_radius` in `perception.rs`). **Trees block sight** since
  the same day (`Trees::hides`).

### Weapons

Built 2026-12-04; the rules and Andrew's numbers are in DESIGN.md, "Weapons,
as built". What matters for picking it up:

- **`src/weapons.rs`.** `Hunt { kind, rifle }` decides the one gun
  (`Hunt::weapon`); `WeaponParams::gun` turns that into a `Gun` (holds, reload,
  interval, power, range); `Armoury::tick` / `Armoury::fire` are the pure
  handling and have a test that clicks each gun dry.
- **A shot is a `Fire` message**, from the mouse or from `--shoot-test`, so
  the test goes through exactly the path a click does. A rifle shot also
  writes `Gunshot`, which the audio and `behaviour::hear_gunfire` read.
- **The gunfire step is `Behaviour::errand`**, a one-shot destination with a
  timeout; `gunfire_errand` is the pure arithmetic, and a predator's steps
  accumulate (ten shots bring it the full 300 m — tested).
- **Dead or captured animals lose `Creature`, `Behaviour`, `Senses` and their
  voice** (`creatures::fell`) and gain `Body`, which takes them out of every
  system at once and lays them on their side. Predator kills used to despawn;
  now they lie there too.
- **Hit-testing is four capsules per animal**, skull first. Two bugs
  `--shoot-test` found and that are worth not re-introducing: ray distance
  must be to where the ray *enters* a capsule, not its closest approach, or a
  fat torso wins a head shot; and the dart onset must run from the first
  dart, or a hunter who keeps firing keeps the animal standing.
- **Look at the bodies with `--shoot-test --bare`**; it ends by photographing
  the first kill to `userdata/screenshots/bodies.png`. Without `--bare` a palm
  is in the way.
- **Hit regions and blood, 2026-12-07:** `weapons::Region` (head kills, body
  a round, leg or tail `limb_share`), five capsules with `TAIL` = 4; a wound
  inserts `tracking::Bleeding`, which drops `BloodDrop`s every
  `blood_spacing` metres until `bleed_seconds` run out. Tunables are in
  `WeaponParams`. `--track-test`, photograph in
  `userdata/screenshots/track.png`.
- **Ballistics, 2026-12-07:** `fire_rounds` puts a `Round` into `InFlight`;
  `fly_rounds` steps it under gravity each frame and resolves the hit. Aim
  with `weapons::launch` / `holdover`. `--shoot-test` now holds over and
  leads like a hunter, and counts darts *landed*.
- **Misses and the gun, 2026-12-11:** `Missed` → `impact::kick_up` (dust
  or splash, `Kick::at`); `viewmodel.rs` holds the gun on the camera, pose
  from the pure `hold()`. Both order after `weapons::Shooting`. `--miss-test`.
- **Not built:** the trophy count feeding an armoury (M5).

### The session loop

Built 2026-12-04; rules in DESIGN.md, "The session loop, as built". What
matters for picking it up:

- **`src/session.rs`, one `Session` resource.** `ending: Option<Ending>` is
  the whole of "is the hunt over"; everything that should stop when it is —
  the animals' senses (`HunterSignals::present`), the trigger — reads
  `Session::over()`.
- **Death no longer respawns.** Whatever takes the last health writes
  `PlayerVitals::killed_by`; `end_on_death` turns that into the ending.
  `--lava-test` was changed to match: it now passes when lava kills.
- **A new hunt is a `NewHunt` message** (`Enter`, or a test): new seed, world
  rebuild, every resource reset. The obelisk is rebuilt by watching
  `DropZone` change, and carries `WorldEntity` like everything else.
- **The quarry is a species**, chosen at random from those alive on the
  island once the herd exists. The reassignment messages are told apart by
  counting living animals of it against captured bodies of it.
- **Swimming is `Player::swimming`**: water deeper than the stand eye height,
  from the heightfield. The sea roll reads it and `session::in_a_lake`.
- **`--session-test`** runs survival-cleared, the quarry rules, the sea (with
  the chance at 1) and extraction, with a new island between each, and
  photographs the ship waiting overhead and the summary.
- **A glyph trap:** Bevy's default font has no em-dash, middle dot or degree
  sign. `hud::glyph_safe` swaps them on the way to the screen; the summary
  screen showed boxes until it did.

### The minimap

Built 2026-12-04, Andrew's calls the same day: show every animal for now,
turn with the player, ~600 m local with `M` for the whole island, and the
radar on `F2` plus a panel control, saved, off by default. What matters for
picking it up:

- **`src/map.rs`, Bevy UI, no egui** (item 33). A 512² island texture painted
  once per build straight from the heightfield (`paint_the_island`,
  `map_colour`), inside a pivot node that rotates, with a pool of `MARKS`
  (72) marker nodes reused every frame.
- **Up is the way the camera faces**, read off `transform.forward()` through
  `facing_bearing`, which goes through the project compass (north +Z). Do not
  use `Player::yaw` — yaw 0 faces −Z, a different convention, and the test
  `facing_bearing_uses_the_project_compass` exists because of that.
  `UiTransform` rotation is **clockwise**, so the pivot is
  `Rot2::radians(-bearing)`. Verified by screenshot facing the volcano.
- **The obelisk has the last slot in the pool to itself**, so it always shows
  and draws on top however crowded the island gets. Square, not round, so it
  is never mistaken for an animal. In the local view it is clamped to a
  circle inside the frame — a circle, because the frame rotates and a corner
  would carry it outside. **The rim clamp has not been seen on screen yet.**
- **Always shown:** the hunter, the obelisk, bodies, and **every living
  animal** (red and larger for dangerous, sand for benign) — Andrew's "show
  all animals for now". When the minimap becomes loadout-earned gear in M5,
  this is the line that changes.
- **The radar adds what the animals know**, not where they are: a ring round
  each animal (white sees, orange smells, yellow hears — the same `Senses`
  the dev panel's wind map draws), the scent trail downwind to the current
  scent range, and the noise ring. Rings are suppressed once the hunt is over.
- **`MapParams` saves to `userdata/assists.ron`, not `settings.ron`**, because
  an assist is the player's choice, not a quality preset. `--radar` turns it
  on for one run without touching the file.
- **Not built:** the dev-panel checkbox and the HUD hint (see "Pick up here"),
  and the loadout-earned contact fidelity DESIGN.md describes for the minimap
  as gear — that is M5's armoury.

### A mixed roster, which was a refactor and not a feature

Andrew, 2026-12-03, in two messages: "herbivores and carnivores must exist in
the same session island. otherwise it doesn't seem realistic. One eats plant
one eats meat" — and then "once we add additional animals we can have
different species of carnivores and herbivores mixed just like a normal
environment. you might have stegasaours and triceratops plus a couple trexes
and a few allosauruses. Mix and match."

So `CreatureParams` holds a **`Vec<Population>`** — a species and a count,
repeated — and not a dangerous/benign pair. The default is his example: **3
Allosaurus, 1 Tyrannosaurus, 9 Stegosaurus, 5 Triceratops**. Species can be
added and removed from the panel; `--creatures N` scales the whole mix rather
than inflating one animal.

**Four species exist.** Adding a fifth is a `Species::whatever()` constructor,
a `SpeciesSenses::whatever()`, and a line in the panel's add row — no new
systems. Two tests will tell you if the numbers are wrong:
`every_species_is_a_playable_animal` (a carnivore's charge beats a sprint, a
wander does not, it bites from outside its own head, a fatal bite has a
telegraph, and every pair is distinguishable on sight) and
`the_default_roster_is_the_island_design_asks_for`.

The shape of the change matters more than the second animal. Every behaviour,
perception and audio system used to read one global `CreatureParams`, so an
island was *necessarily* all one animal — there was no place for a herbivore
to differ. `Species` is now a **component**, so a system asks the animal in
front of it rather than a resource. `CreatureParams` holds two of them plus a
count each. That one move is what makes a third species data rather than code.

Two things it is easy to get wrong when adding to this:

- **A component is a copy.** Dev-panel sliders write `CreatureParams`, and
  nothing on the island would notice until the next respawn — which is exactly
  the hand-editing-to-tune failure the working agreements rule out.
  `refresh_species` pushes changes out to the live animals, matched by a
  `SpeciesSlot` component. Mesh dimensions are the exception: those respawn the
  herd through `Herd::built_with` instead.
- **`SpeciesSlot` is an index into the roster**, so adding, removing or
  reordering a species invalidates it. That is why `herd_shape()` includes the
  slot list: a roster edit respawns, which re-stamps the slots. Do not "fix"
  that by making the respawn conditional.
- **`Behaviour::temperament` is gone.** It was per-animal as a dev affordance
  and is now read off `Species`, because two places stating one fact is how
  the forelimb bug happened. Anything that needs to know whether an animal
  hunts or is hunted queries `&Species`.

`foreleg_length` is also now load-bearing rather than decorative: it is the
one number that decides biped or quadruped, and `forelimb_is_planted` turns it
into the rest angle. A Stegosaurus's forelegs reach the ground and carry
weight; an Allosaurus's are a third of its hind leg and held clear. **That is
the whole of DESIGN.md's "recognisable at 150 m" requirement** — at that range
nothing but the stance is legible — so it has a test, because setting the
Allosaurus's foreleg to its hind leg in the panel would quietly turn the island
into twenty-five indistinguishable quadrupeds with nothing to warn you.

### Audio, and the one thing no test can check

Built 2026-12-03, closing M2. `src/audio/mod.rs` is the plugin and the mix,
`src/audio/synth.rs` the generators. Rationale in DESIGN.md, "Audio, as
built"; what matters for picking it up:

- **There is no wind sound, and that is deliberate — do not add one.** This is
  the thing to understand before touching the mix, and it took two wrong
  versions to arrive at. The first had the wind ramp from silence to a roar
  and sweep its pitch up ("I'd hate to have it whistling past my ears the
  entire game. It could make it unplayable"); the second kept a quiet bed and
  a muted rustle. Then Andrew, plainly: *"I don't think I want to hear any
  wind noise. The wind would affect how the hunter hears the animals in the
  brush walking and vice versa, but wind noise .. not so much."*

  Both earlier versions made the same mistake — adding sound to express a rule
  about removing it. **The wind's entire contribution to the audio is
  `wind_masks_sound`**, an attenuation on everything else, using **the same
  `WindParams::noise_masking` figure the animals' hearing uses**. One quantity
  read in two directions. What is left on an exposed ridge is near-silence,
  which is better atmosphere than wind noise and costs nothing.

  **A roar is the one exception** — `call_carries` lets a call keep most of its
  level in a gale, because the call is the warning that makes evasion possible
  with no weapon, and losing it on high ground is the worst possible failure.
  **The surf stays** because it is not wind noise: a located sound from a real
  source, the cue for how near the coast is, and muffled like everything else.
- **Everything is synthesised at startup.** No files, so `assets/CREDITS.md`
  still says "None yet" under Audio. Not via a WAV in memory either — Bevy's
  `wav` and `vorbis` decoders are off by default, so `Synth` is a custom
  `Decodable`, the same route Bevy's own `Pitch` takes.
- **Noise is hashed, not random**, so a build always makes identical audio and
  a test can assert against it.
- **`PlaybackSettings` does not affect playing audio.** Bevy documents this
  and it is easy to miss: a loop's volume has to be set through its
  `AudioSink` every frame, which is why the wind and surf carry marker
  components. One-shots set their level at spawn.
- **Unattended runs mute the master, they do not skip the plugin.** Skipping
  would mean `--shot` and `--benchmark` never ran a line of audio code. The
  level guards were removed from the one-shot systems for the same reason —
  they spawn at zero volume rather than not spawning, so there is one code
  path whether muted or not.

**The honest limit: none of this has been heard.** The tests assert no
clipping, no click at a loop seam, that consecutive footfalls differ, that the
four surface timbres are distinguishable, that durations match, that either
mute silences its bus, that a gale is **quieter overall** than calm, and that a
roar still cuts through one. They cannot assert that it sounds like wind.

**Put speakers on and walk from the sheltered interior up to a ridge.** What
should happen is that the world goes **quieter and quieter** — footfalls,
surf and animals all fading — with no wind arriving to replace them. If you
hear any wind at all, something has been added back that should not have been.
If a synthesised growl sounds wrong rather than merely cheap, the fix is CC0
recordings behind the same code, which DESIGN.md already sanctions.

### Settings and quality presets

`settings.rs` owns three presets (low / medium / high) and the save file at
`userdata/settings.ron`.

- On startup: `--quality` wins, else the save file, else a preset chosen from
  the adapter name. Ordered `.before(WorldBuild)` because foliage draw
  distance is baked into components at spawn.
- Presets touch **rendering cost only**. Never terrain shape, foliage density,
  lava lethality or movement — a weaker machine gets the same game.
- A broken save file is reported and ignored, not silently replaced. It also
  tolerates a UTF-8 BOM, because Windows tools add one and RON's error for it
  points at column 1 with no hint of the real cause.
- `Quality::apply` carries the measured numbers behind each preset in a
  doc comment. Read it before changing them.

**Shadows are the whole performance story on integrated graphics.** The medium
preset's values hold 60 fps on the Intel UHD with shadows off and fall to
38-53 fps with them on. Shortening shadow distance 350 m to 120 m changed
nothing. Four cascades to one reached only 45-56 fps. Removing all 13,000 fern
casters changed nothing measurable. It is fragment-side sampling cost, so the
low preset turns shadows off and that is not a knob worth re-tuning.

Note that 38-53 fps **passes** the 30 fps floor, so integrated graphics could
have shadows. `Quality::for_adapter` still gives it the low preset on purpose,
because the gap between the two presets is roughly what M2's creatures will
need. Worth revisiting once their cost is known; `--quality medium` tries it.

### Input ownership

The panel needs a free cursor; the controller needs a locked one. Gating
gameplay on the cursor made the window look frozen whenever the panel was
open — that bug shipped and was caught by hand this session. The rule now:

- `player::UiFocus` says what the UI has taken this frame. `devpanel` fills it
  in from `EguiWantsInput`; the controller reads it.
- `WASD`, `F8` and the rest keep working with the panel open. They stand down
  only when an egui widget is actually taking typed input.
- Mouse look works with a locked cursor, or by **right-dragging** when the
  cursor is free. So you can fly around with the panel open and tune as you go.
- `Esc` with the panel open closes the panel, and clears the keypress so the
  player's own cursor toggle does not also fire.

---

## 4. Known issues and deferred work

Visual, in rough order of payoff. **All of it is deferred past the first
release** by the decision in DESIGN.md; this list exists so the debt is known,
not as a queue to work through:

1. **Terrain has no textures.** Vertex colour per surface type with a hash
   mottle, which smears across a 4 m grid and reads flat over large areas. The
   near-field grass layer now covers the foreground, where it mattered most,
   so what remains is the middle distance. Wants splat-mapped CC0 PBR
   textures; UVs are already generated and tiling every 8 m, so no re-meshing
   needed.
2. **The sky is flat blue and the fog is linear.** Bevy 0.20 has real
   atmospheric scattering, but `Atmosphere` now needs a `ScatteringMedium`
   asset (`ScatteringMedium::earth(..)` + `Atmosphere::earth(handle)`, both in
   `bevy_light::atmosphere`). Replace `DistanceFog` when adopting it, and move
   the colour sliders in `SkyParams` over with it.
3. **Hairline cracks between terrain LOD levels.** Mitigated by pushing LOD
   transitions far out, not actually fixed. Needs edge skirts or stitching.
4. **Terrain detail is limited by a 4 m grid**, so features smaller than ~8 m
   cannot exist in geometry. Normal maps are the cheap answer.
5. **Lava is a scrolling UV + emissive pulse**, not a flow shader. Reads fine
   at distance, thin up close. No steam where it meets the sea. It is lethal
   to stand in, but there is no visual or audio feedback for burning beyond a
   HUD line.
6. ~~**No audio at all yet.**~~ Built 2026-12-03, buses included — but
   **nobody has heard it**. See section 3. *Heard by Andrew 2026-12-04.*

Dev panel limitations, all deliberate:

7. **Nothing clicks a slider automatically.** `--regen-test` and `--lava-test`
   drive the systems behind the panel, not the widgets; those were verified by
   hand and by screenshot.
8. **`WORLD_SIZE` and the grid constants are still constants.** Island size is
   the one structural value the panel cannot touch, by design — it is a
   decision in DESIGN.md, not a knob.
9. **One save slot, not named presets.** `userdata/settings.ron` holds a single
   set of values. Named, switchable presets would make the panel a design tool
   rather than a single scratchpad.

Found while scaling up to 3 km, worth knowing:

10. **Scale-dependent constants are a recurring trap.** Three were tuned by eye
    on a 2 km island and silently went wrong at 3 km: the volcano siting search
    radius (only searched the inner half of the island, parking the cone among
    the central peaks), the fog distances (the far side of the island vanished
    into haze), and `CHUNKS_PER_SIDE` (now derived from `GRID_CELLS`, with a
    test asserting the grid matches the world size). **Anything expressed in
    metres is suspect; prefer a fraction of `WORLD_SIZE`.** Expect more of
    these in `find_drop_zone`'s ring spacing and the LOD distances.
11. **The square edge of the seabed is visible from the air** with the fog
    pushed back, because the heightfield is a bounded 3 km square with open
    water beyond it. Invisible in play — fog hides it at ground level — so it
    is only a defect in the `--aerial` diagnostic view. A sloped-off apron
    around the grid edge would fix it if an aerial map view ever ships.
12. **Island interiors read as uniform ridged terrain** — few flat valleys or
    plains, which hurts both readability and stalking gameplay. This is a
    tuning job, and it is exactly what the panel is for: the `base`/`ridge`
    frequency and `ridge_strength` sliders are the levers.
13. **Grass ends at a visible radius.** The patch fades out over the last
    quarter of its draw distance, which hides the boundary while walking but
    is apparent if you stand still and look at the ground 30 m away: detailed
    cover near, bare terrain beyond. The honest fix is textured terrain
    underneath it, not a wider patch — the patch cost grows with the square of
    the radius.

---

## 5. Next actions

Agreed next milestone is **M2 — Life**: one species end to end. That means
navigation, the shared perception system (sight cones with occlusion, scent
advected by wind, sound attenuated by surface), utility-scored behaviour
selection, and flight-versus-pursuit from temperament data. It is the
foundation both Hunt and Siege modes sit on, so it is worth building
carefully rather than fast.

The panel exists, the rosters are settled, and as of 2026-12-02 the perception
rules, the session loop, the navigation approach and the creature-asset
approach are all specified in DESIGN.md. So M2 is now unblocked, in this
order:

0. **Context for all of it:** a map holds at most ~25 creatures (5 dangerous +
   20 benign), none respawning. That is the number to design spawning and the
   perf budget around.
1. ~~**A procedural Allosaurus**~~ — **done.** `src/creatures/`: body parts
   built with `plants.rs`'s `MeshBuilder`, a skeleton described as data
   (`Bone`/`Part`) and walked at spawn to build the hierarchy, joints posed
   from a distance-driven gait phase. 9.6 m nose to tail, head 3.5 m up, six
   per island, placed off steep/lethal ground and 120 m clear of the drop
   zone, all tunable live in the panel. Flags `--view-creature`, `--bare`,
   `--creatures N`. Three bugs worth remembering, all invisible in logs:
   positive X rotation pitches local +Z **downward** (the head sat below the
   hips), `Vec2::from_angle` gives `(cos, sin)` while `Quat::from_rotation_y`
   points +Z at `(sin, cos)` (they walked sideways), and limb lengths were
   stated twice — once as mesh, once as bone — so the forelimbs were drawn at
   half the length everything else believed. Limb proportions are now single
   constants and a test asserts mesh and bone agree.
2. ~~**Wind**~~ and 3. ~~**wind speed from the terrain**~~ — **done,
   2026-12-03.** `src/world/wind.rs`: a bearing rolled from the clock and then
   constant, a speed field read off altitude and a new per-sample
   distance-to-coast grid in `heightfield.rs`, the exposure readout in the HUD,
   a wind map and sliders in the dev panel, `--wind <degrees>` to pin it, and
   eight tests. Revised the same day to Andrew's two-gradient rule: the gale is
   the highest 15% of the land, shoreline cliffs excluded, which gives 59%
   sheltered / 21% shore / 21% exposed of land area. See "Wind, and what it
   deliberately is not yet" in section 3. **Sound masking is excluded
   deliberately** — the curve is still open question 4.
4. ~~**Perception**~~ — **done, 2026-12-03.** `src/perception.rs`: all three
   senses, detection only. `HunterSignals` computes what the player gives away
   once a frame (scent range from the wind where they stand, footstep radius
   from speed × surface × masking); a `Senses` component per creature records
   smells / hears / sees, where the hunter was last known and how long since.
   Scent needs the animal downwind inside a 40° plume; sight needs it inside
   the animal's cone with terrain not blocking; hearing is a radius. First pass
   at the species numbers is in `SpeciesSenses`, all on panel sliders. The
   HUD shows noise as well as scent, and the wind map draws every animal
   coloured by what it knows. **Verify with `--perception-test`** — see
   section 3.
   **Nothing reacts yet.** That is deliberate and it is step 5.
5. ~~**Behaviour**~~ and 6. ~~**navigation**~~ — **done, 2026-12-03**, and they
   came as one piece because a behaviour that cannot go anywhere is not
   testable. `src/creatures/behaviour.rs` scores named states over perception
   state; `src/creatures/steering.rs` is the scored fan of candidate headings,
   behind one `steer` function so a navmesh later is one function to change.
   Predators stalk scent, investigate sound, search the last known position
   and hold a territory; prey withdraws from scent, flees on sight by a
   per-animal distance and scatters from carnivores within 100 m. `Temperament`
   switches the species between the two, which is the only way to watch the
   prey rules before there is a herbivore. Verify with `--behaviour-test`.

   **Left out, both blocked on M3 rather than on design:** the 500 m scatter
   on an *attack* and the slow regroup need an attack to exist, and the
   wounded-animal rule needs wounding. The perception half of the latter is
   built and tested (`Senses::can_place_hunter`).
7. ~~**Audio**~~ — **done, 2026-12-03.** `src/audio/`: every sound
   synthesised at startup in ~10 ms, no files. Wind whose loudness and pitch
   track the wind field, surf driven off the distance-to-coast grid, footfalls
   voiced by the surface and silent at a crouch, and **spatial predator
   calls** — Andrew's rule, and the warning that makes evasion possible in a
   mode with no weapon. Master / SFX / music buses with mutes, persisted.
   No music in play by design. See section 3.

   **This is the one system not verified by looking or listening.** The tests
   cover clipping, loop seams, step variation, surface distinguishability,
   durations and the bus maths. *Heard by Andrew 2026-12-04* — footsteps,
   fading at the peaks, a Tyrannosaurus call. The gunshot, added the same day,
   has not been heard yet.

Every new tunable goes in a `Resource` with a `Default` and gets a
`devpanel.rs` section; mind the live-versus-structural split.

**Where to actually start tomorrow.** M2 is closed and M3 is well underway:
attacks, predation, feeding, a four-species mixed roster, and carnivores that
fight and prey on each other. The simulation side of the island is largely
there. What is left in M3 is mostly the *player's* side of it.

Nothing is waiting on Andrew as of 2026-12-04: the audio has been heard and
open questions 9 and 10 are answered (see section 6).

Then, in the order they unblock each other:

1. ~~**The 500 m herd scatter on attack, and the slow regroup.**~~ **Done
   2026-12-04** — see section 3.
2. ~~**Tree climbing.**~~ **Done 2026-12-04** — see "Up a tree" in section 3.
3. ~~**Weapons and the tranquiliser.**~~ **Done 2026-12-04** — see "Weapons"
   in section 3.
4. ~~**Carcass visuals.**~~ **Done with the weapons**: every kill and capture
   now leaves the body on its side for the session.
5. ~~**The session loop.**~~ **Done 2026-12-04** — see "The session loop" in
   section 3.
6. ~~**The corner minimap and the radar assist.**~~ **Done 2026-12-04** — see
   "The minimap" in section 3. Three loose ends are listed at the top of this
   file.
7. **The carnivore's permanent toothed jaw** (item 22 — readability, and the
   skull and jaw are already separate parts with a joint).

**Visual work is deliberately not on this list.** Recorded in DESIGN.md: the
first release is gated on the game playing, not on how it looks, and art gets
augmented afterwards. The visual debt in section 4 stays recorded rather than
being picked up opportunistically — terrain texturing in particular is a large
job that buys no gameplay. The exceptions are readability (anything the player
must see to make a decision) and audio, both of which are mechanics.

Re-run `cargo run -- --benchmark --igpu` whenever content lands. As of
2026-12-03 it reports a clean 60.0 fps with 0.0% late frames in every phase on
the Intel UHD at the low preset, and **at least 50% of the frame budget
spare** — the headroom the whole 30-rather-than-60 decision exists to buy. If
it ever reports much worse, re-run it before believing it: see the DisplayLink
note in section 2, where that exact figure was 35.7 fps an hour earlier for
reasons that had nothing to do with the game.

**What the benchmark judges changed on 2026-12-03**, at Andrew's direction: a
**30 fps average** with **no one-second window below 24 fps**. Individually
late frames are reported and no longer judged at all. "If there are certain
times where it drops to averages of say 28, 27, 24.5 but then jumps back up to
30, 40, 60 that would be acceptable for this remake. We are not making a movie
quality game." A hitch is fine; a stall is not, and the one-second window is
what tells them apart. Four tests in `devtools.rs` pin that distinction.

---

## 6. Decisions taken, and what is still open

All four questions that were open yesterday are now settled, 2026-12-02:

1. **Publication.** ~~Nothing is pushed until all three settings play.~~
   **Superseded 2026-12-02 at Andrew's instruction:** the repo is public now,
   at `https://github.com/Andrew-Maki/Rustivores_MegaPack`, and is pushed as
   work lands. Both the original decision and the change are recorded in
   DESIGN.md's locked decisions. The licensing rule it existed to protect is
   unaffected and still absolute: CC0 or public domain only, credited in
   `assets/CREDITS.md`, and nothing from the retail games, ever. Ask before
   pushing.
2. **Species rosters.** Taken from the source games, per the lists at
   [TV Tropes](https://tvtropes.org/pmwiki/pmwiki.php/Characters/Carnivores)
   and [Wikipedia](https://en.wikipedia.org/wiki/Carnivores:_Cityscape), and
   written into DESIGN.md per setting. These are real extinct taxa, which are
   nobody's IP; the games' invented proper nouns — the planet, the hunting
   corporation, map and character names — are **not** used, and ours should be
   our own.
3. **Volcanoes and lava.** Volcanoes are rolled per seed (`VolcanoParams::
   chance`, default 0.6, so ~40% of islands have none) and lava is lethal
   (~1.5 s to kill). `LavaHazard` holds the crater and the traced flow
   centreline so the contact test reads the same geometry the renderer drew;
   `cargo run -- --lava-test` proves it still kills. Eruptions remain
   unimplemented and unasked-for.
4. **Island size.** 3 km square. Builds in ~240 ms, and holds 60 fps on both
   the A2000 (high preset) and the Intel UHD (low preset).

Settled 2026-12-02, later the same day:

5. **The floor spec is 30 fps, not 60.** Andrew: "if you are getting 30 fps ..
   that should be good enough for a late 1990s/early 2000s game play." The
   benchmark enforces it, and it is what makes M2 affordable — at least 43% of
   the frame budget is spare on the Intel UHD in play, where at 60 fps there
   was none.
6. **Volcano-free islands get a lake,** not a different landmark and not
   nothing. Andrew: "volcano free don't need a replacement landmark. unless
   you want to put in a lake in it's place", then "it can be a coastal cove.
   it's fine no matter where it's placed" — so siting is deliberately not
   fussy and lagoons are acceptable.

7. **The perception rules**, from Andrew, now specified in DESIGN.md under
   "Perception and behaviour". Scent range follows wind speed: **~25 m at
   1 m/s, ~175 m at 20 m/s**, sampled at the player, per-species sensitivity
   scaling the result. Herbivores drift slowly away from scent and
   flee on sight with a per-animal flee distance ("some may not run far");
   dangerous species stalk towards scent instead. Fast movement through brush
   is audible at **30-50 m** in still air; slow movement makes **no sound at
   all** — not a smaller radius, nothing.
8. **Wind is spatial, not temporal.** Direction is rolled once per session and
   then constant — random, so the safe side is not knowable in advance, but
   fixed, so it can be committed to. Speed comes from the terrain: ~1 m/s
   inland, up to ~5 at the shore, up to ~20 on a mountain. **A strong wind
   also masks sound.** Together these mean the terrain decides which sense the
   player has to play against: ridges carry scent 175 m but cover your noise,
   the sheltered interior kills scent at 25 m but hides nothing you hear. Both
   fall out of the heightfield, so the zones are never authored.
9. **The session loop and the populations.** Two island hunt types plus the
   city one, specified in DESIGN.md under "A hunt, start to finish":
   - **Trophy hunt** - one target of a chosen species plus 10-20 non-target
     creatures. Win by tranquilising: **1 dart for small species, 2 for large
     or dangerous ones**. On capture the player chooses to finish there or
     carry on to extraction.
   - **Hunt and survive** - 2-5 dangerous creatures and 10-20 benign. Ends by
     reaching extraction with predators still alive, or by killing the last
     dangerous creature, wherever the player is standing.
   - **Siege (Detroit)** - 10 dangerous, 10 benign, win by clearing all the
     dangerous ones. Extraction is not an out.

   Common to all: spawn at the drop zone, which is also the extraction point;
   **nothing respawns**; a tranquilised animal **never wakes up** during the
   session; **no time limit**; death ends the hunt.
10. **Weapons follow the hunt type.** A trophy hunt is a tranquiliser hunt;
    everything else is lethal.
    - **Tranquiliser: silent.** No report and no alert radius, so a trophy
      hunt is a pure stalking problem and a bad dart is paid for only by the
      animal that was hit. **4 s onset, 4 s reload**, **1 dart below
      polar-bear/yeti size, 2 above**, capped at 2 - a capture rule, not a
      damage model. A large capture is therefore >=8 s of committed exposure
      beside an alarmed animal, which is the whole difficulty.
    - **During those 4 s:** anything not dangerous **flees scores of metres**,
      so the second dart lands on a running animal and the player must watch
      where it drops. A dangerous species **flees or attacks depending on
      whether it had seen the hunter before the dart landed** - unseen it runs,
      seen it comes. Straight read of existing perception state, and it makes
      stalking matter at the moment of the shot, not just before it.
    - **Lethal: unlimited ammunition**, 20 per magazine, recharging 20 in 3 s.
      Hits-to-down scale with size: 1 below polar bear, 2 to elephant, linear
      2->10 from elephant to the largest. **Interpolated on body length, not
      mass** - mass scales as the cube, which put every huntable animal on 2
      hits and wasted 3-10 on the one unhuntable sauropod. On length:
      Allosaurus/Stegosaurus/Triceratops 3, T. rex 4, Spinosaurus 5,
      Brachiosaurus 10.
    - **Every shot alerts dangerous creatures within 300 m and moves each one
      30 m towards the sound** - investigating, not charging - **and scatters
      benign ones within 300 m by 50-75 m away.** Both are **one discrete step
      per shot**, after which the creature resumes what it was doing; no single
      shot starts a pursuit, which is what makes repeated fire the threat.
      Ten shots brings a predator from the edge of its hearing to the player,
      i.e. half a magazine. The two radii pull opposite ways, so **gunfire
      empties the island of everything harmless and fills it with everything
      dangerous** - prey leaves faster than the hunter arrives. **This is what
      replaces scarce ammunition:** the cost of shooting is attention,
      immediate and visible, rather than a counter.
    - **Sense hierarchy:** gunfire 300 m > scent 25-175 m > footsteps 30-50 m.
      The loudest thing on the island is the player's own weapon.
11. **A wounded animal is a dangerous animal** - any species, herbivores
    included. The ceratopsians charging when wounded is now the rule rather
    than their quirk. This is what gives the hit scale teeth: the four shots
    before a Spinosaurus drops do not make a dying animal, they make an angry
    one, while each shot drags everything within 300 m closer. **It calms down
    after about a minute**, exhausted - so breaking contact and hiding is a
    real answer to a failed kill, and because nothing respawns or heals, that
    timer is what stops a long hunt accumulating permanent hostiles until the
    island is unplayable.
12. **Trophy hunters carry no lethal weapon - evasion is the answer.** Andrew,
    explicitly. A dart is 4 s to onset and 4 s to reload, so a charging
    Allosaurus cannot be fought, only avoided. A lethal sidearm was rejected
    because the mode's identity is that nothing can hear you, and a player who
    can shoot their way out always will. It works because evasion uses the
    same knowledge as stalking - reading wind and sound to avoid detection is
    the same skill as reading them to approach - so perception becomes a
    survival tool with no new systems. Terrain is the weapon: lava and steep
    ground that creature steering already avoids are real barriers. And it
    makes the trophy hunt the only mode that leaves the island as it found it.
13. **The island does not protect your trophy.** Herbivores can spawn in herds
    of their own kind, so the target may be one of several identical animals.
    Dangerous species are typically solitary but there can be several about,
    and **creatures fight each other** - a predator can kill the animal you
    came for. If it does, **a new target of the same species is assigned**; if
    the species is wiped out, **the hunt becomes a survival run** to
    extraction. After a capture the player may walk out, at their own peril,
    which answers why anyone would: they would not have to, and choosing to is
    the risk.
14. **No navmesh for the islands.** Creatures walk the heightfield directly by
    scored local steering; a navmesh waits for compounds and Detroit, which
    have geometry a heightfield cannot describe. Keep pathfinding behind a
    small interface. Rationale in DESIGN.md, "Why no navmesh yet".
15. **Creatures are procedural first.** Built from `plants.rs`'s
    `MeshBuilder` and animated by rotating jointed parts, not downloaded and
    rigged. The CC0 policy and the upgrade path are unchanged; the point is
    that M2 is about behaviour, and an asset pipeline in front of it buys
    nothing. Rationale in DESIGN.md, "Creatures are procedural first".

Settled 2026-12-03:

16. ~~**Whether to format the whole repo.**~~ **Yes, and done** — Andrew chose
    "fmt once, then enforce". `e88afee` is that commit, mechanical and on its
    own: 13 files, no behaviour change. `cargo fmt --check` is now a routine
    gate beside `cargo clippy --all-targets`. rustfmt's import order inside
    braces comes with it and is not up for further argument.
17. **The wind field exists**, with the three thresholds the design never
    specified set to a first pass. See the wind entry in section 3 and
    DESIGN.md's "The wind field, as built". The numbers are provisional, not
    locked — question 5 below is now a tuning pass with a tool rather than an
    unanswered design question.

**Settled 2026-12-03, second pass — Andrew answered every remaining design
question in one go.** All of it is written up in DESIGN.md; the short form,
because these are what the next few commits implement:

18. **Wind silences the player completely at full gale** — "human noise free
    during a gale". Not a reduced radius, nothing. So the masking curve runs
    from the full 30–50 m at `inland_speed` to **zero at `mountain_speed`**,
    which makes the two senses genuinely exclusive rather than merely
    weighted. Closes question 4.
19. **The wind balance is good as built.** Closes question 5; the numbers in
    `WindParams::default` are now settled rather than provisional.
20. **Trophies count, but they are not worth points.** "No trophy value other
    than successfully capturing/culling creature" — every trophy is worth
    exactly one trophy, no species pays better than another, and a hunt is
    completed rather than scored. But **the cumulative lifetime count widens
    the armoury**: more trophies taken over time means more weapons to choose
    from. So progression is a counter and a list, not an economy. Two
    locked-decision rows had to change for this ("Trophy points unlock weapons
    and gear" was still in the table).
21. **Predators are solitary and territorial.** Never packs, and each holds a
    patch of the island rather than roaming it — so dangerous ground can be
    learned, and the dangerous population spreads out by construction.
22. **A carnivore always shows its teeth.** A permanent feature of the model,
    not an animation state, so the player can decide at 150 m whether the
    thing wants to eat them. Readability, so it is inside the exception to the
    visuals-are-deferred rule.
23. **Herbivores never fight each other**, can spawn singly or in herds,
    **scatter when a carnivore comes within 100 m**, scatter **up to 500 m on
    an actual attack**, and **regroup slowly once the danger has gone**. Note
    the free consequence: fleeing animals are a predator detector the player
    learns to read.
24. **A wounded animal only fights if it can see or smell you.** Being
    wounded does not grant it knowledge of the shooter — it reads the same
    perception state as everything else. So the shot that gives you away is
    the mistake, not the shot that fails to kill.
25. **Water: a lake does not save you, the ocean might.** A carnivore follows
    you into a lake. It will not follow into the sea — but the sea carries a
    **1 in 5 chance** of being taken by a period-correct marine predator
    (*Mosasaurus*, *Cretoxyrhina* — named in the message, no model needed).
    So the coast is a knowing gamble, not a free safety line. The roll fires
    **once per commitment to deep water, re-armed on reaching dry land**
    (confirmed 2026-12-03) — not repeatedly while swimming, which would make
    the sea a countdown rather than a gamble. The tunable is the probability,
    not the cadence.
26. **Trophy reassignment is announced, in these words:** `Main Quarry died ..
    selecting new`, or `No trophies available .. survival mode now` if it was
    the last of its species. Closes question 7. Neither applies to an "any
    animal" hunt — see item 28.
27. **Siege lets the player be a human or a dinosaur.** Closes question 1 —
    Cityscape's playable dinosaurs are in scope. Affordable because perception
    is observer-agnostic; the real costs are a third-person camera, a melee
    verb and human agents worth fighting, all of it M8.
28. **"Any animal" is a selectable quarry, and the player may take as many as
    they like.** A capture no longer ends the hunt unless they choose it to;
    they may finish, walk to extraction, or carry on hunting. The difficulty
    dial the mode was missing, for free — a named species is a stalking problem
    with a fixed answer, "any animal" is an open hunt. It also turns "nothing
    respawns" into a visible cost, since a greedy hunt permanently strips the
    island it is happening on.
29. **"Any animal" pays nothing.** You hunt it with the armoury you already
    have; **only a named-species trophy hunt grants skills and weapons**, and
    neither hunt-and-survive nor Siege grants any. This corrects something
    recorded an hour earlier in the same session, which had any-animal captures
    feeding the lifetime trophy count — they do not. The reason the correction
    matters: if they counted, "any animal" would be the *optimal* way to widen
    the armoury (take the easiest thing on the island, repeatedly), so the two
    choices would compete instead of being a wager and a free hunt.
30. **On an "any animal" hunt the HUD shows the roster, not positions** —
    which species the island holds, how many of each are alive, dangerous ones
    marked, updating as animals die, plus captures this session. Andrew asked
    and left the call to me; reasoning is in DESIGN.md under "What the HUD
    shows on an 'any animal' hunt". The short version: positions would replace
    the whole game with navigation, and "most dangerous only" throws away the
    half of the information that shapes a route. Still open, and small: whether
    a named hunt shows the same roster or only its quarry.
31. **An animal radar, as an accessibility toggle, off by default.** Shows
    every animal regardless of loadout, for players who are new or stuck;
    "the only one they are cheating is themselves", so **trophies count
    normally with it on** — no gating, no marker, no separate progression.
    It sits *outside* the game's information economy rather than replacing it:
    the M3 minimap is still gear whose contact fidelity you earn with a
    loadout, and the radar is the player switching that economy off. Recorded
    with that distinction in a table in DESIGN.md, because the two read as
    contradictory otherwise. It is also the one case where item 30's "never
    show positions" is overridden — by the player, knowingly, which is the
    whole design.

    **Two things worth knowing before building it.** First, it should show what
    the animals *know*, not only where they are — `perception::Senses` already
    holds it and the dev panel's wind map already draws it, and a struggling
    player's real question is "why does everything run from me", not "where is
    everything". That makes it a tutor players switch off rather than a crutch
    they keep. Second, it forces an unsettled architectural decision: it would
    be the first player-facing *graphical* UI, and the HUD is Bevy UI text
    while the dev panel is egui, a dev dependency with a dev look. My
    recommendation is Bevy UI with a generated texture and egui stays dev-only.
    Settle that before the minimap, since they are one widget. Lands with the
    minimap in **M3**, and is worth more once animals react at all.
32. **Four gait tiers for noise**, 2026-12-03: "crouch/crawl silent. walk,
    mostly quiet. fast walk footsteps and rustling, run/sprint oh they can
    hear you if the sound reaches them." Built: speed enters the footstep
    radius **squared**, which is what makes those four read as four tiers
    instead of an even slope. Through forest: crouch silent, walk ~6 m, fast
    walk ~21 m, sprint 45-50 m. A linear ramp had a walk at 18 m, which is not
    "mostly quiet" by any reading. The dev panel prints all four for the
    ground underfoot and the wind overhead, because the curve is three factors
    multiplied and is not a sum to do in your head.

    **Binding settled by Andrew and built:** **tap `Shift` to hurry, hold
    `Shift` to run.** A toggle for the hurry and a hold for the run, because a
    hurry is a travelling pace held for minutes while a sprint is seconds —
    holding a key for the former aches, toggling the latter gets you killed by
    a mode you forgot. The tap is decided *on release*, so the key does nothing
    surprising while it is down and reaching for a run never leaves the hurry
    toggled behind it. `Gait::resolve` is a pure function with tests, because a
    threshold off by a frame turns every attempted run into a silent toggle
    whose only symptom is the player being mysteriously loud.
33. **The HUD calls, left to me 2026-12-03.** Two:
    - **A named hunt shows the quarry and what can kill you, not the rest of
      the roster.** The rule that decides it: the HUD carries what the player
      has a decision to make about. On "any animal" choosing is the task, so
      the roster is decision-grade; on a named hunt that choice is made, so the
      benign list is a distraction with a number beside it. The quarry's
      surviving count stays, because it is what makes the reassignment messages
      intelligible. Side benefit: the two hunt types end up with different
      HUDs, so the mode's character shows in its furniture.
    - **Shipped UI is Bevy UI; egui stays a dev-only dependency.** egui looks
      like a tool because it is one — dense and uniform, which is exactly
      wrong for a game's furniture, and restyling it is more work than drawing
      the widget. The radar is a texture and a dozen markers, which Bevy UI
      does natively and whose texture generation already exists in the dev
      panel's wind map. It also keeps a shipping boundary that is free today:
      the moment the game's own HUD needs egui, egui and
      `bevy-inspector-egui` are in the release build forever.
34. **An island carries a mixed roster, not a dangerous/benign pair.**
    Andrew, 2026-12-03, in two messages: "herbivores and carnivores must exist
    in the same session island. otherwise it doesn't seem realistic. One eats
    plant one eats meat" — then "once we add additional animals we can have
    different species of carnivores and herbivores mixed just like a normal
    environment. you might have stegasaours and triceratops plus a couple
    trexes and a few allosauruses. Mix and match." Built as a list of
    (species, count); the default is his example, **3 Allosaurus, 1
    Tyrannosaurus, 9 Stegosaurus, 5 Triceratops**, inside the long-settled 2-5
    and 10-20. This closed the gap between the predation rules and anything
    that could demonstrate them, and retired `--prey-share`. The cost was a
    refactor — a species is a component per animal now, not a global resource
    — and that is also the point: a fifth species is data, not code.

    **One thing it surfaced, flagged rather than decided:** DESIGN.md's island
    roster calls the ceratopsians "the dangerous ones — they charge when
    wounded rather than fleeing", which is a *per-species* trait, while the
    built wounded rule applies to every animal. The generalisation is mine.
    One flag on `Species` either way; see open question 9.
36. **Carnivores fight and prey on each other**, 2026-12-03, six rules in one
    message: cross-species predation, same-species fights, break off at half
    health, **never** break off from the hunter, "run down if seen" as a third
    route to a kill, and cannibalism. Plus a pecking order with two
    situational exceptions — trapped, and in numbers — and one absolute
    override: nothing stands up to anything bigger than a Tyrannosaurus. All
    built and verified with `--clash-test`. See DESIGN.md, "Carnivores against
    carnivores", and the scoring table in section 3.

    The two choices Andrew made that shape the most: **one health pool shared
    with the player's weapons**, so an animal wounded by anything is wounded
    for everyone; and **predation kills while a fight does damage**, which is
    what keeps the feeding loop starting and the island from stripping itself
    of predators.
35. **Reference rosters are recorded**, 2026-12-03, at Andrew's request for
    "a couple of URL listing sample creatures that might be expected to be
    seen in the tropical/iceage/citysiege environments." Nine links in
    DESIGN.md, "Reference rosters", all fetched and checked. Two worth knowing
    about: the La Brea fossil list carries **individual counts**, which are a
    free starting point for spawn weights rather than invented ones; and the
    Mammoth steppe page is a **biome** roster, which answers "what belongs
    together in one level" rather than "what existed." Three of the nine carry
    Wikipedia maintenance banners and are flagged in place — fine for species
    names, not for numbers.

Still genuinely open:

1. ~~**Playable dinosaurs in Siege mode.**~~ **Answered 2026-12-03: yes**, the
   player picks human or dinosaur. See item 27 above.
2. ~~**What a creature costs.**~~ **Answered, 2026-12-02.** Measured, not
   extrapolated: 25 animated creatures on the Intel UHD at the low preset run
   **50.0–56.2 fps with 0.0% missed frames and at least 40% of the frame
   budget spare** — statistically indistinguishable from an empty island.
   Creatures are nearly free; the cliff on integrated graphics is shadow-map
   sampling, not geometry or joint animation. It does **not** follow that the
   iGPU can now have shadows: that headroom is what perception, behaviour and
   audio will spend. Re-measure when they land.

3. **The species numbers.** ~~Open.~~ **Resolved as a method, 2026-12-03:**
   Andrew's instruction is "slider panel, you make your best guesses for first
   pass the user can tweak them if they want", and **trophy value is gone
   entirely**. So sight range and cone angle, scent sensitivity, flee distance
   ranges, stalk distances and walk/run speeds are invented here as a first
   pass and tuned in the panel. Not a question any more — a task, and part of
   the perception work. Body length stays load-bearing because hits-to-down is
   derived from it.
4. ~~**How hard the wind masks sound.**~~ **Answered 2026-12-03: completely.**
   Silent at full gale. See item 18 above.
5. **Where the mountain/shore/inland thresholds sit.** 1, 5 and 20 m/s are
   given; what counts as "a mountain" or "the shore" was not. **Largely
   answered by Andrew on 2026-12-03:** two independent gradients, elevation no
   factor in the shore one, and the full gale on the highest ~15% of the map
   with shoreline cliffs excluded. Built that way, with the band expressed as
   land-area shares so it self-calibrates per seed.

   Current settings: `shelter_distance` 180 m, full gale on the top 15% of
   land, wind starting to rise at the top 25%. Measured land area: **59%
   sheltered / 21% shore / 21% exposed** on the default island, 46/35/19 on a
   crescent. "Exposed" reads above 15% because ground part-way up the climb is
   already windy enough to class as exposed without being a full gale; the
   panel prints both figures so the distinction is visible.

   **Andrew confirmed this balance on 2026-12-03** — "wind balance is good" —
   so the numbers in `WindParams::default` are settled rather than
   provisional. The panel still tunes them live if that ever changes.

6. ~~**Which species actually fight which?**~~ **Answered 2026-12-03.**
   Predators are solitary and territorial, herbivores never fight each other,
   and what a predator fights is prey. So no predator-on-predator combat and
   no herd that answers back — herds scatter instead, 100 m on proximity and
   500 m on an attack, regrouping slowly. See items 21 and 23.
7. ~~**How does the player learn the trophy has been reassigned?**~~
   **Answered 2026-12-03:** a HUD line, worded `Main Quarry died .. selecting
   new` or `No trophies available .. survival mode now`. See item 26.
8. ~~**Does water stop a pursuit?**~~ **Answered 2026-12-03,** and better than
   either option that was on the table: a lake does not stop one, the ocean
   does but carries a 1-in-5 chance of being eaten. See item 25.

9. ~~**Is fighting back when wounded universal, or a ceratopsian trait?**~~
   **Answered 2026-12-04: neither — size.** Andrew: "any wounded animal larger
   than a polar bear should fight back if it can see it's attacker." So the
   polar-bear line from the hit scale decides, smaller wounded animals run,
   and it takes **sight**, not see-or-smell. Built (`larger_than_a_polar_bear`
   in `creatures/mod.rs`); all four current species are over the line.
10. ~~**A Stegosaurus is marginally slower than the player's sprint.**~~
    **Answered 2026-12-04: correct as is** — "stego slower than sprint is
    correct." 7.5 against 8.0 m/s stays.

**Every design question is now closed.** What is open from here is
implementation detail and tuning.
