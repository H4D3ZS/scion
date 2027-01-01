//! An answer of the camera or of a picker that comes after a sign-out.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use super::SdkError;
use super::taken::{FOLDER, SIGN_OUTS, cache, delete, is_named};

/// A question for a file, and under which sign-in it was asked.
#[derive(Clone, Copy, Debug)]
pub(super) struct Asked(u64);

impl Asked {
    pub(super) fn now() -> Self {
        Self(SIGN_OUTS.load(Ordering::SeqCst))
    }

    /// `answer`, unless who asked has signed out. Then its `files` are deleted, as far as they are ours.
    pub(super) fn answer<T>(
        self,
        answer: Result<T, SdkError>,
        files: impl FnOnce(&T) -> Vec<PathBuf>,
    ) -> Result<T, SdkError> {
        if self.0 == SIGN_OUTS.load(Ordering::SeqCst) {
            return answer;
        }
        let cache = cache();
        let ours = files(&answer?).into_iter().filter(|file| is_ours(&cache, file));
        let stays: Vec<_> = ours.filter_map(|file| delete(&file).err()).collect();
        Err(SdkError::Failed(match &stays[..] {
            [] => "who asked for it has signed out since, and the file is deleted".to_owned(),
            [why, ..] => format!("who asked for it has signed out since, and the file could not be deleted: {why}"),
        }))
    }
}

/// Whether `file` was made by a host of this framework, now or in an earlier version.
fn is_ours(cache: &Path, file: &Path) -> bool {
    let Ok(inside) = file.strip_prefix(cache) else { return false };
    inside.iter().next().and_then(|first| first.to_str()).is_some_and(|first| first == FOLDER || is_named(first))
}
