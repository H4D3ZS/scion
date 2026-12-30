//! The folder of the App Group that `scion.toml` names for the app's extensions.

use std::path::PathBuf;

use objc2_foundation::{NSBundle, NSFileManager, NSString};
use scion_core::Failure;

/// Finds it each time: it takes no time, and the answer is the signature's.
pub(crate) fn folder() -> Result<PathBuf, Failure> {
    let group = NSBundle::mainBundle()
        .objectForInfoDictionaryKey(&NSString::from_str("ScionAppGroup"))
        .and_then(|group| group.downcast::<NSString>().ok())
        .ok_or_else(|| {
            Failure::Blocked(
                "no extension of the app names an App Group: `scion open ios --new-extension <name> --kind widget`, in a \
                 build with Xcode"
                    .to_owned(),
            )
        })?;
    // Nil for a group that the app was not signed for.
    let folder = NSFileManager::defaultManager()
        .containerURLForSecurityApplicationGroupIdentifier(&group)
        .and_then(|url| url.path())
        .ok_or_else(|| Failure::Blocked(format!("the app is not signed for the App Group {group}")))?;
    let folder = PathBuf::from(folder.to_string()).join("scion");
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}
