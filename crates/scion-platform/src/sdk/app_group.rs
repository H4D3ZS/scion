//! `scion::sdk::app_group` — what other apps have shared with this one, on both phones, and the folder that an iOS app
//! shares with its own extensions: what a widget shows.
//!
//! **Shared with this app**: [`on_received`] says when, and [`received`] what. On iOS a share extension takes it (`scion open
//! ios --new-extension share --kind share`), on Android the app itself: `[android] share = ["text/plain", "image/*"]`.
//!
//! iOS draws a widget again when it is asked to, which `scion plugin add home-widgets` can do. Say so once, in `on_launch`,
//! and [`show`] and [`clear`] ask by themselves:
//!
//! ```text
//! app_group::redraw_with(|widget| HomeWidgetsPlugin::linked()?.reload(widget).wait());
//! ```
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

/// What a sign-out calls it.
const PART: &str = "what was shared, and what the widgets show";

type Redraw = Arc<dyn Fn(Option<&str>) -> Result<(), Failure> + Send + Sync>;

static REDRAW: Mutex<Option<Redraw>> = Mutex::new(None);

/// Sets who asks iOS to draw a widget again, by its name, or all of them. It runs on a thread of its own.
pub fn redraw_with(ask: impl Fn(Option<&str>) -> Result<(), Failure> + Send + Sync + 'static) {
    *REDRAW.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(ask));
}

/// Asks for it. `false` when nobody can.
fn redraw(name: Option<&str>) -> bool {
    let Some(ask) = REDRAW.lock().unwrap_or_else(PoisonError::into_inner).clone() else { return false };
    let name = name.map(str::to_owned);
    let asked = std::thread::Builder::new().name("scion-widgets".to_owned()).spawn(move || {
        if let Err(why) = ask(name.as_deref()) {
            eprintln!("[scion] a widget is not drawn again: {}", why.message());
        }
    });
    asked.is_ok()
}

/// Deletes what the widgets show and what was shared, and asks for the widgets to be drawn empty.
/// [`scion_core::signed_out`] does this. **Files of the app's own in the folder stay.**
///
/// # Errors
/// As [`dir`], when something could not be deleted, and [`Failure::Inconclusive`] when a widget showed something: iOS
/// draws it again when it likes, asked by [`redraw_with`] or not, and until then it shows what it showed.
pub fn clear() -> Result<(), Failure> {
    match inbox() {
        // Nobody has ever left anything where there is no folder.
        Err(Failure::Unsupported(_) | Failure::Blocked(_)) => Ok(()),
        dir => clear_in(&dir?),
    }
}

fn clear_in(dir: &Path) -> Result<(), Failure> {
    let mut showed = false;
    for name in ["shown", "received"] {
        let folder = dir.join(name);
        match fs::remove_dir_all(&folder) {
            Ok(()) => showed |= name == "shown",
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    if !showed {
        return Ok(());
    }
    Err(Failure::Inconclusive(if redraw(None) {
        "iOS was asked to draw the widgets again, and does not say when it has: until then they show what they showed".to_owned()
    } else {
        "a widget shows what it showed until iOS draws it again: `app_group::redraw_with` says who asks for it".to_owned()
    }))
}

/// Host only: how the folder is found.
pub fn install(find: impl Fn() -> Result<PathBuf, Failure> + Send + Sync + 'static) {
    scion_core::forgets(PART, clear);
    *FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(find));
}

type Told = Arc<dyn Fn() + Send + Sync>;

static ON_RECEIVED: Mutex<Option<Told>> = Mutex::new(None);

/// Host only, on Android: where the runner leaves what other apps share.
#[doc(hidden)]
pub fn receive_in(folder: PathBuf) {
    scion_core::forgets(PART, clear);
    *RECEIVES.lock().unwrap_or_else(PoisonError::into_inner) = Some(folder);
    came();
}

static RECEIVES: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Registers who is told that something was shared: ask [`received`] then. It runs on a thread of its own, without
/// signals, also for what is still there from before. On iOS the app hears of it when it comes to the front, where Apple lets no extension open it.
pub fn on_received(callback: impl Fn() + Send + Sync + 'static) {
    *ON_RECEIVED.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(callback));
    came();
}

/// Host only: something may have been shared.
#[doc(hidden)]
pub fn came() {
    let callback = ON_RECEIVED.lock().unwrap_or_else(PoisonError::into_inner).clone();
    if let Some(callback) = callback
        && received().is_ok_and(|found| !found.is_empty())
    {
        // The caller may be the main thread.
        let _ = std::thread::Builder::new().name("scion-shared".to_owned()).spawn(move || {
            scion_core::crash::guard_mut("app_group::on_received", || (), || callback());
        });
    }
}

/// Where `received/` is: a folder of the app's own on Android, and the App Group on iOS.
fn inbox() -> Result<PathBuf, Failure> {
    let own = RECEIVES.lock().unwrap_or_else(PoisonError::into_inner).clone();
    own.map_or_else(dir, Ok)
}

/// The folder. Files of the app's own may be in it, beside `shown/` and `received/`, which are this module's.
///
/// # Errors
/// [`Failure::Blocked`] when the app was not signed for the group, [`Failure::Unsupported`] where there is none.
pub fn dir() -> Result<PathBuf, Failure> {
    let find = FOLDER.lock().unwrap_or_else(PoisonError::into_inner).clone();
    find.ok_or_else(|| Failure::Unsupported("only iOS has a folder that an app shares with its extensions, and widgets of ours".to_owned()))?()
}

/// Gives the widget `name` what it shows from now on.
///
/// # Errors
/// As [`dir`], and [`Failure::Failed`] when it could not be written.
pub fn show<S: Serialize>(name: &str, state: &S) -> Result<(), Failure> {
    show_in(&dir()?, name, &[(0, state)])?;
    redraw(Some(name));
    Ok(())
}

/// Gives the widget `name` what it shows from each moment on, in milliseconds since 1970, the earliest first. iOS
/// draws it at each of them with the app closed, and wants five minutes between two.
///
/// # Errors
/// As [`show`], and when the moments are out of order.
pub fn show_timeline<S: Serialize>(name: &str, moments: &[(i64, S)]) -> Result<(), Failure> {
    let moments: Vec<(i64, &S)> = moments.iter().map(|(at, state)| (*at, state)).collect();
    show_in(&dir()?, name, &moments)?;
    redraw(Some(name));
    Ok(())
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

/// What was shared and not yet removed, the oldest first.
///
/// # Errors
/// As [`dir`].
pub fn received() -> Result<Vec<Received>, Failure> {
    received_in(&inbox()?)
}

/// An extension has some seconds. What is still not whole after this will never be.
const HALF: std::time::Duration = std::time::Duration::from_secs(60 * 60);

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
        if !is_whole && fs::metadata(&folder).and_then(|it| it.modified()).is_ok_and(|came| came.elapsed().is_ok_and(|age| age > HALF)) {
            // iOS ended the extension in the middle of it.
            let _ = fs::remove_dir_all(&folder);
        }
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
        // The extension was ended while it wrote, two hours ago.
        assert!(dir.join("received/.two").is_dir());
        let old = std::time::SystemTime::now() - 2 * HALF;
        fs::File::open(dir.join("received/.two")).unwrap().set_modified(old).unwrap();
        received_in(&dir).unwrap();
        assert!(!dir.join("received/.two").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_app_hears_of_what_was_shared_before_it_listened_and_after() {
        let dir = folder("heard");
        let put = |name: &str| {
            fs::create_dir_all(dir.join("received").join(name)).unwrap();
            fs::write(dir.join("received").join(name).join("item.json"), r#"{"url":"https://example.com"}"#).unwrap();
        };
        put("one");
        let (tell, told) = std::sync::mpsc::channel();
        on_received(move || tell.send(()).unwrap());
        assert!(told.recv_timeout(std::time::Duration::from_millis(50)).is_err(), "nobody has said where it is");
        receive_in(dir.clone());
        let wait = std::time::Duration::from_secs(5);
        assert!(told.recv_timeout(wait).is_ok());
        assert_eq!(received().unwrap()[0].url.as_deref(), Some("https://example.com"));
        put("two");
        came();
        assert!(told.recv_timeout(wait).is_ok());
        // A sign-out takes both, and nothing more is said.
        assert_eq!(clear(), Ok(()));
        came();
        assert!(told.recv_timeout(std::time::Duration::from_millis(50)).is_err());
        *RECEIVES.lock().unwrap() = None;
        *ON_RECEIVED.lock().unwrap() = None;
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn nothing_of_who_signed_out_is_left_in_the_folder_or_on_the_home_screen() {
        let dir = folder("clear");
        assert_eq!(clear_in(&dir), Ok(()));
        let put = || {
            show_in(&dir, "glance", &[(0, &json!({ "title": "Mia's order" }))]).unwrap();
            fs::create_dir_all(dir.join("received/one")).unwrap();
            fs::write(dir.join("received/one/item.json"), r#"{"text":"Mia's"}"#).unwrap();
            fs::write(dir.join("settings.json"), "{}").unwrap();
        };
        put();
        assert!(matches!(clear_in(&dir), Err(Failure::Inconclusive(why)) if why.contains("redraw_with")));
        let left: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(left, ["settings.json"], "and the app's own files stay");
        let (tell, told) = std::sync::mpsc::channel();
        redraw_with(move |name| {
            let _ = tell.send(name.map(str::to_owned));
            Ok(())
        });
        put();
        assert!(matches!(clear_in(&dir), Err(Failure::Inconclusive(why)) if why.contains("was asked")));
        assert_eq!(told.recv_timeout(std::time::Duration::from_secs(5)), Ok(None), "all of them are drawn again");
        fs::remove_dir_all(dir).unwrap();
        *REDRAW.lock().unwrap() = None;
    }
}
