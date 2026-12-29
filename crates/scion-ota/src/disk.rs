//! The only code that changes the OTA directory, so that tests can replay what a power cut leaves.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

use crate::OtaError;

/// Creates `dir` and the directories above it.
pub(crate) fn create_dir(dir: &Path) -> Result<(), OtaError> {
    if dir.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dir)
        .map_err(|e| OtaError::Io(format!("failed creating {}: {e}", dir.display())))?;
    note(|| Op::CreateDir(dir.into()));
    Ok(())
}

/// Replaces `dest` with `data`, or leaves it as it was.
pub(crate) fn write_atomic(dest: &Path, data: &[u8]) -> Result<(), OtaError> {
    let tmp = dest.with_extension("tmp");
    // Synced before the rename, which could otherwise reach the disk ahead of the contents.
    write_synced(&tmp, data)?;
    rename(&tmp, dest)?;
    dest.parent().map_or(Ok(()), sync_dir)
}

/// Writes `data` to `path` and waits until it is on the disk.
pub(crate) fn write_synced(path: &Path, data: &[u8]) -> Result<(), OtaError> {
    fs::File::create(path)
        .and_then(|mut file| {
            file.write_all(data)?;
            note(|| Op::Write(path.into(), data.into()));
            file.sync_all()
        })
        .map_err(|e| OtaError::Io(format!("failed writing {}: {e}", path.display())))?;
    note(|| Op::SyncFile(path.into()));
    Ok(())
}

pub(crate) fn rename(from: &Path, to: &Path) -> Result<(), OtaError> {
    fs::rename(from, to)
        .map_err(|e| OtaError::Io(format!("failed replacing {}: {e}", to.display())))?;
    note(|| Op::Rename(from.into(), to.into()));
    Ok(())
}

/// Removes the file at `path`, if there is one, for good: without the sync, a power cut could bring
/// it back.
pub(crate) fn remove_file(path: &Path) -> Result<(), OtaError> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        result => result
            .map_err(|e| OtaError::Io(format!("failed removing {}: {e}", path.display())))?,
    }
    note(|| Op::Remove(path.into()));
    path.parent().map_or(Ok(()), sync_dir)
}

/// Removes `dir` and all it holds. A failure or a power cut only costs space.
pub(crate) fn discard_dir(dir: &Path) {
    if fs::remove_dir_all(dir).is_ok() {
        note(|| Op::Remove(dir.into()));
    }
}

/// Waits until the names in `dir` are on the disk, so that a rename survives a power cut.
pub(crate) fn sync_dir(dir: &Path) -> Result<(), OtaError> {
    // Windows cannot open a directory as a file.
    if cfg!(unix) {
        fs::File::open(dir)
            .and_then(|dir| dir.sync_all())
            .map_err(|e| OtaError::Io(format!("failed syncing {}: {e}", dir.display())))?;
    }
    note(|| Op::SyncDir(dir.into()));
    Ok(())
}

/// What was just done to the disk.
#[derive(Clone, Debug)]
#[cfg_attr(not(test), expect(dead_code, reason = "only tests read what was done"))]
pub(crate) enum Op {
    CreateDir(std::path::PathBuf),
    Write(std::path::PathBuf, Vec<u8>),
    SyncFile(std::path::PathBuf),
    Rename(std::path::PathBuf, std::path::PathBuf),
    Remove(std::path::PathBuf),
    SyncDir(std::path::PathBuf),
}

#[cfg(not(test))]
fn note(_: impl FnOnce() -> Op) {}

#[cfg(test)]
fn note(op: impl FnOnce() -> Op) {
    crate::power_cut_tests::note(op());
}
