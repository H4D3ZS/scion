//! `scion bench`: deterministic frame-time benchmarks with budget assertions.
//!
//! Each scenario (see `scion_ui::bench`) drives itself from the virtual clock, so every run does
//! the same work:
//!
//! - `--platform ios` (default on macOS): builds the package for the booted Simulator in release
//!   with the `devtools` feature, launches it with `SCION_BENCH=<scenario>`, and reads real vsync
//!   telemetry over `DevTools` after a warm-up.
//! - `--platform android`: builds and installs the debug APK, launches it with the
//!   `scion.bench` extra, and reads telemetry through `adb forward`.
//! - `--platform host`: runs the scenario in-process with the mock text measurer and times the
//!   Rust work per frame (state + layout); no display, so frame time is Rust work. Deterministic
//!   enough for CI.
//!
//! Output: P50 / P95 / P99 / P99.9 frame times, dropped vsyncs and peak RSS per scenario, plus
//! a pass / fail against `--max-p99-ms` (and optional `--max-dropped`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use scion_core::devtools::{FrameSample, FrameStats, json};
use scion_core::{EventKind, EventPayload, MotionClock, MotionEngine, MotionRequest, Runtime, Viewport};
use scion_layout::motion::MotionKind;
use scion_layout::{LayoutEngine, MockTextMeasurer};
use scion_ui::bench::Scenario;

use crate::android_package;
use crate::dev::app_options;
use crate::devtools::{Client, DEVICE_PORT, collect_frames, forward_android};
use crate::paths::find_adb;
use crate::ship::ShipPlatform;

/// Where a benchmark runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchPlatform {
    /// In-process, no display.
    Host,
    /// Booted iOS Simulator.
    Ios,
    /// Attached Android device / emulator.
    Android,
}

/// Benchmark options.
#[derive(Clone, Debug)]
pub struct BenchOptions {
    /// Scenarios to run.
    pub scenarios: Vec<Scenario>,
    /// Target.
    pub platform: BenchPlatform,
    /// Measured seconds per scenario (after warm-up).
    pub seconds: f64,
    /// Fail when a scenario's P99 frame time exceeds this.
    pub max_p99_ms: Option<f64>,
    /// Fail when a scenario drops more frames than this.
    pub max_dropped: Option<usize>,
    /// Fail when P99 exceeds this multiple of the frame budget at the measured refresh rate.
    pub budget_multiplier: Option<f64>,
    /// Refresh rate host runs simulate (device runs measure the real one).
    pub host_hz: f32,
    /// App package that calls `scion_ui::bench::mount_from_env` (device runs).
    pub package: String,
    /// Workspace root.
    pub project_root: PathBuf,
    /// Use a debug build on device instead of release + `devtools`.
    pub debug: bool,
}

/// One scenario's result.
#[derive(Clone, Debug, PartialEq)]
pub struct ScenarioReport {
    /// Scenario.
    pub scenario: Scenario,
    /// Statistics over the measured frames.
    pub stats: FrameStats,
    /// Failed budgets, empty when it passed.
    pub failures: Vec<String>,
}

impl ScenarioReport {
    /// Checks `stats` against the budgets in `opts`.
    #[must_use]
    pub fn judge(scenario: Scenario, stats: FrameStats, opts: &BenchOptions) -> Self {
        let mut failures = Vec::new();
        if stats.frames == 0 {
            failures.push("no frames recorded".to_string());
        }
        if let Some(max) = opts.max_p99_ms
            && stats.p99_ms > max
        {
            failures.push(format!("p99 {:.2}ms > {max:.2}ms", stats.p99_ms));
        }
        if let Some(max) = opts.max_dropped
            && stats.dropped > max
        {
            failures.push(format!("{} dropped > {max}", stats.dropped));
        }
        if let Some(multiplier) = opts.budget_multiplier {
            let hz = if stats.active_hz > 0 { f32::from(stats.active_hz) } else { opts.host_hz };
            let limit = f64::from(scion_core::display::budget_us(hz)) / 1000.0 * multiplier;
            if stats.p99_ms > limit {
                failures.push(format!("p99 {:.2}ms > {multiplier} x {hz:.0}Hz budget ({limit:.2}ms)", stats.p99_ms));
            }
        }
        Self { scenario, stats, failures }
    }

    /// JSON object for `--json`.
    #[must_use]
    pub fn json(&self) -> String {
        let failures: Vec<String> = self.failures.iter().map(|f| json::string(f)).collect();
        format!(
            "{{\"scenario\":{},\"passed\":{},\"failures\":[{}],\"stats\":{}}}",
            json::string(self.scenario.name()),
            self.failures.is_empty(),
            failures.join(","),
            json::stats(&self.stats)
        )
    }
}

/// A phone-sized viewport for host runs (iPhone 16 Pro points at 3x).
#[must_use]
pub fn host_viewport() -> Viewport {
    Viewport { width: 402.0, height: 874.0, scale_factor: 3.0, ..Viewport::default() }
}

/// Runs `scenario` in-process for `frames` virtual frames at `hz` and times the Rust work of each.
///
/// The loop mirrors what a native host does every vsync: advance the clock, apply what the
/// scenario's timers changed, lay out, then drain the motion requests the frame enqueued and step
/// the engine. The registrations only a mounter can honour (exits, FLIP transitions, pan and
/// scroll bindings) are dropped here, because a host run has no views to animate; everything an
/// app starts with `animate(..).play()` runs exactly as it does on a phone, minus the native
/// property writes.
///
/// `cpu_permille` stays `0`: reading process CPU time needs an FFI call this crate forbids, so CPU
/// utilization is a device measurement (`scion-ios`, `scion-android`).
#[must_use]
pub fn run_host(scenario: Scenario, frames: usize, hz: f32) -> Vec<FrameSample> {
    scion_core::devtools::mark_process_start();
    let budget = scion_core::display::budget_us(hz);
    let mut frame_clock = scion_core::display::FrameClock::new();
    let frame_ns = 1_000_000_000_f64 / f64::from(hz.max(1.0));
    let _ = frame_clock.advance(0);
    let _ = scion_layout::motion::drain();
    let fresh = || {
        let mut rt = Runtime::with_viewport(host_viewport());
        scenario.mount(&mut rt);
        rt
    };
    let mut rt = fresh();
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let _ = rt.flush_mutations();
    let _ = layout.compute(&mut rt, &mut measurer);
    let mut engine = MotionEngine::new();
    let mut motion_clock = MotionClock::new();
    let mut out = Vec::with_capacity(frames);
    for frame in 1..=frames {
        if frame == 1 {
            scion_core::devtools::mark_first_frame();
        }
        let start = Instant::now();
        if scion_layout::lifecycle::take_rebuild_request() {
            // As the platforms do: reconcile onto what is mounted, remount only if the tree changed.
            let mut next = fresh();
            if next.adopt_mounted_from(&rt) {
                scion_layout::motion::retain_restyles();
            } else {
                layout = LayoutEngine::new();
            }
            rt = next;
        }
        rt.advance_clock(frame_clock.advance((frame as f64 * frame_ns) as u64));
        // Stand in for the native scroll view: a programmatic scroll comes back as a scroll event.
        for command in scion_layout::motion::drain() {
            if let MotionKind::ScrollTo { y, .. } = command.kind
                && let Some(&handler) = rt.get_node(command.node).and_then(|n| n.event_handlers.get(&EventKind::Scroll))
            {
                rt.dispatch_event(handler, EventPayload::Scroll { x: 0.0, y });
            }
        }
        let ops = rt.flush_mutations();
        let state_us = start.elapsed().as_micros();
        let layout_start = Instant::now();
        if rt.is_layout_dirty() || !ops.is_empty() {
            let _ = layout.compute(&mut rt, &mut measurer);
        }
        let layout_us = layout_start.elapsed().as_micros();
        let motion_start = Instant::now();
        step_motion(&mut rt, &mut engine, &mut motion_clock, frame as f64 * frame_ns / 1e9);
        let motion_us = motion_start.elapsed().as_micros();
        out.push(FrameSample {
            frame: frame as u64,
            budget_us: budget,
            active_hz: hz.round() as u16,
            max_hz: hz.round() as u16,
            rust_state_us: u32::try_from(state_us).unwrap_or(u32::MAX),
            taffy_layout_us: u32::try_from(layout_us).unwrap_or(u32::MAX),
            motion_step_us: u32::try_from(motion_us).unwrap_or(u32::MAX),
            input_latency_us: scion_core::devtools::take_input_latency_us(),
            mutation_ops: ops.len() as u32,
            native_views: rt.node_count() as u32,
            rss_bytes: current_rss_bytes(),
            ..FrameSample::default()
        });
    }
    out
}

/// One vsync of motion: starts what the frame enqueued, integrates every running spring and
/// timeline, and runs the completion callbacks of the plays that ended.
fn step_motion(rt: &mut Runtime, engine: &mut MotionEngine, clock: &mut MotionClock, now_secs: f64) {
    for request in scion_core::drain_requests() {
        match request {
            MotionRequest::Play(play) => engine.play(play),
            MotionRequest::Cancel(id) => engine.cancel(id),
            MotionRequest::Finish(id) => engine.finish(id),
            // Exits, FLIP transitions and gesture bindings need a mounter's views; see `run_host`.
            _ => {}
        }
    }
    if engine.is_idle() {
        clock.reset();
    } else {
        let dt = clock.tick(now_secs);
        let _ = engine.step(dt);
    }
    if rt.end_plays(engine.take_ended()) {
        let _ = rt.flush_mutations();
    }
}

/// This process's resident set size via `ps` (host runs), `0` if unavailable.
#[must_use]
pub fn current_rss_bytes() -> u64 {
    thread_local! {
        static LAST: std::cell::Cell<(u64, Option<Instant>)> = const { std::cell::Cell::new((0, None)) };
    }
    LAST.with(|last| {
        let (value, at) = last.get();
        if at.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return value;
        }
        let value = Command::new("ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()
            .ok()
            .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok())
            .map_or(0, |kib| kib * 1024);
        last.set((value, Some(Instant::now())));
        value
    })
}

fn package_dir(root: &Path, package: &str) -> Option<PathBuf> {
    let out = Command::new("cargo").args(["metadata", "--no-deps", "--format-version", "1"]).current_dir(root).output().ok()?;
    let meta: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    meta["packages"].as_array()?.iter().find(|p| p["name"] == package).and_then(|p| {
        Path::new(p["manifest_path"].as_str()?).parent().map(Path::to_path_buf)
    })
}

/// The `--features` that turn on `DevTools` for `package`: its own `devtools` feature, else the
/// umbrella `scion` or `scion-ui` dependency's.
fn devtools_feature(root: &Path, package: &str) -> String {
    let manifest = package_dir(root, package).and_then(|d| std::fs::read_to_string(d.join("Cargo.toml")).ok()).unwrap_or_default();
    if manifest.lines().any(|l| l.trim_start().starts_with("devtools")) {
        "devtools".to_string()
    } else if manifest.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with("scion =")
            || t.starts_with("scion.")
            || t.starts_with("scion-framework =")
            || t.starts_with("scion-framework.")
    }) {
        "scion/devtools".to_string()
    } else {
        "scion-ui/devtools".to_string()
    }
}

fn wait_for_devtools(port: u16, timeout: Duration) -> Result<Client, String> {
    let deadline = Instant::now() + timeout;
    loop {
        match Client::connect(port) {
            Ok(client) => return Ok(client),
            Err(e) if Instant::now() >= deadline => return Err(format!("the app's DevTools server never came up on {port}: {e}")),
            Err(_) => std::thread::sleep(Duration::from_millis(250)),
        }
    }
}

fn run_ios(opts: &BenchOptions, scenario: Scenario) -> Result<Vec<FrameSample>, String> {
    let profile = if opts.debug { "debug" } else { "release" };
    let bin = crate::build_cache::ScionCargoRunner::detect(crate::build_cache::BuildKind::Cross, &opts.project_root)
        .target_dir()
        .join("aarch64-apple-ios-sim")
        .join(profile)
        .join(&opts.package);
    let bundle_id = app_options(ShipPlatform::Ios, &opts.package, &opts.project_root)?.resolved_bundle_id();
    let _ = Command::new("xcrun").args(["simctl", "terminate", "booted", &bundle_id]).stderr(std::process::Stdio::null()).status();
    // The Simulator shares the Mac's network stack: give this launch its own free port so a
    // stale app holding the default port can never answer instead.
    let port = free_port().unwrap_or(DEVICE_PORT);
    let out = Command::new("xcrun")
        .args(["simctl", "launch", "booted", &bundle_id])
        .env("SIMCTL_CHILD_SCION_BENCH", scenario.name())
        .env("SIMCTL_CHILD_SCION_PERF_OVERLAY", "0")
        .env("SIMCTL_CHILD_SCION_DEVTOOLS_PORT", port.to_string())
        .output()
        .map_err(|e| format!("simctl: {e}"))?;
    if !out.status.success() {
        return Err(format!("could not launch {bundle_id} on the booted Simulator (is it installed?) [{}]", bin.display()));
    }
    // `simctl launch` prints `<bundle id>: <pid>`.
    let pid = String::from_utf8_lossy(&out.stdout).rsplit(':').next().and_then(|p| p.trim().parse::<u64>().ok());
    let frames = measure(opts, port, pid)?;
    let _ = Command::new("xcrun").args(["simctl", "terminate", "booted", &bundle_id]).stderr(std::process::Stdio::null()).status();
    Ok(frames)
}

fn build_ios(opts: &BenchOptions) -> Result<(), String> {
    let triple = "aarch64-apple-ios-sim";
    let target = crate::xcode::adapters::Target::new(triple, !opts.debug);
    let adapters = crate::xcode::adapters::prepare("scion bench", &opts.project_root, &opts.package, target)?;
    let runner = crate::build_cache::ScionCargoRunner::detect(crate::build_cache::BuildKind::Cross, &opts.project_root);
    let mut cmd = runner.command();
    cmd.args([adapters.verb(), "--target", triple, "-p", &opts.package]).current_dir(&opts.project_root);
    if !opts.debug {
        let feature = devtools_feature(&opts.project_root, &opts.package);
        crate::lockfile::require_features(&opts.project_root, &opts.package, &feature, triple)?;
        cmd.args(["--release", "--features", &feature]);
    }
    adapters.finish(&mut cmd, &opts.package);
    let _lock = crate::build_lock::hold(&opts.project_root, Some(runner.target_dir()), "scion bench")?;
    if !crate::build_lock::status(&mut cmd).map_err(|e| format!("cargo: {e}"))?.success() {
        return Err(crate::lockfile::why(&opts.project_root, "iOS Simulator build failed".to_string()));
    }
    let profile = if opts.debug { "debug" } else { "release" };
    let bin = runner.target_dir().join("aarch64-apple-ios-sim").join(profile).join(&opts.package);
    let bundle = crate::dev::stage_ios_app(&opts.project_root, &opts.package, &bin)?;
    let installed = Command::new("xcrun")
        .args(["simctl", "install", "booted", &bundle.display().to_string()])
        .status()
        .is_ok_and(|s| s.success());
    if installed { Ok(()) } else { Err("simctl install failed (boot a Simulator first)".to_string()) }
}

fn build_android(opts: &BenchOptions) -> Result<(), String> {
    let device = android_package::debug_device()?;
    let app = app_options(ShipPlatform::Android, &opts.package, &opts.project_root)?;
    let apk = android_package::build_debug_apk(&app, &android_package::abi_of(Some(&device.id)), None)?;
    android_package::install(&device.id, &apk, &app.resolved_bundle_id())
}

fn run_android(opts: &BenchOptions, scenario: Scenario) -> Result<Vec<FrameSample>, String> {
    let app_id = app_options(ShipPlatform::Android, &opts.package, &opts.project_root)?.resolved_bundle_id();
    let adb = find_adb().ok_or("adb not found: install the Android SDK platform-tools")?;
    let _ = Command::new(&adb).args(["shell", "am", "force-stop", &app_id]).status();
    let started = Command::new(&adb)
        .args(["shell", "am", "start", "-n", &format!("{app_id}/dev.scion.runner.ScionActivity"), "--es", "scion.bench", scenario.name()])
        .status()
        .is_ok_and(|s| s.success());
    if !started {
        return Err(format!("could not start {app_id} (is it installed? `scion dev --platform android --once`)"));
    }
    if !forward_android(DEVICE_PORT) {
        return Err("adb forward failed".to_string());
    }
    let frames = measure(opts, DEVICE_PORT, None)?;
    let _ = Command::new(&adb).args(["shell", "am", "force-stop", &app_id]).status();
    Ok(frames)
}

thread_local! {
    /// Startup milliseconds from the last device app `hello`, for the report of the run it belongs to.
    static DEVICE_STARTUP_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// Startup reported by the device app connected to most recently.
fn device_startup_ms() -> f64 {
    DEVICE_STARTUP_MS.with(std::cell::Cell::get)
}

/// Takes the app's startup time from a `hello`, keeping the first non-zero answer of the run.
///
/// An app answers `startup_us` as `0` until its first frame has been committed, and `scion bench`
/// connects while the app is still starting, so the handshake that opens the stream usually asks
/// too early. [`measure`] asks a second time once frames are flowing.
fn note_device_startup(hello: &str) {
    let ms = json::get_u64(hello, "startup_us").map_or(0.0, |us| us as f64 / 1000.0);
    if ms > 0.0 {
        DEVICE_STARTUP_MS.with(|cell| cell.set(ms));
    }
}

fn free_port() -> Option<u16> {
    std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).ok()?.local_addr().ok().map(|a| a.port())
}

/// Connects (checking the app's pid when known), discards a 1.5s warm-up, then records
/// `opts.seconds` of frames.
fn measure(opts: &BenchOptions, port: u16, pid: Option<u64>) -> Result<Vec<FrameSample>, String> {
    let client = wait_for_devtools(port, Duration::from_secs(20))?;
    DEVICE_STARTUP_MS.with(|cell| cell.set(0.0));
    note_device_startup(&client.hello);
    if let Some(pid) = pid
        && json::get_u64(&client.hello, "pid") != Some(pid)
    {
        return Err(format!("connected to the wrong app on port {port}: {}", client.hello));
    }
    let _ = collect_frames(&client, Duration::from_millis(1_500));
    // Frames have flowed, so the app now knows its startup time even if it did not at the handshake.
    if device_startup_ms() == 0.0
        && let Ok(second) = Client::connect(port)
    {
        note_device_startup(&second.hello);
    }
    let frames = collect_frames(&client, Duration::from_secs_f64(opts.seconds));
    if frames.is_empty() { Err("no frames streamed".to_string()) } else { Ok(frames) }
}

/// Runs every requested scenario.
///
/// # Errors
/// Build, install, launch or connection failures.
pub fn run(opts: &BenchOptions) -> Result<Vec<ScenarioReport>, String> {
    match opts.platform {
        BenchPlatform::Ios => build_ios(opts)?,
        BenchPlatform::Android => build_android(opts)?,
        BenchPlatform::Host => {}
    }
    let mut reports = Vec::new();
    for &scenario in &opts.scenarios {
        let frames = match opts.platform {
            BenchPlatform::Host => run_host(scenario, (opts.seconds * f64::from(opts.host_hz)).round().max(1.0) as usize, opts.host_hz),
            BenchPlatform::Ios => run_ios(opts, scenario)?,
            BenchPlatform::Android => run_android(opts, scenario)?,
        };
        let mut stats = FrameStats::from_samples(&frames);
        stats.startup_ms = match opts.platform {
            BenchPlatform::Host => scion_core::devtools::startup_ms(),
            // Device runs read it from the app's `hello`, recorded while measuring.
            _ => device_startup_ms(),
        };
        if opts.platform == BenchPlatform::Host {
            // No display: a frame whose Rust work alone overruns the budget would have dropped.
            stats.dropped = frames
                .iter()
                .filter(|f| f64::from(f.work_us()) > f64::from(f.budget_us) * scion_core::devtools::JANK_FACTOR)
                .count();
        }
        reports.push(ScenarioReport::judge(scenario, stats, opts));
    }
    Ok(reports)
}

/// A table of reports for the terminal.
#[must_use]
pub fn table(reports: &[ScenarioReport]) -> String {
    let mut out = format!(
        "{:<20} {:>9} {:>7} {:>8} {:>8} {:>8} {:>8} {:>7} {:>9}  result\n",
        "scenario", "Hz", "frames", "p50 ms", "p95 ms", "p99 ms", "p99.9", "dropped", "peak MB"
    );
    for r in reports {
        let s = &r.stats;
        out.push_str(&format!(
            "{:<20} {:>9} {:>7} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>7} {:>9.1}  {}\n",
            r.scenario.name(), format!("{}/{}", s.active_hz, s.max_hz), s.frames, s.p50_ms, s.p95_ms, s.p99_ms, s.p999_ms, s.dropped,
            s.peak_rss_bytes as f64 / 1_048_576.0,
            if r.failures.is_empty() { "PASS".to_string() } else { format!("FAIL ({})", r.failures.join("; ")) }
        ));
    }
    out
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// Parses `scion bench` arguments.
///
/// # Errors
/// Unknown scenario or platform.
pub fn parse_args(args: &[String], project_root: PathBuf) -> Result<BenchOptions, String> {
    let value_flags = ["--platform", "--seconds", "--max-p99-ms", "--max-dropped", "--package", "--budget-multiplier", "--hz"];
    let mut scenarios = Vec::new();
    let mut skip = false;
    for arg in args {
        if skip {
            skip = false;
            continue;
        }
        if value_flags.contains(&arg.as_str()) {
            skip = true;
            continue;
        }
        if arg.starts_with("--") {
            continue;
        }
        scenarios.push(Scenario::parse(arg).ok_or_else(|| {
            format!("unknown scenario '{arg}' (expected: {})", Scenario::ALL.map(Scenario::name).join(", "))
        })?);
    }
    if scenarios.is_empty() {
        scenarios = Scenario::ALL.to_vec();
    }
    let platform = match flag(args, "--platform").as_deref() {
        Some("host") => BenchPlatform::Host,
        Some("ios") => BenchPlatform::Ios,
        Some("android") => BenchPlatform::Android,
        None if cfg!(target_os = "macos") => BenchPlatform::Ios,
        None => BenchPlatform::Host,
        Some(other) => return Err(format!("unknown platform '{other}' (expected ios, android or host)")),
    };
    Ok(BenchOptions {
        scenarios,
        platform,
        seconds: flag(args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(5.0),
        max_p99_ms: flag(args, "--max-p99-ms").and_then(|s| s.parse().ok()),
        max_dropped: flag(args, "--max-dropped").and_then(|s| s.parse().ok()),
        budget_multiplier: flag(args, "--budget-multiplier").and_then(|s| s.parse().ok()),
        host_hz: flag(args, "--hz").and_then(|s| s.parse().ok()).filter(|hz: &f32| *hz > 0.0).unwrap_or(120.0),
        package: flag(args, "--package").unwrap_or_else(|| "scion-gallery".to_string()),
        project_root,
        debug: args.iter().any(|a| a == "--debug"),
    })
}

/// `scion bench` entry point; exit code 1 when any scenario misses its budget.
pub fn main(args: &[String]) -> i32 {
    let root = std::env::current_dir().unwrap_or_default();
    let opts = match parse_args(args, root) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("scion bench: {e}");
            return 2;
        }
    };
    match run(&opts) {
        Ok(reports) => {
            if args.iter().any(|a| a == "--json") {
                let body: Vec<String> = reports.iter().map(ScenarioReport::json).collect();
                println!("{{\"platform\":\"{:?}\",\"seconds\":{},\"scenarios\":[{}]}}", opts.platform, opts.seconds, body.join(","));
            } else {
                print!("{}", table(&reports));
            }
            i32::from(reports.iter().any(|r| !r.failures.is_empty()))
        }
        Err(e) => {
            eprintln!("scion bench: {e}");
            1
        }
    }
}
