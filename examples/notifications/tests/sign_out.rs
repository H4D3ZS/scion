//! Mia uses the app, and leaves. Ben finds nothing of hers.
//!
//! The app is the real one, over a phone that this test plays: what iOS and Android keep for an app is in [`Phone`] and in
//! files. It runs in a process of its own, because where an app keeps its files is said once for a process.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard};

use notifications::{Screen, build_app, glance::Glance, heard, on_launch};
use scion::prelude::*;
use scion::scion_core::{Failure, NodeId, take_rebuild_request};
use scion_platform::PlatformError;
use scion_platform::sdk::PermissionStatus;
use scion_platform::sdk::app_group;
use scion_platform::sdk::push::{
    self, Category, Done, LocalNotification, Notification, PushProvider, PushToken, RemotePushProvider, Response,
};
use scion_platform::sdk::transfers::{self, Label, State, Transfer, TransferProvider};
use scion_platform::storage::person::Person;

const FOLDER: &str = "SCION_APP_DATA_DIR";

#[test]
fn ben_finds_nothing_of_mias() {
    if let (Some(folder), Some(_)) = (std::env::var_os(FOLDER), std::env::var_os("SCION_TEST_SIGN_OUT")) {
        return mia_leaves_and_ben_comes(Path::new(&folder));
    }
    let folder = std::env::temp_dir().join(format!("scion-sign-out-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let run = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "ben_finds_nothing_of_mias", "--nocapture"])
        .env(FOLDER, &folder)
        .env("SCION_TEST_SIGN_OUT", "1")
        .output()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    assert!(run.status.success(), "{said}");
    let _ = std::fs::remove_dir_all(&folder);
}

/// What the system has of the app.
#[derive(Default)]
struct Kept {
    waiting: Vec<String>,
    shown: Vec<String>,
    badge: u32,
    /// Whether the push service would reach this phone, and whether it answers.
    registered: bool,
    offline: bool,
    transfers: Vec<Label>,
}

#[derive(Clone, Default)]
struct Phone(Arc<Mutex<Kept>>);

impl Phone {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap()
    }
}

impl PushProvider for Phone {
    fn request_permission(&self) -> PermissionStatus {
        PermissionStatus::Granted
    }
    fn permission_status(&self) -> PermissionStatus {
        PermissionStatus::Granted
    }
    fn register(&self) -> Result<(), PlatformError> {
        Err(PlatformError::Unavailable("another service does it".into()))
    }
    fn schedule_local(&self, _: &LocalNotification) -> Result<(), PlatformError> {
        Ok(())
    }
    fn cancel_local(&self, _: u32) {}
    fn cancel_all(&self) -> Result<(), Failure> {
        self.kept().waiting.clear();
        self.kept().shown.clear();
        Ok(())
    }
    fn set_badge(&self, count: u32) {
        self.kept().badge = count;
    }
    fn schedule(&self, notification: &Notification, _: Option<&Category>, done: Done<()>) {
        self.kept().waiting.push(notification.id.clone());
        done.finish(Ok(()));
    }
    fn pending(&self, done: Done<Vec<String>>) {
        done.finish(Ok(self.kept().waiting.clone()));
    }
}

impl RemotePushProvider for Phone {
    fn start(&self) -> Result<(), PlatformError> {
        self.kept().registered = true;
        push::dispatch_token(PushToken { platform: "android", token: "fid-mia".into() });
        Ok(())
    }
    fn name(&self) -> &'static str {
        "test"
    }
    fn stop(&self, done: Done<()>) {
        let mut kept = self.kept();
        if kept.offline {
            return done.finish(Err(Failure::Failed("there is no connection".into())));
        }
        kept.registered = false;
        drop(kept);
        done.finish(Ok(()));
    }
}

impl TransferProvider for Phone {
    fn start(&self, _: &Transfer, label: &Label) -> Result<(), Failure> {
        self.kept().transfers.push(label.clone());
        Ok(())
    }
    fn cancel(&self, _: &str) {}
    fn stop_strays(&self) -> Result<(), Failure> {
        self.kept().transfers.retain(transfers::is_current);
        Ok(())
    }
}

/// What a platform host does before the app is built.
fn install(phone: &Phone, folder: &Path) -> PathBuf {
    let group = folder.join("group");
    push::keep_in(folder.join("answers"));
    push::install(phone.clone());
    push::install_remote(phone.clone());
    transfers::install(folder.join("transfers"), phone.clone());
    let found = group.clone();
    app_group::install(move || Ok(found.clone()));
    Person::of_this_app().install();
    group
}

fn settle(rt: &mut Runtime) {
    for _ in 0..4 {
        rt.flush_mutations();
    }
}

fn node(rt: &Runtime, name: &str) -> NodeId {
    rt.nodes().find(|(_, node)| node.test_id.as_deref() == Some(name)).unwrap_or_else(|| panic!("no {name}")).0
}

fn tap(rt: &mut Runtime, name: &str) {
    assert!(rt.tap(node(rt, name)), "{name}");
    settle(rt);
}

fn open(rt: &mut Runtime, link: &str) {
    let router = Router::<Screen>::from_runtime(rt);
    rt.enter(|| router.handle_deep_link(link));
    settle(rt);
}

fn screen(rt: &Runtime) -> Screen {
    rt.enter(|| Router::<Screen>::from_runtime(rt).current())
}

fn mia_leaves_and_ben_comes(folder: &Path) {
    on_launch();
    let phone = Phone::default();
    let group = install(&phone, folder);
    let events = Arc::new(Mutex::new(Vec::new()));
    let hear = Arc::clone(&events);
    transfers::on_event(move |event| hear.lock().unwrap().push(event));

    let mut rt = Runtime::new();
    build_app(&mut rt);
    settle(&mut rt);

    // Nobody is named before somebody has signed in.
    assert_eq!(push::person(), None);
    tap(&mut rt, "sign_out");
    assert!(take_rebuild_request());
    let mut fresh = rt.successor();
    build_app(&mut fresh);
    drop(rt);
    let mut rt = fresh;
    settle(&mut rt);
    tap(&mut rt, "mia");
    assert_eq!((push::person().as_deref(), screen(&rt)), (Some("mia"), Screen::Home));

    // What she typed yesterday, and no handler has finished: the process ended over it five times.
    let answers = folder.join("answers");
    std::fs::create_dir_all(&answers).unwrap();
    let typed = r#"{"what":"button","id":"chat-7","button":"answer","text":"I love you","link":"","payload":"{}","came":1,"given":5}"#;
    std::fs::write(answers.join("mia-1.json"), typed).unwrap();

    // Mia. A reminder that waits, one that is shown, and a phone that her server reaches.
    tap(&mut rt, "tip");
    tap(&mut rt, "token");
    phone.kept().shown.push("order-42".into());
    phone.kept().badge = 3;
    // A widget, something that was shared, and a file on its way.
    app_group::show("glance", &Glance { title: "Mia's order".into(), detail: "Arrives by 18:00".into(), link: None }).unwrap();
    let shared = group.join("received/one");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("item.json"), r#"{"text":"Mia's letter","files":["0-letter.pdf"]}"#).unwrap();
    std::fs::write(shared.join("0-letter.pdf"), "Mia").unwrap();
    transfers::start(&Transfer::download("invoice", "https://example.com/mia.pdf", "mia.pdf")).unwrap();
    // The screen that the system would bring back.
    open(&mut rt, "notifications://orders/42");
    assert_eq!(screen(&rt), Screen::Order(42));
    let mut left_by_mia = rt.snapshot_state(|_| None);
    let person = Person::of_this_app();
    assert!(person.mark(&mut left_by_mia) && person.is_theirs(&left_by_mia));
    // Her sign-in runs out, and she taps another of her orders: it waits behind the sign-in.
    rt.enter(|| Router::<Screen>::from_runtime(&rt).pop());
    settle(&mut rt);
    tap(&mut rt, "expired");
    open(&mut rt, "notifications://orders/43");
    assert_eq!(screen(&rt), Screen::SignIn);

    assert!(!push::drop_misdirected(r#"{"scion_for":"mia"}"#), "it is for her, also while she has to sign in again");
    // Everything of hers is there, or this test would prove nothing.
    {
        let kept = phone.kept();
        assert_eq!((kept.waiting.as_slice(), kept.shown.len(), kept.badge, kept.registered), (["tip".to_owned()].as_slice(), 1, 3, true));
    }
    assert_eq!((push::unfinished().len(), app_group::received().unwrap().len(), transfers::running().len()), (1, 1, 1));
    assert!(group.join("shown/glance.json").is_file() && !heard::all().is_empty());
    let hers = phone.kept().transfers[0].clone();

    // Ben has the phone now, and there is no connection.
    phone.kept().offline = true;
    tap(&mut rt, "ben");
    assert!(take_rebuild_request(), "the app starts over");
    let mut next = rt.successor();
    build_app(&mut next);
    drop(rt);
    let mut rt = next;
    settle(&mut rt);

    assert_eq!(screen(&rt), Screen::Home, "not her order, which waited behind the sign-in");
    assert!(!rt.enter(|| Router::<Screen>::from_runtime(&rt).can_pop()), "and not the one under it");
    {
        let kept = phone.kept();
        assert_eq!((kept.waiting.len(), kept.shown.len(), kept.badge, kept.transfers.len()), (0, 0, 0, 0));
    }
    assert_eq!(push::pending().wait(), Ok(Vec::new()));
    assert!(push::unfinished().is_empty() && !answers.join("mia-1.json").exists());
    assert!(!group.join("shown").exists() && app_group::received().unwrap().is_empty() && !shared.exists());
    assert!(transfers::running().is_empty());
    assert!(!person.is_theirs(&left_by_mia), "the system gives her screens to Ben, and they are not used");
    // The file comes after all, from a system that was slow to hear.
    transfers::dispatch(&hers, State::Done { status: 200, file: None });
    assert!(events.lock().unwrap().is_empty());
    // Her server had not heard it, and one more push for her comes. It is not shown, and opens nothing.
    let late = |name: &str| push::PushMessage {
        title: Some("Mia's order is there".into()),
        body: None,
        payload_json: format!(r#"{{"link":"notifications://orders/43","scion_for":"{name}"}}"#),
    };
    assert_eq!((push::present(&late("mia")), push::present(&late("ben"))), (push::Present::Silent, push::Present::BannerWithSound));
    assert!(push::drop_misdirected(&late("mia").payload_json) && !push::drop_misdirected(&late("ben").payload_json));
    assert!(heard::all().contains(&"dropped a push for mia".to_owned()), "the app can tell the server");
    assert_eq!(push::person().as_deref(), Some("ben"));
    // An answer of hers does not come back when a handler is registered again, as each start does.
    push::on_response(|Response { text, .. }| panic!("{text:?}"));
    // What could not be cleared is said: the service has not heard it, and iOS has not said that it has drawn the widget.
    let notes = heard::all().join("\n");
    assert!(!notes.contains("42") && !notes.contains("tip"), "{notes}");
    assert!(notes.contains("still there: the push token") && notes.contains("the widgets show"), "{notes}");
    assert!(!notes.contains("still there: notifications") && !notes.contains("still there: answers"), "{notes}");

    // The next start of the app has a connection, and the service hears it then.
    assert!(phone.kept().registered);
    phone.kept().offline = false;
    push::install(phone.clone());
    assert!(!phone.kept().registered, "her server reaches Ben's phone");
}
