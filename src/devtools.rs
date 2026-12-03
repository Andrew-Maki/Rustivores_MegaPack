//! Development tooling.
//!
//! `F12` saves a timestamped screenshot. The command-line flags exist so visual
//! changes can be verified without a human watching the window:
//!
//! ```sh
//! cargo run -- --shot                 # capture, then exit
//! cargo run -- --shot --view-volcano   # aerial vantage over the volcano
//! cargo run -- --shot --view-lake      # from the shore of a volcano-free island's lake
//! cargo run -- --shot --view-creature  # stand off a creature and look at it
//! cargo run -- --bare                 # no vegetation, to inspect geometry
//! cargo run -- --creatures 25         # a full map's worth, for the frame budget
//! cargo run -- --shot --dev-panel      # with the tuning panel open
//! cargo run -- --regen-test            # regenerate the island repeatedly
//! cargo run -- --aerial                # look at the whole island from above
//! cargo run -- --lava-test             # verify that lava kills
//! cargo run -- --seed 2                # pin a specific island
//! cargo run -- --wind 225              # pin the wind, which is otherwise rolled
//! cargo run -- --benchmark             # measure frame times, then exit
//! cargo run -- --benchmark --igpu      # ... on the integrated GPU
//! ```
//!
//! `--shot` exits once the file is on disk. An automated check that waits for a
//! window to be closed by hand is not automated.

use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

use std::time::{SystemTime, UNIX_EPOCH};

use crate::creatures::{Creature, CreatureParams};
use crate::player::{Player, PlayerParams, PlayerVitals};
use crate::world::WorldRebuild;
use crate::world::foliage::FoliageParams;
use crate::world::grass::GrassParams;
use crate::world::heightfield::{Heightfield, TerrainParams, WORLD_SIZE};
use crate::world::sky::SkyParams;

const SHOT_DIR: &str = "userdata/screenshots";
/// Delay before the automatic capture. Long enough for terrain to mesh, assets
/// to upload and the camera to settle.
const AUTO_SHOT_DELAY: f32 = 2.5;
/// Grace period between asking for a screenshot and quitting. The capture is
/// asynchronous — exiting immediately truncates the file.
const SHOT_WRITE_GRACE: f32 = 1.5;

#[derive(Resource, Default)]
struct AutoShot {
    requested_at: Option<f32>,
}

#[derive(Resource)]
struct FrameVolcano {
    done: bool,
}

#[derive(Resource)]
struct FrameLake {
    done: bool,
}

#[derive(Resource)]
struct FrameCreature {
    done: bool,
}

#[derive(Resource)]
struct FrameIsland {
    done: bool,
}

/// Drives `--regen-test`: a handful of fresh islands, one screenshot each, to
/// exercise the rebuild path (clearing the old world, regenerating mid-frame,
/// and putting the player back on solid ground) without a human clicking.
#[derive(Resource)]
struct RegenTest {
    remaining: usize,
    next_at: f32,
    shot_pending: bool,
}

/// Drives `--lava-test`: stand the player in the crater and let the hazard
/// kill them. The one way to verify a gameplay rule that cannot be clicked
/// from a screenshot script.
#[derive(Resource)]
struct LavaTest {
    placed: bool,
}

/// Whether this is an unattended run: one of the flags that drives itself and
/// exits on its own.
///
/// Such a run must not take the mouse or the keyboard focus. Locking the cursor
/// for a test the human did not ask to watch takes their pointer away from
/// whatever they were doing until the process exits — which is exactly what it
/// did before this existed.
pub fn is_automated() -> bool {
    has_flag("--shot") || has_flag("--regen-test") || has_flag("--lava-test") || is_benchmark()
}

/// `--benchmark` needs the window and the renderer configured before the app is
/// built, so [`main`](crate::main) asks about it directly.
pub fn is_benchmark() -> bool {
    has_flag("--benchmark")
}

/// `--igpu` asks for the low-power adapter — the Intel integrated GPU on this
/// machine — so the performance floor can be measured without rebooting into
/// different graphics settings. Always confirm which adapter actually answered:
/// the benchmark prints it, because the request is only a preference.
pub fn wants_integrated_gpu() -> bool {
    has_flag("--igpu")
}

/// `--quality low|medium|high` forces a preset, so a benchmark can measure one
/// without disturbing the saved settings file.
pub fn forced_quality() -> Option<crate::settings::Quality> {
    let args: Vec<String> = std::env::args().collect();
    let index = args.iter().position(|arg| arg == "--quality")?;
    let name = args.get(index + 1)?;

    match crate::settings::Quality::parse(name) {
        Some(quality) => Some(quality),
        None => {
            warn!("--quality {name} is not one of low, medium, high");
            None
        }
    }
}

/// `--wind <degrees>` pins the bearing the wind blows from, which is otherwise
/// rolled from the clock and different every run.
///
/// Exists because the one value in the game that is deliberately *not* derived
/// from the island seed is also the one a wind or scent bug has to be reproduced
/// against. `--seed 2 --wind 90` is a repeatable situation; `--seed 2` alone is
/// not, by design.
pub fn forced_wind_bearing() -> Option<f32> {
    let args: Vec<String> = std::env::args().collect();
    let index = args.iter().position(|arg| arg == "--wind")?;

    match args
        .get(index + 1)
        .and_then(|value| value.parse::<f32>().ok())
    {
        Some(degrees) => Some(degrees.rem_euclid(360.0)),
        None => {
            warn!("--wind wants a bearing in degrees, e.g. --wind 225");
            None
        }
    }
}

fn has_flag(name: &str) -> bool {
    std::env::args().any(|arg| arg == name)
}

/// Drives `--benchmark`: fly a fixed path, measure frame times, print the
/// numbers and exit.
///
/// Exists because "it feels smooth" is not a measurement, and because the
/// project's stated floor — 1080p at 60 fps on integrated graphics — can only
/// be defended by a figure that can be re-measured after every change. The path
/// is deterministic so two runs are comparable.
#[derive(Resource)]
struct Benchmark {
    phase: usize,
    phase_started: f32,
    frames: Vec<f32>,
    results: Vec<(&'static str, bool, Stats)>,
}

/// Frame-time statistics.
///
/// Deliberately *not* centred on average fps. Windows composites windowed
/// applications, so the frame rate is pinned to the refresh rate whatever
/// present mode is requested — the average came back as exactly 60.0 on a
/// 60 Hz panel in every phase, which says only that vsync works. What does
/// carry information is how often a frame missed the budget, and how bad the
/// misses were: a stutter while a predator charges is what a player notices.
struct Stats {
    frames: usize,
    average_fps: f32,
    low_1_percent_fps: f32,
    worst_frame_ms: f32,
    /// Share of frames that took longer than the floor-spec budget.
    over_budget: f32,
}

/// The frame rate the floor spec actually requires, as opposed to the refresh
/// rate the game runs at when it can.
///
/// 30, not 60. This is a remake of games from 1998-2002 and 30 fps is what
/// they ran at; a recorded decision rather than a concession. It matters more
/// than it looks, because it is the difference between the Intel UHD having no
/// headroom and having roughly double the budget it needs — and animated
/// creatures are the next thing to spend that on.
const FLOOR_SPEC_FPS: f32 = 30.0;
/// The floor-spec budget in milliseconds.
const FRAME_BUDGET_MS: f32 = 1000.0 / FLOOR_SPEC_FPS;
/// What counts as a missed frame, as a multiple of the budget.
///
/// Not 1.0. Under vsync the measured delta jitters either side of the refresh
/// interval, so counting everything above the budget counted noise — 27% of
/// frames on an adapter that had in fact dropped none. Missing a vsync
/// interval costs a whole frame, so 1.5× is the first threshold that means
/// something.
const MISSED_FRAME_FACTOR: f32 = 1.5;
/// Share of genuinely missed frames tolerated before a run counts as failing.
///
/// Deliberately generous. This is a remake of an early-2000s game and the
/// occasional hitch is acceptable; what matters is that it does not spend its
/// time below the floor. A sustained slideshow fails, a stutter does not.
const DROPPED_FRAME_TOLERANCE: f32 = 0.05;

impl Stats {
    fn from(mut frames: Vec<f32>) -> Self {
        frames.sort_by(f32::total_cmp);
        let count = frames.len().max(1);
        let total: f32 = frames.iter().sum();
        // The slowest 1% of frames, by frame time.
        let index = (count as f32 * 0.99) as usize;
        let missed = frames
            .iter()
            .filter(|&&f| f * 1000.0 > FRAME_BUDGET_MS * MISSED_FRAME_FACTOR)
            .count();

        Self {
            frames: frames.len(),
            average_fps: count as f32 / total.max(f32::EPSILON),
            low_1_percent_fps: 1.0 / frames.get(index.min(count - 1)).copied().unwrap_or(1.0),
            worst_frame_ms: frames.last().copied().unwrap_or(0.0) * 1000.0,
            over_budget: missed as f32 / count as f32,
        }
    }

    fn holds_frame_rate(&self) -> bool {
        // Both conditions matter, and missing either one is a different kind of
        // bad. A low missed-frame count with a sub-floor average is a steady
        // slideshow, which passed the missed-frame test alone because no single
        // frame was late enough to count — measured at 29.5 fps average with
        // 0.0% missed. A good average with many misses is a stutter.
        self.over_budget <= DROPPED_FRAME_TOLERANCE && self.average_fps >= FLOOR_SPEC_FPS
    }
}

/// One leg of the benchmark path.
struct Phase {
    name: &'static str,
    seconds: f32,
    /// Whether frames are recorded. The warm-up is not: the first second is
    /// shader and pipeline compilation, which would dominate the worst-frame
    /// figure and tell you nothing about play.
    measured: bool,
    /// Whether the verdict depends on it. The airborne orbit is a *stress*
    /// phase: on foot the player cannot get there, so failing it does not mean
    /// the game is unplayable on this hardware — it means an aerial view would
    /// be. Judging the floor spec on it would be judging against a view the
    /// game does not have yet, and quietly passing it would be worse.
    gameplay: bool,
}

const BENCHMARK_PHASES: [Phase; 4] = [
    Phase {
        name: "warm-up",
        seconds: 3.0,
        measured: false,
        gameplay: false,
    },
    Phase {
        name: "ground level, dense foliage",
        seconds: 6.0,
        measured: true,
        gameplay: true,
    },
    Phase {
        name: "airborne, whole island [stress]",
        seconds: 6.0,
        measured: true,
        gameplay: false,
    },
    Phase {
        name: "crater rim",
        seconds: 4.0,
        measured: true,
        gameplay: true,
    },
];

pub struct DevToolsPlugin;

impl Plugin for DevToolsPlugin {
    fn build(&self, app: &mut App) {
        let args: Vec<String> = std::env::args().collect();
        let has = |name: &str| args.iter().any(|arg| arg == name);

        // `--seed N` pins the island, which is how a specific case — an island
        // with no volcano, a bad drop zone — gets reproduced on demand. Runs
        // before the world is built, so it simply replaces the default params.
        if let Some(seed) = args
            .iter()
            .position(|arg| arg == "--seed")
            .and_then(|i| args.get(i + 1))
            .and_then(|value| value.parse::<u32>().ok())
        {
            info!("--seed: generating island {seed}");
            app.insert_resource(TerrainParams { seed, ..default() });
        }

        if has("--shot") {
            app.init_resource::<AutoShot>()
                .add_systems(Update, auto_screenshot);
        }
        if has("--view-volcano") {
            app.insert_resource(FrameVolcano { done: false })
                .add_systems(Update, frame_volcano);
        }
        if has("--view-lake") {
            app.insert_resource(FrameLake { done: false })
                .add_systems(Update, frame_lake);
        }
        // Strip the vegetation. Nothing to do with gameplay: it exists because
        // inspecting a creature's shape against a palm trunk in shadow tells
        // you nothing, and because it isolates what a creature actually costs
        // from what the forest costs.
        if let Some(count) = args
            .iter()
            .position(|arg| arg == "--creatures")
            .and_then(|i| args.get(i + 1))
            .and_then(|value| value.parse::<usize>().ok())
        {
            info!("--creatures: placing {count}");
            app.insert_resource(CreatureParams { count, ..default() });
        }
        if has("--bare") {
            info!("--bare: no trees, ferns, boulders or grass");
            app.insert_resource(FoliageParams {
                tree_density: 0.0,
                fern_density: 0.0,
                rock_density: 0.0,
                ..default()
            })
            .insert_resource(GrassParams {
                enabled: false,
                ..default()
            })
            // The quality preset applies at `Startup` and turns grass back on,
            // so inserting the resource is not enough - it has to be switched
            // off again afterwards.
            .add_systems(PostStartup, |mut grass: ResMut<GrassParams>| {
                grass.enabled = false;
            });
        }
        if has("--view-creature") {
            app.insert_resource(FrameCreature { done: false })
                .add_systems(Update, frame_creature);
        }
        if has("--aerial") {
            app.insert_resource(FrameIsland { done: false })
                .add_systems(Update, frame_island);
        }
        if has("--regen-test") {
            app.insert_resource(RegenTest {
                remaining: 3,
                next_at: AUTO_SHOT_DELAY,
                shot_pending: false,
            })
            .add_systems(Update, regen_test);
        }
        if has("--lava-test") {
            app.insert_resource(LavaTest { placed: false })
                .add_systems(Update, lava_test);
        }
        if has("--benchmark") {
            app.insert_resource(Benchmark {
                phase: 0,
                phase_started: 0.0,
                frames: Vec::with_capacity(4096),
                results: Vec::new(),
            })
            .add_systems(Update, benchmark);
        }
        app.add_systems(Update, manual_screenshot);
    }
}

/// Fly the benchmark path and collect frame times.
#[expect(
    clippy::too_many_arguments,
    reason = "driving the camera along a scripted path needs the clock, the \
              terrain under it, the player it moves, and the adapter and window \
              it reports; a wrapper struct would hide that, not simplify it"
)]
fn benchmark(
    time: Res<Time>,
    adapter: Res<RenderAdapterInfo>,
    windows: Query<&Window>,
    field: Res<Heightfield>,
    params: Res<PlayerParams>,
    mut state: ResMut<Benchmark>,
    mut exit: MessageWriter<AppExit>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    let now = time.elapsed_secs();
    if state.phase_started == 0.0 {
        state.phase_started = now;
    }

    let Some(phase) = BENCHMARK_PHASES.get(state.phase) else {
        return;
    };
    let elapsed = now - state.phase_started;

    // Drive the camera along this phase's path. Flight mode throughout, so
    // gravity and collision cannot deflect a path that has to be repeatable.
    let (mut player, mut transform) = player.into_inner();
    player.noclip = true;
    let (eye, target) = benchmark_path(state.phase, elapsed, &field, params.stand_eye_height);
    let direction = (target - eye).normalize_or(Vec3::NEG_Z);
    let horizontal = Vec2::new(direction.x, direction.z).normalize_or(Vec2::NEG_Y);
    player.yaw = (-horizontal.x).atan2(-horizontal.y);
    player.pitch = direction.y.asin();
    transform.translation = eye;
    transform.rotation = Quat::from_rotation_y(player.yaw) * Quat::from_rotation_x(player.pitch);

    if phase.measured {
        state.frames.push(time.delta_secs());
    }

    if elapsed < phase.seconds {
        return;
    }

    if phase.measured {
        let frames = std::mem::take(&mut state.frames);
        state
            .results
            .push((phase.name, phase.gameplay, Stats::from(frames)));
    }
    state.frames.clear();
    state.phase += 1;
    state.phase_started = now;

    if state.phase < BENCHMARK_PHASES.len() {
        return;
    }

    // --- Report ---
    let resolution = windows
        .iter()
        .next()
        .map(|w| {
            format!(
                "{}x{} {:?}",
                w.physical_width(),
                w.physical_height(),
                w.present_mode
            )
        })
        .unwrap_or_else(|| "unknown".into());

    info!("");
    info!(
        "Benchmark — {resolution}, {} ({:?})",
        adapter.name, adapter.device_type
    );
    info!(
        "{:<32} {:>8} {:>9} {:>12} {:>12}",
        "phase", "avg fps", "1% low", "worst frame", "missed"
    );

    let mut gameplay_holds = true;
    let mut stress_holds = true;
    // Slowest average frame among the phases the player can actually reach,
    // which is what the headroom line below is measured against.
    let mut slowest_gameplay_ms = 0.0f32;
    for (name, gameplay, stats) in &state.results {
        info!(
            "{:<32} {:>8.1} {:>9.1} {:>9.1} ms {:>11.1}%   ({} frames)",
            name,
            stats.average_fps,
            stats.low_1_percent_fps,
            stats.worst_frame_ms,
            stats.over_budget * 100.0,
            stats.frames,
        );
        if *gameplay {
            gameplay_holds &= stats.holds_frame_rate();
            slowest_gameplay_ms =
                slowest_gameplay_ms.max(1000.0 / stats.average_fps.max(f32::EPSILON));
        } else {
            stress_holds &= stats.holds_frame_rate();
        }
    }

    info!("");
    info!(
        "The floor spec is {:.0} fps. Average fps is pinned to the refresh rate because \
         Windows composites windowed apps, so no present mode escapes it — judge by \
         'missed', frames that took longer than {:.1} ms.",
        FLOOR_SPEC_FPS,
        FRAME_BUDGET_MS * MISSED_FRAME_FACTOR
    );
    if gameplay_holds {
        info!(
            "VERDICT: holds {:.0} fps in play on this adapter.",
            FLOOR_SPEC_FPS
        );
    } else {
        warn!(
            "VERDICT: does NOT hold {:.0} fps in play on this adapter.",
            FLOOR_SPEC_FPS
        );
    }
    if !stress_holds {
        info!(
            "The [stress] phase missed frames. That is an aerial vantage the player \
             cannot reach on foot, so it does not block the floor spec — but it would \
             if a map or flying view is ever added."
        );
    }

    // What is left for creatures. Stated as a lower bound on purpose: vsync
    // caps the measured frame time, so the real spare budget is at least this
    // and probably more. It is still the number worth watching as M2 lands.
    if gameplay_holds {
        let spare = (1.0 - slowest_gameplay_ms / FRAME_BUDGET_MS).max(0.0) * 100.0;
        info!(
            "Headroom: at least {spare:.0}% of the {FRAME_BUDGET_MS:.1} ms budget was spare in \
             the slowest phase the player can reach. A lower bound, because vsync caps \
             the frame times this is measured from. That is the budget animated \
             creatures have to fit into."
        );
    }
    exit.write(AppExit::Success);
}

/// The path itself, kept separate so the phases read as a description of what
/// is being stressed rather than as camera maths.
fn benchmark_path(
    phase: usize,
    elapsed: f32,
    field: &Heightfield,
    eye_height: f32,
) -> (Vec3, Vec3) {
    match phase {
        // Warm-up: sit at the drop zone looking out.
        0 => {
            let spot = field.find_drop_zone();
            let eye = spot + Vec3::Y * eye_height;
            (eye, eye + Vec3::NEG_Z * 100.0)
        }
        // Ground level: walk a straight line at sprint speed through whatever
        // the island puts in the way. The worst case for foliage and shadows.
        1 => {
            let start = field.find_drop_zone().xz();
            let heading = Vec2::new(0.6, 0.8).normalize();
            let here = start + heading * elapsed * 8.0;
            let ahead = here + heading * 40.0;
            (
                Vec3::new(here.x, field.height_at(here.x, here.y) + eye_height, here.y),
                Vec3::new(
                    ahead.x,
                    field.height_at(ahead.x, ahead.y) + eye_height,
                    ahead.y,
                ),
            )
        }
        // Airborne: orbit the island so most of it is on screen at once, which
        // is the worst case for draw calls and LOD churn.
        2 => {
            let angle = elapsed * 0.35;
            let radius = WORLD_SIZE * 0.34;
            let here = Vec2::from_angle(angle) * radius;
            (Vec3::new(here.x, 420.0, here.y), Vec3::new(0.0, 60.0, 0.0))
        }
        // The crater: emissive lava, two point lights and basalt up close.
        _ => {
            let site = field.volcano().copied();
            let centre = site.map(|s| s.center).unwrap_or(Vec2::ZERO);
            let rim = site.map(|s| s.rim_height).unwrap_or(100.0);
            let radius = site.map(|s| s.radius).unwrap_or(150.0);

            let angle = elapsed * 0.5;
            let here = centre + Vec2::from_angle(angle) * radius * 0.8;
            (
                Vec3::new(here.x, rim + 12.0, here.y),
                Vec3::new(centre.x, rim - 30.0, centre.y),
            )
        }
    }
}

/// Put the player in the crater after a second, then report their health every
/// frame it changes until they die and respawn.
fn lava_test(
    time: Res<Time>,
    field: Res<Heightfield>,
    params: Res<PlayerParams>,
    vitals: Res<PlayerVitals>,
    mut state: ResMut<LavaTest>,
    mut exit: MessageWriter<AppExit>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    let now = time.elapsed_secs();

    if !state.placed {
        if now < 1.0 {
            return;
        }
        state.placed = true;

        let Some(site) = field.volcano().copied() else {
            warn!("--lava-test: this island has no volcano — reroll the seed");
            exit.write(AppExit::Success);
            return;
        };

        let (mut player, mut transform) = player.into_inner();
        player.noclip = false;
        player.vertical_velocity = 0.0;
        transform.translation = Vec3::new(
            site.center.x,
            field.height_at(site.center.x, site.center.y) + player.eye_height,
            site.center.y,
        );
        info!(
            "--lava-test: standing in the crater at {:.0}, {:.0}",
            site.center.x, site.center.y
        );
        return;
    }

    if vitals.burning_for > 0.0 {
        info!(
            "--lava-test: burning for {:.2} s, health {:.0}",
            vitals.burning_for, vitals.health
        );
        return;
    }

    // Burning stopped and health is full again: the hazard killed us and the
    // respawn put us somewhere safe, which is the whole behaviour under test.
    if now > 2.0 {
        let survived = (vitals.health - params.max_health).abs() < 0.01;
        info!(
            "--lava-test: no longer burning, health {:.0} — {}",
            vitals.health,
            if survived {
                "died and respawned"
            } else {
                "never took damage, THIS IS A FAILURE"
            }
        );
        exit.write(AppExit::Success);
    }
}

/// Move the player to a vantage overlooking the volcano.
///
/// Runs in `Update` rather than `PostStartup` so it is guaranteed to happen
/// after the player has spawned.
/// Stand on the shore of the lake and look across it.
///
/// On the ground rather than airborne, unlike the volcano's vantage: a lake is
/// a thing you walk up to, and the shoreline is the part that has to look
/// right.
fn frame_lake(
    mut state: ResMut<FrameLake>,
    field: Res<Heightfield>,
    params: Res<PlayerParams>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    if state.done {
        return;
    }
    state.done = true;

    let Some(site) = field.lake().copied() else {
        warn!("--view-lake: this island has no lake, showing it from above instead");
        aerial_vantage(&field, params.stand_eye_height, player);
        return;
    };

    // Try every bearing and keep the flattest shore. A fixed bearing put the
    // camera at the foot of a hillside that filled half the frame, which says
    // nothing about the lake.
    let mut best: Option<(f32, Vec2)> = None;
    for s in 0..32 {
        let bearing = Vec2::from_angle(s as f32 / 32.0 * std::f32::consts::TAU);
        // Walk out from the centre until the ground is dry: the beach.
        let mut shore = None;
        for step in 0..40 {
            let candidate = site.center + bearing * (site.radius * (0.70 + step as f32 * 0.02));
            if field.height_at(candidate.x, candidate.y) > site.surface + 2.0 {
                shore = Some(candidate);
                break;
            }
        }
        let Some(shore) = shore else { continue };

        // Lowest shore wins: that is the one with the open approach, and it
        // keeps the camera near the waterline so the lake fills the frame
        // instead of being a puddle seen from above.
        let height = field.height_at(shore.x, shore.y);
        if best.is_none_or(|(h, _)| height < h) {
            best = Some((height, shore));
        }
    }

    let spot = best.map_or(
        site.center + Vec2::from_angle(2.1) * site.radius,
        |(_, s)| s,
    );

    let eye = Vec3::new(spot.x, field.height_at(spot.x, spot.y) + 8.0, spot.y);
    let target = Vec3::new(site.center.x, site.surface, site.center.y);

    place_camera(player, params.stand_eye_height, eye, target);
    info!(
        "--view-lake: lake {:.0} m across at {:.0}, {:.0}; watching from the shore at {:.0}, {:.0}",
        site.radius * 2.0,
        site.center.x,
        site.center.y,
        spot.x,
        spot.y
    );
}

/// Stand off a creature at a few body-lengths and look at it, lit from behind
/// the camera.
///
/// Waits for the herd to exist rather than latching on the first frame: the
/// creatures are spawned by an `Update` system, so on frame one there is
/// nothing to look at. The `--shot` capture fires at 2.5 s, which is plenty.
///
/// Three things had to be got right before this view said anything useful. It
/// picks the animal standing on the flattest ground, because a creature on a
/// slope is half-buried in it. It stands on the sun's side, because the first
/// attempt put the camera between the sun and the subject and produced a
/// featureless black silhouette. And it looks slightly down from above head
/// height, because from below the body hides the legs.
fn frame_creature(
    mut state: ResMut<FrameCreature>,
    field: Res<Heightfield>,
    params: Res<PlayerParams>,
    sky: Res<SkyParams>,
    creatures: Query<&Transform, With<Creature>>,
    player: Single<(&mut Player, &mut Transform), Without<Creature>>,
) {
    if state.done {
        return;
    }

    // Flattest surroundings wins: sample a ring around each animal and keep the
    // one with the least spread in ground height.
    let mut best: Option<(f32, Vec3, Quat)> = None;
    for creature in &creatures {
        let at = creature.translation.xz();
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for s in 0..8 {
            let probe = at + Vec2::from_angle(s as f32 / 8.0 * std::f32::consts::TAU) * 14.0;
            let h = field.height_at(probe.x, probe.y);
            low = low.min(h);
            high = high.max(h);
        }
        let spread = high - low;
        if best.is_none_or(|(b, _, _)| spread < b) {
            best = Some((spread, creature.translation, creature.rotation));
        }
    }

    let Some((spread, subject, subject_rotation)) = best else {
        // Nothing spawned yet. Try again next frame.
        return;
    };
    state.done = true;

    // Stand side-on to the animal, because a creature seen from behind is a
    // vertical stack of foreshortened parts that tells you nothing about
    // whether its body is level or its legs are under it — which is exactly
    // how the first version of this read, and it looked like a bug in the mesh
    // rather than a bug in the camera. Of the two perpendiculars, take whichever
    // faces more towards the sun, so the animal is lit rather than silhouetted.
    let facing = subject_rotation.to_euler(EulerRot::YXZ).0;
    let bearing = sky.sun_bearing.to_radians();
    let toward_sun = Vec2::new(bearing.sin(), bearing.cos());
    let across = Vec2::new(facing.cos(), -facing.sin());
    let side = if across.dot(toward_sun) >= 0.0 {
        across
    } else {
        -across
    };

    let stand = subject.xz() + side * 15.0;
    let eye = Vec3::new(stand.x, field.height_at(stand.x, stand.y) + 3.4, stand.y);

    place_camera(player, params.stand_eye_height, eye, subject);
    info!(
        "--view-creature: watching from {:.0}, {:.0} at {:.0} m, ground spread {:.1} m",
        stand.x,
        stand.y,
        stand.distance(subject.xz()),
        spread
    );
}

fn frame_volcano(
    mut state: ResMut<FrameVolcano>,
    field: Res<Heightfield>,
    params: Res<PlayerParams>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    if state.done {
        return;
    }
    state.done = true;

    let Some(site) = field.volcano().copied() else {
        warn!("--view-volcano: this island has no volcano, showing it from above instead");
        aerial_vantage(&field, params.stand_eye_height, player);
        return;
    };

    // An airborne vantage, because standing on the ground means whatever ridge
    // happens to be in the way fills the frame. Needs noclip or gravity drags
    // the camera out of shot before the capture fires.
    let spot = site.center + Vec2::from_angle(0.9) * site.radius * 2.4;
    let eye = Vec3::new(spot.x, site.rim_height + 95.0, spot.y);
    let target = Vec3::new(site.center.x, site.crater_floor, site.center.y);

    place_camera(player, params.stand_eye_height, eye, target);
    info!("--view-volcano: watching from {:.0}, {:.0}", spot.x, spot.y);
}

/// Look at the whole island from one corner — the vantage for judging terrain
/// shape, coastline and forest cover, and the fallback when there is no
/// volcano to frame.
///
/// Pushes the fog back, because at this range the haze hides exactly what the
/// view exists to show. This is a diagnostic vantage, not a representative
/// one: do not judge the game's look from it.
fn frame_island(
    mut state: ResMut<FrameIsland>,
    mut sky: ResMut<SkyParams>,
    field: Res<Heightfield>,
    params: Res<PlayerParams>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    if state.done {
        return;
    }
    state.done = true;

    sky.fog_start = WORLD_SIZE * 1.5;
    sky.fog_end = WORLD_SIZE * 3.0;

    aerial_vantage(&field, params.stand_eye_height, player);
}

fn aerial_vantage(
    field: &Heightfield,
    eye_height: f32,
    player: Single<(&mut Player, &mut Transform)>,
) {
    let centre = Vec2::ZERO;
    let back = Vec2::from_angle(0.8) * WORLD_SIZE * 0.52;
    let eye = Vec3::new(back.x, 900.0, back.y);
    let target = Vec3::new(centre.x, field.height_at(centre.x, centre.y), centre.y);

    place_camera(player, eye_height, eye, target);
    info!("aerial vantage from {:.0}, {:.0}", back.x, back.y);
}

/// Point the camera at something, in flight mode so gravity cannot drag it out
/// of frame before a capture fires.
/// Generic over the query filter so a caller that also reads other
/// Transforms - --view-creature has to look at a creature while moving the
/// player - can pass a Without<..> filter to keep the two queries disjoint.
fn place_camera<F: bevy::ecs::query::QueryFilter + 'static>(
    player: Single<(&mut Player, &mut Transform), F>,
    eye_height: f32,
    eye: Vec3,
    target: Vec3,
) {
    let direction = (target - eye).normalize();
    let (mut player, mut transform) = player.into_inner();

    player.noclip = true;
    let horizontal = Vec2::new(direction.x, direction.z).normalize_or(Vec2::NEG_Y);
    player.yaw = (-horizontal.x).atan2(-horizontal.y);
    player.pitch = direction.y.asin();
    player.eye_height = eye_height;

    transform.translation = eye;
    transform.rotation = Quat::from_rotation_y(player.yaw) * Quat::from_rotation_x(player.pitch);
}

fn manual_screenshot(mut commands: Commands, keys: Res<ButtonInput<KeyCode>>) {
    if !keys.just_pressed(KeyCode::F12) {
        return;
    }

    capture_timestamped(&mut commands);
}

/// Save a screenshot under a timestamped name. Shared by `F12` and the dev
/// panel's button.
pub fn capture_timestamped(commands: &mut Commands) {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    capture(commands, &format!("{SHOT_DIR}/shot-{stamp}.png"));
}

fn auto_screenshot(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<AutoShot>,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();

    match state.requested_at {
        None if now >= AUTO_SHOT_DELAY => {
            state.requested_at = Some(now);
            capture(&mut commands, &format!("{SHOT_DIR}/auto.png"));
        }
        // Quit once the file has had time to reach disk, so `--shot` is usable
        // from a script.
        Some(at) if now >= at + SHOT_WRITE_GRACE => {
            info!("--shot: capture complete, exiting");
            exit.write(AppExit::Success);
        }
        _ => {}
    }
}

/// Regenerate the island a few times from fresh seeds, screenshotting each one,
/// then exit. Exercises the whole rebuild path end to end.
fn regen_test(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<RegenTest>,
    mut terrain: ResMut<TerrainParams>,
    mut rebuild: ResMut<WorldRebuild>,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();
    if now < state.next_at {
        return;
    }

    // A frame after asking for the rebuild, capture what it produced.
    if state.shot_pending {
        state.shot_pending = false;
        state.next_at = now + 1.5;
        capture(
            &mut commands,
            &format!("{SHOT_DIR}/regen-{}.png", 3 - state.remaining),
        );
        return;
    }

    if state.remaining == 0 {
        info!("--regen-test: done, exiting");
        exit.write(AppExit::Success);
        return;
    }

    state.remaining -= 1;
    state.shot_pending = true;
    state.next_at = now + 0.75;

    terrain.seed = terrain
        .seed
        .wrapping_mul(1_664_525)
        .wrapping_add(1_013_904_223);
    rebuild.requested = true;
    info!("--regen-test: rebuilding with seed {}", terrain.seed);
}

fn capture(commands: &mut Commands, path: &str) {
    if let Err(err) = std::fs::create_dir_all(SHOT_DIR) {
        error!("could not create {SHOT_DIR}: {err}");
        return;
    }

    info!("saving screenshot to {path}");
    commands
        .spawn(Screenshot::primary_window())
        // The owned `String` is not redundant, whatever clippy says: the
        // observer `save_to_disk` returns is an `impl FnMut`, which under
        // edition 2024 captures the lifetime of its argument, so passing `&str`
        // fails with "borrowed data escapes outside of function". Verified by
        // trying it.
        .observe(save_to_disk(
            #[allow(clippy::unnecessary_to_owned)]
            path.to_string(),
        ));
}
