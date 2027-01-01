//! The offline queue of the telemetry plugins where it is hard: a process that ends in the middle, more events than it keeps, two who send
//! at once, and a sign-out.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use scion_platform::PlatformError;
use scion_platform::http::{Api, HttpRequest, HttpResponse};
use scion_plugin::rest::{Body, RestClient};
use scion_plugin::{FlushReport, OfflineQueue};
use serde_json::json;

/// A service that does what the test says with each event that arrives.
struct Service<F>(F);

impl<F: Fn(&str) -> u16 + Send + Sync + 'static> Api for Service<F> {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, PlatformError> {
        let status = (self.0)(std::str::from_utf8(&request.body).unwrap());
        Ok(HttpResponse { status, headers: Vec::new(), body: Vec::new() })
    }
}

fn client(service: impl Fn(&str) -> u16 + Send + Sync + 'static) -> RestClient {
    RestClient::new(Arc::new(Service(service)), "https://service.test", &[], Vec::new())
}

fn queue(name: &str) -> OfflineQueue {
    let queue = OfflineQueue::open(&format!("test-{name}-{}", std::process::id())).unwrap();
    queue.clear().unwrap();
    queue
}

fn files(name: &str) -> Vec<PathBuf> {
    ["", "-wal", "-shm"].map(|end| scion_platform::storage::app_data_path(format!("scion-plugin-test-{name}-{}.db{end}", std::process::id()))).to_vec()
}

fn remove(name: &str) {
    files(name).iter().for_each(|file| _ = std::fs::remove_file(file));
}

/// The process ends when the service has the second event and the phone does not know it yet.
#[test]
fn a_process_that_ends_while_it_sends_loses_no_event() {
    const NAME: &str = "a_process_that_ends_while_it_sends_loses_no_event";
    if let Ok(arrived) = std::env::var("SCION_TEST_ARRIVED") {
        let queue = OfflineQueue::open("ends").unwrap();
        let dies = std::env::var_os("SCION_TEST_DIES").is_some();
        if dies {
            (1..=4).for_each(|n| queue.push("/event", Body::Json(&json!({ "n": n }))).unwrap());
        }
        let service = client(move |event| {
            writeln!(std::fs::OpenOptions::new().create(true).append(true).open(&arrived).unwrap(), "{event}").unwrap();
            if dies && event.contains('2') {
                std::process::exit(0);
            }
            200
        });
        let report = service.flush(&queue, 100).unwrap();
        assert_eq!((report, queue.is_empty()), (FlushReport { sent: 3, rejected: 0 }, Ok(true)));
        return;
    }
    let folder = std::env::temp_dir().join(format!("scion-queue-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let arrived = folder.join("arrived");
    for dies in [true, false] {
        let mut life = Command::new(std::env::current_exe().unwrap());
        life.args(["--exact", NAME, "--nocapture"]).env("SCION_APP_DATA_DIR", &folder).env("SCION_TEST_ARRIVED", &arrived);
        if dies {
            life.env("SCION_TEST_DIES", "1");
        }
        let out = life.output().unwrap();
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
    let arrived = std::fs::read_to_string(&arrived).unwrap();
    assert_eq!(arrived.lines().collect::<Vec<_>>(), [r#"{"n":1}"#, r#"{"n":2}"#, r#"{"n":2}"#, r#"{"n":3}"#, r#"{"n":4}"#], "twice is allowed, never is not");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn of_too_many_the_oldest_go_and_the_others_keep_their_order() {
    let queue = queue("many");
    for n in 0..10_003 {
        queue.push("/event", Body::Text(&n.to_string())).unwrap();
    }
    assert_eq!(queue.len(), Ok(10_000));
    let first: Vec<String> = queue.peek(3).unwrap().into_iter().map(|event| event.body).collect();
    assert_eq!(first, ["3", "4", "5"]);
    drop(queue);
    remove("many");
}

#[test]
fn two_who_send_at_once_send_each_event_once() {
    let queue = queue("two");
    for n in 0..50 {
        queue.push("/event", Body::Text(&n.to_string())).unwrap();
    }
    let arrived = Arc::new(Mutex::new(Vec::new()));
    std::thread::scope(|threads| {
        for _ in 0..2 {
            threads.spawn(|| {
                let mine = OfflineQueue::open(&format!("test-two-{}", std::process::id())).unwrap();
                let to = Arc::clone(&arrived);
                let service = client(move |event| {
                    to.lock().unwrap().push(event.parse::<u32>().unwrap());
                    std::thread::yield_now();
                    200
                });
                service.flush(&mine, 100).unwrap();
            });
        }
    });
    assert_eq!(*arrived.lock().unwrap(), (0..50).collect::<Vec<_>>());
    assert_eq!(queue.is_empty(), Ok(true));
    drop(queue);
    remove("two");
}

/// What a generated plugin opens is emptied by a sign-out of itself. What an app opens with `open` is the app's to decide about. The queue
/// remembers which, so it makes no difference that the events are of an earlier start and nobody has opened it in this one.
#[test]
fn a_sign_out_empties_the_queue_of_a_generated_plugin_and_no_other() {
    const NAMES: [&str; 3] = ["test-of-a-person", "test-kept", "test-never-there"];
    let gone = |name: &str| for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(scion_platform::storage::app_data_path(format!("scion-plugin-{name}.db{end}")));
    };
    NAMES.iter().for_each(|name| gone(name));
    // An earlier start of the app.
    for queue in [OfflineQueue::open_for_a_person(NAMES[0]), OfflineQueue::open(NAMES[1])] {
        queue.unwrap().push("/event", Body::Text("mia")).unwrap();
    }
    // This one: the clients are made, and no queue is opened.
    for (name, part) in NAMES.into_iter().zip(["the events of one", "the events of two", "the events of three"]) {
        OfflineQueue::clear_at_sign_out(name, part);
    }
    let left = scion_core::signed_out().left;
    assert!(left.iter().all(|part| !part.what.contains("events")), "{left:?}");
    assert!(!scion_platform::storage::app_data_path(format!("scion-plugin-{}.db", NAMES[2])).exists(), "a sign-out makes no file");
    let (theirs, kept) = (OfflineQueue::open_for_a_person(NAMES[0]).unwrap(), OfflineQueue::open(NAMES[1]).unwrap());
    assert_eq!((theirs.is_empty(), kept.len()), (Ok(true), Ok(1)));
    // The app decides otherwise later on.
    theirs.push("/event", Body::Text("ben")).unwrap();
    drop(OfflineQueue::open(NAMES[0]).unwrap());
    let _ = scion_core::signed_out();
    assert_eq!(theirs.len(), Ok(1), "it is the app's now");
    drop((theirs, kept));
    NAMES.iter().for_each(|name| gone(name));
}

fn holds(path: &Path, text: &[u8]) -> bool {
    std::fs::read(path).is_ok_and(|bytes| bytes.windows(text.len()).any(|at| at == text))
}

/// Mia signs out. Her events wait, and one of them is on its way.
#[test]
fn after_a_sign_out_no_event_of_the_last_person_is_sent_or_on_the_disk() {
    let name = "sign-out";
    let queue = queue(name);
    for n in 0..5 {
        queue.push("/event", Body::Json(&json!({ "user": "mia-4711", "n": n }))).unwrap();
    }
    assert!(files(name).iter().any(|file| holds(file, b"mia-4711")), "or this shows nothing");
    let arrived = Arc::new(Mutex::new(0));
    for status in [200, 503] {
        let (count, file) = (Arc::clone(&arrived), format!("test-{name}-{}", std::process::id()));
        let service = client(move |_| {
            *count.lock().unwrap() += 1;
            // While the first one is on its way.
            OfflineQueue::open(&file).unwrap().clear().unwrap();
            status
        });
        *arrived.lock().unwrap() = 0;
        service.flush(&queue, 100).expect("it is no error that there is nothing to send any more");
        assert_eq!(*arrived.lock().unwrap(), 1, "with {status}: the others were not sent");
        assert_eq!(queue.is_empty(), Ok(true));
        for file in files(name) {
            assert!(!holds(&file, b"mia-4711"), "{}: her name is still in it", file.display());
        }
        // For the second turn, and it can be used again.
        for n in 0..5 {
            queue.push("/event", Body::Json(&json!({ "user": "mia-4711", "n": n }))).unwrap();
        }
    }
    drop(queue);
    remove(name);
}
