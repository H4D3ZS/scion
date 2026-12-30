//! Generates the Gradle project that packages an Android app which has vendor code: a Maven library, a pinned
//! `.aar` or an adapter in Kotlin. `scion ship --stage` also uses it for every app where a `gradle` is installed.
//! The project lives in Scion's caches, never in the app's own directory.
//!
//! Scion declares and Gradle resolves. The app keeps Gradle's dependency verification file, which has the SHA-256
//! of everything Maven brings; a build takes what is in there, or does not begin.
//!
//! Gradle does not run at every edit. What it makes is a *shell*, the app without its Rust library and its assets,
//! which is kept until something in it changes ([`shell`]).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::android_adapters::{self, Adapters};
use crate::paths::{find_android_sdk, find_tool_in_path, home_dir, scion_home};
use crate::plugin::{PluginManifest, discover_app_plugins, sha256_hex, sha256_path_recursive};
use crate::release::{copy_guest, find_by_extension, run_logged};
use crate::ship::{AndroidFormat, ShipOptions, TempDirGuard, android_manifest, apply_jdk_env};
use crate::store_audit::MIN_ANDROID_TARGET_SDK;
use crate::xcode::{cached_plugin_archive, write_file};

/// Compiles Kotlin by itself since version 9.
const ANDROID_GRADLE_PLUGIN: &str = "9.2.1";
/// The oldest that takes it.
const GRADLE: &str = "9.4.1";

/// Gradle's dependency verification file, under Gradle's name for it, beside the app's `scion.toml`.
pub(crate) const LOCK: &str = "verification-metadata.xml";
const LOCK_IN_PROJECT: &str = "gradle/verification-metadata.xml";

/// The installed `gradle`, if any. It is only needed to create the project's wrapper.
pub fn find_gradle() -> Option<PathBuf> {
    find_tool_in_path("gradle")
}

/// The [`GRADLE`] that a wrapper of some project has downloaded already.
fn downloaded_gradle() -> Option<PathBuf> {
    let home = std::env::var_os("GRADLE_USER_HOME").map_or_else(|| home_dir().join(".gradle"), PathBuf::from);
    ["bin", "all"].iter().find_map(|kind| {
        let copies = fs::read_dir(home.join(format!("wrapper/dists/gradle-{GRADLE}-{kind}"))).ok()?;
        copies.flatten().map(|copy| copy.path().join(format!("gradle-{GRADLE}/bin/gradle"))).find(|gradle| gradle.is_file())
    })
}

/// Fails when `adapters` need Gradle and there is none, and says who needs it for what.
pub(crate) fn require_for(adapters: &Adapters) -> Result<(), String> {
    if !adapters.needs_gradle() || downloaded_gradle().is_some() || find_gradle().is_some() {
        return Ok(());
    }
    Err(format!(
        "blocked: this app has vendor code, which takes Gradle to package, and there is none here: {}. Install it \
         (`brew install gradle`, or https://gradle.org/install); Scion runs it only for apps like this one",
        adapters.vendor_code().join("; ")
    ))
}

/// Runs Gradle in `dir` with `args`.
fn run_gradle(dir: &Path, args: &[&str]) -> Result<(), String> {
    let gradle = if let Some(gradle) = downloaded_gradle() {
        gradle
    } else {
        let mut wrapper = Command::new(find_gradle().ok_or("gradle is not installed")?);
        apply_jdk_env(&mut wrapper);
        run_logged(wrapper.args(["wrapper", "--no-daemon"]).current_dir(dir), "gradle wrapper")?;
        dir.join("gradlew")
    };
    let mut command = Command::new(gradle);
    apply_jdk_env(&mut command);
    run_logged(command.args(args).args(["--no-daemon", "--console=plain"]).current_dir(dir), &format!("gradle {}", args.join(" ")))
}

/// Writes a Gradle project for the app `opts` ships to `dir`, with the compiled `libs`, its assets and the vendor
/// code of its plugins.
pub fn write_project(
    dir: &Path,
    opts: &ShipOptions,
    libs: &[(String, PathBuf)],
) -> Result<(), String> {
    let mut adapters = android_adapters::find(&opts.project_root, &opts.package)?;
    let abis: Vec<String> = libs.iter().map(|(abi, _)| abi.clone()).collect();
    write_host(dir, opts, &mut adapters, &abis, true)?;
    for note in &adapters.notes {
        eprintln!("[scion ship] {note}");
    }
    let name = opts.package.replace('-', "_");
    for (abi, path) in libs {
        copy(path, &dir.join(format!("src/main/jniLibs/{abi}/lib{name}.so")))?;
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

/// Writes the project without the app's own library and assets. `locked` is off only to make the lock.
fn write_host(dir: &Path, opts: &ShipOptions, adapters: &mut Adapters, abis: &[String], locked: bool) -> Result<(), String> {
    let plugins = discover_app_plugins(&opts.project_root, &opts.package)?;
    write_file(&dir.join("settings.gradle.kts"), SETTINGS.as_bytes())?;
    let properties = format!("android.useAndroidX=true\nandroid.builtInKotlin={}\n", adapters.has_kotlin());
    write_file(&dir.join("gradle.properties"), properties.as_bytes())?;
    write_file(&dir.join("build.gradle.kts"), build_file(opts, adapters, abis).as_bytes())?;
    write_file(
        &dir.join("gradle/wrapper/gradle-wrapper.properties"),
        format!(
            "distributionBase=GRADLE_USER_HOME\ndistributionPath=wrapper/dists\n\
             distributionUrl=https\\://services.gradle.org/distributions/gradle-{GRADLE}-bin.zip\n\
             zipStoreBase=GRADLE_USER_HOME\nzipStorePath=wrapper/dists\n"
        )
        .as_bytes(),
    )?;
    let lock = dir.join(LOCK_IN_PROJECT);
    if adapters.needs_lock() && locked {
        write_file(&lock, &read_lock(&opts.project_root, adapters)?)?;
    } else {
        let _ = fs::remove_file(&lock);
    }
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

    copy_runner(&dir.join("libs/scion-runner.jar"), &crate::android_package::runner_aar(&opts.project_root)?)?;
    let jar = dir.join("libs/scion-adapters.jar");
    if adapters.needs_gradle() {
        // Gradle compiles the sources of all of them, where they are.
        let _ = fs::remove_file(&jar);
    } else {
        let work = TempDirGuard::new("android_adapters")?;
        adapters.jar(find_android_sdk(), &opts.project_root, work.path(), &jar)?;
    }
    for (plugin, aar) in plugin_aars(&plugins)? {
        copy(&aar, &dir.join(format!("libs/{plugin}.aar")))?;
    }
    Ok(())
}

/// The app's verification file, if it knows every library that is declared.
fn read_lock(project_root: &Path, adapters: &Adapters) -> Result<Vec<u8>, String> {
    let path = project_root.join(LOCK);
    let fix = "Run `scion plugin lock` and commit the file";
    let bytes = fs::read(&path).map_err(|_| {
        format!(
            "the app has vendor code from Maven ({}) and no {LOCK}, which has the SHA-256 of everything Maven brings. {fix}",
            adapters.vendor_code().join("; ")
        )
    })?;
    let text = String::from_utf8_lossy(&bytes);
    // Gradle would switch the check off.
    if !text.contains("<verify-metadata>true</verify-metadata>") {
        return Err(format!("{LOCK} does not ask Gradle to verify what it loads. {fix}"));
    }
    for library in adapters.coordinates() {
        let [group, name, version] = library.split(':').collect::<Vec<_>>()[..] else { continue };
        if !text.contains(&format!("<component group=\"{group}\" name=\"{name}\" version=\"{version}\">")) {
            return Err(format!("{LOCK} does not have {library}. {fix}"));
        }
    }
    Ok(bytes)
}

/// Has Gradle resolve the Maven libraries of the app's plugins, and keeps the SHA-256 of everything it loads in the
/// app. Returns where, or `None` for an app that takes nothing from Maven.
pub(crate) fn lock_libraries(opts: &ShipOptions) -> Result<Option<PathBuf>, String> {
    let mut adapters = android_adapters::find(&opts.project_root, &opts.package)?;
    if !adapters.needs_lock() {
        return Ok(None);
    }
    require_for(&adapters)?;
    let work = TempDirGuard::new("gradle_lock")?;
    write_host(work.path(), opts, &mut adapters, &["arm64-v8a".to_string()], false)?;
    // Every build that Scion makes, because each loads tools of its own.
    run_gradle(work.path(), &["--write-verification-metadata", "sha256", "assembleDebug", "assembleRelease", "bundleRelease"])?;
    let lock = opts.project_root.join(LOCK);
    copy(&work.path().join(LOCK_IN_PROJECT), &lock)?;
    Ok(Some(lock))
}

/// Changes when the way a shell is made does.
const SHELL_RECIPE: &str = "1";

/// The app as Gradle packages it for `abis`, without its Rust library and its assets, unsigned. It is made once and
/// kept until the vendor code, an adapter, the manifest or a resource changes.
pub(crate) fn shell(opts: &ShipOptions, adapters: &mut Adapters, abis: &[String], debug: bool) -> Result<PathBuf, String> {
    shell_in(&scion_home().join("cache/android-shells"), opts, adapters, abis, debug)
}

fn shell_in(cache: &Path, opts: &ShipOptions, adapters: &mut Adapters, abis: &[String], debug: bool) -> Result<PathBuf, String> {
    require_for(adapters)?;
    let work = TempDirGuard::new("android_shell")?;
    write_host(work.path(), opts, adapters, abis, true)?;
    // The build file names the directories of the adapters, and not what is in them.
    let inputs = format!("{SHELL_RECIPE} {debug} {} {}", sha256_path_recursive(work.path())?, adapters.digest()?);
    let (kind, task) = if debug { ("debug", "assembleDebug") } else { ("release", "assembleRelease") };
    let dir = cache.join(format!("{}-{kind}", opts.package)).join(&sha256_hex(inputs.as_bytes())[..24]);
    let made = dir.join("shell.apk");
    if made.is_file() {
        // In use, so it is not one of the old ones.
        let _ = fs::File::open(&dir).and_then(|dir| dir.set_modified(std::time::SystemTime::now()));
    } else {
        eprintln!("[scion android] Gradle packages the vendor code, once until it changes: {}", adapters.vendor_code().join("; "));
        run_gradle(work.path(), &[task])?;
        fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        // Written beside its place, so that a build that is stopped leaves no half of one.
        let partial = dir.join(format!("{}.partial", std::process::id()));
        copy(&find_by_extension(&work.path().join("build/outputs/apk").join(kind), "apk")?, &partial)?;
        fs::rename(&partial, &made).map_err(|e| format!("cannot write {}: {e}", made.display()))?;
        crate::xcode::adapters::forget_old(&dir);
    }
    let unpacked = work.path().join("unpacked");
    crate::release::unzip(&made, &unpacked)?;
    let dexes = fs::read_dir(&unpacked).into_iter().flatten().flatten().map(|entry| entry.path());
    let dexes: Vec<Vec<u8>> = dexes.filter(|path| path.extension().is_some_and(|it| it == "dex")).filter_map(|path| fs::read(path).ok()).collect();
    adapters.note_missing_classes(&dexes);
    Ok(made)
}

/// Builds the project in `dir`, returning the unsigned `.aab` or `.apk`.
pub fn build(dir: &Path, opts: &ShipOptions) -> Result<PathBuf, String> {
    let (task, output) = match opts.android_format {
        AndroidFormat::Aab => ("bundleRelease", "build/outputs/bundle/release/app-release.aab"),
        AndroidFormat::Apk => ("assembleRelease", "build/outputs/apk/release/app-release-unsigned.apk"),
    };
    run_gradle(dir, &[task])?;
    let artifact = dir.join(output);
    if artifact.is_file() {
        Ok(artifact)
    } else {
        Err(format!("gradle {task} did not produce {}", artifact.display()))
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

fn build_file(opts: &ShipOptions, adapters: &Adapters, abis: &[String]) -> String {
    let id = quote(&opts.resolved_bundle_id());
    let (mut filter, mut sources, mut libraries) = (String::new(), String::new(), String::new());
    if adapters.needs_gradle() {
        // A vendor brings libraries for every kind of phone, and the app runs on those it has its own for.
        let abis: Vec<String> = abis.iter().map(|abi| quote(abi)).collect();
        filter = format!("        ndk {{ abiFilters += listOf({}) }}\n", abis.join(", "));
        let dirs: Vec<String> = adapters.source_dirs().iter().map(|dir| quote(&dir.display().to_string())).collect();
        let dirs = dirs.join(", ");
        sources = format!("\n    sourceSets.getByName(\"main\") {{\n        java.directories += listOf({dirs})\n");
        if adapters.has_kotlin() {
            sources += &format!("        kotlin.directories += listOf({dirs})\n");
        }
        // Scion signs a debug build too.
        sources += "    }\n    buildTypes.getByName(\"debug\") { signingConfig = null }\n";
        libraries = adapters.coordinates().iter().map(|library| format!("    implementation({})\n", quote(library))).collect();
    }
    format!(
        r#"plugins {{
    id("com.android.application") version "{ANDROID_GRADLE_PLUGIN}"
}}

android {{
    namespace = {id}
    compileSdk = {MIN_ANDROID_TARGET_SDK}

    defaultConfig {{
        applicationId = {id}
        minSdk = {min}
        targetSdk = {MIN_ANDROID_TARGET_SDK}
        versionCode = {code}
        versionName = {name}
{filter}    }}

    // Scion strips and signs.
    packaging.jniLibs {{
        useLegacyPackaging = true
        keepDebugSymbols += "**/*.so"
    }}
{sources}}}

dependencies {{
    implementation(fileTree("libs") {{ include("*.jar", "*.aar") }})
{libraries}}}
"#,
        min = adapters.min_sdk(),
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
    use crate::ship::{AndroidReleaseSpec, ShipPlatform, generate_android_release_manifest, inspect_zip_entries};

    const PAY: &str = "package dev.scion.plugin.pay;\nimport androidx.exifinterface.media.ExifInterface;\nimport dev.scion.runner.ScionPlugin;\n\
                       public final class PayPlugin extends ScionPlugin {\n    public PayPlugin() {\n        super(\"pay\");\n        \
                       method(\"pay call\", call -> call.pass('\"' + ExifInterface.TAG_MAKE + '\"'));\n    }\n}\n";
    const TIP: &str = "package dev.scion.plugin.tip\n\nimport dev.scion.runner.ScionPlugin\n\nclass TipPlugin : ScionPlugin(\"tip\") {\n    \
                       init {\n        method(\"tip call\") { call -> call.pass(listOf(1, 2).sum().toString()) }\n    }\n}\n";

    /// An app with `pay`, in Java over a Maven library, and `tip`, in Kotlin.
    fn app() -> (TempDirGuard, ShipOptions) {
        let app = TempDirGuard::new("gradle_app").unwrap();
        let write = |path: &str, text: &str| {
            let path = app.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("Cargo.toml", "[package]\nname = \"shell-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        write("src/lib.rs", "");
        for (name, maven, file, text) in [
            ("pay", "maven = [\"androidx.exifinterface:exifinterface:1.4.1\"]", "PayPlugin.java", PAY),
            ("tip", "", "TipPlugin.kt", TIP),
        ] {
            write(&format!("plugins/{name}/Cargo.toml"), &format!("[package]\nname = \"scion-plugin-{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"));
            write(&format!("plugins/{name}/scion-plugin.toml"), &format!("[plugin]\nname = \"scion-plugin-{name}\"\nnative = [\"android\"]\n[android]\n{maven}\n"));
            write(&format!("plugins/{name}/native/android/{file}"), text);
        }
        let opts = ShipOptions::new(ShipPlatform::Android, "shell-app", app.path().to_path_buf());
        (app, opts)
    }

    #[test]
    fn a_build_takes_what_the_verification_file_has_or_does_not_begin() {
        let (app, _) = app();
        let adapters = android_adapters::find(app.path(), "shell-app").unwrap();
        let lock = app.path().join(LOCK);
        let refused = |why: &str| {
            let error = read_lock(app.path(), &adapters).unwrap_err();
            assert!(error.contains(why) && error.contains("scion plugin lock"), "{error}");
        };
        refused("vendor code from Maven (androidx.exifinterface:exifinterface:1.4.1 (scion-plugin-pay); Kotlin and its library (TipPlugin.kt))");
        let component = "<component group=\"androidx.exifinterface\" name=\"exifinterface\" version=\"1.4.1\">";
        fs::write(&lock, format!("<verify-metadata>false</verify-metadata>{component}")).unwrap();
        refused("does not ask Gradle to verify");
        fs::write(&lock, format!("<verify-metadata>true</verify-metadata>{}", component.replace("1.4.1", "1.4.0"))).unwrap();
        refused("does not have androidx.exifinterface:exifinterface:1.4.1");
        fs::write(&lock, format!("<verify-metadata>true</verify-metadata>{component}")).unwrap();
        assert!(read_lock(app.path(), &adapters).is_ok());
    }

    #[test]
    fn only_an_app_with_vendor_code_has_any_of_it_in_its_build_file() {
        let (app, opts) = app();
        let abis = ["arm64-v8a".to_string()];
        let adapters = android_adapters::find(app.path(), "shell-app").unwrap();
        let with = build_file(&opts, &adapters, &abis);
        for expected in ["implementation(\"androidx.exifinterface:exifinterface:1.4.1\")", "abiFilters += listOf(\"arm64-v8a\")", "kotlin.directories", "plugins/pay/native/android"] {
            assert!(with.contains(expected), "{expected} is not in {with}");
        }
        let without = build_file(&opts, &Adapters::default(), &abis);
        for unexpected in ["abiFilters", "directories", "signingConfig", "implementation(\""] {
            assert!(!without.contains(unexpected), "{unexpected} is in {without}");
        }
    }

    /// Gradle itself: it resolves the library, compiles both languages, and is not run again for the same inputs.
    #[test]
    #[ignore = "runs Gradle, which loads its plugins and the libraries from Google and Maven Central"]
    fn gradle_makes_the_shell_of_an_app_with_a_library_and_kotlin() {
        let (app, opts) = app();
        let cache = app.path().join("cache");
        let abis = ["arm64-v8a".to_string()];
        let make = || {
            let mut adapters = android_adapters::find(app.path(), "shell-app").unwrap();
            shell_in(&cache, &opts, &mut adapters, &abis, true).map(|made| (made, adapters.notes))
        };
        assert!(make().unwrap_err().contains("scion plugin lock"));
        assert_eq!(lock_libraries(&opts).unwrap(), Some(app.path().join(LOCK)));
        let (made, notes) = make().unwrap();
        assert_eq!(notes, Vec::<String>::new());
        assert!(inspect_zip_entries(&made).unwrap().iter().any(|entry| entry == "classes.dex"));
        let unpacked = app.path().join("unpacked");
        crate::release::unzip(&made, &unpacked).unwrap();
        let dexes: Vec<Vec<u8>> = fs::read_dir(&unpacked).unwrap().flatten().filter(|it| it.path().extension().is_some_and(|it| it == "dex")).map(|it| fs::read(it.path()).unwrap()).collect();
        for class in ["Landroidx/exifinterface/media/ExifInterface;", "Ldev/scion/plugin/pay/PayPlugin;", "Ldev/scion/plugin/tip/TipPlugin;", "Lkotlin/collections/CollectionsKt;", "Ldev/scion/runner/ScionActivity;"] {
            assert!(dexes.iter().any(|dex| dex.windows(class.len()).any(|window| window == class.as_bytes())), "{class} is not in the shell");
        }
        // The same again takes the one that is there: a compiler would write it anew.
        fs::write(&made, fs::read(&made).unwrap()).unwrap();
        let before = fs::metadata(&made).unwrap().modified().unwrap();
        assert_eq!(make().unwrap().0, made);
        assert_eq!(fs::metadata(&made).unwrap().modified().unwrap(), before);

        let fails = |why: &[&str]| {
            let error = make().unwrap_err();
            assert!(why.iter().all(|why| error.contains(why)), "{why:?} in {error}");
        };
        let kotlin = app.path().join("plugins/tip/native/android/TipPlugin.kt");
        fs::write(&kotlin, TIP.replace(".toString()", "")).unwrap();
        fails(&["TipPlugin.kt:7"]);
        fs::write(&kotlin, TIP).unwrap();
        let java = app.path().join("plugins/pay/native/android/PayPlugin.java");
        fs::write(&java, PAY.replace("TAG_MAKE", "TAG_MADE")).unwrap();
        fails(&["PayPlugin.java:7", "TAG_MADE"]);
        // The library is not the one that was locked.
        fs::write(&java, PAY.replace("\"pay call\"", "\"pay  call\"")).unwrap();
        let lock = fs::read_to_string(app.path().join(LOCK)).unwrap();
        let at = lock.find("name=\"exifinterface\" version=\"1.4.1\"").unwrap();
        let digest = at + lock[at..].find("sha256 value=\"").unwrap() + "sha256 value=\"".len();
        fs::write(app.path().join(LOCK), format!("{}{}{}", &lock[..digest], "0".repeat(64), &lock[digest + 64..])).unwrap();
        fails(&["erification", "exifinterface"]);
    }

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
