//! Tests for `scion ai init` plugin manifest generation + entitlements merging.

use std::time::{SystemTime, UNIX_EPOCH};

use scion_cli::ai::{
    AiBackend, INCREASED_MEMORY_LIMIT_KEY, ai_test_cargo_args, apply_ai_init,
    generate_ai_plugin_toml, merge_increased_memory_entitlement,
};

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("scion_ai_{tag}_{nanos}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn ai_init_writes_plugin_manifest_and_entitlements() {
    let dir = temp_dir("init");
    let written = apply_ai_init(&dir, AiBackend::Hybrid).expect("ai init");
    assert_eq!(written.len(), 2);

    let plugin = std::fs::read_to_string(dir.join("scion-plugin.toml")).unwrap();
    assert!(plugin.contains("[ai]"));
    assert!(plugin.contains("backend = \"hybrid\""));
    assert!(plugin.contains("ScionAppleFM.xcframework"));
    assert!(plugin.contains("libllama.a"));
    assert!(plugin.contains("ggml-metal.metallib"));
    assert!(plugin.contains("libggml-vulkan.so"));
    assert!(plugin.contains("https://"));
    assert!(plugin.contains("sha256"));
    // No plaintext http:// (https-only supply chain).
    assert!(!plugin.contains("\"http://"));

    let plist = std::fs::read_to_string(dir.join("Entitlements.plist")).unwrap();
    assert!(plist.contains(INCREASED_MEMORY_LIMIT_KEY));
    assert!(plist.contains("<true/>"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn entitlement_merge_is_idempotent() {
    let base = "<plist version=\"1.0\">\n<dict>\n</dict>\n</plist>\n";
    let once = merge_increased_memory_entitlement(base);
    assert_eq!(once.matches(INCREASED_MEMORY_LIMIT_KEY).count(), 1);
    let twice = merge_increased_memory_entitlement(&once);
    assert_eq!(
        twice.matches(INCREASED_MEMORY_LIMIT_KEY).count(),
        1,
        "merging again does not duplicate the key"
    );
    assert_eq!(once, twice);
}

#[test]
fn backend_variants_select_expected_archives() {
    assert_eq!(AiBackend::parse("remote"), Some(AiBackend::Remote));
    assert_eq!(AiBackend::parse("apple-fm"), Some(AiBackend::AppleFm));
    assert_eq!(AiBackend::parse("bogus"), None);

    // Remote needs no native archive; llama needs the libllama archives.
    let remote = generate_ai_plugin_toml(AiBackend::Remote);
    assert!(!remote.contains("libllama"));
    let llama = generate_ai_plugin_toml(AiBackend::Llama);
    assert!(llama.contains("libllama-ios"));
    assert!(llama.contains("libllama-android"));
    assert!(!llama.contains("ScionAppleFM"), "llama-only omits the Apple FM shim");
}

#[test]
fn ai_test_adds_local_llama_only_when_gguf_inference_is_requested() {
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
    for request in ["--with-local-ai", "--backend llama", "--model qwen.Q4_K_M.gguf"] {
        assert_eq!(cargo(request), "test --features local-llama", "{request}");
    }
    assert_eq!(
        cargo("--package my-app --with-local-ai -- --nocapture"),
        "test -p my-app --features local-llama -- --nocapture"
    );
}
