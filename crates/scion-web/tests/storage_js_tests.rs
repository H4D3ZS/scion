//! Runs the shell's `storage.js` in Node against the table that `scion-platform` tests its side with.

use std::path::Path;
use std::process::Command;

#[test]
fn the_browser_keeps_files_as_the_table_says() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = Command::new("node")
        .arg(here.join("tests/storage_contract.mjs"))
        .arg(here.join("src/storage.js"))
        .arg(here.join("../scion-platform/tests/host_storage.json"))
        .output();
    let Ok(out) = out else {
        assert!(std::env::var_os("SCION_REQUIRE_NODE").is_none(), "SCION_REQUIRE_NODE is set and there is no node");
        eprintln!("skipping the storage.js test: no node found (SCION_REQUIRE_NODE=1 makes this a failure)");
        return;
    };
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("STORAGE_OK"), "{said}");
}
