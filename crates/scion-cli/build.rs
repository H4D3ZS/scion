//! Embeds the public API index that `scion api` answers from, and after it the native component index
//! of the `scion_native` tool.

use std::path::{Path, PathBuf};
use std::{env, fs};

#[allow(dead_code)] // The decoder is only used by the CLI.
#[path = "src/api_index.rs"]
mod api_index;
#[allow(dead_code)]
#[path = "src/context_index.rs"]
mod context_index;

fn main() -> Result<(), String> {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?);
    let out = PathBuf::from(env::var("OUT_DIR").map_err(|e| e.to_string())?).join("api-index.txt");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/api_index.rs");
    println!("cargo::rerun-if-changed=src/context_index.rs");
    let root = manifest.join("../..");
    let index = if api_index::is_framework_checkout(&root) {
        watch(&root);
        let api = api_index::encode(&api_index::build_index(&root)?, &api_index::build_capabilities(&root)?);
        let (tags, sites) = context_index::build_native(&root)?;
        api + &context_index::encode(&tags, &sites)
    } else {
        // A packaged crate has no sibling sources: `scripts/publish-crates.sh` puts the index in.
        let bundled = manifest.join("bundled/api-index.txt");
        println!("cargo::rerun-if-changed={}", bundled.display());
        fs::read_to_string(bundled).unwrap_or_default()
    };
    fs::write(&out, index).map_err(|e| format!("cannot write {}: {e}", out.display()))
}

/// Everything the index is read from.
fn watch(root: &Path) {
    let sources = fs::read_dir(root.join("crates")).into_iter().flatten().flatten().map(|e| e.path().join("src"));
    // The CLI's own sources are not part of the app API.
    let sources = sources.filter(|dir| dir.is_dir() && !dir.ends_with("scion-cli/src"));
    let files = [
        "ai/SKILL.md",
        "docs/MIGRATION.md",
        api_index::MOTION_DOC,
        api_index::ANDROID_MOUNTER,
        "crates/scion/Cargo.toml",
    ];
    for path in sources.chain(files.iter().map(|f| root.join(f))) {
        println!("cargo::rerun-if-changed={}", path.display());
    }
}
