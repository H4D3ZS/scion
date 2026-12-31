//! `native_fingerprint`: the SHA-256 of everything that goes into an app's native shell. Two ships
//! with the same fingerprint can share one signed shell.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use scion_wasm_abi::native_abi_fingerprint;

use crate::app_assets;
use crate::build_cache::cargo_configs;
use crate::paths::{find_android_sdk, latest_subdir};
use crate::plugin::{PluginManifest, discover_app_plugins, sha256_file, sha256_path_recursive};
use crate::release::ReleaseSettings;
use crate::scion_toml::ScionToml;
use crate::ship::{
    ShipOptions, ShipPlatform, generate_ios_privacy_manifest_for,
};

/// The labelled inputs of a fingerprint. Order and repetition do not matter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FingerprintInputs(BTreeSet<(String, String)>);

impl FingerprintInputs {
    /// Adds one input.
    pub fn add(&mut self, label: impl Into<String>, value: impl Into<String>) {
        self.0.insert((label.into(), value.into()));
    }

    /// The value of the input `label`, the first where it has several.
    pub fn get(&self, label: &str) -> Option<&str> {
        self.0.iter().find(|(name, _)| name == label).map(|(_, value)| value.as_str())
    }

    /// The fingerprint, as lowercase hex.
    pub fn digest(&self) -> String {
        let mut message = Vec::from(*b"scion-native-fingerprint-v1\n");
        for (label, value) in &self.0 {
            // Lengths keep ("ab", "c") apart from ("a", "bc").
            for part in [label, value] {
                message.extend_from_slice(&(part.len() as u64).to_le_bytes());
                message.extend_from_slice(part.as_bytes());
            }
        }
        scion_ota::sha256_hex(&message)
    }

    /// Adds every setting of a `scion.toml` except the version and build number, which a cached shell
    /// can be given.
    pub fn add_settings(&mut self, config: &ScionToml) {
        for setting in config.settings() {
            if !setting.starts_with("app.version = ") && !setting.starts_with("app.build = ") {
                self.add("scion.toml", setting);
            }
        }
    }

    /// Adds plugin manifests, which pin the digests of their `.xcframework` and `.aar` archives.
    pub fn add_plugins(&mut self, plugins: &[PluginManifest]) {
        for plugin in plugins {
            let mut plugin = plugin.clone();
            plugin.ios.privacy_api_types.sort();
            plugin.android.permissions.sort();
            plugin.android.activities.sort();
            let json = serde_json::to_string(&plugin).unwrap_or_default();
            self.add(format!("plugin:{}", plugin.name), json);
        }
    }

    /// Adds what `rustc -vV` prints, and what `env` holds that changes a build: compiler flags,
    /// Cargo profile and target settings, and another compiler, linker or C toolchain.
    pub fn add_toolchain(
        &mut self,
        rustc: String,
        env: impl IntoIterator<Item = (OsString, OsString)>,
    ) {
        self.add("rustc", rustc);
        let prefixes = [
            "RUSTC",
            "CARGO_PROFILE_",
            "CARGO_BUILD_RUSTC",
            "CARGO_TARGET_",
            "CC",
            "CFLAGS",
            "CXX",
            "AR_",
        ];
        for (name, value) in env {
            let name = name.to_string_lossy();
            let changes_build = name.ends_with("RUSTFLAGS")
                || (prefixes.iter().any(|prefix| name.starts_with(prefix))
                    && name != "CARGO_TARGET_DIR");
            if changes_build {
                self.add(format!("env:{name}"), value.to_string_lossy());
            }
        }
    }

    /// Adds the resolved version and checksum of every crate in a `Cargo.lock`.
    pub fn add_cargo_lock(&mut self, lock: &str) {
        for package in lock.split("[[package]]").skip(1) {
            let field = |key: &str| {
                package
                    .lines()
                    .find_map(|line| line.strip_prefix(key)?.strip_prefix(" = "))
                    .unwrap_or_default()
                    .trim_matches('"')
            };
            self.add(
                format!("crate:{}", field("name")),
                format!("{} {} {}", field("version"), field("source"), field("checksum")),
            );
        }
    }
}

/// Whether a fingerprint covers the app's own Rust code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceCoverage {
    /// Cover it unless the app ships its code as a wasm guest, which can replace it in the shell.
    UnlessGuest,
    /// Always cover it.
    Always,
}

/// Goes up when the way a shell is made or checked changes, and nothing else in the fingerprint does. Scion's own version
/// stays the same for weeks of changes.
const RULES: &str = "1";

/// Collects the native fingerprint inputs of the app `opts` ships.
///
/// The version and build number are left out, because a cached shell can be given new ones.
pub fn collect_inputs(
    opts: &ShipOptions,
    settings: &ReleaseSettings,
    coverage: SourceCoverage,
) -> Result<FingerprintInputs, String> {
    let root = &opts.project_root;
    let mut inputs = FingerprintInputs::default();
    let (workspace, crates) = local_crates(root, &opts.package)?.unwrap_or_else(|| {
        (
            workspace_root(root),
            BTreeMap::from([(opts.package.clone(), root.clone())]),
        )
    });
    inputs.add("scion", env!("CARGO_PKG_VERSION"));
    inputs.add("abi", native_abi_fingerprint());
    // A shell that was made under other rules is not reused, and neither are the checks it passed.
    inputs.add("rules", RULES);
    inputs.add("tools", crate::release::tools());
    let rustc = Command::new("rustc")
        .arg("-vV")
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .ok_or("cannot tell which compiler builds the app: `rustc -vV` failed")?;
    inputs.add_toolchain(
        String::from_utf8_lossy(&rustc.stdout).into_owned(),
        std::env::vars_os(),
    );
    inputs.add("package", &opts.package);
    inputs.add("bundle-id", opts.resolved_bundle_id());
    inputs.add("guest", settings.has_guest.to_string());
    inputs.add_settings(&ScionToml::load(root)?);

    let plugins = discover_app_plugins(root, &opts.package)?;
    inputs.add_plugins(&plugins);
    inputs.add(
        "PrivacyInfo.xcprivacy",
        generate_ios_privacy_manifest_for(&plugins),
    );
    if let Ok(lock) = fs::read_to_string(workspace.join("Cargo.lock")) {
        inputs.add_cargo_lock(&lock);
    }
    // Profiles, patches and compiler flags, none of which are in the app's own crate.
    let manifest = workspace.join("Cargo.toml");
    if manifest.is_file() {
        inputs.add("workspace-manifest", sha256_file(&manifest)?);
    }
    for (index, (_, config)) in cargo_configs(root, &|key| std::env::var_os(key))
        .iter()
        .enumerate()
    {
        inputs.add(
            format!("cargo-config:{index}"),
            scion_ota::sha256_hex(config.as_bytes()),
        );
    }
    if let Some(icon) = &opts.icon {
        inputs.add("icon", sha256_file(icon)?);
    }
    inputs.add("signing", signing_identity(opts, settings)?);

    match opts.platform {
        ShipPlatform::Ios => {
            // Its SDK and linker. Elsewhere than on a Mac there is none.
            if let Ok(xcode) = Command::new("xcodebuild").arg("-version").output() {
                inputs.add("xcode", String::from_utf8_lossy(&xcode.stdout));
            }
            for path in &settings.xcframeworks {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                inputs.add(format!("xcframework:{name}"), sha256_path_recursive(path)?);
            }
        }
        ShipPlatform::Android => {
            inputs.add("format", format!("{:?}", opts.android_format));
            for abi in &opts.android_abis {
                inputs.add("abi-filter", abi);
            }
            // Its path names the version.
            if let Some(ndk) = find_android_sdk().and_then(|sdk| latest_subdir(&sdk.join("ndk"))) {
                inputs.add("ndk", ndk.to_string_lossy());
            }
            inputs.add("android-runner", crate::android_package::runner_dex_sha256(root)?);
            // They are in the shell whether or not a guest brings the app's code.
            for (dir, plugin) in crate::plugin::app_plugin_crates(root, &opts.package)? {
                let adapter = dir.join("native/android");
                if adapter.is_dir() {
                    inputs.add(format!("android-adapter:{}", plugin.name), sha256_path_recursive(&adapter)?);
                }
            }
        }
    }

    if coverage == SourceCoverage::Always || !settings.has_guest {
        let output = crate::toolchain::reported_target_dir(root);
        for (name, dir) in &crates {
            add_files(&mut inputs, name, dir, dir, &crates, output.as_deref());
        }
    }
    // What stands in for crates.io in this repository. Cargo.lock does not hold it.
    for dir in crate::repository::look(root)?.vendored {
        inputs.add(format!("vendored:{}", dir.display()), sha256_path_recursive(&dir)?);
    }
    // What the native packages were resolved to. An app that is a member of a workspace can have them at the root, which
    // is no crate of its own.
    for lock in [crate::xcode::packages::LOCK, crate::gradle::LOCK] {
        let path = root.join(lock);
        if path.is_file() {
            inputs.add(format!("lock:{lock}"), sha256_file(&path)?);
        }
    }
    // A guest replaces the app's code in the shell, not its assets.
    for name in app_assets::list(root)? {
        inputs.add(format!("asset:{name}"), sha256_file(&root.join(&name))?);
    }
    Ok(inputs)
}

/// Identifies who signs the app without exposing a password or key.
fn signing_identity(opts: &ShipOptions, settings: &ReleaseSettings) -> Result<String, String> {
    let file = |flag: &Option<PathBuf>, var: &str| -> Result<String, String> {
        let path = flag.clone().or_else(|| std::env::var_os(var).map(PathBuf::from));
        path.map_or(Ok("none".to_string()), |path| sha256_file(&path))
    };
    Ok(match opts.platform {
        ShipPlatform::Ios => format!(
            "identity={} team={} p12={} cert={} profile={} ad-hoc={}",
            settings.signing_identity.as_deref().unwrap_or("none"),
            settings.team_id.as_deref().unwrap_or("none"),
            file(&opts.p12_path, "SCION_IOS_P12_PATH")?,
            file(&opts.cert_path, "SCION_IOS_CERT_PATH")?,
            file(&opts.provisioning_profile, "SCION_IOS_PROVISIONING_PROFILE")?,
            opts.ad_hoc,
        ),
        ShipPlatform::Android => format!(
            "keystore={} alias={} ad-hoc={}",
            file(&opts.keystore_path, "SCION_ANDROID_KEYSTORE_PATH")?,
            opts.keystore_alias
                .clone()
                .or_else(|| std::env::var("SCION_ANDROID_KEY_ALIAS").ok())
                .unwrap_or_default(),
            opts.ad_hoc,
        ),
    })
}

/// Files at the top of a crate that are inputs of their own, or none. Deeper down these are ordinary names.
const NOT_SOURCES: [&str; 3] = ["scion-abi.lock", "Cargo.lock", "scion.toml"];

/// Adds every file in `dir` of the crate at `root`. Whatever is left out could be included by a source, and a change of it would
/// ship an old package, so little is: the crates in `crates`, which are inputs of their own, `output`, where Cargo builds, and what
/// was built or generated, as far as Git has nothing of it.
fn add_files(inputs: &mut FingerprintInputs, label: &str, root: &Path, dir: &Path, crates: &BTreeMap<String, PathBuf>, output: Option<&Path>) {
    let mut add = |path: &Path| {
        if path.is_file()
            && let Ok(digest) = sha256_file(path)
        {
            let relative = path.strip_prefix(root).unwrap_or(path);
            inputs.add(format!("source:{label}:{}", relative.display()), digest);
        }
    };
    let (mut pending, mut seen) = (vec![dir.to_path_buf()], BTreeSet::new());
    while let Some(dir) = pending.pop() {
        // A link can lead to a directory, also to one above it.
        if !dir.canonicalize().is_ok_and(|real| seen.insert(real)) {
            continue;
        }
        let of_a_crate = dir.join("Cargo.toml").is_file();
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let (name, path) = (entry.file_name(), entry.path());
            let name = name.to_string_lossy();
            if [".git", ".DS_Store"].contains(&name.as_ref()) || (dir == root && NOT_SOURCES.contains(&name.as_ref())) {
                continue;
            }
            let generated = [".scion", "node_modules"].contains(&name.as_ref()) || (of_a_crate && ["target", "dist"].contains(&name.as_ref()));
            if !path.is_dir() {
                add(&path);
            } else if generated || output == Some(&path) {
                in_git(&path).iter().for_each(|file| add(file));
            } else if !crates.values().any(|other| *other == path) {
                pending.push(path);
            }
        }
    }
}

/// The files below `dir` that are in Git.
fn in_git(dir: &Path) -> Vec<PathBuf> {
    let listed = Command::new("git").arg("-C").arg(dir).args(["ls-files", "-z"]).output();
    let listed = listed.ok().filter(|out| out.status.success()).map(|out| String::from_utf8_lossy(&out.stdout).into_owned()).unwrap_or_default();
    listed.split('\0').filter(|file| !file.is_empty()).map(|file| dir.join(file)).collect()
}

/// The nearest directory from `root` up whose manifest has a `[workspace]`, or `root` itself.
pub(crate) fn workspace_root(root: &Path) -> PathBuf {
    let root = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    root.ancestors()
        .find(|dir| {
            fs::read_to_string(dir.join("Cargo.toml")).is_ok_and(|manifest| {
                manifest
                    .lines()
                    .any(|line| line.trim_start().starts_with("[workspace"))
            })
        })
        .unwrap_or(&root)
        .to_path_buf()
}

/// The workspace root, and the directories of `package` and the path dependencies it reaches, by
/// crate name. `None` when Cargo cannot resolve the project offline.
///
/// # Errors
/// When the lockfile does not have what a manifest asks for: the fingerprint would be of another app than the one that is built.
#[allow(clippy::type_complexity)]
pub(crate) fn local_crates(root: &Path, package: &str) -> Result<Option<(PathBuf, BTreeMap<String, PathBuf>)>, String> {
    let output = crate::lockfile::cargo().args(["metadata", "--offline", "--format-version", "1"]).current_dir(root).output();
    let Ok(output) = output else { return Ok(None) };
    if crate::lockfile::is_stale(&String::from_utf8_lossy(&output.stderr)) {
        return Err(crate::lockfile::refusal(root));
    }
    Ok(output.status.success().then(|| reached(&output.stdout, package)).flatten())
}

/// The workspace and the crates in what `cargo metadata` wrote.
fn reached(metadata: &[u8], package: &str) -> Option<(PathBuf, BTreeMap<String, PathBuf>)> {
    let metadata: serde_json::Value = serde_json::from_slice(metadata).ok()?;
    let packages = metadata["packages"].as_array()?;
    let nodes = metadata["resolve"]["nodes"].as_array()?;

    let mut pending = vec![packages.iter().find(|p| p["name"] == package)?["id"].as_str()?];
    let mut seen = BTreeSet::new();
    let mut found = BTreeMap::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(local) = packages
            .iter()
            .find(|p| p["id"] == id && p["source"].is_null())
        else {
            continue;
        };
        let dir = Path::new(local["manifest_path"].as_str()?).parent()?;
        found.insert(local["name"].as_str()?.to_string(), dir.to_path_buf());
        let node = nodes.iter().find(|n| n["id"] == id)?;
        pending.extend(
            node["dependencies"]
                .as_array()?
                .iter()
                .filter_map(|dep| dep.as_str()),
        );
    }
    Some((PathBuf::from(metadata["workspace_root"].as_str()?), found))
}
