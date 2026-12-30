//! Supply-chain integrity hardening for downloaded runner SDKs (`ios-shell.app`,
//! `ScionActivity.aar`), `.scion-pkg` plugin archives, and `scion-plugin.toml` / `scion.lock`
//! declarations.
//!
//! Enforced before anything is cached under `~/.scion/cache/`:
//! - **Transport:** only `https://` URLs are accepted (plus `file://` under `#[cfg(test)]`).
//! - **Integrity:** a lowercase 64-char SHA-256 digest is mandatory and verified.
//! - **Authenticity:** an optional detached Ed25519 `.sig` (via [`scion_ota::verify_detached`]).
//! - **Extraction:** archive entry names are rejected if they escape the target directory
//!   (Zip-Slip: `..`, absolute/rooted paths, Windows drive prefixes, or symlink escapes).

use std::path::{Component, Path, PathBuf};

use scion_ota::{decode_hex_32, decode_hex_64_sig, verify_detached};

use crate::plugin::{PluginManifest, sha256_file};

/// Validates that `url` uses an allowed, authenticated transport.
///
/// Only `https://` is permitted for production fetches. `file://` is accepted **only** in test
/// builds (`#[cfg(test)]`) so fixtures can exercise the pipeline without a network.
pub fn validate_fetch_url(url: &str) -> Result<(), String> {
    let u = url.trim();
    if u.starts_with("https://") {
        return Ok(());
    }
    #[cfg(test)]
    if u.starts_with("file://") {
        return Ok(());
    }
    Err(format!(
        "insecure artifact URL '{u}': only https:// is allowed (plaintext http://, ftp://, and \
         file:// transports are rejected)"
    ))
}

/// Validates that `digest` is a present, well-formed lowercase 64-character SHA-256 hex string.
pub fn require_sha256(digest: Option<&str>) -> Result<String, String> {
    let raw = digest
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .ok_or("missing mandatory SHA-256 digest for pinned artifact")?;
    let normalized = raw.to_ascii_lowercase();
    if normalized.len() != 64 || !normalized.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "invalid SHA-256 digest '{raw}': expected 64 lowercase hex characters"
        ));
    }
    Ok(normalized)
}

/// Verifies a detached Ed25519 signature (hex-encoded) over `message` against a hex public key.
pub fn verify_detached_hex(
    public_key_hex: &str,
    message: &[u8],
    signature_hex: &str,
) -> Result<(), String> {
    let public_key =
        decode_hex_32(public_key_hex).map_err(|e| format!("invalid Ed25519 public key: {e}"))?;
    let signature =
        decode_hex_64_sig(signature_hex).map_err(|e| format!("invalid Ed25519 signature: {e}"))?;
    verify_detached(&public_key, message, &signature)
        .map_err(|e| format!("detached signature verification failed: {e}"))
}

/// One digest of every file in `dir` and of where it is, without `leave_out`, which are names directly in `dir`. A link
/// counts too, by what it points to: whoever starts something in `dir` follows it.
pub(crate) fn tree_sha256(dir: &Path, leave_out: &[&str]) -> Result<String, String> {
    let (mut rows, mut pending) = (Vec::new(), vec![dir.to_path_buf()]);
    while let Some(at) = pending.pop() {
        let fail = |e: std::io::Error| format!("cannot read {}: {e}", at.display());
        for entry in std::fs::read_dir(&at).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let (path, kind) = (entry.path(), entry.file_type().map_err(fail)?);
            let name = path.strip_prefix(dir).unwrap_or(&path).display().to_string().replace('\\', "/");
            if leave_out.contains(&name.as_str()) {
                continue;
            }
            let digest = if kind.is_dir() {
                pending.push(path);
                continue;
            } else if kind.is_file() {
                scion_ota::sha256_hex(&std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?)
            } else {
                format!("-> {}", std::fs::read_link(&path).map(|to| to.display().to_string()).unwrap_or_default())
            };
            rows.push(format!("{name} {digest}\n"));
        }
    }
    rows.sort();
    Ok(scion_ota::sha256_hex(rows.concat().as_bytes()))
}

/// Verifies a cached-on-disk artifact: mandatory SHA-256 digest, plus an optional detached Ed25519
/// signature (`signature_hex` + `public_key_hex`). Called **before** the artifact is trusted.
pub fn verify_artifact(
    path: &Path,
    expected_sha256: Option<&str>,
    signature_hex: Option<&str>,
    public_key_hex: Option<&str>,
) -> Result<(), String> {
    let expected = require_sha256(expected_sha256)?;
    let actual = sha256_file(path)?;
    if actual != expected {
        return Err(format!(
            "SHA-256 mismatch for {}: expected {expected}, got {actual}",
            path.display()
        ));
    }
    if let Some(sig) = signature_hex {
        let pubkey = public_key_hex
            .ok_or("detached .sig provided without an Ed25519 public key to verify against")?;
        let bytes = std::fs::read(path)
            .map_err(|e| format!("failed to read {} for signature check: {e}", path.display()))?;
        verify_detached_hex(pubkey, &bytes, sig)?;
    }
    Ok(())
}

/// Validates that every remote-fetched plugin artifact uses `https://` and carries a mandatory
/// SHA-256 digest. Rejects insecure `scion-plugin.toml` declarations before caching.
pub fn validate_plugin_security(manifest: &PluginManifest) -> Result<(), String> {
    if let Some(url) = &manifest.ios.xcframework_url {
        validate_fetch_url(url).map_err(|e| format!("plugin '{}' ios: {e}", manifest.name))?;
        require_sha256(manifest.ios.xcframework_sha256.as_deref()).map_err(|e| {
            format!(
                "plugin '{}' ios xcframework_sha256: {e}",
                manifest.name
            )
        })?;
    }
    if let Some(url) = &manifest.android.aar_url {
        validate_fetch_url(url).map_err(|e| format!("plugin '{}' android: {e}", manifest.name))?;
        require_sha256(manifest.android.aar_sha256.as_deref())
            .map_err(|e| format!("plugin '{}' android aar_sha256: {e}", manifest.name))?;
    }
    Ok(())
}

/// Rejects an archive entry name that would escape `target_dir` when extracted (Zip-Slip).
///
/// Rejected: empty names, absolute/rooted paths (`/foo`, `\foo`), Windows drive or UNC prefixes
/// (`C:\`, `\\host`), and any `..` parent-directory component. Returns the safe absolute
/// destination path (guaranteed to stay within `target_dir`) on success.
pub fn safe_extract_path(target_dir: &Path, entry_name: &str) -> Result<PathBuf, String> {
    let name = entry_name.trim();
    if name.is_empty() {
        return Err("archive entry has an empty name".to_string());
    }
    // Reject rooted paths and Windows drive prefixes early (before OS-specific Path parsing).
    if name.starts_with('/') || name.starts_with('\\') {
        return Err(format!("archive entry '{entry_name}' is an absolute path"));
    }
    if is_windows_drive_or_unc(name) {
        return Err(format!(
            "archive entry '{entry_name}' contains a Windows drive/UNC prefix"
        ));
    }

    // Walk components, normalizing `.` and rejecting anything that could escape.
    let mut out = target_dir.to_path_buf();
    let mut depth = 0usize;
    // Normalize both separators so a `..\` on a Unix host is still caught.
    for raw in name.split(['/', '\\']) {
        match raw {
            "" | "." => continue,
            ".." => {
                return Err(format!(
                    "archive entry '{entry_name}' escapes the target directory via '..'"
                ));
            }
            segment => {
                // Defense in depth: reject a segment the OS would parse as root/prefix/parent.
                let as_path = Path::new(segment);
                if as_path
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_)))
                {
                    return Err(format!(
                        "archive entry '{entry_name}' contains an unsafe path component"
                    ));
                }
                out.push(segment);
                depth += 1;
            }
        }
    }
    if depth == 0 {
        return Err(format!(
            "archive entry '{entry_name}' resolves to the target directory itself"
        ));
    }
    Ok(out)
}

/// Returns `true` if a symlink whose stored `link_target` is extracted at `link_path` (inside
/// `target_dir`) could point outside `target_dir`. Such entries must be rejected.
///
/// Links already extracted are followed on the way to `link_path`. One extracted later could change
/// where a `..` after a named component leads, so that is rejected too.
pub fn symlink_escapes_target(target_dir: &Path, link_path: &Path, link_target: &str) -> bool {
    // Absolute symlink target always escapes a sandboxed extraction root.
    if link_target.starts_with('/') || link_target.starts_with('\\') {
        return true;
    }
    let root = resolve_existing(target_dir);
    let mut resolved = resolve_existing(link_path.parent().unwrap_or(target_dir));
    let mut descended = false;
    for raw in link_target.split(['/', '\\']) {
        match raw {
            "" | "." => continue,
            ".." => {
                if descended || !resolved.pop() || !resolved.starts_with(&root) {
                    return true;
                }
            }
            segment => {
                resolved.push(segment);
                descended = true;
            }
        }
    }
    !resolved.starts_with(&root)
}

/// Follows the symlinks in as much of `path` as exists.
fn resolve_existing(path: &Path) -> PathBuf {
    path.ancestors()
        .find_map(|existing| {
            let rest = path.strip_prefix(existing).ok()?;
            Some(existing.canonicalize().ok()?.join(rest))
        })
        .unwrap_or_else(|| path.to_path_buf())
}

fn is_windows_drive_or_unc(name: &str) -> bool {
    if name.starts_with("\\\\") {
        return true; // UNC path
    }
    let bytes = name.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_ota::{encode_hex, generate_keypair, sign_detached};

    #[test]
    fn https_urls_pass_and_insecure_urls_fail() {
        assert!(validate_fetch_url("https://cdn.example.com/x.aar").is_ok());
        assert!(validate_fetch_url("http://cdn.example.com/x.aar").is_err());
        assert!(validate_fetch_url("ftp://cdn.example.com/x.aar").is_err());
        // file:// is only allowed under cfg(test).
        assert!(validate_fetch_url("file:///tmp/x.aar").is_ok());
    }

    #[test]
    fn sha256_digest_is_mandatory_and_validated() {
        assert!(require_sha256(None).is_err());
        assert!(require_sha256(Some("")).is_err());
        assert!(require_sha256(Some("deadbeef")).is_err()); // too short
        assert!(require_sha256(Some("g".repeat(64).as_str())).is_err()); // non-hex
        let good = "a".repeat(64);
        assert_eq!(require_sha256(Some(&good)).unwrap(), good);
        // Mixed-case is normalized to lowercase.
        assert_eq!(require_sha256(Some(&"A".repeat(64))).unwrap(), "a".repeat(64));
    }

    #[test]
    fn detached_ed25519_signature_verifies_and_rejects_tampering() {
        let (secret, public) = generate_keypair().unwrap();
        let artifact = b"ScionActivity.aar bytes";
        // Produce a real detached signature over the raw artifact bytes.
        let sig_over_message = sign_detached(&secret, artifact);

        let pub_hex = encode_hex(&public);
        assert!(verify_detached_hex(&pub_hex, artifact, &sig_over_message).is_ok());
        // Tampered artifact fails.
        assert!(verify_detached_hex(&pub_hex, b"tampered", &sig_over_message).is_err());
        // Wrong key fails.
        let (_s2, p2) = generate_keypair().unwrap();
        assert!(verify_detached_hex(&encode_hex(&p2), artifact, &sig_over_message).is_err());
    }

    #[test]
    fn zip_slip_entries_are_rejected() {
        let target = Path::new("/tmp/scion-extract");
        // Legitimate entries resolve inside the target.
        assert!(safe_extract_path(target, "lib/arm64/libscion.so").is_ok());
        assert!(
            safe_extract_path(target, "lib/arm64/libscion.so")
                .unwrap()
                .starts_with(target)
        );
        // Zip-Slip variants are all rejected.
        assert!(safe_extract_path(target, "../evil").is_err());
        assert!(safe_extract_path(target, "lib/../../etc/passwd").is_err());
        assert!(safe_extract_path(target, "/etc/passwd").is_err());
        assert!(safe_extract_path(target, "\\windows\\system32").is_err());
        assert!(safe_extract_path(target, "C:\\windows").is_err());
        assert!(safe_extract_path(target, "..\\..\\evil").is_err());
        assert!(safe_extract_path(target, "").is_err());
    }

    #[test]
    fn symlink_escape_detection() {
        let target = Path::new("/tmp/scion-extract");
        let link = Path::new("/tmp/scion-extract/sub/link");
        assert!(!symlink_escapes_target(target, link, "sibling"));
        assert!(!symlink_escapes_target(target, link, "../other")); // stays under target
        assert!(symlink_escapes_target(target, link, "../../etc/passwd"));
        assert!(symlink_escapes_target(target, link, "/etc/passwd"));
    }

    #[test]
    fn plugin_security_requires_https_and_digest() {
        use crate::plugin::{AndroidPluginConfig, IosPluginConfig};
        let mut m = PluginManifest {
            name: "scion-camera".to_string(),
            version: "0.1.0".to_string(),
            native: Vec::new(),
            ios: IosPluginConfig::default(),
            android: AndroidPluginConfig {
                aar_url: Some("http://evil.example/x.aar".to_string()),
                aar_sha256: Some("a".repeat(64)),
                ..Default::default()
            },
        };
        assert!(validate_plugin_security(&m).is_err()); // http rejected
        m.android.aar_url = Some("https://cdn.example/x.aar".to_string());
        assert!(validate_plugin_security(&m).is_ok());
        m.android.aar_sha256 = None;
        assert!(validate_plugin_security(&m).is_err()); // missing digest
    }
}
