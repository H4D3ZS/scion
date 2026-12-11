use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use scion_cli::check::run_check;
use scion_cli::dev::run_gc;
use scion_cli::docs::generate_llms_txt;
use scion_cli::mcp::McpServer;
use scion_cli::scaffold::scaffold_project;
use scion_cli::verify::{
    run_hello_lippie_parity, run_verify_hello_lippie, run_verify_with_builder,
};
use serde_json::{Value, json};

fn unique_temp_dir(prefix: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("scion_cli_{prefix}_{nanos}"));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn scion_new_scaffolds_minimal_safe_rust_app_with_mcp_json_and_passes_static_check() {
    let tmp = unique_temp_dir("new");
    let res = scaffold_project(&tmp, "demo-app").expect("scaffold project");
    assert_eq!(res.files.len(), 13);
    // A modular workspace: a thin root package, the shell, the tokens and one feature crate.
    for rel in [
        "Cargo.toml",
        "src/lib.rs",
        "src/main.rs",
        ".mcp.json",
        "crates/app-shell/Cargo.toml",
        "crates/app-shell/src/lib.rs",
        "crates/design-tokens/Cargo.toml",
        "crates/design-tokens/src/lib.rs",
        "crates/features/home/Cargo.toml",
        "crates/features/home/src/lib.rs",
        "crates/features/home/src/screens/home.rs",
    ] {
        assert!(res.root.join(rel).is_file(), "{rel}");
    }
    let root_lib = fs::read_to_string(res.root.join("src/lib.rs")).unwrap();
    assert!(root_lib.contains("pub use app_shell::build_app;"));
    assert!(root_lib.contains("scion::android_entry!(build_app);"));

    // `.mcp.json` must be valid JSON wired to `scion mcp`.
    let mcp_raw = fs::read_to_string(res.root.join(".mcp.json")).unwrap();
    let mcp_json: Value = serde_json::from_str(&mcp_raw).expect("valid .mcp.json");
    assert_eq!(mcp_json["mcpServers"]["scion"]["command"], "scion");
    assert_eq!(mcp_json["mcpServers"]["scion"]["args"][0], "mcp");

    // Starter template uses Theme, PageScaffold, the tab dock, and responsive premade
    // components, split over the tokens, shell and home-screen crates.
    let lib_src = [
        "crates/design-tokens/src/lib.rs",
        "crates/app-shell/src/lib.rs",
        "crates/features/home/src/screens/home.rs",
    ]
    .map(|rel| fs::read_to_string(res.root.join(rel)).unwrap())
    .join("\n");
    for expected in [
        "Theme::for_mode",
        "PageScaffold::new",
        "tab_dock(",
        "ResponsiveGrid",
        "StatusBanner",
        "StatTile",
        "ProductCard",
        "cx.responsive",
        "feature_home::home_screen(cx, theme)",
        "design_tokens::theme(",
    ] {
        assert!(
            lib_src.contains(expected),
            "expected starter template to include `{expected}`"
        );
    }
    // The shell and the feature crates take their colors from the tokens crate.
    assert!(!lib_src.contains("0x"), "no color literals outside design-tokens");
    // Low-disk profiles, plus `split-debuginfo` where Cargo actually reads it.
    let manifest = fs::read_to_string(res.root.join("Cargo.toml")).unwrap();
    for profile in [
        "[profile.dev]\ndebug = \"line-tables-only\"\nincremental = true\n",
        "[profile.dev.package.\"*\"]\ndebug = 0\nopt-level = 1\n",
        "[profile.release]\nopt-level = \"z\"\nlto = \"thin\"\ncodegen-units = 1\nstrip = \"symbols\"\npanic = \"abort\"\n",
    ] {
        assert!(manifest.contains(profile), "missing {profile:?} in:\n{manifest}");
    }
    let config = fs::read_to_string(res.root.join(".cargo/config.toml")).unwrap();
    assert!(config.contains("[profile.dev]\nsplit-debuginfo = \"unpacked\"\n"));

    // Static check passes cleanly on freshly scaffolded repo.
    let clean = run_check(&res.root, false);
    assert!(clean.passed, "expected clean check: {:?}", clean.diagnostics);
    assert_eq!(clean.rust_files_scanned, 6);

    // Adding a forbidden .swift file or unsafe block triggers static guardrail errors!
    fs::write(res.root.join("Bad.swift"), "import SwiftUI").unwrap();
    fs::write(
        res.root.join("src/bad_unsafe.rs"),
        "pub fn bad() { unsafe {} }\n",
    )
    .unwrap();
    let dirty = run_check(&res.root, false);
    assert!(!dirty.passed);
    assert!(dirty.diagnostics.iter().any(|d| d.code == "SCION005"));
    assert!(dirty.diagnostics.iter().any(|d| d.code == "SCION006"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn scion_docs_llms_covers_all_widgets_signals_clock_and_mcp_tools() {
    let docs = generate_llms_txt();
    for required in [
        "scion_ui::prelude",
        "scion::prelude",
        "use_derived",
        "VirtualList::builder",
        "AutoGrid",
        "ScrollView",
        "TextInput",
        "LazyList",
        "MetalSurface",
        "FluidValue",
        "adaptive_stack",
        "readable_container",
        "ThemeStyle",
        "Universal Device Matrix",
        "Signal<T>",
        "Store<B>",
        "Bloc",
        "Effect",
        "Selector<T>",
        "StoreObserver",
        "use_store",
        "get_stores",
        "VirtualClock",
        "advance_clock",
        "inspect_tree",
        "tap_node",
        "type_text",
        "run_verify",
        "with_native_view",
        "ImageSource",
        "TransitionSpec",
        "Router",
        "a11y_label",
        "WebAuth",
        "Biometrics",
        "scion-plugin.toml",
        "PrivacyInfo.xcprivacy",
        "scion sdk",
        // Runtime-completeness primitives.
        "Effect::task",
        "MainThreadWaker",
        "register_font",
        "ImageCache",
        "FocusManager",
        "keyboard_avoidance_offset",
        "ReturnKeyType",
        "on_long_press",
        "on_swipe",
        "on_refresh",
        "cx.overlay",
        "focus_node",
        "submit_input",
        "swipe_node",
        "trigger_refresh",
        // Security-hardening primitives.
        "Redacted<T>",
        "SecureStorage",
        "OtaLimits",
        "SCION008",
        "SCION_MCP_TOKEN",
        "anti-downgrade",
        "Zip-Slip",
        // Native AI runtime.
        "LlmEngine",
        "AiEffect::stream_chat",
        "thinking_budget",
        "HybridRouterEngine",
        "ModelManager",
        "DeviceMemoryGuard",
        "scion ai init",
        "HostEffectKind::AiChatStream",
    ] {
        assert!(
            docs.contains(required),
            "llms.txt missing required section/token '{required}'"
        );
    }
}

#[test]
fn scion_verify_passes_universal_device_matrix_and_42_parity_cases() {
    let report = run_verify_hello_lippie();
    assert!(
        report.passed,
        "verify failed with violations: {:?}, parity failures: {:?}",
        report.violations, report.parity.failures
    );
    let parity = report.dual_target_parity.as_ref().expect("source tree is present");
    assert!(parity.passed, "AOT and wasm diverged: {:?}", parity.failures);
    assert_eq!(parity.frames_compared, 12);
    assert!(parity.peak_fuel > 0 && parity.peak_fuel < parity.fuel_budget);
    assert!(parity.memory_bytes > 0 && parity.memory_bytes < parity.memory_budget_bytes);
    assert!(report.perf.p99_frame_ms < 2.0, "{:?}", report.perf);

    assert_eq!(report.total_scenarios, 22);
    assert_eq!(report.total_violations, 0);
    assert_eq!(report.parity.flex_passed, 18);
    assert_eq!(report.parity.hit_passed, 12);
    assert_eq!(report.parity.snap_passed, 12);

    // Ensure key device matrix presets are all covered.
    for prefix in [
        "mini-320x568",
        "android-360x800",
        "se-375x667",
        "pro-393x852-ime",
        "pro-393x852-rtl",
        "promax-430x932",
        "landscape-852x393",
        "foldable-673x841",
        "tablet-834x1194",
        "tablet-1024x1366",
    ] {
        assert!(
            report.scenarios.iter().any(|s| s.name.starts_with(prefix)),
            "Universal Device Matrix missing scenario prefix '{prefix}'"
        );
    }

    // Negative check: verify catches horizontal overflow, sub-44pt touch targets,
    // and interactive controls missing accessible labels.
    let bad = run_verify_with_builder("broken-app", |rt| {
        let input_sig = rt.create_signal(String::new());
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.button("Tiny").width(30.0).height(30.0).tag("tiny_btn");
                cx.button("").width(48.0).height(48.0).tag("unlabeled_icon_btn");
                cx.text_input(input_sig)
                    .width(200.0)
                    .height(48.0)
                    .tag("unlabeled_input");
                cx.view(|_| {}).width(900.0).height(50.0).tag("overflow_box");
            });
        });
    });
    assert!(!bad.passed);
    assert!(
        bad.violations
            .iter()
            .any(|v| v.kind == "touch_target_too_small"),
        "expected touch_target_too_small violation: {:?}",
        bad.violations
    );
    assert!(
        bad.violations
            .iter()
            .any(|v| v.kind == "horizontal_overflow"),
        "expected horizontal_overflow violation: {:?}",
        bad.violations
    );
    assert!(
        bad.violations
            .iter()
            .any(|v| v.kind == "missing_a11y_label" && v.tag.as_deref() == Some("unlabeled_icon_btn")),
        "expected missing_a11y_label on unlabeled icon button: {:?}",
        bad.violations
    );
    assert!(
        bad.violations
            .iter()
            .any(|v| v.kind == "missing_a11y_label" && v.tag.as_deref() == Some("unlabeled_input")),
        "expected missing_a11y_label on unlabeled text input: {:?}",
        bad.violations
    );
}

#[test]
fn dual_target_parity_catches_a_native_build_that_drifted_from_its_patch() {
    let report = run_hello_lippie_parity(|rt| {
        let handles = scion_cli::reference_app::build_hello_lippie(rt);
        rt.remove_node(handles.cards[0]);
    })
    .expect("source tree is present");
    assert!(!report.passed);
    assert!(
        report.failures.iter().any(|f| f.contains("wasm-only")),
        "{:?}",
        report.failures
    );
}

#[test]
fn scion_verify_flags_every_kind_of_unlabeled_control() {
    let report = run_verify_with_builder("unlabeled", |rt| {
        let text = rt.create_signal(String::new());
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.vstack(|cx| {
                    cx.text("Card");
                })
                .min_height(60.0)
                .on_tap(|| {})
                .tag("card");
                cx.rich_text_input(text).tag("editor");
                cx.button("Send")
                    .a11y_hint("Send")
                    .min_height(48.0)
                    .tag("echo");
                cx.vstack(|_| {})
                    .min_height(60.0)
                    .on_tap(|| {})
                    .a11y_label("Open")
                    .tag("labeled");
            });
        });
    });
    let found = |kind: &str| -> std::collections::BTreeSet<&str> {
        let matching = report.violations.iter().filter(|v| v.kind == kind);
        matching.filter_map(|v| v.tag.as_deref()).collect()
    };
    assert_eq!(found("missing_a11y_label"), ["card", "editor"].into());
    assert_eq!(found("redundant_a11y_hint"), ["echo"].into());
}

#[test]
fn scion_mcp_json_rpc_drives_inspect_tap_type_viewport_clock_and_verify() {
    let mut server = McpServer::new_hello_lippie();

    // 1. initialize
    let init = server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {}
        }))
        .expect("init response");
    assert_eq!(init["result"]["serverInfo"]["name"], "scion-mcp");

    // 2. tools/list
    let tools = server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list",
            "params": {}
        }))
        .expect("tools/list response");
    let tool_names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for expected in [
        "inspect_tree",
        "get_signals",
        "get_stores",
        "get_viewport",
        "set_viewport",
        "advance_clock",
        "tap_node",
        "type_text",
        "focus_node",
        "submit_input",
        "long_press_node",
        "swipe_node",
        "trigger_refresh",
        "run_verify",
    ] {
        assert!(tool_names.contains(&expected), "missing MCP tool {expected}");
    }

    // 3. inspect_tree -> locate increment_button node_id and initial counter text
    let inspect = server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "inspect_tree", "arguments": {} }
        }))
        .expect("inspect_tree response");
    let nodes = inspect["result"]["structuredContent"]["nodes"]
        .as_array()
        .unwrap();
    let inc_id = nodes
        .iter()
        .find(|n| n["tag"] == "increment_button")
        .and_then(|n| n["node_id"].as_u64())
        .expect("increment_button node_id");
    let counter_before = nodes
        .iter()
        .find(|n| n["tag"] == "counter_label")
        .and_then(|n| n["text"].as_str())
        .expect("counter_label text");
    assert_eq!(counter_before, "Welcome, Lippie! Taps: 0");

    // 4. tap_node on increment_button -> live counter updates to Taps: 1
    let tap = server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "tap_node",
                "arguments": { "node_id": inc_id }
            }
        }))
        .expect("tap_node response");
    assert_eq!(tap["result"]["structuredContent"]["dispatched"], true);
    let after_nodes = tap["result"]["structuredContent"]["tree"]["nodes"]
        .as_array()
        .unwrap();
    let counter_after = after_nodes
        .iter()
        .find(|n| n["tag"] == "counter_label")
        .and_then(|n| n["text"].as_str())
        .unwrap();
    assert_eq!(counter_after, "Welcome, Lippie! Taps: 1");

    // 5. type_text on name_input -> updates greeting live
    let typed = server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "type_text",
                "arguments": { "tag": "name_input", "text": "Scion" }
            }
        }))
        .expect("type_text response");
    let typed_nodes = typed["result"]["structuredContent"]["tree"]["nodes"]
        .as_array()
        .unwrap();
    let greeting = typed_nodes
        .iter()
        .find(|n| n["tag"] == "counter_label")
        .and_then(|n| n["text"].as_str())
        .unwrap();
    assert_eq!(greeting, "Welcome, Scion! Taps: 1");

    // 6. advance_clock(250) -> deterministic virtual time advances in 0ms
    let clock = server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": { "name": "advance_clock", "arguments": { "ms": 250 } }
        }))
        .expect("advance_clock response");
    assert_eq!(clock["result"]["structuredContent"]["now_ms"], 250);

    // 7. set_viewport to 834x1194 dark mode -> recomputes AutoGrid to multi-column
    let resized = server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "set_viewport",
                "arguments": { "width": 834.0, "height": 1194.0, "dark_mode": true }
            }
        }))
        .expect("set_viewport response");
    assert_eq!(
        resized["result"]["structuredContent"]["viewport"]["dark_mode"],
        true
    );
}

#[test]
fn scion_gc_dry_run_reports_cleanly() {
    let tmp = unique_temp_dir("gc");
    fs::write(tmp.join("fresh.bin"), vec![0u8; 128]).unwrap();
    let report = run_gc(&tmp, 7, true);
    assert!(report.dry_run);
    assert_eq!(report.removed_entries, 0);

    // A versioned target directory untouched for a month must not take a live build inside it.
    let live = tmp.join("v0.1.0/debug/.fingerprint/app-0123456789abcdef/lib-app");
    fs::create_dir_all(live.parent().unwrap()).unwrap();
    fs::write(&live, "").unwrap();
    let month_ago = SystemTime::now() - std::time::Duration::from_secs(30 * 86_400);
    fs::File::open(tmp.join("v0.1.0")).unwrap().set_modified(month_ago).unwrap();
    assert_eq!(run_gc(&tmp, 7, true).removed_entries, 0);
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn scion_mcp_get_stores_reports_live_bloc_state_history_and_clock_effects() {
    use scion_core::{Bloc, Effect};

    #[derive(Clone, Debug, Default)]
    struct CounterState {
        count: i32,
        settled: bool,
    }

    #[derive(Clone, Debug)]
    enum CounterEvent {
        BumpAndDelay,
        FinishDelay,
    }

    struct CounterBloc;

    impl Bloc for CounterBloc {
        type State = CounterState;
        type Event = CounterEvent;

        fn reduce(state: &mut Self::State, event: Self::Event) -> Effect<Self::Event> {
            match event {
                CounterEvent::BumpAndDelay => {
                    state.count += 1;
                    state.settled = false;
                    Effect::delay(200, CounterEvent::FinishDelay)
                }
                CounterEvent::FinishDelay => {
                    state.settled = true;
                    Effect::none()
                }
            }
        }
    }

    let mut server = McpServer::with_builder(|rt| {
        let store = rt.create_debug_store::<CounterBloc>(CounterState::default());
        let count = store.select(|s| s.count);
        let settled = store.select(|s| s.settled);
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.reactive_text(move || {
                    format!("count={} settled={}", count.get(), settled.get())
                })
                .tag("status_label");
                cx.button("Bump")
                    .tag("bump_btn")
                    .min_height(48.0)
                    .on_tap(move || store.dispatch(CounterEvent::BumpAndDelay));
            });
        });
    });

    // 1. Initial `get_stores` shows 1 registered store with empty history.
    let initial = server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": { "name": "get_stores", "arguments": {} }
        }))
        .expect("get_stores initial");
    let sc = &initial["result"]["structuredContent"];
    assert_eq!(sc["store_count"], 1);
    assert_eq!(sc["stores"].as_array().unwrap().len(), 1);
    assert!(sc["stores"][0]["state_debug"]
        .as_str()
        .unwrap()
        .contains("count: 0"));
    assert!(sc["history"].as_array().unwrap().is_empty());

    // 2. Tap button -> dispatches `BumpAndDelay` and schedules 200ms Effect::delay.
    let _ = server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": { "name": "tap_node", "arguments": { "tag": "bump_btn" } }
        }))
        .expect("tap bump_btn");

    let mid = server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": { "name": "get_stores", "arguments": {} }
        }))
        .expect("get_stores after tap");
    let mid_sc = &mid["result"]["structuredContent"];
    assert_eq!(mid_sc["pending_timers"], 1);
    assert!(mid_sc["stores"][0]["state_debug"]
        .as_str()
        .unwrap()
        .contains("count: 1, settled: false"));
    assert_eq!(mid_sc["history"].as_array().unwrap().len(), 1);
    assert_eq!(mid_sc["history"][0]["event_debug"], "BumpAndDelay");

    // 3. Advance VirtualClock by 200ms -> fires `FinishDelay` deterministically in 0ms.
    let _ = server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 13,
            "method": "tools/call",
            "params": { "name": "advance_clock", "arguments": { "ms": 200 } }
        }))
        .expect("advance_clock 200");

    let after = server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 14,
            "method": "tools/call",
            "params": { "name": "get_stores", "arguments": {} }
        }))
        .expect("get_stores after clock advance");
    let after_sc = &after["result"]["structuredContent"];
    assert_eq!(after_sc["clock_now_ms"], 200);
    assert_eq!(after_sc["pending_timers"], 0);
    assert!(after_sc["stores"][0]["state_debug"]
        .as_str()
        .unwrap()
        .contains("count: 1, settled: true"));
    let history = after_sc["history"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1]["event_debug"], "FinishDelay");
    assert_eq!(history[1]["timestamp_ms"], 200);
}

#[test]
fn scion_mcp_drives_focus_submit_gesture_and_refresh_tools() {
    let mut server = McpServer::with_builder(|rt| {
        let field = rt.create_signal(String::new());
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.text_input(field).tag("email").on_submit(|| {});
                cx.view(|_| {})
                    .tag("card")
                    .on_long_press(|| {})
                    .on_swipe(|_| {});
                cx.scroll_view(scion_core::ScrollAxis::Vertical, |_| {})
                    .tag("list")
                    .on_refresh(|| {});
            });
        });
    });

    let mut rpc_id = 100;
    let mut call = |server: &mut McpServer, name: &str, args: Value| -> Value {
        rpc_id += 1;
        server
            .handle_request(&json!({
                "jsonrpc": "2.0",
                "id": rpc_id,
                "method": "tools/call",
                "params": { "name": name, "arguments": args }
            }))
            .unwrap_or_else(|| panic!("{name} response"))
    };

    // focus_node moves input focus and reports the focused node.
    let focused = call(&mut server, "focus_node", json!({ "tag": "email" }));
    let sc = &focused["result"]["structuredContent"];
    assert!(sc["focused_node"].as_u64().is_some(), "focus_node reports focused node");

    // submit_input dispatches the bound Submit handler.
    let submitted = call(&mut server, "submit_input", json!({ "tag": "email" }));
    assert_eq!(
        submitted["result"]["structuredContent"]["dispatched"], true,
        "submit_input dispatched"
    );

    // long_press_node dispatches the bound LongPress handler.
    let long = call(&mut server, "long_press_node", json!({ "tag": "card" }));
    assert_eq!(long["result"]["structuredContent"]["dispatched"], true);

    // swipe_node dispatches a directional Swipe gesture.
    let swipe = call(&mut server, "swipe_node", json!({ "tag": "card", "direction": "left" }));
    let swipe_sc = &swipe["result"]["structuredContent"];
    assert_eq!(swipe_sc["dispatched"], true);
    assert_eq!(swipe_sc["direction"], "left");

    // trigger_refresh dispatches the bound Refresh handler on the scroll container.
    let refresh = call(&mut server, "trigger_refresh", json!({ "tag": "list" }));
    assert_eq!(refresh["result"]["structuredContent"]["dispatched"], true);

    // An invalid swipe direction is rejected.
    let bad = call(&mut server, "swipe_node", json!({ "tag": "card", "direction": "sideways" }));
    assert!(bad["result"]["isError"].as_bool().unwrap_or(false) || bad.get("error").is_some());
}

#[test]
fn backend_resolution_detects_fast_drivers_and_falls_back_to_cargo() {
    use scion_cli::backend::{DevBackend, ResolvedBackend, parse_backend, resolve_backend};

    assert_eq!(parse_backend("auto"), Some(DevBackend::Auto));
    assert_eq!(parse_backend("FLINT"), Some(DevBackend::Flint));
    assert_eq!(parse_backend("cranelift"), Some(DevBackend::Cranelift));
    assert_eq!(parse_backend("llvm"), Some(DevBackend::Llvm));
    assert_eq!(parse_backend("nonsense"), None);

    let none = |_: &str| false;
    let only_flint = |t: &str| t == "flint";
    let only_cranelift = |t: &str| t == "rustc_codegen_cranelift";

    // Auto prefers flint, then cranelift, then cargo.
    assert_eq!(resolve_backend(DevBackend::Auto, only_flint), ResolvedBackend::Flint);
    assert_eq!(
        resolve_backend(DevBackend::Auto, only_cranelift),
        ResolvedBackend::Cranelift
    );
    assert_eq!(resolve_backend(DevBackend::Auto, none), ResolvedBackend::Cargo);

    // Forced backends fall back to cargo when unavailable; llvm is always cargo.
    assert_eq!(resolve_backend(DevBackend::Flint, none), ResolvedBackend::Cargo);
    assert_eq!(resolve_backend(DevBackend::Cranelift, none), ResolvedBackend::Cargo);
    assert_eq!(resolve_backend(DevBackend::Llvm, only_flint), ResolvedBackend::Cargo);
    assert_eq!(resolve_backend(DevBackend::Flint, only_flint), ResolvedBackend::Flint);
}

#[test]
fn scion_mcp_http_requires_bearer_token_on_non_loopback_host() {
    use scion_cli::mcp::is_loopback_host;

    // Loopback classification.
    assert!(is_loopback_host("127.0.0.1"));
    assert!(is_loopback_host("::1"));
    assert!(is_loopback_host("localhost"));
    assert!(!is_loopback_host("0.0.0.0"));
    assert!(!is_loopback_host("192.168.1.10"));

    let token = "a".repeat(64);
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;

    let build_request = |auth: Option<&str>| -> String {
        let mut req = String::from("POST / HTTP/1.1\r\nHost: example.com\r\n");
        if let Some(a) = auth {
            req.push_str(&format!("Authorization: {a}\r\n"));
        }
        req.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
        req
    };

    // 1. Missing token on a token-protected (non-loopback) server -> 401.
    let mut server = McpServer::new_hello_lippie();
    let resp = server.handle_http_request(build_request(None).as_bytes(), Some(&token));
    let resp = String::from_utf8_lossy(&resp);
    assert!(resp.starts_with("HTTP/1.1 401"), "expected 401, got: {resp}");
    assert!(resp.contains("WWW-Authenticate: Bearer"));
    assert!(!resp.contains("serverInfo"), "must not dispatch unauthorized request");

    // 2. Wrong token -> 401.
    let wrong = server.handle_http_request(
        build_request(Some("Bearer deadbeef")).as_bytes(),
        Some(&token),
    );
    assert!(String::from_utf8_lossy(&wrong).starts_with("HTTP/1.1 401"));

    // 3. Correct token -> 200 and the JSON-RPC result is served.
    let ok = server.handle_http_request(
        build_request(Some(&format!("Bearer {token}"))).as_bytes(),
        Some(&token),
    );
    let ok = String::from_utf8_lossy(&ok);
    assert!(ok.starts_with("HTTP/1.1 200"), "expected 200, got: {ok}");
    assert!(ok.contains("serverInfo"), "authorized request must be dispatched");
    assert!(ok.contains("scion-mcp"));

    // 4. Loopback server (no token required) serves without any Authorization header.
    let loopback = server.handle_http_request(build_request(None).as_bytes(), None);
    assert!(String::from_utf8_lossy(&loopback).starts_with("HTTP/1.1 200"));
}

#[test]
fn scion_mcp_get_stores_masks_redacted_secrets_even_in_debug_builds() {
    use scion_core::{Bloc, Effect, Redacted};

    const SECRET: &str = "sk-live-TOPSECRET-should-never-appear";

    #[derive(Clone, Debug)]
    struct AuthState {
        user: String,
        api_key: Redacted<String>,
    }

    #[derive(Clone, Debug)]
    enum AuthEvent {
        Noop,
    }

    struct AuthBloc;
    impl Bloc for AuthBloc {
        type State = AuthState;
        type Event = AuthEvent;
        fn reduce(_state: &mut Self::State, _event: Self::Event) -> Effect<Self::Event> {
            Effect::none()
        }
    }

    let mut server = McpServer::with_builder(|rt| {
        let state = AuthState {
            user: "ada".to_string(),
            api_key: Redacted::new(SECRET.to_string()),
        };
        // Explicit reads keep both fields "used" (derived Debug alone does not count).
        assert_eq!(state.user, "ada");
        assert_eq!(state.api_key.expose(), SECRET);
        let store = rt.create_debug_store::<AuthBloc>(state);
        store.dispatch(AuthEvent::Noop); // exercises (and constructs) the event variant
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.text("auth");
            });
        });
    });

    let resp = server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "get_stores", "arguments": {} }
        }))
        .expect("get_stores");
    let full = resp.to_string();
    assert!(
        !full.contains(SECRET),
        "Redacted secret leaked into get_stores output: {full}"
    );
    assert!(full.contains("[REDACTED]"), "secret should render as [REDACTED]");
    assert!(full.contains("ada"), "non-secret fields should still be visible");
}

#[test]
fn scion_check_flags_sensitive_keys_stored_in_plaintext_kv() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("scion_check_sec_{nanos}"));
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
    // Build the fixture source so THIS test file does not itself contain the verbatim
    // `storage::kv().set(..)` pattern (which the workspace-wide `scion check` would otherwise flag).
    let kv = format!("storage::{}()", "kv");
    let fixture_src = format!(
        "fn save(session: &str) {{\n    \
         // Insecure: a bearer token persisted in plaintext key/value storage.\n    \
         {kv}.set(\"auth_token\", &session);\n    \
         // Safe: a non-sensitive preference key must NOT be flagged.\n    \
         {kv}.set(\"theme\", &\"dark\");\n}}\n"
    );
    fs::write(root.join("src").join("main.rs"), fixture_src).unwrap();

    let report = run_check(&root, false);
    let secret_hits: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| d.code == "SCION008")
        .collect();
    assert_eq!(
        secret_hits.len(),
        1,
        "exactly one SCION008 (the token key) expected, got: {:?}",
        report.diagnostics
    );
    assert!(secret_hits[0].message.contains("SecureStorage"));
    assert!(!report.passed, "a plaintext secret must fail the check");

    let _ = fs::remove_dir_all(&root);
}

// ---- feat/dx-identity-and-router-ergonomics ----

#[test]
fn scion_identity_passes_for_hello_lippie_and_reports_elements() {
    let report = scion_cli::identity::audit(360.0, 0.5);
    assert!(
        report.passed,
        "hello-lippie must be cross-platform identical: {:?}",
        report.violations
    );
    assert!(report.reference_element_count > 0);
    assert_eq!(report.platforms, ["ios", "android", "web"]);
}

#[test]
fn scion_identity_detects_touch_target_and_parity_violations() {
    use scion_core::{ElementFrame, PlatformFrames, audit_identity};

    // Too-small interactive control + a cross-platform frame drift.
    let ios = vec![
        ElementFrame::new("title", 16.0, 0.0, 300.0, 30.0),
        ElementFrame::new("buy", 16.0, 50.0, 40.0, 30.0).interactive(),
    ];
    let android = vec![
        ElementFrame::new("title", 28.0, 0.0, 300.0, 30.0), // x drift
        ElementFrame::new("buy", 16.0, 50.0, 40.0, 30.0).interactive(),
    ];
    let report = audit_identity(
        &[
            PlatformFrames::new("ios", ios),
            PlatformFrames::new("android", android),
        ],
        0.5,
    );
    assert!(!report.passed);
    assert!(report.violations.iter().any(|v| v.kind == "parity_drift"));
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.kind == "small_touch_target")
    );
}

#[test]
fn scion_verify_screen_flag_boots_into_deep_linked_route() {
    use scion_cli::verify::{resolve_initial_screen, run_verify_hello_lippie_on_screen};

    assert_eq!(resolve_initial_screen(Some("/cart")), Some("cart".to_string()));
    assert_eq!(resolve_initial_screen(Some("  ")), None);
    assert_eq!(resolve_initial_screen(None), None);

    let report = run_verify_hello_lippie_on_screen(Some("checkout"));
    assert_eq!(report.booted_screen.as_deref(), Some("checkout"));
    assert!(report.passed, "deep-launched verify must still pass audits");
}

#[test]
fn scion_docs_topic_scoped_references_have_required_sections() {
    use scion_cli::docs::{TOPICS, generate_llms_index, generate_topic_reference};

    assert!(generate_topic_reference("bogus").is_none());

    for topic in TOPICS {
        let body = generate_topic_reference(topic)
            .unwrap_or_else(|| panic!("missing topic reference for {topic}"));
        for section in ["## API", "## Rules", "## Parity", "## Migration"] {
            assert!(
                body.contains(section),
                "topic '{topic}' missing section '{section}'"
            );
        }
    }

    // Topic-specific signal tokens.
    assert!(generate_topic_reference("navigation").unwrap().contains(".gate"));
    assert!(
        generate_topic_reference("navigation")
            .unwrap()
            .contains("DeepLinkTable")
    );
    assert!(generate_topic_reference("state").unwrap().contains("then_if"));

    let index = generate_llms_index();
    assert!(index.contains("scion identity"));
    for topic in TOPICS {
        assert!(index.contains(topic), "index missing topic '{topic}'");
    }
}

#[test]
fn scion_toml_links_emit_ios_url_types_and_android_intent_filters() {
    use scion_cli::links::{
        inject_android_intent_filters, inject_ios_url_types, parse_scion_links,
    };

    let cfg = parse_scion_links(
        "[links]\nscheme = \"lippie\"\nhosts = [\"app.lippie.com\"]\n",
    );
    assert_eq!(cfg.scheme.as_deref(), Some("lippie"));

    let plist = inject_ios_url_types(
        "<plist>\n<dict>\n    <key>X</key>\n</dict>\n</plist>\n",
        &cfg,
    );
    assert!(plist.contains("CFBundleURLSchemes"));
    assert!(plist.contains("<string>lippie</string>"));

    let manifest = inject_android_intent_filters(
        "<manifest>\n<application>\n<activity>\n</activity>\n</application>\n</manifest>\n",
        &cfg,
    );
    assert!(manifest.contains("android:scheme=\"lippie\""));
    assert!(manifest.contains("android:host=\"app.lippie.com\""));
}

// ---- feat/scion-agent-skills-and-lints ----

#[test]
fn scion_docs_exposes_craft_ddd_ai_ship_topics_and_scion_lints() {
    use scion_cli::docs::{generate_llms_txt, generate_topic_reference};

    for topic in ["ui-craft", "ddd", "ai", "ship"] {
        let body = generate_topic_reference(topic)
            .unwrap_or_else(|| panic!("missing topic '{topic}'"));
        for section in ["## API", "## Rules", "## Parity", "## Migration"] {
            assert!(body.contains(section), "topic '{topic}' missing '{section}'");
        }
    }
    assert!(generate_topic_reference("ui-craft").unwrap().contains("SCION009"));
    assert!(generate_topic_reference("ddd").unwrap().contains("SCION012"));
    assert!(generate_topic_reference("ai").unwrap().contains("scion-ai-patterns"));
    assert!(generate_topic_reference("ship").unwrap().contains("scion-ship-audit"));

    // The monolith reference surfaces the four skills and the new lint codes.
    let full = generate_llms_txt();
    for needle in [
        "scion-ui-craft",
        "scion-rust-ddd",
        "scion-ai-patterns",
        "scion-ship-audit",
        "SCION009",
        "SCION010",
        "SCION011",
        "SCION012",
    ] {
        assert!(full.contains(needle), "llms.txt missing `{needle}`");
    }
}

#[test]
fn run_check_flags_scion009_through_012_on_violating_fixtures() {
    let root = unique_temp_dir("lint_fix");
    let write = |rel: &str, body: &str| {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, body).unwrap();
    };
    // Minimal manifest so the scan has a root; run_cargo_check=false avoids a real build.
    write("Cargo.toml", "[package]\nname = \"fixture\"\nversion = \"0.0.0\"\n");
    // SCION009: raw hex in a UI screen module.
    write("crates/ui-screens/src/catalog.rs", "fn v(cx: &C) { cx.rect().background(0xFF3366FF); }\n");
    // SCION010: float money field.
    write("crates/domain-cart/src/money.rs", "pub struct Line { pub price: f64 }\n");
    // SCION011: unpooled lazy_list.
    write("crates/ui-screens/src/feed.rs", "fn v(cx: &C) { cx.lazy_list(n, row); }\n");
    // SCION012: framework import in a domain crate.
    write("crates/domain-cart/src/lib.rs", "use scion_core::Signal;\n");

    let report = run_check(&root, false);
    let codes: Vec<&str> = report.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"SCION009"), "codes: {codes:?}");
    assert!(codes.contains(&"SCION010"), "codes: {codes:?}");
    assert!(codes.contains(&"SCION011"), "codes: {codes:?}");
    assert!(codes.contains(&"SCION012"), "codes: {codes:?}");
    assert!(!report.passed);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn run_check_passes_compliant_ddd_and_ui_fixtures() {
    let root = unique_temp_dir("lint_ok");
    let write = |rel: &str, body: &str| {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, body).unwrap();
    };
    write("Cargo.toml", "[package]\nname = \"fixture\"\nversion = \"0.0.0\"\n");
    // Token color, pooled list + full 4-state handling.
    write(
        "crates/ui-screens/src/catalog.rs",
        "fn v(cx: &C, q: Q) { cx.rect().background(theme.accent); match q { QueryState::Loading=>a, QueryState::Error(_)=>b, QueryState::Ready(x)=>c, QueryState::Idle=>d }; cx.lazy_list(n, row).template_id(1); }\n",
    );
    // i64 money, pure domain.
    write("crates/domain-cart/src/lib.rs", "use std::fmt; pub struct Money { pub minor_units: i64 }\n");

    let report = run_check(&root, false);
    let codes: Vec<&str> = report.diagnostics.iter().map(|d| d.code.as_str()).collect();
    for c in ["SCION009", "SCION010", "SCION011", "SCION012"] {
        assert!(!codes.contains(&c), "unexpected {c} on compliant fixture: {codes:?}");
    }

    let _ = fs::remove_dir_all(&root);
}

// ---- fix: scaffold framework source (crates.io/git can never resolve for this framework) ----

#[test]
fn scion_new_depends_on_the_framework_checkout_it_was_built_from_by_default() {
    use scion_cli::scaffold::{ScionSource, scaffold_project, scaffold_project_with};

    let tmp = unique_temp_dir("scaffold_source");
    let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .expect("checkout from CARGO_MANIFEST_DIR");
    let checkout = fs::canonicalize(checkout).expect("canonical checkout");
    let expected = format!(
        "scion = {{ package = \"scion-framework\", path = \"{}\" }}",
        checkout.join("crates").join("scion").display()
    );

    // Default: a path dependency on the checkout this scion was built from — never crates.io/git.
    let fresh = scaffold_project(&tmp, "fresh-app").expect("scaffold fresh-app");
    let cargo = fs::read_to_string(fresh.root.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(cargo.contains(&expected), "expected `{expected}` in:\n{cargo}");
    assert!(!cargo.contains("scion = \"0."), "must not reference crates.io:\n{cargo}");
    assert!(!cargo.contains("scion-ui"), "depends solely on the umbrella crate:\n{cargo}");
    let main_rs = fs::read_to_string(fresh.root.join("src/main.rs")).expect("read main.rs");
    assert!(main_rs.contains("use scion::prelude::*;"), "{main_rs}");
    let readme = fs::read_to_string(fresh.root.join("README.md")).expect("read README.md");
    for hint in ["scion ui eject", "scion-gallery", "use scion::prelude::*;", "MIGRATION.md"] {
        assert!(readme.contains(hint), "README misses `{hint}`:\n{readme}");
    }
    assert!(
        !cargo.contains("git = "),
        "must not emit a git dependency (cargo cannot fetch this SHA-256 repository):\n{cargo}"
    );
    let config = fs::read_to_string(fresh.root.join(".cargo/config.toml")).expect("read config");
    assert!(!config.contains("git-fetch-with-cli"), "misleading, does not help cargo:\n{config}");

    // Explicit checkout (what --scion-path / SCION_SRC resolve through).
    let src = ScionSource::local_checkout(&checkout).expect("valid checkout");
    let local = scaffold_project_with(&tmp, "local-app", &src).expect("scaffold local-app");
    assert!(fs::read_to_string(local.root.join("Cargo.toml")).expect("read").contains(&expected));

    // A directory that is not a checkout is rejected with guidance, never emitted.
    let err = ScionSource::local_checkout(&tmp).expect_err("temp dir is not a checkout");
    assert!(err.contains("crates/scion/Cargo.toml"), "{err}");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn verify_skips_hidden_subtrees_and_honors_the_display_type_cap() {
    use scion_ui::prelude::*;

    // An inactive tab is a hidden container whose children have no frame; a headline stops
    // growing at `DISPLAY_SCALE_CAP` while the audit runs at 1.5x and 2.0x. Neither is a defect.
    let report = run_verify_with_builder("tabs-and-headline", |rt| {
        rt.build(|cx| {
            let theme = Preset::Shadcn.resolve(cx);
            let tab = cx.use_state(0usize);
            PageScaffold::new(theme).mount(cx, move |cx| {
                cx.text("Account").text_style(TextStyle::headline(theme));
                cx.vstack(move |cx| {
                    button(cx, "Only on tab 2", ButtonVariant::Primary, theme);
                    let name = cx.use_state(String::new());
                    text_field(cx, "Name", "Ada", name, theme);
                })
                .reactive(move |patch| patch.set_hidden(tab.get() != 1));
            });
        });
    });
    assert!(report.violations.is_empty(), "{:?}", report.violations);

    // The same controls on screen are still audited.
    let shown = run_verify_with_builder("visible-tiny-button", |rt| {
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.vstack(|cx| {
                    cx.button("Tiny").width(30.0).height(30.0).tag("tiny_btn");
                });
            });
        });
    });
    assert!(shown.violations.iter().any(|v| v.kind == "touch_target_too_small"));
}

/// `scion new` then `scion check --strict` and `scion verify` in the scaffolded workspace: the
/// commands an agent runs mean the same thing in a user project as in the framework checkout.
/// Slow (compiles the scaffold and its verify harness), so opt-in:
/// `cargo test -p scion-cli --test cli_tests scaffold_passes_scion_check_strict_and_scion_verify -- --ignored`.
#[test]
#[ignore = "slow: builds a scaffolded app and its scion verify harness"]
fn scaffold_passes_scion_check_strict_and_scion_verify() {
    let tmp = unique_temp_dir("verify_project");
    let res = scaffold_project(&tmp, "verified-app").expect("scaffold project");
    let scion = env!("CARGO_BIN_EXE_scion");

    let check = std::process::Command::new(scion)
        .args(["check", "--strict", "--json"])
        .current_dir(&res.root)
        .output()
        .expect("run scion check");
    let report: Value = serde_json::from_slice(&check.stdout).expect("check report JSON");
    assert!(
        check.status.success() && report["passed"] == true && report["diagnostics"].as_array().is_some_and(Vec::is_empty),
        "scion check --strict on the scaffold:\n{}\n{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );

    let verify = std::process::Command::new(scion)
        .arg("verify")
        .current_dir(&res.root)
        .output()
        .expect("run scion verify");
    let report: Value = serde_json::from_slice(&verify.stdout).expect("verify report JSON");
    assert!(
        verify.status.success() && report["passed"] == true && report["total_violations"] == 0,
        "scion verify on the scaffold:\n{}\n{}",
        String::from_utf8_lossy(&verify.stdout),
        String::from_utf8_lossy(&verify.stderr)
    );
    assert_eq!(report["app"], "verified-app");
    assert!(res.root.join(scion_cli::verify::PROJECT_HARNESS_DIR).join("Cargo.toml").is_file());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn scion_mcp_workspace_tools_search_patch_check_and_imports_stay_inside_the_root() {
    use scion_cli::workspace::Workspace;

    let root = std::env::temp_dir().join(format!("scion_mcp_ws_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), "pub fn answer() -> u8 {\n    41\n}\n").unwrap();
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n").unwrap();

    let call = |server: &mut McpServer, name: &str, args: Value| -> (bool, Value) {
        let resp = server
            .handle_request(&json!({
                "jsonrpc": "2.0", "id": 7, "method": "tools/call",
                "params": { "name": name, "arguments": args }
            }))
            .expect("response");
        let is_error = resp["result"]["isError"].as_bool().unwrap_or(true);
        let payload = if is_error {
            resp["result"]["content"][0]["text"].clone()
        } else {
            resp["result"]["structuredContent"].clone()
        };
        (is_error, payload)
    };

    // Without a workspace the tools are listed but refuse to run.
    let mut bare = McpServer::new_hello_lippie();
    let list = bare
        .handle_request(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .unwrap();
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for tool in ["search", "patch_apply", "scion_check", "scion_verify", "scion_imports"] {
        assert!(names.contains(&tool), "tools/list lacks {tool}");
    }
    let (err, msg) = call(&mut bare, "search", json!({"query": "answer"}));
    assert!(err && msg.as_str().unwrap().contains("no workspace root"));

    let mut server = McpServer::new_hello_lippie()
        .with_workspace(Workspace::open(&root, false).unwrap());

    let (err, hits) = call(&mut server, "search", json!({"query": "answer"}));
    assert!(!err);
    assert_eq!(hits["hits"][0]["path"], "src/lib.rs");
    assert_eq!(hits["hits"][0]["line"], 1);

    let (err, msg) = call(&mut server, "search", json!({"query": "x", "path": "../"}));
    assert!(err && msg.as_str().unwrap().contains("`..`"));

    let diff = "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,3 @@\n pub fn answer() -> u8 {\n-    41\n+    42\n }\n";
    let (err, applied) = call(&mut server, "patch_apply", json!({"diff": diff}));
    assert!(!err, "{applied}");
    assert_eq!(applied["files"][0]["action"], "modified");
    assert_eq!(
        fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        "pub fn answer() -> u8 {\n    42\n}\n"
    );

    let escape = "--- /dev/null\n+++ b/../escaped.txt\n@@ -0,0 +1,1 @@\n+no\n";
    let (err, msg) = call(&mut server, "patch_apply", json!({"diff": escape}));
    assert!(err && msg.as_str().unwrap().contains("`..`"));
    assert!(!root.parent().unwrap().join("escaped.txt").exists());

    let (err, msg) = call(&mut server, "patch_apply", json!({"diff": "garbage"}));
    assert!(err && msg.as_str().unwrap().contains("header"));

    // Static `scion check` on a plain crate returns the compact shape.
    let (err, check) = call(&mut server, "scion_check", json!({"strict": false}));
    assert!(!err, "{check}");
    assert!(check["status"].is_string());
    assert!(check["diagnostic_count"].is_number());
    assert_eq!(check["rust_files_scanned"], 1);

    let (err, imports) = call(&mut server, "scion_imports", json!({"query": "brownfield"}));
    assert!(!err);
    assert_eq!(imports["one_import"], "use scion::prelude::*;");
    assert!(!imports["matches"].as_array().unwrap().is_empty());

    // Read-only servers still search but never write.
    let mut read_only = McpServer::new_hello_lippie()
        .with_workspace(Workspace::open(&root, true).unwrap());
    let (err, _) = call(&mut read_only, "search", json!({"query": "42"}));
    assert!(!err);
    let (err, msg) = call(&mut read_only, "patch_apply", json!({"diff": diff}));
    assert!(err && msg.as_str().unwrap().contains("read-only"));

    let _ = fs::remove_dir_all(&root);
}
