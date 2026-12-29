//! One attack per threat in `docs/OTA_SECURITY.md`, each on a device that would run the genuine
//! patch.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use scion_core::{MutationOp, NodeId, Viewport, WidgetKind};
use scion_layout::MockTextMeasurer;
use scion_ota::{
    AppIdentity, MAX_PATCH_BYTES, OtaBootOutcome, OtaError, OtaManager, PatchManifest, PatchTarget,
    TrustedKeys, key_id, public_key_from_secret, sha256_hex, sign_detached, sign_patch,
};
use scion_wasm_abi::{ABI_VERSION, encode_mutation_ops, native_abi_fingerprint};
use serde_json::Value;

const KEY: [u8; 32] = [1; 32];
const NEXT_KEY: [u8; 32] = [2; 32];
const DAY: u64 = 24 * 60 * 60;
const NOW: u64 = 1_800_000_000;
const EXPIRY: u64 = NOW + 30 * DAY;

fn public(secret: [u8; 32]) -> [u8; 32] {
    public_key_from_secret(&secret)
}

/// A guest that shows a screen. Guests with another `data` have other bytes.
fn wasm(data: &str) -> Vec<u8> {
    let frame = encode_mutation_ops(&[MutationOp::CreateView {
        id: NodeId::default(),
        kind: WidgetKind::Screen,
    }]);
    let packed = 65536u64 << 32 | frame.len() as u64;
    let frame: String = frame.iter().map(|b| format!("\\{b:02x}")).collect();
    wat::parse_str(format!(
        r#"(module
            (memory (export "memory") 2)
            (data (i32.const 4096) "{data}")
            (data (i32.const 65536) "{frame}")
            (func (export "scion_abi_version") (result i32) (i32.const {ABI_VERSION}))
            (func (export "scion_alloc") (param i32) (result i32) (i32.const 64))
            (func (export "scion_free") (param i32 i32))
            (func (export "scion_init") (param i32 i32) (result i64) (i64.const {packed}))
            (func (export "scion_dispatch_event") (param i32 i32) (result i64) (i64.const 0))
            (func (export "scion_advance_clock") (param i64) (result i64) (i64.const 0))
            (func (export "scion_on_viewport") (param i32 i32) (result i64) (i64.const 0)))"#
    ))
    .unwrap()
}

fn target() -> PatchTarget {
    PatchTarget {
        app_id: "com.example.app".into(),
        channel: "production".into(),
        min_native_version: "1.0.0".into(),
        issued_at: NOW,
        expires_at: EXPIRY,
    }
}

fn signed(version: &str) -> PatchManifest {
    sign_patch(&KEY, &target(), version, &wasm(version))
}

/// Version 1.0.0 of `com.example.app` on the production channel, 1 hour after `NOW`.
struct Device {
    dir: PathBuf,
    keys: TrustedKeys,
    app: AppIdentity,
    now: u64,
}

impl Device {
    fn new() -> Self {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("scion_attack_{}_{count}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bundle")).unwrap();
        Self {
            dir,
            keys: TrustedKeys::new(public(KEY)),
            app: AppIdentity::new("com.example.app", "production", "1.0.0"),
            now: NOW + 3600,
        }
    }

    fn manager(&self) -> OtaManager {
        OtaManager::new(self.dir.join("state"), self.keys.clone(), self.app.clone())
            .with_now(self.now)
    }

    /// Starts the app with whatever the bundle holds. Returns the version that runs, or why the
    /// built-in UI does.
    fn launch(&self) -> Result<String, OtaError> {
        let native = vec![MutationOp::PopRoute { animated: false }];
        match self.manager().boot_bundle(
            &self.dir.join("bundle"),
            Viewport::default(),
            Box::new(MockTextMeasurer::new()),
            |_| Ok(()),
            |_| native.clone(),
        ) {
            OtaBootOutcome::OtaActive { version, .. } => Ok(version),
            OtaBootOutcome::NativeFallback { ops, reason } => {
                assert_eq!(ops, native, "the built-in UI did not start");
                Err(reason)
            }
        }
    }

    /// The server delivers these files, and the app starts.
    fn receive(&self, manifest: &[u8], wasm: &[u8]) -> Result<String, OtaError> {
        fs::write(self.dir.join("bundle/patch-manifest.json"), manifest).unwrap();
        fs::write(self.dir.join("bundle/app.wasm"), wasm).unwrap();
        self.launch()
    }

    fn receive_signed(&self, manifest: &PatchManifest) -> Result<String, OtaError> {
        self.receive(&json(manifest), &wasm(&manifest.version))
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn json(manifest: &PatchManifest) -> Vec<u8> {
    serde_json::to_vec(manifest).unwrap()
}

fn is_downgrade(result: Result<String, OtaError>) -> bool {
    matches!(result, Err(OtaError::DowngradeRejected { .. }))
}

#[test]
fn a_genuine_patch_runs_on_every_start() {
    let device = Device::new();
    for _ in 0..3 {
        assert_eq!(device.receive_signed(&signed("1.0.1")), Ok("1.0.1".into()));
    }
}

// --- Who it is for ---

#[test]
fn a_patch_for_another_app_is_refused() {
    let mut other = target();
    other.app_id = "com.example.other".into();
    let manifest = sign_patch(&KEY, &other, "1.0.1", &wasm("1.0.1"));
    let result = Device::new().receive_signed(&manifest);
    assert!(
        matches!(result, Err(OtaError::WrongApp { .. })),
        "{result:?}"
    );
}

#[test]
fn a_patch_for_another_channel_is_refused() {
    let mut other = target();
    other.channel = "staging".into();
    let manifest = sign_patch(&KEY, &other, "1.0.1", &wasm("1.0.1"));
    let result = Device::new().receive_signed(&manifest);
    assert!(
        matches!(result, Err(OtaError::WrongChannel { .. })),
        "{result:?}"
    );
}

#[test]
fn a_patch_for_a_newer_native_app_is_refused() {
    let mut newer = target();
    for min in ["1.0.1", "2.0.0", "not a version"] {
        newer.min_native_version = min.into();
        let manifest = sign_patch(&KEY, &newer, "1.3.0", &wasm("1.3.0"));
        let result = Device::new().receive_signed(&manifest);
        assert!(
            matches!(result, Err(OtaError::NativeTooOld { .. })),
            "{min}: {result:?}"
        );
    }
}

#[test]
fn a_patch_for_another_abi_is_refused() {
    let mut manifest = signed("1.0.1");
    manifest.abi_version += 1;
    manifest.sign(&KEY);
    let result = Device::new().receive_signed(&manifest);
    assert!(
        matches!(result, Err(OtaError::AbiVersionMismatch { .. })),
        "{result:?}"
    );

    let mut manifest = signed("1.0.1");
    manifest.native_abi_fingerprint = sha256_hex(b"another host");
    manifest.sign(&KEY);
    let result = Device::new().receive_signed(&manifest);
    assert!(
        matches!(result, Err(OtaError::NativeAbiFingerprintMismatch { .. })),
        "{result:?}"
    );
}

#[test]
fn an_app_that_does_not_say_what_it_is_accepts_nothing() {
    for (app, channel, native) in [
        ("", "production", "1.0.0"),
        ("com.example.app", " ", "1.0.0"),
        ("com.example.app", "production", ""),
        ("com.example.app", "production", "unknown"),
    ] {
        let mut device = Device::new();
        device.app = AppIdentity::new(app, channel, native);
        let result = device.receive_signed(&signed("1.0.1"));
        assert!(
            matches!(result, Err(OtaError::InvalidIdentity(_))),
            "{result:?}"
        );
    }
}

// --- What is signed ---

#[test]
fn altering_any_field_is_detected() {
    let genuine = serde_json::to_value(signed("1.0.1")).unwrap();
    let fields = genuine.as_object().unwrap();
    assert_eq!(fields.len(), 13);
    for (name, value) in fields {
        let mut altered = genuine.clone();
        altered[name] = match value {
            Value::String(text) => {
                // Still well formed, whether it is hex, a version or a name.
                let mut text = text.clone().into_bytes();
                let last = text.last_mut().unwrap();
                *last = if *last == b'1' { b'2' } else { b'1' };
                String::from_utf8(text).unwrap().into()
            }
            number => (number.as_u64().unwrap() + 1).into(),
        };
        let result = Device::new().receive(altered.to_string().as_bytes(), &wasm("1.0.1"));
        let detected = match name.as_str() {
            "format" => matches!(result, Err(OtaError::UnsupportedFormat(3))),
            "key_id" => matches!(result, Err(OtaError::UnknownKey(_))),
            _ => result == Err(OtaError::InvalidSignature),
        };
        assert!(detected, "{name}: {result:?}");
    }
}

#[test]
fn a_field_that_is_not_signed_cannot_be_added() {
    let mut manifest = serde_json::to_value(signed("1.0.1")).unwrap();
    manifest["wasm_file"] = "../elsewhere.wasm".into();
    let result = Device::new().receive(manifest.to_string().as_bytes(), &wasm("1.0.1"));
    assert!(
        matches!(result, Err(OtaError::InvalidManifest(_))),
        "{result:?}"
    );
}

#[test]
fn text_cannot_move_from_one_signed_field_to_the_next() {
    let mut a = signed("1.0.1");
    (a.app_id, a.channel) = ("com.example.app".into(), "production".into());
    let mut b = a.clone();
    (b.app_id, b.channel) = ("com.example.appproduct".into(), "ion".into());
    assert_ne!(a.signing_message(), b.signing_message());
    // Nor with the separator that format 1 used.
    (a.app_id, a.channel) = ("x\ny".into(), "z".into());
    (b.app_id, b.channel) = ("x".into(), "y\nz".into());
    assert_ne!(a.signing_message(), b.signing_message());
}

#[test]
fn a_signature_over_the_message_without_its_domain_is_refused() {
    let mut manifest = signed("1.0.1");
    let message = manifest.signing_message();
    let domain = b"scion-ota-manifest-v2\0";
    assert!(message.starts_with(domain));
    manifest.ed25519_sig = sign_detached(&KEY, &message[domain.len()..]);
    assert_eq!(
        Device::new().receive_signed(&manifest),
        Err(OtaError::InvalidSignature)
    );
}

#[test]
fn a_format_1_patch_is_refused() {
    let (version, wasm) = ("1.0.1", wasm("1.0.1"));
    let (fingerprint, sha256) = (native_abi_fingerprint(), sha256_hex(&wasm));
    let message = format!("scion-ota-v1\n{version}\n{ABI_VERSION}\n{fingerprint}\n{sha256}\n");
    let signature = sign_detached(&KEY, message.as_bytes());
    let old = serde_json::json!({
        "version": version,
        "abi_version": ABI_VERSION,
        "native_abi_fingerprint": fingerprint,
        "sha256": sha256,
        "ed25519_sig": signature,
        "wasm_file": "app.wasm",
    });
    let device = Device::new();
    assert_eq!(
        device.receive(old.to_string().as_bytes(), &wasm),
        Err(OtaError::UnsupportedFormat(1))
    );
    // Its signature does not hold for a format 2 manifest with the same payload.
    let mut upgraded = signed(version);
    upgraded.ed25519_sig = signature;
    assert_eq!(
        device.receive_signed(&upgraded),
        Err(OtaError::InvalidSignature)
    );
}

// --- Payload ---

#[test]
fn a_payload_that_is_not_the_signed_one_is_refused() {
    let manifest = json(&signed("1.0.1"));
    let whole = wasm("1.0.1");
    for truncated in [0, 1, whole.len() / 2, whole.len() - 1] {
        let result = Device::new().receive(&manifest, &whole[..truncated]);
        assert!(
            matches!(result, Err(OtaError::SizeMismatch { .. })),
            "{result:?}"
        );
    }
    let result = Device::new().receive(&manifest, &[&whole[..], b"\0"].concat());
    assert!(
        matches!(result, Err(OtaError::SizeMismatch { .. })),
        "{result:?}"
    );
    let result = Device::new().receive(&manifest, &wasm("9.9.9"));
    assert!(
        matches!(result, Err(OtaError::HashMismatch { .. })),
        "{result:?}"
    );
}

#[test]
fn oversized_files_are_refused() {
    let device = Device::new();
    fs::write(
        device.dir.join("bundle/patch-manifest.json"),
        json(&signed("1.0.1")),
    )
    .unwrap();
    let payload = fs::File::create(device.dir.join("bundle/app.wasm")).unwrap();
    payload.set_len(MAX_PATCH_BYTES + 1).unwrap();
    assert_eq!(
        device.launch(),
        Err(OtaError::TooLarge {
            limit: MAX_PATCH_BYTES
        })
    );

    let manifest = [json(&signed("1.0.1")), vec![b' '; 16 * 1024]].concat();
    assert_eq!(
        device.receive(&manifest, &wasm("1.0.1")),
        Err(OtaError::TooLarge { limit: 16 * 1024 })
    );
}

// --- Downgrade and replay ---

#[test]
fn an_older_version_is_refused_after_a_restart() {
    let device = Device::new();
    device.receive_signed(&signed("1.0.5")).unwrap();
    // The newer one stays installed, so the attempt achieves nothing.
    assert_eq!(device.receive_signed(&signed("1.0.4")), Ok("1.0.5".into()));
    let installed = device.manager().install(&device.dir.join("bundle"));
    assert!(is_downgrade(installed));
    // Not even without an installed patch.
    device.manager().uninstall().unwrap();
    assert!(is_downgrade(device.launch()));
}

#[test]
fn the_same_version_with_other_bytes_is_refused() {
    let device = Device::new();
    device.receive_signed(&signed("1.0.5")).unwrap();
    device.manager().uninstall().unwrap();
    let other = wasm("other");
    let manifest = sign_patch(&KEY, &target(), "1.0.5", &other);
    assert!(is_downgrade(device.receive(&json(&manifest), &other)));
    // Build metadata does not make it another version.
    let manifest = sign_patch(&KEY, &target(), "1.0.5+2", &other);
    assert!(is_downgrade(device.receive(&json(&manifest), &other)));
    assert_eq!(device.receive_signed(&signed("1.0.5")), Ok("1.0.5".into()));
}

#[test]
fn a_patch_no_newer_than_the_native_app_is_refused() {
    let mut device = Device::new();
    assert!(is_downgrade(device.receive_signed(&signed("0.9.0"))));
    assert!(is_downgrade(device.receive_signed(&signed("1.0.0"))));
    // An app update retires the patch it contains.
    device.receive_signed(&signed("1.0.5")).unwrap();
    device.app = AppIdentity::new("com.example.app", "production", "1.1.0");
    assert!(is_downgrade(device.launch()));
}

#[test]
fn a_patch_for_another_major_version_is_refused() {
    let mut device = Device::new();
    for version in ["2.0.0", "18446744073709551615.0.0"] {
        let result = device.receive_signed(&signed(version));
        assert!(
            matches!(result, Err(OtaError::WrongMajorVersion { .. })),
            "{version}: {result:?}"
        );
    }
    assert!(
        is_downgrade(device.receive_signed(&signed("1.0.0.1"))),
        "four parts"
    );

    // So a version inflated by mistake, or by a thief, blocks updates until the next major version
    // of the app at most.
    device
        .receive_signed(&signed("1.18446744073709551615.0"))
        .unwrap();
    assert_eq!(
        device.receive_signed(&signed("1.0.6")),
        Ok("1.18446744073709551615.0".into())
    );
    device.app = AppIdentity::new("com.example.app", "production", "2.0.0");
    assert_eq!(device.receive_signed(&signed("2.0.1")), Ok("2.0.1".into()));
}

#[test]
fn a_staging_patch_does_not_block_production() {
    let mut device = Device::new();
    device.app = AppIdentity::new("com.example.app", "staging", "1.0.0");
    let staging = PatchTarget {
        channel: "staging".into(),
        ..target()
    };
    let staging = |version: &str| sign_patch(&KEY, &staging, version, &wasm(version));
    device.receive_signed(&staging("1.5.0")).unwrap();

    // The tester installs the production app over it.
    device.app = AppIdentity::new("com.example.app", "production", "1.0.0");
    assert_eq!(device.receive_signed(&signed("1.0.6")), Ok("1.0.6".into()));
    // Each channel keeps its own floor.
    device.app = AppIdentity::new("com.example.app", "staging", "1.0.0");
    device.receive_signed(&staging("1.4.0")).unwrap_err();
    let installed = device.manager().install(&device.dir.join("bundle"));
    assert!(
        matches!(installed, Err(OtaError::DowngradeRejected { .. })),
        "{installed:?}"
    );
    assert_eq!(device.receive_signed(&staging("1.5.1")), Ok("1.5.1".into()));
}

// --- Expiry and the clock ---

#[test]
fn an_expired_patch_is_refused_and_an_installed_one_stops() {
    let mut device = Device::new();
    device.now = EXPIRY;
    let result = device.receive_signed(&signed("1.0.1"));
    assert!(
        matches!(result, Err(OtaError::Expired { .. })),
        "{result:?}"
    );

    let mut device = Device::new();
    device.receive_signed(&signed("1.0.1")).unwrap();
    // The server withholds everything from here on.
    fs::remove_dir_all(device.dir.join("bundle")).unwrap();
    device.now = EXPIRY - 1;
    assert_eq!(device.launch(), Ok("1.0.1".into()));
    device.now = EXPIRY;
    let result = device.launch();
    assert!(
        matches!(result, Err(OtaError::Expired { .. })),
        "{result:?}"
    );
}

#[test]
fn moving_the_clock_back_does_not_revive_an_expired_patch() {
    let mut device = Device::new();
    device.receive_signed(&signed("1.0.1")).unwrap();
    device.now = EXPIRY;
    assert!(device.launch().is_err());
    for now in [0, NOW, EXPIRY - 1] {
        device.now = now;
        let result = device.launch();
        assert!(
            matches!(result, Err(OtaError::Expired { .. })),
            "{now}: {result:?}"
        );
    }
}

#[test]
fn a_new_native_app_recovers_from_a_clock_that_was_far_ahead() {
    let mut device = Device::new();
    let today = device.now;
    device.now = today + 80 * 365 * DAY;
    assert!(device.receive_signed(&signed("1.0.1")).is_err());
    device.now = today;
    let result = device.launch();
    assert!(
        matches!(result, Err(OtaError::Expired { .. })),
        "{result:?}"
    );

    device.app = AppIdentity::new("com.example.app", "production", "1.0.1");
    assert_eq!(device.receive_signed(&signed("1.0.2")), Ok("1.0.2".into()));
    // The same app again does not start the time afresh.
    device.now = EXPIRY;
    assert!(device.launch().is_err());
    device.now = today;
    assert!(device.launch().is_err());
}

#[test]
fn a_patch_from_the_future_or_valid_for_too_long_is_refused() {
    let sign = |issued_at, expires_at| {
        let target = PatchTarget {
            issued_at,
            expires_at,
            ..target()
        };
        sign_patch(&KEY, &target, "1.0.1", &wasm("1.0.1"))
    };
    let device = Device::new();
    let result = device.receive_signed(&sign(device.now + DAY + 1, device.now + 2 * DAY));
    assert!(
        matches!(result, Err(OtaError::NotYetValid { .. })),
        "{result:?}"
    );
    for expires_at in [0, NOW, NOW + 366 * DAY + 1, u64::MAX] {
        let result = device.receive_signed(&sign(NOW, expires_at));
        assert!(
            matches!(result, Err(OtaError::InvalidManifest(_))),
            "{expires_at}: {result:?}"
        );
    }
    // A clock a day behind the signer's is fine.
    let manifest = sign(device.now + DAY, device.now + 2 * DAY);
    assert_eq!(device.receive_signed(&manifest), Ok("1.0.1".into()));
}

// --- Keys ---

#[test]
fn a_patch_signed_by_an_unknown_key_is_refused() {
    let device = Device::new();
    let manifest = sign_patch(&NEXT_KEY, &target(), "1.0.1", &wasm("1.0.1"));
    assert_eq!(
        device.receive_signed(&manifest),
        Err(OtaError::UnknownKey(key_id(&public(NEXT_KEY))))
    );
    let mut manifest = manifest;
    manifest.key_id = key_id(&public(KEY));
    assert_eq!(
        device.receive_signed(&manifest),
        Err(OtaError::InvalidSignature)
    );
}

#[test]
fn a_key_is_rotated_without_losing_the_downgrade_floor() {
    let mut device = Device::new();
    device.receive_signed(&signed("1.0.5")).unwrap();

    let next = |version: &str| sign_patch(&NEXT_KEY, &target(), version, &wasm(version));
    device.keys = TrustedKeys::new(public(KEY)).with_key(public(NEXT_KEY));
    assert_eq!(device.receive_signed(&next("1.0.4")), Ok("1.0.5".into()));
    assert_eq!(device.receive_signed(&next("1.0.6")), Ok("1.0.6".into()));

    // The old key is dropped, not revoked: what it signed is still a floor.
    device.keys = TrustedKeys::new(public(NEXT_KEY));
    assert_eq!(device.launch(), Ok("1.0.6".into()));
    device.manager().uninstall().unwrap();
    assert!(is_downgrade(device.receive_signed(&next("1.0.4"))));
    let result = device.receive_signed(&signed("1.0.7"));
    assert!(matches!(result, Err(OtaError::UnknownKey(_))), "{result:?}");
}

#[test]
fn a_revoked_key_loses_its_patches_and_cannot_block_the_next_key() {
    let mut device = Device::new();
    // Signed by a thief, to outrank every later fix.
    device.receive_signed(&signed("1.999.0")).unwrap();

    // Listing the key as trusted too does not help it.
    device.keys = TrustedKeys::new(public(KEY))
        .with_key(public(NEXT_KEY))
        .with_revoked(public(KEY));
    let revoked = Err(OtaError::RevokedKey(key_id(&public(KEY))));
    assert_eq!(device.launch(), revoked, "installed");
    assert_eq!(device.receive_signed(&signed("1.999.1")), revoked, "new");

    let fix = sign_patch(&NEXT_KEY, &target(), "1.0.6", &wasm("1.0.6"));
    assert_eq!(device.receive_signed(&fix), Ok("1.0.6".into()));
}

// --- Storage and rollback ---

#[test]
fn a_damaged_state_file_is_replaced_from_its_copy() {
    let mut device = Device::new();
    device.receive_signed(&signed("1.0.5")).unwrap();
    let paths = [
        device.manager().state_path(),
        device.dir.join("state/ota_state_copy.lock"),
    ];
    let whole = fs::read(&paths[0]).unwrap();
    assert_eq!(fs::read(&paths[1]).unwrap_or_default(), whole, "the copy");
    let damaged = |at: usize| {
        let mut damaged = whole.clone();
        damaged[at] ^= 1;
        damaged
    };

    for path in &paths {
        for at in [0, whole.len() / 2, whole.len() - 1] {
            fs::write(path, damaged(at)).unwrap();
            let replay = device.receive_signed(&signed("1.0.4"));
            assert_eq!(
                replay,
                Ok("1.0.5".into()),
                "byte {at} of {}",
                path.display()
            );
            // The next save repairs it.
            device.now += 1;
            device.launch().unwrap();
            assert_eq!(fs::read(&paths[0]).unwrap(), fs::read(&paths[1]).unwrap());
        }
    }

    // With no copy intact, nothing says which patches are too old.
    for at in 0..whole.len() {
        for path in &paths {
            fs::write(path, damaged(at)).unwrap();
        }
        let result = device.launch();
        assert!(
            matches!(result, Err(OtaError::Io(_))),
            "byte {at}: {result:?}"
        );
    }
}

#[test]
fn an_older_state_copy_does_not_lower_the_floor() {
    for stale in ["ota_state.lock", "ota_state_copy.lock"] {
        let device = Device::new();
        let path = device.dir.join("state").join(stale);
        device.receive_signed(&signed("1.0.5")).unwrap();
        let old = fs::read(&path).unwrap();
        device.receive_signed(&signed("1.0.7")).unwrap();
        // Without an installed patch, only the state knows of 1.0.7.
        device.manager().uninstall().unwrap();
        fs::write(&path, old).unwrap();
        assert!(
            is_downgrade(device.receive_signed(&signed("1.0.6"))),
            "{stale}"
        );
    }
}

#[test]
fn an_installed_patch_counts_even_if_its_record_was_cut_short() {
    let device = Device::new();
    let paths =
        ["ota_state.lock", "ota_state_copy.lock"].map(|name| device.dir.join("state").join(name));
    device.receive_signed(&signed("1.0.5")).unwrap();
    let old = fs::read(&paths[0]).unwrap();
    device.receive_signed(&signed("1.0.7")).unwrap();
    for path in &paths {
        fs::write(path, &old).unwrap();
    }
    assert_eq!(device.receive_signed(&signed("1.0.6")), Ok("1.0.7".into()));
}

#[test]
fn a_damaged_installed_patch_does_not_run_and_is_replaced_by_a_good_one() {
    let device = Device::new();
    let installed = |file: &str| {
        let patch = fs::read_dir(device.dir.join("state/patches"))
            .unwrap()
            .next()
            .unwrap();
        patch.unwrap().path().join(file)
    };
    device.receive_signed(&signed("1.0.5")).unwrap();
    for path in [
        installed("app.wasm"),
        installed("patch-manifest.json"),
        device.dir.join("state/current"),
    ] {
        fs::remove_dir_all(device.dir.join("bundle")).unwrap();
        fs::write(&path, b"damaged").unwrap();
        assert!(device.launch().is_err(), "{}", path.display());
        fs::create_dir(device.dir.join("bundle")).unwrap();
        assert_eq!(device.receive_signed(&signed("1.0.5")), Ok("1.0.5".into()));
    }
}

#[test]
fn an_incomplete_download_leaves_the_installed_patch() {
    let device = Device::new();
    device.receive_signed(&signed("1.0.5")).unwrap();
    let (manifest, payload) = (json(&signed("1.0.6")), wasm("1.0.6"));
    for (manifest, payload) in [
        (&manifest[..manifest.len() / 2], &payload[..]),
        (&manifest[..], &payload[..payload.len() / 2]),
        (&[], &[]),
    ] {
        assert_eq!(device.receive(manifest, payload), Ok("1.0.5".into()));
    }
    for missing in ["app.wasm", "patch-manifest.json"] {
        device.receive(&manifest[..1], &payload).unwrap();
        fs::write(device.dir.join("bundle/patch-manifest.json"), &manifest).unwrap();
        fs::remove_file(device.dir.join("bundle").join(missing)).unwrap();
        assert_eq!(device.launch(), Ok("1.0.5".into()), "without {missing}");
    }
    assert_eq!(device.receive(&manifest, &payload), Ok("1.0.6".into()));
}

#[test]
fn a_patch_that_fails_to_start_rolls_back_to_the_built_in_ui() {
    let device = Device::new();
    device.receive_signed(&signed("1.0.5")).unwrap();
    let broken = b"\0asm\x01\0\0\0broken";
    let manifest = json(&sign_patch(&KEY, &target(), "1.0.6", broken));
    let result = device.receive(&manifest, broken);
    assert!(matches!(result, Err(OtaError::WasmTrap(_))), "{result:?}");
    // Not to 1.0.5, which would be a downgrade, and not into a loop.
    let result = device.receive_signed(&signed("1.0.5"));
    assert!(
        matches!(result, Err(OtaError::PreviousBootCrashed(_))),
        "{result:?}"
    );
    assert_eq!(device.receive_signed(&signed("1.0.7")), Ok("1.0.7".into()));
}

#[test]
fn an_uninstalled_patch_stays_away_once_its_bundle_is_gone() {
    let device = Device::new();
    device.receive_signed(&signed("1.0.5")).unwrap();
    device.manager().uninstall().unwrap();
    fs::remove_dir_all(device.dir.join("bundle")).unwrap();
    assert!(matches!(device.launch(), Err(OtaError::Io(_))));
    device.manager().uninstall().unwrap();
}
