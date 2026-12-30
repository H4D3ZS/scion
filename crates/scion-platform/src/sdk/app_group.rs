//! `scion::sdk::app_group` — the folder that an app shares with its own extensions on iOS: what a widget shows, and what
//! a share extension was given.
//!
//! An extension is another process and none of the app's code, so the two leave each other files. The group is the
//! `app_groups` of the extension in `scion.toml` (`scion open ios --new-extension glance --kind widget` writes it).
//!
//! ```
//! use scion_core::Failure;
//! use scion_platform::sdk::app_group;
//! use serde::Serialize;
//!
//! /// `state = "src/glance.rs::Glance"`: Scion makes the Swift type of the widget from this one.
//! #[derive(Serialize)]
//! struct Glance {
//!     title: String,
//!     stops_left: u32,
//! }
//!
//! fn order_moved(stops_left: u32) -> Result<(), Failure> {
//!     app_group::show("glance", &Glance { title: "On its way".into(), stops_left })?;
//!     // Then `HomeWidgetsPlugin::reload(Some("glance"))`, which asks iOS to draw it again.
//!     Ok(())
//! }
//! # // No desktop has one, and it says so.
//! # assert!(matches!(order_moved(3), Err(Failure::Unsupported(_))));
//! ```

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use scion_core::Failure;
use serde::{Deserialize, Serialize};
use serde_json::json;

type Find = Arc<dyn Fn() -> Result<PathBuf, Failure> + Send + Sync>;

static FOLDER: Mutex<Option<Find>> = Mutex::new(None);

/// Host only: how the folder is found.
pub fn install(find: impl Fn() -> Result<PathBuf, Failure> + Send + Sync + 'static) {
    *FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(find));
}

/// The folder. Files of the app's own may be in it, beside `shown/` and `received/`, which are this module's.
///
/// # Errors
/// [`Failure::Blocked`] when the app was not signed for the group, [`Failure::Unsupported`] where there is none.
pub fn dir() -> Result<PathBuf, Failure> {
    let find = FOLDER.lock().unwrap_or_else(PoisonError::into_inner).clone();
    find.ok_or_else(|| Failure::Unsupported("only iOS has a folder that an app shares with its extensions".to_owned()))?()
}

/// Gives the widget `name` what it shows from now on.
///
/// # Errors
/// As [`dir`], and [`Failure::Failed`] when it could not be written.
pub fn show<S: Serialize>(name: &str, state: &S) -> Result<(), Failure> {
    show_in(&dir()?, name, &[(0, state)])
}

/// Gives the widget `name` what it shows from each moment on, in milliseconds since 1970, the earliest first. iOS
/// draws it at each of them with the app closed, and wants five minutes between two.
///
/// # Errors
/// As [`show`], and when the moments are out of order.
pub fn show_timeline<S: Serialize>(name: &str, moments: &[(i64, S)]) -> Result<(), Failure> {
    let moments: Vec<(i64, &S)> = moments.iter().map(|(at, state)| (*at, state)).collect();
    show_in(&dir()?, name, &moments)
}

fn show_in<S: Serialize>(dir: &Path, name: &str, moments: &[(i64, &S)]) -> Result<(), Failure> {
    // It becomes a file.
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(Failure::Failed(format!("`{name}` is no name of a widget: letters, digits and '-'")));
    }
    if !moments.windows(2).all(|two| two[0].0 < two[1].0) {
        return Err(Failure::Failed(format!("widget `{name}`: its moments have to come one after the other")));
    }
    let moments = moments
        .iter()
        .map(|(at, state)| Ok(json!({ "at": at, "state": serde_json::to_value(state)? })))
        .collect::<Result<Vec<_>, serde_json::Error>>()?;
    let shown = dir.join("shown");
    fs::create_dir_all(&shown)?;
    // The widget may read at any moment: it finds the old file or the new one.
    let fresh = shown.join(format!(".{name}.json"));
    fs::write(&fresh, serde_json::to_vec(&moments)?)?;
    Ok(fs::rename(&fresh, shown.join(format!("{name}.json")))?)
}

/// Something that another app gave to this one in the share sheet.
///
/// It is from outside: show it, and do not act on it. It stays until [`Self::remove`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Received {
    /// A text.
    pub text: Option<String>,
    /// An address on the web.
    pub url: Option<String>,
    /// Pictures and files, in the shared folder. Copy what is to stay.
    pub files: Vec<PathBuf>,
    folder: PathBuf,
}

impl Received {
    /// Forgets it, with its files.
    ///
    /// # Errors
    /// When they could not be deleted.
    pub fn remove(self) -> Result<(), Failure> {
        Ok(fs::remove_dir_all(self.folder)?)
    }
}

/// What was shared and not yet removed, the oldest first. Ask when the app comes to the front: Apple lets a share
/// extension open no app.
///
/// # Errors
/// As [`dir`].
pub fn received() -> Result<Vec<Received>, Failure> {
    received_in(&dir()?)
}

fn received_in(dir: &Path) -> Result<Vec<Received>, Failure> {
    #[derive(Deserialize)]
    struct Item {
        text: Option<String>,
        url: Option<String>,
        #[serde(default)]
        files: Vec<String>,
    }

    let inbox = match fs::read_dir(dir.join("received")) {
        Ok(inbox) => inbox,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut found = Vec::new();
    for folder in inbox.flatten().map(|entry| entry.path()) {
        // One that begins with a dot is still being written.
        let is_whole = folder.file_name().is_some_and(|name| !name.to_string_lossy().starts_with('.'));
        let Some(text) = is_whole.then(|| fs::read(folder.join("item.json")).ok()).flatten() else { continue };
        let Ok(item) = serde_json::from_slice::<Item>(&text) else { continue };
        let came = fs::metadata(folder.join("item.json")).and_then(|file| file.modified()).ok();
        // A name and no path: nothing outside its folder.
        let is_name = |name: &&String| Path::new(name).components().count() == 1 && !name.starts_with('.') && !name.contains('/');
        let files = item.files.iter().filter(is_name).map(|name| folder.join(name)).filter(|file| file.is_file()).collect();
        found.push((came, Received { text: item.text, url: item.url, files, folder }));
    }
    found.sort_by_key(|(came, _)| *came);
    Ok(found.into_iter().map(|(_, received)| received).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scion-app-group-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_widget_finds_what_it_shows_and_from_when() {
        let dir = folder("shown");
        show_in(&dir, "glance", &[(0, &json!({ "title": "Packed" })), (1_000, &json!({ "title": "On its way" }))]).unwrap();
        let text = fs::read_to_string(dir.join("shown/glance.json")).unwrap();
        assert_eq!(text, r#"[{"at":0,"state":{"title":"Packed"}},{"at":1000,"state":{"title":"On its way"}}]"#);
        assert!(show_in(&dir, "../glance", &[(0, &1)]).is_err());
        assert!(show_in(&dir, "glance", &[(5, &1), (5, &2)]).is_err());
        assert_eq!(fs::read_dir(dir.join("shown")).unwrap().count(), 1, "nothing half written stays");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_was_shared_is_found_whole_and_nothing_outside_its_folder() {
        let dir = folder("received");
        assert_eq!(received_in(&dir), Ok(Vec::new()));
        let put = |name: &str, item: &str| {
            let folder = dir.join("received").join(name);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("0-a.png"), "png").unwrap();
            fs::write(folder.join("item.json"), item).unwrap();
        };
        put("one", r#"{"text":"look","files":["0-a.png","../two/0-a.png","gone.png"]}"#);
        put(".two", r#"{"text":"half"}"#);
        put("three", "{");
        let found = received_in(&dir).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].text.as_deref(), found[0].files.as_slice()), (Some("look"), &[dir.join("received/one/0-a.png")][..]));
        found.into_iter().next().unwrap().remove().unwrap();
        assert_eq!(received_in(&dir), Ok(Vec::new()));
        fs::remove_dir_all(dir).unwrap();
    }
}
