//! Keeps the Java runner in step with the Rust that drives it. Nothing else does: the two are
//! compiled apart, and meet only when an app launches.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use scion_android::{AndroidFramePacker, event_haptic, navigation_event_from_wire};
use scion_core::{
    EventKind, EventPayload, HapticStyle, LifecycleEvent, MutationOp, NavigationDecision, NavigationPhase,
    NodeId, Runtime, WebViewConfig, WebViewPolicy,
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
    // 41 mutation opcodes (1..=41) plus the OP_MOTION (64), OP_SET_TAG (65), OP_NATIVE (66) and OP_ENTRY (67) records.
    assert_eq!(rust.len(), 45);
    for name in rust.keys() {
        assert!(mounter.contains(&format!("case {name}: {{")), "{name} is not handled");
    }
}

/// The motion channel has its own fixed-stride protocol with a Rust encoder and a hand-written
/// Java decoder. Nothing but this test stops the two from disagreeing about a stride or a channel
/// bit, which would silently animate the wrong property on device.
#[test]
fn java_motion_protocol_matches_the_rust_encoder() {
    use scion_android::motion_wire;

    let mounter = java("ScionViewMounter");
    let expect = |name: &str, value: i32| {
        let text = java_int_constant(&mounter, name);
        let parsed = parse_java_int(&text)
            .unwrap_or_else(|| panic!("{name} is not an integer literal expression: {text:?}"));
        assert_eq!(parsed, value, "{name} disagrees with Rust");
    };

    // "SCNM" little-endian, spelled out byte-by-byte in Java.
    expect("MOTION_MAGIC", motion_wire::MAGIC as i32);
    expect("MOTION_VERSION", i32::from(motion_wire::VERSION));
    expect("MOTION_HEADER_BYTES", motion_wire::HEADER_BYTES as i32);
    expect("MOTION_FRAME_BYTES", motion_wire::FRAME_BYTES as i32);
    expect("MOTION_GHOST_BYTES", motion_wire::GHOST_BYTES as i32);
    for (name, bit) in [
        ("MOTION_CH_TRANSLATE_X", motion_wire::CH_TRANSLATE_X),
        ("MOTION_CH_TRANSLATE_Y", motion_wire::CH_TRANSLATE_Y),
        ("MOTION_CH_SCALE_X", motion_wire::CH_SCALE_X),
        ("MOTION_CH_SCALE_Y", motion_wire::CH_SCALE_Y),
        ("MOTION_CH_ROTATE", motion_wire::CH_ROTATE),
        ("MOTION_CH_OPACITY", motion_wire::CH_OPACITY),
        ("MOTION_CH_CORNER_RADIUS", motion_wire::CH_CORNER_RADIUS),
        ("MOTION_CH_COLOR", motion_wire::CH_COLOR),
    ] {
        expect(name, bit as i32);
    }

    // The decoder must read every channel the encoder can flag, and release finished ghosts.
    for setter in [
        "setTranslationX",
        "setTranslationY",
        "setScaleX",
        "setScaleY",
        "setRotation",
        "setAlpha",
    ] {
        assert!(mounter.contains(setter), "applyMotion never calls {setter}");
    }
    assert!(mounter.contains("releaseGhost("), "finished ghosts are never released");
}

/// The initializer text of `NAME`, which may wrap across lines (unlike [`java_constant`], which
/// only reads single-line `static final` declarations).
fn java_int_constant(source: &str, name: &str) -> String {
    // No trailing space in the needle: a long initializer wraps straight after the `=`.
    let needle = format!(" {name} =");
    let start = source
        .find(&needle)
        .unwrap_or_else(|| panic!("{name} not declared in the runner"))
        + needle.len();
    let rest = &source[start..];
    let end = rest.find(';').unwrap_or_else(|| panic!("{name} has no terminator"));
    rest[..end].replace(['\n', '\r'], " ")
}

/// Evaluates the small integer expressions the runner uses for protocol constants: a decimal
/// literal, a `1 << n` shift, or the byte-wise spelling of a four-character magic.
fn parse_java_int(text: &str) -> Option<i32> {
    let text = text.trim();
    if let Ok(value) = text.parse::<i32>() {
        return Some(value);
    }
    let mut total: i32 = 0;
    for term in text.split('|') {
        let term = term.trim().trim_start_matches('(').trim_end_matches(')').trim();
        let value = if let Some((lhs, rhs)) = term.split_once("<<") {
            let lhs = lhs.trim().trim_start_matches('(').trim_end_matches(')').trim();
            let shift: u32 = rhs.trim().trim_end_matches(')').trim().parse().ok()?;
            char_or_int(lhs)? << shift
        } else {
            char_or_int(term)?
        };
        total |= value;
    }
    Some(total)
}

/// A `'C'` character literal or a decimal integer.
fn char_or_int(text: &str) -> Option<i32> {
    let text = text.trim();
    if let Some(inner) = text.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')) {
        let mut chars = inner.chars();
        let c = chars.next()?;
        return chars.next().is_none().then_some(c as i32);
    }
    text.parse().ok()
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
        assert!(declared.contains(&method), "Java never calls {method}");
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
            &bridge,
            "(JZFFFF)V",
            &mounter,
            "public void cropPicture(long id, boolean cropped, float left, float top, float right, float bottom)",
        ),
        (
            &measure,
            "(Ljava/lang/String;FIFLjava/lang/String;)J",
            &mounter,
            "public long measureText( String text, float scaledFontSizeDp, int weight, float maxWidthDp, String family)",
        ),
        (
            &measure,
            "(Ljava/lang/String;I[B)V",
            &mounter,
            "public void registerFont(String family, int weight, byte[] bytes)",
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
        (
            "wsOpen",
            "(JLjava/lang/String;[Ljava/lang/String;)V",
            "public static void wsOpen(long id, String url, String[] headers)",
        ),
        (
            "wsSend",
            "(JZ[B)V",
            "public static void wsSend(long id, boolean text, byte[] data)",
        ),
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
    assert!(flat(&net).contains("ERR_UNSUPPORTED = 0, ERR_TRANSPORT = 1, ERR_TIMEOUT = 2, ERR_UNREACHABLE = 5"));
    assert!(rust.contains("0 => NetError::Unsupported(message),\n        2 => NetError::Timeout,"));
    assert!(rust.contains("5 => NetError::Unreachable(message),"));
    assert!(
        flat(&net)
            .contains("WS_TEXT = 0, WS_BINARY = 1, WS_CLOSED = 2, WS_FAILED = 3, WS_OPENED = 4")
    );
    assert!(rust.contains(
        "/// Socket `id` event (reader thread): 0 text, 1 binary, 2 closed cleanly, 3 failed"
    ));
    assert!(rust.contains("4 => SocketEvent::Opened,"));
    // A raw SSLSocket does not verify the hostname unless asked to.
    assert!(net.contains("setEndpointIdentificationAlgorithm(\"HTTPS\")"));
}

#[test]
fn the_runner_build_compiles_every_source_there_is() {
    let script = repo_file("scripts/build-android-runner.sh");
    let sources = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/android-runner/src/dev/scion/runner");
    for entry in fs::read_dir(sources).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(script.contains(&format!("/{name}\"")), "scripts/build-android-runner.sh misses {name}");
    }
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
        "nativeSaveState",
        "nativeRestoreState",
        "nativeDecideNavigation",
        "nativeCreatePlatformView",
        "shouldInterceptRequest",
        "applyFrame",
        "Ldev/scion/runner/ScionWireDecoder;",
        "Ldev/scion/runner/ScionFrameProbe;",
        "Ldev/scion/runner/ScionNet;",
        "Ldev/scion/runner/ScionControls;",
        "Ldev/scion/runner/ScionJobService;",
        "Ldev/scion/runner/ScionNotifications;",
        "Ldev/scion/runner/ScionNotificationReceiver;",
        "Ldev/scion/runner/ScionTouchRoom;",
        "nativeDispatchValue",
        "nativeOnWsEvent",
        "Sec-WebSocket-Accept",
        "a WebSocket header contains a line break",
    ] {
        assert!(contains(name), "{name} missing; run scripts/build-android-runner.sh");
    }
}

/// A failed compile leaves the previous classes.dex in place, and it was once signed and tested.
#[test]
#[cfg(unix)]
fn packaging_refuses_a_runner_that_is_not_current() {
    let packager = repo_file("scripts/package-android-apk.sh");
    let check = packager.find("\nrequire_current_runner\n").expect("the packager checks the runner");
    assert!(check < packager.find("cargo build").expect("cargo build"));

    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = std::env::temp_dir().join(format!("scion-runner-digest-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let runner = root.join("templates/android-runner");
    let source = runner.join("src/dev/scion/runner/A.java");
    fs::create_dir_all(source.parent().expect("parent")).expect("directories");
    fs::write(&source, "class A {}").expect("source");
    fs::write(runner.join("AndroidManifest.xml"), "<manifest/>").expect("manifest");
    fs::write(runner.join("classes.dex"), "dex").expect("dex");
    let bash = |script: &str| {
        let output = std::process::Command::new("bash")
            .args(["-euo", "pipefail", "-c", &format!("source \"$1\"; {script}"), "bash"])
            .arg(repo.join("scripts/android-runner-digest.sh"))
            .env("ROOT_DIR", &root)
            .env("RUNNER_DIR", &runner)
            .output()
            .expect("bash");
        (output.status.success(), String::from_utf8_lossy(&output.stderr).into_owned())
    };
    let pin = r#"printf 'android_dex_sha256 = "%s"\nandroid_sources_sha256 = "%s"\n' \
        "$(sha256 "$RUNNER_DIR/classes.dex")" "$(runner_sources_sha256)" > "$ROOT_DIR/scion.lock""#;
    assert_eq!(bash(pin), (true, String::new()));
    assert_eq!(bash("require_current_runner"), (true, String::new()));

    fs::write(&source, "class A { int edited; }").expect("source");
    let (ok, error) = bash("require_current_runner");
    assert!(!ok && error.contains("older than its sources"), "{error}");

    fs::write(&source, "class A {}").expect("source");
    fs::write(runner.join("classes.dex"), "another dex").expect("dex");
    let (ok, error) = bash("require_current_runner");
    assert!(!ok && error.contains("not the one scion.lock pins"), "{error}");
    fs::remove_dir_all(&root).expect("clean up");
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
    assert!(velocity.contains("getHistoricalX(index, i)") && velocity.contains("getHistoricalEventTimeNanos(i)"));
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

/// Android's drag recognizer is a reporter, not a second physics engine: it forwards phases and
/// velocity in logical points and lets `MotionEngine::apply_pan_sample` decide everything else.
#[test]
fn the_android_pan_recognizer_only_reports_samples() {
    let mounter = java("ScionViewMounter");
    let tracker = mounter
        .split_once("private final class MotionPanTracker")
        .expect("the recognizer exists")
        .1
        .split_once("\n    }\n")
        .expect("the class closes")
        .0;

    // The phase codes Rust decodes in `nativeDispatchPanMotion`: 0 began, 1 changed, 2 ended, 3 cancelled.
    assert!(tracker.contains("report(0, 0f, 0f, 0f, 0f)"), "no Began report");
    assert!(tracker.contains("report(1, dx, dy, 0f, 0f)"), "no Changed report");
    assert!(
        tracker.contains("cancelled ? 3 : 2"),
        "Ended (2) and Cancelled (3) phases must both be reported"
    );
    // Samples cross in logical points, matching `PanSample`'s documented units.
    assert!(tracker.contains("/ density"), "samples are not converted to points");
    // Shared velocity tracker, and no local physics or view mutation whatsoever.
    assert!(tracker.contains("ScionVelocity"), "the recognizer must use the shared tracker");
    for banned in [
        "ValueAnimator",
        "ObjectAnimator",
        "setTranslationX",
        "setTranslationY",
        "animate()",
        "HeroFlight",
        "Interpolator",
    ] {
        assert!(!tracker.contains(banned), "the recognizer must not do physics itself: {banned}");
    }

    // Rust decides which views are draggable or scroll-linked; Java only attaches what it is told.
    assert!(mounter.contains("void bindPanMotion(final long id, final int axis, final boolean lifted)"));
    assert!(mounter.contains("void bindScrollMotion(final long id)"));
    let flat = |source: &str| source.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat(&mounter).contains(
        "void bindZoomMotion( final long id, final boolean turns, final boolean doubleTap, String closer, String further)"
    ));
    // A button in a row takes the touch before the row hears of it, so the row listens on the way there.
    let row = section(&mounter, "private final class ScionFrameLayout", "private void destroyView(");
    assert!(row.contains("lift != null && lift.intercept(this, e)"));
    // The other recognizer keeps to the same.
    let zoom = java("ScionZoom");
    assert!(zoom.contains("/ density") && zoom.contains("ScionVelocity"));
    for banned in ["Animator", "setTranslation", "setScale", "setRotation", "animate()", "Interpolator"] {
        assert!(!zoom.contains(banned), "it only says what the fingers did: {banned}");
    }
    // One tap is told once: at once where nothing else can come, or when no second one has followed.
    assert_eq!(zoom.matches("click();").count(), 2, "{zoom}");
    assert!(zoom.contains("return !doubleTap && click();") && zoom.contains("at.hasOnClickListeners()"));
    assert!(section(&mounter, "class AppliedAccessibility", "void release()").contains("zoom.act(action)"));
    // A destroyed view cannot keep reporting.
    assert!(mounter.contains("view.setOnTouchListener(null)"), "destroyView must drop the recognizer");

    // The host wakes the Choreographer for a sample, since a drag changes no Rust state.
    let activity = java("ScionHost");
    for fragment in [
        "nativeDispatchPanMotion(id, phase, tx, ty, vx, vy);",
        "nativeDispatchZoomMotion(id, phase, x, y, dx, dy, scaleBy, turnBy, vx, vy);",
        "nativeDispatchScrollMotion(id, x, y);",
    ] {
        assert!(activity.contains(fragment), "ScionHost never forwards: {fragment}");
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

/// The part of `source` from `start` to the first `end` after it.
fn section<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let rest = source
        .split_once(start)
        .unwrap_or_else(|| panic!("no `{start}`"))
        .1;
    rest.split_once(end)
        .unwrap_or_else(|| panic!("no `{end}` after `{start}`"))
        .0
}

#[test]
fn sdk_host_methods_match_the_rust_calls() {
    let sdk = repo_file("crates/scion-android/src/sdk/mod.rs");
    let bridges = repo_file("crates/scion-android/src/platform_bridges.rs");
    let host = java("ScionHost");
    let flat = |source: &str| source.split_whitespace().collect::<Vec<_>>().join(" ");
    for (rust, call, declaration) in [
        (
            &sdk,
            "jni_str!(\"scionPermissionStatus\"), jni_sig!(\"(I)I\")",
            "int scionPermissionStatus(int kind)",
        ),
        (
            &sdk,
            "jni_str!(\"scionRequestPermission\"), jni_sig!(\"(I)V\")",
            "void scionRequestPermission(int kind)",
        ),
        (
            &bridges,
            "jni_str!(\"scionOpenUrl\"), jni::jni_sig!(\"(Ljava/lang/String;)Z\")",
            "boolean scionOpenUrl(String url)",
        ),
    ] {
        assert!(flat(rust).contains(call), "{call}");
        assert!(host.contains(declaration), "{declaration}");
    }
    assert!(section(&host, "boolean scionOpenUrl(", "\n    }\n").contains("startActivity("));
    // Rust and Java agree on the permission codes.
    for (rust, java) in [
        (
            "Permission::Camera => 1,",
            "case 1: return new String[] {\"android.permission.CAMERA\"}",
        ),
        (
            "Permission::Microphone => 2,",
            "case 2: return new String[] {\"android.permission.RECORD_AUDIO\"}",
        ),
        (
            "Permission::Photos => 3,",
            "case 3: if (Build.VERSION.SDK_INT >= 33) { return new String[] { \"android.permission.READ_MEDIA_IMAGES\"",
        ),
        (
            "Permission::LocationWhenInUse | Permission::LocationAlways => 4,",
            "case 4: return new String[] {",
        ),
    ] {
        assert!(sdk.contains(rust), "{rust}");
        assert!(flat(&host).contains(java), "{java}");
    }
    // Before Android 10 a save needs the write permission too, asked for in the same dialog.
    let photos = flat(section(&host, "            case 3:\n", "            case 4:"));
    let (_, old) = photos.split_once("SDK_INT >= 29 ?").expect("a branch for Android 10");
    let (ten, before) = old.split_once(" : ").expect("both branches");
    assert!(!ten.contains("WRITE_EXTERNAL_STORAGE"), "{ten}");
    assert!(before.contains("WRITE_EXTERNAL_STORAGE"), "{before}");
}

/// A recreated activity brings a new host, and Java may answer a call before it returns.
#[test]
fn sdk_calls_use_the_current_host_and_hold_no_lock() {
    let sdk = repo_file("crates/scion-android/src/sdk/mod.rs");
    assert!(
        sdk.contains("static SDK_HOST: Mutex<Option<Arc<SdkHost>>>"),
        "the host must be replaceable"
    );
    let watch = section(&sdk, "fn watch_position(", "\n    }\n");
    let guard_ends = watch
        .find("(token, first)\n        };")
        .expect("the lock has its own scope");
    let start = watch
        .find("start_location_updates(options)")
        .expect("updates start");
    assert!(
        guard_ends < start,
        "updates start with the location state locked"
    );
}

#[test]
fn a_rebuilt_tree_publishes_its_web_policies() {
    let bridge = repo_file("crates/scion-android/src/jni_bridge.rs");
    let packers = bridge.matches("= AndroidFramePacker::new();").count();
    let published = bridge.matches("    publish_web_policies(&").count();
    assert_eq!(
        packers, published,
        "every new packer has its own policy map"
    );
}

#[test]
fn picked_documents_are_stored_under_a_safe_unique_name() {
    let host = java("ScionHost");
    let append = section(&host, "private void appendDocument(", "\n    }\n");
    assert!(append.contains("new File(dir, safeFileName(name))"));
    assert!(append.contains("UUID.randomUUID()"));
    assert!(!append.contains("new File(getCacheDir(), name)"));
}

#[test]
fn the_host_reports_reduced_motion_and_the_launch_link_after_init() {
    let host = java("ScionHost");
    let init = section(&host, "            nativeInit(\n", "} else {");
    assert!(init.contains("refreshReduceMotion();"));
    // Rust keeps what comes before `nativeInit`, so nothing on this side may hold it back.
    assert!(
        !section(&host, "void deliverLaunch(", "\n    }\n").contains("initialized")
    );
    let activity = java("ScionActivity");
    let create = section(&activity, "protected void onCreate(", "\n    }\n");
    assert!(create.contains("host.deliverLaunch("));
    let again = section(&activity, "protected void onNewIntent(", "\n    }\n");
    assert!(again.contains("host.deliverNewIntent(intent);"));
    assert!(
        repo_file("templates/android-runner/AndroidManifest.xml")
            .contains("android:launchMode=\"singleTask\"")
    );
}

#[test]
fn a_draggable_view_still_gets_its_taps() {
    let mounter = java("ScionViewMounter");
    let tracker = section(
        &mounter,
        "private final class MotionPanTracker",
        "\n    }\n",
    );
    // Down, movement below the slop, movement before a view was lifted, and the end of a touch that never became a drag.
    assert_eq!(tracker.matches("v.onTouchEvent(e);").count(), 4);
    let cancel = tracker
        .find("v.onTouchEvent(cancel);")
        .expect("a drag cancels the press");
    assert!(cancel < tracker.find("report(0,").expect("Began"));
}

#[test]
fn a_fragment_gets_the_results_its_host_asked_for() {
    let fragment = java("ScionFragment");
    for call in [
        "host.setOwner(this);",
        "host.deliverPermissionResult(requestCode, permissions, grantResults);",
        "host.handleActivityResultData(requestCode, resultCode, data);",
    ] {
        assert!(fragment.contains(call), "ScionFragment misses `{call}`");
    }
    // Only the two helpers may bypass the fragment.
    let host = java("ScionHost");
    assert_eq!(host.matches("activity.startActivityForResult(").count(), 1);
    assert_eq!(host.matches("activity.requestPermissions(").count(), 1);
    assert!(!host.contains("((Activity) getBaseContext()).startActivityForResult("));
}

/// What `ScionNotifications` does is run in `notifications_jvm_tests.rs`. This is that Rust can find it.
#[test]
fn the_notification_classes_match_their_rust_half() {
    let (receiver, rust) = (java("ScionNotificationReceiver"), repo_file("crates/scion-android/src/push.rs"));
    let exported: Vec<&str> = rust
        .split("fn Java_dev_scion_runner_ScionNotificationReceiver_")
        .skip(1)
        .filter_map(|rest| rest.split('<').next())
        .collect();
    let declared: Vec<&str> =
        receiver.split("static native void ").skip(1).filter_map(|rest| rest.split('(').next()).collect();
    assert_eq!(declared, exported);
    for class in ["ScionNotifications", "ScionNotificationReceiver"] {
        assert!(rust.contains(&format!("find_class(jni_str!(\"dev/scion/runner/{class}\"))")), "{class}");
    }
    // A thread that Rust started finds no class of the app: both are looked up once, while the library loads.
    assert_eq!(rust.matches("env.find_class(").count(), 2);
}

#[test]
fn a_destroyed_host_ends_its_runtime_before_its_views() {
    let destroy = java("ScionHost");
    let destroy = section(&destroy, "public void destroy() {", "\n    }\n");
    let at = |text: &str| destroy.find(text).unwrap_or_else(|| panic!("destroy misses `{text}`"));
    assert!(at("initialized = false;") < at("nativeOnDestroy();"));
    assert!(at("nativeOnDestroy();") < at("mounter.release();"));
}

/// A recorder belongs to one host. Left running, nothing in the app could reach it any more: the next host says that nothing
/// is recorded. This reads the source; that the microphone is off is to be seen on a device.
#[test]
fn a_recording_ends_with_its_activity() {
    let host = java("ScionHost");
    let destroy = section(&host, "public void destroy() {", "\n    }\n");
    let stops = destroy.find("scionAudioStopRecording();").expect("the recording is stopped");
    assert!(destroy.find("nativeOnDestroy();").expect("Rust ends") < stops, "the app may still stop it itself");
    let stop = section(&host, "String scionAudioStopRecording() {", "\n    }\n");
    assert!(stop.contains("audioRecorder.release();") && stop.contains("audioRecorder = null;"));
}

#[test]
fn rust_reads_the_launch_codes_java_writes() {
    use scion_android::pack::launch_reason_from_wire;
    use scion_core::LaunchReason;

    let launch = java("ScionLaunch");
    let code = |name: &str| parse_java_int(&java_int_constant(&launch, name)).expect("a number");
    let read = |name: &str, link: &str| launch_reason_from_wire(code(name), "7".into(), String::new(), link.into(), "{}".into());
    assert_eq!(read("USER", ""), LaunchReason::User);
    assert_eq!(read("RESTORED", ""), LaunchReason::Restored);
    assert_eq!(read("LINK", "scion://a"), LaunchReason::Link { url: "scion://a".into() });
    let tap = |link: Option<&str>| LaunchReason::Notification {
        id: "7".into(),
        action: None,
        link: link.map(Into::into),
        payload_json: "{}".into(),
    };
    assert_eq!(read("NOTIFICATION", "scion://a"), tap(Some("scion://a")));
    assert_eq!(read("NOTIFICATION", ""), tap(None));
    let button = launch_reason_from_wire(code("NOTIFICATION"), "7".into(), "track".into(), String::new(), "{}".into());
    assert!(matches!(button, LaunchReason::Notification { action: Some(button), .. } if button == "track"));
    // One key for local and remote notifications, on both platforms.
    let shared = repo_file("crates/scion-platform/src/sdk/push.rs");
    assert!(shared.contains("pub const LINK_KEY: &str = \"link\";"));
    assert!(launch.contains("EXTRA_LINK = \"link\";"));
}

/// Whoever waits for the user's answer is told by the number of the request: Android answers with two empty lists when
/// another question was open.
#[test]
fn a_question_that_was_never_shown_is_answered_too() {
    let (host, bridge) = (java("ScionHost"), repo_file("crates/scion-android/src/jni_bridge.rs"));
    assert_eq!(java_int_constant(&host, "ASK_NOTIFICATIONS").trim(), "9701");
    assert!(repo_file("crates/scion-android/src/push.rs").contains("const ASK_NOTIFICATIONS: i32 = 9701;"));
    assert!(host.contains("nativeOnRequestPermissionsResult(requestCode, permissions, grantResults);"));
    let answer = section(&bridge, "guard_mut(\"nativeOnRequestPermissionsResult\"", "Ok(())\n        })");
    let (each, after) = answer.split_once("for (i, &grant)").and_then(|(_, rest)| rest.split_once("\n            }\n")).unwrap();
    assert!(!each.contains("permission_answered") && after.contains("if request == crate::push::ASK_NOTIFICATIONS"));
}

/// Loading the library runs the app's `on_launch`, which may read its files. By the icon the folder was not said yet, so what
/// it read was nothing, and what it wrote was lost.
#[test]
fn there_is_one_door_into_rust_and_no_bare_thread() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/android-runner/src/dev/scion/runner");
    for file in fs::read_dir(folder).unwrap().flatten() {
        let (name, source) = (file.file_name().into_string().unwrap(), fs::read_to_string(file.path()).unwrap());
        if name == "ScionStart.java" {
            let said = source.find("Os.setenv(\"SCION_APP_DATA_DIR\"").unwrap();
            assert!(said < source.find("System.loadLibrary(").unwrap());
            assert!(section(&source, "static void safely(", "\n    }\n").contains("catch (RuntimeException | LinkageError | OutOfMemoryError e)"));
            continue;
        }
        assert!(!source.contains("System.loadLibrary(") && !source.contains("SCION_APP_DATA_DIR"), "{name}");
        // A pool says for each thread what becomes of what nobody catches.
        assert_eq!(source.matches("new Thread(").count(), source.matches(".setUncaughtExceptionHandler(").count(), "{name}");
    }
}

/// `push::install` gives again at once what an earlier process has not finished, to a handler that may use every other
/// module.
#[test]
fn push_is_the_last_to_be_installed() {
    let ready = repo_file("crates/scion-android/src/process.rs");
    let ready = section(&ready, "pub(crate) fn ready(", "\n}\n");
    let at = |what: &str| ready.find(what).unwrap_or_else(|| panic!("{what}"));
    let last = at("crate::push::install()");
    for before in ["KeystoreStorage::install", "net::install", "dirs::attach", "Person::of_this_app().install()", "forget_pictures(env, app)", "shared::install", "transfers::install"] {
        assert!(at(before) < last, "{before}");
    }
    let init = repo_file("crates/scion-android/src/jni_bridge.rs");
    let init = section(&init, "guard_mut(\"nativeInit\"", "runtime.restore_state");
    assert!(init.find("crate::sdk::install_all()").unwrap() < init.find("crate::process::ready(").unwrap());
    assert!(!repo_file("crates/scion-android/src/sdk/mod.rs").contains("push::install"));
    let ios = repo_file("crates/scion-ios/src/launch.rs");
    let ios = section(&ios, "fn install(is_launching: bool) {", "\n}\n");
    let last = ios.find("push::install()").unwrap();
    for before in ["net::install", "KeychainStorage::install", "restoration::install", "plugins::install", "install_app_group", "transfers::install", "background::install"] {
        assert!(ios.find(before).unwrap() < last, "{before}");
    }
}

/// What an earlier sign-out owes is cleared in the first frame, before anybody can have typed, on both phones: and who was signed in
/// is asked before the builder runs.
#[test]
fn what_a_sign_out_owes_is_cleared_before_the_events_of_the_first_frame() {
    for (file, boots, frame, builds) in [
        ("crates/scion-android/src/jni_bridge.rs", "guard_mut(\"nativeInit\"", "fn flush_state_inner", "builder(&mut runtime)"),
        ("crates/scion-ios/src/app.rs", "\nfn boot_state(", "fn flush_all_inner", "builder(&mut runtime);"),
    ] {
        let source = repo_file(file);
        let frame = source.split_once(frame).unwrap().1;
        let at = |what: &str| frame.find(what).unwrap_or_else(|| panic!("{file}: {what}"));
        assert!(at("storage::owed::finish();") < at("events.flush_into(&mut"), "{file}");
        assert!(at("events.flush_into(&mut") < at("take_rebuild_request()"), "{file}");
        let boots = source.split_once(boots).unwrap().1;
        assert!(boots.find("owed::app_is_about_to_be_built();").unwrap() < boots.find(builds).unwrap(), "{file}");
    }
}

/// Two taps at one moment are one. The runner has written both down by then, and the file of the second would be given to the
/// app at the next start, as an answer of its own.
#[test]
fn a_second_tap_leaves_no_answer_behind() {
    let bridge = repo_file("crates/scion-android/src/jni_bridge.rs");
    let arrives = bridge.split_once("let is_new = arrivals.arrive(reason, claim);").unwrap().1;
    let second = section(arrives, "} else if !is_new {", "}");
    assert!(second.contains("scion_platform::sdk::push::settle(&key);"), "{second}");
}

/// Android forgets the alarms of an app that the user stopped by force, and says nothing about it.
#[test]
fn every_start_of_the_app_sets_its_alarms() {
    let host = java("ScionHost");
    let start = section(&host, "public ScionHost(Activity activity,", "\n    }\n");
    assert!(start.contains("ScionNotifications.rearm(app)"));
}

/// The activity is exported, and reading an extra unpacks all of them: one of a class that is not here throws.
#[test]
fn no_extra_of_another_app_ends_the_activity() {
    let activity = java("ScionActivity");
    let read = section(&activity, "if (intent != null) {", "loadAppNativeLibrary();");
    assert!(read.contains("intent.getBooleanExtra(") && read.contains("catch (ErrnoException | RuntimeException ignored)"));
}

/// `onStatusChanged` has no default body before API 30, where a missing override crashes.
#[test]
fn location_listeners_override_on_status_changed() {
    let host = java("ScionHost");
    assert_eq!(
        host.matches("new LocationListener() {").count(),
        host.matches("public void onStatusChanged(String p, int status, android.os.Bundle extras)")
            .count()
    );
}

#[test]
fn a_camera_that_opens_after_its_preview_left_is_closed() {
    let camera = java("ScionCamera");
    let opened = section(&camera, "public void onOpened(", "\n        }\n");
    assert!(opened.contains("openedFor == generation") && opened.contains("d.close();"));
    assert!(section(&camera, "private int closeDevice()", "\n    }\n").contains("generation++;"));
    // One place reports captures, so each is reported once.
    assert_eq!(camera.matches("host.nativeOnCameraCapture(").count(), 1);
}

/// Every viewport update applies the system bars again, so the app's choice must feed that path.
#[test]
fn a_viewport_update_keeps_the_apps_status_bar_style() {
    let host = java("ScionHost");
    let bars = section(
        &host,
        "private void applyEdgeToEdgeSystemBars(",
        "\n    }\n",
    );
    assert!(bars.contains("darkStatusIcons(statusBarContent, darkMode)"));
    assert!(bars.contains("(darkIcons ? WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS : 0)"));
    assert!(bars.contains("if (statusBarHidden) {"));
    let set = section(&host, "void scionSetStatusBar(", "\n    }\n");
    let stored = set
        .find("statusBarContent = content;")
        .expect("the choice is stored");
    assert!(stored < set.find("applyEdgeToEdgeSystemBars(").expect("and applied"));
}

#[test]
fn push_register_reports_that_nothing_will_arrive() {
    let sdk = repo_file("crates/scion-android/src/push.rs");
    let register = section(
        &sdk,
        "fn register(&self) -> Result<(), PlatformError> {",
        "\n    }\n",
    );
    assert!(register.contains("Err(PlatformError::Unavailable("));
    assert!(!register.contains("Ok(())"));
}

/// The op carries no content and no handler, so only Rust can draw or dismiss a sheet.
#[test]
fn the_runner_shows_no_sheet_of_its_own() {
    let mounter = java("ScionViewMounter");
    let present = section(
        &mounter,
        "case OP_PRESENT_SHEET: {",
        "\n                }\n",
    );
    // Its operands are still consumed: sheet id, animated, detent count, detents.
    assert_eq!(
        present.matches("opcodes[oi++]").count() + present.matches(" oi++;").count(),
        3
    );
    assert!(present.contains("fi += opcodes[oi++];"));
    assert!(!mounter.contains("activeSheetOverlay"));
}

#[test]
fn a_tap_plays_the_haptic_of_the_tapped_node() {
    let mut rt = Runtime::new();
    let (mut loud, mut quiet) = (NodeId::default(), NodeId::default());
    rt.build(|cx| {
        cx.screen(|cx| {
            loud = cx
                .button("Loud")
                .haptic(HapticStyle::Heavy)
                .on_tap(|| {})
                .id();
            quiet = cx.button("Quiet").on_tap(|| {}).id();
        });
    });
    let tap = |id| {
        rt.nodes()
            .find(|(n, _)| *n == id)
            .expect("built")
            .1
            .event_handlers[&EventKind::Tap]
    };
    assert_eq!(event_haptic(&rt, tap(loud), &EventPayload::Click), Some(HapticStyle::Heavy));
    assert_eq!(event_haptic(&rt, tap(loud), &EventPayload::Empty), None);
    assert_eq!(event_haptic(&rt, tap(quiet), &EventPayload::Click), None);
    assert_eq!(event_haptic(&rt, u64::MAX, &EventPayload::Click), None);
    let bridge = repo_file("crates/scion-android/src/jni_bridge.rs");
    // A click goes through the ingress like every event, and the state plays the haptic as it takes it.
    assert!(section(&bridge, "nativeDispatchClick<", "\n}\n").contains("dispatch_event(env, handler_id as u64, EventPayload::Click)"));
    assert!(section(&bridge, "fn take_event(", "\n    }\n").contains("perform_haptic(style)"));
}

/// A slider that moves from step to step ticks at each; one without steps would never stop.
#[test]
fn a_control_plays_its_haptic_when_its_value_moves_a_step() {
    let mut rt = Runtime::new();
    let (level, on) = (rt.create_signal(0.0), rt.create_signal(false));
    let mut built = Vec::new();
    rt.build(|cx| {
        cx.screen(|cx| {
            built.push(cx.slider(level, 0.0..=10.0).haptic(HapticStyle::Selection).id());
            built.push(cx.slider(level, 0.0..=10.0).step(1.0).haptic(HapticStyle::Selection).id());
            built.push(cx.switch(on).haptic(HapticStyle::Light).id());
        });
    });
    let played: Vec<_> = built
        .iter()
        .map(|id| {
            let handler = rt.get_node(*id).expect("built").event_handlers[&EventKind::ValueChanged];
            event_haptic(&rt, handler, &EventPayload::Value(1.0))
        })
        .collect();
    assert_eq!(played, [None, Some(HapticStyle::Selection), Some(HapticStyle::Light)]);
}

/// The controls, what they report and what is said about them are numbers on both sides.
#[test]
fn the_runner_knows_every_control_role_and_event_code() {
    use scion_android::{event_kind_to_code, pack::a11y_role_to_code, widget_kind_to_code};
    use scion_core::{A11yRole, WidgetKind};
    let mounter = java("ScionViewMounter");
    for (name, code) in [
        ("KIND_SLIDER", widget_kind_to_code(WidgetKind::Slider)),
        ("KIND_SWITCH", widget_kind_to_code(WidgetKind::Switch)),
        ("KIND_SPINNER", widget_kind_to_code(WidgetKind::Spinner)),
        ("ROLE_SWITCH", a11y_role_to_code(A11yRole::Switch)),
        ("ROLE_CHECKBOX", a11y_role_to_code(A11yRole::Checkbox)),
        ("ROLE_RADIO", a11y_role_to_code(A11yRole::Radio)),
        ("ROLE_SLIDER", a11y_role_to_code(A11yRole::Slider)),
        ("EVENT_VALUE_CHANGED", event_kind_to_code(EventKind::ValueChanged)),
        ("OP_SET_A11Y_TREE", scion_android::pack::OP_SET_A11Y_TREE),
        ("A11Y_TREE_AUTO", i32::from(scion_core::A11yTree::Auto.code())),
        ("A11Y_TREE_GROUP", i32::from(scion_core::A11yTree::Group.code())),
        ("A11Y_TREE_MODAL", i32::from(scion_core::A11yTree::Modal.code())),
        ("A11Y_TREE_HIDDEN", i32::from(scion_core::A11yTree::Hidden.code())),
    ] {
        assert_eq!(java_int_constant(&mounter, name).trim(), code.to_string(), "{name}");
        assert!(mounter.matches(name).count() > 1, "{name} is declared and not used");
    }
    // Both read in the order they are packed.
    let control = section(&mounter, "case OP_SET_CONTROL: {", "break;");
    let order = ["boolean enabled", "int active", "int track", "int thumb", "float value", "float min", "float max", "float step"];
    let places: Vec<_> = order.iter().map(|part| control.find(part).expect(part)).collect();
    assert!(places.is_sorted(), "{places:?}");
    // The runner reads `A11yState::flags` two bits at a time.
    let state = scion_core::A11yState { checked: Some(true), selected: Some(false), expanded: Some(true), value: None };
    assert_eq!((state.flags() & 3, state.flags() >> 2 & 3, state.flags() >> 4 & 3), (2, 1, 2));
    let delegate = section(&mounter, "class AppliedAccessibility", "\n    }\n");
    for (shift, setter) in [(0, "info.setChecked(said(0) == 2)"), (2, "info.setSelected(said(2) == 2)"), (4, "ACTION_COLLAPSE")] {
        assert!(delegate.contains(&format!("said({shift}) != 0")) && delegate.contains(setter), "{setter}");
    }
}

/// A layout asks Rust how large a control is, so the runner must draw it that large.
#[test]
fn the_runner_draws_controls_at_the_size_the_layout_gives_them() {
    use scion_layout::{MockTextMeasurer, TextMeasurer};
    let controls = java("ScionControls");
    let (width, height) = MockTextMeasurer::new().control_size(scion_core::WidgetKind::Switch);
    assert!(controls.contains(&format!("setSwitchMinWidth(Math.round({width:.0}f * density));")));
    assert!(controls.contains(&format!("return Math.round({height:.0}f * density);")));
}

/// Taffy alone frames a view. A switch is lower than a finger, and its room is a matter of touches.
#[test]
fn a_view_gets_the_frame_rust_sent_and_a_small_one_gets_touch_room() {
    let mounter = java("ScionViewMounter");
    let frame = section(&mounter, "private void setFrame(", "int prevX = 0;");
    let computed: Vec<&str> = frame.lines().map(str::trim).filter(|line| line.contains("Px") && line.contains('=')).collect();
    assert_eq!(
        computed,
        [
            "int wPx = Math.max(0, dpToPx(wDp));",
            "int hPx = Math.max(0, dpToPx(hDp));",
            "int xPx = dpToPx(xDp);",
            "int yPx = dpToPx(yDp);",
        ],
        "a frame is Rust's, in pixels, and nothing else"
    );
    // A control gets its room when its view is attached, or when it is put in one that is.
    assert!(section(&mounter, "private void attachChild(", "\n    }\n").contains("makeRoom(child);"));
    assert!(section(&mounter, "natives.apply(request);", "break;").contains("makeRoom(asked);"));
}

/// The bits of one answer: a wrong one would be a wrong status, which no caller can tell.
#[test]
fn the_network_state_means_the_same_on_both_sides() {
    let host = java("ScionHost");
    let sdk = repo_file("crates/scion-android/src/sdk/mod.rs");
    let read = section(&sdk, "fn try_network_status(", "\n}\n");
    for (name, value, rust) in [
        ("NETWORK_CONNECTED", "1", "is_connected: bits & 1 != 0"),
        ("NETWORK_EXPENSIVE", "2", "is_expensive: bits & 2 != 0"),
        ("NETWORK_CONSTRAINED", "4", "is_constrained: bits & 4 != 0"),
        ("NETWORK_KIND_SHIFT", "3", "match bits >> 3"),
        ("NETWORK_UNKNOWN", "-1", "if bits < 0"),
    ] {
        assert_eq!(java_int_constant(&host, name).trim(), value, "{name}");
        assert!(read.contains(rust), "{rust}");
    }
    assert!(host.contains("TRANSPORT_WIFI) ? 1") && read.contains("1 => ConnectionKind::Wifi"));
    assert!(host.contains("TRANSPORT_CELLULAR) ? 2") && read.contains("2 => ConnectionKind::Cellular"));
    assert!(host.contains("TRANSPORT_ETHERNET) ? 3") && read.contains("3 => ConnectionKind::Ethernet"));
}

/// A call that Android refuses throws, or is dropped without a word. Each of these says so instead.
#[test]
fn a_refused_sdk_call_has_a_reason() {
    let host = java("ScionHost");
    let body = |start: &str| section(&host, start, "\n    }\n").to_owned();
    let vibrate = body("String scionVibrate(");
    assert!(vibrate.find("scionHapticsProblem()").unwrap() < vibrate.find("vibrator.vibrate(").unwrap());
    assert!(vibrate.contains("catch (RuntimeException e)"));
    assert!(body("String scionHapticsProblem(").contains("checkSelfPermission(\"android.permission.VIBRATE\")"));
    assert!(body("int scionNetworkState(").contains("return NETWORK_UNKNOWN;"));
    assert!(body("synchronized void scionNetworkStartMonitoring(").contains("!mayReadNetwork()"));
    let schedule = java("ScionNotifications");
    let schedule = section(&schedule, "static synchronized String schedule(Context context", "\n    }\n");
    assert!(schedule.find("allowed != GRANTED").unwrap() < schedule.find("post(context, asked);").unwrap());
}

/// The system starts the service by the name in the manifest, and Java finds the natives by theirs.
#[test]
fn the_job_service_matches_its_rust_half() {
    let service = java("ScionJobService");
    let rust = repo_file("crates/scion-android/src/background.rs");
    let exported: Vec<&str> = rust
        .split("fn Java_dev_scion_runner_ScionJobService_")
        .skip(1)
        .filter_map(|rest| rest.split('<').next())
        .collect();
    let declared: Vec<&str> =
        service.split("static native void ").skip(1).filter_map(|rest| rest.split('(').next()).collect();
    assert_eq!(declared, exported);
    assert!(rust.contains("find_class(jni_str!(\"dev/scion/runner/ScionJobService\"))"));
    // Without an application there is nothing to schedule for. Every way in goes through one door, also an activity's.
    assert!(section(&java("ScionStart"), "static void load(", "\n    }\n").contains("ScionJobService.attach(app);"));
    assert!(section(&java("ScionHost"), "public ScionHost(Activity activity", "\n    }\n").contains("ScionStart.load(activity, null);"));
    // An app without background tasks has no service: only its own manifest may declare one.
    for manifest in ["AndroidManifest.xml", "library-manifest.xml"] {
        assert!(!repo_file(&format!("templates/android-runner/{manifest}")).contains("<service"), "{manifest}");
    }
}

/// `FindClass` finds no class of the app on a thread that Rust started, which is where effects run. A call that
/// looks its class up for itself works on the screen and fails there.
#[test]
fn secure_storage_looks_its_class_up_once_when_it_is_installed() {
    let rust = repo_file("crates/scion-android/src/secure_storage.rs");
    assert_eq!(rust.matches("env.find_class(").count(), 1);
    assert!(section(&rust, "fn install(", "\n    }\n").contains("env.find_class("));
    assert_eq!(rust.matches("&self.0.class,").count(), rust.matches("call_static_method(").count());
}

/// The eye beside a password field takes the mask away. As plain text, the keyboard would put the
/// password among its suggestions and learn it.
#[test]
fn a_password_that_is_shown_is_still_a_password_to_the_keyboard() {
    let mounter = java("ScionViewMounter");
    assert!(section(&mounter, "private void setTextStyle(", "\n    }\n").contains("setMask(id, (EditText) tv, traits.secure, traits.multiline);"));
    let mask = section(&mounter, "private void setMask(", "\n    }\n");
    let shown = section(mask, "} else if (now.secret) {", "}");
    assert!(shown.contains("InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD"), "{shown}");
    assert!(section(mask, "if (secure) {", "} else if").contains("now.secret = true;"), "and it is remembered");
    assert!(mask.contains("field.setAutofillHints(View.AUTOFILL_HINT_PASSWORD)"));
    // What the keyboard is told of it is `entry_tests.rs`'s.
}

/// No host has the rows of a `lazy_list`, so an empty one says why it is empty.
#[test]
fn a_lazy_list_says_that_it_shows_nothing() {
    use scion_core::component::{Hosts, Property};
    let row = scion_core::WidgetKind::LazyList.component();
    assert_eq!((row.works_on, row.takes(Property::Rows)), (Hosts::NONE, Hosts::NONE));
    let mounter = java("ScionViewMounter");
    assert!(section(&mounter, "case OP_BIND_LIST_TEMPLATE: {", "break;").contains("Log.w("));
}

#[test]
fn unsupported_requests_are_logged_not_swallowed() {
    let mounter = java("ScionViewMounter");
    assert!(section(&mounter, "case OP_SET_REFRESHING: {", "break;").contains("Log.d("));
    assert!(
        section(&mounter, "private void bindEvent(", "\n    }\n")
            .contains("is not delivered on Android")
    );
    assert!(section(&java("ScionHost"), "void scionSetBadge(", "\n    }\n").contains("Log.d("));
    // Every known symbol is drawn; a name with no drawing says so.
    let image = section(&mounter, "private void setImage(", "\n    }\n");
    assert!(image.contains("if (!symbol.show(payload.substring(3))) {\n                Log.w("));
}

/// `SetFocus` moves focus while Rust applies a frame; entering Rust again there would panic.
#[test]
fn focus_changes_reach_rust_outside_the_frame() {
    let mounter = java("ScionViewMounter");
    let bind = section(
        &mounter,
        "eventKind == EVENT_FOCUS_CHANGED) {",
        "} else if (",
    );
    let post = bind.find("rootContainer.post(").expect("posted");
    assert!(
        post < bind
            .find("activity.dispatchFocus(handlerId, focused)")
            .expect("delivered")
    );
    assert_eq!(
        java_int_constant(&mounter, "EVENT_FOCUS_CHANGED").trim(),
        "2"
    );
    assert_eq!(
        scion_android::event_kind_to_code(EventKind::FocusChanged),
        2
    );
}

#[test]
fn a_shimmer_animates_without_touching_view_alpha() {
    let mounter = java("ScionViewMounter");
    assert_eq!(java_int_constant(&mounter, "KIND_SHIMMER").trim(), "10");
    assert_eq!(
        scion_android::widget_kind_to_code(scion_core::WidgetKind::Shimmer),
        10
    );
    let shimmer = section(&mounter, "case KIND_SHIMMER: {", "\n            }\n");
    assert!(shimmer.contains("ObjectAnimator.ofInt(tint, \"alpha\""));
    // `destroyView` cancels what is in `pulses`.
    assert!(shimmer.contains("pulses.put(id,"));
}

/// A prompt of a destroyed activity can answer after a newer request took the slot.
#[test]
fn a_biometric_result_only_settles_its_own_request() {
    let sdk = repo_file("crates/scion-android/src/sdk/mod.rs");
    let host = java("ScionHost");
    let bridge = repo_file("crates/scion-android/src/jni_bridge.rs");
    assert!(
        sdk.contains("jni_sig!(\"(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V\")")
    );
    assert!(host.contains(
        "void scionBiometricAuthenticate(long requestId, String title, String subtitle, String reason, boolean allowFallback)"
    ));
    assert!(host.contains("public native void nativeOnBiometricResult(long requestId, int code);"));
    let export = section(&bridge, "nativeOnBiometricResult<", "\n}\n");
    assert!(export.contains("request: jlong,\n    code: jint,"));
    assert!(section(&sdk, "pub fn dispatch_biometric_result(", "\n}\n").contains(".take_if("));
    // Every answer names its request, and the prompt ends with its activity.
    let calls = host.matches("nativeOnBiometricResult(").count();
    assert_eq!(
        host.matches("nativeOnBiometricResult(requestId, ").count(),
        calls - 1
    );
    assert!(
        section(&host, "public void destroy() {", "\n    }\n")
            .contains("biometricCancel.cancel();")
    );
}

/// The runner decodes the family string itself, so every trait Rust writes has to be one it reads.
#[test]
fn the_runner_reads_every_text_trait() {
    let text = java("ScionText");
    let traits = scion_layout::TextTraits {
        tabular_numerals: true,
        max_font_scale: Some(1.5),
        secure: true,
        multiline: true,
        rich: true,
        family: scion_layout::FontFamily::new("Inter"),
        line_height: Some(1.5),
        letter_spacing: 0.5,
        align: scion_core::TextAlign::End,
        max_lines: 2,
    };
    let encoded = traits.encode().expect("traits");
    for item in encoded.trim_start_matches("scion:").split(',') {
        let key = item.split('=').next().unwrap_or(item);
        // Rich text is known by its content.
        assert!(key == "rich" || text.contains(&format!("case \"{key}\"")), "{key}");
    }
    // Measuring and mounting break lines alike.
    let mounter = java("ScionViewMounter");
    assert!(section(&mounter, "private void createView(", "\n    }\n").contains("ScionText.prepare("));
    for setting in ["setBreakStrategy(Layout.BREAK_STRATEGY_SIMPLE)", "setHyphenationFrequency(Layout.HYPHENATION_FREQUENCY_NONE)"] {
        assert_eq!(text.matches(setting).count(), 2, "{setting}");
    }
}

#[test]
fn a_multiline_text_input_wraps() {
    let mounter = java("ScionViewMounter");
    assert!(section(&mounter, "private void setTextStyle(", "\n    }\n").contains("traits.secure, traits.multiline);"));
    let mask = section(&mounter, "private void setMask(", "\n    }\n");
    let wrap = section(mask, "} else if (multiline && !now.multiline) {", "\n        }\n");
    assert!(wrap.contains("InputType.TYPE_TEXT_FLAG_MULTI_LINE") && wrap.contains("Gravity.TOP"));
}

#[test]
fn a_location_watch_starts_once_the_permission_is_granted() {
    let host = java("ScionHost");
    let start = section(&host, "void scionLocationStartUpdates(", "\n    }\n");
    assert!(start.contains(
        "pendingLocationStart = () -> scionLocationStartUpdates(highAccuracy, minDistance);"
    ));
    let result = section(&host, "public void deliverPermissionResult(", "\n    }\n");
    assert!(result.contains("scionLocationPermission() == 1") && result.contains("start.run();"));
    let stop = section(&host, "void scionLocationStopUpdates() {", "\n    }\n");
    assert!(
        stop.contains("pendingLocationStart = null;"),
        "a stopped watch must not start later"
    );
}

#[test]
fn the_null_id_is_the_activitys_container() {
    let mounter = java("ScionViewMounter");
    let (hi, lo) = scion_core::node_id_to_i32_pair(NodeId::default());
    let null = (i64::from(hi) << 32) | (i64::from(lo) & 0xFFFF_FFFF);
    assert!(mounter.contains(&format!("long ROOT_PARENT = 0x{null:X}L;")), "{null:#x}");
    assert!(mounter.contains("childHosts.put(ROOT_PARENT, rootContainer);"));
}

#[test]
fn a_fields_placeholder_is_its_hint_and_not_its_fill() {
    let mounter = java("ScionViewMounter");
    assert!(section(&mounter, "case OP_SET_PLACEHOLDER: {", "break;").contains(".setHint(text)"));
    let color = section(&mounter, "case OP_SET_IMAGE_PLACEHOLDER: {", "break;");
    assert!(color.contains("if (view instanceof EditText) {\n                        ((EditText) view).setHintTextColor(color);"));
}

#[test]
fn a_button_has_no_background_of_its_own() {
    assert!(section(&java("ScionViewMounter"), "case KIND_BUTTON: {", "break;").contains("btn.setBackground(null);"));
}

/// A native child that handles a touch never lets a listener on its container run, so a host-first
/// view must claim the touch while it is dispatched, before the child sees it. This reads the
/// source: that a real pan stays with the view is a manual check.
#[test]
fn a_host_first_view_claims_the_touch_before_its_child_gets_it() {
    let mounter = java("ScionViewMounter");
    let body = section(&mounter, "public boolean dispatchTouchEvent(MotionEvent e)", "public boolean onInterceptTouchEvent");
    let claim = body.find("requestDisallowInterceptTouchEvent(true)").expect("nobody claims the touch");
    let child = body.find("super.dispatchTouchEvent(e)").expect("the child gets no touch");
    assert!(body[..claim].contains("hostFirst && e.getActionMasked() == MotionEvent.ACTION_DOWN"));
    assert!(claim < child, "the page may take the touch before it is claimed");
}

/// The rebuild used to replace the event queue first, and the tap that waited in it was lost. That a
/// real tap arrives is shown by benchmarks/native-input.
#[test]
fn taps_are_delivered_before_a_rebuild_replaces_their_tree() {
    let bridge = repo_file("crates/scion-android/src/jni_bridge.rs");
    let flush = section(&bridge, "fn flush_active_state", "let mut fresh = state.runtime.successor()");
    let deliver = flush.find("state.events.flush_into(&mut state.runtime)").expect("events are delivered");
    let take = flush.find("take_rebuild_request()").expect("the rebuild is taken");
    assert!(deliver < take);
    // Both the vsync callback and the demand check keep frames coming while a rebuild waits.
    assert_eq!(bridge.matches("lifecycle::rebuild_requested()").count(), 2);
}

/// Parents do not clip (`setClipChildren(false)`), so a scroll view that does not clip itself draws
/// what scrolled out of it over its neighbours.
#[test]
fn both_scroll_views_clip_to_their_own_bounds() {
    let mounter = java("ScionViewMounter");
    assert!(mounter.contains("scroller.setClipBounds(new Rect(0, 0, width, height));"));
    for class in ["class VerticalScroll extends", "class HorizontalScroll extends"] {
        let resized = section(&mounter, class, "public boolean dispatchTouchEvent");
        assert!(resized.contains("keepInside(this, width, height);"), "{class}");
    }
}

/// A surface op carries a varying number of colours, all read by the runner in the order packed.
#[test]
fn the_runner_reads_a_surface_and_keeps_its_shadow_uncut() {
    let mounter = java("ScionViewMounter");
    let read = section(&mounter, "case OP_SET_SURFACE: {", "case OP_SET_CONTROL: {");
    let order = ["int corners =", "boolean hasShadow =", "int stops =", "shadow = rgbaToArgb", "radial = opcodes", "colors[i] ="];
    let places: Vec<_> = order.iter().map(|part| read.find(part).expect(part)).collect();
    assert!(places.is_sorted(), "{places:?}");
    assert_eq!(mounter.matches("setClipToOutline(clip)").count(), 1, "one place decides on clipping");
    assert!(section(&mounter, "private static void clipToCorners(", "\n    }\n").contains("hasShadow()"));
}

/// `CENTER_CROP` scales a bitmap until it fills both sides of its view and paints the rest outside
/// it. The view groups around it do not clip their children — that is how shadows show — so an
/// uncut picture covers whatever is drawn before it. In a paged carousel of full-width slides,
/// each slide's picture landed over the slide before it, cutting the title off halfway. The iOS
/// mounter has clipped its image views since they are created; this is the Android half of it.
#[test]
fn a_cropping_image_is_clipped_to_its_own_frame() {
    let mounter = java("ScionViewMounter");
    let clip = section(&mounter, "private static void keepImageInsideItsFrame(", "\n    }\n");
    assert!(clip.contains("ScaleType.CENTER_CROP"), "only the cropping mode can overflow");
    assert!(clip.contains("setClipBounds(new Rect(0, 0, wPx, hPx))"), "it is clipped to its frame");
    assert!(clip.contains("setClipBounds(null)"), "and a mode that fits keeps its shadow");
    // Both the frame and the content mode can arrive last, so both reapply it.
    assert!(section(&mounter, "private void setFrame(", "private void setContentSize(")
        .contains("keepImageInsideItsFrame((ImageView) view, wPx, hPx)"));
    assert!(section(&mounter, "private void setImage(", "private static final java.util.concurrent.ExecutorService")
        .contains("keepImageInsideItsFrame(img, sized.width, sized.height)"));
}

/// A bundled picture was decoded on the main thread, in its full size and again for every cell that showed it: three megabytes
/// and tens of milliseconds for a photograph in a small card.
#[test]
fn no_picture_is_decoded_on_the_main_thread() {
    let mounter = java("ScionViewMounter");
    let image = section(&mounter, "private void setImage(", "\n    }\n");
    assert!(!image.contains("BitmapFactory") && !image.contains("getAssets()"), "only a symbol is drawn there");
    let load = section(&mounter, "private void decodeOffMain(", "\n    }\n");
    let (_, worker) = load.split_once("IMAGE_POOL.execute(").expect("a worker");
    assert!(worker.contains("readAsset(assets, payload)") && worker.contains("decodeSampled(bytes, tw, th, mode)"));
    assert_eq!(mounter.matches("BitmapFactory.decode").count(), 2, "the size and the picture, both in decodeSampled");
}

/// A picture that grew from a card into its page left an empty frame there until it was decoded in the new size.
#[test]
fn a_picture_that_grows_is_never_away_in_between() {
    let mounter = java("ScionViewMounter");
    let load = section(&mounter, "private void imageFrameChanged(", "\n    }\n");
    let stands_in = load.find("view.setImageBitmap(standIn);").expect("the size that is there");
    assert!(stands_in < load.find("decodeOffMain(").expect("the size that is asked for"));
    assert!(!load.contains("setImageDrawable(null)"));
    // And the size of a page is decoded from the moment a finger is on the card.
    assert!(section(&mounter, "private void applyTouchFeedback(", "\n    }\n").contains("() -> preparePicturesIn(v)"));
    let press = section(&mounter, "private static final class PressDrawable", "\n    }\n");
    assert!(press.contains("if (now) {\n                onPress.run();"));
}

/// What the system asks for when memory runs out, and when nobody sees the app: up to 48 MB of pictures stayed.
#[test]
fn pictures_are_given_back_when_memory_is_short() {
    let host = java("ScionHost");
    for asked in ["public void lowMemory() {", "public void trimMemory(int level) {"] {
        assert!(section(&host, asked, "\n    }\n").contains("letPicturesGo();"), "{asked}");
    }
    assert!(section(&java("ScionViewMounter"), "void letPicturesGo() {", "\n    }\n").contains("imageMemory.evictAll()"));
}

/// A runner that reads another version of the stream must say so, not guess at it.
#[test]
fn java_reads_the_wire_version_rust_writes() {
    let version = format!("public static final int VERSION = {};", scion_android::wire::VERSION);
    assert!(java("ScionWireDecoder").contains(&version), "{version}");
}

/// What the mounter does with each tag of `chrome_tests.rs`. How it looks is seen on a device.
#[test]
fn the_mounter_acts_on_every_tag_it_is_sent() {
    let mounter = java("ScionViewMounter");
    let set = section(&mounter, "private void setTag(long id, String tag) {", "\n    }\n");
    assert!(set.contains("ScionChrome.CLIP.equals(tag)") && set.contains(").clip = true;"));
    assert!(set.contains("glass.put(id, new Glass());"));

    // Glass: every way to colour a background goes through the material, and none raises the view.
    let background = section(&mounter, "private void setBackground(", "\n    }\n");
    assert!(background.contains("fill = glassFill(id, fill);") && background.contains("raiseGlass(id, view);"));
    let animated = section(&mounter, "private void applyMotionBackground(", "\n    }\n");
    assert!(animated.contains("colorArgb = glassFill(id, colorArgb);"));
    let raise = section(&mounter, "private void raiseGlass(", "\n    }\n");
    assert!(raise.contains("own.shadowed") && !raise.contains("setElevation"));
    let neutral = section(&mounter, "private int neutralSurface() {", "\n    }\n");
    let gate = neutral.find("SDK_INT >= Build.VERSION_CODES.S").expect("dynamic colour is gated on API 31");
    assert!(gate < neutral.find("system_neutral1_").expect("dynamic colour"));
    assert!(neutral.contains("ScionChrome.NEUTRAL_LIGHT"), "and has a fallback below it");

    // Paging: the tag, not the test id it was once mistaken for.
    let axis = section(&mounter, "private void setScrollAxis(", "\n    }\n");
    assert!(axis.contains("scroll.paged = ScionChrome.PAGED.equals(tags.get(id));"));
    assert!(!mounter.contains("\"scion:paged\""));
    // A slide that takes taps gets the touch-down, and a fling must not stop the next drag settling.
    let pager = section(&mounter, "private static final class HorizontalScroll extends", "\n    }\n");
    let dispatch = section(pager, "public boolean dispatchTouchEvent(", "super.dispatchTouchEvent");
    assert!(dispatch.contains("flung = false;"));

    // Clipping: at rest to its own size, and along the way while it grows.
    let frame = section(&mounter, "private final class ScionFrameLayout extends", "public boolean hasOverlappingRendering");
    assert!(frame.contains("if (clip && reveal == null) {\n                keepInside(this, width, height);"));
    assert!(section(&mounter, "private void setFrame(", "private void setContentSize(")
        .contains(").reveal(wPx, prevH, hPx, durationMs, curve);"));

    // Scroll reset: before the visibility it came with is applied.
    let visibility = section(&mounter, "private void setVisibility(", "view.animate()");
    assert!(visibility.contains("!hidden && ScionChrome.SCROLL_RESET.equals(tags.get(id))"));

    // Rust reissues node ids, so nothing a tag set may outlive its view.
    let destroy = section(&mounter, "private void destroyView(long id) {", "\n    }\n");
    assert!(destroy.contains("tags.remove(id);") && destroy.contains("glass.remove(id);"));
}

/// The hooks were documented to run on Android and silently did not. `chrome_tests.rs` shows which
/// nodes wait for theirs; this is the device half, which only compiles for Android.
#[test]
fn native_view_hooks_run_once_the_frame_is_mounted_and_never_fail_silently() {
    let bridge = repo_file("crates/scion-android/src/jni_bridge.rs");
    let flush = section(&bridge, "fn flush_state_inner", "\n}\n");
    let mounted = flush.find("push_batch_to_java(env, &mounter_local, &batch);").expect("the frame is mounted");
    let run = flush.find("run_native_view_hooks(env, &mounter_local, state)?;").expect("the hooks run");
    assert!(mounted < run);
    let hooks = section(&bridge, "fn run_native_view_hooks", "\n}\n");
    assert!(hooks.contains("state.packer.take_hooked()"));
    assert!(hooks.contains("state.runtime.invoke_native_view_hooks(id, &mut handle);"));
    assert!(hooks.contains("let mut handle: Global<JObject<'static>>"), "the documented handle type");
    assert!(hooks.contains("jni_str!(\"viewForNode\"), jni_sig!(\"(J)Landroid/view/View;\")"));
    assert!(java("ScionViewMounter").contains("View viewForNode(long nodeId) {"));
    assert_eq!(hooks.matches("logcat::error(").count(), 2, "a missing view and a Java exception are both reported");
}

/// The app and a task that the system started without it ask one `Context` method for each directory, through
/// one function. What a task writes is then what the app reads.
#[test]
fn a_background_task_has_the_directories_of_the_app() {
    let bridge = repo_file("crates/scion-android/src/jni_bridge.rs");
    let task = repo_file("crates/scion-android/src/background.rs");
    assert!(section(&bridge, "ScionHost_nativeInit<", "Runtime::with_viewport(").contains("crate::process::ready(env, &activity)?;"));
    // A task, a button of a notification, a push and a token come in without the app, all through one function.
    let (push, ready) = (repo_file("crates/scion-android/src/push.rs"), repo_file("crates/scion-android/src/process.rs"));
    assert!(section(&task, "ScionJobService_nativeRun<", "background::run(").contains("crate::process::ready(env, &app)?;"));
    assert_eq!(push.matches("fn Java_").count(), push.matches("crate::process::ready(env, &app)?;").count());
    let ready = section(&ready, "pub(crate) fn ready(", "\n}\n");
    assert!(ready.contains("crate::sdk::dirs::attach(env, app)?;"));
    // A handler may sign somebody out with no screen, and what Android keeps of theirs has to go all the same.
    assert!(ready.find("Person::of_this_app().install();").unwrap() < ready.find("keep_answers").unwrap());
    // A handler may call a plugin, and push is what gives it work. The activity was there before, or comes later.
    assert!(ready.find("plugins::install_without_a_screen(env, app);").unwrap() < ready.find("crate::transfers::install").unwrap());
    let init = section(&bridge, "ScionHost_nativeInit<", "Runtime::with_viewport(");
    assert!(init.find("crate::plugins::install(env, &activity);").unwrap() < init.find("crate::process::ready(").unwrap());
    // The first thread that comes may be a push service's. Taken for the main one, it would be that for as long as the process lives.
    let plugins = repo_file("crates/scion-android/src/plugins.rs");
    assert!(!plugins.contains("ThreadId") && !plugins.contains("thread::current()"));
    assert!(section(&plugins, "pub(crate) fn is_ui_thread(", "\n}\n").contains("getMainLooper"));
    // The launch function runs before both. Without a provider it would get the directories of a desktop.
    let load = section(&bridge, "pub fn on_load_register_app(", "\n}\n");
    assert!(load.find("crate::sdk::dirs::install()").unwrap() < load.find("guard_mut(\"JNI_OnLoad\"").unwrap());
    let dirs = repo_file("crates/scion-android/src/sdk/dirs.rs");
    for (which, method) in [
        ("fn documents(", "getFilesDir"),
        ("fn cache(", "getCacheDir"),
        ("fn temp(", "getCacheDir"),
        ("fn app_support(", "getNoBackupFilesDir"),
    ] {
        assert!(section(&dirs, which, "\n    }\n").contains(&format!("jni_str!(\"{method}\")")), "{which}: {method}");
    }
}

/// The key-value store and the file of `SecureStorage` were in one place in both processes, and stay there.
#[test]
fn stored_data_stays_where_it_is() {
    let storage = "Os.setenv(\"SCION_APP_DATA_DIR\", app.getFilesDir().getPath(), true);";
    assert_eq!(java("ScionStart").matches(storage).count(), 1);
    for (class, way) in [("ScionHost", "ScionStart.load(context, libName);"), ("ScionJobService", "ScionStart.load(app, library(app));")] {
        assert_eq!(java(class).matches(way).count(), 1, "{class}");
    }
    assert!(java("ScionSecureStorage").contains("\"scion_secure\""));
    // An app with `sdk-sqlite` and without `sdk-filesystem` has no provider, in a task or outside one, and has its
    // databases in `files`. A provider that came with the feature would look for them in `no_backup`.
    let features = repo_file("crates/scion-android/Cargo.toml");
    assert!(features.contains("sdk-sqlite = [\"scion-platform/sdk-sqlite\"]\n"));
}

/// A call into Java that failed is said, one way or another: in the answer, or in logcat where the API has none.
#[test]
fn no_sdk_call_drops_its_failure() {
    let sdk = repo_file("crates/scion-android/src/sdk/mod.rs");
    assert_eq!(sdk.matches("let _ = with_host(").count(), 0);
    assert_eq!(sdk.matches("let _ = ask_host(").count(), 0);
    assert!(!sdk.contains("temp_dir"), "a directory that is not known has no substitute");
    for (picker, dispatch) in [("AndroidDocumentPicker {", "dispatch_documents_picked("), ("AndroidPhotoPicker {", "dispatch_photos_picked(")] {
        assert!(!sdk.contains(&format!("{dispatch}\"\")")), "{dispatch} tells a failure as a cancel");
        assert!(section(&sdk, &format!("for {picker}"), "\n    }\n").contains(&format!("{dispatch}Err(")), "{picker}");
    }
    let host = java("ScionHost");
    for pick in ["boolean scionPickDocuments(", "boolean scionPickPhotos("] {
        assert!(section(&host, pick, "\n    }\n").contains("if (activity.isDestroyed()) {"), "{pick}");
    }
    assert_eq!(host.matches("Picked(\"\")").count(), 0);
}

/// The system gives the state back before the first layout brings Rust up, and the app is built from it. What is
/// handed over later, or taken after the runtime has ended, is lost without a word.
#[test]
fn the_state_of_the_app_goes_into_the_bundle_and_comes_out_before_it_is_built() {
    let activity = repo_file("templates/android-runner/src/dev/scion/runner/ScionActivity.java");
    let at = |text: &str| activity.find(text).unwrap_or_else(|| panic!("{text}"));
    assert!(at("host.restoreState(savedInstanceState);") < at("host.deliverLaunch(savedInstanceState == null"));
    assert!(section(&activity, "void onSaveInstanceState(Bundle out) {", "}").contains("host.saveState(out);"));

    let bridge = repo_file("crates/scion-android/src/jni_bridge.rs");
    let init = section(&bridge, "ScionHost_nativeInit<", "/// Updates [`scion_core::Viewport`] metrics");
    let given = init.find("runtime.restore_state(&left)").expect("the app gets it");
    assert!(given < init.find("builder(&mut runtime)").expect("the app is built"));
}

/// Who has Back while something is open over the page. Which one is in front is decided in `ScionOverlays`, which the JVM runs; this
/// reads off the source in which order what is bound to it is asked.
#[test]
fn back_does_what_a_tap_beside_an_open_layer_does_and_waits_for_one_that_wants_an_answer() {
    let mounter = java("ScionViewMounter");
    let back = section(&mounter, "public boolean handleBackPress()", "View back = predictiveBackView();");
    let at = |what: &str| back.find(what).unwrap_or_else(|| panic!("`{what}` is not in {back}"));
    assert!(at("activity.dispatchClick(tap)") < at("activity.dispatchSwipe(back, 1)"), "a tap may do more than close");
    assert!(back[at("activity.dispatchSwipe(back, 1)")..].contains("}\n            return true;"), "with neither of them the page stays");
    assert!(mounter.contains("return overlays.front(backView()) != null || "), "the system asks the app first");
    assert!(mounter.contains("return overlays.front(backView()) == null ? backView() : null;"), "and the page does not move meanwhile");
}

/// Rust alone knows the routes. Java kept a stack of its own, which a `Replace` at the root left one too high, and Back was
/// then swallowed without a word to Rust.
#[test]
fn java_keeps_no_routes_of_its_own() {
    let mounter = java("ScionViewMounter");
    assert!(!mounter.contains("routeStack"));
    let asks = section(&mounter, "public boolean canHandleBack() {", "\n    }\n").trim().to_owned();
    assert_eq!(asks, "return overlays.front(backView()) != null || predictiveBackView() != null;");
    let press = section(&mounter, "public boolean handleBackPress() {", "\n    }\n");
    assert!(press.trim_end().ends_with("return false;"), "the activity ends when neither a layer nor the router wants it");
}

/// The ops for a text field go to the one inside the platform's search view, and what that view does to its own text, such as
/// its clear button, is heard by the watcher that hears typing. This reads the source.
#[test]
fn a_search_field_is_the_platforms_and_keeps_rusts_text() {
    let (mounter, search) = (java("ScionViewMounter"), java("ScionSearch"));
    assert!(search.contains("class ScionSearch extends SearchView"));
    assert!(section(&mounter, "private void setTag(long id, String tag) {", "\n    }\n").contains("ScionChrome.SEARCH.equals(tag)"));
    for method in ["private void setText(", "private void setTextStyle(", "private void setAccessibility(", "private void bindEvent("] {
        assert!(section(&mounter, method, "\n    }\n").contains("View view = fieldOf(id);"), "{method}");
    }
    for case in ["OP_SET_IMAGE_PLACEHOLDER", "OP_SET_RETURN_KEY_TYPE", "OP_SET_PLACEHOLDER", "OP_SET_FOCUS"] {
        assert!(section(&mounter, &format!("case {case}: {{"), "break;").contains("fieldOf("), "{case}");
    }
    let bind = section(&mounter, "private void bindEvent(", "\n    }\n");
    assert!(bind.contains("edit.addTextChangedListener(watcher);") && bind.contains("activity.dispatchText(handlerId, s.toString());"));
}

/// The frame is Rust's, the theme's bar is 4 dp high in any, and it is laid out from the right where the app is. How it
/// looks is *not executed*: that takes somebody who looks.
#[test]
fn a_progress_bar_fills_its_frame_from_where_reading_starts() {
    let mounter = java("ScionViewMounter");
    let bar = section(&mounter, "private static final class Bar extends ProgressBar {", "\n    }\n");
    let sized = section(bar, "protected void onSizeChanged(", "\n        }\n");
    let layers = sized.find("layers.setLayerHeight(i, height);").expect("as high as the view");
    assert!(layers < sized.find("super.onSizeChanged(").expect("which places the layers"));
    assert!(section(&mounter, "private void createView(", "\n    }\n").contains("if (rtl && (view instanceof TextView || view instanceof ProgressBar)) {"));
    assert!(java("ScionNative").contains("own.control.setLayoutDirection("), "a select and a calendar too");
}

#[test]
fn a_text_field_has_no_line_of_the_themes() {
    let mounter = java("ScionViewMounter");
    for kind in ["KIND_TEXT_INPUT", "KIND_RICH_TEXT_INPUT"] {
        assert!(section(&mounter, &format!("case {kind}: {{"), "break;").contains("edit.setBackground(null);"), "{kind}");
    }
}

/// An app that plays on without a screen has to ask Android for that, and the runner reads whether it did. No module of
/// Scion's asks for it, or every app with a sound would count as one. What becomes of the sounds is `runner_jvm_tests.rs`'s.
#[test]
fn a_sound_ends_with_its_activity_unless_the_app_plays_in_the_background() {
    const ASKED: &str = "android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK";
    let host = java("ScionHost");
    let destroy = section(&host, "public void destroy() {", "\n    }\n");
    let ends = destroy.find("sounds.release(playsInBackground());").expect("the sounds are ended");
    assert!(destroy.find("nativeOnDestroy();").expect("Rust ends") < ends);
    let asks = section(&host, "private boolean playsInBackground() {", "\n    }\n");
    assert!(asks.contains("PackageManager.GET_PERMISSIONS") && asks.contains(ASKED));
    assert!(!repo_file("crates/scion-cli/src/sdk_modules.rs").contains(ASKED));
}

/// A sign-out knows what the camera and the pickers put into the cache by these names (`sdk::taken`). Under another one it would stay
/// there for whoever comes next, and nothing would say so.
#[test]
fn a_sign_out_knows_every_name_that_the_runner_gives_in_the_cache() {
    let rule = repo_file("crates/scion-platform/src/sdk/taken.rs");
    let rule = section(&rule, "fn is_named(", "\n}\n");
    // The pictures have a part of their own, and a font is nobody's.
    let others = ["scion-images", "scion-font"];
    let mut names = Vec::new();
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../templates/android-runner/src/dev/scion/runner")).unwrap() {
        let source = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        for line in source.lines().filter(|line| line.contains("getCacheDir()")) {
            let name = line.split('"').nth(1).unwrap_or_else(|| panic!("no name in this line: {line}"));
            names.push(name.split('/').next().unwrap().to_owned());
        }
    }
    names.retain(|name| !others.contains(&name.as_str()));
    assert!(names.len() >= 3, "{names:?}");
    for name in names {
        assert!(rule.contains(&format!("\"{name}\"")), "`{name}` stays after a sign-out: say it in `sdk::taken`");
    }
}

/// A sign-out ends the sounds of the process without an activity, so it does not go through the host. Rust looks the class up once, in
/// a call from Java, and calls the method by this name.
#[test]
fn a_sign_out_ends_the_sounds_without_an_activity() {
    assert!(java("ScionSounds").contains("    static boolean endAll() {"));
    let sdk = repo_file("crates/scion-android/src/sdk/mod.rs");
    let all = section(&sdk, "fn stop_all(&self)", "\n    }\n");
    assert!(all.contains("jni_str!(\"endAll\"), jni_sig!(\"()Z\")") && !all.contains("with_host") && !all.contains("tell_host"));
    assert!(section(&sdk, "impl AndroidAudio {", "\n}\n").contains("dev/scion/runner/ScionSounds"));
}

/// An app whose first page stands still opened empty: its frame came while Android laid out the window, and was never laid out
/// itself. Seen on an emulator, with and without this. This reads the source, so that it stays.
#[test]
fn a_frame_that_comes_during_a_layout_asks_for_another() {
    let mounter = java("ScionViewMounter");
    let end = section(&mounter, "default:\n                    throw new IllegalStateException(\"Unknown Scion opcode: \" + op);", "\n    }\n");
    let asks = section(end, "if (rootContainer.isInLayout()) {", "}");
    assert!(asks.contains("rootContainer.post(rootContainer::requestLayout);"), "{asks}");
}

/// Showing a password put the cursor at its start, and the next letter went in front of it. Seen on an emulator.
#[test]
fn a_password_that_is_shown_keeps_the_cursor_where_it_was() {
    let mounter = java("ScionViewMounter");
    let mask = section(&mounter, "private void setMask(", "\n    }\n");
    let place = |part: &str| mask.find(part).unwrap_or_else(|| panic!("no {part} in {mask}"));
    assert!(place("field.getSelectionStart()") < place("field.setInputType(base);"));
    assert!(place("field.setInputType(base);") < place("field.setSelection(from, to);"));
}
