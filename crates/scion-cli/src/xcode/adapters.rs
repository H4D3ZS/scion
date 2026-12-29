//! The iOS halves of an app's plugins. No Scion build compiles one: the way in is an `.xcframework` that the
//! plugin's manifest pins, which a build with Xcode links.
//!
//! So a half that is there as source alone is refused by name before anything is built, as an Android adapter
//! is that cannot be compiled (`android_adapters`). Left out, it would only show on a phone, as a plugin that
//! is blocked.

use std::fs;
use std::path::{Path, PathBuf};

use crate::android_adapters::{Archives, BUILT_IN};
use crate::plugin::{app_plugin_crates, has_native_half};

/// Looks at the iOS adapters of `package` and runs no tool. Returns what a developer should know about the
/// plugins that bring nothing to this build, or says which adapter it cannot have.
pub(crate) fn find(project_root: &Path, package: &str, archives: Archives) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    for (dir, plugin) in app_plugin_crates(project_root, package)? {
        // What SCION005 asks. Both hosts bring the native half of the built-in one.
        if !has_native_half(&dir, "ios") || plugin.name == BUILT_IN {
            continue;
        }
        let half = dir.join("native/ios");
        let sources = sources(&half)?;
        match (&plugin.ios.xcframework_url, sources.adapter.first()) {
            // Any source is that of the archive it pins.
            (Some(_), _) if archives == Archives::Linked => {}
            (Some(_), _) => notes.push(format!(
                "{}: its pinned .xcframework is not in this build, which has no Xcode; `scion ship --stage` links it",
                plugin.name
            )),
            (None, Some(file)) => {
                let at = half.strip_prefix(project_root).unwrap_or(&half).display();
                let language = if file.extension().is_some_and(|ext| ext == "swift") { "Swift" } else { "C or Objective-C" };
                return Err(format!(
                    "unsupported: the iOS adapter of {} in {at} is {language} ({}), and no Scion build compiles an \
                     iOS adapter. Build it into an .xcframework and pin that in scion-plugin.toml (`xcframework_url`, \
                     `xcframework_sha256`), which `scion ship --stage` links with Xcode, or take it out of native/ios/",
                    plugin.name,
                    file.file_name().unwrap_or_default().to_string_lossy()
                ));
            }
            // An app that has extensions there is no plugin without an adapter.
            (None, None) if sources.has_extensions => {}
            (None, None) => notes.push(format!(
                "{}: it has no iOS adapter in native/ios/, so every method of it is blocked on iOS",
                plugin.name
            )),
        }
    }
    Ok(notes)
}

#[derive(Default)]
struct Sources {
    /// The files of an adapter, sorted.
    adapter: Vec<PathBuf>,
    /// Whether there are app extensions beside it, which are targets of their own (`xcode::extension`).
    has_extensions: bool,
}

fn sources(half: &Path) -> Result<Sources, String> {
    let extensions = half.join("extensions");
    let mut found = Sources { has_extensions: extensions.is_dir(), ..Sources::default() };
    let mut pending = vec![half.to_path_buf()];
    while let Some(at) = pending.pop() {
        let entries = match fs::read_dir(&at) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("cannot read {}: {e}", at.display())),
        };
        for entry in entries {
            let path = entry.map_err(|e| format!("cannot read {}: {e}", at.display()))?.path();
            if path == extensions {
                continue;
            }
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ["swift", "m", "mm", "c", "cc", "cpp"].iter().any(|own| ext == *own)) {
                found.adapter.push(path);
            }
        }
    }
    found.adapter.sort();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::TempDirGuard;

    struct App(TempDirGuard);

    impl App {
        /// An app with the plugin `name`, whose manifest ends in `manifest`.
        fn new(name: &str, manifest: &str) -> Self {
            let app = Self(TempDirGuard::new("ios_adapters").unwrap());
            app.write("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
            app.write("src/lib.rs", "");
            app.write("plugins/pay/Cargo.toml", &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"));
            app.write("plugins/pay/scion-plugin.toml", &format!("[plugin]\nname = \"{name}\"\n{manifest}\n"));
            app
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn find(&self, archives: Archives) -> Result<Vec<String>, String> {
            find(self.0.path(), "app", archives)
        }
    }

    const PAY: &str = "scion-plugin-pay";
    const BOTH: [Archives; 2] = [Archives::LeftOut, Archives::Linked];

    #[test]
    fn an_adapter_that_no_build_compiles_is_refused_by_name() {
        for (file, language) in [("PayPlugin.swift", "Swift"), ("deep/PayPlugin.m", "C or Objective-C"), ("Pay.mm", "C or Objective-C")] {
            let app = App::new(PAY, "native = [\"ios\"]");
            app.write(&format!("plugins/pay/native/ios/{file}"), "");
            for archives in BOTH {
                let error = app.find(archives).unwrap_err();
                assert!(error.starts_with("unsupported: the iOS adapter of scion-plugin-pay in plugins/pay/native/ios is "), "{error}");
                let name = file.rsplit('/').next().unwrap();
                assert!(error.contains(&format!("is {language} ({name})")) && error.contains("xcframework_sha256"), "{error}");
            }
        }
    }

    #[test]
    fn a_plugin_that_brings_nothing_is_named() {
        let nothing = App::new(PAY, "native = [\"ios\"]");
        for archives in BOTH {
            let said = nothing.find(archives).unwrap();
            assert!(said.len() == 1 && said[0].contains("scion-plugin-pay: it has no iOS adapter"), "{said:?}");
        }
        // The documented way: the archive is the adapter, and only Xcode links it.
        let pinned = format!("native = [\"ios\"]\n[ios]\nxcframework_url = \"https://pay.dev/Pay.zip\"\nxcframework_sha256 = \"{}\"", "a".repeat(64));
        let pinned = App::new(PAY, &pinned);
        pinned.write("plugins/pay/native/ios/PayPlugin.swift", "");
        assert!(pinned.find(Archives::LeftOut).unwrap()[0].contains("its pinned .xcframework is not in this build"));
        assert_eq!(pinned.find(Archives::Linked), Ok(Vec::new()));
    }

    #[test]
    fn what_is_no_adapter_is_left_alone() {
        // No half for iOS, or none that the manifest names: `scion check` refuses the file.
        let silent = App::new(PAY, "native = [\"android\"]");
        silent.write("plugins/pay/native/ios/PayPlugin.swift", "");
        // The hosts bring this one.
        let built_in = App::new(BUILT_IN, "native = [\"ios\", \"android\"]");
        // An app extension is a target of its own, and other code refuses or builds it.
        let extension = App::new(PAY, "native = [\"ios\"]");
        extension.write("plugins/pay/native/ios/extensions/notify/NotificationService.swift", "");
        for app in [silent, built_in, extension] {
            assert_eq!(app.find(Archives::LeftOut), Ok(Vec::new()));
        }
    }

    /// The one plugin crate of this repository: its Swift is a template, and none of its iOS builds is refused.
    #[test]
    fn the_probe_of_this_repository_still_builds_for_ios() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugin-probe");
        let said = find(&root, "plugin-probe", Archives::LeftOut).unwrap();
        assert!(said.len() == 1 && said[0].starts_with("scion-plugin-device-power: it has no iOS adapter"), "{said:?}");
    }
}
