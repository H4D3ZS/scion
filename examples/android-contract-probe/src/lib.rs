//! `android-contract-probe` — a screen that mounts **every** `WidgetKind` at a size it states
//! itself, so a running Android host can be checked against the contract in
//! `scion_core::component`.
//!
//! The point of the fixed sizes is that the expected geometry does not depend on text
//! measurement: every probe node carries a definite width and height, so taffy's answer is the
//! same under the host's `MockTextMeasurer` as under Android's `StaticLayout`. A test on the
//! developer's machine can therefore predict, to the pixel, the frames the device must show, and
//! `adb shell dumpsys activity top` can be read against it. One node (`probe.measured`) is left
//! without a height on purpose: it is the control that proves the device measured text natively.
//!
//! Every probe node carries a `test_id`, which Android turns into a `resource-id` of
//! `com.scion.android_contract_probe:id/<test_id>`, so `uiautomator dump` can name each one.
//!
//! This is a probe, not a demo: it is laid out for legibility under `dumpsys`, not for looks. Its
//! colours are Android's own dark surfaces, deliberately not an Apple material.

#![deny(unsafe_code)]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use scion::prelude::*;
use scion::scion_platform::secure::{Moves, Vault};

/// How many times a `.with_native_view` hook has run. A hook runs inside a JNI flush, where
/// writing a signal is not safe, so it only counts; a tap on `probe.btn.sdk` reads the count.
static NATIVE_VIEW_HOOKS: AtomicUsize = AtomicUsize::new(0);

/// Set by `probe.btn.push` / `probe.btn.pop` / `probe.btn.sheet`, read by the next build.
///
/// A route op can only be queued with `&mut Runtime`, which app code holds **only** inside its
/// root builder; `UiContext` exposes no accessor for it. So a tap cannot queue one: it asks for a
/// rebuild, and the builder queues the op on the way through.
static WANT_PUSH: AtomicBool = AtomicBool::new(false);
static WANT_POP: AtomicBool = AtomicBool::new(false);
static WANT_SHEET: AtomicBool = AtomicBool::new(false);

/// The `8x8` RGBA PNG mounted into the probe's `Image`, so `BitmapFactory` has real bytes to decode.
const PROBE_PNG: &[u8] = include_bytes!("probe.png");

/// Gap between probe rows, in dp.
pub const GAP: f32 = 2.0;
/// Padding inside the probe column, in dp.
pub const PAD: f32 = 4.0;
/// Width of the probe column, in dp.
pub const COL_W: f32 = 200.0;

/// Every probe row: its `test_id`, and the width and height it asks for, in dp.
///
/// The build function and the expected-geometry test both read this, so they cannot drift apart.
pub const ROWS: [(&str, f32, f32); 15] = [
    ("probe.text", 200.0, 24.0),
    ("probe.button", 160.0, 44.0),
    ("probe.text_input", 200.0, 44.0),
    ("probe.scroll_view", 200.0, 60.0),
    ("probe.lazy_list", 200.0, 40.0),
    ("probe.metal_surface", 60.0, 40.0),
    ("probe.image", 48.0, 48.0),
    ("probe.progress_bar", 180.0, 16.0),
    ("probe.shimmer", 120.0, 20.0),
    ("probe.web_view", 200.0, 60.0),
    ("probe.rich_text", 200.0, 50.0),
    ("probe.platform_view", 80.0, 40.0),
    ("probe.slider", 160.0, 48.0),
    ("probe.switch", 52.0, 32.0),
    ("probe.spinner", 24.0, 24.0),
];

const TEXT: usize = 0;
const BUTTON: usize = 1;
const TEXT_INPUT: usize = 2;
const SCROLL_VIEW: usize = 3;
const LAZY_LIST: usize = 4;
const METAL_SURFACE: usize = 5;
const IMAGE: usize = 6;
const PROGRESS_BAR: usize = 7;
const SHIMMER: usize = 8;
const WEB_VIEW: usize = 9;
const RICH_TEXT: usize = 10;
const PLATFORM_VIEW: usize = 11;
const SLIDER: usize = 12;
const SWITCH: usize = 13;
const SPINNER: usize = 14;

/// The probe nodes a test needs by name.
pub struct ProbeHandles {
    /// The `Screen` root.
    pub screen: NodeId,
    /// The `hstack` under the screen.
    pub root: NodeId,
    /// The fixed-size column, parent of every row in [`ROWS`].
    pub column: NodeId,
    /// One node per row of [`ROWS`], in the same order.
    pub rows: Vec<NodeId>,
    /// The `Text` left without a height, which only a real measurer can size.
    pub measured: NodeId,
}

/// Formats `viewport` as the one line the `probe.readout.viewport` node shows.
///
/// It is a snapshot taken while the tree is built, not a live reading: `UiContext::viewport` is
/// the only way app code can see the viewport, and a reactive closure gets no `UiContext`. The
/// insets in it are real, since `nativeInit` hands the host's insets to `Runtime::with_viewport`
/// before the root builder runs.
fn describe(viewport: &Viewport) -> String {
    format!(
        "vp w={:.2} h={:.2} s={:.2} fs={:.2} dark={} top={:.1} bot={:.1} \
         left={:.1} right={:.1} kb={:.1} rtl={}",
        viewport.width,
        viewport.height,
        viewport.scale_factor,
        viewport.font_scale,
        u8::from(viewport.dark_mode),
        viewport.safe_insets.top,
        viewport.safe_insets.bottom,
        viewport.safe_insets.left,
        viewport.safe_insets.right,
        viewport.keyboard_height,
        u8::from(viewport.direction == LayoutDirection::Rtl),
    )
}

/// A task that does what a handler is promised it can: storage, the app's directories, `SecureStorage` and the
/// network.
const TASK: &str = "probe.refresh";
/// A task that works until the system takes its time back.
const SLOW_TASK: &str = "probe.slow";

/// Runs once per process, also when the system starts it for a task and no screen follows.
fn on_launch() {
    use scion::sdk::background_tasks::{TaskKind, handle, request};
    use scion::sdk::secure_store;

    let registered = handle(TASK, TaskKind::Refresh, |task| {
        // The next run first, as the documentation has it: this must not stop the run it is asked from.
        let again = request(TASK, 3600);
        let kv = scion::storage::kv();
        let runs = kv.get::<u32>("probe.task.runs").ok().flatten().unwrap_or(0) + 1;
        let secret = secure_store::set("probe.task.key", "from-a-task").and_then(|()| secure_store::get("probe.task.key"));
        // From a thread that Rust started, which cannot look up an app's classes by itself.
        let elsewhere = std::thread::spawn(|| secure_store::get("probe.task.key")).join();
        let line = format!(
            "runs={runs} again={again:?} secret={secret:?} rust_thread={elsewhere:?} net={} expired={}",
            fetched(),
            task.is_expired()
        );
        let saved = kv.set("probe.task.runs", &runs).is_ok()
            && kv.set("probe.task.line", &line).is_ok()
            && kv.set("probe.task.places", &places()).is_ok()
            && kv.set("probe.task.rows", &sign("task")).is_ok();
        task.finish(saved);
    })
    .and_then(|()| {
        handle(SLOW_TASK, TaskKind::Refresh, |task| {
            let started = std::time::Instant::now();
            while !task.is_expired() && started.elapsed().as_secs() < 120 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let line = format!("expired={} after={}s", task.is_expired(), started.elapsed().as_secs());
            let _ = scion::storage::kv().set("probe.slow.line", &line);
        })
    });
    debug_assert!(registered.is_ok(), "{registered:?}");
}

/// The status of one request, waited for: a handler has a thread of its own.
fn fetched() -> String {
    let (tell, told) = std::sync::mpsc::channel();
    let done = Box::new(move |result: Result<scion::net::Response, scion::net::NetError>| {
        let _ = tell.send(result.map_or_else(|why| format!("{why:?}"), |response| response.status.to_string()));
    });
    let _cancel = scion::net::transport().start(scion::net::Request::get("https://example.com/"), None, done);
    told.recv_timeout(std::time::Duration::from_secs(20)).unwrap_or_else(|_| "no answer".to_string())
}

/// The directories, as they are told to whoever asks here.
fn places() -> String {
    use scion::sdk::filesystem::{app_support_dir, cache_dir, documents_dir, temp_dir};
    let [documents, cache, temp, support] = [documents_dir(), cache_dir(), temp_dir(), app_support_dir()];
    format!("documents={} cache={} temp={} support={}", documents.display(), cache.display(), temp.display(), support.display())
}

/// Adds a row to the probe's database and says how many `app` and `task` have there. A task's row shows up in
/// the app only if both opened one file.
fn sign(writer: &str) -> String {
    use scion::sdk::sqlite::{Database, SqlValue};
    let rows = Database::open("probe-shelf").and_then(|db| {
        db.execute("CREATE TABLE IF NOT EXISTS rows (writer TEXT NOT NULL)", &[])?;
        db.execute("INSERT INTO rows VALUES (?1)", &[SqlValue::Text(writer.to_string())])?;
        let of = |who: &str| {
            let rows = db.query("SELECT 1 FROM rows WHERE writer = ?1", &[SqlValue::Text(who.to_string())])?;
            Ok::<_, scion::scion_platform::PlatformError>(rows.len())
        };
        Ok(format!("app={} task={}", of("app")?, of("task")?))
    });
    rows.unwrap_or_else(|why| format!("ERR {why}"))
}

/// What the tasks left behind, from this process or an earlier one.
fn task_report() -> String {
    let kv = scion::storage::kv();
    let read = |key: &str| kv.get::<String>(key).ok().flatten().unwrap_or_else(|| "never ran".to_string());
    let report = format!("task: {} | slow: {}", read("probe.task.line"), read("probe.slow.line"));
    if !cfg!(target_os = "android") {
        return report; // A test would leave its rows in the developer's home.
    }
    let (rows, here, there) = (sign("app"), places(), read("probe.task.places"));
    let kept = kv.set("probe.app.places", &here).and_then(|()| kv.set("probe.app.rows", &rows));
    let same = if there == here { "same" } else { "DIFFERENT" };
    format!("rows: {rows} places: {same} kept: {} | {report}", kept.is_ok())
}

/// Opens both pickers and keeps what each answers. The answers come outside the runtime, so they go to storage
/// and not into a signal.
fn pick_both() {
    use scion::sdk::{document_picker, photos};
    let keep = |key: &'static str, answer: String| {
        let _ = scion::storage::kv().set(key, &answer);
    };
    document_picker::pick(
        document_picker::DocumentPickerOptions { copy_to_cache: true, ..Default::default() },
        Box::new(move |answer| keep("probe.pick.documents", format!("{answer:?}"))),
    );
    photos::pick(photos::PhotoPickerOptions::default(), Box::new(move |answer| keep("probe.pick.photos", format!("{answer:?}"))));
}

/// Calls every `sdk::*` backend an emulator can be held to, and reports what each gave back.
///
/// A call whose Android backend returns nothing is reported as `sent`: that it was *sent* is all
/// its signature can say; a call that Java refused is a line in logcat. `dumpsys` has to confirm the
/// others from outside.
fn run_sdk_probes() -> String {
    use scion::sdk;

    let mut out = Vec::new();

    // Clipboard: a round trip. `set_string` cannot fail loudly, so the proof is that `get_string`
    // hands the same text back out of Android's `ClipboardManager`.
    let token = "scion-probe-clip-42";
    sdk::clipboard::set_string(token);
    let read_back = sdk::clipboard::get_string().unwrap_or_default();
    out.push(format!(
        "clip={}",
        if read_back == token { "roundtrip" } else { "MISMATCH" }
    ));

    // Device: values that must match `getprop`.
    let info = sdk::device::info();
    out.push(format!(
        "dev={}/{}/{} os={} phys={} loc={}",
        info.brand, info.manufacturer, info.model, info.os_version, info.is_physical_device, info.locale
    ));
    out.push(format!("batt={:.2}", sdk::device::battery().level));

    // Network: must agree with the emulator's connectivity.
    out.push(format!("net={:?}", sdk::network::status()));
    out.push(format!("net_known={:?}", sdk::network::try_status().map(|status| status.kind)));

    // Haptics: playing one says nothing, so `check` says what stands in its way and
    // `dumpsys vibrator_manager` confirms the rest.
    out.push(format!("haptic_check={:?}", sdk::haptics::check()));
    sdk::haptics::impact(sdk::haptics::ImpactStyle::Heavy);
    out.push("haptic=sent".to_string());

    // System UI: `dumpsys power` lists the wake lock this takes.
    sdk::system_ui::set_keep_awake(true);
    out.push("keep_awake=sent".to_string());

    // Notifications: `dumpsys notification` can confirm the post.
    out.push(format!("push_perm={:?}", sdk::push::permission_status()));
    out.push(format!(
        "notify={:?}",
        sdk::push::schedule_local(&sdk::push::LocalNotification {
            id: 4242,
            title: "Scion probe".to_string(),
            body: "posted by schedule_local".to_string(),
            delay_secs: 0,
            badge: None,
        })
    ));

    // The escape hatch the last audit called iOS-only.
    out.push(format!("hooks={}", NATIVE_VIEW_HOOKS.load(Ordering::Relaxed)));

    out.join(" | ")
}

/// Builds the probe screen in `rt`.
#[allow(deprecated)]
pub fn build_probe(rt: &mut Runtime) -> ProbeHandles {
    // Android's own surfaces, not Apple's: a Material-style dark slate with a teal accent.
    const BG: u32 = 0x1216_1AFF;
    const COLUMN_BG: u32 = 0x1B20_26FF;
    const SURFACE: u32 = 0x2429_2EFF;
    const ON_SURFACE: u32 = 0xE3E3_E6FF;
    const ACCENT: u32 = 0x00A3_94FF;

    let mut handles = ProbeHandles {
        screen: NodeId::default(),
        root: NodeId::default(),
        column: NodeId::default(),
        rows: Vec::new(),
        measured: NodeId::default(),
    };

    let typed = rt.create_signal(String::from("probe"));
    let rich = rt.create_signal(String::from("rich"));
    let amount = rt.create_signal(50.0_f32);
    let toggled = rt.create_signal(true);
    let submits = rt.create_signal(0_u32);
    let sdk_line = rt.create_signal(String::from("sdk: not run"));
    let store_line = rt.create_signal(String::from("store: not read"));
    let task_line = rt.create_signal(task_report());

    // What secure storage held when this process started. After a force-stop and relaunch it must
    // still be there: that is the real Android Keystore surviving a process restart.
    store_line.set(match scion::sdk::secure_store::get("probe.key") {
        Ok(Some(value)) => format!("store: read {value}"),
        Ok(None) => "store: absent".to_string(),
        Err(err) => format!("store: ERR {err:?}"),
    } + &format!(" vault: {:?}", Vault::open().and_then(|vault| vault.recall("probe.vault"))));

    rt.build(|cx| {
        let snapshot = describe(&cx.viewport());

        handles.screen = cx
            .screen(|cx| {
                handles.root = cx
                    .hstack(|cx| {
                        handles.column = cx
                            .vstack(|cx| {
                                handles.rows.push(
                                    cx.text("Text")
                                        .test_id(ROWS[TEXT].0)
                                        .width(ROWS[TEXT].1)
                                        .height(ROWS[TEXT].2)
                                        .font_size(13.0)
                                        .text_color(ON_SURFACE)
                                        .id(),
                                );

                                handles.rows.push(
                                    cx.button("Button")
                                        .test_id(ROWS[BUTTON].0)
                                        .width(ROWS[BUTTON].1)
                                        .height(ROWS[BUTTON].2)
                                        .font_size(13.0)
                                        .text_color(0xFFFF_FFFF)
                                        .background(ACCENT)
                                        .corner_radius(8.0)
                                        .a11y_label("Probe button")
                                        .on_tap(|| {})
                                        .id(),
                                );

                                handles.rows.push(
                                    cx.text_input(typed)
                                        .test_id(ROWS[TEXT_INPUT].0)
                                        .width(ROWS[TEXT_INPUT].1)
                                        .height(ROWS[TEXT_INPUT].2)
                                        .placeholder("type here")
                                        .font_size(13.0)
                                        .text_color(ON_SURFACE)
                                        .background(SURFACE)
                                        .a11y_label("Probe text input")
                                        .on_submit(move || submits.update(|n| *n += 1))
                                        .id(),
                                );

                                handles.rows.push(
                                    cx.scroll_view(ScrollAxis::Vertical, |cx| {
                                        cx.text("scroll child")
                                            .test_id("probe.scroll_child")
                                            .width(180.0)
                                            .height(120.0)
                                            .font_size(12.0)
                                            .text_color(ON_SURFACE);
                                    })
                                    .test_id(ROWS[SCROLL_VIEW].0)
                                    .width(ROWS[SCROLL_VIEW].1)
                                    .height(ROWS[SCROLL_VIEW].2)
                                    .background(SURFACE)
                                    .id(),
                                );

                                // Deprecated on purpose: the contract says no host builds its rows,
                                // so the probe shows an empty `ScrollView` and proves exactly that.
                                handles.rows.push(
                                    cx.lazy_list(50, |cx, index| {
                                        cx.text(format!("row {index}")).height(20.0).id()
                                    })
                                    .test_id(ROWS[LAZY_LIST].0)
                                    .width(ROWS[LAZY_LIST].1)
                                    .height(ROWS[LAZY_LIST].2)
                                    .background(SURFACE)
                                    .id(),
                                );

                                handles.rows.push(
                                    cx.metal_surface()
                                        .test_id(ROWS[METAL_SURFACE].0)
                                        .width(ROWS[METAL_SURFACE].1)
                                        .height(ROWS[METAL_SURFACE].2)
                                        .id(),
                                );

                                handles.rows.push(
                                    cx.image(ImageSource::Bytes(PROBE_PNG.to_vec()))
                                        .test_id(ROWS[IMAGE].0)
                                        .width(ROWS[IMAGE].1)
                                        .height(ROWS[IMAGE].2)
                                        .a11y_label("Probe image")
                                        .id(),
                                );

                                handles.rows.push(
                                    cx.progress_bar(ProgressValue::Determinate(0.4))
                                        .test_id(ROWS[PROGRESS_BAR].0)
                                        .width(ROWS[PROGRESS_BAR].1)
                                        .height(ROWS[PROGRESS_BAR].2)
                                        .id(),
                                );

                                handles.rows.push(
                                    cx.shimmer()
                                        .test_id(ROWS[SHIMMER].0)
                                        .width(ROWS[SHIMMER].1)
                                        .height(ROWS[SHIMMER].2)
                                        .id(),
                                );

                                let web = WebViewConfig::new(
                                    "https://example.com/",
                                    WebViewPolicy::new(["example.com"]).expect("probe host pattern"),
                                )
                                .expect("probe web view url");
                                handles.rows.push(
                                    cx.web_view(web)
                                        .test_id(ROWS[WEB_VIEW].0)
                                        .width(ROWS[WEB_VIEW].1)
                                        .height(ROWS[WEB_VIEW].2)
                                        .id(),
                                );

                                handles.rows.push(
                                    cx.rich_text_input(rich)
                                        .test_id(ROWS[RICH_TEXT].0)
                                        .width(ROWS[RICH_TEXT].1)
                                        .height(ROWS[RICH_TEXT].2)
                                        .font_size(13.0)
                                        .text_color(ON_SURFACE)
                                        .background(SURFACE)
                                        .a11y_label("Probe rich text input")
                                        .id(),
                                );

                                handles.rows.push(
                                    cx.platform_view(NativeViewSlot::new("probe.slot"))
                                        .test_id(ROWS[PLATFORM_VIEW].0)
                                        .width(ROWS[PLATFORM_VIEW].1)
                                        .height(ROWS[PLATFORM_VIEW].2)
                                        // The escape hatch the last audit called iOS-only.
                                        .with_native_view(|_view| {
                                            NATIVE_VIEW_HOOKS.fetch_add(1, Ordering::Relaxed);
                                        })
                                        .id(),
                                );

                                handles.rows.push(
                                    cx.slider(amount, 0.0..=100.0)
                                        .test_id(ROWS[SLIDER].0)
                                        .width(ROWS[SLIDER].1)
                                        .height(ROWS[SLIDER].2)
                                        .a11y_label("Probe slider")
                                        .id(),
                                );

                                handles.rows.push(
                                    cx.switch(toggled)
                                        .test_id(ROWS[SWITCH].0)
                                        .width(ROWS[SWITCH].1)
                                        .height(ROWS[SWITCH].2)
                                        .a11y_label("Probe switch")
                                        .id(),
                                );

                                handles.rows.push(
                                    cx.spinner()
                                        .test_id(ROWS[SPINNER].0)
                                        .width(ROWS[SPINNER].1)
                                        .height(ROWS[SPINNER].2)
                                        .id(),
                                );
                            })
                            .test_id("probe.column")
                            .width(COL_W)
                            .padding(Insets {
                                top: PAD,
                                bottom: PAD,
                                left: PAD,
                                right: PAD,
                            })
                            .gap(GAP)
                            .background(COLUMN_BG)
                            .id();

                        cx.vstack(|cx| {
                            cx.text(snapshot)
                                .test_id("probe.readout.viewport")
                                .font_size(9.0)
                                .text_color(ON_SURFACE);

                            cx.reactive_text(move || sdk_line.get())
                                .test_id("probe.readout.sdk")
                                .font_size(9.0)
                                .text_color(ON_SURFACE);

                            cx.reactive_text(move || store_line.get())
                                .test_id("probe.readout.store")
                                .font_size(9.0)
                                .text_color(ON_SURFACE);

                            cx.reactive_text(move || task_line.get())
                                .test_id("probe.readout.task")
                                .font_size(9.0)
                                .text_color(ON_SURFACE);

                            // What each bound signal holds right now. Without this a native
                            // control can be seen to change on screen, but nothing shows whether
                            // the change reached Rust: the host only writes a control's value
                            // back when the signal changes, so "it stayed changed" proves
                            // nothing. Reading the signals here makes the round trip observable.
                            cx.reactive_text(move || {
                                format!(
                                    "bound text={:?} rich={:?} num={:.1} toggle={} submits={}",
                                    typed.get(),
                                    rich.get(),
                                    amount.get(),
                                    toggled.get(),
                                    submits.get(),
                                )
                            })
                            .test_id("probe.readout.bound")
                            .font_size(9.0)
                            .text_color(ON_SURFACE);

                            // No height: only a real text measurer can size this one.
                            handles.measured = cx
                                .text(
                                    "This paragraph has no height of its own, so whatever height \
                                     it ends up with was measured by the host's own text stack.",
                                )
                                .test_id("probe.measured")
                                .width(150.0)
                                .font_size(11.0)
                                .text_color(ON_SURFACE)
                                .id();

                            // A closure cannot hand back a `NodeBuilder` borrowed from the `cx`
                            // it was passed, so the shared styling is a macro rather than a `fn`.
                            macro_rules! action {
                                ($label:expr, $test_id:expr) => {
                                    cx.button($label)
                                        .test_id($test_id)
                                        .height(32.0)
                                        .font_size(12.0)
                                        .text_color(0xFFFF_FFFF)
                                        .background(SURFACE)
                                        .corner_radius(6.0)
                                };
                            }

                            action!("sdk", "probe.btn.sdk")
                                .background(ACCENT)
                                .on_tap(move || sdk_line.set(run_sdk_probes()));

                            action!("push", "probe.btn.push").on_tap(|| {
                                WANT_PUSH.store(true, Ordering::Relaxed);
                                request_rebuild();
                            });

                            action!("pop", "probe.btn.pop").on_tap(|| {
                                WANT_POP.store(true, Ordering::Relaxed);
                                request_rebuild();
                            });

                            action!("sheet", "probe.btn.sheet").on_tap(|| {
                                WANT_SHEET.store(true, Ordering::Relaxed);
                                request_rebuild();
                            });

                            action!("store", "probe.btn.store").on_tap(move || {
                                let wrote = scion::sdk::secure_store::set("probe.key", "kept-across-restart");
                                let read = scion::sdk::secure_store::get("probe.key");
                                let kept = Vault::open().and_then(|mut vault| vault.keep("probe.vault", b"kept", Moves::Never));
                                store_line.set(format!("store: set={wrote:?} get={read:?} vault={kept:?}"));
                            });

                            // `cmd jobscheduler run -f` starts them without the wait.
                            action!("task", "probe.btn.task").on_tap(move || {
                                use scion::sdk::background_tasks::request;
                                let asked = (request(TASK, 3600), request(SLOW_TASK, 3600));
                                task_line.set(format!("asked={asked:?}"));
                            });

                            action!("pick", "probe.btn.pick").on_tap(pick_both);
                        })
                        .test_id("probe.readouts")
                        .flex_grow(1.0)
                        .gap(2.0)
                        .padding(Insets {
                            top: PAD,
                            bottom: PAD,
                            left: PAD,
                            right: PAD,
                        })
                        .id();
                    })
                    .test_id("probe.root")
                    .width_pct(100.0)
                    .flex_grow(1.0)
                    .id();
            })
            .test_id("probe.screen")
            .background(BG)
            .avoid_keyboard(KeyboardBehavior::PadBottom)
            .id();
    });

    // The route ops a tap asked for. Only `&mut Runtime` can queue one, so they are queued here,
    // on the rebuild the tap requested, rather than in the handler itself.
    if WANT_PUSH.swap(false, Ordering::Relaxed) {
        rt.push_mutation_op(MutationOp::PushRoute {
            route_id: "probe.pushed".to_string(),
            title: Some("Probe Pushed".to_string()),
            animated: true,
        });
    }
    if WANT_POP.swap(false, Ordering::Relaxed) {
        rt.push_mutation_op(MutationOp::PopRoute { animated: true });
    }
    if WANT_SHEET.swap(false, Ordering::Relaxed) {
        rt.push_mutation_op(MutationOp::PresentSheet {
            sheet_id: "probe.sheet".to_string(),
            detents: vec![0.5],
            animated: true,
        });
    }

    handles
}

scion::android_entry!(build_probe, launch = on_launch);


#[cfg(test)]
mod tests {
    use super::*;

    /// `WANT_PUSH` and `WANT_POP` are process-global flags that `build_probe` takes with `swap(false)`,
    /// and several tests here call `build_probe`. Two running at once let a sibling consume the flag a
    /// test just set, which read as "the rebuild queued no PushRoute" in C1's gate round 1. Every test
    /// in this module holds this for its whole body, so they run one at a time.
    static PROBE_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// The viewport the device reported, as `w,h,scale,font_scale,dark,top,bottom,left,right,kb`.
    ///
    /// The probe prints its own viewport into `probe.readout.viewport` on the device; feeding
    /// those exact numbers back in here is what makes the frames below the device's own geometry
    /// rather than a guess about it. The default is `scion_accept_api36`: 1080x2340 px at 2.75,
    /// with insets of 136 px at the top and 132 px at the bottom.
    fn device_viewport() -> Viewport {
        let raw = std::env::var("SCION_PROBE_VIEWPORT")
            .unwrap_or_else(|_| "392.72727,850.90909,2.75,1.0,1,49.454545,48,0,0,0".to_string());
        let n: Vec<f32> = raw.split(',').map(|p| p.trim().parse().expect("viewport number")).collect();
        assert_eq!(n.len(), 10, "SCION_PROBE_VIEWPORT wants 10 comma-separated numbers");
        Viewport {
            width: n[0],
            height: n[1],
            scale_factor: n[2],
            font_scale: n[3],
            dark_mode: n[4] != 0.0,
            safe_insets: Insets { top: n[5], bottom: n[6], left: n[7], right: n[8] },
            keyboard_height: n[9],
            ..Viewport::default()
        }
    }

    /// Prints the tree the device must show, read out of `scion_core::component` itself.
    ///
    /// One `TREE` line per node in pre-order:
    /// `TREE <depth> <own-class> <framework-class> <rel-x> <rel-y> <w> <h> <abs-x> <abs-y> <test_id>`
    /// in physical pixels. `dumpsys activity top` prints the concrete Java class and
    /// parent-relative bounds, so it is read against the first half; `uiautomator dump` reports
    /// the framework class and window bounds, so it is read against the second.
    ///
    /// Every probe node but `probe.measured` has a definite width and height, so this answer does
    /// not depend on the measurer: `MockTextMeasurer` here and `StaticLayout` on the device have
    /// to agree, and a disagreement is the host's, not the fixture's.
    #[test]
    fn expected_android_tree() {
        let _probe = PROBE_TESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let viewport = device_viewport();
        let mut rt = Runtime::with_viewport(viewport);
        let handles = build_probe(&mut rt);
        let _ = rt.flush_mutations();

        let mut layout = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();
        let _ = layout.compute(&mut rt, &mut measurer);

        let scale = viewport.scale_factor;
        let px = |v: f32| (v * scale).round() as i32;

        println!("VIEWPORT {}", describe(&viewport));
        let mut stack = vec![(handles.screen, 0usize)];
        let mut seen = 0usize;
        while let Some((id, depth)) = stack.pop() {
            let Some(node) = rt.get_node(id) else { continue };
            let native = node.kind.component().android;
            let own = if native.own.is_empty() { "-" } else { native.own };
            let rel = layout.relative_frame(id).unwrap_or_default();
            let abs = layout.frame(id).unwrap_or_default();
            println!(
                "TREE {depth} {own} {} {} {} {} {} {} {} {}",
                native.class,
                px(rel.x),
                px(rel.y),
                px(rel.width),
                px(rel.height),
                px(abs.x),
                px(abs.y),
                node.test_id.as_deref().unwrap_or("-"),
            );
            seen += 1;
            for child in node.children.iter().rev() {
                stack.push((*child, depth + 1));
            }
        }
        assert!(seen >= ROWS.len() + 4, "the probe tree has only {seen} nodes");

        // Every fixed row must have asked for exactly the size in `ROWS`, or the lines above
        // describe a tree that is not the one the table says it is.
        for (row, (test_id, want_w, want_h)) in ROWS.iter().enumerate() {
            let frame = layout.frame(handles.rows[row]).expect("row frame");
            assert!(
                (frame.width - want_w).abs() < 0.51 && (frame.height - want_h).abs() < 0.51,
                "{test_id}: taffy gave {}x{}, the table says {want_w}x{want_h}",
                frame.width,
                frame.height
            );
        }

        // The control: no height of its own, so a measurer had to give it one.
        let measured = layout.frame(handles.measured).expect("measured frame");
        assert!(measured.height > 0.0, "probe.measured got no height from the mock measurer");
        println!("MEASURED mock-height-px {}", px(measured.height));
    }

    /// What the keyboard leaves of `probe.root` says nothing about how tall the host said it is.
    ///
    /// Every row has a fixed height, so the root stops shrinking at the height of its column. On
    /// `scion_accept_api36` that is 1722 px, which leaves 482 px below it. That number was read as the
    /// inset the host had passed on, and against the keyboard's own 912 px it looked wrong. Any
    /// keyboard from 482 px up gives this frame. Read `kb=` in `probe.readout.viewport` instead: tap
    /// `probe.btn.push` while the keyboard is open, and the readout is built again.
    #[test]
    fn the_root_cannot_measure_a_keyboard_taller_than_the_room_it_can_give() {
        let _probe = PROBE_TESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let below_root = |keyboard_px: f32| {
            let mut viewport = device_viewport();
            viewport.keyboard_height = keyboard_px / viewport.scale_factor;
            let mut rt = Runtime::with_viewport(viewport);
            let handles = build_probe(&mut rt);
            let _ = rt.flush_mutations();
            let mut layout = LayoutEngine::new();
            let _ = layout.compute(&mut rt, &mut MockTextMeasurer::new());
            let root = layout.frame(handles.root).expect("root frame");
            ((viewport.height - root.y - root.height) * viewport.scale_factor).round() as i32
        };
        // While there is room the root does follow the keyboard, to the pixel or to the one the
        // rows round to.
        assert_eq!(below_root(0.0), 132);
        assert!((below_root(300.0) - 300).abs() <= 1);
        let floor = below_root(912.0);
        assert!((floor - 482).abs() <= 2, "the device showed 482 px, taffy says {floor}");
        for keyboard in [500.0, 700.0, 912.0, 1200.0] {
            assert_eq!(below_root(keyboard), floor, "{keyboard} px");
        }
    }

    /// Every `WidgetKind` the contract knows is mounted by the probe, so a host checked against it
    /// is checked against all of them and not a convenient subset.
    #[test]
    fn probe_mounts_every_widget_kind() {
        let _probe = PROBE_TESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut rt = Runtime::with_viewport(device_viewport());
        let _ = build_probe(&mut rt);
        let ops = rt.flush_mutations();

        let mounted: std::collections::BTreeSet<&str> = ops
            .iter()
            .filter_map(|op| match op {
                MutationOp::CreateView { kind, .. } => Some(kind.component().name),
                _ => None,
            })
            .collect();

        let missing: Vec<&str> = WidgetKind::ALL
            .iter()
            .map(|kind| kind.component().name)
            .filter(|name| !mounted.contains(name))
            .collect();
        assert!(missing.is_empty(), "the probe mounts no {missing:?}");
    }

    /// The route ops only leave Rust because the builder queues them, so check they are in the
    /// frame the rebuild produces -- otherwise the device run proves nothing about routing.
    #[test]
    fn route_ops_reach_the_frame() {
        let _probe = PROBE_TESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        WANT_PUSH.store(true, Ordering::Relaxed);
        let mut rt = Runtime::with_viewport(device_viewport());
        let _ = build_probe(&mut rt);
        let ops = rt.flush_mutations();
        assert!(
            ops.iter().any(|op| matches!(op, MutationOp::PushRoute { title: Some(t), .. } if t == "Probe Pushed")),
            "the rebuild queued no PushRoute",
        );
    }
}
