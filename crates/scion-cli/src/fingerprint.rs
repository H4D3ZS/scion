//! `native_fingerprint`: the SHA-256 of everything that goes into an app's native shell. Two ships
//! with the same fingerprint can share one signed shell.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use scion_wasm_abi::native_abi_fingerprint;

use crate::plugin::{PluginManifest, discover_app_plugins, sha256_file, sha256_path_recursive};
use crate::release::ReleaseSettings;
use crate::scion_toml::ScionToml;
use crate::ship::{ShipOptions, ShipPlatform, generate_ios_privacy_manifest_for};

/// The labelled inputs of a fingerprint. Order and repetition do not matter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FingerprintInputs(BTreeSet<(String, String)>);

impl FingerprintInputs {
    /// Adds one input.
    pub fn add(&mut self, label: impl Into<String>, value: impl Into<String>) {
        self.0.insert((label.into(), value.into()));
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

    /// Adds every setting of a `scion.toml`.
    pub fn add_settings(&mut self, config: &ScionToml) {
        for setting in config.settings() {
            self.add("scion.toml", setting);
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
    // Resolving the crates can create or update `Cargo.lock`, so it comes before reading it.
    let crates = local_crates(root, &opts.package)
        .unwrap_or_else(|| BTreeMap::from([(opts.package.clone(), root.clone())]));
    inputs.add("scion", env!("CARGO_PKG_VERSION"));
    inputs.add("abi", native_abi_fingerprint());
    inputs.add("package", &opts.package);
    inputs.add("bundle-id", opts.resolved_bundle_id());
    inputs.add("local-ai", opts.with_local_ai.to_string());
    inputs.add("guest", settings.has_guest.to_string());
    inputs.add_settings(&ScionToml::load(root)?);

    let plugins = discover_app_plugins(root, &opts.package)?;
    inputs.add_plugins(&plugins);
    inputs.add("PrivacyInfo.xcprivacy", generate_ios_privacy_manifest_for(&plugins));
    if let Ok(lock) = fs::read_to_string(root.join("Cargo.lock")) {
        inputs.add_cargo_lock(&lock);
    }
    inputs.add("signing", signing_identity(opts, settings)?);

    match opts.platform {
        ShipPlatform::Ios => {
            for path in &settings.xcframeworks {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                inputs.add(format!("xcframework:{name}"), sha256_path_recursive(path)?);
            }
            if let Some(icon) = &settings.icon {
                inputs.add("icon", sha256_file(icon)?);
            }
        }
        ShipPlatform::Android => {
            inputs.add("format", format!("{:?}", opts.android_format));
            for abi in &opts.android_abis {
                inputs.add("abi-filter", abi);
            }
            let dex = root.join("templates/android-runner/classes.dex");
            if dex.is_file() {
                inputs.add("android-runner", sha256_file(&dex)?);
            }
        }
    }

    if coverage == SourceCoverage::Always || !settings.has_guest {
        for (name, dir) in &crates {
            add_files(&mut inputs, name, dir, dir);
        }
        let assets = root.join("assets");
        add_files(&mut inputs, "assets", &assets, &assets);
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

/// Build output, and what shipping itself writes into a project.
const NOT_SOURCES: [&str; 5] = ["target", "node_modules", "dist", "scion-abi.lock", "Cargo.lock"];

fn add_files(inputs: &mut FingerprintInputs, label: &str, root: &Path, dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || NOT_SOURCES.contains(&name.as_ref()) {
            continue;
        }
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            // A nested crate is an input of its own if the app uses it.
            if !path.join("Cargo.toml").is_file() {
                add_files(inputs, label, root, &path);
            }
        } else if path.is_file()
            && let Ok(digest) = sha256_file(&path)
        {
            let relative = path.strip_prefix(root).unwrap_or(&path);
            inputs.add(format!("source:{label}:{}", relative.display()), digest);
        }
    }
}

/// Directories of `package` and the path dependencies it reaches, by crate name. `None` when Cargo
/// cannot resolve the project offline.
fn local_crates(root: &Path, package: &str) -> Option<BTreeMap<String, PathBuf>> {
    let output = Command::new("cargo")
        .args(["metadata", "--offline", "--format-version", "1"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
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
    Some(found)
}
