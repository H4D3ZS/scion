//! Installs a downloaded patch so that an interruption leaves either the old one or the new one.
//!
//! In the state directory, `patches/<id>/` holds a patch, where the id is the SHA-256 of its
//! manifest, and `current` names the installed one. A new patch is written to `staging/`, renamed
//! into `patches/`, and becomes the installed one when `current` is replaced. Whatever an
//! interruption leaves behind is deleted by the next installation.

use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

use crate::OtaError;
use crate::crypto::{MAX_PATCH_BYTES, PatchManifest, sha256_hex};
use crate::disk::{
    create_dir, discard_dir, remove_file, rename, sync_dir, write_atomic, write_synced,
};
use crate::manager::OtaManager;

const MANIFEST_FILE: &str = "patch-manifest.json";
const WASM_FILE: &str = "app.wasm";
const MAX_MANIFEST_BYTES: u64 = 16 * 1024;

/// A patch read from a directory, not yet checked.
pub(crate) struct Patch {
    pub manifest: PatchManifest,
    pub wasm: Vec<u8>,
    raw_manifest: Vec<u8>,
}

impl OtaManager {
    /// Checks the patch in `bundle`, the directory it was downloaded to, and installs it for the
    /// next start. Returns its version, or why it was refused.
    ///
    /// If this fails or is interrupted, the patch installed before stays.
    pub fn install(&self, bundle: &Path) -> Result<String, OtaError> {
        let _lock = self.lock()?;
        self.install_locked(bundle)
    }

    /// Removes the installed patch, so that the next start shows the built-in UI. Older patches
    /// stay refused.
    pub fn uninstall(&self) -> Result<(), OtaError> {
        let _lock = self.lock()?;
        self.record_current()?;
        remove_file(&self.current_path())
    }

    pub(crate) fn install_locked(&self, bundle: &Path) -> Result<String, OtaError> {
        self.delete_leftovers();
        let new = read_patch(bundle)?;
        if self.record_current()?.is_some_and(|current| current.raw_manifest == new.raw_manifest) {
            return Ok(new.manifest.version);
        }
        let state = self.check(&new.manifest, &new.wasm)?;

        let staging = self.staging_path();
        create_dir(&staging)?;
        write_synced(&staging.join(WASM_FILE), &new.wasm)?;
        write_synced(&staging.join(MANIFEST_FILE), &new.raw_manifest)?;
        sync_dir(&staging)?;

        let id = sha256_hex(&new.raw_manifest);
        let dest = self.patches_path().join(&id);
        create_dir(&self.patches_path())?;
        // Only a damaged copy can be there: an intact one is `current` or was deleted above.
        discard_dir(&dest);
        rename(&staging, &dest)?;
        sync_dir(&self.patches_path())?;
        // `patches/` itself may be new.
        sync_dir(&self.cache_dir)?;

        write_atomic(&self.current_path(), format!("{id}\n").as_bytes())?;
        state.record(&self.cache_dir, &new.manifest)?;
        self.delete_leftovers();
        Ok(new.manifest.version)
    }

    /// Records the version of the installed patch, which an interruption may have prevented, and
    /// returns the patch if it is still acceptable.
    fn record_current(&self) -> Result<Option<Patch>, OtaError> {
        if let Ok(Some(current)) = self.load_current()
            && let Ok(state) = self.check(&current.manifest, &current.wasm)
        {
            state.record(&self.cache_dir, &current.manifest)?;
            return Ok(Some(current));
        }
        Ok(None)
    }

    /// Reads the installed patch, if there is one.
    pub(crate) fn load_current(&self) -> Result<Option<Patch>, OtaError> {
        self.current_id()?
            .map(|id| read_patch(&self.patches_path().join(id)))
            .transpose()
    }

    fn current_id(&self) -> Result<Option<String>, OtaError> {
        let path = self.current_path();
        let raw = match fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(OtaError::Io(format!("failed reading {}: {e}", path.display()))),
        };
        raw.strip_suffix('\n')
            .filter(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(|id| Some(id.to_string()))
            .ok_or_else(|| OtaError::Io(format!("{} is damaged", path.display())))
    }

    /// Deletes everything but the installed patch. A failure only costs space.
    fn delete_leftovers(&self) {
        discard_dir(&self.staging_path());
        let (Ok(current), Ok(patches)) = (self.current_id(), fs::read_dir(self.patches_path()))
        else {
            return;
        };
        let current = current.map(OsString::from);
        for patch in patches.flatten() {
            if Some(patch.file_name()) != current {
                discard_dir(&patch.path());
            }
        }
    }

    fn current_path(&self) -> PathBuf {
        self.cache_dir.join("current")
    }

    fn patches_path(&self) -> PathBuf {
        self.cache_dir.join("patches")
    }

    fn staging_path(&self) -> PathBuf {
        self.cache_dir.join("staging")
    }
}

fn read_patch(dir: &Path) -> Result<Patch, OtaError> {
    let raw_manifest = read_limited(&dir.join(MANIFEST_FILE), MAX_MANIFEST_BYTES)?;
    Ok(Patch {
        manifest: PatchManifest::parse(&raw_manifest)?,
        wasm: read_limited(&dir.join(WASM_FILE), MAX_PATCH_BYTES)?,
        raw_manifest,
    })
}

/// Reads a file of at most `limit` bytes, holding no more than that of a larger one.
fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>, OtaError> {
    fs::File::open(path)
        .and_then(|file| read_up_to(file, limit))
        .map_err(|e| OtaError::Io(format!("failed reading {}: {e}", path.display())))?
        .ok_or(OtaError::TooLarge { limit })
}

/// Everything in `reader`, or `None` after `limit` bytes if there is more.
fn read_up_to(reader: impl Read, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= limit).then_some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gives `left` bytes and fails the test if it is asked for another.
    struct Guarded {
        left: usize,
    }

    impl Read for Guarded {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            assert!(self.left > 0, "read past the limit");
            let n = buf.len().min(self.left);
            self.left -= n;
            Ok(n)
        }
    }

    #[test]
    fn a_large_file_is_not_read_past_the_limit() {
        // One byte more than allowed is how a larger file is told from one of the exact size.
        assert_eq!(read_up_to(Guarded { left: 1001 }, 1000).unwrap(), None);
        assert_eq!(read_up_to(&[7; 1000][..], 1000).unwrap(), Some(vec![7; 1000]));
    }
}
