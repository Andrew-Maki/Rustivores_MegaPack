# Resume tomorrow

Working notes for picking this up cold. Design rationale lives in
[DESIGN.md](DESIGN.md); this file is state, gotchas and next actions.

Last session: **2026-12-01**. Milestone **M1 complete**, committed locally,
**nothing pushed yet**.

---

## 1. Where things stand

Two local commits on `main`:

| Commit | What |
|---|---|
| `ed6a56c` | Scaffold: Bevy 0.20 app, design record, licence policy |
| `61eb445` | M1: procedural island, plants, volcano, dev tooling |

`git remote` is already set to
`https://github.com/Andrew-Maki/Rustivores_MegaPack.git`, but **nothing has
been pushed** — that is waiting on an explicit go-ahead, since the first
commit sets the repo's public face.

### Verify it still works

```sh
cd C:\tools\rustivores
cargo run
```

Expect a window, a green island with palms and conifers, 60 fps, and an
NVIDIA RTX A2000 adapter line in the HUD. Rebuilds of our own code take
~15 s; Bevy itself is cached.

Controls: `WASD` move, `Shift` sprint, `Ctrl` crouch, `Space` jump,
`F8` noclip flight, `F12` screenshot, `Esc` release mouse.

```sh
cargo run -- --shot            # auto-screenshot to userdata/screenshots/auto.png
cargo run -- --view-volcano    # start airborne, overlooking the volcano
```

`--shot --view-volcano` together is the fastest way to eyeball a terrain or
lighting change without flying there by hand.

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

**Bevy 0.20 postdates the assistant's knowledge cutoff.** Do not trust recall
of its API. Read the real source at
`~/.cargo/registry/src/index.crates.io-*/bevy_*-0.20.1/src/`. Changes already
hit this session: `AmbientLight` is now a component with `GlobalAmbientLight`
as the resource; `CursorOptions` split out of `Window` into its own component;
`CascadeShadowConfigBuilder` moved to `bevy::light`; `TextFont::font_size`
takes a `FontSize` enum; `DirectionalLight` uses `shadow_maps_enabled`.

**Verify build success by exit code, not by eye.** `cargo build | tail` gives
you `tail`'s exit code, which is always 0. Use `${PIPESTATUS[0]}`.

---

## 3. What exists

```
src/
  main.rs              app + plugin registration
  util.rs              position hashing (deterministic variation)
  devtools.rs          screenshots, --shot, --view-volcano
  hud.rs               fps / adapter / position / surface readout
  player/mod.rs        first-person controller, heightfield collision, noclip
  world/
    heightfield.rs     THE source of truth: island generation, volcano
                       carving, surface classification, drop-zone finding
    terrain.rs         chunked meshing, 4 LODs, DropZone resource
    plants.rs          procedural meshes: MeshBuilder, palm, fern, conifer
    foliage.rs         scatter rules and placement
    volcano.rs         crater lava, flow tracing, emissive animation
    sky.rs             sun, ambient, distance fog
    water.rs           sea plane
```

**The architectural rule worth preserving:** `heightfield.rs` is the single
authority on where the ground is. Terrain meshing, player collision, foliage
placement, volcano siting and (later) creature navigation and the minimap all
read it. Nothing re-derives terrain independently. This is what prevents chunk
seams, players falling through the world, and trees floating.

Every tunable is already a `Resource` with a `Default` impl — `TerrainParams`,
`VolcanoParams`, `SkyParams`, `FoliageParams`, `LavaParams`, `PlayerParams` —
specifically so the dev panel can drive them with sliders. Nothing should
require editing source to tune.

---

## 4. Known issues and deferred work

Visual, in rough order of payoff:

1. **Terrain has no textures.** Vertex colour per surface type with a hash
   mottle. Large areas still read flat. Wants splat-mapped CC0 PBR textures;
   UVs are already generated and tiling every 8 m, so no re-meshing needed.
2. **The sky is flat blue and the fog is linear.** Bevy 0.20 has real
   atmospheric scattering, but `Atmosphere` now needs a `ScatteringMedium`
   asset (`ScatteringMedium::earth(..)` + `Atmosphere::earth(handle)`, both in
   `bevy_light::atmosphere`). Deliberately deferred mid-session rather than
   started late. Replace `DistanceFog` when adopting it.
3. **Hairline cracks between terrain LOD levels.** Mitigated by pushing LOD
   transitions far out, not actually fixed. Needs edge skirts or stitching.
4. **Terrain detail is limited by a 4 m grid**, so features smaller than ~8 m
   cannot exist in geometry. Normal maps are the cheap answer.
5. **Lava is a scrolling UV + emissive pulse**, not a flow shader. Reads fine
   at distance, thin up close. No steam where it meets the sea.
6. **No audio at all yet** — including the SFX/music buses and their toggles,
   which are a stated requirement.

---

## 5. Next actions

Agreed next milestone is **M2 — Life**: one species end to end. That means
navigation, the shared perception system (sight cones with occlusion, scent
advected by wind, sound attenuated by surface), utility-scored behaviour
selection, and flight-versus-pursuit from temperament data. It is the
foundation both Hunt and Siege modes sit on, so it is worth building
carefully rather than fast.

**Recommended first move, though:** build the egui dev tuning panel *before*
M2. Reasons — every params struct is already shaped for it; tuning animal
behaviour without live sliders means a rebuild per guess, which is slow and
rules out the person directing the project doing any tuning himself; and it
makes the outstanding M1 lighting and foliage tweaks a two-minute job instead
of a code change each. Add `bevy_egui` 0.43 and `bevy-inspector-egui` 0.38
(both confirmed to support Bevy 0.20).

Then, in order: CC0 asset pipeline (first real creature mesh, plus
`assets/CREDITS.md` discipline), M2 systems, terrain texturing.

---

## 6. Open questions

1. **Push to GitHub now?** Local commits are ready; the remote is configured.
   Needs a yes.
2. **Species rosters.** `DESIGN.md` records them as our own design choices,
   not reconstructions — the exact creature lists of the originals,
   especially Cityscape's, were not reliably recalled and were not verified.
   If specific animals from any of the four games are wanted, name them.
3. **Volcano behaviour.** Currently a static landmark that is always present
   on an island. Open: should it ever erupt, should lava be lethal to walk
   into, and should some islands simply not have one?
4. **Island size.** 2 km square. The originals felt larger. Easy to change
   (`WORLD_SIZE` plus grid constants) but it costs memory and generation time
   quadratically, so worth deciding before content is built on top.
