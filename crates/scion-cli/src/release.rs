//! `scion ship --stage dev|post-dev|production`: staged releases on top of the native shell cache.
//!
//! The first release of a native fingerprint builds, audits and caches a signed app. Later releases
//! of the same fingerprint reuse it: they swap in a new `app.wasm` and version, sign again, and
//! never start Xcode or Gradle.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use scion_ota::{sha256_hex, sign_patch};
use serde::Serialize;

use crate::android_version::{set_apk_version_code, set_bundle_version};
use crate::dev::{DevOptions, run_dev};
use crate::doctor::DoctorCheck;
use crate::fingerprint::{SourceCoverage, collect_inputs};
use crate::paths::{find_android_sdk, find_tool_in_path, scion_home};
use crate::plugin::{PluginManifest, discover_app_plugins};
use crate::scion_toml::ScionToml;
use crate::shell_cache::{self, CachedShell, ShellRecord};
use crate::ship::{
    AndroidFormat, PreflightReport, ShipOptions, ShipPlatform, ShippedArtifact, TempDirGuard,
    compile_android_libs, inspect_zip_entries, package_ipa, require, resolve_asc_credentials,
    resolve_ios_signing, run_preflight, ship_android, ship_ios, shipped, sign_aab, sign_apk,
    sign_ios_app_bundle_with, store_check, upload_ipa, verify_release_profile, xml_escape,
};
use crate::store_audit::{
    Audit, audit_elf, audit_info_plist, audit_macho, audit_privacy_manifest, find_native_libraries,
};
use crate::supply_chain::safe_extract_path;
use crate::{gradle, xcode};

/// The files of a wasm guest inside an app, as `scion_ota` loads them.
pub const GUEST_FILES: [&str; 2] = ["app.wasm", "patch-manifest.json"];

/// How far along the way to the stores a build is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BuildStage {
    /// A local debug build, or a Scion Go preview.
    Dev,
    /// Staging: TestFlight and Play Internal Testing, on the `staging` OTA channel.
    PostDev,
    /// The App Store and Google Play, on the `production` OTA channel.
    Production,
}

impl BuildStage {
    /// Parses `"dev"`, `"post-dev"` or `"production"`.
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "dev" => Ok(Self::Dev),
            "post-dev" => Ok(Self::PostDev),
            "production" => Ok(Self::Production),
            other => Err(format!(
                "unknown stage '{other}' (expected 'dev', 'post-dev' or 'production')"
            )),
        }
    }

    /// The stage's name on the command line and in the cache.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::PostDev => "post-dev",
            Self::Production => "production",
        }
    }

    /// The OTA channel apps of this stage follow. `scion.toml` says where it is, as
    /// `[ota.channels] staging = "..."`.
    pub fn ota_channel(self) -> Option<&'static str> {
        match self {
            Self::Dev => None,
            Self::PostDev => Some("staging"),
            Self::Production => Some("production"),
        }
    }

    /// The OTA channel, with where `scion.toml` puts it.
    pub(crate) fn channel_in(self, config: &ScionToml) -> Option<(&'static str, Option<String>)> {
        let channel = self.ota_channel()?;
        Some((channel, config.get(&format!("ota.channels.{channel}"))))
    }
}

/// Adds the OTA channel of the release stage to an `Info.plist`.
pub(crate) fn bind_ios_channel(mut plist: String, opts: &ShipOptions) -> String {
    if let (Some(keys), Some(end)) = (channel_keys(opts), plist.rfind("</dict>")) {
        let xml: String = keys
            .iter()
            .map(|(key, _, value)| {
                format!("    <key>{key}</key>\n    <string>{}</string>\n", xml_escape(value))
            })
            .collect();
        plist.insert_str(end, &xml);
    }
    plist
}

/// Adds the OTA channel of the release stage to an `AndroidManifest.xml`.
pub(crate) fn bind_android_channel(mut manifest: String, opts: &ShipOptions) -> String {
    if let (Some(keys), Some(end)) = (channel_keys(opts), manifest.rfind("    </application>")) {
        let xml: String = keys
            .iter()
            .map(|(_, name, value)| {
                format!(
                    "        <meta-data android:name=\"{name}\" android:value=\"{}\" />\n",
                    xml_escape(value)
                )
            })
            .collect();
        manifest.insert_str(end, &xml);
    }
    manifest
}

/// `(Info.plist key, Android meta-data name, value)` of everything that binds an app to a channel.
fn channel_keys(opts: &ShipOptions) -> Option<Vec<(&'static str, &'static str, String)>> {
    let config = ScionToml::load(&opts.project_root).unwrap_or_default();
    let (channel, location) = opts.stage?.channel_in(&config)?;
    let mut keys = vec![("ScionOtaChannel", "scion.ota_channel", channel.to_string())];
    if let Some(url) = location.filter(|location| location.starts_with("https://")) {
        keys.push(("ScionOtaUrl", "scion.ota_url", url));
    }
    Some(keys)
}

/// Release settings from the command line, then the environment, then `scion.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReleaseSettings {
    /// Apple Developer team (`[ios] team_id`).
    pub team_id: Option<String>,
    /// Keychain identity to sign with (`[ios] signing_identity`).
    pub signing_identity: Option<String>,
    /// Local `.xcframework`s to link (`[ios] xcframeworks`).
    pub xcframeworks: Vec<PathBuf>,
    /// More Apple frameworks to link (`[ios] frameworks`).
    pub frameworks: Vec<String>,
    /// App icon, a 1024-pixel PNG (`[app] icon`).
    pub icon: Option<PathBuf>,
    /// Whether the app's code ships as `app.wasm` (`[ship] guest`, `--guest` or `--wasm`).
    pub has_guest: bool,
}

impl ReleaseSettings {
    /// Resolves the settings for `opts`, filling in the options `scion.toml` provides.
    pub fn resolve(opts: &mut ShipOptions) -> Result<Self, String> {
        let config = ScionToml::load(&opts.project_root)?;
        let pick = |flag: &Option<String>, var: &str, path: &str| {
            flag.clone()
                .or_else(|| std::env::var(var).ok().filter(|v| !v.trim().is_empty()))
                .or_else(|| config.get(path))
        };
        let settings = Self {
            team_id: pick(&opts.team_id, "SCION_IOS_TEAM_ID", "ios.team_id"),
            signing_identity: pick(
                &opts.signing_identity,
                "SCION_IOS_IDENTITY",
                "ios.signing_identity",
            ),
            xcframeworks: config
                .list("ios.xcframeworks")
                .iter()
                .map(|path| absolute(&opts.project_root.join(path)))
                .collect(),
            frameworks: config.list("ios.frameworks"),
            icon: config.get("app.icon").map(|path| opts.project_root.join(path)),
            has_guest: opts.wasm.is_some()
                || opts.guest.is_some()
                || config.get("ship.guest").is_some(),
        };
        opts.guest = opts.guest.take().or_else(|| config.get("ship.guest"));
        opts.bundle_id = opts.bundle_id.take().or_else(|| config.get("app.bundle_id"));
        Ok(settings)
    }
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Compiles and signs the app's wasm guest, if it has one, into `staging` for `opts` to embed.
/// Returns the SHA-256 of its `app.wasm`.
///
/// The runtime only boots a signed guest, so this fails without `SCION_SIGNING_KEY_FILE`.
pub fn prepare_guest(
    opts: &mut ShipOptions,
    settings: &ReleaseSettings,
    staging: &Path,
) -> Result<Option<String>, String> {
    if !settings.has_guest {
        return Ok(None);
    }
    let key = crate::ota::read_key("SCION_SIGNING_KEY_FILE").map_err(|e| {
        format!("SCION_SIGNING_KEY_FILE: {e}; a device ignores an app.wasm that is not signed")
    })?;
    let wasm = match (&opts.wasm, &opts.guest) {
        (Some(path), _) => {
            fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?
        }
        (None, Some(package)) => {
            crate::web::guest_at(&opts.project_root, package).map_err(|e| e.to_string())?
        }
        (None, None) => return Ok(None),
    };
    crate::ota::require_wasm(&wasm)?;
    let dir = staging.join("guest");
    crate::ota::write_bundle(&dir, &wasm, &sign_patch(&key, &opts.version, &wasm))?;
    opts.guest_dir = Some(dir);
    Ok(Some(sha256_hex(&wasm)))
}

/// Copies the guest files in `from` to `to`.
pub(crate) fn copy_guest(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("failed to create {}: {e}", to.display()))?;
    for file in GUEST_FILES {
        fs::copy(from.join(file), to.join(file))
            .map_err(|e| format!("failed to copy {file} to {}: {e}", to.display()))?;
    }
    Ok(())
}

/// Runs `command` quietly. If it fails, the error ends with the last of its output.
pub(crate) fn run_logged(command: &mut Command, name: &str) -> Result<(), String> {
    const SHOWN_LINES: usize = 40;
    let output = command
        .output()
        .map_err(|e| format!("failed to run {name}: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let log = [output.stdout, output.stderr].concat();
    let log = String::from_utf8_lossy(&log);
    let lines: Vec<&str> = log.lines().filter(|line| !line.trim().is_empty()).collect();
    let tail = &lines[lines.len().saturating_sub(SHOWN_LINES)..];
    Err(format!("{name} failed ({}):\n{}", output.status, tail.join("\n")))
}

/// Whether a release can reuse a cached native shell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case", tag = "result")]
pub enum CacheDecision {
    /// It can.
    Hit,
    /// The shell has to be built.
    Miss {
        /// Why.
        reason: String,
    },
}

impl From<&Result<CachedShell, String>> for CacheDecision {
    fn from(shell: &Result<CachedShell, String>) -> Self {
        match shell {
            Ok(_) => Self::Hit,
            Err(reason) => Self::Miss {
                reason: reason.clone(),
            },
        }
    }
}

/// What a release changes in a cached shell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShellChanges {
    /// A different `app.wasm`.
    pub guest: bool,
    /// A different version or build number.
    pub version: bool,
}

/// One step of a release, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShipStep {
    /// Build with `[profile.dev]` and install on a simulator or emulator.
    DevBuild,
    /// Build and sign with Scion's own packager, without Xcode or Gradle.
    PackageDirectly,
    /// Generate the Xcode project in the cache.
    MaterializeXcodeProject,
    /// `xcodebuild archive`.
    XcodeArchive,
    /// `xcodebuild -exportArchive`.
    XcodeExportArchive,
    /// Cross-compile the Android libraries and generate the Gradle project in the cache.
    MaterializeGradleProject,
    /// `./gradlew bundleRelease` or `assembleRelease`.
    GradleBuild,
    /// Copy the cached shell to a work directory.
    UnpackShell,
    /// Replace `app.wasm` and its manifest.
    InjectGuest,
    /// Set the version and build number.
    SetVersion,
    /// Sign, replacing any signature.
    Sign,
    /// Zip the signed `.app` into an `.ipa`.
    PackageIpa,
    /// Audit the finished app as `scion doctor` does.
    Doctor,
    /// Add the finished app to the cache.
    StoreShell,
    /// Copy the finished app to the output directory.
    Deliver,
    /// Upload to App Store Connect.
    Upload,
}

/// Everything that decides the steps of a release.
#[derive(Clone, Copy, Debug)]
pub struct PlanInput {
    /// Platform being shipped.
    pub platform: ShipPlatform,
    /// What a cached shell needs changed, or `None` without one.
    pub cached: Option<ShellChanges>,
    /// Whether to build with Xcode or Gradle on a miss.
    pub use_native_tool: bool,
    /// Whether to upload the result.
    pub upload: bool,
}

/// Plans a release.
///
/// Writing anything into a signed app invalidates its signature, so on a hit any change is followed
/// by [`ShipStep::Sign`] before the app is packaged.
pub fn plan_steps(input: &PlanInput) -> Vec<ShipStep> {
    use ShipStep::*;
    let is_ios = input.platform == ShipPlatform::Ios;
    let mut steps = Vec::new();
    match input.cached {
        Some(changes) => {
            steps.push(UnpackShell);
            if changes.guest {
                steps.push(InjectGuest);
            }
            if changes.version {
                steps.push(SetVersion);
            }
            if changes != ShellChanges::default() {
                steps.push(Sign);
                if is_ios {
                    steps.push(PackageIpa);
                }
            }
            steps.push(Doctor);
        }
        None => {
            match (is_ios, input.use_native_tool) {
                (_, false) => steps.push(PackageDirectly),
                (true, true) => {
                    steps.extend([MaterializeXcodeProject, XcodeArchive, XcodeExportArchive]);
                }
                (false, true) => steps.extend([MaterializeGradleProject, GradleBuild, Sign]),
            }
            steps.extend([Doctor, StoreShell]);
        }
    }
    steps.push(Deliver);
    if input.upload && is_ios {
        steps.push(Upload);
    }
    steps
}

/// Structured JSON summary returned by [`run_release`].
#[derive(Clone, Debug, Serialize)]
pub struct ReleaseReport {
    /// `true` when the release succeeded.
    pub ok: bool,
    /// Stage released.
    pub stage: BuildStage,
    /// Platform released.
    pub platform: ShipPlatform,
    /// Package released.
    pub package: String,
    /// Bundle or application ID.
    pub bundle_id: String,
    /// OTA channel the app follows.
    pub ota_channel: Option<&'static str>,
    /// Native fingerprint. Empty for a dev build.
    pub native_fingerprint: String,
    /// Whether the native shell came from the cache. `None` for a dev build.
    pub cache: Option<CacheDecision>,
    /// Steps run, or that would run.
    pub steps: Vec<ShipStep>,
    /// Whether this was a dry run.
    pub dry_run: bool,
    /// Audit of the finished app.
    pub doctor: Vec<DoctorCheck>,
    /// Pre-flight gate details.
    pub preflight: Option<PreflightReport>,
    /// Release artifacts.
    pub artifacts: Vec<ShippedArtifact>,
    /// Advisory notices.
    pub notes: Vec<String>,
}

/// Runs `scion ship --stage`.
pub fn run_release(opts: &ShipOptions) -> Result<ReleaseReport, String> {
    run_release_in(opts, &scion_home())
}

/// Like [`run_release`], with the cache under `scion_home` instead of `~/.scion`.
pub fn run_release_in(opts: &ShipOptions, scion_home: &Path) -> Result<ReleaseReport, String> {
    let stage = opts.stage.ok_or("no release stage given")?;
    let mut opts = opts.clone();
    let settings = ReleaseSettings::resolve(&mut opts)?;
    let mut report = ReleaseReport {
        ok: true,
        stage,
        platform: opts.platform,
        package: opts.package.clone(),
        bundle_id: opts.resolved_bundle_id(),
        ota_channel: stage.ota_channel(),
        native_fingerprint: String::new(),
        cache: None,
        steps: vec![ShipStep::DevBuild],
        dry_run: opts.dry_run,
        doctor: Vec::new(),
        preflight: None,
        artifacts: Vec::new(),
        notes: Vec::new(),
    };
    if stage == BuildStage::Dev {
        if !opts.dry_run {
            run_dev(&DevOptions {
                platform: opts.platform.as_str().to_string(),
                package: opts.package.clone(),
                project_root: opts.project_root.clone(),
                once: true,
                initial_screen: None,
            })?;
        }
        return Ok(report);
    }
    validate(&opts, stage)?;

    let (fingerprint, dir, shell) = find_shell(&opts, &settings, stage, scion_home)?;
    report.native_fingerprint = fingerprint;
    report.cache = Some(CacheDecision::from(&shell));

    let use_native_tool = use_native_tool(&opts, &settings);
    if shell.is_err() && !use_native_tool {
        report.notes.push(missing_tool_note(&opts)?);
    }
    if opts.ad_hoc {
        report.notes.push("ad-hoc signed: for local validation, not for a store".to_string());
    }

    // A hit compiles nothing native, so it needs neither `cargo check` nor the native toolchain, which
    // a dry run leaves out too.
    let preflight = run_preflight(&ShipOptions {
        static_check_only: opts.static_check_only || shell.is_ok(),
        dry_run: opts.dry_run || shell.is_ok(),
        ..opts.clone()
    })?;

    let staging = TempDirGuard::new("release")?;
    let wasm_sha256 = if opts.dry_run {
        None
    } else {
        prepare_guest(&mut opts, &settings, staging.path())?
    };
    let changes = shell.as_ref().ok().map(|shell| {
        let record = &shell.record;
        ShellChanges {
            // The guest's manifest is signed for one version.
            guest: settings.has_guest
                && (record.wasm_sha256 != wasm_sha256 || record.version != opts.version),
            version: (&record.version, record.build_number) != (&opts.version, opts.build_number),
        }
    });
    report.steps = plan_steps(&PlanInput {
        platform: opts.platform,
        cached: changes,
        use_native_tool,
        upload: opts.upload,
    });
    report.preflight = Some(preflight.clone());
    if opts.dry_run {
        return Ok(report);
    }

    if let Ok(shell) = &shell {
        shell.touch();
    } else {
        shell_cache::reset(&dir)?;
    }
    let plugins = discover_app_plugins(&opts.project_root, &opts.package)?;
    let steps = report.steps.clone();
    let mut job = Job {
        opts: &opts,
        settings: &settings,
        stage,
        plugins,
        preflight,
        dir,
        shell: shell.ok(),
        wasm_sha256,
        work: staging.path().to_path_buf(),
        artifact: PathBuf::new(),
        report: &mut report,
    };
    for step in steps {
        eprintln!("scion ship: {}", step_name(step));
        job.run(step)?;
    }
    Ok(report)
}

fn step_name(step: ShipStep) -> String {
    serde_json::to_value(step)
        .ok()
        .and_then(|name| name.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Rejects combinations of options that cannot lead to the stage's store.
fn validate(opts: &ShipOptions, stage: BuildStage) -> Result<(), String> {
    if opts.cloud {
        return Err("--cloud cannot be combined with --stage".to_string());
    }
    if opts.upload && opts.ad_hoc {
        return Err("App Store Connect does not accept ad-hoc signed apps".to_string());
    }
    if opts.android_format == AndroidFormat::Apk
        && opts.platform == ShipPlatform::Android
        && stage == BuildStage::Production
    {
        return Err("Google Play takes production releases as .aab, not .apk".to_string());
    }
    let profile = verify_release_profile(&opts.project_root);
    if stage == BuildStage::Production && !profile.has_strip_symbols {
        return Err(format!(
            "production releases need strip = \"symbols\": {}",
            profile.detail
        ));
    }
    Ok(())
}

/// The native fingerprint of a release, and whether a cached shell fits it.
pub fn cache_decision(
    opts: &ShipOptions,
    scion_home: &Path,
) -> Result<(String, CacheDecision), String> {
    let stage = opts.stage.ok_or("no release stage given")?;
    let mut opts = opts.clone();
    let settings = ReleaseSettings::resolve(&mut opts)?;
    let (fingerprint, _, shell) = find_shell(&opts, &settings, stage, scion_home)?;
    Ok((fingerprint, CacheDecision::from(&shell)))
}

/// A release's native fingerprint, its cache entry, and the shell it can reuse from there or why
/// there is none.
fn find_shell(
    opts: &ShipOptions,
    settings: &ReleaseSettings,
    stage: BuildStage,
    scion_home: &Path,
) -> Result<(String, PathBuf, Result<CachedShell, String>), String> {
    let fingerprint = collect_inputs(opts, settings, SourceCoverage::UnlessGuest)?.digest();
    let dir = shell_cache::entry_dir(scion_home, stage, opts.platform, &fingerprint);
    let shell = if opts.force_rebuild {
        Err("--force-rebuild".to_string())
    } else {
        shell_cache::lookup(&dir, &fingerprint)
    };
    let shell = shell.and_then(|shell| {
        // The name is in a string pool that cannot be edited in place.
        if shell.record.version != opts.version && shell.record.artifact.ends_with(".apk") {
            return Err("an .apk cannot be given a new version name".to_string());
        }
        Ok(shell)
    });
    Ok((fingerprint, dir, shell))
}

/// Whether a miss is built with Xcode or Gradle.
fn use_native_tool(opts: &ShipOptions, settings: &ReleaseSettings) -> bool {
    match opts.platform {
        // Xcode signs with the team's own certificates.
        ShipPlatform::Ios => {
            !opts.ad_hoc
                && !has_signing_files(opts)
                && settings.team_id.is_some()
                && xcode::xcodebuild_available()
        }
        ShipPlatform::Android => gradle::find_gradle().is_some(),
    }
}

/// Whether the user gave a certificate as a file, which `apple-codesign` signs with.
fn has_signing_files(opts: &ShipOptions) -> bool {
    opts.p12_path.is_some()
        || opts.cert_path.is_some()
        || ["SCION_IOS_P12_PATH", "SCION_IOS_CERT_PATH"]
            .iter()
            .any(|var| std::env::var_os(var).is_some())
}

/// Explains that a build does without Xcode or Gradle, or why it cannot.
fn missing_tool_note(opts: &ShipOptions) -> Result<String, String> {
    let plugins = discover_app_plugins(&opts.project_root, &opts.package)?;
    let (tool, needs_it): (&str, fn(&PluginManifest) -> bool) = match opts.platform {
        ShipPlatform::Ios => ("Xcode and [ios] team_id", |p| p.ios.xcframework_url.is_some()),
        ShipPlatform::Android => ("Gradle", |p| p.android.aar_url.is_some()),
    };
    match plugins.iter().find(|plugin| needs_it(plugin)) {
        Some(plugin) => Err(format!(
            "plugin '{}' links a vendor SDK, which takes {tool} to package",
            plugin.name
        )),
        None => Ok(format!("packaged without {tool}")),
    }
}

/// A release in progress.
struct Job<'a> {
    opts: &'a ShipOptions,
    settings: &'a ReleaseSettings,
    stage: BuildStage,
    plugins: Vec<PluginManifest>,
    preflight: PreflightReport,
    /// Cache entry.
    dir: PathBuf,
    shell: Option<CachedShell>,
    wasm_sha256: Option<String>,
    /// Temporary directory.
    work: PathBuf,
    /// The app as built so far.
    artifact: PathBuf,
    report: &'a mut ReleaseReport,
}

impl Job<'_> {
    fn run(&mut self, step: ShipStep) -> Result<(), String> {
        match step {
            ShipStep::DevBuild => Ok(()),
            ShipStep::PackageDirectly => self.package_directly(),
            ShipStep::MaterializeXcodeProject => {
                let build = self.build_dir();
                xcode::write_project(&build, self.opts, self.settings)?;
                let team = self.settings.team_id.as_deref().unwrap_or_default();
                xcode::write_file(&build.join("ExportOptions.plist"), export_options(team).as_bytes())
            }
            ShipStep::XcodeArchive => run_logged(
                Command::new("xcodebuild").args(archive_args(&self.build_dir())),
                "xcodebuild archive",
            ),
            ShipStep::XcodeExportArchive => {
                let build = self.build_dir();
                run_logged(
                    Command::new("xcodebuild").args(export_args(&build)),
                    "xcodebuild -exportArchive",
                )?;
                self.artifact = find_by_extension(&build.join("export"), "ipa")?;
                Ok(())
            }
            ShipStep::MaterializeGradleProject => {
                let sdk = find_android_sdk().ok_or("ANDROID_HOME not found")?;
                let mut symbols = crate::symbols::manifest(&self.opts.project_root, &self.opts.package);
                let libs = compile_android_libs(self.opts, &sdk, &mut symbols)?;
                crate::symbols::write_manifest(&self.opts.project_root, &mut symbols)?;
                gradle::write_project(&self.build_dir(), self.opts, &libs)
            }
            ShipStep::GradleBuild => {
                let built = gradle::build(&self.build_dir(), self.opts)?;
                self.artifact = self.work.join(file_name(&built));
                copy_file(&built, &self.artifact)
            }
            ShipStep::UnpackShell => self.unpack_shell(),
            ShipStep::InjectGuest => self.inject_guest(),
            ShipStep::SetVersion => self.set_version(),
            ShipStep::Sign => self.sign(),
            ShipStep::PackageIpa => {
                self.artifact = self.work.join(format!("{}.ipa", self.opts.package));
                package_ipa(&self.work.join("app"), &self.artifact).map(|_| ())
            }
            ShipStep::Doctor => self.doctor(),
            ShipStep::StoreShell => self.store_shell(),
            ShipStep::Deliver => self.deliver(),
            ShipStep::Upload => {
                let note = upload_ipa(&self.artifact)?;
                self.report.notes.push(note);
                Ok(())
            }
        }
    }

    fn build_dir(&self) -> PathBuf {
        self.dir.join("build")
    }

    fn package_directly(&mut self) -> Result<(), String> {
        let opts = ShipOptions {
            out_dir: self.build_dir().join("out"),
            upload: false,
            export_archive: false,
            ..self.opts.clone()
        };
        let ship = match opts.platform {
            ShipPlatform::Ios => ship_ios,
            ShipPlatform::Android => ship_android,
        };
        let shipped = ship(&opts, self.preflight.clone())?;
        self.report.notes.extend(shipped.notes);
        self.artifact = shipped
            .artifacts
            .iter()
            .find(|artifact| matches!(artifact.kind.as_str(), "ipa" | "apk" | "aab"))
            .map(|artifact| PathBuf::from(&artifact.path))
            .ok_or("the packager produced no app")?;
        Ok(())
    }

    fn unpack_shell(&mut self) -> Result<(), String> {
        let shell = self.shell.as_ref().ok_or("no cached shell to unpack")?;
        let cached = shell.artifact();
        self.artifact = self.work.join(file_name(&cached));
        copy_file(&cached, &self.artifact)?;
        match self.opts.platform {
            ShipPlatform::Ios => unzip(&self.artifact, &self.work.join("app")),
            ShipPlatform::Android => Ok(()),
        }
    }

    /// The unpacked iOS app.
    fn app(&self) -> Result<PathBuf, String> {
        find_by_extension(&self.work.join("app/Payload"), "app")
    }

    /// Prefix of an Android package's own files.
    fn module(&self) -> &'static str {
        match self.opts.android_format {
            AndroidFormat::Aab => "base/",
            AndroidFormat::Apk => "",
        }
    }

    fn inject_guest(&mut self) -> Result<(), String> {
        let guest = self.opts.guest_dir.as_ref().ok_or("no app.wasm to inject")?;
        match self.opts.platform {
            ShipPlatform::Ios => copy_guest(guest, &self.app()?),
            ShipPlatform::Android => {
                let assets = format!("{}assets", self.module());
                copy_guest(guest, &self.work.join("patch").join(&assets))?;
                self.update_package(&GUEST_FILES.map(|file| format!("{assets}/{file}")))
            }
        }
    }

    fn set_version(&mut self) -> Result<(), String> {
        let (version, build) = (&self.opts.version, self.opts.build_number);
        if self.opts.platform == ShipPlatform::Ios {
            return set_plist_version(&self.app()?.join("Info.plist"), version, build);
        }
        let entry = match self.opts.android_format {
            AndroidFormat::Aab => "base/manifest/AndroidManifest.xml",
            AndroidFormat::Apk => "AndroidManifest.xml",
        };
        let output = Command::new("unzip")
            .arg("-p")
            .args([self.artifact.as_path(), Path::new(entry)])
            .output()
            .map_err(|e| format!("failed to run unzip: {e}"))?;
        if !output.status.success() {
            return Err(format!("{} has no {entry}", self.artifact.display()));
        }
        let manifest = match self.opts.android_format {
            AndroidFormat::Aab => set_bundle_version(&output.stdout, build, version)?,
            AndroidFormat::Apk => set_apk_version_code(&output.stdout, build)?,
        };
        xcode::write_file(&self.work.join("patch").join(entry), &manifest)?;
        self.update_package(&[entry.to_string()])
    }

    /// Replaces `entries` of the Android package with the files under `patch/`.
    fn update_package(&self, entries: &[String]) -> Result<(), String> {
        run_logged(
            Command::new("zip")
                .arg("-q")
                .arg(&self.artifact)
                .args(entries)
                .current_dir(self.work.join("patch")),
            "zip",
        )
    }

    fn sign(&mut self) -> Result<(), String> {
        if self.opts.platform == ShipPlatform::Ios {
            return self.sign_app();
        }
        // A package may only carry the signature of what is in it now.
        let _ = Command::new("zip")
            .args(["-q", "-d"])
            .arg(&self.artifact)
            .args(["META-INF/*.SF", "META-INF/*.RSA", "META-INF/*.EC", "META-INF/MANIFEST.MF"])
            .output();
        match self.opts.android_format {
            AndroidFormat::Aab => sign_aab(&self.artifact, self.opts),
            AndroidFormat::Apk => {
                let signed = self.work.join(format!("{}-signed.apk", self.opts.package));
                sign_apk(&self.artifact, &signed, self.opts)?;
                self.artifact = signed;
                Ok(())
            }
        }
    }

    fn sign_app(&self) -> Result<(), String> {
        let app = self.app()?;
        let entitlements = self.dir.join("Entitlements.plist");
        if has_signing_files(self.opts) || find_tool_in_path("codesign").is_none() {
            let xml = fs::read_to_string(&entitlements).map_err(|e| e.to_string())?;
            let signing = resolve_ios_signing(self.opts)?;
            return sign_ios_app_bundle_with(&app, &signing, Some(&xml)).map(|_| ());
        }
        let identity = match &self.settings.signing_identity {
            Some(identity) => identity,
            None if self.opts.ad_hoc => "-",
            None => "Apple Distribution",
        };
        run_logged(
            Command::new("codesign").args(codesign_args(identity, &entitlements, &app)),
            "codesign",
        )
        .map_err(|e| format!("{e}\nset [ios] signing_identity, or pass --force-rebuild"))?;
        run_logged(
            Command::new("codesign").args(["--verify", "--strict"]).arg(&app),
            "codesign --verify",
        )
    }

    fn doctor(&mut self) -> Result<(), String> {
        let unpacked = self.work.join("audit");
        unzip(&self.artifact, &unpacked)?;
        let (name, audit) = match self.opts.platform {
            ShipPlatform::Ios => {
                let app = find_by_extension(&unpacked.join("Payload"), "app")?;
                ("ios-app", audit_ios_app(&app, &self.plugins))
            }
            ShipPlatform::Android => ("android-package", audit_android_package(&unpacked)),
        };
        self.report.doctor.push(store_check(name, audit.clone()));
        require(audit)
    }

    fn store_shell(&mut self) -> Result<(), String> {
        if self.opts.platform == ShipPlatform::Ios {
            let app = find_by_extension(&self.work.join("audit/Payload"), "app")?;
            let entitlements = signed_entitlements(&app)
                .unwrap_or_else(|| xcode::entitlements_plist(&self.plugins).into_bytes());
            xcode::write_file(&self.dir.join("Entitlements.plist"), &entitlements)?;
        }
        let shell = shell_cache::store(
            &self.dir,
            &self.artifact,
            ShellRecord {
                fingerprint: self.report.native_fingerprint.clone(),
                package: self.opts.package.clone(),
                version: self.opts.version.clone(),
                build_number: self.opts.build_number,
                wasm_sha256: self.wasm_sha256.clone(),
                ..ShellRecord::default()
            },
        )?;
        self.artifact = shell.artifact();

        // Keep the project and the symbols, not what they were built from.
        let build = self.build_dir();
        let archive = build.join(ARCHIVE);
        if self.stage == BuildStage::Production && archive.is_dir() {
            fs::rename(&archive, self.dir.join(ARCHIVE)).map_err(|e| e.to_string())?;
        }
        for leftover in [ARCHIVE, "DerivedData", "export", "out", "build", ".gradle", "src/main/jniLibs"] {
            let _ = fs::remove_dir_all(build.join(leftover));
        }
        Ok(())
    }

    fn deliver(&mut self) -> Result<(), String> {
        let out = &self.opts.out_dir;
        let extension = self.artifact.extension().unwrap_or_default().to_string_lossy().into_owned();
        let delivered = out.join(format!("{}.{extension}", self.opts.package));
        copy_file(&self.artifact, &delivered)?;
        self.report.artifacts.push(shipped(&extension, &delivered)?);
        self.artifact = delivered;

        // Symbolicating a crash takes the .dSYM of that very build, which a prune may evict.
        let archive = self.dir.join(ARCHIVE);
        if archive.is_dir() {
            let kept = out.join(format!("{}-{}.xcarchive", self.opts.package, self.opts.build_number));
            let _ = fs::remove_dir_all(&kept);
            run_logged(Command::new("cp").arg("-R").args([&archive, &kept]), "cp")?;
            self.report.notes.push(format!("kept debug symbols in {}", kept.display()));
        }
        Ok(())
    }
}

/// File name of the Xcode archive, in a build directory or cache entry.
const ARCHIVE: &str = "App.xcarchive";

/// Arguments that make `codesign` replace the signature of `app`.
pub fn codesign_args(identity: &str, entitlements: &Path, app: &Path) -> Vec<String> {
    vec![
        "--force".to_string(),
        "--sign".to_string(),
        identity.to_string(),
        "--entitlements".to_string(),
        entitlements.display().to_string(),
        app.display().to_string(),
    ]
}

/// Arguments that make `xcodebuild` archive the project in `build`.
pub fn archive_args(build: &Path) -> Vec<String> {
    let path = |name: &str| build.join(name).display().to_string();
    let mut args: Vec<String> = [
        "archive",
        "-project",
        &path("App.xcodeproj"),
        "-scheme",
        xcode::SCHEME,
        "-configuration",
        "Release",
        "-destination",
        "generic/platform=iOS",
        "-archivePath",
        &path(ARCHIVE),
        "-derivedDataPath",
        &path("DerivedData"),
    ]
    .map(str::to_string)
    .to_vec();
    args.extend(provisioning_args());
    args
}

/// Arguments that make `xcodebuild` export the archive in `build` as an `.ipa`.
pub fn export_args(build: &Path) -> Vec<String> {
    let path = |name: &str| build.join(name).display().to_string();
    let mut args: Vec<String> = [
        "-exportArchive",
        "-archivePath",
        &path(ARCHIVE),
        "-exportPath",
        &path("export"),
        "-exportOptionsPlist",
        &path("ExportOptions.plist"),
    ]
    .map(str::to_string)
    .to_vec();
    args.extend(provisioning_args());
    args
}

/// Lets Xcode fetch the certificates and profiles it needs, as the App Store Connect key if one is
/// configured.
fn provisioning_args() -> Vec<String> {
    let mut args = vec!["-allowProvisioningUpdates".to_string()];
    if let Ok(asc) = resolve_asc_credentials() {
        let key = absolute(&asc.private_key_path).display().to_string();
        for (flag, value) in [
            ("-authenticationKeyPath", key),
            ("-authenticationKeyID", asc.key_id),
            ("-authenticationKeyIssuerID", asc.issuer_id),
        ] {
            args.extend([flag.to_string(), value]);
        }
    }
    args
}

/// The `ExportOptions.plist` of an App Store Connect build, which TestFlight takes too.
pub fn export_options(team_id: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>method</key>
    <string>app-store-connect</string>
    <key>destination</key>
    <string>export</string>
    <key>teamID</key>
    <string>{}</string>
    <key>signingStyle</key>
    <string>automatic</string>
    <key>uploadSymbols</key>
    <true/>
    <key>manageAppVersionAndBuildNumber</key>
    <false/>
</dict>
</plist>
"#,
        xml_escape(team_id)
    )
}

/// Sets `CFBundleShortVersionString` and `CFBundleVersion` in an `Info.plist` of either encoding.
pub fn set_plist_version(path: &Path, version: &str, build: u32) -> Result<(), String> {
    let fail = |e: plist::Error| format!("failed to update {}: {e}", path.display());
    let mut info = plist::Value::from_file(path).map_err(fail)?;
    let keys = info
        .as_dictionary_mut()
        .ok_or_else(|| format!("{} is not a dictionary", path.display()))?;
    keys.insert("CFBundleShortVersionString".into(), version.into());
    keys.insert("CFBundleVersion".into(), build.to_string().into());
    info.to_file_xml(path).map_err(fail)
}

/// The entitlements in the signature of `app`, which Xcode adds to when it signs for a store.
fn signed_entitlements(app: &Path) -> Option<Vec<u8>> {
    let output = Command::new("codesign")
        .args(["-d", "--entitlements", "-", "--xml"])
        .arg(app)
        .output()
        .ok()?;
    let is_plist = plist::Value::from_reader(std::io::Cursor::new(&output.stdout)).is_ok();
    (output.status.success() && is_plist).then_some(output.stdout)
}

/// Audits a finished, signed `.app`.
pub fn audit_ios_app(app: &Path, plugins: &[PluginManifest]) -> Audit {
    let mut audit = Audit::default();
    let mut add = |found: Audit| {
        audit.errors.extend(found.errors);
        audit.warnings.extend(found.warnings);
    };
    let error = |message: String| Audit {
        errors: vec![message],
        ..Audit::default()
    };

    // Xcode writes binary property lists.
    match plist::Value::from_file(app.join("Info.plist")) {
        Err(e) => add(error(format!("Info.plist: {e}"))),
        Ok(info) => {
            let mut xml = Vec::new();
            match info.to_writer_xml(&mut xml) {
                Ok(()) => add(audit_info_plist(&String::from_utf8_lossy(&xml))),
                Err(e) => add(error(format!("Info.plist: {e}"))),
            }
            let text = |key: &str| {
                let value = info.as_dictionary().and_then(|keys| keys.get(key));
                value.and_then(plist::Value::as_string).unwrap_or_default()
            };
            match fs::read(app.join(text("CFBundleExecutable"))) {
                Ok(binary) => add(audit_macho(&binary, text("MinimumOSVersion"))),
                Err(e) => add(error(format!("executable: {e}"))),
            }
        }
    }
    match fs::read_to_string(app.join("PrivacyInfo.xcprivacy")) {
        Ok(xml) => add(audit_privacy_manifest(&xml, plugins)),
        Err(e) => add(error(format!("PrivacyInfo.xcprivacy: {e}"))),
    }
    if !app.join("_CodeSignature/CodeResources").is_file() {
        add(error("the app is not signed".to_string()));
    }
    audit
}

/// Audits an unzipped `.apk` or `.aab`.
pub fn audit_android_package(unpacked: &Path) -> Audit {
    let mut audit = Audit::default();
    let libraries = find_native_libraries(unpacked);
    if libraries.is_empty() {
        audit.errors.push("the package holds no native library".to_string());
    }
    for library in libraries {
        audit.errors.extend(audit_elf(&library).errors);
    }
    audit
}

/// Unzips `archive` into a new directory `dir`.
fn unzip(archive: &Path, dir: &Path) -> Result<(), String> {
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
    for entry in inspect_zip_entries(archive)? {
        safe_extract_path(dir, &entry)?;
    }
    run_logged(Command::new("unzip").arg("-q").arg(archive).arg("-d").arg(dir), "unzip")
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("failed to copy {}: {e}", from.display());
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(fail)?;
    }
    fs::copy(from, to).map_err(fail).map(|_| ())
}

/// The one entry of `dir` with `extension`.
fn find_by_extension(dir: &Path, extension: &str) -> Result<PathBuf, String> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == extension))
        .ok_or_else(|| format!("no .{extension} in {}", dir.display()))
}
