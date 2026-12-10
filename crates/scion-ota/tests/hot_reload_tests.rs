//! `scion dev` hot reload / hot restart contract, run against real `.wasm` builds of
//! `examples/hot-fixture` (each Cargo feature compiles a distinct module).
#![cfg(debug_assertions)]

use std::collections::HashMap;
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};

use scion_core::hot::protocol::DiagnosticKind;
use scion_core::{EventKind, EventPayload, HandlerId, MutationOp, Runtime, Viewport};
use scion_layout::MockTextMeasurer;
use scion_ota::OtaSession;
use scion_ota::hot::{HotSwap, Previous};

/// Built modules by `(feature, release)`.
type ModuleCache = Mutex<HashMap<(String, bool), Vec<u8>>>;

fn workspace_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Builds `examples/hot-fixture` for `wasm32-unknown-unknown` with `feature` (debug unless
/// `release`) and returns the module bytes.
fn fixture(feature: &str, release: bool) -> Vec<u8> {
    static CACHE: OnceLock<ModuleCache> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(bytes) = cache.get(&(feature.to_string(), release)) {
        return bytes.clone();
    }
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut cmd = Command::new(cargo);
    cmd.current_dir(workspace_root())
        .args(["build", "-p", "hot-fixture", "--lib", "--target", "wasm32-unknown-unknown", "--message-format=json", "--features", feature]);
    if release {
        cmd.arg("--release");
    }
    let out = cmd.output().expect("run cargo");
    assert!(out.status.success(), "fixture build failed:\n{}", String::from_utf8_lossy(&out.stderr));
    let wasm = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["reason"] == "compiler-artifact" && v["target"]["name"] == "hot_fixture")
        .flat_map(|v| v["filenames"].as_array().cloned().unwrap_or_default())
        .filter_map(|f| f.as_str().map(str::to_string))
        .find(|f| f.ends_with(".wasm"))
        .expect("no .wasm artifact");
    let bytes = std::fs::read(wasm).unwrap();
    cache.insert((feature.to_string(), release), bytes.clone());
    bytes
}

fn viewport() -> Viewport {
    Viewport { width: 390.0, height: 844.0, scale_factor: 3.0, ..Viewport::default() }
}

fn measurer() -> Box<dyn scion_layout::TextMeasurer> {
    Box::new(MockTextMeasurer::new())
}

/// The handler bound to `event` on the view showing `label` (or the first text input).
fn handler(hot: &HotSwap, ops_seen: &[MutationOp], label: Option<&str>, event: EventKind) -> HandlerId {
    ops_seen
        .iter()
        .rev()
        .find_map(|op| match op {
            MutationOp::BindEvent { id, event: e, handler_id } if *e == event && label.is_none_or(|l| hot.mirror().text(*id) == Some(l)) => Some(*handler_id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {event:?} handler for {label:?}"))
}

struct App {
    hot: HotSwap,
    session: OtaSession,
    log: Vec<MutationOp>,
}

impl App {
    fn boot(wasm: &[u8]) -> Self {
        let mut session = OtaSession::instantiate_dev(wasm, measurer()).unwrap();
        let ops = session.init(&viewport()).unwrap();
        let mut hot = HotSwap::new();
        hot.observe(&ops);
        Self { hot, session, log: ops }
    }

    fn mount(&mut self, ops: Vec<MutationOp>) {
        self.hot.observe(&ops);
        self.log.extend(ops);
    }

    fn tap(&mut self, label: &str) {
        let id = handler(&self.hot, &self.log, Some(label), EventKind::Tap);
        let ops = self.session.dispatch_event(id, EventPayload::Click).unwrap();
        self.mount(ops);
    }

    fn type_text(&mut self, text: &str) {
        let id = handler(&self.hot, &self.log, None, EventKind::TextChanged);
        let ops = self.session.dispatch_event(id, EventPayload::Text(text.into())).unwrap();
        self.mount(ops);
    }

    fn texts(&self) -> Vec<String> {
        self.hot.mirror().texts()
    }

    fn shows(&self, text: &str) -> bool {
        self.texts().iter().any(|t| t == text)
    }

    fn swap(&mut self, wasm: &[u8], preserve: bool) -> Result<scion_ota::hot::Swapped, scion_core::hot::protocol::HotDiagnostic> {
        self.hot.swap(Previous::Guest(&mut self.session), wasm, &viewport(), measurer(), preserve)
    }

    fn adopt(&mut self, swapped: scion_ota::hot::Swapped) {
        self.session = swapped.session;
        self.mount(swapped.ops);
    }
}

#[test]
fn hot_reload_preserves_counter_text_and_route_across_two_builds() {
    let (v1, v2) = (fixture("", false), fixture("v2", false));
    assert_ne!(v1, v2, "the two builds must be distinct modules");
    let mut app = App::boot(&v1);
    for _ in 0..3 {
        app.tap("Increment");
    }
    app.type_text("Ada");
    app.tap("Open detail");
    assert!(app.shows("Count: 3") && app.shows("Hello Ada") && app.shows("Route: detail/7"), "{:?}", app.texts());
    let views_before = app.hot.mirror().ids();

    let swapped = app.swap(&v2, true).expect("reload");
    assert!(swapped.report.preserved >= 2, "{:?}", swapped.report);
    assert_eq!(swapped.report.extras, 1, "router stack restored: {:?}", swapped.report);
    assert!(swapped.report.warnings.is_empty(), "{:?}", swapped.report.warnings);
    // In place: one new view (the v2 row), nothing destroyed, every old view reused.
    assert_eq!((swapped.stats.created, swapped.stats.destroyed), (1, 0), "{:?}", swapped.stats);
    assert_eq!(swapped.stats.reused as usize, views_before.len());
    assert!(!swapped.ops.iter().any(|op| matches!(op, MutationOp::DestroyView { .. })));
    app.adopt(swapped);

    assert!(app.shows("Count: 3") && app.shows("Hello Ada") && app.shows("Route: detail/7"), "{:?}", app.texts());
    assert!(app.shows("Add one") && app.shows("New in v2"), "{:?}", app.texts());
    assert!(app.hot.mirror().ids().is_superset(&views_before));
    // The new code is live and wired to the preserved state.
    app.tap("Add one");
    assert!(app.shows("Count: 4"), "{:?}", app.texts());
}

#[test]
fn a_signal_whose_type_changed_falls_back_to_its_default() {
    let mut app = App::boot(&fixture("", false));
    app.tap("Increment");
    app.tap("Increment");
    app.type_text("Bo");
    let swapped = app.swap(&fixture("retype", false), true).expect("a type change must not trap");
    assert_eq!(swapped.report.defaulted, 1, "{:?}", swapped.report);
    assert!(swapped.report.warnings.iter().any(|w| w.contains("type changed i32 -> String")), "{:?}", swapped.report.warnings);
    app.adopt(swapped);
    assert!(app.shows("Count: zero") && app.shows("Hello Bo"), "{:?}", app.texts());
    app.tap("Increment");
    assert!(app.shows("Count: zero!"), "{:?}", app.texts());
}

/// Records requests started and cancelled through the host transport.
#[derive(Default)]
struct CountingTransport {
    started: Mutex<u32>,
    cancelled: Arc<Mutex<u32>>,
}

impl scion_net::Transport for CountingTransport {
    fn start(&self, _request: scion_net::Request, _on_chunk: Option<scion_net::ChunkSink>, _done: scion_net::Done) -> Box<dyn FnOnce() + Send> {
        *self.started.lock().unwrap() += 1;
        let cancelled = Arc::clone(&self.cancelled);
        Box::new(move || *cancelled.lock().unwrap() += 1)
    }
}

#[test]
fn hot_restart_wipes_state_and_cancels_tasks_and_requests() {
    let transport = Arc::new(CountingTransport::default());
    scion_net::set_transport(transport.clone());
    let mut app = App::boot(&fixture("net", false));
    assert_eq!(*transport.started.lock().unwrap(), 1, "the guest's cx.spawn fetch is in flight");
    assert_eq!(app.session.open_net_requests(), 1);
    app.tap("Increment");
    app.type_text("Cy");
    app.tap("Open detail");

    let swapped = app.swap(&fixture("", false), false).expect("restart");
    assert_eq!(swapped.report.preserved, 0);
    let old = std::mem::replace(&mut app.session, swapped.session);
    drop(old);
    assert_eq!(*transport.cancelled.lock().unwrap(), 1, "dropping the old guest cancels its request");
    app.mount(swapped.ops);
    assert_eq!(app.session.open_net_requests(), 0);
    assert!(app.shows("Count: 0") && app.shows("Hello ") && app.shows("Route: home"), "{:?}", app.texts());
    assert!(!app.shows("Hello Cy"));
}

#[test]
fn a_trapping_build_reports_its_rust_location_and_keeps_the_old_guest() {
    let mut app = App::boot(&fixture("", false));
    app.tap("Increment");
    let diag = match app.swap(&fixture("panic", false), true) {
        Err(diag) => diag,
        Ok(_) => panic!("the panicking build must not swap in"),
    };
    assert_eq!(diag.kind, DiagnosticKind::Trap);
    assert!(diag.file.ends_with("hot-fixture/src/lib.rs") && diag.line > 0, "{diag:?}");
    assert!(diag.message.contains("on purpose"), "{diag:?}");
    app.tap("Increment");
    assert!(app.shows("Count: 2"), "the old guest keeps running: {:?}", app.texts());
}

#[test]
fn the_first_reload_takes_over_the_native_app_without_recreating_views() {
    let mut rt = Runtime::with_viewport(viewport());
    hot_fixture::build_app(&mut rt);
    let mut hot = HotSwap::new();
    let mut ops = rt.flush_mutations();
    ops.extend(scion_layout::LayoutEngine::new().compute(&mut rt, &mut MockTextMeasurer::new()));
    hot.observe(&ops);
    let tap = handler(&hot, &ops, Some("Increment"), EventKind::Tap);
    rt.dispatch_event(tap, EventPayload::Click);
    let more = rt.flush_mutations();
    hot.observe(&more);
    rt.spawn_local(std::future::pending());

    let swapped = hot.swap(Previous::Native(&mut rt), &fixture("", false), &viewport(), measurer(), true).expect("reload");
    assert_eq!(rt.live_tasks(), 0, "native tasks are cancelled once the guest takes over");
    assert_eq!((swapped.stats.created, swapped.stats.destroyed), (0, 0), "{:?}", swapped.stats);
    hot.observe(&swapped.ops);
    assert!(hot.mirror().texts().contains(&"Count: 1".to_string()), "{:?}", hot.mirror().texts());
}

/// Exports of a module, by name.
fn exports(wasm: &[u8]) -> Vec<String> {
    let engine = wasmi::Engine::default();
    let module = wasmi::Module::new(&engine, wasm).unwrap();
    module.exports().map(|e| e.name().to_string()).collect()
}

#[test]
fn release_guests_carry_no_hot_reload_exports() {
    let debug = exports(&fixture("", false));
    assert!(debug.iter().any(|e| e == "scion_hot_snapshot"), "positive control: {debug:?}");
    let release = exports(&fixture("", true));
    assert!(release.iter().any(|e| e == "scion_init"), "{release:?}");
    let hot: Vec<&String> = release.iter().filter(|e| e.contains("hot")).collect();
    assert!(hot.is_empty(), "release guest exports {hot:?}");
}
