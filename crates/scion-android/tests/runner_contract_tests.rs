//! Keeps the Java runner in step with the Rust that drives it. Nothing else does: the two are
//! compiled apart, and meet only when an app launches.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use scion_android::{AndroidFramePacker, navigation_event_from_wire};
use scion_core::{
    LifecycleEvent, MutationOp, NavigationDecision, NavigationPhase, NodeId, WebViewConfig,
    WebViewPolicy,
};

fn repo_file(path: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(path);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn java(class: &str) -> String {
    repo_file(&format!("templates/android-runner/src/dev/scion/runner/{class}.java"))
}

/// `NAME = value;` integer constants on lines that start with `prefix`.
fn constants(source: &str, prefix: &str) -> BTreeMap<String, i32> {
    source
        .lines()
        .filter_map(|line| line.trim().strip_prefix(prefix))
        .filter_map(|rest| rest.split_once(" = "))
        .filter_map(|(name, value)| {
            let name = name.trim_end_matches(": i32");
            let value = value.trim_end_matches(';').parse().ok()?;
            name.starts_with("OP_").then(|| (name.to_string(), value))
        })
        .collect()
}

#[test]
fn java_knows_every_opcode_rust_sends() {
    let rust = constants(&repo_file("crates/scion-android/src/pack.rs"), "pub const ");
    let mounter = java("ScionViewMounter");
    assert_eq!(constants(&mounter, "private static final int "), rust);
    // 33 mutation opcodes (1..=33) plus the OP_MOTION record (64).
    assert_eq!(rust.len(), 34);
    for name in rust.keys() {
        assert!(mounter.contains(&format!("case {name}: {{")), "{name} is not handled");
    }
}

#[test]
fn java_declares_every_native_method_rust_exports() {
    let bridge = repo_file("crates/scion-android/src/jni_bridge.rs");
    let activity = java("ScionHost");
    let exported: Vec<&str> = bridge
        .split("fn Java_dev_scion_runner_ScionHost_")
        .skip(1)
        .filter_map(|rest| rest.split('<').next())
        .collect();
    assert!(exported.len() >= 10, "{exported:?}");
    let declared: Vec<&str> = activity
        .split("public native ")
        .skip(1)
        .filter_map(|rest| rest.split('(').next()?.split(' ').nth(1))
        .collect();
    for method in &declared {
        assert!(exported.contains(method), "Java calls {method}, which Rust does not export");
    }
    for method in exported {
        // The runner has no swipe or pan recognizers yet.
        let unused = ["nativeDispatchSwipe", "nativeDispatchPan"].contains(&method);
        assert!(unused || declared.contains(&method), "Java never calls {method}");
    }
}

#[test]
fn java_defines_every_method_rust_calls_with_the_same_signature() {
    let bridge = repo_file("crates/scion-android/src/jni_bridge.rs");
    let measure = repo_file("crates/scion-android/src/measure.rs");
    let (mounter, activity) = (java("ScionViewMounter"), java("ScionHost"));
    let flat = |source: &str| source.split_whitespace().collect::<Vec<_>>().join(" ");
    for (rust, signature, java, declaration) in [
        (
            &bridge,
            "(Ljava/nio/ByteBuffer;I)V",
            &mounter,
            "public void applyFrame(ByteBuffer buffer, int length)",
        ),
        (&bridge, "()V", &activity, "public void postToMainThread()"),
        (
            &measure,
            "(Ljava/lang/String;FIF)J",
            &mounter,
            "public long measureText( String text, float scaledFontSizeSp, int weight, float maxWidthDp)",
        ),
    ] {
        assert!(rust.contains(&format!("jni_sig!(\"{signature}\")")), "{signature}");
        assert!(flat(java).contains(declaration), "{declaration}");
    }
}

/// `scion::net` on Android: every `ScionNet` method Rust calls exists with the signature Rust
/// uses, every callback Java makes is exported, and both agree on the error and event codes.
#[test]
fn scion_net_matches_its_rust_bridge() {
    let rust = repo_file("crates/scion-android/src/net.rs");
    let net = java("ScionNet");
    let flat = |source: &str| source.split_whitespace().collect::<Vec<_>>().join(" ");
    for (name, signature, declaration) in [
        (
            "start",
            "(JLjava/lang/String;Ljava/lang/String;[Ljava/lang/String;[BIZ)V",
            "public static void start(long id, String method, String url, String[] headers, byte[] body, int timeoutMs, boolean stream)",
        ),
        ("cancel", "(J)V", "public static void cancel(long id)"),
        ("wsOpen", "(JLjava/lang/String;)V", "public static void wsOpen(long id, String url)"),
        ("wsSend", "(JZ[B)V", "public static void wsSend(long id, boolean text, byte[] data)"),
        ("wsClose", "(J)V", "public static void wsClose(long id)"),
    ] {
        assert!(flat(&rust).contains(&format!("jni_str!(\"{name}\"), jni_sig!(\"{signature}\")")), "{name}{signature}");
        assert!(flat(&net).contains(declaration), "{declaration}");
    }
    let exported: Vec<&str> = rust
        .split("fn Java_dev_scion_runner_ScionNet_")
        .skip(1)
        .filter_map(|rest| rest.split('<').next())
        .collect();
    let declared: Vec<&str> = net
        .split("static native void ")
        .skip(1)
        .filter_map(|rest| rest.split('(').next())
        .collect();
    assert_eq!(exported, declared);
    assert!(flat(&net).contains("ERR_UNSUPPORTED = 0, ERR_TRANSPORT = 1, ERR_TIMEOUT = 2"));
    assert!(rust.contains("0 => NetError::Unsupported(message),\n        2 => NetError::Timeout,"));
    assert!(flat(&net).contains("WS_TEXT = 0, WS_BINARY = 1, WS_CLOSED = 2, WS_FAILED = 3"));
    assert!(rust.contains("/// Socket `id` event (reader thread): 0 text, 1 binary, 2 closed cleanly, 3 failed"));
    // A raw SSLSocket does not verify the hostname unless asked to.
    assert!(net.contains("setEndpointIdentificationAlgorithm(\"HTTPS\")"));
    let script = repo_file("scripts/build-android-runner.sh");
    assert!(script.contains("ScionNet.java"), "the runner build compiles ScionNet");
}

#[test]
fn hot_reload_methods_match_the_rust_bridge() {
    let rust = repo_file("crates/scion-android/src/jni_bridge.rs");
    let mounter = java("ScionViewMounter");
    let flat = |source: &str| source.split_whitespace().collect::<Vec<_>>().join(" ");
    for (name, signature, declaration) in [
        ("hotShowError", "(Ljava/lang/String;)V", "public void hotShowError(String text)"),
        ("hotHideError", "()V", "public void hotHideError()"),
        ("hotScrollOffset", "(J)[I", "public int[] hotScrollOffset(long id)"),
        ("hotSetScrollOffset", "(JII)V", "public void hotSetScrollOffset(long id, int x, int y)"),
        ("hotSetShader", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", "public String hotSetShader(String name, String main)"),
    ] {
        let call = format!("jni_str!(\"{name}\"), jni_sig!(\"{signature}\")");
        assert!(flat(&rust).contains(&call), "{call}");
        assert!(flat(&mounter).contains(declaration), "{declaration}");
    }
    // `scion dev` names AGSL files by preset; the runner maps the same names to the same codes.
    assert!(flat(&mounter).contains(r#"case "aurora": return 0; case "ripple": return 1; case "foil": return 2; case "grain": return 3;"#));
}

#[test]
fn bundled_dex_was_built_from_these_sources() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../templates/android-runner/classes.dex");
    let dex = fs::read(path).expect("classes.dex");
    let contains = |name: &str| dex.windows(name.len()).any(|window| window == name.as_bytes());
    for name in [
        "postToMainThread",
        "nativeOnLifecycle",
        "nativeDecideNavigation",
        "nativeCreatePlatformView",
        "shouldInterceptRequest",
        "applyFrame",
        "Ldev/scion/runner/ScionWireDecoder;",
        "Ldev/scion/runner/ScionFrameProbe;",
        "Ldev/scion/runner/ScionNet;",
        "nativeOnWsEvent",
        "Sec-WebSocket-Accept",
    ] {
        assert!(contains(name), "{name} missing; run scripts/build-android-runner.sh");
    }
}

#[test]
fn wire_codes_decode_to_events() {
    let activity = java("ScionHost");
    for (name, event) in [
        ("FOREGROUND", LifecycleEvent::Foreground),
        ("INACTIVE", LifecycleEvent::Inactive),
        ("BACKGROUND", LifecycleEvent::Background),
        ("LOW_MEMORY", LifecycleEvent::LowMemory),
    ] {
        assert!(activity.contains(&format!("int LIFECYCLE_{name} = {};", event.code())));
        assert_eq!(LifecycleEvent::from_code(event.code()), Some(event));
    }
    assert_eq!(LifecycleEvent::from_code(4), None);
    let phases: Vec<_> = (0..6)
        .map(|code| navigation_event_from_wire(code, String::new()).phase)
        .collect();
    assert_eq!(
        phases,
        [
            NavigationPhase::Started,
            NavigationPhase::Finished,
            NavigationPhase::Failed,
            NavigationPhase::Blocked,
            NavigationPhase::Callback,
            NavigationPhase::Failed,
        ]
    );
}

#[test]
fn packer_enforces_a_web_view_policy_for_as_long_as_the_view_lives() {
    let id = NodeId::default();
    let allowed = "https://example.com/";
    let policy = WebViewPolicy::new(["example.com"])
        .and_then(|p| p.with_callback("myapp://done"))
        .expect("policy");
    let config = WebViewConfig::new(allowed, policy).expect("config");
    let blocked = |d: NavigationDecision| matches!(d, NavigationDecision::Block(_));

    let mut packer = AndroidFramePacker::new();
    let policies = packer.web_policies();
    assert!(blocked(policies.decide(id, allowed)), "nothing loaded");
    packer.pack_frame(&[MutationOp::LoadWebView { id, config }]);
    assert_eq!(policies.decide(id, allowed), NavigationDecision::Allow);
    assert_eq!(policies.decide(id, "myapp://done"), NavigationDecision::Callback);
    assert!(blocked(policies.decide(id, "https://evil.com/")));
    packer.pack_frame(&[MutationOp::DestroyView { id }]);
    assert!(blocked(policies.decide(id, allowed)), "view is gone");
}

/// `static final <type> NAME = value;` in a Java source, as text.
fn java_constant(source: &str, name: &str) -> String {
    source
        .lines()
        .find_map(|l| l.trim().strip_prefix("static final ").and_then(|r| r.split_once(&format!(" {name} = "))).map(|(_, v)| v.trim_end_matches(';').trim().to_string()))
        .unwrap_or_else(|| panic!("{name} not found"))
}

#[test]
fn java_velocity_and_pacing_match_rust() {
    use scion_layout::motion::{VELOCITY_HORIZON_S, VELOCITY_MAX_SAMPLES, VELOCITY_STOP_GAP_S};
    let velocity = java("ScionVelocity");
    assert_eq!(java_constant(&velocity, "HORIZON_S").parse::<f64>().unwrap(), VELOCITY_HORIZON_S);
    assert_eq!(java_constant(&velocity, "STOP_GAP_S").parse::<f64>().unwrap(), VELOCITY_STOP_GAP_S);
    assert_eq!(java_constant(&velocity, "MAX_SAMPLES").parse::<usize>().unwrap(), VELOCITY_MAX_SAMPLES);
    assert!(velocity.contains("getHistoricalX(i)") && velocity.contains("getHistoricalEventTimeNanos(i)"));
    let mounter = java("ScionViewMounter");
    let ambient = java_constant(&mounter, "LOW_POWER_AMBIENT_HZ").trim_end_matches('f').parse::<f32>().unwrap();
    assert_eq!(ambient, scion_core::display::LOW_POWER_AMBIENT_HZ);
    // Shader time follows the frame being drawn, never a fixed step or the wall clock.
    assert!(mounter.contains("AnimationUtils.currentAnimationTimeMillis()"));
    assert!(!mounter.contains("android.view.VelocityTracker"), "every drag uses ScionVelocity");
    let activity = java("ScionHost");
    for api in ["getSupportedModes()", "isPowerSaveMode()", "hasArrSupport()", "setFrameRatePowerSavingsBalanced(true)", "REQUESTED_FRAME_RATE_CATEGORY_HIGH", "preferredDisplayModeId"] {
        assert!(activity.contains(api), "ScionHost never uses {api}");
    }
}

/// `.test_id()` reaches Espresso / UiAutomator / Maestro on Android as the view tag and the
/// node's `resource-id`, apart from the spoken `contentDescription`; caught Rust panics reach
/// the host's `CrashListener`.
#[test]
fn java_exposes_test_ids_and_crash_reports_the_way_rust_sends_them() {
    let mounter = java("ScionViewMounter");
    for api in ["String testId = optString(strings, opcodes[oi++]);", "view.setTag(testId);", "info.setViewIdResourceName(resourceName);", ":id/\" + testId"] {
        assert!(mounter.contains(api), "ScionViewMounter misses `{api}`");
    }
    let host = java("ScionHost");
    for api in ["interface CrashListener", "void onCrash(String entryPoint, String message, String file, int line, String thread)", "interface EventListener", "void onHostEvent(String name, String payloadJson)"] {
        assert!(host.contains(api), "ScionHost misses `{api}`");
    }
    let bridge = repo_file("crates/scion-android/src/jni_bridge.rs");
    assert!(bridge.contains("jni_sig!(\"(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/String;)V\")"));
    assert!(bridge.contains("jni_sig!(\"(Ljava/lang/String;Ljava/lang/String;)V\")"));
    // Every native entry point that touches runtime state runs behind the panic firewall.
    let guarded = bridge.matches("scion_core::crash::guard_mut(\"native").count();
    assert!(guarded >= 16, "{guarded} guarded natives");
}
