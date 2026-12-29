//! Generates the Gradle project that `scion ship --stage` builds an Android app in. It lives in the
//! native shell cache, never in the app's own directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::android_adapters::{self, Archives};
use crate::paths::{find_android_sdk, find_tool_in_path};
use crate::plugin::{PluginManifest, discover_app_plugins};
use crate::release::{copy_guest, run_logged};
use crate::ship::{AndroidFormat, ShipOptions, TempDirGuard, android_manifest, apply_jdk_env};
use crate::store_audit::{MIN_ANDROID_SDK, MIN_ANDROID_TARGET_SDK};
use crate::xcode::{cached_plugin_archive, write_file};

const ANDROID_GRADLE_PLUGIN: &str = "8.10.1";
const GRADLE: &str = "8.11.1";

/// The installed `gradle`, if any. It is only needed to create the project's wrapper.
pub fn find_gradle() -> Option<PathBuf> {
    find_tool_in_path("gradle")
}

/// Writes a Gradle project for the app `opts` ships to `dir`, with the compiled `libs` and the
/// `.aar` archives its plugins pin.
pub fn write_project(
    dir: &Path,
    opts: &ShipOptions,
    libs: &[(String, PathBuf)],
) -> Result<(), String> {
    let plugins = discover_app_plugins(&opts.project_root, &opts.package)?;
    write_file(&dir.join("settings.gradle.kts"), SETTINGS.as_bytes())?;
    write_file(&dir.join("gradle.properties"), b"android.useAndroidX=true\n")?;
    write_file(&dir.join("build.gradle.kts"), build_file(opts).as_bytes())?;
    write_file(
        &dir.join("gradle/wrapper/gradle-wrapper.properties"),
        format!(
            "distributionBase=GRADLE_USER_HOME\ndistributionPath=wrapper/dists\n\
             distributionUrl=https\\://services.gradle.org/distributions/gradle-{GRADLE}-bin.zip\n\
             zipStoreBase=GRADLE_USER_HOME\nzipStorePath=wrapper/dists\n"
        )
        .as_bytes(),
    )?;
    if let Some(sdk) = find_android_sdk() {
        let sdk = sdk.display().to_string().replace('\\', "\\\\");
        write_file(&dir.join("local.properties"), format!("sdk.dir={sdk}\n").as_bytes())?;
    }
    write_file(
        &dir.join("src/main/AndroidManifest.xml"),
        gradle_manifest(&android_manifest(opts, &plugins)).as_bytes(),
    )?;

    let res = dir.join("src/main/res");
    // The resources of a splash the app no longer has must not stay.
    let _ = fs::remove_dir_all(&res);
    crate::app_icon::write_android_resources(&res, &crate::app_icon::source(opts)?, opts.splash)?;

    let name = opts.package.replace('-', "_");
    for (abi, path) in libs {
        copy(path, &dir.join(format!("src/main/jniLibs/{abi}/lib{name}.so")))?;
    }
    copy_runner(&dir.join("libs/scion-runner.jar"), &crate::android_package::runner_aar(&opts.project_root)?)?;
    let mut adapters = android_adapters::find(&opts.project_root, &opts.package, Archives::Linked)?;
    let work = TempDirGuard::new("android_adapters")?;
    adapters.jar(find_android_sdk(), &opts.project_root, work.path(), &dir.join("libs/scion-adapters.jar"))?;
    for note in &adapters.notes {
        eprintln!("[scion ship] {note}");
    }
    for (plugin, aar) in plugin_aars(&plugins)? {
        copy(&aar, &dir.join(format!("libs/{plugin}.aar")))?;
    }
    let assets = dir.join("src/main/assets");
    // An asset the app no longer has must not stay.
    let _ = fs::remove_dir_all(&assets);
    crate::app_assets::copy_to(&opts.project_root, &assets)?;
    if let Some(guest) = &opts.guest_dir {
        copy_guest(guest, &assets)?;
    }
    Ok(())
}

/// Builds the project in `dir`, returning the unsigned `.aab` or `.apk`.
pub fn build(dir: &Path, opts: &ShipOptions) -> Result<PathBuf, String> {
    let gradle = find_gradle().ok_or("gradle is not installed")?;
    let mut wrapper = Command::new(gradle);
    apply_jdk_env(&mut wrapper);
    run_logged(wrapper.args(["wrapper", "--no-daemon"]).current_dir(dir), "gradle wrapper")?;

    let (task, output) = match opts.android_format {
        AndroidFormat::Aab => ("bundleRelease", "build/outputs/bundle/release/app-release.aab"),
        AndroidFormat::Apk => ("assembleRelease", "build/outputs/apk/release/app-release-unsigned.apk"),
    };
    let mut gradlew = Command::new(dir.join("gradlew"));
    apply_jdk_env(&mut gradlew);
    run_logged(
        gradlew.args([task, "--no-daemon", "--console=plain"]).current_dir(dir),
        "gradlew",
    )?;
    let artifact = dir.join(output);
    if artifact.is_file() {
        Ok(artifact)
    } else {
        Err(format!("gradlew {task} did not produce {}", artifact.display()))
    }
}

/// The `.aar` archives that `plugins` pin, by plugin name.
pub fn plugin_aars(plugins: &[PluginManifest]) -> Result<Vec<(String, PathBuf)>, String> {
    plugins
        .iter()
        .filter_map(|plugin| plugin.android.aar_url.as_ref().map(|url| (plugin, url)))
        .map(|(plugin, url)| {
            cached_plugin_archive(plugin, url, plugin.android.aar_sha256.as_deref())
                .map(|aar| (plugin.name.clone(), aar))
        })
        .collect()
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("failed to copy {}: {e}", from.display());
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(fail)?;
    }
    fs::copy(from, to).map_err(fail).map(|_| ())
}

/// Extracts the classes of the runner `aar`. As a whole it would bring its manifest along.
pub(crate) fn copy_runner(jar: &Path, aar: &Path) -> Result<(), String> {
    let output = Command::new("unzip")
        .arg("-p")
        .arg(aar)
        .arg("classes.jar")
        .output()
        .map_err(|e| format!("failed to run unzip: {e}"))?;
    if !output.status.success() {
        return Err(format!("precompiled Android runner not found at {}", aar.display()));
    }
    write_file(jar, &output.stdout)
}

const SETTINGS: &str = r#"pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositories {
        google()
        mavenCentral()
    }
}
rootProject.name = "app"
"#;

/// Quotes `text` as a Kotlin string.
fn quote(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$");
    format!("\"{escaped}\"")
}

fn build_file(opts: &ShipOptions) -> String {
    let id = quote(&opts.resolved_bundle_id());
    format!(
        r#"plugins {{
    id("com.android.application") version "{ANDROID_GRADLE_PLUGIN}"
}}

android {{
    namespace = {id}
    compileSdk = {MIN_ANDROID_TARGET_SDK}

    defaultConfig {{
        applicationId = {id}
        minSdk = {MIN_ANDROID_SDK}
        targetSdk = {MIN_ANDROID_TARGET_SDK}
        versionCode = {code}
        versionName = {name}
    }}

    // Scion strips and signs.
    packaging.jniLibs {{
        useLegacyPackaging = true
        keepDebugSymbols += "**/*.so"
    }}
}}

dependencies {{
    implementation(fileTree("libs") {{ include("*.jar", "*.aar") }})
}}
"#,
        code = opts.build_number,
        name = quote(&opts.version),
    )
}

/// Removes from a manifest what Gradle takes from the build file and rejects there.
fn gradle_manifest(manifest: &str) -> String {
    manifest
        .lines()
        .filter_map(|line| {
            let attribute = line.trim_start();
            if attribute.starts_with("<uses-sdk") {
                return None;
            }
            let redundant = ["package=", "android:version", "android:debuggable=", "android:extractNativeLibs="]
                .iter()
                .any(|prefix| attribute.starts_with(prefix));
            // Keep the end of the tag when the attribute is the last one in it.
            match (redundant, attribute.ends_with('>')) {
                (false, _) => Some(line),
                (true, true) => Some(">"),
                (true, false) => None,
            }
        })
        .map(|line| format!("{line}\n"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::{AndroidReleaseSpec, generate_android_release_manifest};

    #[test]
    fn gradle_manifest_keeps_the_app_and_drops_what_gradle_owns() {
        let manifest = gradle_manifest(&generate_android_release_manifest(&AndroidReleaseSpec {
            package_id: "com.scion.demo".into(),
            app_label: "Demo".into(),
            native_lib: "demo".into(),
            version_name: "1.0.0".into(),
            version_code: 7,
        }));
        for gone in ["package=", "versionCode", "versionName", "uses-sdk", "debuggable", "extractNativeLibs"] {
            assert!(!manifest.contains(gone), "{gone} in {manifest}");
        }
        for kept in ["dev.scion.runner.ScionActivity", "android:exported=\"true\"", "android:label=\"Demo\""] {
            assert!(manifest.contains(kept), "{kept} not in {manifest}");
        }
        let mut reader = quick_xml::Reader::from_str(&manifest);
        loop {
            match reader.read_event().unwrap() {
                quick_xml::events::Event::Eof => break,
                quick_xml::events::Event::Start(tag) | quick_xml::events::Event::Empty(tag) => {
                    assert!(tag.attributes().all(|a| a.is_ok()));
                }
                _ => {}
            }
        }
    }
}
