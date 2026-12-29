use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use scion_core::{EventKind, EventPayload, Insets, MutationOp, Viewport, WidgetKind};
use scion_layout::MockTextMeasurer;
use scion_ota::{
    AppIdentity, OtaBootOutcome, OtaError, OtaManager, OtaSession, PatchTarget, TrustedKeys,
    format_rust_public_key_const, generate_keypair, sign_patch, unix_now, verify_patch_manifest,
};
use scion_wasm_abi::{ABI_VERSION, native_abi_fingerprint};

const APP: &str = "com.example.app";

fn target() -> PatchTarget {
    PatchTarget::new(APP, "production", "0.0.0")
}

/// Version `native` of the app that [`target`] is for.
fn app(native: &str) -> AppIdentity {
    AppIdentity::new(APP, "production", native)
}

fn unique_temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("scion_ota_{prefix}_{nanos}"));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn phone_viewport() -> Viewport {
    Viewport {
        width: 375.0,
        height: 812.0,
        scale_factor: 3.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets {
            top: 47.0,
            bottom: 34.0,
            left: 0.0,
            right: 0.0,
        },
        keyboard_height: 0.0,
        ..Viewport::default()
    }
}

/// Compiles `examples/hello-lippie-wasm` to a real `wasm32-unknown-unknown` binary and returns its bytes.
fn build_real_hello_lippie_wasm() -> Vec<u8> {
    let ws = workspace_root();
    // Isolate the nested wasm build in its own target root (`~/.scion/cache/wasm-fixture`,
    // a sibling of the shared `~/.scion/cache/target`) so it never contends on the
    // build-directory file lock held by the outer `cargo test --workspace` invocation.
    let fixture_target = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|h| h.join(".scion").join("cache").join("wasm-fixture"))
        .unwrap_or_else(|| ws.join("target").join("wasm-fixture"));
    let output = Command::new("cargo")
        .args([
            "build",
            "--target",
            "wasm32-unknown-unknown",
            "-p",
            "hello-lippie-wasm",
            "--message-format=json",
        ])
        .current_dir(&ws)
        .env("CARGO_TARGET_DIR", &fixture_target)
        .output()
        .expect("invoke cargo build for wasm32-unknown-unknown");
    assert!(
        output.status.success(),
        "failed to compile hello-lippie-wasm for wasm32-unknown-unknown:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Take the artifact path cargo reports rather than guessing it: a cargo that redirects or
    // ignores `CARGO_TARGET_DIR` would otherwise leave a stale fixture with an old ABI
    // fingerprint in place.
    let stdout = String::from_utf8_lossy(&output.stdout);
    let wasm_path = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|msg| msg["reason"] == "compiler-artifact")
        .filter(|msg| matches!(msg["target"]["name"].as_str(), Some("hello-lippie-wasm" | "hello_lippie_wasm")))
        .filter_map(|msg| {
            msg["filenames"].as_array().and_then(|files| {
                files
                    .iter()
                    .filter_map(|f| f.as_str())
                    .find(|f| f.ends_with(".wasm"))
                    .map(PathBuf::from)
            })
        })
        .next_back()
        .unwrap_or_else(|| {
            fixture_target
                .join("wasm32-unknown-unknown")
                .join("debug")
                .join("hello_lippie_wasm.wasm")
        });
    fs::read(&wasm_path).unwrap_or_else(|e| {
        panic!(
            "failed to read compiled wasm at {}: {e}",
            wasm_path.display()
        )
    })
}

#[test]
fn ed25519_signature_hash_abi_version_and_fingerprint_verification() {
    let (secret, public) = generate_keypair().expect("generate Ed25519 keypair");
    let rust_const = format_rust_public_key_const(&public);
    assert!(rust_const.contains("pub const SCION_OTA_PUBLIC_KEY: [u8; 32]"));

    let payload = b"\x00asm\x01\x00\x00\x00mock-payload";
    let manifest = sign_patch(&secret, &target(), "1.0.1", payload);
    let fp = native_abi_fingerprint();

    let verify = |key: [u8; 32], manifest: &_, payload: &[u8], fp: &str| {
        verify_patch_manifest(
            &TrustedKeys::new(key),
            &app("1.0.0"),
            unix_now(),
            manifest,
            payload,
            fp,
        )
    };

    // 1. Valid signature + hash + fingerprint passes.
    assert_eq!(verify(public, &manifest, payload, &fp), Ok(()));

    // 2. Tampered `.wasm` bytes rejected with HashMismatch.
    let mut tampered_bytes = payload.to_vec();
    tampered_bytes[0] ^= 0xFF;
    assert!(matches!(
        verify(public, &manifest, &tampered_bytes, &fp),
        Err(OtaError::HashMismatch { .. })
    ));

    // 3. A key the app does not trust, or a forged signature, is rejected.
    let (_other_sec, other_pub) = generate_keypair().expect("second keypair");
    assert_eq!(
        verify(other_pub, &manifest, payload, &fp),
        Err(OtaError::UnknownKey(manifest.key_id.clone()))
    );
    // Claiming to be signed by the trusted key does not help.
    let mut claimed = manifest.clone();
    claimed.key_id = scion_ota::key_id(&other_pub);
    assert_eq!(
        verify(other_pub, &claimed, payload, &fp),
        Err(OtaError::InvalidSignature)
    );

    let mut bad_sig_manifest = manifest.clone();
    bad_sig_manifest.ed25519_sig = "00".repeat(64);
    assert_eq!(
        verify(public, &bad_sig_manifest, payload, &fp),
        Err(OtaError::InvalidSignature)
    );

    // 4. Native ABI fingerprint mismatch rejected before touching `wasmi`.
    assert!(matches!(
        verify(public, &manifest, payload, "different-native-abi-fingerprint"),
        Err(OtaError::NativeAbiFingerprintMismatch { .. })
    ));

    // 5. ABI version mismatch rejected cleanly, even when genuinely signed.
    let mut bad_abi_manifest = manifest;
    bad_abi_manifest.abi_version = ABI_VERSION + 1;
    bad_abi_manifest.sign(&secret);
    assert_eq!(
        verify(public, &bad_abi_manifest, payload, &fp),
        Err(OtaError::AbiVersionMismatch {
            expected: ABI_VERSION,
            actual: ABI_VERSION + 1,
        })
    );
}

#[test]
fn boot_crash_rollback_quarantines_trapping_wasm_and_falls_back_to_native() {
    let tmp = unique_temp_dir("rollback");
    let (secret, public) = generate_keypair().expect("keypair");
    let manager = OtaManager::new(&tmp, public, app("1.0.0-0"));

    // A valid WAT module exporting the Scion ABI whose `scion_init` traps (`unreachable`).
    let trapping_wat = format!(
        r#"
        (module
            (memory (export "memory") 1)
            (func (export "scion_abi_version") (result i32) (i32.const {ABI_VERSION}))
            (func (export "scion_alloc") (param i32) (result i32) (i32.const 64))
            (func (export "scion_free") (param i32 i32))
            (func (export "scion_init") (param i32 i32) (result i64)
                unreachable
            )
            (func (export "scion_dispatch_event") (param i32 i32) (result i64) (i64.const 0))
            (func (export "scion_advance_clock") (param i64) (result i64) (i64.const 0))
            (func (export "scion_on_viewport") (param i32 i32) (result i64) (i64.const 0))
        )
        "#
    );
    let binary = wat::parse_str(trapping_wat).unwrap();
    let trapping_bytes = binary.as_slice();
    let manifest = sign_patch(&secret, &target(), "1.0.2-bad", trapping_bytes);

    let fallback_sentinel = vec![MutationOp::PopRoute { animated: false }];
    let outcome = manager.boot_and_mount(
        &manifest,
        trapping_bytes,
        phone_viewport(),
        Box::new(MockTextMeasurer::new()),
        |_ops| Ok(()),
        |_vp| fallback_sentinel.clone(),
    );

    match outcome {
        OtaBootOutcome::NativeFallback { ops, reason } => {
            assert_eq!(ops, fallback_sentinel);
            assert!(
                matches!(reason, OtaError::WasmTrap(_)),
                "expected WasmTrap rollback reason, got {reason:?}"
            );
        }
        OtaBootOutcome::OtaActive { .. } => panic!("trapping wasm must never stay active"),
    }

    // `pending_patch.lock` was cleared and patch hash was permanently marked bad.
    assert!(!manager.pending_lock_path().exists());
    assert!(manager.is_patch_bad(&manifest.sha256));

    // Second boot attempt skips `wasmi` immediately with `PreviousBootCrashed`.
    let second = manager.boot_and_mount(
        &manifest,
        trapping_bytes,
        phone_viewport(),
        Box::new(MockTextMeasurer::new()),
        |_ops| Ok(()),
        |_vp| fallback_sentinel.clone(),
    );
    assert!(matches!(
        second,
        OtaBootOutcome::NativeFallback {
            reason: OtaError::PreviousBootCrashed(_),
            ..
        }
    ));

    // Also test recovery from an ungraceful process crash (stale `pending_patch.lock` on disk).
    let stale_sha = "deadbeef".repeat(8);
    fs::write(manager.pending_lock_path(), &stale_sha).unwrap();
    let recovered = manager.recover_from_prior_crash().expect("recover");
    assert_eq!(recovered.as_deref(), Some(stale_sha.as_str()));
    assert!(!manager.pending_lock_path().exists());
    assert!(manager.is_patch_bad(&stale_sha));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn real_compiled_wasm32_hello_lippie_executes_in_wasmi_and_handles_tap_event() {
    let tmp = unique_temp_dir("real_wasm");
    let wasm_bytes = build_real_hello_lippie_wasm();
    assert!(
        wasm_bytes.starts_with(b"\0asm"),
        "compiled artifact must be a valid WebAssembly binary"
    );

    let (secret, public) = generate_keypair().expect("keypair");
    let manifest = sign_patch(&secret, &target(), "0.1.1", &wasm_bytes);
    // This fixture is an UNOPTIMIZED debug build (~37 MiB); its interpreted `scion_init` executes
    // far more bytecode than a release `opt-level="z"` patch, so grant generous fuel + memory. The
    // tight default `OtaLimits` (5M fuel / 16 MiB) targets small per-frame release dispatches and is
    // exercised by the dedicated fuel/memory exhaustion tests above.
    let manager = OtaManager::new(&tmp, public, app("0.0.0")).with_limits(scion_ota::OtaLimits {
        fuel_per_dispatch: 2_000_000_000,
        memory_pages: 1024,
        max_ops_per_frame: 100_000,
    });

    let mut mounted_count = 0usize;
    let outcome = manager.boot_and_mount(
        &manifest,
        &wasm_bytes,
        phone_viewport(),
        Box::new(MockTextMeasurer::new()),
        |ops| {
            mounted_count = ops.len();
            Ok(())
        },
        |_vp| Vec::new(),
    );

    let (mut session, initial_ops) = match outcome {
        OtaBootOutcome::OtaActive {
            session,
            initial_ops,
            version,
            ..
        } => {
            assert_eq!(version, "0.1.1");
            (session, initial_ops)
        }
        OtaBootOutcome::NativeFallback { reason, .. } => {
            panic!("expected OtaActive, got fallback: {reason}");
        }
    };

    assert!(!manager.pending_lock_path().exists());
    assert!(mounted_count > 20);
    assert!(initial_ops.iter().any(|op| matches!(
        op,
        MutationOp::CreateView {
            kind: WidgetKind::Screen,
            ..
        }
    )));
    assert!(initial_ops.iter().any(|op| matches!(
        op,
        MutationOp::SetText { text, .. } if text == "Welcome, Lippie! Taps: 0"
    )));
    assert!(initial_ops.iter().any(|op| matches!(op, MutationOp::SetFrame { .. })));

    // Find the `Increment (+1)` button node + its tap handler and dispatch a real tap!
    let inc_button_id = initial_ops
        .iter()
        .find_map(|op| match op {
            MutationOp::SetText { id, text } if text == "Increment (+1)" => Some(*id),
            _ => None,
        })
        .expect("increment button node");
    let tap_handler = initial_ops
        .iter()
        .find_map(|op| match op {
            MutationOp::BindEvent {
                id,
                event: EventKind::Tap,
                handler_id,
            } if *id == inc_button_id => Some(*handler_id),
            _ => None,
        })
        .expect("increment tap handler");

    let tap_diff = session
        .dispatch_event(tap_handler, EventPayload::Click)
        .expect("dispatch tap in wasmi");
    assert!(
        tap_diff.iter().any(|op| matches!(
            op,
            MutationOp::SetText { text, .. } if text == "Welcome, Lippie! Taps: 1"
        )),
        "expected reactive counter update in tap diff: {tap_diff:?}"
    );

    // Resize viewport to tablet (834x1194) and confirm live layout diffs emit cleanly.
    let tablet_vp = Viewport {
        width: 834.0,
        height: 1194.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: true,
        safe_insets: Insets {
            top: 24.0,
            bottom: 20.0,
            left: 0.0,
            right: 0.0,
        },
        keyboard_height: 0.0,
        ..Viewport::default()
    };
    let resize_diff = session
        .on_viewport(&tablet_vp)
        .expect("on_viewport in wasmi");
    assert!(
        resize_diff
            .iter()
            .any(|op| matches!(op, MutationOp::SetFrame { width, .. } if *width == 834.0)),
        "expected tablet screen SetFrame in resize diff"
    );

    let _ = fs::remove_dir_all(&tmp);
}

/// A minimal valid WAT module exporting the full Scion ABI, whose `scion_init` loops forever
/// (consuming all fuel) so fuel metering must trap and roll back to native.
fn infinite_loop_wat() -> Vec<u8> {
    wat::parse_str(format!(
        r#"
        (module
            (memory (export "memory") 1)
            (func (export "scion_abi_version") (result i32) (i32.const {ABI_VERSION}))
            (func (export "scion_alloc") (param i32) (result i32) (i32.const 0))
            (func (export "scion_free") (param i32 i32))
            (func (export "scion_init") (param i32 i32) (result i64) (loop (br 0)) (i64.const 0))
            (func (export "scion_dispatch_event") (param i32 i32) (result i64) (i64.const 0))
            (func (export "scion_advance_clock") (param i64) (result i64) (i64.const 0))
            (func (export "scion_on_viewport") (param i32 i32) (result i64) (i64.const 0))
        )
        "#
    ))
    .unwrap()
}

#[test]
fn anti_downgrade_rejects_patches_at_or_below_the_floor_even_when_validly_signed() {
    let tmp = unique_temp_dir("downgrade");
    let (secret, public) = generate_keypair().expect("keypair");

    // Native base version is 2.0.0; a validly-signed 1.5.0 patch must be rejected as a downgrade.
    let manager = OtaManager::new(&tmp, public, app("2.0.0"));

    let wasm = b"\x00asm\x01\x00\x00\x00payload".to_vec();
    let old_manifest = sign_patch(&secret, &target(), "1.5.0", &wasm);
    let outcome = manager.boot_and_mount(
        &old_manifest,
        &wasm,
        phone_viewport(),
        Box::new(MockTextMeasurer::new()),
        |_ops| Ok(()),
        |_vp| vec![MutationOp::PopRoute { animated: false }],
    );
    match outcome {
        OtaBootOutcome::NativeFallback { reason, .. } => assert!(
            matches!(reason, OtaError::DowngradeRejected { .. }),
            "expected DowngradeRejected, got {reason:?}"
        ),
        OtaBootOutcome::OtaActive { .. } => panic!("downgrade must never boot"),
    }
    // Equal version is also rejected (strict monotonic increase required).
    let equal_manifest = sign_patch(&secret, &target(), "2.0.0", &wasm);
    match manager.boot_and_mount(
        &equal_manifest,
        &wasm,
        phone_viewport(),
        Box::new(MockTextMeasurer::new()),
        |_ops| Ok(()),
        |_vp| Vec::new(),
    ) {
        OtaBootOutcome::NativeFallback { reason, .. } => assert!(
            matches!(reason, OtaError::DowngradeRejected { .. }),
            "expected DowngradeRejected for equal version, got {reason:?}"
        ),
        OtaBootOutcome::OtaActive { .. } => panic!("equal version must never boot"),
    }

    // A higher version this device has run raises the floor above the native version, even though
    // it failed to start.
    let newer = b"\x00asm\x01\x00\x00\x00newer".to_vec();
    let outcome = manager.boot_and_mount(
        &sign_patch(&secret, &target(), "2.6.0", &newer),
        &newer,
        phone_viewport(),
        Box::new(MockTextMeasurer::new()),
        |_ops| Ok(()),
        |_vp| Vec::new(),
    );
    assert!(matches!(
        outcome,
        OtaBootOutcome::NativeFallback { reason: OtaError::WasmTrap(_), .. }
    ));
    let between = sign_patch(&secret, &target(), "2.5.0", &wasm);
    match manager.boot_and_mount(
        &between,
        &wasm,
        phone_viewport(),
        Box::new(MockTextMeasurer::new()),
        |_ops| Ok(()),
        |_vp| Vec::new(),
    ) {
        OtaBootOutcome::NativeFallback { reason, .. } => assert!(
            matches!(reason, OtaError::DowngradeRejected { .. }),
            "expected DowngradeRejected below installed version, got {reason:?}"
        ),
        OtaBootOutcome::OtaActive { .. } => panic!("version below installed floor must never boot"),
    }

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn wasmi_fuel_exhaustion_traps_and_rolls_back_to_native() {
    let tmp = unique_temp_dir("fuel");
    let (secret, public) = generate_keypair().expect("keypair");
    // Tight fuel budget so the infinite loop trips the meter immediately.
    let manager = OtaManager::new(&tmp, public, app("1.0.0-0")).with_limits(scion_ota::OtaLimits {
        fuel_per_dispatch: 50_000,
        memory_pages: 256,
        max_ops_per_frame: 10_000,
    });
    let wasm = infinite_loop_wat();
    let manifest = sign_patch(&secret, &target(), "1.0.0", &wasm);

    let outcome = manager.boot_and_mount(
        &manifest,
        &wasm,
        phone_viewport(),
        Box::new(MockTextMeasurer::new()),
        |_ops| Ok(()),
        |_vp| vec![MutationOp::PopRoute { animated: false }],
    );
    match outcome {
        OtaBootOutcome::NativeFallback { reason, .. } => assert!(
            matches!(reason, OtaError::WasmTrap(_)),
            "fuel exhaustion must surface as a WasmTrap rollback, got {reason:?}"
        ),
        OtaBootOutcome::OtaActive { .. } => panic!("fuel-exhausting patch must never stay active"),
    }
    // The lock was cleared and the patch quarantined (clean abort, no freeze).
    assert!(!manager.pending_lock_path().exists());
    assert!(manager.is_patch_bad(&manifest.sha256));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn wasmi_memory_cap_rejects_oversized_guest_and_rolls_back() {
    let tmp = unique_temp_dir("memcap");
    let (secret, public) = generate_keypair().expect("keypair");
    // 1-page (64 KiB) cap; the guest declares a 4-page minimum memory -> instantiation denied.
    let manager = OtaManager::new(&tmp, public, app("1.0.0-0")).with_limits(scion_ota::OtaLimits {
        fuel_per_dispatch: 5_000_000,
        memory_pages: 1,
        max_ops_per_frame: 10_000,
    });
    let wasm = wat::parse_str(format!(
        r#"
        (module
            (memory (export "memory") 4)
            (func (export "scion_abi_version") (result i32) (i32.const {ABI_VERSION}))
            (func (export "scion_alloc") (param i32) (result i32) (i32.const 0))
            (func (export "scion_free") (param i32 i32))
            (func (export "scion_init") (param i32 i32) (result i64) (i64.const 0))
            (func (export "scion_dispatch_event") (param i32 i32) (result i64) (i64.const 0))
            (func (export "scion_advance_clock") (param i64) (result i64) (i64.const 0))
            (func (export "scion_on_viewport") (param i32 i32) (result i64) (i64.const 0))
        )
        "#
    ))
    .unwrap();
    let manifest = sign_patch(&secret, &target(), "1.0.0", &wasm);

    let outcome = manager.boot_and_mount(
        &manifest,
        &wasm,
        phone_viewport(),
        Box::new(MockTextMeasurer::new()),
        |_ops| Ok(()),
        |_vp| vec![MutationOp::PopRoute { animated: false }],
    );
    assert!(
        matches!(outcome, OtaBootOutcome::NativeFallback { reason: OtaError::WasmTrap(_), .. }),
        "a guest exceeding the memory cap must roll back to native"
    );

    let _ = fs::remove_dir_all(&tmp);
}

/// A guest whose clock has one timer: it waits from a tap until 50 ms have gone by.
#[test]
fn a_guest_with_a_waiting_timer_asks_the_host_for_frames() {
    let wasm = |signal: &str| {
        wat::parse_str(format!(
            r#"(module
                (memory (export "memory") 1)
                (global $left (mut i64) (i64.const 0))
                (func (export "scion_abi_version") (result i32) (i32.const {ABI_VERSION}))
                (func (export "scion_alloc") (param i32) (result i32) (i32.const 64))
                (func (export "scion_free") (param i32 i32))
                (func (export "scion_init") (param i32 i32) (result i64) (i64.const 0))
                (func (export "scion_dispatch_event") (param i32 i32) (result i64)
                    (global.set $left (i64.const 50)) (i64.const 0))
                (func (export "scion_advance_clock") (param i64) (result i64)
                    (global.set $left (i64.sub (global.get $left) (local.get 0))) (i64.const 0))
                (func (export "scion_on_viewport") (param i32 i32) (result i64) (i64.const 0))
                {signal})"#
        ))
        .unwrap()
    };
    let start = |wasm: &[u8]| {
        let mut session = OtaSession::instantiate(wasm, Box::new(MockTextMeasurer::new())).unwrap();
        session.init(&phone_viewport()).unwrap();
        session
    };
    let mut session = start(&wasm(
        r#"(func (export "scion_clock_pending") (result i32) (i64.gt_s (global.get $left) (i64.const 0)))"#,
    ));
    assert!(!session.clock_pending(), "an idle guest costs no frames");
    session.dispatch_event(1, EventPayload::Click).unwrap();
    assert!(session.clock_pending());
    session.advance_clock(16).unwrap();
    assert!(session.clock_pending());
    session.advance_clock(34).unwrap();
    assert!(!session.clock_pending(), "the timer fired: frames stop");

    let mut older = start(&wasm(""));
    older.dispatch_event(1, EventPayload::Click).unwrap();
    assert!(!older.clock_pending());
}
