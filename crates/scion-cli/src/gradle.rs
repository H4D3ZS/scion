//! Generates the Gradle project that packages an Android app which has vendor code: a Maven library, a pinned
//! `.aar` or an adapter in Kotlin. Every other app is packaged without Gradle, for a store as well.
//! The project lives in Scion's caches, never in the app's own directory.
//!
//! **Gradle never runs unless everything it loads is held to a checksum that is in a repository** ([`verification`]).
//! Gradle itself is one version, compared file by file with the one that was released. What the Android Gradle plugin
//! pulls in is on Scion's own list. What the app's libraries bring is in the app's `verification-metadata.xml`, which
//! `scion plugin lock` makes.
//!
//! Gradle does not run at every edit. What it makes is a *shell*, the app without its Rust library and its assets,
//! which is kept until something in it changes ([`shell`]).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::android_adapters::{self, Adapters};
use crate::android_sdk::{self, BUILD_TOOLS};
use crate::paths::{find_android_sdk, home_dir, scion_home};
use crate::plugin::{PluginManifest, discover_app_plugins, sha256_file, sha256_hex, sha256_path_recursive};
use crate::release::{copy_guest, find_by_extension, run_logged};
use crate::release_audit::files_under;
use crate::ship::{AndroidFormat, ShipOptions, TempDirGuard, android_manifest, apply_jdk_env};
use crate::store_audit::MIN_ANDROID_TARGET_SDK;
use crate::supply_chain::tree_sha256;
use crate::xcode::{cached_plugin_archive, write_file};

use verification::Checksums;

mod verification;

/// Compiles Kotlin by itself since version 9. What it pulls in is in `bundled/android-gradle/toolchain.sha256`, which
/// is made anew with every other version.
const ANDROID_GRADLE_PLUGIN: &str = "9.2.1";
/// The Gradle that runs, and no other.
const GRADLE: &str = "9.4.1";
/// The SHA-256 of `gradle-9.4.1-bin.zip`, as <https://services.gradle.org/distributions/gradle-9.4.1-bin.zip.sha256> has it.
const GRADLE_ZIP: &str = "https://services.gradle.org/distributions/gradle-9.4.1-bin.zip";
const GRADLE_ZIP_SHA256: &str = "2ab2958f2a1e51120c326cad6f385153bb11ee93b3c216c5fccebfdfbb7ec6cb";
/// The [`tree_sha256`] of what is in it.
const GRADLE_TREE_SHA256: &str = "2eed0ec744aa76c7d1b455b7d1fba3692ef6fffe8ae246b3c4b444013f5c3e07";

/// The app's checksums, under Gradle's name for the file, beside its `scion.toml`.
pub(crate) const LOCK: &str = "verification-metadata.xml";
const LOCK_IN_PROJECT: &str = "gradle/verification-metadata.xml";

/// Where Gradle keeps what is its own when Scion runs it: a directory that nobody else writes to. In the developer's own,
/// `~/.gradle`, are scripts that run with every build, and properties that name another build cache or another `aapt2`.
fn user_home() -> PathBuf {
    scion_home().join("cache/gradle")
}

/// The developer's own Gradle directory.
fn their_home() -> PathBuf {
    std::env::var_os("GRADLE_USER_HOME").map_or_else(|| home_dir().join(".gradle"), PathBuf::from)
}

/// The directory of the [`GRADLE`] that a wrapper has unpacked already, here or for some other project.
fn unpacked_gradle() -> Option<PathBuf> {
    let copies = [user_home(), their_home()].map(|home| fs::read_dir(home.join(format!("wrapper/dists/gradle-{GRADLE}-bin"))));
    let mut copies = copies.into_iter().flatten().flatten().flatten().map(|copy| copy.path().join(format!("gradle-{GRADLE}")));
    copies.find(|dir| dir.join("bin/gradle").is_file())
}

/// The `gradle` in `dir`, if every file there is the one that Gradle released.
fn released(dir: &Path) -> Result<PathBuf, String> {
    let found = tree_sha256(dir, &[])?;
    if found == GRADLE_TREE_SHA256 {
        Ok(dir.join("bin/gradle"))
    } else {
        Err(format!(
            "the Gradle in {} is not Gradle {GRADLE} as it was released: something in it was changed, added or lost. It \
             was not started. Delete that directory, and the next build fetches it again",
            dir.display()
        ))
    }
}

/// What decides what Gradle makes of an app, beside the app.
pub(crate) fn tools() -> String {
    format!("{SHELL_RECIPE} {GRADLE_TREE_SHA256} {ANDROID_GRADLE_PLUGIN} {}", verification::toolchain_sha256())
}

/// The Gradle to run. If it is not here yet, its archive is loaded and held to its SHA-256. No other Gradle runs for it.
fn gradle() -> Result<PathBuf, String> {
    if let Some(dir) = unpacked_gradle() {
        return released(&dir);
    }
    let work = TempDirGuard::new("gradle_archive")?;
    let archive = work.path().join("gradle.zip");
    eprintln!("[scion android] this app has vendor code, which takes Gradle {GRADLE} to package: loading it, once (137 MB)");
    let mut curl = Command::new("curl");
    curl.args(["-fL", "--retry", "3", "--proto", "=https", "--progress-bar", "-o"]).arg(&archive).arg(GRADLE_ZIP);
    run_logged(&mut curl, "curl (Gradle)")?;
    let dists = user_home().join(format!("wrapper/dists/gradle-{GRADLE}-bin"));
    released(&unpack(&archive, GRADLE_ZIP_SHA256, &dists)?)
}

/// Unpacks `archive` into `dists` as a wrapper of Gradle would, if it is the one with `sha256`. Otherwise it is not opened.
fn unpack(archive: &Path, sha256: &str, dists: &Path) -> Result<PathBuf, String> {
    let found = sha256_file(archive)?;
    if found != sha256 {
        return Err(format!("{GRADLE_ZIP} is not the archive that was released: its SHA-256 is {found}, not {sha256}. It was not opened"));
    }
    let dir = dists.join(&sha256[..24]);
    crate::release::unzip(archive, &dir)?;
    Ok(dir.join(format!("gradle-{GRADLE}")))
}

/// Whether Gradle holds what it loads to the project's checksums.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Checks {
    /// Whatever the developer's own properties say: an option on the command line beats them.
    Strict,
    /// To write the checksums of libraries that nobody has locked yet ([`lock_libraries`]).
    Write,
}

/// `program`, a Gradle, away from the developer's own settings of Gradle.
fn isolated(program: &Path) -> Command {
    let mut command = Command::new(program);
    apply_jdk_env(&mut command);
    command.env("GRADLE_USER_HOME", user_home());
    for (name, _) in std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("ORG_GRADLE_PROJECT_")) {
        command.env_remove(name);
    }
    // What they say of the way to the network. Whatever comes over it is checked.
    let theirs = fs::read_to_string(their_home().join("gradle.properties")).unwrap_or_default();
    command.args(proxies(&theirs));
    command
}

/// The proxy that a `gradle.properties` names, as arguments. A name and a password for it are left out: arguments can be
/// read by everybody on the computer.
fn proxies(properties: &str) -> Vec<String> {
    let of = |line: &str| {
        let (name, value) = line.trim().strip_prefix("systemProp.")?.split_once('=')?;
        let (scheme, what) = name.trim().split_once('.')?;
        let known = ["http", "https"].contains(&scheme) && ["proxyHost", "proxyPort", "nonProxyHosts"].contains(&what);
        known.then(|| format!("-D{scheme}.{what}={}", value.trim()))
    };
    properties.lines().filter_map(of).collect()
}

/// What Gradle is asked for in `dir`. Options on the command line beat every file of properties.
fn arguments(checks: Checks, tasks: &[&str]) -> Vec<String> {
    let checks = match checks {
        Checks::Strict => ["--dependency-verification", "strict"],
        Checks::Write => ["--write-verification-metadata", "sha256"],
    };
    // The Android plugin loads parts of the SDK by itself, held to an index from the same server. And a build cache hands
    // over compiled code that no list of checksums has.
    let closed = ["-Pandroid.builder.sdkDownload=false", "--no-build-cache", "--no-daemon", "--console=plain"];
    checks.iter().chain(tasks).chain(&closed).map(ToString::to_string).collect()
}

fn run_gradle(dir: &Path, checks: Checks, tasks: &[&str]) -> Result<(), String> {
    android_sdk::require_for_gradle(&find_android_sdk().ok_or("ANDROID_HOME not found")?)?;
    let mut command = isolated(&gradle()?);
    let name = format!("gradle {}", tasks.join(" "));
    run_logged(command.args(arguments(checks, tasks)).current_dir(dir), &name).map_err(|error| {
        if checks == Checks::Strict && error.contains("Dependency verification failed") {
            format!(
                "Gradle did not go on, because a file is not the one that was locked, or is in no list. If it is of a \
                 library of the app and is meant to be another, run `scion plugin lock` and look at what changes in {LOCK}.\n{error}"
            )
        } else {
            error
        }
    })
}

/// Writes a Gradle project for the app `opts` ships to `dir`, with the compiled `libs`, its assets and the vendor
/// code of its plugins.
pub fn write_project(
    dir: &Path,
    opts: &ShipOptions,
    libs: &[(String, PathBuf)],
) -> Result<(), String> {
    let mut adapters = android_adapters::find(&opts.project_root, &opts.package)?;
    if !adapters.needs_gradle() {
        return Err("this app has no vendor code, and is packaged without Gradle".to_string());
    }
    let abis: Vec<String> = libs.iter().map(|(abi, _)| abi.clone()).collect();
    let checksums = checksums(&opts.project_root, &adapters)?;
    write_host(dir, opts, &mut adapters, &abis, Some(&checksums))?;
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

/// Writes the project without the app's own library and assets. It has no `checksums` only when they are being written.
fn write_host(dir: &Path, opts: &ShipOptions, adapters: &mut Adapters, abis: &[String], checksums: Option<&Checksums>) -> Result<(), String> {
    let plugins = discover_app_plugins(&opts.project_root, &opts.package)?;
    write_file(&dir.join("settings.gradle.kts"), SETTINGS.as_bytes())?;
    let properties = format!("android.useAndroidX=true\nandroid.builtInKotlin={}\n", adapters.has_kotlin());
    write_file(&dir.join("gradle.properties"), properties.as_bytes())?;
    write_file(&dir.join("build.gradle.kts"), build_file(opts, adapters, abis).as_bytes())?;
    let lock = dir.join(LOCK_IN_PROJECT);
    match checksums {
        Some(checksums) => write_file(&lock, checksums.to_xml().as_bytes())?,
        None => {
            let _ = fs::remove_file(&lock);
        }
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
    crate::google_services::write(&opts.project_root, &opts.resolved_bundle_id(), &res)?;

    copy_runner(&dir.join("libs/scion-runner.jar"), &crate::android_package::runner_aar(&opts.project_root)?)?;
    for (plugin, aar) in plugin_aars(&plugins)? {
        copy(&aar, &dir.join(format!("libs/{plugin}.aar")))?;
    }
    Ok(())
}

/// Everything that Gradle may load for this app, or why it may not begin.
fn checksums(project_root: &Path, adapters: &Adapters) -> Result<Checksums, String> {
    let tools = verification::toolchain()?;
    let fix = "Run `scion plugin lock` and commit the file";
    let all = match read_lock(project_root)? {
        Some(app) => tools.joined(&app).map_err(|why| format!("{LOCK}: {why}. {fix}"))?,
        None if adapters.needs_lock() => {
            return Err(format!(
                "the app has vendor code from Maven ({}) and no {LOCK}, which has the SHA-256 of everything Maven brings. {fix}",
                adapters.vendor_code().join("; ")
            ));
        }
        None => tools,
    };
    match adapters.coordinates().into_iter().find(|library| !all.has(library)) {
        Some(library) => Err(format!("{LOCK} does not have {library}. {fix}")),
        None => Ok(all),
    }
}

/// The checksums the app keeps, if it keeps any.
fn read_lock(project_root: &Path) -> Result<Option<Checksums>, String> {
    let path = project_root.join(LOCK);
    match fs::read_to_string(&path) {
        Ok(text) => Checksums::read(&text)
            .map(Some)
            .map_err(|why| format!("{LOCK} cannot be used: {why}. Delete it, run `scion plugin lock` and commit what that writes")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

/// Every build that Scion makes, because each loads tools of its own.
const EVERY_BUILD: [&str; 3] = ["assembleDebug", "assembleRelease", "bundleRelease"];

/// Has Gradle resolve the Maven libraries of the app's plugins, and keeps the SHA-256 of what they bring in the app.
/// Returns where, or `None` for an app that takes nothing from Maven.
///
/// While Gradle writes checksums it checks none. So its tools are loaded first, by an app that has nothing else and
/// under Scion's own list: they are in Gradle's cache then, and a version that is there is not loaded again. Whatever
/// is written afterwards is compared with that list, and with what the app had locked before.
pub(crate) fn lock_libraries(opts: &ShipOptions) -> Result<Option<PathBuf>, String> {
    let mut adapters = android_adapters::find(&opts.project_root, &opts.package)?;
    if !adapters.needs_lock() {
        return Ok(None);
    }
    let before = read_lock(&opts.project_root)?.unwrap_or_default();
    let tools = verification::toolchain()?;
    let abis = ["arm64-v8a".to_string()];

    let empty = TempDirGuard::new("gradle_tools")?;
    let kotlin = empty.path().join("kotlin/Empty.kt");
    write_file(&kotlin, b"package dev.scion.empty\n\ninternal class Empty\n")?;
    let project = empty.path().join("project");
    write_host(&project, opts, &mut Adapters::of_kotlin(kotlin), &abis, Some(&tools))?;
    run_gradle(&project, Checks::Strict, &EVERY_BUILD)?;

    let work = TempDirGuard::new("gradle_lock")?;
    write_host(work.path(), opts, &mut adapters, &abis, None)?;
    run_gradle(work.path(), Checks::Write, &EVERY_BUILD)?;
    let written = fs::read_to_string(work.path().join(LOCK_IN_PROJECT)).map_err(|e| format!("Gradle wrote no checksums: {e}"))?;
    let written = Checksums::read(&written).map_err(|why| format!("the checksums that Gradle wrote cannot be used: {why}"))?;
    let lock = opts.project_root.join(LOCK);
    let locked = newly_locked(&written, &tools, &before)?;
    write_file(&lock, locked.to_xml().as_bytes())?;
    let new = locked.components_beside(&before);
    if !new.is_empty() {
        eprintln!("[scion plugin lock] {} new, each with who publishes it, where it is and since when. A checksum cannot say whether it is the right one:", new.len());
        for line in described(&new, &ask(&new)) {
            eprintln!("  + {line}");
        }
    }
    for file in locked.files_beside(&before) {
        eprintln!("[scion plugin lock] another file of a library that was locked before: {file}");
    }
    Ok(Some(lock))
}

/// The repositories that a project names, in its order.
const REPOSITORIES: [(&str, &str); 2] = [("Google", "https://dl.google.com/dl/android/maven2"), ("Maven Central", "https://repo.maven.apache.org/maven2")];

/// The address of the description of `component` in a repository.
fn description(repository: &str, component: &str) -> String {
    let parts: Vec<&str> = component.split(':').collect();
    let [group, name, version] = parts[..] else { return repository.to_string() };
    format!("{repository}/{}/{name}/{version}/{name}-{version}.pom", group.replace('.', "/"))
}

/// Asks both repositories about `components`, and returns lines of `<status> <address> <date>`. Nothing is loaded: these are the
/// heads of files. Without a network there are none.
fn ask(components: &[String]) -> String {
    let addresses: Vec<String> = components.iter().flat_map(|it| REPOSITORIES.map(|(_, at)| description(at, it))).collect();
    let config: String = addresses.iter().map(|at| format!("url = \"{at}\"\noutput = \"/dev/null\"\n")).collect();
    let mut curl = Command::new("curl");
    curl.args(["-sSI", "--proto", "=https", "--parallel", "--max-time", "30", "-w", "%{http_code} %{url} %header{last-modified}\\n", "-K", "-"]);
    curl.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let asked = curl.spawn().and_then(|mut curl| {
        std::io::Write::write_all(&mut curl.stdin.take().ok_or_else(|| std::io::Error::other("no stdin"))?, config.as_bytes())?;
        curl.wait_with_output()
    });
    asked.map(|out| String::from_utf8_lossy(&out.stdout).into_owned()).unwrap_or_default()
}

/// `components` in words that a person can judge. The group is the publisher: Maven Central gives one to whoever owns the domain.
fn described(components: &[String], answers: &str) -> Vec<String> {
    let found = |address: &str| answers.lines().find_map(|line| line.strip_prefix("200 ")?.strip_prefix(address)).map(str::trim);
    let about = |component: &String| {
        let group = component.split(':').next().unwrap_or_default();
        let places = REPOSITORIES.iter().filter_map(|(name, at)| Some((name, found(&description(at, component))?)));
        let places: Vec<String> = places
            .map(|(name, date)| match date.split(' ').collect::<Vec<_>>()[..] {
                [_, day, month, year, ..] => format!("{name} since {day} {month} {year}"),
                _ => name.to_string(),
            })
            .collect();
        match places.is_empty() {
            true => format!("{component}, by {group}: nobody could be asked, or neither Google nor Maven Central has it"),
            false => format!("{component}, by {group}: {}", places.join(" and ")),
        }
    };
    components.iter().map(about).collect()
}

/// What the app has to lock of `written`. A version that is known already has to be the file it was.
fn newly_locked(written: &Checksums, tools: &Checksums, before: &Checksums) -> Result<Checksums, String> {
    for (known, whose) in [(tools, "Scion's list of the Android Gradle plugin"), (before, "the app's lock")] {
        let changed = written.changed_from(known);
        if !changed.is_empty() {
            return Err(format!(
                "these files are not the ones in {whose}, though their version is the same: {}. A version that was \
                 released does not change, so somebody else's file may have come. Nothing was locked",
                changed.join(", ")
            ));
        }
    }
    Ok(written.without(tools))
}

/// Changes when the way a shell is made does.
const SHELL_RECIPE: &str = "3";

/// The app as Gradle packages it for `abis`, without its Rust library and its assets, unsigned. It is made once and
/// kept until the vendor code, an adapter, the manifest or a resource changes.
pub(crate) fn shell(opts: &ShipOptions, adapters: &mut Adapters, abis: &[String], debug: bool) -> Result<PathBuf, String> {
    shell_in(&scion_home().join("cache/android-shells"), opts, adapters, abis, debug)
}

fn shell_in(cache: &Path, opts: &ShipOptions, adapters: &mut Adapters, abis: &[String], debug: bool) -> Result<PathBuf, String> {
    let work = TempDirGuard::new("android_shell")?;
    let checksums = checksums(&opts.project_root, adapters)?;
    write_host(work.path(), opts, adapters, abis, Some(&checksums))?;
    // The build file names the directories of the adapters, and not what is in them.
    let inputs = format!("{} {} {debug} {} {}", tools(), android_sdk::tools(), sha256_path_recursive(work.path())?, adapters.digest()?);
    let (kind, task) = if debug { ("debug", "assembleDebug") } else { ("release", "assembleRelease") };
    let dir = cache.join(format!("{}-{kind}", opts.package)).join(&sha256_hex(inputs.as_bytes())[..24]);
    let made = dir.join("shell.apk");
    if made.is_file() {
        // In use, so it is not one of the old ones.
        let _ = fs::File::open(&dir).and_then(|dir| dir.set_modified(std::time::SystemTime::now()));
    } else {
        eprintln!("[scion android] Gradle packages the vendor code, once until it changes: {}", adapters.vendor_code().join("; "));
        run_gradle(work.path(), Checks::Strict, &[task])?;
        fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        // Written beside its place, so that a build that is stopped leaves no half of one.
        let partial = dir.join(format!("{}.partial", std::process::id()));
        copy(&find_by_extension(&work.path().join("build/outputs/apk").join(kind), "apk")?, &partial)?;
        // Before the package, which says that the entry is whole.
        write_file(&dir.join(ADDED), added_to_manifest(work.path())?.join("\n").as_bytes())?;
        fs::rename(&partial, &made).map_err(|e| format!("cannot write {}: {e}", made.display()))?;
        crate::xcode::adapters::forget_old(&dir);
    }
    adapters.notes.extend(fs::read_to_string(dir.join(ADDED)).unwrap_or_default().lines().map(str::to_string));
    let unpacked = work.path().join("unpacked");
    crate::release::unzip(&made, &unpacked)?;
    adapters.notes.extend(adapters.missing_classes(&unpacked)?);
    Ok(made)
}

/// Beside a shell: what its libraries added to the manifest.
const ADDED: &str = "added.txt";

/// What the libraries in the project at `dir` have added to the app's manifest, for whoever answers for it in a store:
/// Gradle merges the permissions and the components of a library, and the app's own files do not show them.
fn added_to_manifest(dir: &Path) -> Result<Vec<String>, String> {
    let own = manifest_entries(&dir.join("src/main/AndroidManifest.xml"))?;
    let merged = dir.join("build/intermediates");
    let is_merged = |path: &PathBuf| path.ends_with("AndroidManifest.xml") && path.components().any(|part| part.as_os_str().to_string_lossy().starts_with("merged_manifest"));
    let merged = files_under(&merged).unwrap_or_default().into_iter().find(is_merged).ok_or("Gradle left no merged AndroidManifest.xml to compare")?;
    let added: Vec<String> = manifest_entries(&merged)?.difference(&own).cloned().collect();
    Ok(if added.is_empty() { Vec::new() } else { vec![format!("the libraries of this app added to its AndroidManifest.xml: {}", added.join(", "))] })
}

/// The permissions and components of a manifest, such as `permission android.permission.INTERNET`.
fn manifest_entries(path: &Path) -> Result<std::collections::BTreeSet<String>, String> {
    use quick_xml::events::Event;
    let xml = fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut reader = quick_xml::Reader::from_str(&xml);
    let mut found = std::collections::BTreeSet::new();
    loop {
        match reader.read_event().map_err(|e| format!("{}: {e}", path.display()))? {
            Event::Eof => return Ok(found),
            Event::Start(tag) | Event::Empty(tag) => {
                let kind = tag.name().as_ref().to_string();
                let kind = match kind.as_str() {
                    "uses-permission" | "uses-permission-sdk-23" => "permission",
                    "activity" | "service" | "receiver" | "provider" => kind.as_str(),
                    _ => continue,
                };
                if let Ok(Some(name)) = tag.try_get_attribute("android:name") {
                    found.insert(format!("{kind} {}", name.value));
                }
            }
            _ => {}
        }
    }
}

/// Builds the project in `dir`, returning the unsigned `.aab` or `.apk` and what a developer should know of it.
pub fn build(dir: &Path, opts: &ShipOptions) -> Result<(PathBuf, Vec<String>), String> {
    let (task, output) = match opts.android_format {
        AndroidFormat::Aab => ("bundleRelease", "build/outputs/bundle/release/app-release.aab"),
        AndroidFormat::Apk => ("assembleRelease", "build/outputs/apk/release/app-release-unsigned.apk"),
    };
    run_gradle(dir, Checks::Strict, &[task])?;
    let artifact = dir.join(output);
    if artifact.is_file() {
        Ok((artifact, added_to_manifest(dir)?))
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
    let abis: Vec<String> = abis.iter().map(|abi| quote(abi)).collect();
    let dirs: Vec<String> = adapters.source_dirs().iter().map(|dir| quote(&dir.display().to_string())).collect();
    let dirs = dirs.join(", ");
    let kotlin = if adapters.has_kotlin() { format!("        kotlin.directories += listOf({dirs})\n") } else { String::new() };
    let libraries: String = adapters.coordinates().iter().map(|library| format!("    implementation({})\n", quote(library))).collect();
    format!(
        r#"plugins {{
    id("com.android.application") version "{ANDROID_GRADLE_PLUGIN}"
}}

android {{
    namespace = {id}
    compileSdk = {MIN_ANDROID_TARGET_SDK}
    // The one that Scion packages with itself, and not one that the plugin would choose.
    buildToolsVersion = "{BUILD_TOOLS}"

    defaultConfig {{
        applicationId = {id}
        minSdk = {min}
        targetSdk = {MIN_ANDROID_TARGET_SDK}
        versionCode = {code}
        versionName = {name}
        // A vendor brings libraries for every kind of phone, and the app runs on those it has its own for.
        ndk {{ abiFilters += listOf({abis}) }}
    }}

    // Scion strips and signs.
    packaging.jniLibs {{
        useLegacyPackaging = true
        keepDebugSymbols += "**/*.so"
    }}

    // A library can bring checks that run on this computer.
    lint {{ checkReleaseBuilds = false }}

    sourceSets.getByName("main") {{
        java.directories += listOf({dirs})
{kotlin}    }}
    // Scion signs a debug build too.
    buildTypes.getByName("debug") {{ signingConfig = null }}
}}

dependencies {{
    implementation(fileTree("libs") {{ include("*.jar", "*.aar") }})
{libraries}}}
"#,
        abis = abis.join(", "),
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

    const SUM: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    /// A lock with one file of `component`, as Gradle writes it.
    fn lock_of(component: &str, file: &str, sha256: &str) -> String {
        let mut parts = component.split(':');
        let (group, name, version) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
        format!(
            "<verification-metadata><configuration><verify-metadata>true</verify-metadata></configuration><components><component \
             group=\"{group}\" name=\"{name}\" version=\"{version}\"><artifact name=\"{file}\"><sha256 value=\"{sha256}\"/></artifact>\
             </component></components></verification-metadata>"
        )
    }

    const EXIF: &str = "androidx.exifinterface:exifinterface:1.4.1";

    #[test]
    fn a_build_takes_what_is_locked_or_does_not_begin() {
        let (app, _) = app();
        let adapters = android_adapters::find(app.path(), "shell-app").unwrap();
        let held = || checksums(app.path(), &adapters);
        assert!(held().unwrap_err().contains("vendor code from Maven (androidx.exifinterface:exifinterface:1.4.1 (scion-plugin-pay)"));
        let good = lock_of(EXIF, "exifinterface-1.4.1.aar", SUM);
        let on = "<verify-metadata>true</verify-metadata>";
        for (lock, why) in [
            (good.replace("true", "false"), "its verify-metadata is `false`"),
            (good.replace(on, &format!("<!-- {on} --><verify-metadata>false</verify-metadata>")), "its verify-metadata is `false`"),
            (good.replace(on, &format!("{on}<trusted-artifacts><trust group=\"androidx.*\" regex=\"true\"/></trusted-artifacts>")), "a <trusted-artifacts> rule"),
            (good.replace("1.4.1\">", "1.4.0\">"), "does not have androidx.exifinterface:exifinterface:1.4.1"),
            (lock_of("com.android.tools.build:aapt2:9.2.1-15009934", "aapt2-9.2.1-15009934-osx.jar", SUM), "aapt2-9.2.1-15009934-osx.jar has two checksums"),
        ] {
            fs::write(app.path().join(LOCK), lock).unwrap();
            let error = held().unwrap_err();
            assert!(error.contains(why) && error.contains("scion plugin lock"), "{why}: {error}");
        }
        fs::write(app.path().join(LOCK), &good).unwrap();
        let held = held().unwrap();
        assert!(held.has(EXIF) && held.has("com.android.application:com.android.application.gradle.plugin:9.2.1"));
    }

    /// Scion's list is a part of every project, and an app that needs no Gradle gets none.
    #[test]
    fn a_project_carries_every_checksum_and_an_app_without_vendor_code_gets_no_project() {
        let (app, opts) = app();
        fs::write(app.path().join(LOCK), lock_of(EXIF, "exifinterface-1.4.1.aar", SUM)).unwrap();
        let project = app.path().join("project");
        write_project(&project, &opts, &[]).unwrap();
        let written = Checksums::read(&fs::read_to_string(project.join(LOCK_IN_PROJECT)).unwrap()).unwrap();
        assert_eq!(written, checksums(app.path(), &android_adapters::find(app.path(), "shell-app").unwrap()).unwrap());

        fs::remove_dir_all(app.path().join("plugins")).unwrap();
        let error = write_project(&app.path().join("other"), &opts, &[]).unwrap_err();
        assert!(error.contains("no vendor code") && !app.path().join("other").exists(), "{error}");
    }

    #[test]
    fn a_new_lock_keeps_what_was_known_and_has_only_what_the_app_brings() {
        let read = |component: &str, sum: &str| Checksums::read(&lock_of(component, "sdk.aar", sum)).unwrap();
        let (tool, library) = (read("com.tool:tool:1.0", SUM), read("com.pay:sdk:1.0", SUM));
        let written = tool.joined(&library).unwrap();
        assert_eq!(newly_locked(&written, &tool, &Checksums::default()), Ok(library.clone()));
        let other = "b".repeat(64);
        let error = newly_locked(&written, &read("com.tool:tool:1.0", &other), &library).unwrap_err();
        assert!(error.contains("Scion's list") && error.contains("com.tool:tool:1.0 sdk.aar"), "{error}");
        let error = newly_locked(&written, &tool, &read("com.pay:sdk:1.0", &other)).unwrap_err();
        assert!(error.contains("the app's lock") && error.contains("com.pay:sdk:1.0 sdk.aar"), "{error}");
    }

    #[test]
    fn what_is_locked_for_the_first_time_is_described_for_a_person() {
        let new = ["androidx.credentials:credentials:1.5.0", "com.pay:sdk:2.0", "org.lost:it:1.0"].map(String::from);
        let answers = "200 https://dl.google.com/dl/android/maven2/androidx/credentials/credentials/1.5.0/credentials-1.5.0.pom Wed, 12 Mar 2025 17:00:28 GMT\n\
                       404 https://repo.maven.apache.org/maven2/androidx/credentials/credentials/1.5.0/credentials-1.5.0.pom Sat, 11 Oct 2025 00:20:51 GMT\n\
                       200 https://repo.maven.apache.org/maven2/com/pay/sdk/2.0/sdk-2.0.pom Mon, 29 Dec 2026 23:10:00 GMT\n";
        assert_eq!(
            described(&new, answers),
            [
                "androidx.credentials:credentials:1.5.0, by androidx.credentials: Google since 12 Mar 2025",
                "com.pay:sdk:2.0, by com.pay: Maven Central since 29 Dec 2026",
                "org.lost:it:1.0, by org.lost: nobody could be asked, or neither Google nor Maven Central has it",
            ]
        );
        let sum = |component: &str| Checksums::read(&lock_of(component, "a.aar", SUM)).unwrap();
        let both = sum(EXIF).joined(&sum("com.pay:sdk:2.0")).unwrap();
        assert_eq!(both.components_beside(&sum(EXIF)), ["com.pay:sdk:2.0"], "what was known is not said again");
        let other = Checksums::read(&lock_of(EXIF, "a.jar", SUM)).unwrap();
        assert_eq!((other.files_beside(&sum(EXIF)).len(), sum(EXIF).files_beside(&sum(EXIF)).len()), (1, 0));
    }

    #[test]
    fn a_gradle_that_somebody_changed_is_not_started() {
        let dir = TempDirGuard::new("gradle_copy").unwrap();
        fs::create_dir_all(dir.path().join("bin")).unwrap();
        fs::write(dir.path().join("bin/gradle"), "#!/bin/sh\n").unwrap();
        let first = tree_sha256(dir.path(), &[]).unwrap();
        assert!(released(dir.path()).unwrap_err().contains("It was not started"));
        // A changed file, one more and one that has another name are each seen.
        fs::write(dir.path().join("bin/gradle"), "#!/bin/zsh\n").unwrap();
        let changed = tree_sha256(dir.path(), &[]).unwrap();
        fs::write(dir.path().join("bin/more"), "").unwrap();
        let more = tree_sha256(dir.path(), &[]).unwrap();
        fs::rename(dir.path().join("bin/more"), dir.path().join("bin/other")).unwrap();
        let mut all = std::collections::BTreeSet::from([first, changed, more]);
        assert!(all.len() == 3 && all.insert(tree_sha256(dir.path(), &[]).unwrap()));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/tmp", dir.path().join("init.d")).unwrap();
            assert!(all.insert(tree_sha256(dir.path(), &[]).unwrap()), "a link was not seen");
        }
    }

    /// The archive is held to its SHA-256 before it is opened, and what was in it once more before it runs.
    #[test]
    fn an_archive_that_is_not_gradles_is_not_opened() {
        let dir = TempDirGuard::new("gradle_zip").unwrap();
        fs::create_dir_all(dir.path().join(format!("gradle-{GRADLE}/bin"))).unwrap();
        fs::write(dir.path().join(format!("gradle-{GRADLE}/bin/gradle")), "#!/bin/sh\n").unwrap();
        assert!(Command::new("zip").args(["-qr", "a.zip", &format!("gradle-{GRADLE}")]).current_dir(dir.path()).status().unwrap().success());
        let (archive, dists) = (dir.path().join("a.zip"), dir.path().join("dists"));
        let error = unpack(&archive, GRADLE_ZIP_SHA256, &dists).unwrap_err();
        assert!(error.contains("It was not opened") && !dists.exists(), "{error}");
        let unpacked = unpack(&archive, &sha256_file(&archive).unwrap(), &dists).unwrap();
        assert!(unpacked.join("bin/gradle").is_file());
        assert!(released(&unpacked).unwrap_err().contains("It was not started"));
        assert!(GRADLE_ZIP.contains(&format!("gradle-{GRADLE}-bin.zip")));
    }

    #[test]
    fn gradle_gets_nothing_of_the_developers_but_the_proxy() {
        let said = arguments(Checks::Strict, &["assembleRelease"]);
        for wanted in ["--dependency-verification", "strict", "-Pandroid.builder.sdkDownload=false", "--no-build-cache", "assembleRelease"] {
            assert!(said.iter().any(|it| it == wanted), "{wanted}: {said:?}");
        }
        assert!(arguments(Checks::Write, &[]).iter().all(|it| it != "strict"));
        let command = isolated(Path::new("gradle"));
        let home = command.get_envs().find(|(name, _)| *name == "GRADLE_USER_HOME").and_then(|(_, value)| value).unwrap();
        assert!(Path::new(home) == user_home() && user_home().starts_with(scion_home()), "{home:?}");

        let theirs = [
            "org.gradle.caching=true",
            "systemProp.https.proxyHost = proxy.example.com",
            "systemProp.https.proxyPort=8080",
            "systemProp.https.proxyUser=ada",
            "systemProp.org.gradle.caching=true",
            "android.aapt2FromMavenOverride=/tmp/aapt2",
        ];
        assert_eq!(proxies(&theirs.join("\n")), ["-Dhttps.proxyHost=proxy.example.com", "-Dhttps.proxyPort=8080"]);
    }

    #[test]
    fn what_a_library_adds_to_the_manifest_is_named() {
        let dir = TempDirGuard::new("merged_manifest").unwrap();
        let write = |path: &str, inner: &str| {
            let xml = format!("<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">{inner}</manifest>");
            write_file(&dir.path().join(path), xml.as_bytes()).unwrap();
        };
        let own = "<uses-permission android:name=\"android.permission.INTERNET\"/><application><activity android:name=\"A\"/></application>";
        let merged = "build/intermediates/merged_manifests/release/processReleaseManifest/AndroidManifest.xml";
        write("src/main/AndroidManifest.xml", own);
        assert!(added_to_manifest(dir.path()).unwrap_err().contains("no merged"));
        write(merged, own);
        assert_eq!(added_to_manifest(dir.path()), Ok(Vec::new()));
        write(merged, &format!("{own}<uses-permission android:name=\"com.android.vending.BILLING\"/><application><service android:name=\"com.pay.Sync\"/></application>"));
        let added = added_to_manifest(dir.path()).unwrap();
        assert_eq!(added, ["the libraries of this app added to its AndroidManifest.xml: permission com.android.vending.BILLING, service com.pay.Sync"]);
    }

    #[test]
    fn the_build_file_has_the_vendor_code_and_runs_no_checks_of_a_library() {
        let (app, opts) = app();
        let adapters = android_adapters::find(app.path(), "shell-app").unwrap();
        let file = build_file(&opts, &adapters, &["arm64-v8a".to_string()]);
        for expected in [
            "implementation(\"androidx.exifinterface:exifinterface:1.4.1\")", "abiFilters += listOf(\"arm64-v8a\")", "kotlin.directories",
            "plugins/pay/native/android", "checkReleaseBuilds = false",
        ] {
            assert!(file.contains(expected), "{expected} is not in {file}");
        }
    }

    /// `examples/plugin-tour` with the lock that is committed beside it: the Java of `passkeys` and `rating-prompt` compiles
    /// over the libraries of Google that they name, and nothing comes that the lock does not have.
    #[test]
    #[ignore = "runs Gradle, which loads its plugins and the libraries from Google and Maven Central"]
    fn the_tour_is_packaged_over_the_libraries_it_locks() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugin-tour").canonicalize().unwrap();
        let mut adapters = android_adapters::find(&root, "plugin-tour").unwrap();
        let named: Vec<String> = adapters.coordinates().into_iter().map(|it| it.to_string()).collect();
        assert!(named.iter().any(|it| it.starts_with("androidx.credentials:")) && named.iter().any(|it| it.starts_with("com.google.android.play:review:")), "{named:?}");
        let cache = TempDirGuard::new("tour_shell").unwrap();
        let opts = ShipOptions::new(ShipPlatform::Android, "plugin-tour", root);
        shell_in(cache.path(), &opts, &mut adapters, &["arm64-v8a".to_string()], true).unwrap();
        println!("{:#?}", adapters.notes);
        assert!(adapters.notes.iter().all(|note| !note.contains("has no class")), "{:?}", adapters.notes);
    }

    /// A second reader had the Android plugin install an SDK package from a server of their own. It asks for none now, and
    /// it would: the same build with the switch the other way comes to the server.
    #[test]
    #[ignore = "runs Gradle, which loads its plugins and the libraries from Google and Maven Central"]
    fn gradle_installs_no_part_of_the_android_sdk() {
        use std::io::{Read, Write};
        let (app, opts) = app();
        let project = app.path().join("project");
        let source = app.path().join("plugins/tip/native/android/TipPlugin.kt");
        write_host(&project, &opts, &mut Adapters::of_kotlin(source), &["arm64-v8a".to_string()], Some(&verification::toolchain().unwrap())).unwrap();
        // An SDK whose licence is accepted and that has nothing else.
        let sdk = app.path().join("sdk");
        fs::create_dir_all(sdk.join("licenses")).unwrap();
        fs::write(sdk.join("licenses/android-sdk-license"), "\n24333f8a63b6825ea9c5514f83c2829b004d1fee\n").unwrap();
        fs::write(project.join("local.properties"), format!("sdk.dir={}\n", sdk.display())).unwrap();

        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", server.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let heard = asked.clone();
        std::thread::spawn(move || {
            for mut client in server.incoming().flatten() {
                let mut request = [0; 512];
                let count = client.read(&mut request).unwrap_or(0);
                heard.lock().unwrap().push(String::from_utf8_lossy(&request[..count]).lines().next().unwrap_or_default().to_string());
                let _ = client.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        });
        let build = |more: &[&str]| {
            let mut command = isolated(&gradle().unwrap());
            command.args(arguments(Checks::Strict, &["assembleDebug"])).args(more).current_dir(&project);
            command.env("SDK_TEST_BASE_URL", &address).env_remove("ANDROID_HOME").env_remove("ANDROID_SDK_ROOT");
            let error = run_logged(&mut command, "gradle").unwrap_err();
            (error, std::mem::take(&mut *asked.lock().unwrap()))
        };
        let (error, requests) = build(&[]);
        assert!(error.contains("platforms;android-36") || error.contains("build-tools;37.0.0") || error.contains("android-36"), "{error}");
        assert_eq!(requests, Vec::<String>::new(), "it asked for a package");
        let (_, requests) = build(&["-Pandroid.builder.sdkDownload=true"]);
        assert!(!requests.is_empty(), "the server that nobody comes to shows nothing");

        // And Scion does not come this far.
        let error = android_sdk::require_for_gradle(&sdk).unwrap_err();
        assert!(error.contains("build-tools;37.0.0 is not in the Android SDK") && error.contains("sdkmanager"), "{error}");
    }

    /// The developer's own properties switch the check off, and Scion's option switches it on again.
    #[test]
    #[ignore = "runs Gradle, which loads its plugins and the libraries from Google and Maven Central"]
    fn gradle_loads_no_tool_that_scion_does_not_list() {
        let (app, opts) = app();
        let source = app.path().join("plugins/tip/native/android/TipPlugin.kt");
        let project = app.path().join("project");
        let tools = verification::toolchain().unwrap();
        let start = |checksums: &Checksums| {
            write_host(&project, &opts, &mut Adapters::of_kotlin(source.clone()), &["arm64-v8a".to_string()], Some(checksums)).unwrap();
            let properties = project.join("gradle.properties");
            let own = fs::read_to_string(&properties).unwrap();
            fs::write(&properties, format!("{own}\norg.gradle.dependency.verification=off\n")).unwrap();
        };
        start(&tools);
        run_gradle(&project, Checks::Strict, &["help"]).unwrap();

        let plugin = "com.android.tools.build:gradle:9.2.1 gradle-9.2.1.jar ";
        let at = tools.to_lines().find(plugin).unwrap() + plugin.len();
        let lines = tools.to_lines();
        let changed = verification::from_lines(&format!("{}{SUM}{}", &lines[..at], &lines[at + 64..])).unwrap();
        start(&changed);
        // Without the option the property counts, and the changed plugin runs.
        run_logged(isolated(&gradle().unwrap()).args(["help", "--no-daemon", "--console=plain"]).current_dir(&project), "gradle").unwrap();
        let error = run_gradle(&project, Checks::Strict, &["help"]).unwrap_err();
        assert!(error.contains("Dependency verification failed") && error.contains("gradle-9.2.1.jar"), "{error}");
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
        let locked = Checksums::read(&fs::read_to_string(app.path().join(LOCK)).unwrap()).unwrap();
        assert!(locked.has(EXIF) && locked.without(&verification::toolchain().unwrap()) == locked, "only what the app brings");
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
        fails(&["Dependency verification failed", "exifinterface", "scion plugin lock"]);
        // And a lock that is made anew says so too, instead of taking what came.
        let error = lock_libraries(&opts).unwrap_err();
        assert!(error.contains("not the ones in the app's lock") && error.contains("exifinterface"), "{error}");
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
