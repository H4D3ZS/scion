//! Cross-platform integration and security tests for Phonycode (`iPhoneOS.sdk` import,
//! linker/`xcrun` shims, env synthesis), multi-provider `IosTargetProvider` discovery
//! (`usbmuxd` + `simctl` + mock TCP `vphoned`), `--release` / Guideline 2.5.2 guardrails,
//! and `scion mcp` iOS tool confinement.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use scion_cli::ios_deploy::{
    IosDeployCliOptions, format_targets_json, format_targets_table, parse_deploy_args,
    resolve_deploy_signing_policy, run_deploy_ios,
};
use scion_cli::mcp::McpServer;
use scion_cli::workspace::Workspace;
use scion_ios_deploy::{
    BoxFuture, DEFAULT_DEPLOYMENT_TARGET, DeployError, IosTarget, IosTargetCapabilities, IosTargetKind,
    IosTargetProvider, LaunchOptions, LaunchResult, LogLineCb, ProgressCb, SigningPolicy, VPhoneConfig,
    VPhoneProvider, VPhoneTransport, discover_from_providers, import_ios_sdk, materialize_shims,
    phonycode_build_env, select_target, validate_ios_sdk,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "scion_phonycode_test_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn create_synthetic_ios_sdk(root: &Path, version: &str, include_libsystem: bool) -> PathBuf {
    let sdk = root.join(format!("iPhoneOS{version}.sdk"));
    fs::create_dir_all(sdk.join("usr/lib")).unwrap();
    fs::create_dir_all(sdk.join("usr/include")).unwrap();
    fs::create_dir_all(sdk.join("System/Library/Frameworks/UIKit.framework")).unwrap();
    fs::write(
        sdk.join("SDKSettings.json"),
        format!(
            r#"{{
  "Version": "{version}",
  "CanonicalName": "iphoneos{version}",
  "DefaultDeploymentTarget": "15.0"
}}"#
        ),
    )
    .unwrap();
    if include_libsystem {
        fs::write(sdk.join("usr/lib/libSystem.tbd"), "--- !tapi-tbd\n").unwrap();
    }
    sdk
}

#[test]
fn synthetic_ios_sdk_import_shim_and_env_synthesis() {
    let tmp = temp_dir("sdk");
    let valid_sdk = create_synthetic_ios_sdk(&tmp, "18.2", true);
    let broken_sdk = create_synthetic_ios_sdk(&tmp, "18.1", false);
    let config_path = tmp.join("sdks.toml");

    // Missing libSystem.tbd stub must fail fast.
    let err = validate_ios_sdk(&broken_sdk).unwrap_err();
    assert!(
        err.to_string().contains("libSystem"),
        "expected missing libSystem diagnostic, got: {err}"
    );

    // Valid synthetic SDK imports cleanly and clamps deployment target up to the project floor.
    let imported = import_ios_sdk(&valid_sdk, &config_path).unwrap();
    assert_eq!(imported.version, "18.2");
    assert_eq!(imported.deployment_target, DEFAULT_DEPLOYMENT_TARGET);
    assert!(config_path.is_file());

    // Config stores only the external path (no SDK files copied alongside sdks.toml).
    assert!(!tmp.join("UIKit.framework").exists());
    let raw_toml = fs::read_to_string(&config_path).unwrap();
    assert!(raw_toml.contains("iPhoneOS18.2.sdk"));

    // Materialize host shims and synthesize Cargo cross-compilation env vars.
    let shim_dir = tmp.join("shims");
    let shims = materialize_shims(&imported, "/usr/bin/clang", "/usr/bin/ld64.lld", &shim_dir)
        .unwrap();
    assert!(shims.xcrun_path.is_file());
    assert!(shims.linker_path.is_file());

    #[cfg(unix)]
    {
        let out = std::process::Command::new(&shims.xcrun_path)
            .args(["--sdk", "iphoneos", "--show-sdk-path"])
            .output()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            imported.path.display().to_string()
        );

        let ver = std::process::Command::new(&shims.xcrun_path)
            .args(["--sdk", "iphoneos", "--show-sdk-version"])
            .output()
            .unwrap();
        assert!(ver.status.success());
        assert_eq!(String::from_utf8_lossy(&ver.stdout).trim(), "18.2");
    }

    let env = phonycode_build_env(&imported, &shims, "/usr/bin/clang", Some("/usr/bin"));
    assert_eq!(env.get("SDKROOT").map(String::as_str), Some(imported.path.to_str().unwrap()));
    assert_eq!(
        env.get("IPHONEOS_DEPLOYMENT_TARGET").map(String::as_str),
        Some(DEFAULT_DEPLOYMENT_TARGET)
    );
    assert_eq!(
        env.get("CARGO_TARGET_AARCH64_APPLE_IOS_LINKER").map(String::as_str),
        Some(shims.linker_path.to_str().unwrap())
    );
    assert_eq!(env.get("CC_aarch64_apple_ios").map(String::as_str), Some("/usr/bin/clang"));
    let cflags = env.get("CFLAGS_aarch64_apple_ios").unwrap();
    assert!(cflags.contains(&format!("-target arm64-apple-ios{DEFAULT_DEPLOYMENT_TARGET}")));
    assert!(cflags.contains("-isysroot"));
    assert!(env.get("PATH").unwrap().starts_with(shim_dir.to_str().unwrap()));

    let _ = fs::remove_dir_all(&tmp);
}

struct FakeProvider {
    name: &'static str,
    targets: Vec<IosTarget>,
}

impl IosTargetProvider for FakeProvider {
    fn provider_name(&self) -> &'static str {
        self.name
    }

    fn discover(&self) -> BoxFuture<'_, Result<Vec<IosTarget>, DeployError>> {
        let targets = self.targets.clone();
        Box::pin(async move { Ok(targets) })
    }

    fn install<'a>(
        &'a self,
        _target: &'a IosTarget,
        _app_or_ipa: &'a Path,
        _progress: ProgressCb,
    ) -> BoxFuture<'a, Result<(), DeployError>> {
        Box::pin(async { Ok(()) })
    }

    fn launch<'a>(
        &'a self,
        _target: &'a IosTarget,
        _opts: &'a LaunchOptions,
    ) -> BoxFuture<'a, Result<LaunchResult, DeployError>> {
        Box::pin(async {
            Err(DeployError::Device("fake provider does not launch".into()))
        })
    }

    fn uninstall<'a>(
        &'a self,
        _target: &'a IosTarget,
        _bundle_id: &'a str,
    ) -> BoxFuture<'a, Result<(), DeployError>> {
        Box::pin(async { Ok(()) })
    }

    fn screenshot<'a>(
        &'a self,
        _target: &'a IosTarget,
        _out_path: &'a Path,
    ) -> BoxFuture<'a, Result<PathBuf, DeployError>> {
        Box::pin(async {
            Err(DeployError::Device("fake provider does not screenshot".into()))
        })
    }

    fn stream_logs<'a>(
        &'a self,
        _target: &'a IosTarget,
        _bundle_id: Option<&'a str>,
        _pid: Option<u32>,
        _max_duration: Option<Duration>,
        _on_line: LogLineCb,
    ) -> BoxFuture<'a, Result<(), DeployError>> {
        Box::pin(async { Ok(()) })
    }
}

#[test]
fn multi_provider_aggregation_combines_usb_sim_and_live_mock_vphone() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        // Start a real local mock TCP vphoned answering `ping` / `device.info`.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut len_buf = [0u8; 4];
                if sock.read_exact(&mut len_buf).await.is_ok() {
                    let len = u32::from_be_bytes(len_buf) as usize;
                    let mut body = vec![0u8; len];
                    let _ = sock.read_exact(&mut body).await;
                    let resp = json!({
                        "ok": true,
                        "name": "vphone (iPhone Duo)",
                        "ios_version": "18.4",
                        "product_type": "iPhoneDuo1,1",
                        "state": "ready",
                        "foldable": true
                    })
                    .to_string();
                    let resp_bytes = resp.as_bytes();
                    let _ = sock.write_all(&(resp_bytes.len() as u32).to_be_bytes()).await;
                    let _ = sock.write_all(resp_bytes).await;
                }
            }
        });

        let vphone = VPhoneProvider::new(VPhoneConfig {
            transports: vec![VPhoneTransport::Tcp {
                addr: addr.to_string(),
            }],
            discovery_timeout: Duration::from_secs(2),
            launch_timeout: Duration::from_secs(5),
            ssh_fallback: None,
        });
        let fake_sim = FakeProvider {
            name: "xcode_sim",
            targets: vec![IosTarget {
                id: "SIM-IPHONE-16-PRO".to_string(),
                name: "Scion-iPhone16Pro".to_string(),
                kind: IosTargetKind::XcodeSimulator,
                ios_version: "18.2".to_string(),
                product_type: "iPhone16Pro".to_string(),
                state: "Shutdown".to_string(),
                transport_endpoint: "simctl:SIM-IPHONE-16-PRO".to_string(),
                capabilities: IosTargetCapabilities {
                    needs_p12_signing: false,
                    supports_screenshots: true,
                    supports_logs: true,
                    foldable: false,
                },
            }],
        };
        let fake_usb = FakeProvider {
            name: "usbmuxd",
            targets: vec![IosTarget {
                id: "00008020-DEV-PHONE".to_string(),
                name: "Dev-iPhone".to_string(),
                kind: IosTargetKind::PhysicalUsb,
                ios_version: "18.3".to_string(),
                product_type: "iPhone11,8".to_string(),
                state: "connected".to_string(),
                transport_endpoint: "usbmuxd:usb".to_string(),
                capabilities: IosTargetCapabilities {
                    needs_p12_signing: true,
                    supports_screenshots: false,
                    supports_logs: true,
                    foldable: false,
                },
            }],
        };

        let providers: [&dyn IosTargetProvider; 3] = [&fake_sim, &vphone, &fake_usb];
        let (targets, statuses) = discover_from_providers(&providers).await;
        let _ = server.await;

        assert_eq!(statuses.len(), 3);
        assert!(statuses.iter().all(|s| s.ok && s.count == 1));
        assert_eq!(targets.len(), 3);
        // Deterministic ordering: USB first, then vphone, then Shutdown simulator.
        assert_eq!(targets[0].kind, IosTargetKind::PhysicalUsb);
        assert_eq!(targets[1].kind, IosTargetKind::VPhone);
        assert!(targets[1].capabilities.foldable);
        assert_eq!(targets[2].kind, IosTargetKind::XcodeSimulator);

        // Selector resolution by kind, id, and name. One that is listed is still not one to choose.
        assert!(select_target(&targets, Some("vphone")).unwrap_err().to_string().starts_with("blocked: "));
        assert_eq!(select_target(&targets, Some("sim")).unwrap().id, "SIM-IPHONE-16-PRO");
        assert_eq!(select_target(&targets, Some("Dev-iPhone")).unwrap().id, "00008020-DEV-PHONE");

        // Table & JSON formatting mirror `scion devices --ios [--json]`.
        let table = format_targets_table(&targets);
        assert!(table.contains("KIND"));
        assert!(table.contains("usb"));
        assert!(table.contains("vphone"));
        assert!(table.contains("sim"));

        let json_out = format_targets_json(&targets).unwrap();
        let parsed: Value = serde_json::from_str(&json_out).unwrap();
        assert_eq!(parsed.as_array().unwrap().len(), 3);
        assert_eq!(parsed[1]["kind"], "v_phone");
        assert_eq!(parsed[1]["capabilities"]["foldable"], true);
    });
}

#[test]
fn guardrails_reject_a_virtual_target_adhoc_releases_and_wasmi_binaries() {
    let tmp = temp_dir("guardrails");
    let app = tmp.join("Guarded.app");
    fs::create_dir_all(&app).unwrap();
    fs::write(
        app.join("Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>CFBundleExecutable</key><string>Guarded</string>
    <key>CFBundleIdentifier</key><string>com.example.guarded</string>
</dict></plist>"#,
    )
    .unwrap();
    // Synthetic binary carrying a forbidden `wasmi::Engine` symbol.
    fs::write(app.join("Guarded"), b"\xCF\xFA\xED\xFE\0\0wasmi::Engine::new\0").unwrap();

    // 1. A virtual target is always refused.
    let vphone = IosTarget {
        id: "vphone:127.0.0.1:1339".to_string(),
        name: "vphone".to_string(),
        kind: IosTargetKind::VPhone,
        ios_version: "18.4".to_string(),
        product_type: "iPhone16".to_string(),
        state: "ready".to_string(),
        transport_endpoint: "tcp:127.0.0.1:1339".to_string(),
        capabilities: IosTargetCapabilities {
            needs_p12_signing: false,
            supports_screenshots: true,
            supports_logs: true,
            foldable: false,
        },
    };
    let mut release_opts = parse_deploy_args(&[
        "--ios".to_string(),
        "--release".to_string(),
        "--p12".to_string(),
        "/tmp/fake.p12".to_string(),
        "--profile".to_string(),
        "/tmp/fake.mobileprovision".to_string(),
    ])
    .unwrap();
    assert!(resolve_deploy_signing_policy(Some(&vphone), &release_opts).is_err());

    // 2. `--release` without `.p12` + `.mobileprovision` is refused (never falls back to ad-hoc).
    release_opts.p12_path = None;
    release_opts.profile_path = None;
    assert!(resolve_deploy_signing_policy(None, &release_opts).is_err());

    // 3. A dev build is signed ad hoc, and still not for a virtual target.
    let mut dev_opts = parse_deploy_args(&["--ios".to_string()]).unwrap();
    dev_opts.p12_path = None;
    dev_opts.profile_path = None;
    assert_eq!(resolve_deploy_signing_policy(None, &dev_opts).unwrap(), Some(SigningPolicy::AdHocDevOnly));
    assert!(resolve_deploy_signing_policy(Some(&vphone), &dev_opts).is_err());

    // 4. Even with `--sign-only --no-sign --release`, Guideline 2.5.2 rejects `wasmi` binaries.
    let opts = IosDeployCliOptions {
        app_path: Some(app),
        package: None,
        features: None,
        p12_path: None,
        p12_password: None,
        profile_path: None,
        bundle_id: None,
        udid: None,
        target: None,
        release: true,
        phonycode: false,
        min_ios: None,
        out_ipa: None,
        install_profile: false,
        sign_only: true,
        no_sign: true,
        no_install: true,
        launch: false,
        logs: false,
        timeout_secs: None,
        stop_on: None,
        launch_args: Vec::new(),
        launch_env: Vec::new(),
        json: true,
    };
    let audit_err = run_deploy_ios(&opts).unwrap_err();
    assert!(
        audit_err.contains("2.5.2") || audit_err.contains("wasmi"),
        "expected App Store 2.5.2 audit rejection, got: {audit_err}"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn mcp_ios_tools_enforce_read_only_confinement_and_secret_hygiene() {
    let root = temp_dir("mcp_root");
    let outside = temp_dir("mcp_outside");
    fs::write(outside.join("secret.p12"), b"not-a-real-p12").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.join("secret.p12"), root.join("escape.p12")).unwrap();

    // 1. Read-only workspace: `tools/list`, `scion_ios_devices`, `scion_ios_doctor` work;
    //    `scion_ios_deploy` is strictly refused.
    let ro_ws = Workspace::open(&root, true).unwrap();
    let mut ro_server = McpServer::new_hello_lippie().with_workspace(ro_ws);

    let list = ro_server
        .handle_request(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .unwrap();
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"scion_ios_devices"));
    assert!(names.contains(&"scion_ios_doctor"));
    // A tool the server would refuse is not advertised: the list is in every request an agent makes.
    assert!(!names.contains(&"scion_ios_deploy") && !names.contains(&"patch_apply"), "{names:?}");

    let doctor = ro_server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": "scion_ios_doctor", "arguments": {} }
        }))
        .unwrap();
    assert_eq!(doctor["result"]["isError"], false);
    assert!(doctor["result"]["structuredContent"]["toolchain"].is_object());

    let deploy_ro = ro_server
        .handle_request(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "scion_ios_deploy",
                "arguments": { "package": "hello-lippie", "sign_only": true }
            }
        }))
        .unwrap();
    assert_eq!(deploy_ro["result"]["isError"], true);
    assert!(
        deploy_ro["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("read-only")
    );

    // 2. Writable workspace: path traversal, absolute paths, symlinks, raw passwords, and bad
    //    package names are all rejected before any signing or build command runs.
    let rw_ws = Workspace::open(&root, false).unwrap();
    let mut rw_server = McpServer::new_hello_lippie().with_workspace(rw_ws);

    let rejected_cases = [
        (
            "raw password in args",
            json!({ "package": "hello-lippie", "p12_password": "secret" }),
            "p12_password",
        ),
        (
            "parent traversal app_path",
            json!({ "app_path": "../outside.app", "sign_only": true }),
            "..",
        ),
        (
            "absolute p12_path",
            json!({ "package": "hello-lippie", "p12_path": "/etc/passwd", "sign_only": true }),
            "absolute",
        ),
        (
            "absolute out_ipa",
            json!({ "package": "hello-lippie", "out_ipa": "/tmp/evil.ipa", "sign_only": true }),
            "absolute",
        ),
        (
            "flag-like package name",
            json!({ "package": "--release", "sign_only": true }),
            "invalid Cargo package name",
        ),
        (
            "shell metachar package name",
            json!({ "package": "app;rm", "sign_only": true }),
            "invalid Cargo package name",
        ),
    ];

    for (label, arguments, expected_sub) in rejected_cases {
        let resp = rw_server
            .handle_request(&json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "tools/call",
                "params": { "name": "scion_ios_deploy", "arguments": arguments }
            }))
            .unwrap();
        assert_eq!(resp["result"]["isError"], true, "case '{label}' must fail");
        let msg = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            msg.contains(expected_sub),
            "case '{label}': expected '{expected_sub}' in '{msg}'"
        );
    }

    #[cfg(unix)]
    {
        let symlink_resp = rw_server
            .handle_request(&json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "tools/call",
                "params": {
                    "name": "scion_ios_deploy",
                    "arguments": {
                        "package": "hello-lippie",
                        "p12_path": "escape.p12",
                        "sign_only": true
                    }
                }
            }))
            .unwrap();
        assert_eq!(symlink_resp["result"]["isError"], true);
        assert!(
            symlink_resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("escapes")
        );
    }

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&outside);
}

/// Runs `scion phonycode <args>` with no tool on `PATH` and an empty home.
fn phonycode_without_tools(home: &Path, args: &[&str]) -> std::process::Output {
    let empty = home.join("empty");
    fs::create_dir_all(&empty).unwrap();
    std::process::Command::new(env!("CARGO_BIN_EXE_scion"))
        .arg("phonycode")
        .args(args)
        .env("PATH", &empty)
        .env("HOME", home)
        .env("SCION_HOME", home.join(".scion"))
        .env_remove(scion_ios_deploy::SDKS_CONFIG_ENV)
        .output()
        .unwrap()
}

/// It exited 0 with nothing signed and no `.ipa` written: signing and packaging both skip a file.
#[test]
fn a_ready_made_ipa_is_refused_and_never_passed_over() {
    let tmp = temp_dir("ready_made");
    let ipa = tmp.join("X.ipa");
    fs::write(&ipa, b"PK").unwrap();
    let (ipa, out) = (ipa.display().to_string(), tmp.join("Y.ipa"));
    let written = out.display().to_string();
    // Off a Mac no build starts, whatever it is given.
    let state = if cfg!(target_os = "macos") { "unsupported" } else { "blocked" };
    for signing in [&["--p12", "k.p12", "--profile", "p.mobileprovision"][..], &["--no-sign"], &[]] {
        let args = [&["build", "--app", &ipa, "--out", &written, "--json"][..], signing].concat();
        let run = phonycode_without_tools(&tmp, &args);
        assert!(!run.status.success(), "{signing:?}");
        let said: Value = serde_json::from_slice(&run.stdout).unwrap();
        assert_eq!((&said["state"], &said["signed"]), (&json!(state), &json!(false)), "{said}");
        assert!(String::from_utf8_lossy(&run.stderr).contains(state));
        assert!(!out.exists());
    }

    let missing = phonycode_without_tools(&tmp, &["build", "--app", "/nowhere/X.app"]);
    assert!(!missing.status.success());

    // `run` installs a signed archive as it is, but does not take a certificate and ignore it.
    let run = phonycode_without_tools(&tmp, &["run", "--app", &ipa, "--p12", "k.p12", "--profile", "p.mobileprovision"]);
    assert!(!run.status.success());
    assert!(String::from_utf8_lossy(&run.stderr).contains("unsupported"));
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn a_doctor_without_a_toolchain_fails_and_names_the_fix() {
    let tmp = temp_dir("doctor");
    for args in [&["doctor"][..], &["doctor", "--json"]] {
        let run = phonycode_without_tools(&tmp, args);
        assert!(!run.status.success(), "{args:?} exited 0 with nothing installed");
        let said = String::from_utf8_lossy(&run.stderr);
        assert!(said.contains("blocked"), "{said}");
        let fix = if cfg!(target_os = "macos") { "rustup target add aarch64-apple-ios" } else { "Build on a Mac" };
        assert!(said.contains(fix), "{said}");
        if args.len() == 2 {
            let report: Value = serde_json::from_slice(&run.stdout).unwrap();
            assert_eq!((&report["state"], &report["ok"]), (&json!("blocked"), &json!(false)), "{report}");
            assert!(report["toolchain"].is_object());
        }
    }
    let _ = fs::remove_dir_all(&tmp);
}
