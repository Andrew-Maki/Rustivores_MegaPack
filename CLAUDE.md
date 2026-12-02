# Rustivores MegaPack

A Rust/Bevy remake folding all four classic Carnivores games into one game.

**Read [RESUME_TOMORROW.md](RESUME_TOMORROW.md) first** — current state, known
issues, next actions, and open questions. Then [DESIGN.md](DESIGN.md) for the
locked decisions and roadmap. Do not re-litigate decisions recorded there.

## Hard-won rules — ignoring these costs hours

**Bevy 0.20 postdates the model's knowledge cutoff. Do not trust recall of its
API.** Read the real source under
`~/.cargo/registry/src/index.crates.io-*/bevy_*-0.20.1/src/`. Already bitten
by: `AmbientLight` is a component now (`GlobalAmbientLight` is the resource),
`CursorOptions` split out of `Window`, `CascadeShadowConfigBuilder` moved to
`bevy::light`, `TextFont::font_size` is a `FontSize` enum, `DirectionalLight`
uses `shadow_maps_enabled`.

**Check build success with `${PIPESTATUS[0]}`.** `cargo build | tail` reports
`tail`'s exit code, which is always 0 — a failed build will look like it
passed.

**This machine blocks TLS certificate revocation endpoints,** so cargo cannot
reach crates.io without `[http] check-revoke = false` in
`~/.cargo/config.toml` (already set). Pass `--ssl-no-revoke` to `curl`.
A network failure here is this, not a firewall.

**Never trust a frame rate without reading the adapter line in the HUD.** The
laptop has an RTX A2000 plus an Intel iGPU and DisplayLink displays; rendering
can silently land on the iGPU, and DisplayLink outputs cannot use the discrete
GPU at all.

**Verify visual changes by looking at them**, not by reasoning about the code:

```sh
cargo run -- --shot                  # writes userdata/screenshots/auto.png
cargo run -- --shot --view-volcano   # aerial vantage over the volcano
```

Then read the PNG. Several bugs this project has already shipped and fixed
were invisible in logs and obvious in a screenshot.

## Architecture

`src/world/heightfield.rs` is the **single authority on where the ground is**.
Terrain meshing, player collision, foliage placement, volcano siting and
later creature navigation and the minimap all read it. Nothing re-derives
terrain independently — that is what prevents chunk seams, floating trees and
players falling through the world. Keep it that way.

## Working agreements

- **Andrew does not hand-edit code or config to tune anything.** Every
  tunable lives in a `Resource` with a `Default` impl, destined for an
  in-game dev panel. Do not bury values in constants or expect him to open a
  file to balance the game.
- **Assets:** CC0 / public domain only, credited in `assets/CREDITS.md`.
  Nothing from the retail Carnivores games, ever — the repo is public.
- **Do not push to GitHub without an explicit go-ahead.** Commit locally
  freely. Repo-local git identity is already set to his GitHub noreply
  address; never commit with his real or work email.
