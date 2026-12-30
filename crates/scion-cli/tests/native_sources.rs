//! SCION004 and SCION005 let the native half of a plugin be where a plugin keeps it, and refuse native code
//! everywhere else. The place is `native/ios/` or `native/android/` of a crate whose `scion-plugin.toml`,
//! beside its `Cargo.toml`, names that phone under `[plugin] native`.

use std::fs;
use std::path::PathBuf;

use scion_cli::check::run_check;

struct Project(PathBuf);

impl Project {
    /// An app with one plugin and one ordinary crate.
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("scion-native-sources-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let project = Self(dir);
        project.write("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nscion = \"0.1\"\n");
        project.write("src/lib.rs", "");
        project.write("plugins/pay/Cargo.toml", "[package]\nname = \"pay\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        project.write("plugins/pay/scion-plugin.toml", "[plugin]\nname = \"pay\"\nnative = [\"ios\", \"android\"]\n");
        project.write("crates/shop/Cargo.toml", "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        project
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Which of SCION003 to SCION005 `path` is refused by, with nothing else in the project changed.
    fn refused(&self, path: &str) -> Option<String> {
        self.write(path, "");
        let report = run_check(&self.0, false);
        fs::remove_file(self.0.join(path)).unwrap();
        let codes = ["SCION003", "SCION004", "SCION005"];
        let mut found = report.diagnostics.into_iter().filter(|found| codes.contains(&found.code.as_str()));
        let first = found.next().map(|found| {
            assert!(path.starts_with(&found.file.replace('\\', "/")), "{found:?} is not about {path}");
            found.code
        });
        assert!(found.next().is_none(), "one file, one finding");
        first
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_plugin_keeps_its_native_half_in_its_own_two_directories() {
    let project = Project::new("allowed");
    for path in [
        "plugins/pay/native/ios/PayPlugin.swift",
        "plugins/pay/native/ios/PayPlugin.m",
        "plugins/pay/native/ios/PayPlugin.mm",
        "plugins/pay/native/ios/PayPlugin.h",
        "plugins/pay/native/ios/extensions/widget/Widget.swift",
        "plugins/pay/native/android/PayPlugin.kt",
        "plugins/pay/native/android/dev/scion/pay/PayPlugin.java",
    ] {
        assert_eq!(project.refused(path), None, "{path}");
    }
}

#[test]
fn native_code_anywhere_else_is_refused_as_before() {
    let project = Project::new("refused");
    for path in [
        // No crate here says that it is a plugin.
        "Bad.swift",
        "src/Bad.kt",
        "native/ios/Bad.swift",
        "crates/shop/native/ios/Bad.swift",
        "crates/shop/native/android/Bad.kt",
        // A plugin, and not the place.
        "plugins/pay/src/Bad.swift",
        "plugins/pay/native/Bad.swift",
        "plugins/pay/native/web/Bad.swift",
        "plugins/pay/adapters/ios/Bad.swift",
        // The language of the other phone.
        "plugins/pay/native/ios/Bad.kt",
        "plugins/pay/native/android/Bad.swift",
        "plugins/pay/native/android/Bad.java.kts",
        // The marker belongs beside the `Cargo.toml`, not above or below it.
        "plugins/native/ios/Bad.swift",
        "plugins/pay/examples/native/ios/Bad.swift",
        "crates/shop/src/Bad.java",
    ] {
        assert_eq!(project.refused(path).as_deref(), Some("SCION005"), "{path}");
    }
    // A build of its own stays out, in the plugin's directories too.
    for path in ["plugins/pay/native/ios/Package.swift", "plugins/pay/native/android/build.gradle.kts", "build.gradle"] {
        assert_eq!(project.refused(path).as_deref(), Some("SCION004"), "{path}");
    }
    // A manifest without a crate is no plugin.
    project.write("vendor/pay/scion-plugin.toml", "[plugin]\nname = \"pay\"\nnative = [\"ios\"]\n");
    assert_eq!(project.refused("vendor/pay/native/ios/Bad.swift").as_deref(), Some("SCION005"));

    // Last, because the folder stays.
    assert_eq!(project.refused("plugins/pay/native/ios/Pay.xcodeproj/project.pbxproj").as_deref(), Some("SCION003"));
}

/// The file is not the key. What opens the two directories is a plugin saying which phones it has a native
/// half for.
#[test]
fn a_manifest_that_names_no_native_half_opens_nothing() {
    let project = Project::new("marker");
    let crate_manifest = "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    // An HTTP plugin, as `scion plugin add` writes one.
    project.write("plugins/http/Cargo.toml", crate_manifest);
    project.write("plugins/http/scion-plugin.toml", "[plugin]\nname = \"http\"\nversion = \"0.1.0\"\n\n[android]\npermissions = []\n");
    // A plugin for one phone.
    project.write("plugins/apple/Cargo.toml", crate_manifest);
    project.write("plugins/apple/scion-plugin.toml", "[plugin]\nname = \"apple\"\nnative = [\"ios\"]\n");
    // What `scion ai init` writes into an app: there is no `[plugin]` in it.
    project.write("scion-plugin.toml", "[ai]\nbackend = \"hybrid\"\nincreased_memory_limit = true\n");
    // A manifest that cannot be read is no permission either.
    project.write("plugins/broken/Cargo.toml", crate_manifest);
    project.write("plugins/broken/scion-plugin.toml", "native = [\"ios\"\n");

    for path in [
        "plugins/http/native/ios/Bad.swift",
        "plugins/http/native/android/Bad.kt",
        "plugins/apple/native/android/Bad.java",
        "native/ios/Bad.swift",
        "native/android/Bad.kt",
        "plugins/broken/native/ios/Bad.swift",
    ] {
        assert_eq!(project.refused(path).as_deref(), Some("SCION005"), "{path}");
    }
    assert_eq!(project.refused("plugins/apple/native/ios/Good.swift"), None);
}
