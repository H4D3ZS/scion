//! Zero-Gradle `.scion-pkg` declarative plugin manifest (`scion-plugin.toml`),
//! versioned cache under `~/.scion/cache/plugins/`, pure-Rust SHA-256 verification,
//! pure-Rust `Info.plist` / `AndroidManifest.xml` auto-merging, and the `scion plugin`
//! catalog commands.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use scion_plugin::catalog::{Operation, OperationKind, PlistEntry, PlistValue, Platforms};
use scion_plugin::generator::{self, AndroidLanguage, GeneratedFiles, ScionSource};
use scion_plugin::{Category, PluginCatalog, PluginEntry, PluginTier, Standing};
use serde::Serialize;

use crate::paths::cached_plugins_dir;
use crate::supply_chain::safe_extract_path;

/// Parsed iOS section from a `scion-plugin.toml` manifest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct IosPluginConfig {
    /// Additional `Info.plist` key/value pairs (e.g. `NSCameraUsageDescription`). An array value
    /// (e.g. `UIBackgroundModes`) is held as a JSON array of strings.
    pub info_plist: BTreeMap<String, String>,
    /// Additional iOS entitlement key/value pairs (e.g. `aps-environment`), with array values held
    /// as JSON arrays of strings.
    pub entitlements: BTreeMap<String, String>,
    /// Required-reason APIs the plugin uses, as `NSPrivacyAccessedAPICategory...=REASON`, declared
    /// in the app's `PrivacyInfo.xcprivacy`.
    pub privacy_api_types: Vec<String>,
    /// System frameworks its adapter is linked with.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub frameworks: Vec<String>,
    /// Swift packages its adapter uses, each as `<https url> <exact version> <product>[,<product>]`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub swift_packages: Vec<String>,
    /// Optional download URL for a prebuilt versioned `.xcframework` archive.
    pub xcframework_url: Option<String>,
    /// Required lowercase hex SHA-256 digest pinning the `.xcframework` archive.
    pub xcframework_sha256: Option<String>,
}

/// Parsed Android section from a `scion-plugin.toml` manifest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AndroidPluginConfig {
    /// Android `<uses-permission android:name="..." />` entries.
    pub permissions: Vec<String>,
    /// Raw `<activity ... />` or `<service ... />` XML fragments merged into `<application>`.
    pub activities: Vec<String>,
    /// Raw `<package ... />`, `<intent>` or `<provider ... />` XML fragments merged into `<queries>`:
    /// the other apps this one looks up by name or by what they handle.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub queries: Vec<String>,
    /// Maven coordinates, each `group:name:version` with one exact version, of the libraries that the adapter in
    /// `native/android/` uses. Gradle resolves them, and an app with none never comes to Gradle.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub maven: Vec<String>,
    /// The lowest Android its library runs on, when that is not Scion's own lowest. The app then has it too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_sdk: Option<u32>,
    /// Optional download URL for a prebuilt versioned `.aar` archive.
    pub aar_url: Option<String>,
    /// Required lowercase hex SHA-256 digest pinning the `.aar` archive.
    pub aar_sha256: Option<String>,
}

/// Declarative `.scion-pkg` plugin manifest parsed from `scion-plugin.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PluginManifest {
    /// Plugin package identifier (e.g., `"scion-camera"`).
    pub name: String,
    /// SemVer version string (e.g., `"0.1.0"`).
    pub version: String,
    /// `[plugin] native`: the phones it has a native half for, `"ios"` and `"android"`. Only for these
    /// may the crate hold Swift, Kotlin or Java, in `native/ios/` and `native/android/` (SCION005).
    pub native: Vec<String>,
    /// iOS manifest & `.xcframework` archive declarations.
    pub ios: IosPluginConfig,
    /// Android manifest & `.aar` archive declarations.
    pub android: AndroidPluginConfig,
}

/// Whether the crate at `dir` may hold native sources for `phone`: its `scion-plugin.toml`, beside its
/// `Cargo.toml`, names it under `[plugin] native`. SCION005 and the app extensions of `scion.toml` ask the
/// same question.
pub(crate) fn has_native_half(dir: &Path, phone: &str) -> bool {
    let manifest = fs::read_to_string(dir.join("scion-plugin.toml")).ok();
    let manifest = manifest.and_then(|text| parse_plugin_manifest(&text).ok());
    dir.join("Cargo.toml").is_file() && manifest.is_some_and(|it| it.native.iter().any(|name| name == phone))
}

/// Refuses a plugin that has `source` for `phone` and does not name the phone: every build would leave the file out,
/// and only `scion check` would say so.
pub(crate) fn refuse_unnamed_half(plugin: &PluginManifest, phone: &str, source: Option<&PathBuf>) -> Result<(), String> {
    match source {
        Some(source) if plugin.name != crate::android_adapters::BUILT_IN => Err(format!(
            "{}: {} would be left out of the app, because its scion-plugin.toml does not name the phone. Write native = \
             [\"{phone}\"] under [plugin], or add \"{phone}\" to the list that is there",
            plugin.name,
            source.display()
        )),
        _ => Ok(()),
    }
}

/// Pure-Rust SHA-256 digest (FIPS 180-4) returning a lowercase 64-character hex string.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

/// Computes the SHA-256 hex digest of a file on disk.
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path)
        .map_err(|e| format!("failed to read {} for SHA-256: {e}", path.display()))?;
    Ok(sha256_hex(&bytes))
}

/// Computes a deterministic SHA-256 hex digest across all regular files inside a directory tree
/// (sorted by relative path), or a single file if `path` is a file.
pub fn sha256_path_recursive(path: &Path) -> Result<String, String> {
    if path.is_file() {
        return sha256_file(path);
    }
    if !path.is_dir() {
        return Err(format!("path does not exist: {}", path.display()));
    }
    let mut files = Vec::new();
    collect_files(path, path, &mut files)?;
    files.sort();

    let mut combined = Vec::new();
    for rel in files {
        combined.extend_from_slice(rel.as_bytes());
        combined.push(0);
        let bytes = fs::read(path.join(&rel))
            .map_err(|e| format!("failed to read {}: {e}", path.join(&rel).display()))?;
        combined.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        combined.extend_from_slice(&bytes);
    }
    Ok(sha256_hex(&combined))
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("failed to list {}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_files(root, &p, out)?;
        } else if p.is_file() {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(rel);
        }
    }
    Ok(())
}

/// Returns the deterministic local cache path under `~/.scion/cache/plugins/` for a plugin archive.
/// Fails if a name a manifest chose would put it anywhere else.
pub fn cached_plugin_artifact_path(
    plugin_name: &str,
    version: &str,
    filename: &str,
) -> Result<PathBuf, String> {
    let dir = safe_extract_path(&cached_plugins_dir(), &format!("{plugin_name}-{version}"))?;
    safe_extract_path(&dir, filename)
}

/// Verifies a cached plugin archive against its pinned lowercase SHA-256 hex digest.
pub fn verify_cached_plugin_artifact(
    path: &Path,
    expected_sha256: &str,
) -> Result<String, String> {
    let actual = sha256_file(path)?;
    let expected = expected_sha256.trim().to_ascii_lowercase();
    if actual != expected {
        return Err(format!(
            "SHA-256 mismatch for {}: expected {expected}, got {actual}",
            path.display()
        ));
    }
    Ok(actual)
}

/// Parses a `scion-plugin.toml` manifest in pure Rust with zero external TOML parser crates.
///
/// Supported sections: `[plugin]`, `[ios]`, `[ios.info_plist]`, `[ios.entitlements]`, `[android]`. A key of theirs that is
/// not known is an error: it would be left out of the app without a word. Other sections belong to others.
pub fn parse_plugin_manifest(src: &str) -> Result<PluginManifest, String> {
    parse_manifest(src, &[])
}

/// [`parse_plugin_manifest`], where `[plugin]` may have the keys `also` too.
fn parse_manifest(src: &str, also: &[&str]) -> Result<PluginManifest, String> {
    let mut manifest = PluginManifest::default();
    let mut section = String::new();
    let mut active_array_key: Option<String> = None;
    let mut array_buf = String::new();

    for (line_idx, raw_line) in src.lines().enumerate() {
        let stripped = strip_toml_comment(raw_line).trim();
        if stripped.is_empty() {
            continue;
        }

        if let Some(key) = active_array_key.clone() {
            array_buf.push(' ');
            array_buf.push_str(stripped);
            if stripped.contains(']') {
                let items = parse_toml_string_array(&array_buf)
                    .map_err(|e| format!("line {}: {e}", line_idx + 1))?;
                assign_array(&mut manifest, &section, &key, items).map_err(|e| format!("line {}: {e}", line_idx + 1))?;
                active_array_key = None;
                array_buf.clear();
            }
            continue;
        }

        if stripped.starts_with('[') && stripped.ends_with(']') {
            section = stripped[1..stripped.len() - 1].trim().to_string();
            let root = section.split('.').next().unwrap_or_default();
            if ["plugin", "ios", "android"].contains(&root) && !MANIFEST_SECTIONS.contains(&section.as_str()) {
                return Err(format!("line {}: there is no section [{section}]; there are [{}]", line_idx + 1, MANIFEST_SECTIONS.join("], [")));
            }
            continue;
        }

        let Some((raw_k, raw_v)) = stripped.split_once('=') else {
            return Err(format!(
                "line {}: expected `key = value` in scion-plugin.toml",
                line_idx + 1
            ));
        };
        let key = unquote_toml_key(raw_k.trim());
        let val = raw_v.trim();
        if let Some((_, known)) = MANIFEST_KEYS.iter().find(|(of, _)| *of == section)
            && !known.contains(&key.as_str())
            && !(section == "plugin" && also.contains(&key.as_str()))
        {
            return Err(format!("line {}: [{section}] has no key `{key}`; it has {}", line_idx + 1, known.join(", ")));
        }

        if val.starts_with('[') {
            if val.ends_with(']') {
                let items = parse_toml_string_array(val)
                    .map_err(|e| format!("line {}: {e}", line_idx + 1))?;
                assign_array(&mut manifest, &section, &key, items).map_err(|e| format!("line {}: {e}", line_idx + 1))?;
            } else {
                active_array_key = Some(key);
                array_buf = val.to_string();
            }
        } else {
            let parsed = parse_toml_scalar(val)
                .map_err(|e| format!("line {}: {e}", line_idx + 1))?;
            assign_scalar(&mut manifest, &section, &key, parsed).map_err(|e| format!("line {}: {e}", line_idx + 1))?;
        }
    }

    if active_array_key.is_some() {
        return Err("unterminated array in scion-plugin.toml".to_string());
    }
    if manifest.name.trim().is_empty() {
        return Err("scion-plugin.toml missing required `[plugin].name`".to_string());
    }
    if manifest.version.trim().is_empty() {
        manifest.version = "0.1.0".to_string();
    }

    Ok(manifest)
}

const MANIFEST_SECTIONS: [&str; 5] = ["plugin", "ios", "ios.info_plist", "ios.entitlements", "android"];

/// The keys of the sections that have a fixed set of them.
const MANIFEST_KEYS: [(&str, &[&str]); 3] = [
    ("plugin", &["name", "version", "native"]),
    ("ios", &["frameworks", "swift_packages", "privacy_api_types", "xcframework_url", "xcframework_sha256"]),
    ("android", &["permissions", "activities", "queries", "maven", "min_sdk", "aar_url", "aar_sha256"]),
];

/// The keys whose value is a list.
const LISTS: [&str; 8] = ["native", "frameworks", "swift_packages", "privacy_api_types", "permissions", "activities", "queries", "maven"];

fn assign_scalar(manifest: &mut PluginManifest, section: &str, key: &str, value: String) -> Result<(), String> {
    if MANIFEST_KEYS.iter().any(|(of, known)| *of == section && known.contains(&key)) && LISTS.contains(&key) {
        return Err(format!("`{key}` takes a list, such as [\"{value}\"]"));
    }
    match (section, key) {
        ("plugin", "name") => manifest.name = value,
        ("plugin", "version") => manifest.version = value,
        ("ios", "xcframework_url") => manifest.ios.xcframework_url = Some(value),
        ("ios", "xcframework_sha256") => manifest.ios.xcframework_sha256 = Some(value),
        ("ios.info_plist", _) => {
            manifest.ios.info_plist.insert(key.to_string(), value);
        }
        ("ios.entitlements", _) => {
            manifest.ios.entitlements.insert(key.to_string(), value);
        }
        ("android", "min_sdk") => {
            manifest.android.min_sdk = Some(value.parse().map_err(|_| format!("min_sdk = {value} is no number of an Android API"))?);
        }
        ("android", "aar_url") => manifest.android.aar_url = Some(value),
        ("android", "aar_sha256") => manifest.android.aar_sha256 = Some(value),
        _ => {}
    }
    Ok(())
}

fn assign_array(manifest: &mut PluginManifest, section: &str, key: &str, items: Vec<String>) -> Result<(), String> {
    if MANIFEST_KEYS.iter().any(|(of, known)| *of == section && known.contains(&key)) && !LISTS.contains(&key) {
        return Err(format!("`{key}` takes one value and no list"));
    }
    match (section, key) {
        ("plugin", "native") => manifest.native.extend(items),
        ("android", "permissions") => manifest.android.permissions.extend(items),
        ("android", "activities") => manifest.android.activities.extend(items),
        ("android", "queries") => manifest.android.queries.extend(items),
        ("android", "maven") => manifest.android.maven.extend(items),
        ("ios", "frameworks") => manifest.ios.frameworks.extend(items),
        ("ios", "swift_packages") => manifest.ios.swift_packages.extend(items),
        ("ios", "privacy_api_types") => manifest.ios.privacy_api_types.extend(items),
        ("ios.info_plist", _) => {
            manifest.ios.info_plist.insert(key.to_string(), encode_list(&items));
        }
        ("ios.entitlements", _) => {
            manifest.ios.entitlements.insert(key.to_string(), encode_list(&items));
        }
        _ => {}
    }
    Ok(())
}

fn encode_list(items: &[String]) -> String {
    serde_json::json!(items).to_string()
}

/// Decodes a manifest property-list value: a boolean, a JSON array of strings, or plain text.
fn plist_value(raw: &str) -> PlistValue {
    match raw {
        "true" => PlistValue::Bool(true),
        "false" => PlistValue::Bool(false),
        _ => match serde_json::from_str(raw) {
            Ok(items) if raw.starts_with('[') => PlistValue::List(items),
            _ => PlistValue::Text(raw.to_string()),
        },
    }
}

/// Merges property-list maps in order. The first value of a key wins, except that arrays
/// (`UIBackgroundModes`, associated domains, ...) are unioned so no plugin loses its entries.
fn merge_plist_maps<'a>(
    maps: impl Iterator<Item = &'a BTreeMap<String, String>>,
) -> Vec<(&'a str, PlistValue)> {
    let mut merged: Vec<(&str, PlistValue)> = Vec::new();
    for (key, raw) in maps.flatten() {
        let value = plist_value(raw);
        match (merged.iter_mut().find(|(k, _)| k == key), value) {
            (None, value) => merged.push((key, value)),
            (Some((_, PlistValue::List(existing))), PlistValue::List(items)) => {
                for item in items {
                    if !existing.contains(&item) {
                        existing.push(item);
                    }
                }
            }
            (Some(_), _) => {}
        }
    }
    merged
}

/// Renders one `<key>` / value pair of a property list.
fn plist_xml(key: &str, value: &PlistValue) -> String {
    let value = match value {
        PlistValue::Bool(true) => "<true/>".to_string(),
        PlistValue::Bool(false) => "<false/>".to_string(),
        PlistValue::Text(text) => format!("<string>{}</string>", xml_escape(text)),
        PlistValue::List(items) => {
            let items: String = items
                .iter()
                .map(|item| format!("        <string>{}</string>\n", xml_escape(item)))
                .collect();
            format!("<array>\n{items}    </array>")
        }
    };
    format!("    <key>{}</key>\n    {value}\n", xml_escape(key))
}

/// Adds the `items` missing from the `<array>` that follows `key_tag` in `plist`.
fn extend_plist_array(plist: &mut String, key_tag: &str, items: &[String]) {
    let Some(key_end) = plist.find(key_tag).map(|at| at + key_tag.len()) else {
        return;
    };
    if !plist[key_end..].trim_start().starts_with("<array>") {
        return;
    }
    let Some(close) = plist[key_end..].find("</array>").map(|at| key_end + at) else {
        return;
    };
    let mut missing = String::new();
    for item in items {
        let tag = format!("<string>{}</string>", xml_escape(item));
        if !plist[key_end..close].contains(&tag) {
            let _ = write!(missing, "    {tag}\n    ");
        }
    }
    plist.insert_str(close, &missing);
}

pub(crate) fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '#' => return &line[..idx],
                _ => {}
            }
        }
    }
    line
}

pub(crate) fn unquote_toml_key(raw: &str) -> String {
    if (raw.starts_with('"') && raw.ends_with('"'))
        || (raw.starts_with('\'') && raw.ends_with('\''))
    {
        raw[1..raw.len() - 1].to_string()
    } else {
        raw.to_string()
    }
}

pub(crate) fn parse_toml_scalar(raw: &str) -> Result<String, String> {
    if raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2 {
        let inner = &raw[1..raw.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        Ok(out)
    } else if raw.starts_with('\'') && raw.ends_with('\'') && raw.len() >= 2 {
        Ok(raw[1..raw.len() - 1].to_string())
    } else if matches!(raw, "true" | "false") || raw.chars().all(|c| c.is_ascii_digit()) {
        Ok(raw.to_string())
    } else {
        Err(format!("unsupported TOML value: {raw}"))
    }
}

pub(crate) fn parse_toml_string_array(raw: &str) -> Result<Vec<String>, String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return Err(format!("expected TOML array, got: {raw}"));
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }

    let mut items = Vec::new();
    let mut current = String::new();
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;

    for ch in inner.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if in_double {
            current.push(ch);
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            current.push(ch);
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_double = true;
                current.push(ch);
            }
            '\'' => {
                in_single = true;
                current.push(ch);
            }
            ',' => {
                let piece = current.trim();
                if !piece.is_empty() {
                    items.push(parse_toml_scalar(piece)?);
                }
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    let tail = current.trim();
    if !tail.is_empty() {
        items.push(parse_toml_scalar(tail)?);
    }
    Ok(items)
}

/// Where the `scion-plugin.toml` manifests of an app are: its root, `plugins/*/`, `.scion/plugins/*/`, and those
/// of the plugins `registered` in its `scion.toml`.
fn manifest_paths(project_root: &Path, registered: &[RegisteredPlugin]) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let root_manifest = project_root.join("scion-plugin.toml");
    if root_manifest.is_file() {
        paths.push(root_manifest);
    }
    // `plugins/` of an app is its own. That of Scion's checkout has what comes with Scion, and an app that is built there
    // has only what it registers: otherwise every example would ask for the permission to bill.
    let own = if project_root.join("crates/scion-plugin/Cargo.toml").is_file() { None } else { Some("plugins") };
    for plugins_dir in own.into_iter().chain([GENERATED_PLUGINS_DIR]) {
        if let Ok(entries) = fs::read_dir(project_root.join(plugins_dir)) {
            let mut sub: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path().join("scion-plugin.toml"))
                .filter(|p| p.is_file())
                .collect();
            sub.sort();
            paths.extend(sub);
        }
    }
    for plugin in registered {
        let path = plugin.manifest_path(project_root);
        if path.is_file() && !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

fn read_manifest(path: &Path) -> Result<PluginManifest, String> {
    let src = fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let parsed = parse_plugin_manifest(&src).map_err(|e| format!("failed to parse {}: {e}", path.display()))?;
    // Reject insecure supply-chain declarations (non-https URLs or missing SHA-256 digests)
    // before any artifact is fetched or cached.
    crate::supply_chain::validate_plugin_security(&parsed)
        .map_err(|e| format!("insecure {}: {e}", path.display()))?;
    Ok(parsed)
}

/// The plugin crates of `package`, each once: those whose manifests [`discover_app_plugins`] merges. What is
/// native in them belongs to the app as much as their permissions do.
pub(crate) fn app_plugin_crates(project_root: &Path, package: &str) -> Result<Vec<(PathBuf, PluginManifest)>, String> {
    let member = workspace_packages(project_root).remove(package);
    let mut seen = std::collections::BTreeSet::new();
    let mut crates = Vec::new();
    for root in [Some(project_root), member.as_deref()].into_iter().flatten() {
        for path in manifest_paths(root, &load_registered_plugins(root)?) {
            if seen.insert(path.canonicalize().unwrap_or_else(|_| path.clone())) {
                let manifest = read_manifest(&path)?;
                crates.push((path.parent().unwrap_or(root).to_path_buf(), manifest));
            }
        }
    }
    Ok(crates)
}

/// Discovers and parses all `scion-plugin.toml` manifests inside `project_root` (root
/// `scion-plugin.toml`, `plugins/*/`, `.scion/plugins/*/` and plugins registered in `scion.toml`),
/// sorted deterministically.
///
/// A `[plugins.<slug>.ios.info_plist]`, `[plugins.<slug>.ios.entitlements]` or
/// `[plugins.<slug>.android]` table in `scion.toml` replaces what that plugin's own manifest
/// declares, so an app can reword a usage description or drop a permission. Reworded values come
/// first, so they also beat other plugins' defaults for the same key.
pub fn discover_plugins(project_root: &Path) -> Result<Vec<PluginManifest>, String> {
    let registered = load_registered_plugins(project_root)?;
    let mut paths = manifest_paths(project_root, &registered);

    let mut manifests = Vec::with_capacity(paths.len());
    for path in &paths {
        manifests.push(read_manifest(path)?);
    }
    let mut reworded = BTreeMap::new();
    for plugin in registered {
        let path = plugin.manifest_path(project_root);
        let index = match paths.iter().position(|p| *p == path) {
            Some(index) => index,
            None => {
                paths.push(path);
                manifests.push(PluginManifest {
                    name: format!("scion-plugin-{}", plugin.slug),
                    ..PluginManifest::default()
                });
                manifests.len() - 1
            }
        };
        let defaults = manifests[index].ios.info_plist.clone();
        plugin.apply_to(&mut manifests[index]);
        for (key, value) in &manifests[index].ios.info_plist {
            if defaults.get(key) != Some(value) && !matches!(plist_value(value), PlistValue::List(_)) {
                reworded.entry(key.clone()).or_insert_with(|| value.clone());
            }
        }
    }
    if !reworded.is_empty() {
        let mut manifest = PluginManifest {
            name: "scion.toml".to_string(),
            ..PluginManifest::default()
        };
        manifest.ios.info_plist = reworded;
        manifests.insert(0, manifest);
    }
    Ok(manifests)
}

/// Discovers the plugins of `package`: those of `project_root` and, when the package is a member
/// of a workspace rooted there, those registered in the package's own directory.
pub fn discover_app_plugins(
    project_root: &Path,
    package: &str,
) -> Result<Vec<PluginManifest>, String> {
    let mut manifests = discover_plugins(project_root)?;
    let root = project_root.canonicalize().ok();
    let member = workspace_packages(project_root).remove(package).filter(|dir| dir.canonicalize().ok() != root);
    if let Some(dir) = &member {
        manifests.extend(discover_plugins(dir)?);
    }
    // Enabled `[sdk]` modules contribute their native requirements through the same path; an app
    // with no `[sdk]` block adds nothing (strict feature isolation).
    manifests.extend(crate::sdk_modules::app_sdk_manifests(project_root, member.as_deref()));
    Ok(manifests)
}

/// Directories of the packages in the Cargo workspace containing `dir`, by package name. Empty
/// when Cargo cannot load the workspace.
fn workspace_packages(dir: &Path) -> BTreeMap<String, PathBuf> {
    let output = Command::new("cargo")
        .args(["metadata", "--no-deps", "--offline", "--format-version", "1"])
        .current_dir(dir)
        .output();
    let metadata: serde_json::Value = output
        .ok()
        .and_then(|out| serde_json::from_slice(&out.stdout).ok())
        .unwrap_or_default();
    let packages = metadata["packages"].as_array().into_iter().flatten();
    packages
        .filter_map(|package| {
            let manifest = Path::new(package["manifest_path"].as_str()?);
            let name = package["name"].as_str()?.to_string();
            Some((name, manifest.parent()?.to_path_buf()))
        })
        .collect()
}

/// App-relative directory that `scion plugin add` generates plugin crates into.
const GENERATED_PLUGINS_DIR: &str = ".scion/plugins";

/// One `[plugins.<slug>]` registration in `scion.toml`.
#[derive(Debug, Default)]
struct RegisteredPlugin {
    slug: String,
    path: String,
    /// What the app leaves out of the plugin's manifest and knows it.
    without: Vec<String>,
    tables: Vec<String>,
    overrides: PluginManifest,
}

impl RegisteredPlugin {
    fn manifest_path(&self, project_root: &Path) -> PathBuf {
        let relative = if self.path.is_empty() {
            format!("{GENERATED_PLUGINS_DIR}/scion-plugin-{}", self.slug)
        } else {
            self.path.clone()
        };
        project_root.join(relative).join("scion-plugin.toml")
    }

    /// What `manifest` declares for `phone` and the app does not have, because its table in `scion.toml` stands in the
    /// place of the plugin's and does not name it.
    fn left_out(&self, manifest: &PluginManifest, phone: &str) -> Vec<String> {
        let has = |table: &str| self.tables.iter().any(|t| t == table);
        let mut missing: Vec<String> = Vec::new();
        if phone == "ios" {
            let (theirs, ours) = (&manifest.ios, &self.overrides.ios);
            for (table, theirs, ours) in [("ios.info_plist", &theirs.info_plist, &ours.info_plist), ("ios.entitlements", &theirs.entitlements, &ours.entitlements)] {
                for (key, value) in theirs.iter().filter(|_| has(table)) {
                    match (ours.get(key).map(|value| plist_value(value)), plist_value(value)) {
                        (None, _) => missing.push(key.clone()),
                        (Some(PlistValue::List(kept)), PlistValue::List(all)) => {
                            missing.extend(all.into_iter().filter(|item| !kept.contains(item)).map(|item| format!("{key}={item}")));
                        }
                        _ => {}
                    }
                }
            }
        } else if has("android") {
            let (theirs, ours) = (&manifest.android, &self.overrides.android);
            missing.extend(theirs.permissions.iter().filter(|it| !ours.permissions.contains(it)).cloned());
            missing.extend(theirs.activities.iter().filter(|it| !ours.activities.contains(it)).cloned());
        }
        missing.retain(|key| !self.without.contains(key));
        missing
    }

    /// Replaces the parts of `manifest` that `scion.toml` has a table for.
    fn apply_to(self, manifest: &mut PluginManifest) {
        let has = |table: &str| self.tables.iter().any(|t| t == table);
        if has("ios.info_plist") {
            manifest.ios.info_plist = self.overrides.ios.info_plist;
        }
        if has("ios.entitlements") {
            manifest.ios.entitlements = self.overrides.ios.entitlements;
        }
        if has("android") {
            manifest.android.permissions = self.overrides.android.permissions;
            manifest.android.activities = self.overrides.android.activities;
            // `scion plugin add` writes the other two into the table and not these, so a table
            // without them says nothing about the plugin's own.
            if !self.overrides.android.queries.is_empty() {
                manifest.android.queries = self.overrides.android.queries;
            }
        }
    }
}

/// What the plugins of `package` declare for `phone` and its `scion.toml` leaves out, one line for each plugin. A table
/// there stands in the place of the plugin's own, so that an app can drop a permission; a key that the plugin gained
/// later is left out the same way, and iOS ends an app that touches the microphone without its text.
pub(crate) fn left_out_by_app(project_root: &Path, package: &str, phone: &str) -> Result<Vec<String>, String> {
    let member = workspace_packages(project_root).remove(package).filter(|dir| dir.canonicalize().ok() != project_root.canonicalize().ok());
    refuse_unregistered(project_root, member.as_deref().unwrap_or(project_root), package, phone)?;
    let mut notes = Vec::new();
    for root in [Some(project_root), member.as_deref()].into_iter().flatten() {
        for plugin in load_registered_plugins(root)? {
            let path = plugin.manifest_path(root);
            if !path.is_file() {
                continue;
            }
            let missing = plugin.left_out(&read_manifest(&path)?, phone);
            if !missing.is_empty() {
                notes.push(format!(
                    "{}: scion.toml leaves out {}, which the plugin declares. Add it to the plugin's tables there, or say \
                     without = [..] under [plugins.{}] if the app does not want it",
                    plugin.slug,
                    missing.join(", "),
                    plugin.slug
                ));
            }
        }
    }
    Ok(notes)
}

/// Refuses an app that depends on a plugin with a native half for `phone` and does not name it in `scion.toml`. Cargo compiles
/// the Rust half of such a one, and no build would take the other: every method of it is blocked on the phone.
fn refuse_unregistered(project_root: &Path, app: &Path, package: &str, phone: &str) -> Result<(), String> {
    // Without a lockfile that fits there is no answer, and no build either.
    let Some((_, crates)) = crate::fingerprint::local_crates(project_root, package).ok().flatten() else { return Ok(()) };
    let real = |dir: &Path| dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let known: Vec<PathBuf> = app_plugin_crates(project_root, package)?.iter().map(|(dir, _)| real(dir)).collect();
    for dir in crates.values().filter(|dir| has_native_half(dir, phone) && !known.contains(&real(dir))) {
        let name = read_manifest(&dir.join("scion-plugin.toml"))?.name;
        if name == crate::android_adapters::BUILT_IN {
            continue;
        }
        let slug = name.strip_prefix("scion-plugin-").unwrap_or(&name);
        return Err(format!(
            "{package} depends on {name}, and its native half would be left out of the app, because scion.toml does not name it. Write \
             there: [plugins.{slug}] with path = \"{}\"",
            relative_path(&real(app), &real(dir))
        ));
    }
    Ok(())
}

fn load_registered_plugins(project_root: &Path) -> Result<Vec<RegisteredPlugin>, String> {
    match fs::read_to_string(project_root.join("scion.toml")) {
        Ok(src) => parse_registered_plugins(&src),
        Err(_) => Ok(Vec::new()),
    }
}

/// Reads every `[plugins.<slug>]` table, and its subtables, from `scion.toml` source.
fn parse_registered_plugins(src: &str) -> Result<Vec<RegisteredPlugin>, String> {
    // Collect each plugin's lines as a standalone manifest, then reuse the manifest parser.
    let mut plugins: Vec<(RegisteredPlugin, String)> = Vec::new();
    let mut current: Option<usize> = None;
    for line in src.lines() {
        let Some(header) = table_header(line) else {
            if let Some(index) = current {
                plugins[index].1.push_str(line);
                plugins[index].1.push('\n');
            }
            continue;
        };
        current = header.strip_prefix("plugins.").map(|rest| {
            let (slug, table) = rest.split_once('.').unwrap_or((rest, "plugin"));
            let slug = unquote_toml_key(slug.trim());
            let index = match plugins.iter().position(|(p, _)| p.slug == slug) {
                Some(index) => index,
                None => {
                    plugins.push((
                        RegisteredPlugin {
                            slug,
                            ..RegisteredPlugin::default()
                        },
                        String::new(),
                    ));
                    plugins.len() - 1
                }
            };
            let (plugin, manifest) = &mut plugins[index];
            plugin.tables.push(table.to_string());
            let _ = writeln!(manifest, "[{table}]");
            index
        });
    }

    plugins
        .into_iter()
        .map(|(mut plugin, body)| {
            let named = format!("[plugin]\nname = \"{}\"\n{body}", plugin.slug);
            plugin.overrides = parse_manifest(&named, &["crate", "tier", "path", "secrets", "without"])
                .map_err(|e| format!("scion.toml [plugins.{}]: {e}", plugin.slug))?;
            let path = section_value(&body, "plugin", "path");
            plugin.path = path.map(|raw| parse_toml_scalar(&raw)).transpose()?.unwrap_or_default();
            let without = section_value(&body, "plugin", "without");
            plugin.without = without.map(|raw| parse_toml_string_array(&raw)).transpose()?.unwrap_or_default();
            Ok(plugin)
        })
        .collect()
}

/// Returns the name inside a `[table]` header line, or `[name]` for a `[[name]]` line.
pub(crate) fn table_header(line: &str) -> Option<&str> {
    let line = strip_toml_comment(line).trim();
    Some(line.strip_prefix('[')?.strip_suffix(']')?.trim())
}

/// Returns the raw value of `key` inside `[section]`.
fn section_value(src: &str, section: &str, key: &str) -> Option<String> {
    let mut current = "";
    for line in src.lines() {
        if let Some(header) = table_header(line) {
            current = header;
        } else if current == section
            && let Some((k, v)) = strip_toml_comment(line).split_once('=')
            && unquote_toml_key(k.trim()) == key
        {
            return Some(v.trim().to_string());
        }
    }
    None
}

/// `Info.plist` key that lets an iPhone app's display links run above 60Hz on ProMotion panels.
pub const PROMOTION_PLIST_KEY: &str = "CADisableMinimumFrameDurationOnPhone";

/// Adds `<key>CADisableMinimumFrameDurationOnPhone</key><true/>` to `plist` unless present.
/// Without it iOS silently clamps custom `CADisplayLink` frame-rate ranges to 60Hz on iPhone.
#[must_use]
pub fn ensure_promotion_key(plist: &str) -> String {
    let key = format!("<key>{PROMOTION_PLIST_KEY}</key>");
    if plist.contains(&key) {
        return plist.to_string();
    }
    let entry = format!("    {key}\n    <true/>\n");
    match plist.rfind("</dict>") {
        Some(pos) => {
            let mut out = plist.to_string();
            out.insert_str(pos, &entry);
            out
        }
        None => plist.to_string(),
    }
}

/// Merges plugin `Info.plist` declarations into `base_plist` in pure Rust without duplicating keys.
/// Array values extend an array already in `base_plist`.
pub fn merge_ios_plist(base_plist: &str, plugins: &[PluginManifest]) -> String {
    let promoted = ensure_promotion_key(base_plist);
    let base_plist = promoted.as_str();
    let mut out = base_plist.to_string();
    let mut additions = String::new();
    for (key, value) in merge_plist_maps(plugins.iter().map(|p| &p.ios.info_plist)) {
        let key_tag = format!("<key>{}</key>", xml_escape(key));
        if !base_plist.contains(&key_tag) {
            additions.push_str(&plist_xml(key, &value));
        } else if let PlistValue::List(items) = &value {
            extend_plist_array(&mut out, &key_tag, items);
        }
    }
    if additions.is_empty() {
        return out;
    }
    match out.rfind("</dict>") {
        Some(pos) => {
            out.insert_str(pos, &additions);
            out
        }
        None => format!("{out}\n{additions}"),
    }
}

/// Generates an iOS `.entitlements` XML plist if any discovered plugin declares entitlements.
pub fn merge_ios_entitlements(plugins: &[PluginManifest]) -> Option<String> {
    let mut merged = merge_plist_maps(plugins.iter().map(|p| &p.ios.entitlements));
    if merged.is_empty() {
        return None;
    }
    merged.sort_by_key(|(key, _)| *key);

    let mut body = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n",
    );
    for (key, value) in &merged {
        body.push_str(&plist_xml(key, value));
    }
    body.push_str("</dict>\n</plist>\n");
    Some(body)
}

/// Merges plugin Android `<uses-permission>` entries, `<activity>` / component XML fragments (into
/// `<application>`) and package visibility fragments (into one `<queries>`) into `base_manifest` in
/// pure Rust without duplicating existing declarations.
pub fn merge_android_manifest(base_manifest: &str, plugins: &[PluginManifest]) -> String {
    let mut perm_block = String::new();
    let mut activity_block = String::new();
    let mut query_block = String::new();

    for plugin in plugins {
        for perm in &plugin.android.permissions {
            let escaped = xml_escape(perm);
            let needle = format!("android:name=\"{escaped}\"");
            if base_manifest.contains(&needle) || perm_block.contains(&needle) {
                continue;
            }
            // Android 13 replaced the first with the READ_MEDIA_* ones; MediaStore has not needed
            // the second since Android 10.
            let limit = match perm.as_str() {
                "android.permission.READ_EXTERNAL_STORAGE" => " android:maxSdkVersion=\"32\"",
                "android.permission.WRITE_EXTERNAL_STORAGE" => " android:maxSdkVersion=\"28\"",
                _ => "",
            };
            perm_block.push_str(&format!("    <uses-permission {needle}{limit} />\n"));
        }
        for frag in &plugin.android.activities {
            let trimmed = frag.trim();
            if trimmed.is_empty()
                || base_manifest.contains(trimmed)
                || activity_block.contains(trimmed)
            {
                continue;
            }
            activity_block.push_str(&format!("        {trimmed}\n"));
        }
        for frag in &plugin.android.queries {
            let trimmed = frag.trim();
            if trimmed.is_empty() || base_manifest.contains(trimmed) || query_block.contains(trimmed) {
                continue;
            }
            query_block.push_str(&format!("        {trimmed}\n"));
        }
    }

    let mut out = base_manifest.to_string();
    if !query_block.is_empty() {
        if let Some(pos) = out.find("</queries>") {
            out.insert_str(before_indent(&out, pos), &query_block);
        } else if let Some(pos) = out.find("<application") {
            let block = format!("    <queries>\n{query_block}    </queries>\n");
            out.insert_str(before_indent(&out, pos), &block);
        }
    }
    if !perm_block.is_empty()
        && let Some(pos) = out.find("<application") {
            let mut next = String::with_capacity(out.len() + perm_block.len());
            next.push_str(&out[..pos]);
            next.push_str(&perm_block);
            next.push_str(&out[pos..]);
            out = next;
        }
    if !activity_block.is_empty()
        && let Some(pos) = out.rfind("</application>") {
            let mut next = String::with_capacity(out.len() + activity_block.len());
            next.push_str(&out[..pos]);
            next.push_str(&activity_block);
            next.push_str(&out[pos..]);
            out = next;
        }
    out
}

/// The start of the line of `pos`, if nothing but indentation comes before it there.
fn before_indent(text: &str, pos: usize) -> usize {
    let line = text[..pos].rfind('\n').map_or(0, |newline| newline + 1);
    if text[line..pos].trim().is_empty() { line } else { pos }
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

// ---------------------------------------------------------------------------
// `scion plugin <search|info|add>`
// ---------------------------------------------------------------------------

const USAGE: &str = "usage: scion plugin <command>
    search [query] [--category <cat>] [--tier a|b|c] [--json]
    info <slug>
    add <slug>... [--dir <app>] [--force] [--kotlin]
        `add store` is purchases and subscriptions over the App Store and Google Play (docs/COMMERCE.md)
    new <name> [--dir <app>] [--methods <methods>] [--streams c] [--category <cat>] [--ios-frameworks X,Y] [--kotlin]
        Scaffold a native plugin: Rust API, a Swift adapter and a Java one with one table of methods, and a test.
        <methods> is \"pay call main cents:int -> receipt:text; status stream -> state:text\", or names: pay,refund.
        Without any it has a call and a stream that work on both phones, to begin from.
    lock [--dir <app>] [--package <name>]
        Resolve the Swift packages and Maven libraries of the app's plugins, and keep what they are in the app
    --kotlin writes the Android adapter in Kotlin, which Gradle compiles. Java takes no Gradle.";

/// Entry point for `scion plugin`.
pub fn run(args: &[String]) -> Result<(), String> {
    let (command, rest) = args.split_first().ok_or(USAGE)?;
    let output = match command.as_str() {
        "search" => search_command(rest),
        "info" => info_command(rest),
        "add" => add_command(rest),
        "new" => new_command(rest),
        "lock" => lock_command(rest),
        other => Err(format!("unknown plugin command '{other}'\n{USAGE}")),
    };
    print!("{}", output.map_err(|e| format!("error: {e}"))?);
    Ok(())
}

fn catalog() -> Result<&'static PluginCatalog, String> {
    PluginCatalog::builtin().map_err(|e| e.to_string())
}

/// Looks up `slug`, suggesting similar plugins when it is unknown.
fn lookup(slug: &str) -> Result<&'static PluginEntry, String> {
    let catalog = catalog()?;
    catalog.get(slug).ok_or_else(|| {
        let query = slug.replace(['-', '_'], " ");
        let similar: Vec<&str> = catalog
            .search(&query)
            .into_iter()
            .take(5)
            .map(|entry| entry.slug.as_str())
            .collect();
        if similar.is_empty() {
            format!("no plugin called '{slug}'; try `scion plugin search`")
        } else {
            format!("no plugin called '{slug}'; did you mean: {}?", similar.join(", "))
        }
    })
}

/// Splits `args` into positionals and flags, rejecting flags that are not listed.
fn parse_args<'a>(
    args: &'a [String],
    value_flags: &[&str],
    switches: &[&str],
) -> Result<(Vec<&'a str>, BTreeMap<&'a str, &'a str>), String> {
    let mut positionals = Vec::new();
    let mut flags = BTreeMap::new();
    let mut rest = args.iter().map(String::as_str);
    while let Some(arg) = rest.next() {
        if value_flags.contains(&arg) {
            let value = rest
                .next()
                .ok_or_else(|| format!("{arg} needs a value\n{USAGE}"))?;
            flags.insert(arg, value);
        } else if switches.contains(&arg) {
            flags.insert(arg, "");
        } else if arg.starts_with('-') {
            return Err(format!("unknown option '{arg}'\n{USAGE}"));
        } else {
            positionals.push(arg);
        }
    }
    Ok((positionals, flags))
}

/// One `scion plugin search --json` result.
#[derive(Serialize)]
struct SearchHit<'a> {
    #[serde(flatten)]
    entry: &'a PluginEntry,
    overhead: &'static str,
    /// `verified`, `ran`, `ran-android`, `ran-ios`, `partial`, `defective`, `missing`, `delegated` or `unsupported`.
    standing: &'static str,
    /// The standing in a sentence.
    standing_text: String,
    /// What is wrong with the entry, by key.
    defects: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<&'a str>,
}

fn search_command(args: &[String]) -> Result<String, String> {
    let (words, flags) = parse_args(args, &["--category", "--tier"], &["--json"])?;
    let category: Option<Category> = flags.get("--category").map(|c| c.parse()).transpose()?;
    let tier: Option<PluginTier> = flags.get("--tier").map(|t| t.parse()).transpose()?;
    let hits: Vec<&PluginEntry> = catalog()?
        .search(&words.join(" "))
        .into_iter()
        .filter(|e| category.is_none_or(|c| e.category == c))
        .filter(|e| tier.is_none_or(|t| e.tier == t))
        .collect();

    if flags.contains_key("--json") {
        let hits: Vec<SearchHit> = hits
            .into_iter()
            .map(|entry| {
                let standing = entry.standing();
                SearchHit {
                    entry,
                    overhead: entry.tier.overhead(),
                    standing: standing.key(),
                    standing_text: standing.text(),
                    defects: entry.defects().into_iter().map(scion_plugin::Defect::key).collect(),
                    note: entry.caveats.note.as_deref(),
                }
            })
            .collect();
        let json = serde_json::to_string_pretty(&hits).map_err(|e| e.to_string())?;
        return Ok(format!("{json}\n"));
    }
    // What Scion makes without a plugin, or with a package over two, is no row of the catalogue.
    let made = crate::task_context::made_with(&words.join(" ")).map(|made| format!("{made}\n")).unwrap_or_default();
    if hits.is_empty() {
        return Ok(if made.is_empty() { "No plugins match.\n".to_string() } else { made });
    }
    let mut out = made;
    let _ = writeln!(
        out,
        "{:<22} {:<4} {:<11} {:<15} {:<17} SUMMARY",
        "SLUG", "TIER", "STANDING", "OVERHEAD", "PLATFORMS"
    );
    for e in &hits {
        let _ = writeln!(
            out,
            "{:<22} {:<4} {:<11} {:<15} {:<17} {}",
            e.slug,
            e.tier.letter(),
            e.standing().key(),
            e.tier.overhead(),
            e.platforms.to_string(),
            e.summary
        );
    }
    let mut standings: BTreeMap<&str, usize> = BTreeMap::new();
    for e in &hits {
        *standings.entry(e.standing().key()).or_default() += 1;
    }
    let ran = standings.keys().any(|key| key.starts_with("ran"));
    let standings: Vec<String> = standings.iter().map(|(key, count)| format!("{count} {key}")).collect();
    let _ = writeln!(
        out,
        "\n{} plugin(s): {}.{} Details: scion plugin info <slug>",
        hits.len(),
        standings.join(", "),
        if ran { " What `ran` was on a Mac, a simulator or an emulator, and is not verified on a phone." } else { "" }
    );
    Ok(out)
}

fn info_command(args: &[String]) -> Result<String, String> {
    let (slugs, _) = parse_args(args, &[], &[])?;
    let &[slug] = &slugs[..] else {
        return Err(format!("expected one slug\n{USAGE}"));
    };
    if slug == crate::commerce::STORE_SLUG {
        return Ok(crate::commerce::ABOUT.to_owned());
    }
    let entry = lookup(slug)?;
    let mut out = format!(
        "{} ({})\n{}\n\nCategory:   {}\nTier:       {} ({})\nPlatforms:  {}\nCrate:      {}\nStanding:   {}\n",
        entry.name,
        entry.slug,
        entry.summary,
        entry.category,
        entry.tier,
        entry.tier.overhead(),
        entry.platforms,
        entry.crate_name(),
        entry.standing().text(),
    );
    for defect in entry.defects() {
        let _ = writeln!(out, "            - {}", defect.text());
    }
    if let Some(note) = &entry.caveats.note {
        let _ = writeln!(out, "Note:       {note}");
    }
    let plist = |entries: &[PlistEntry]| -> Vec<String> {
        entries
            .iter()
            .map(|e| format!("{} = {}", e.key, e.value))
            .collect()
    };
    let secrets: Vec<String> = entry
        .env_secrets
        .iter()
        .map(|key| {
            let optional = entry.optional_secrets.contains(key);
            format!("{key}{}", if optional { " (optional)" } else { "" })
        })
        .collect();
    for (title, lines) in [
        ("Info.plist", plist(&entry.ios_plist_keys)),
        ("iOS entitlements", plist(&entry.ios_entitlements)),
        ("iOS frameworks", entry.ios_frameworks.clone()),
        ("AndroidManifest permissions", entry.android_permissions.clone()),
        ("AndroidManifest components", entry.android_components.clone()),
        ("Android Maven dependencies", entry.android_maven_deps.clone()),
        ("SecureStorage secrets", secrets),
    ] {
        if !lines.is_empty() {
            let _ = write!(out, "\n{title}:\n  {}\n", lines.join("\n  "));
        }
    }
    match refusal(entry) {
        // No install line for what `add` refuses.
        Some(why) => {
            let _ = write!(out, "\nNot installed by `scion plugin add`:\n{why}\n");
        }
        None => {
            let _ = write!(
                out,
                "\nInstall:\n  scion plugin add {}\n\nRust:\n\n{}",
                entry.slug, entry.quickstart_snippet
            );
        }
    }
    Ok(out)
}

/// The language of the Android adapter: Java, which a Scion build compiles, unless somebody asks for Kotlin.
fn language(flags: &BTreeMap<&str, &str>) -> AndroidLanguage {
    if flags.contains_key("--kotlin") { AndroidLanguage::Kotlin } else { AndroidLanguage::Java }
}

/// Words of Java that a package cannot be called, and an adapter's package is called after its plugin.
const JAVA_WORDS: [&str; 53] = [
    "abstract", "assert", "boolean", "break", "byte", "case", "catch", "char", "class", "const", "continue", "default",
    "do", "double", "else", "enum", "extends", "false", "final", "finally", "float", "for", "goto", "if", "implements",
    "import", "instanceof", "int", "interface", "long", "native", "new", "null", "package", "private", "protected",
    "public", "return", "short", "static", "strictfp", "super", "switch", "synchronized", "this", "throw", "throws",
    "transient", "true", "try", "void", "volatile", "while",
];

fn add_command(args: &[String]) -> Result<String, String> {
    let (slugs, flags) = parse_args(args, &["--dir"], &["--force", "--kotlin"])?;
    if slugs.is_empty() {
        return Err(format!("expected at least one slug\n{USAGE}"));
    }
    let dir = Path::new(flags.get("--dir").copied().unwrap_or("."));
    let added = add_plugins(dir, &slugs, flags.contains_key("--force"), language(&flags))?;
    let mut out = String::new();
    for plugin in &added {
        let verb = match plugin.origin {
            PluginOrigin::Generated => "generated",
            PluginOrigin::Existing => "kept",
            PluginOrigin::HandCrafted => "using",
        };
        let _ = writeln!(out, "+ {}: {verb} {}", plugin.slug, plugin.path);
        for note in &plugin.notes {
            let _ = writeln!(out, "    - {note}");
        }
    }
    out.push_str("Updated Cargo.toml and scion.toml.\n");
    if fs::read_to_string(dir.join("Cargo.toml")).is_ok_and(|cargo| cargo.lines().any(|line| table_header(line) == Some("workspace.dependencies"))) {
        let sells = slugs.contains(&crate::commerce::STORE_SLUG).then(|| crate::commerce::STORE.to_owned());
        let crates: Vec<String> = sells.into_iter().chain(added.iter().map(|plugin| plugin.crate_name.clone())).collect();
        let _ = writeln!(out, "A screen in a crate of its own takes one of these in its Cargo.toml: {}", crates.iter().map(|name| format!("`{name}.workspace = true`")).collect::<Vec<_>>().join(", "));
    }
    out.push_str(&crate::lockfile::after_a_change(dir));
    Ok(out)
}

// ---------------------------------------------------------------------------
// `scion plugin new`: the typed native plugin contract
// ---------------------------------------------------------------------------

/// The operations of a plugin that somebody writes: lines as the catalogue has them, separated by `;`, or only names,
/// whose methods then take and return JSON. Nothing at all gives a call and a stream that work.
fn custom_operations(methods: Option<&str>, streams: Option<&str>) -> Result<Vec<Operation>, String> {
    let lines: Vec<String> = match (methods, streams) {
        (None, None) => generator::SAMPLE.map(str::to_string).to_vec(),
        (Some(methods), None) if methods.contains("->") => methods.split(';').map(|line| line.trim().to_string()).filter(|line| !line.is_empty()).collect(),
        (_, _) => {
            let named = |names: Option<&str>, kind: &str| -> Vec<String> {
                names.unwrap_or_default().split(',').map(str::trim).filter(|name| !name.is_empty()).map(|name| format!("{name} {kind}")).collect()
            };
            [named(methods, "call"), named(streams, "stream")].concat()
        }
    };
    if lines.is_empty() {
        return Err("name at least one method: --methods pay,refund [--streams status], or none of the two for an example".to_string());
    }
    lines
        .iter()
        .map(|line| {
            let operation = Operation::parse(line, PluginTier::TierB)?;
            let name = &operation.name;
            let ok = name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') && name.starts_with(|c: char| c.is_ascii_lowercase());
            if ok { Ok(operation) } else { Err(format!("method '{name}' must be snake_case")) }
        })
        .collect()
}

/// Builds the catalog-shaped entry for a hand-written Tier B plugin called `name`.
fn custom_entry(name: &str, operations: Vec<Operation>, category: Category, ios_frameworks: &[String]) -> Result<PluginEntry, String> {
    let valid = name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && name.chars().next().is_some_and(|c| c.is_ascii_lowercase());
    if !valid {
        return Err(format!("plugin name '{name}' must be lowercase-kebab (a-z, 0-9, -)"));
    }
    if JAVA_WORDS.contains(&name) {
        return Err(format!("plugin name '{name}' is a word of Java, and its Android adapter is in a package of that name"));
    }
    let display = name
        .split('-')
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ");
    let (mut ios_plist_keys, mut android_permissions) = (Vec::new(), Vec::new());
    for operation in &operations {
        if let OperationKind::Permission { ios, android } = &operation.kind {
            let why = format!("Say here why the app asks for the {} permission.", operation.name);
            ios_plist_keys.extend(ios.iter().map(|key| PlistEntry { key: key.clone(), value: PlistValue::Text(why.clone()) }));
            android_permissions.extend(android.iter().cloned());
        }
    }
    let mut entry = PluginEntry {
        slug: name.to_string(),
        name: display.clone(),
        category,
        tier: PluginTier::TierB,
        summary: format!("{display}: a native SDK behind the typed Scion plugin contract"),
        platforms: Platforms { ios: true, android: true, web: false },
        ios_frameworks: ios_frameworks.to_vec(),
        ios_plist_keys,
        ios_entitlements: Vec::new(),
        android_permissions,
        android_maven_deps: Vec::new(),
        android_min_sdk: None,
        android_components: Vec::new(),
        env_secrets: Vec::new(),
        optional_secrets: Vec::new(),
        base_url: String::new(),
        auth: Vec::new(),
        operations,
        quickstart_snippet: String::new(),
        caveats: scion_plugin::Caveats::default(),
    };
    entry.check_operations()?;
    let (ident, ty) = (name.replace('-', "_"), generator::type_name(&entry));
    entry.quickstart_snippet = if entry.is_typed() {
        format!(
            "use scion_plugin_{ident}::{{NativeFailure, {ty}}};\n\n/// The plugin in this app, or why nothing of it can work here.\npub fn quickstart() -> Result<{ty}, NativeFailure> {{\n    {ty}::linked()\n}}\n"
        )
    } else {
        format!(
            "use scion_plugin_{ident}::*;\n\nfn demo() -> Result<(), PluginError> {{\n    let plugin = {ty}::linked()?;\n    let _ = plugin.{first}(&json!({{}}))?;\n    Ok(())\n}}\n",
            first = entry.operations.first().map_or("call", |op| op.name.as_str()),
        )
    };
    Ok(entry)
}

pub(crate) fn pascal_case(slug: &str) -> String {
    slug.split(['-', '_'])
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        })
        .collect()
}

fn plugin_readme(entry: &PluginEntry, language: AndroidLanguage) -> String {
    let (extension, method) = match language {
        AndroidLanguage::Java => ("java", "method(\"..\", call -> { .. })"),
        AndroidLanguage::Kotlin => ("kt", "method(\"..\") { call -> .. }"),
    };
    let build = match language {
        AndroidLanguage::Java => "Every Scion build compiles both adapters into the app: the Swift with Xcode, the Java with a JDK.",
        AndroidLanguage::Kotlin => "Every Scion build compiles both adapters into the app: the Swift with Xcode, the Kotlin with Gradle.",
    };
    let ty = pascal_case(&entry.slug);
    let ident = entry.slug.replace('-', "_");
    let methods: Vec<String> = entry
        .operations
        .iter()
        .map(|op| format!("`{}` ({})", op.name, if op.kind == OperationKind::Stream { "stream" } else { "call" }))
        .collect();
    format!(
        r#"# scion-plugin-{slug}

A native plugin for Scion, scaffolded by `scion plugin new {slug}`. Methods: {methods}.

| Layer | File | You write |
| --- | --- | --- |
| Rust API the app calls | `src/lib.rs` | nothing: `{ty}Plugin::linked()?.{first}(&json!({{..}}))` is generated, with `MockPlugin` for tests |
| iOS adapter | `native/ios/{ty}Plugin.swift` | the methods: replace `.missing(..)` with `.does {{ call in .. }}` in the table |
| Android adapter | `native/android/{ty}Plugin.{extension}` | the methods: replace `missing("..", ..)` with `{method}` |

Both adapters and the Rust API carry the same table of methods. When the app starts Scion compares them, and
a method that one side lacks, or that nobody has written yet, is *unsupported* before anything calls it.

Every call ends once, as passed, failed, unsupported, not executed, blocked or inconclusive. Use
*inconclusive* when something was sent and nothing says how it ended, least of all "failed" for a purchase.

The host finds the adapter by its name: the class `ScionPlugin{ty}` on iOS and
`dev.scion.plugin.{ident}.{ty}Plugin` on Android. Nothing has to be registered.

{build}

See `docs/NATIVE_PLUGINS.md` in the Scion checkout.
"#,
        slug = entry.slug,
        methods = methods.join(", "),
        first = entry.operations.first().map(|op| op.name.as_str()).unwrap_or("call"),
    )
}

fn new_command(args: &[String]) -> Result<String, String> {
    let (names, flags) = parse_args(args, &["--dir", "--methods", "--streams", "--category", "--ios-frameworks"], &["--kotlin"])?;
    let [name] = names.as_slice() else {
        return Err(format!("expected exactly one plugin name\n{USAGE}"));
    };
    let category: Category = flags.get("--category").copied().unwrap_or("hardware").parse()?;
    let frameworks = flags.get("--ios-frameworks").copied().unwrap_or_default().split(',').map(str::trim);
    let frameworks: Vec<String> = frameworks.filter(|name| !name.is_empty()).map(str::to_string).collect();
    let operations = custom_operations(flags.get("--methods").copied(), flags.get("--streams").copied())?;
    let entry = custom_entry(name, operations, category, &frameworks)?;
    let dir = Path::new(flags.get("--dir").copied().unwrap_or("."));
    let language = language(&flags);
    let added = new_plugin(dir, &entry, language)?;
    let (extension, compiled) = match language {
        AndroidLanguage::Java => ("java", "every Android build compiles it"),
        AndroidLanguage::Kotlin => ("kt", "every Android build compiles it, with Gradle"),
    };
    Ok(format!(
        "+ {slug}: scaffolded {path}\n    - Rust API: {path}/src/lib.rs ({ty}::linked())\n    - iOS adapter: {path}/native/ios/{ty}Plugin.swift (every iOS build compiles it)\n    - Android adapter: {path}/native/android/{ty}Plugin.{extension} ({compiled})\n    - Guide: {path}/README.md\nUpdated Cargo.toml and scion.toml.\n{lock}",
        slug = entry.slug,
        path = added,
        ty = pascal_case(&entry.slug),
        lock = crate::lockfile::after_a_change(dir),
    ))
}

/// `scion plugin lock`: has the platform's own tool resolve what the plugins of an app declare, and keeps its lock
/// file in the app. A build takes what is in there, or does not begin.
fn lock_command(args: &[String]) -> Result<String, String> {
    let (names, flags) = parse_args(args, &["--dir", "--package"], &[])?;
    if !names.is_empty() {
        return Err(format!("`scion plugin lock` takes no plugin: it locks those of the app\n{USAGE}"));
    }
    let root = PathBuf::from(flags.get("--dir").copied().unwrap_or("."));
    let package = crate::ship::resolve_package(&root, flags.get("--package").map(ToString::to_string));
    let ios = || {
        let mut opts = crate::ship::ShipOptions::for_app(crate::ship::ShipPlatform::Ios, &package, root.clone())?;
        let settings = crate::release::ReleaseSettings::resolve(&mut opts)?;
        crate::xcode::lock_packages(&opts, &settings)
    };
    let android = || crate::gradle::lock_libraries(&crate::ship::ShipOptions::for_app(crate::ship::ShipPlatform::Android, &package, root.clone())?);
    locked([
        ("iOS", ios(), "pins the Swift packages and what they pull in"),
        ("Android", android(), "has the SHA-256 of everything Maven brings into the app"),
    ])
}

/// A phone, where its lock is if it has something to lock, and what the lock is for.
type LockedHalf<'a> = (&'a str, Result<Option<PathBuf>, String>, &'a str);

/// What came of locking each phone's half. One that cannot be locked here, such as Swift packages without a Mac, does not
/// keep the other from it, and the command still fails.
fn locked(halves: [LockedHalf<'_>; 2]) -> Result<String, String> {
    let (mut done, mut failed) = (String::new(), Vec::new());
    for (phone, end, what) in halves {
        match end {
            Ok(Some(lock)) => {
                let _ = writeln!(done, "+ {} {what}. Commit it.", lock.display());
            }
            Ok(None) => {}
            Err(why) => failed.push(format!("{phone} is not locked: {why}")),
        }
    }
    if !failed.is_empty() {
        return Err(format!("{}{}", if done.is_empty() { String::new() } else { format!("only a part is done.\n{done}") }, failed.join("\n")));
    }
    if done.is_empty() {
        done.push_str("Nothing to lock: no plugin of this app takes anything from Swift packages or Maven.\n");
    }
    Ok(done)
}

/// Writes the plugin crate for `entry` under `plugins/` and registers it in the app. Returns the
/// crate's relative path.
pub fn new_plugin(project_root: &Path, entry: &PluginEntry, language: AndroidLanguage) -> Result<String, String> {
    let root = project_root
        .canonicalize()
        .map_err(|e| format!("cannot open {}: {e}", project_root.display()))?;
    let cargo_path = root.join("Cargo.toml");
    let mut cargo = fs::read_to_string(&cargo_path)
        .map_err(|e| format!("cannot read {}: {e}", cargo_path.display()))?;
    if !cargo.lines().any(|l| table_header(l) == Some("package")) {
        return Err(format!("{} is not an app crate; pass --dir <app>", cargo_path.display()));
    }
    let scion_path = root.join("scion.toml");
    let mut scion = fs::read_to_string(&scion_path).unwrap_or_default();
    let dir = root.join("plugins").join(entry.crate_name());
    if dir.join("Cargo.toml").is_file() {
        return Err(format!("{} already exists", dir.display()));
    }
    let source = scion_source(&root, &cargo, &dir)?;
    let mut files = generator::generate_in(entry, &source, language);
    // A plugin of the app's own has its adapters as sources in `native/`, the one place `scion check` allows them,
    // and every build compiles them there.
    let own = |text: &str| text.replace("adapters/", "native/").replace(".tmpl", "");
    files = files
        .into_iter()
        .map(|(path, text)| match path.as_str() {
            "src/lib.rs" => (path, own(&text)),
            _ if path.starts_with("adapters/") => (own(&path), text),
            _ => (path, text),
        })
        .collect();
    files.insert("README.md".to_string(), plugin_readme(entry, language));
    generator::write_files(&dir, &files).map_err(|e| format!("failed to write {}: {e}", dir.display()))?;

    let path = relative_path(&root, &dir);
    let manifest = parse_plugin_manifest(&generator::plugin_manifest(entry))?;
    let crate_name = entry.crate_name();
    cargo = insert_key(&cargo, "dependencies", &crate_name, &format!("{crate_name} = {{ path = \"{path}\" }}"));
    for (_, section) in registration(entry, &crate_name, &path, &manifest) {
        append_section(&mut scion, &section);
    }
    scion = insert_key(&scion, "ota.allowed_plugins", &entry.slug, &format!("{} = true", entry.slug));
    for (file, contents) in [(&cargo_path, &cargo), (&scion_path, &scion)] {
        fs::write(file, contents).map_err(|e| format!("failed to write {}: {e}", file.display()))?;
    }
    discover_plugins(&root)?;
    Ok(path)
}

/// Where the crate behind an added plugin came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginOrigin {
    /// Generated from the catalog.
    Generated,
    /// Generated by an earlier `scion plugin add` and left untouched.
    Existing,
    /// Maintained by hand in a `plugins/` directory.
    HandCrafted,
}

/// One plugin installed by [`add_plugins`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddedPlugin {
    /// Catalog slug.
    pub slug: String,
    /// Cargo package name.
    pub crate_name: String,
    /// Crate directory, relative to the app.
    pub path: String,
    /// Where the crate came from.
    pub origin: PluginOrigin,
    /// What is left for the developer to do.
    pub notes: Vec<String>,
}

/// Adds catalog plugins to the app in `project_root`: resolves or generates each crate, then
/// registers it in `Cargo.toml` and `scion.toml`.
///
/// Nothing is written unless every slug resolves. Adding a plugin again changes nothing, except
/// that `force` regenerates a generated crate. `language` is that of the Android adapters that are generated.
pub fn add_plugins(
    project_root: &Path,
    slugs: &[&str],
    force: bool,
    language: AndroidLanguage,
) -> Result<Vec<AddedPlugin>, String> {
    let root = project_root
        .canonicalize()
        .map_err(|e| format!("cannot open {}: {e}", project_root.display()))?;
    let cargo_path = root.join("Cargo.toml");
    let mut cargo = fs::read_to_string(&cargo_path)
        .map_err(|e| format!("cannot read {}: {e}", cargo_path.display()))?;
    if !cargo.lines().any(|l| table_header(l) == Some("package")) {
        return Err(format!(
            "{} is not an app crate; pass --dir <app>",
            cargo_path.display()
        ));
    }
    let scion_path = root.join("scion.toml");
    let mut scion = match fs::read_to_string(&scion_path) {
        Ok(src) => src,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("cannot read {}: {e}", scion_path.display())),
    };
    if section_value(&scion, "ota", "allowed_plugins").is_some() {
        return Err(
            "scion.toml sets `allowed_plugins` inline; move it to an [ota.allowed_plugins] table \
             of `slug = true` lines"
                .to_string(),
        );
    }

    discover_plugins(&root)?;

    // `store` is a crate over the plugins of the two stores, and no entry of the catalogue.
    let sells = slugs.contains(&crate::commerce::STORE_SLUG);
    let slugs: Vec<&str> = slugs.iter().flat_map(|slug| if *slug == crate::commerce::STORE_SLUG { crate::commerce::HALVES.to_vec() } else { vec![*slug] }).collect();
    if sells {
        let store = first_party(&root, &cargo, "store").ok_or(crate::commerce::NO_CHECKOUT)?;
        cargo = depend_on(&cargo, crate::commerce::STORE, &relative_path(&root, &store));
        if !scion.lines().any(|line| table_header(line) == Some("store.products")) {
            append_section(&mut scion, crate::commerce::FIRST_PRODUCTS);
        }
    }

    let mut entries: Vec<&PluginEntry> = Vec::new();
    for slug in slugs {
        let entry = lookup(slug)?;
        if !entries.contains(&entry) {
            entries.push(entry);
        }
    }
    // Cargo rejects two packages of one name, so apps in a workspace share generated crates.
    let mut packages = match workspace_root(&root) {
        Some(_) => workspace_packages(&root),
        None => BTreeMap::new(),
    };
    let mut added = Vec::new();
    let mut generated: Vec<(PathBuf, GeneratedFiles)> = Vec::new();
    // What would be generated and could never be a plugin. A crate somebody wrote for the same slug, or one
    // that was generated before the catalogue said so, is theirs and is kept.
    let mut refused: Vec<String> = Vec::new();
    for entry in entries {
        let (dir, origin) = match find_hand_crafted(&root, entry).or_else(|| first_party(&root, &cargo, &entry.slug)) {
            Some(dir) => (dir, PluginOrigin::HandCrafted),
            None => {
                let own = root.join(GENERATED_PLUGINS_DIR).join(entry.crate_name());
                let shared = packages.remove(&entry.crate_name());
                let dir = shared.and_then(|dir| dir.canonicalize().ok()).unwrap_or(own);
                let keep = dir.join("Cargo.toml").is_file() && !force;
                (
                    dir,
                    if keep {
                        PluginOrigin::Existing
                    } else {
                        PluginOrigin::Generated
                    },
                )
            }
        };
        if origin == PluginOrigin::Generated {
            refused.extend(refusal(entry));
        }
        let path = relative_path(&root, &dir);
        let (crate_name, manifest) = if origin == PluginOrigin::Generated {
            let source = scion_source(&root, &cargo, &dir)?;
            generated.push((dir, generator::generate_in(entry, &source, language)));
            (entry.crate_name(), generator::plugin_manifest(entry))
        } else {
            let package = fs::read_to_string(dir.join("Cargo.toml"))
                .ok()
                .and_then(|src| section_value(&src, "package", "name"))
                .and_then(|raw| parse_toml_scalar(&raw).ok())
                .unwrap_or_else(|| entry.crate_name());
            let manifest = fs::read_to_string(dir.join("scion-plugin.toml"))
                .unwrap_or_else(|_| generator::plugin_manifest(entry));
            (package, manifest)
        };
        let manifest = parse_plugin_manifest(&manifest)?;

        cargo = depend_on(&cargo, &crate_name, &path);
        let registered = parse_registered_plugins(&scion)?;
        let existing = registered.iter().find(|p| p.slug == entry.slug);
        for (table, section) in registration(entry, &crate_name, &path, &manifest) {
            if !existing.is_some_and(|p| p.tables.iter().any(|t| t == table)) {
                append_section(&mut scion, &section);
            }
        }
        let allow = format!("{} = true", entry.slug);
        scion = insert_key(&scion, "ota.allowed_plugins", &entry.slug, &allow);

        added.push(AddedPlugin {
            slug: entry.slug.clone(),
            crate_name,
            path,
            notes: follow_ups(entry, &manifest, origin, language),
            origin,
        });
    }

    // Nothing has been written yet. One refusal is the refusal of the list, so that nobody adds half of it.
    if !refused.is_empty() {
        return Err(format!("nothing was added.\n{}", refused.join("\n")));
    }
    for (dir, files) in &generated {
        generator::write_files(dir, files)
            .map_err(|e| format!("failed to write {}: {e}", dir.display()))?;
    }
    for (path, contents) in [(&cargo_path, &cargo), (&scion_path, &scion)] {
        fs::write(path, contents)
            .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    }
    // Fail now, rather than in `scion ship`, if the result does not load.
    discover_plugins(&root)?;
    Ok(added)
}

/// The crate of the plugin `slug` that comes with Scion, in the checkout the app has Scion from.
fn first_party(root: &Path, cargo: &str, slug: &str) -> Option<PathBuf> {
    let ScionSource::Path(crates) = scion_source(root, cargo, root).ok()? else { return None };
    let dir = root.join(crates).join("../plugins").join(slug);
    dir.join("Cargo.toml").is_file().then(|| dir.canonicalize().ok()).flatten()
}

/// Finds a hand-maintained crate for `entry` in the app's or its workspace's `plugins/` directory.
fn find_hand_crafted(root: &Path, entry: &PluginEntry) -> Option<PathBuf> {
    let workspace = workspace_root(root);
    [Some(root), workspace.as_deref()]
        .into_iter()
        .flatten()
        .flat_map(|base| {
            let plugins = base.join("plugins");
            [plugins.join(entry.crate_name()), plugins.join(&entry.slug)]
        })
        .find(|dir| dir.join("Cargo.toml").is_file())
}

/// Returns the directory of the Cargo workspace containing `root`.
fn workspace_root(root: &Path) -> Option<PathBuf> {
    root.ancestors()
        .find(|dir| {
            fs::read_to_string(dir.join("Cargo.toml"))
                .is_ok_and(|src| src.lines().any(|l| table_header(l) == Some("workspace")))
        })
        .map(Path::to_path_buf)
}

/// Works out where a crate generated into `crate_dir` gets its Scion dependencies, by copying how
/// the app itself depends on Scion.
fn scion_source(root: &Path, cargo: &str, crate_dir: &Path) -> Result<ScionSource, String> {
    const SCION_CRATES: [&str; 6] = [
        "scion-framework",
        "scion",
        "scion-ui",
        "scion-core",
        "scion-platform",
        "scion-plugin",
    ];
    let find = |src: &str, section: &str| {
        SCION_CRATES
            .iter()
            .find_map(|name| dependency_keys(src, section, name))
    };
    let mut base = root.to_path_buf();
    let mut keys = find(cargo, "dependencies").unwrap_or_default();
    if keys.get("workspace").is_some_and(|v| v == "true")
        && let Some(workspace) = workspace_root(root)
    {
        let src = fs::read_to_string(workspace.join("Cargo.toml")).unwrap_or_default();
        keys = find(&src, "workspace.dependencies").unwrap_or_default();
        base = workspace;
    }

    if let Some(path) = keys.get("path") {
        let scion_crate = base.join(path);
        let crates = scion_crate
            .canonicalize()
            .ok()
            .and_then(|dir| dir.parent().map(Path::to_path_buf))
            .filter(|dir| dir.join("scion-plugin/Cargo.toml").is_file())
            .ok_or_else(|| format!("no scion-plugin crate next to {}", scion_crate.display()))?;
        let portable = Path::new(path).is_relative();
        return Ok(ScionSource::Path(if portable {
            relative_path(crate_dir, &crates)
        } else {
            crates.display().to_string()
        }));
    }
    let spec: Vec<String> = ["git", "branch", "tag", "rev", "version"]
        .iter()
        .filter_map(|key| keys.get(*key).map(|value| format!("{key} = \"{value}\"")))
        .collect();
    if spec.is_empty() {
        return Err(
            "cannot tell where the app gets Scion from; add `scion` to [dependencies]".to_string(),
        );
    }
    Ok(ScionSource::Spec(spec.join(", ")))
}

/// Returns the string and boolean keys of Cargo dependency `name` in `[section]`, whichever of
/// Cargo's spellings it uses.
fn dependency_keys(src: &str, section: &str, name: &str) -> Option<BTreeMap<String, String>> {
    let mut keys = BTreeMap::new();
    let table = format!("{section}.{name}");
    let mut current = "";
    let mut lines = src.lines();
    while let Some(line) = lines.next() {
        if let Some(header) = table_header(line) {
            current = header;
            continue;
        }
        let mut statement = strip_toml_comment(line).to_string();
        // An inline table may hold an array that spans lines.
        while statement.matches(['{', '[']).count() > statement.matches(['}', ']']).count() {
            let Some(next) = lines.next() else { break };
            statement.push_str(strip_toml_comment(next).trim());
        }
        let Some((key, value)) = statement.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        if current == table {
            keys.extend(parse_toml_scalar(value).ok().map(|v| (key.to_string(), v)));
        } else if current == section && unquote_toml_key(key) == name {
            match value.strip_prefix('{').and_then(|v| v.strip_suffix('}')) {
                Some(inline) => {
                    for pair in inline.split(',') {
                        if let Some((k, v)) = pair.split_once('=')
                            && let Ok(v) = parse_toml_scalar(v.trim())
                        {
                            keys.insert(k.trim().to_string(), v);
                        }
                    }
                }
                None => keys.extend(
                    parse_toml_scalar(value)
                        .ok()
                        .map(|v| ("version".to_string(), v)),
                ),
            }
        } else if current == section
            && let Some((dep, sub)) = key.split_once('.')
            && dep == name
        {
            keys.extend(parse_toml_scalar(value).ok().map(|v| (sub.to_string(), v)));
        }
    }
    (!keys.is_empty()).then_some(keys)
}

/// `cargo` with a dependency on the crate at `path`. An app whose screens are crates of their own has its paths in
/// `[workspace.dependencies]`, where each of those crates can take it from too.
fn depend_on(cargo: &str, name: &str, path: &str) -> String {
    let line = format!("{name} = {{ path = \"{path}\" }}");
    let shared = cargo.lines().any(|line| table_header(line) == Some("workspace.dependencies"));
    if !shared || dependency_keys(cargo, "dependencies", name).is_some() {
        return insert_key(cargo, "dependencies", name, &line);
    }
    let cargo = insert_key(cargo, "workspace.dependencies", name, &line);
    insert_key(&cargo, "dependencies", name, &format!("{name}.workspace = true"))
}

/// Adds `line` to `[section]` of TOML `src` unless the section already sets `key`. Creates the
/// section when it is missing, and leaves every other byte alone.
fn insert_key(src: &str, section: &str, key: &str, line: &str) -> String {
    let table = format!("{section}.{key}");
    let mut current = None;
    let mut insert_at = None;
    let mut offset = 0;
    for raw in src.split_inclusive('\n') {
        offset += raw.len();
        if let Some(header) = table_header(raw) {
            if header == table {
                return src.to_string();
            }
            current = Some(header);
        } else if current == Some(section)
            && let Some((k, _)) = strip_toml_comment(raw).split_once('=')
        {
            let k = k.trim();
            if unquote_toml_key(k) == key || k.split('.').next() == Some(key) {
                return src.to_string();
            }
        }
        // Trailing comments usually describe the next section.
        if current == Some(section) && !strip_toml_comment(raw).trim().is_empty() {
            insert_at = Some(offset);
        }
    }

    let mut out = src.to_string();
    match insert_at {
        Some(at) => {
            let before = if out[..at].ends_with('\n') { "" } else { "\n" };
            out.insert_str(at, &format!("{before}{line}\n"));
        }
        None => append_section(&mut out, &format!("[{section}]\n{line}\n")),
    }
    out
}

/// Appends `section` to TOML `src`, separated by one blank line.
fn append_section(src: &mut String, section: &str) {
    if !src.is_empty() {
        let kept = src.trim_end().len();
        src.truncate(kept);
        src.push_str(if src.is_empty() { "" } else { "\n\n" });
    }
    src.push_str(section);
}

/// Renders a plugin's `scion.toml` registration as `(table, TOML)` pairs, with tables named as in
/// [`RegisteredPlugin::tables`].
fn registration(
    entry: &PluginEntry,
    crate_name: &str,
    path: &str,
    manifest: &PluginManifest,
) -> Vec<(&'static str, String)> {
    let slug = &entry.slug;
    let mut main = format!(
        "[plugins.{slug}]\ncrate = \"{crate_name}\"\ntier = \"{}\"\npath = \"{path}\"\n",
        entry.tier
    );
    if !entry.env_secrets.is_empty() {
        let secrets = generator::string_array(&entry.env_secrets);
        let _ = writeln!(main, "secrets = {secrets}");
    }
    let mut sections = vec![("plugin", main)];
    for (table, map) in [
        ("ios.info_plist", &manifest.ios.info_plist),
        ("ios.entitlements", &manifest.ios.entitlements),
    ] {
        if map.is_empty() {
            continue;
        }
        let entries: Vec<PlistEntry> = map
            .iter()
            .map(|(key, raw)| PlistEntry {
                key: key.clone(),
                value: plist_value(raw),
            })
            .collect();
        let header = format!("plugins.{slug}.{table}");
        let section = generator::plist_table(&header, &entries);
        sections.push((table, section.trim_start().to_string()));
    }
    let android = &manifest.android;
    if !android.permissions.is_empty() || !android.activities.is_empty() {
        let permissions = generator::string_array(&android.permissions);
        let mut section = format!("[plugins.{slug}.android]\npermissions = {permissions}\n");
        if !android.activities.is_empty() {
            let activities = generator::string_array(&android.activities);
            let _ = writeln!(section, "activities = {activities}");
        }
        sections.push(("android", section));
    }
    sections
}

/// Why `entry` is not generated, for the two standings that no adapter helps.
fn refusal(entry: &PluginEntry) -> Option<String> {
    match entry.standing() {
        Standing::Delegated { to } => Some(format!(
            "  {}: Scion has this already, as `{to}`. Use that: a second implementation would have no adapter.",
            entry.slug
        )),
        Standing::Unsupported { why } => Some(format!("  {}: unsupported. {why}.", entry.slug)),
        _ => None,
    }
}

/// Lists what the developer still has to do after adding `entry`.
fn follow_ups(entry: &PluginEntry, manifest: &PluginManifest, origin: PluginOrigin, language: AndroidLanguage) -> Vec<String> {
    let mut notes = Vec::new();
    for secret in entry.required_secrets() {
        notes.push(format!("store {secret} in SecureStorage"));
    }
    let ios = &manifest.ios;
    let ios = ios.info_plist.iter().chain(&ios.entitlements);
    let android = manifest.android.activities.iter();
    for (name, value) in ios
        .map(|(key, value)| (key.as_str(), value))
        .chain(android.map(|xml| ("android activities", xml)))
    {
        if ["REPLACE_WITH_", "example."].iter().any(|p| value.contains(p)) {
            notes.push(format!("replace the placeholder {name} in scion.toml"));
        }
    }
    if origin != PluginOrigin::HandCrafted {
        match entry.standing() {
            Standing::Defective(defects) => {
                notes.extend(defects.iter().map(|defect| format!("the entry is defective: {}", defect.text())));
            }
            // Only for a crate that was kept: a new one is refused before this.
            standing @ (Standing::Delegated { .. } | Standing::Unsupported { .. }) => notes.push(standing.text()),
            Standing::Partial if entry.tier == PluginTier::TierA => notes.push(
                "tested against a generated mock only: nobody has sent a request of this plugin to the service".to_string(),
            ),
            _ => {}
        }
        notes.extend(entry.caveats.note.iter().map(|note| format!("note: {note}")));
        match entry.tier {
            // An adapter is no help for what the framework has or no build can make.
            _ if !entry.standing().can_be_added() => {}
            PluginTier::TierA => {}
            PluginTier::TierB => notes.extend(adapter_notes(entry, language)),
            PluginTier::TierC => {
                notes.push("pin the vendor SDK (https URL + SHA-256) in scion-plugin.toml".to_string());
                notes.extend(adapter_notes(entry, language));
            }
        }
    }
    notes
}

/// What there is still to do for the native half of `entry`, phone by phone. It is what `docs/NATIVE_PLUGINS.md`
/// says under "What does not work yet": a plugin with no adapter in the app is blocked, and this must not read
/// as if adding it were all there is to do.
fn adapter_notes(entry: &PluginEntry, language: AndroidLanguage) -> Vec<String> {
    let mut notes = Vec::new();
    let name = pascal_case(&entry.slug);
    // The one that both hosts bring.
    if entry.crate_name() == crate::android_adapters::BUILT_IN {
        return notes;
    }
    if entry.platforms.android {
        let blocked = "Until it is in the app every method is blocked on Android";
        let libraries = entry.android_maven_deps.join(", ");
        let gradle = "Run `scion plugin lock` once, for Gradle, and commit what it writes";
        notes.push(if generator::written_android(entry).is_some() {
            let stays = if language == AndroidLanguage::Kotlin { ", in Java whatever `--kotlin` says" } else { "" };
            let over = if libraries.is_empty() { String::new() } else { format!(" over {libraries}. {gradle}") };
            format!("Android: the adapter is written{stays} (native/android/{name}Plugin.java), and every Android build compiles it into the app{over}")
        } else {
            let file = if language == AndroidLanguage::Kotlin { format!("{name}Plugin.kt") } else { format!("{name}Plugin.java") };
            let with = match (libraries.is_empty(), language) {
                (true, AndroidLanguage::Java) => String::new(),
                (true, AndroidLanguage::Kotlin) => ", with Gradle".to_string(),
                (false, _) => format!(" with {libraries}. {gradle}"),
            };
            let with = with.trim_end_matches('.');
            format!(
                "Android: write the adapter: start from adapters/android/{file}.tmpl and save it as native/android/{file}, \
                 where every Android build compiles it{with}. {blocked}"
            )
        });
    }
    if entry.platforms.ios {
        let vendor = if entry.tier == PluginTier::TierC { ", which needs the vendor's SDK" } else { "" };
        notes.push(if generator::written_ios(entry).is_some() {
            format!("iOS: the adapter is written (native/ios/{name}Plugin.swift), and every iOS build compiles it into the app")
        } else {
            format!(
                "iOS: write the adapter{vendor}: start from adapters/ios/ and save both files without `.tmpl` in native/ios/, \
                 where every iOS build compiles them. Until it is in the app every method is blocked on iOS"
            )
        });
    }
    notes
}

/// Expresses absolute path `to` relative to absolute directory `from`, with `/` separators.
fn relative_path(from: &Path, to: &Path) -> String {
    let from: Vec<Component> = from.components().collect();
    let to: Vec<Component> = to.components().collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n("..".to_string(), from.len() - shared);
    let down = to[shared..]
        .iter()
        .map(|c| c.as_os_str().to_string_lossy().into_owned());
    up.chain(down).collect::<Vec<_>>().join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_half_that_cannot_be_locked_does_not_keep_the_other_from_it() {
        let lock = || Ok(Some(PathBuf::from("app/verification-metadata.xml")));
        let error = locked([("iOS", Err("blocked: Xcode resolves Swift packages".into()), "x"), ("Android", lock(), "has the SHA-256")]).unwrap_err();
        assert!(error.contains("+ app/verification-metadata.xml has the SHA-256") && error.contains("iOS is not locked: blocked: Xcode"), "{error}");
        assert!(locked([("iOS", Ok(None), "x"), ("Android", lock(), "y")]).unwrap().contains("Commit it"));
        assert!(locked([("iOS", Ok(None), "x"), ("Android", Ok(None), "y")]).unwrap().contains("Nothing to lock"));
    }

    /// The app's table stands in the place of the plugin's, so what the plugin asks for later never reaches the app. iOS
    /// ends an app that opens the microphone without its text.
    #[test]
    fn a_key_the_plugin_gained_is_named_until_the_app_says_it_does_without() {
        let app = crate::ship::TempDirGuard::new("left_out").unwrap();
        let write = |path: &str, text: &str| {
            fs::create_dir_all(app.path().join(path).parent().unwrap()).unwrap();
            fs::write(app.path().join(path), text).unwrap();
        };
        write("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        write("src/lib.rs", "");
        write("plugins/lens/Cargo.toml", "[package]\nname = \"scion-plugin-lens\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        let plugin = |info: &str, android: &str| {
            write("plugins/lens/scion-plugin.toml", &format!("[plugin]\nname = \"scion-plugin-lens\"\n[ios.info_plist]\nNSCameraUsageDescription = \"Lens\"\n{info}\n[android]\npermissions = [\"android.permission.CAMERA\"{android}]\n"));
        };
        let registered = |without: &str| {
            write("scion.toml", &format!("[plugins.lens]\npath = \"plugins/lens\"\n{without}\n[plugins.lens.ios.info_plist]\nNSCameraUsageDescription = \"My words\"\n[plugins.lens.android]\npermissions = [\"android.permission.CAMERA\"]\n"));
        };
        let left_out = |phone: &str| left_out_by_app(app.path(), "app", phone).unwrap();
        plugin("", "");
        registered("");
        assert_eq!((left_out("ios"), left_out("android")), (Vec::new(), Vec::new()), "another text is a text");

        plugin("NSMicrophoneUsageDescription = \"Sound\"", ", \"android.permission.RECORD_AUDIO\"");
        for (phone, key) in [("ios", "NSMicrophoneUsageDescription"), ("android", "android.permission.RECORD_AUDIO")] {
            let notes = left_out(phone);
            assert!(notes.len() == 1 && notes[0].starts_with(&format!("lens: scion.toml leaves out {key}, ")), "{notes:?}");
        }
        registered("without = [\"NSMicrophoneUsageDescription\"]");
        assert_eq!(left_out("ios"), Vec::<String>::new());
        assert_eq!(left_out("android").len(), 1);
    }

    /// A crate that is only a dependency compiled, and the app went without its service and its permissions.
    #[test]
    fn a_plugin_that_is_only_a_dependency_is_refused_until_it_is_named() {
        let dir = crate::ship::TempDirGuard::new("unnamed_plugin").unwrap();
        let write = |path: &str, text: &str| {
            fs::create_dir_all(dir.path().join(path).parent().unwrap()).unwrap();
            fs::write(dir.path().join(path), text).unwrap();
        };
        let package = |name: &str, needs: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n\n[dependencies]\n{needs}");
        // Through a crate of the app's own, as `plugins/store` brings those of the two stores.
        write("app/Cargo.toml", &package("app", "between = { path = \"../between\" }\n"));
        write("between/Cargo.toml", &package("between", "scion-plugin-push = { path = \"../push\" }\n"));
        write("push/Cargo.toml", &package("scion-plugin-push", ""));
        for at in ["app", "between", "push"] {
            write(&format!("{at}/src/lib.rs"), "");
        }
        write("push/scion-plugin.toml", "[plugin]\nname = \"scion-plugin-push\"\nnative = [\"android\"]\n");
        let app = dir.path().join("app");
        crate::lockfile::bring_along(&app).unwrap();
        let error = left_out_by_app(&app, "app", "android").unwrap_err();
        assert!(error.contains("app depends on scion-plugin-push") && error.ends_with("[plugins.push] with path = \"../push\""), "{error}");
        assert_eq!(left_out_by_app(&app, "app", "ios"), Ok(Vec::new()), "it has no half for iOS");
        write("app/scion.toml", "[plugins.push]\npath = \"../push\"\n");
        assert_eq!(left_out_by_app(&app, "app", "android"), Ok(Vec::new()));
        assert_eq!(app_plugin_crates(&app, "app").unwrap().len(), 1);
    }

    /// A key that the parser does not know was dropped, and the app went without what it asks for.
    #[test]
    fn a_manifest_says_what_it_does_not_know() {
        for (text, why) in [
            ("[plugin]\nname = \"a\"\nnativ = [\"ios\"]", "line 3: [plugin] has no key `nativ`"),
            ("[plugin]\nname = \"a\"\n[android]\npermission = [\"x\"]", "[android] has no key `permission`"),
            ("[plugin]\nname = \"a\"\n[ios]\nframework = [\"x\"]", "[ios] has no key `framework`"),
            ("[plugin]\nname = \"a\"\n[ios.infoplist]\nA = \"x\"", "there is no section [ios.infoplist]"),
            ("[plugin]\nname = \"a\"\n[android]\npermissions = \"x\"", "`permissions` takes a list"),
            ("[plugin]\nname = \"a\"\n[android]\naar_url = [\"x\"]", "`aar_url` takes one value"),
            ("[plugin]\nname = \"a\"\n[android]\nmin_sdk = \"eight\"", "min_sdk = eight"),
            ("[plugin]\nname = \"a\"\npath = \"x\"", "[plugin] has no key `path`"),
        ] {
            let error = parse_plugin_manifest(text).unwrap_err();
            assert!(error.contains(why), "{why}: {error}");
        }
        // Every key is free here, and a section of somebody else is theirs.
        parse_plugin_manifest("[plugin]\nname = \"a\"\n[ios.info_plist]\nNSAnything = \"x\"\n[ai]\nbackend = \"hybrid\"\n").unwrap();
    }

    #[test]
    fn a_defect_of_an_entry_is_said_to_whoever_adds_it() {
        let source = include_str!("../../scion-plugin/catalog.toml");
        let planted = source.replacen("slug = \"livekit\"\n", "slug = \"livekit\"\ndefects = [\"min-sdk\"]\n", 1);
        let catalog = PluginCatalog::parse(&planted).unwrap();
        let notes = follow_ups(catalog.get("livekit").unwrap(), &PluginManifest::default(), PluginOrigin::Generated, AndroidLanguage::Java);
        assert!(notes.iter().any(|note| note.starts_with("the entry is defective: its Android library needs a newer Android")), "{notes:?}");
    }

    #[test]
    fn insert_key_appends_once_and_preserves_the_rest() {
        let src = "[package]\nname = \"a\"\n\n[dependencies]\nx = \"1\"\n\n# note\n[dev-dependencies]\ny = \"2\"\n";
        let once = insert_key(src, "dependencies", "z", "z = \"3\"");
        assert_eq!(once, src.replace("x = \"1\"\n", "x = \"1\"\nz = \"3\"\n"));
        assert_eq!(insert_key(&once, "dependencies", "z", "z = \"3\""), once);

        // Every spelling Cargo accepts counts as present.
        for present in [
            "[dependencies]\nz.workspace = true\n",
            "[dependencies]\n\"z\" = \"1\"\n",
            "[dependencies.z]\npath = \"p\"\n",
        ] {
            assert_eq!(insert_key(present, "dependencies", "z", "z = 1"), present);
        }
        // Missing section, missing trailing newline, and an empty file.
        assert_eq!(
            insert_key("[a]\nb = 1", "dependencies", "z", "z = 1"),
            "[a]\nb = 1\n\n[dependencies]\nz = 1\n"
        );
        assert_eq!(insert_key("[d]\na = 1", "d", "z", "z = 1"), "[d]\na = 1\nz = 1\n");
        assert_eq!(insert_key("", "d", "z", "z = 1"), "[d]\nz = 1\n");
        // A key with the same prefix is a different key.
        assert!(insert_key("[d]\nzz = 1\n", "d", "z", "z = 1").contains("\nz = 1\n"));
    }

    #[test]
    fn dependency_keys_reads_every_cargo_spelling() {
        let get = |src: &str, key: &str| {
            dependency_keys(src, "dependencies", "scion-ui").and_then(|keys| keys.get(key).cloned())
        };
        assert_eq!(get("[dependencies]\nscion-ui = \"0.1\"", "version").as_deref(), Some("0.1"));
        assert_eq!(
            get("[dependencies]\nscion-ui = { path = \"../ui\", features = [\"a\", \"b\"] } # c", "path").as_deref(),
            Some("../ui")
        );
        assert_eq!(
            get("[dependencies]\nscion-ui = { path = \"../ui\", features = [ # c\n  \"a\",\n] }\nx = 1", "path").as_deref(),
            Some("../ui")
        );
        assert_eq!(get("[dependencies]\nscion-ui.workspace = true", "workspace").as_deref(), Some("true"));
        assert_eq!(get("[dependencies.scion-ui]\ngit = \"https://x\"", "git").as_deref(), Some("https://x"));
        assert_eq!(get("[dev-dependencies]\nscion-ui = \"0.1\"", "version"), None);
        assert_eq!(get("[dependencies]\nscion-ui-extra = \"0.1\"", "version"), None);
    }

    #[test]
    fn relative_paths_climb_and_descend() {
        let rel = |a: &str, b: &str| relative_path(Path::new(a), Path::new(b));
        assert_eq!(rel("/a/b", "/a/b/c/d"), "c/d");
        assert_eq!(rel("/a/b/c", "/a/x"), "../../x");
        assert_eq!(rel("/a/b/.scion/plugins/p", "/a/crates"), "../../../../crates");
    }

    #[test]
    fn array_plist_values_union_across_plugins_and_the_base() {
        let manifest = |modes: &str| {
            parse_plugin_manifest(&format!(
                "[plugin]\nname = \"p\"\n[ios.info_plist]\nUIBackgroundModes = {modes}\n[ios.entitlements]\ndomains = {modes}\n"
            ))
            .unwrap()
        };
        let plugins = [
            manifest("[\"audio\", \"voip\"]"),
            manifest("[\"voip\", \"fetch\"]"),
        ];
        let count = |xml: &str, mode: &str| xml.matches(&format!("<string>{mode}</string>")).count();

        let fresh = merge_ios_plist("<plist>\n<dict>\n</dict>\n</plist>\n", &plugins);
        let base = "<dict>\n    <key>UIBackgroundModes</key>\n    <array>\n        <string>location</string>\n    </array>\n</dict>\n";
        let extended = merge_ios_plist(base, &plugins);
        let entitlements = merge_ios_entitlements(&plugins).unwrap();
        for xml in [&fresh, &extended, &entitlements] {
            for mode in ["audio", "voip", "fetch"] {
                assert_eq!(count(xml, mode), 1, "{mode} in {xml}");
            }
        }
        assert_eq!(count(&extended, "location"), 1);
        assert_eq!(merge_ios_plist(&fresh, &plugins), fresh);
        assert_eq!(merge_ios_plist(&extended, &plugins), extended);
    }

    /// `aapt2` refuses a `<queries>` child inside `<application>`, and a component outside it.
    #[test]
    fn queries_and_components_land_in_their_own_parents() {
        let plugin = parse_plugin_manifest(
            "[plugin]\nname = \"p\"\n[android]\npermissions = [\"android.permission.CAMERA\"]\n\
             activities = ['<service android:name=\"p.Job\" />']\n\
             queries = ['<package android:name=\"com.other\" />', '<provider android:authorities=\"com.other.files\" />']\n",
        )
        .unwrap();
        let mut second = plugin.clone();
        second.android.queries.push("<package android:name=\"com.third\" />".into());
        let plugins = [plugin, second];
        let base = "<manifest>\n    <application>\n    </application>\n</manifest>\n";
        let merged = merge_android_manifest(base, &plugins);

        let between = |open: &str, close: &str| -> String {
            merged.split_once(open).and_then(|(_, rest)| rest.split_once(close)).unwrap().0.to_string()
        };
        let (queries, application) = (between("<queries>", "</queries>"), between("<application>", "</application>"));
        for fragment in ["\"com.other\"", "\"com.other.files\"", "\"com.third\""] {
            assert_eq!(queries.matches(fragment).count(), 1, "{fragment} in {merged}");
            assert!(!application.contains(fragment), "{merged}");
        }
        assert!(application.contains("p.Job") && !queries.contains("p.Job"), "{merged}");
        assert!(merged.find("</queries>") < merged.find("<application>"), "{merged}");
        assert_eq!(merge_android_manifest(&merged, &plugins), merged);

        // A manifest that has a block keeps the one.
        let extended = merge_android_manifest(&merged.replace("com.third", "com.fourth"), &plugins);
        assert_eq!(extended.matches("<queries>").count(), 1, "{extended}");
        assert!(extended.contains("com.third") && extended.contains("com.fourth"), "{extended}");
    }

    #[test]
    fn an_app_table_without_queries_leaves_those_of_the_plugin() {
        let queries = |table: &str| {
            let mut manifest = parse_plugin_manifest(
                "[plugin]\nname = \"p\"\n[android]\nqueries = ['<package android:name=\"a\" />']\n",
            )
            .unwrap();
            let toml = format!("[plugins.p]\n\n[plugins.p.android]\n{table}\n");
            parse_registered_plugins(&toml).unwrap().remove(0).apply_to(&mut manifest);
            manifest.android.queries
        };
        assert_eq!(queries("permissions = []"), ["<package android:name=\"a\" />"]);
        assert_eq!(queries("queries = ['<package android:name=\"b\" />']"), ["<package android:name=\"b\" />"]);
    }

    #[test]
    fn unknown_slugs_and_options_are_rejected_with_help() {
        assert!(lookup("biometric").unwrap_err().contains("biometrics"));
        assert!(lookup("zzzz").unwrap_err().contains("scion plugin search"));
        let args: Vec<String> = ["--tier"].iter().map(|s| s.to_string()).collect();
        assert!(search_command(&args).unwrap_err().contains("needs a value"));
        assert!(search_command(&["--bogus".to_string()]).is_err());
    }
}
