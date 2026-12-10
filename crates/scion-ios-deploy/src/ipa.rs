//! Minimal uncompressed `.ipa` packaging (`Payload/<App>.app/...`).
//!
//! Kept in a synchronous module (no `async fn`) so it stays fast and respects `SCION020`.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::DeployError;

/// Summary of a packaged `.ipa` archive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IpaPackageReport {
    /// Path to the written `.ipa` file.
    pub ipa_path: PathBuf,
    /// Number of entries written under `Payload/<App>.app/...`.
    pub entry_count: usize,
    /// Total size of the written `.ipa` archive in bytes.
    pub archive_bytes: u64,
}

/// Packages a signed `.app` bundle directory into a minimal uncompressed `.ipa` with the standard
/// `Payload/<AppName>.app/...` layout.
pub fn package_app_to_ipa(
    app_dir: &Path,
    ipa_out: &Path,
) -> Result<IpaPackageReport, DeployError> {
    if !app_dir.is_dir() {
        return Err(DeployError::Packaging(format!(
            "cannot package .ipa: {} is not a directory",
            app_dir.display()
        )));
    }
    let app_name = app_dir
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| n.ends_with(".app"))
        .ok_or_else(|| {
            DeployError::Packaging(format!(
                "expected an .app bundle directory, got {}",
                app_dir.display()
            ))
        })?;

    if let Some(parent) = ipa_out.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| {
            DeployError::Io(format!(
                "failed to create parent directory {}: {e}",
                parent.display()
            ))
        })?;
    }

    let file = File::create(ipa_out).map_err(|e| {
        DeployError::Io(format!("failed to create {}: {e}", ipa_out.display()))
    })?;
    let mut writer = ZipWriter::new(file);
    let mut entry_count = 0usize;

    let payload_root = format!("Payload/{app_name}");
    writer
        .add_directory(
            "Payload/",
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .map_err(|e| DeployError::Packaging(format!("zip error adding Payload/: {e}")))?;
    entry_count += 1;

    add_dir_recursive(&mut writer, app_dir, &payload_root, &mut entry_count)?;

    writer
        .finish()
        .map_err(|e| DeployError::Packaging(format!("failed to finalize .ipa zip: {e}")))?;

    let archive_bytes = fs::metadata(ipa_out)
        .map_err(|e| DeployError::Io(format!("failed to stat {}: {e}", ipa_out.display())))?
        .len();

    Ok(IpaPackageReport {
        ipa_path: ipa_out.to_path_buf(),
        entry_count,
        archive_bytes,
    })
}

fn add_dir_recursive(
    writer: &mut ZipWriter<File>,
    dir: &Path,
    zip_prefix: &str,
    entry_count: &mut usize,
) -> Result<(), DeployError> {
    let dir_entry = format!("{zip_prefix}/");
    writer
        .add_directory(
            &dir_entry,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .map_err(|e| DeployError::Packaging(format!("zip error adding {dir_entry}: {e}")))?;
    *entry_count += 1;

    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| DeployError::Io(format!("failed to read {}: {e}", dir.display())))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| DeployError::Io(format!("directory entry error: {e}")))?
        .into_iter()
        .map(|e| e.path())
        .collect();
    entries.sort();

    for path in entries {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let meta = fs::symlink_metadata(&path).map_err(|e| {
            DeployError::Io(format!("failed to stat {}: {e}", path.display()))
        })?;
        let zip_path = format!("{zip_prefix}/{name}");
        if meta.file_type().is_symlink() {
            let target = fs::read_link(&path).map_err(|e| {
                DeployError::Io(format!("failed to read symlink {}: {e}", path.display()))
            })?;
            let target_str = target.to_string_lossy();
            writer
                .add_symlink(&zip_path, target_str.as_ref(), SimpleFileOptions::default())
                .map_err(|e| {
                    DeployError::Packaging(format!("zip error adding symlink {zip_path}: {e}"))
                })?;
            *entry_count += 1;
        } else if meta.is_dir() {
            add_dir_recursive(writer, &path, &zip_path, entry_count)?;
        } else if meta.is_file() {
            let mode = unix_mode(&meta);
            let opts = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Stored)
                .unix_permissions(mode);
            writer
                .start_file(&zip_path, opts)
                .map_err(|e| DeployError::Packaging(format!("zip error adding {zip_path}: {e}")))?;
            let mut src = File::open(&path).map_err(|e| {
                DeployError::Io(format!("failed to open {}: {e}", path.display()))
            })?;
            io::copy(&mut src, writer).map_err(|e| {
                DeployError::Io(format!("failed to copy {} into .ipa: {e}", path.display()))
            })?;
            *entry_count += 1;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn unix_mode(meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o777
}

#[cfg(not(unix))]
fn unix_mode(_meta: &fs::Metadata) -> u32 {
    0o755
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::ZipArchive;

    #[test]
    fn packages_app_bundle_into_payload_ipa_layout() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "scion_ipa_test_{}_{nanos}",
            std::process::id()
        ));
        let app = dir.join("Demo.app");
        fs::create_dir_all(app.join("_CodeSignature")).unwrap();
        fs::write(app.join("Info.plist"), b"<plist/>").unwrap();
        fs::write(app.join("Demo"), b"binary").unwrap();
        fs::write(app.join("_CodeSignature/CodeResources"), b"<plist/>").unwrap();

        let ipa = dir.join("Demo.ipa");
        let report = package_app_to_ipa(&app, &ipa).expect("package ipa");
        assert!(report.archive_bytes > 0);
        assert!(report.entry_count >= 5);

        let file = File::open(&ipa).unwrap();
        let mut archive = ZipArchive::new(file).unwrap();
        let mut names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().to_string())
            .collect();
        names.sort();
        assert!(names.contains(&"Payload/".to_string()));
        assert!(names.contains(&"Payload/Demo.app/".to_string()));
        assert!(names.contains(&"Payload/Demo.app/Info.plist".to_string()));
        assert!(names.contains(&"Payload/Demo.app/Demo".to_string()));
        assert!(names.contains(&"Payload/Demo.app/_CodeSignature/CodeResources".to_string()));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_non_app_directory() {
        let dir = std::env::temp_dir().join(format!("scion_ipa_bad_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let err = package_app_to_ipa(&dir, &dir.join("out.ipa"))
            .expect_err("must reject non-.app dir");
        assert!(matches!(err, DeployError::Packaging(_)));
        let _ = fs::remove_dir_all(&dir);
    }
}
