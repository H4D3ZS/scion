//! A directory that the platform cannot tell. A process has one provider, so this runs apart from the
//! module's own tests, and in one test.
#![cfg(all(feature = "sdk-filesystem", feature = "sdk-sqlite"))]

use std::path::PathBuf;

use scion_platform::sdk::filesystem::{self, DirProvider};
use scion_platform::sdk::sqlite::Database;

const WHY: &str = "the app has not started yet (java/lang/IllegalStateException)";

/// A host that has nobody to ask.
struct Lost;

impl DirProvider for Lost {
    fn documents(&self) -> PathBuf {
        filesystem::unusable(WHY)
    }
    fn cache(&self) -> PathBuf {
        filesystem::unusable(WHY)
    }
    fn temp(&self) -> PathBuf {
        filesystem::unusable(WHY)
    }
    fn app_support(&self) -> PathBuf {
        filesystem::unusable(WHY)
    }
}

#[test]
fn a_directory_that_cannot_be_told_fails_with_a_reason_and_is_not_replaced() {
    filesystem::install(Lost);
    let name = format!("scion-lost-{}", std::process::id());
    let said = |why: String| assert!(why.contains("the app has not started yet"), "{why}");

    said(Database::open(&name).err().expect("no database without a directory").to_string());

    let dirs = [filesystem::documents_dir(), filesystem::cache_dir(), filesystem::temp_dir(), filesystem::app_support_dir()];
    for dir in dirs {
        let file = dir.join(&name).join("note.txt");
        said(filesystem::write_string(&file, "x").expect_err("nowhere to write").to_string());
        said(filesystem::read_bytes(&file).expect_err("nothing to read").to_string());
        said(filesystem::read_string(&file).expect_err("nothing to read").to_string());
        said(filesystem::metadata(&dir).expect_err("no such directory").to_string());
        said(filesystem::list_dir(&dir).expect_err("no such directory").to_string());
        said(filesystem::remove(&dir).expect_err("nothing to remove").to_string());
        assert!(!filesystem::exists(&dir));
        // Code that goes past this module gets no other place either.
        assert!(std::fs::create_dir_all(dir.join("made")).is_err(), "{}", dir.display());
        assert!(std::fs::write(dir.join(&name), "x").is_err(), "{}", dir.display());
    }
}
