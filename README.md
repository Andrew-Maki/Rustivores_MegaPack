# Rustivores MegaPack

A modern Rust remake that folds all four classic Carnivores games —
*Carnivores*, *Carnivores 2*, *Carnivores: Ice Age* and *Carnivores:
Cityscape* — into one game: four worlds, two rulesets, one engine.

Built with [Bevy](https://bevyengine.org). Targets Windows 10/11 at
1080p/30 on integrated graphics as a guaranteed floor, scaling up on discrete
GPUs — 30 because these are games from 1998–2002, and the spare budget belongs
to the creatures.

> **Status: early development (milestone M2 — Life).** Not yet playable:
> there is an island to walk around, and nothing alive on it yet.
> See [DESIGN.md](DESIGN.md) for the full design record and roadmap.

## What works today

- A **3 km procedural island** — terrain, beaches, palms, araucaria, fern
  undergrowth, boulders and near-field grass, all generated from a seed.
- **A landmark per island**: a volcano with a molten crater and a lava flow
  traced down the real downhill gradient, or, on islands that roll no volcano,
  a lake. Lava is lethal.
- Island outlines vary — about a quarter of seeds come out as a **crescent**
  with a flooded bay and high ground along the arm.
- **Quality presets** auto-detected from the GPU, which change rendering cost
  only and never how the game plays.
- An **in-game tuning panel** (`F1`) with a slider for every tunable, and
  island regeneration in about 240 ms.
- **Animals that walk the island.** An Allosaurus built entirely in code —
  body, neck, skull, hinged jaw, tail and limbs as jointed parts, animated by
  rotating those joints to a gait phase driven by distance travelled, so its
  feet do not slide at any speed. Nine and a half metres nose to tail, placed
  off steep and lethal ground, and dimensioned from the dev panel.

## Running it

```sh
cargo run            # development build
cargo run --release  # optimised build
```

The first build compiles Bevy from source and takes several minutes.
Subsequent builds are fast.

### Controls

`WASD` move, `Shift` sprint, `Ctrl` crouch, `Space` jump, `Esc` release the
mouse, `F1` tuning panel, `F12` screenshot, `F8` toggle noclip flight.

### Development flags

```sh
cargo run -- --shot            # screenshot after 2.5s, then keep running
cargo run -- --aerial          # look at the whole island from above
cargo run -- --view-volcano    # an aerial vantage over the volcano
cargo run -- --view-lake       # from the shore of a volcano-free island's lake
cargo run -- --seed 3          # pin a specific island
cargo run -- --shot --view-creature --bare   # side-on portrait of one animal
cargo run -- --benchmark       # measure frame times against the floor spec
cargo run -- --benchmark --igpu # ... on the integrated GPU
```

Screenshots and other local data are written to `userdata/`, which is not
committed.

## Relationship to the original games

This is an independent reimplementation and **not** affiliated with or
endorsed by the rights holders of the Carnivores series. It contains no code
or assets from the retail games, requires no original game files, and cannot
read their data formats. Every asset is either generated procedurally or
sourced from public-domain (CC0) libraries, credited in
`assets/CREDITS.md`.

## Licence

Project code is dual-licensed under MIT or Apache-2.0, at your option.
Third-party assets retain their own licences as recorded in
`assets/CREDITS.md`.
