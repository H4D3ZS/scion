//! iOS filesystem directory provider via `NSSearchPathForDirectoriesInDomains` and
//! `NSTemporaryDirectory`, resolving the app sandbox container paths.

use std::path::PathBuf;

use objc2_foundation::{
    NSSearchPathDirectory, NSSearchPathDomainMask, NSSearchPathForDirectoriesInDomains,
    NSTemporaryDirectory,
};
use scion_platform::sdk::filesystem::{DirProvider, unusable};

/// The iOS directory provider.
pub struct IosDirs;

fn first_path(directory: NSSearchPathDirectory) -> PathBuf {
    let paths = NSSearchPathForDirectoriesInDomains(directory, NSSearchPathDomainMask::UserDomainMask, true);
    paths
        .firstObject()
        .map(|s| PathBuf::from(s.to_string()))
        .unwrap_or_else(|| unusable("iOS names no such directory"))
}

impl DirProvider for IosDirs {
    fn documents(&self) -> PathBuf {
        first_path(NSSearchPathDirectory::DocumentDirectory)
    }

    fn cache(&self) -> PathBuf {
        first_path(NSSearchPathDirectory::CachesDirectory)
    }

    fn temp(&self) -> PathBuf {
        PathBuf::from(NSTemporaryDirectory().to_string())
    }

    fn app_support(&self) -> PathBuf {
        first_path(NSSearchPathDirectory::ApplicationSupportDirectory)
    }
}
