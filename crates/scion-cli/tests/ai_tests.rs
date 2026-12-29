//! `scion ai init` sets up nothing and says so, and every command refuses the on-device engine it does not have.

use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use scion_cli::ai::{AiBackend, ai_test_cargo_args, init_refusal};

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("scion_ai_{tag}_{nanos}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// It wrote a manifest naming archives nobody has published, and an entitlement that a store build is then
/// signed for, and exited 0. For every backend it now exits with an error, says why, and writes nothing.
#[test]
fn ai_init_writes_nothing_and_says_why_for_every_backend() {
    let dir = temp_dir("init");
    // What an app may have already: it is left as it is.
    let entitlements = "<plist version=\"1.0\">\n<dict>\n</dict>\n</plist>\n";
    std::fs::write(dir.join("Entitlements.plist"), entitlements).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_scion")).args(["ai", "init"]).arg(&dir).args(args).output().unwrap();
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    };
    for (backend, why) in [
        ("remote", "needs no setup"),
        ("hybrid", "needs no setup"),
        ("apple-fm", "is unsupported: Apple's on-device model has no Swift adapter yet"),
        ("llama", "is unsupported: there is no binding to llama.cpp"),
        ("candle", "is unsupported: there is no candle engine"),
    ] {
        let (passed, said) = run(&["--backend", backend]);
        assert!(!passed, "{backend} is reported as set up: {said}");
        assert!(said.contains("unsupported. There is nothing to set up, and nothing was written"), "{backend}: {said}");
        assert!(said.contains(&format!("{backend:<9} {why}")), "{backend}: {said}");
    }
    // Without a backend, all five.
    let (passed, said) = run(&[]);
    assert!(!passed && ["remote", "hybrid", "apple-fm", "llama", "candle"].iter().all(|name| said.contains(name)), "{said}");
    assert!(said.contains("increased-memory-limit"), "an earlier run may have left it: {said}");
    // A backend that does not exist is still told apart from one that has nothing to set up.
    let (passed, said) = run(&["--backend", "bogus"]);
    assert!(!passed && said.contains("invalid --backend"), "{said}");

    let left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, ["Entitlements.plist"], "nothing is written");
    assert_eq!(std::fs::read_to_string(dir.join("Entitlements.plist")).unwrap(), entitlements);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_backend_is_known_by_its_name() {
    assert_eq!(AiBackend::parse("remote"), Some(AiBackend::Remote));
    assert_eq!(AiBackend::parse("apple-fm"), Some(AiBackend::AppleFm));
    assert_eq!(AiBackend::parse("bogus"), None);
    for backend in [AiBackend::Remote, AiBackend::Hybrid, AiBackend::AppleFm, AiBackend::Llama, AiBackend::Candle] {
        assert_eq!(AiBackend::parse(backend.name()), Some(backend));
        assert!(init_refusal(Some(backend)).contains(backend.nothing_to_set_up()));
    }
}

/// The flag turned on a feature that is an empty list, so an app was shipped without a model and with exit 0.
#[test]
fn a_local_model_is_refused_before_anything_is_built() {
    let dir = temp_dir("local");
    for (args, command) in [
        (&["ship", "--platform", "ios", "--ad-hoc", "--dry-run", "--with-local-ai"][..], "scion ship"),
        (&["ship", "--stage", "production", "--platform", "android", "--with-local-ai"], "scion ship"),
        (&["build", "--release", "--platform", "android", "--with-local-ai"], "scion build"),
        (&["build", "--ios", "--package", "x", "--with-local-ai"], "scion build"),
        (&["ai", "test", "--with-local-ai"], "scion ai test"),
        (&["ai", "test", "--backend", "llama", "--", "--nocapture"], "scion ai test"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_scion")).args(args).current_dir(&dir).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(!out.status.success() && out.stdout.is_empty(), "{args:?} is reported as done: {said}");
        assert!(said.contains(&format!("{command}: unsupported.")), "{args:?}: {said}");
        assert!(said.contains("nothing was built") && said.contains("RemoteOpenAiEngine"), "why, and what there is instead: {said}");
        assert!(!said.contains("unknown option"), "{said}");
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ai_test_runs_the_projects_tests_and_adds_no_feature() {
    let app = std::path::Path::new("/no/such/app");
    let framework = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let cargo_in = |root: &std::path::Path, line: &str| {
        let args: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        ai_test_cargo_args(root, &args).join(" ")
    };
    let cargo = |line: &str| cargo_in(app, line);
    assert_eq!(cargo_in(framework, ""), "test -p scion-ai");
    assert_eq!(cargo(""), "test");
    assert_eq!(cargo("--backend hybrid"), "test");
    // `--model <file.gguf>` was accepted and read nowhere: the suffix of its value turned the feature
    // on, and the path went to no one. It is gone, so `scion ai test` refuses it.
    assert_eq!(cargo("--model qwen.Q4_K_M.gguf"), "test");
    let refused = ["ai".to_string(), "test".to_string(), "--model".to_string(), "qwen.gguf".to_string()];
    assert!(scion_cli::help::operands(&refused).unwrap_err().starts_with("unknown option '--model'"));
    assert_eq!(
        cargo("--package my-app -- --nocapture"),
        "test -p my-app -- --nocapture"
    );
}
