//! Zero-Gradle `.scion-pkg` declarative plugin manifest (`scion-plugin.toml`),
//! versioned cache under `~/.scion/cache/plugins/`, pure-Rust SHA-256 verification,
//! and pure-Rust `Info.plist` / `AndroidManifest.xml` auto-merging.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::paths::cached_plugins_dir;

/// Parsed iOS section from a `scion-plugin.toml` manifest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct IosPluginConfig {
    /// Additional `Info.plist` key/value pairs (e.g. `NSCameraUsageDescription`).
    pub info_plist: BTreeMap<String, String>,
    /// Additional iOS entitlement key/value pairs (e.g. `aps-environment`).
    pub entitlements: BTreeMap<String, String>,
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
    /// iOS manifest & `.xcframework` archive declarations.
    pub ios: IosPluginConfig,
    /// Android manifest & `.aar` archive declarations.
    pub android: AndroidPluginConfig,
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
        use std::fmt::Write;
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
pub fn cached_plugin_artifact_path(plugin_name: &str, version: &str, filename: &str) -> PathBuf {
    cached_plugins_dir()
        .join(format!("{plugin_name}-{version}"))
        .join(filename)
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
/// Supported sections: `[plugin]`, `[ios]`, `[ios.info_plist]`, `[ios.entitlements]`, `[android]`.
pub fn parse_plugin_manifest(src: &str) -> Result<PluginManifest, String> {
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
                assign_array(&mut manifest, &section, &key, items);
                active_array_key = None;
                array_buf.clear();
            }
            continue;
        }

        if stripped.starts_with('[') && stripped.ends_with(']') {
            section = stripped[1..stripped.len() - 1].trim().to_string();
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

        if val.starts_with('[') {
            if val.ends_with(']') {
                let items = parse_toml_string_array(val)
                    .map_err(|e| format!("line {}: {e}", line_idx + 1))?;
                assign_array(&mut manifest, &section, &key, items);
            } else {
                active_array_key = Some(key);
                array_buf = val.to_string();
            }
        } else {
            let parsed = parse_toml_scalar(val)
                .map_err(|e| format!("line {}: {e}", line_idx + 1))?;
            assign_scalar(&mut manifest, &section, &key, parsed);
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

fn assign_scalar(manifest: &mut PluginManifest, section: &str, key: &str, value: String) {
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
        ("android", "aar_url") => manifest.android.aar_url = Some(value),
        ("android", "aar_sha256") => manifest.android.aar_sha256 = Some(value),
        _ => {}
    }
}

fn assign_array(manifest: &mut PluginManifest, section: &str, key: &str, items: Vec<String>) {
    match (section, key) {
        ("android", "permissions") => manifest.android.permissions.extend(items),
        ("android", "activities") => manifest.android.activities.extend(items),
        _ => {}
    }
}

fn strip_toml_comment(line: &str) -> &str {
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

fn unquote_toml_key(raw: &str) -> String {
    if (raw.starts_with('"') && raw.ends_with('"'))
        || (raw.starts_with('\'') && raw.ends_with('\''))
    {
        raw[1..raw.len() - 1].to_string()
    } else {
        raw.to_string()
    }
}

fn parse_toml_scalar(raw: &str) -> Result<String, String> {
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

fn parse_toml_string_array(raw: &str) -> Result<Vec<String>, String> {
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

/// Discovers and parses all `scion-plugin.toml` manifests inside `project_root`
/// (root `scion-plugin.toml` plus `plugins/*/scion-plugin.toml`), sorted deterministically.
pub fn discover_plugins(project_root: &Path) -> Result<Vec<PluginManifest>, String> {
    let mut paths = Vec::new();
    let root_manifest = project_root.join("scion-plugin.toml");
    if root_manifest.is_file() {
        paths.push(root_manifest);
    }
    let plugins_dir = project_root.join("plugins");
    if plugins_dir.is_dir()
        && let Ok(entries) = fs::read_dir(&plugins_dir) {
            let mut sub: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path().join("scion-plugin.toml"))
                .filter(|p| p.is_file())
                .collect();
            sub.sort();
            paths.extend(sub);
        }

    let mut manifests = Vec::with_capacity(paths.len());
    for path in paths {
        let src = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        let parsed = parse_plugin_manifest(&src)
            .map_err(|e| format!("failed to parse {}: {e}", path.display()))?;
        // Reject insecure supply-chain declarations (non-https URLs or missing SHA-256 digests)
        // before any artifact is fetched or cached.
        crate::supply_chain::validate_plugin_security(&parsed)
            .map_err(|e| format!("insecure {}: {e}", path.display()))?;
        manifests.push(parsed);
    }
    Ok(manifests)
}

/// Merges plugin `Info.plist` declarations into `base_plist` in pure Rust without duplicating keys.
pub fn merge_ios_plist(base_plist: &str, plugins: &[PluginManifest]) -> String {
    let mut additions = String::new();
    for plugin in plugins {
        for (key, value) in &plugin.ios.info_plist {
            let key_tag = format!("<key>{}</key>", xml_escape(key));
            if base_plist.contains(&key_tag) || additions.contains(&key_tag) {
                continue;
            }
            let val_xml = match value.as_str() {
                "true" => "<true/>".to_string(),
                "false" => "<false/>".to_string(),
                other => format!("<string>{}</string>", xml_escape(other)),
            };
            additions.push_str(&format!("    {key_tag}\n    {val_xml}\n"));
        }
    }

    if additions.is_empty() {
        return base_plist.to_string();
    }

    if let Some(pos) = base_plist.rfind("</dict>") {
        let mut out = String::with_capacity(base_plist.len() + additions.len());
        out.push_str(&base_plist[..pos]);
        out.push_str(&additions);
        out.push_str(&base_plist[pos..]);
        out
    } else {
        format!("{base_plist}\n{additions}")
    }
}

/// Generates an iOS `.entitlements` XML plist if any discovered plugin declares entitlements.
pub fn merge_ios_entitlements(plugins: &[PluginManifest]) -> Option<String> {
    let mut merged = BTreeMap::new();
    for plugin in plugins {
        for (k, v) in &plugin.ios.entitlements {
            merged.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    if merged.is_empty() {
        return None;
    }

    let mut body = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n",
    );
    for (k, v) in merged {
        body.push_str(&format!("    <key>{}</key>\n", xml_escape(&k)));
        match v.as_str() {
            "true" => body.push_str("    <true/>\n"),
            "false" => body.push_str("    <false/>\n"),
            other => body.push_str(&format!("    <string>{}</string>\n", xml_escape(other))),
        }
    }
    body.push_str("</dict>\n</plist>\n");
    Some(body)
}

/// Merges plugin Android `<uses-permission>` entries and `<activity>` / component XML fragments
/// into `base_manifest` in pure Rust without duplicating existing declarations.
pub fn merge_android_manifest(base_manifest: &str, plugins: &[PluginManifest]) -> String {
    let mut perm_block = String::new();
    let mut activity_block = String::new();

    for plugin in plugins {
        for perm in &plugin.android.permissions {
            let escaped = xml_escape(perm);
            let needle = format!("android:name=\"{escaped}\"");
            if base_manifest.contains(&needle) || perm_block.contains(&needle) {
                continue;
            }
            perm_block.push_str(&format!("    <uses-permission {needle} />\n"));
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
    }

    let mut out = base_manifest.to_string();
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

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
