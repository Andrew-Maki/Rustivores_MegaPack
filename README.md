# Rustivores MegaPack

A modern Rust remake that folds all four classic Carnivores games —
*Carnivores*, *Carnivores 2*, *Carnivores: Ice Age* and *Carnivores:
Cityscape* — into one game: four worlds, two rulesets, one engine.

Built with [Bevy](https://bevyengine.org). Targets Windows 10/11 at
1080p/60 on integrated graphics, scaling up on discrete GPUs.

> **Status: early development (milestone M0).** Not yet playable.
> See [DESIGN.md](DESIGN.md) for the full design record and roadmap.

## Running it

```sh
cargo run            # development build
cargo run --release  # optimised build
```

The first build compiles Bevy from source and takes several minutes.
Subsequent builds are fast.

### Controls

`WASD` move, `Shift` sprint, `Ctrl` crouch, `Space` jump, `Esc` release the
mouse, `F12` screenshot, `F8` toggle noclip flight.

### Development flags

```sh
cargo run -- --shot           # screenshot after 2.5s, then keep running
cargo run -- --view-volcano   # start at an aerial vantage over the volcano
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
