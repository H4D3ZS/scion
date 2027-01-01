//! A plugin is no part of this framework, and what it makes for the app belongs to the person who was signed in all the same. The rule is
//! there in every app, also in one that has no camera and no picker.

use scion_platform::sdk::taken;

#[test]
fn a_sign_out_deletes_what_a_plugin_put_into_the_folder_and_nothing_beside_it() {
    let cache = std::env::temp_dir().join(format!("scion-plugin-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    let folder = cache.join(taken::FOLDER);
    std::fs::create_dir_all(&folder).unwrap();
    taken::install(cache.clone());
    // As the adapter of `image-editor` does, and as one that did not read the guide.
    let (told, elsewhere) = (folder.join("3f2c.jpg"), cache.join("3f2c.jpg"));
    for picture in [&told, &elsewhere] {
        std::fs::write(picture, b"passport").unwrap();
    }
    let left = scion_core::signed_out().left;
    assert!(left.iter().all(|part| part.what != taken::PART), "{left:?}");
    assert!(!told.exists());
    assert!(elsewhere.exists(), "nobody can tell it from a file of the app");
    std::fs::remove_dir_all(&cache).unwrap();
}
