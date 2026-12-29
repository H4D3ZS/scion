//! A list that is edited without a network, against a server that versions its records, remembers idempotency
//! keys and loses an answer. The queue is `scion_platform::storage::sync`, the requests are real ones.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use scion_core::Runtime;
use scion_net::{Client, Failure, Request, Retry};
use scion_platform::storage::sync::{Change, Entry, Held, Replica, Reply, Resolution, Settled};
use serde::{Deserialize, Serialize};
use serde_json::json;

mod common;
use common::{Incoming, run_until, serve};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Place {
    name: String,
    #[serde(default)]
    version: u32,
}

/// Puts a place in the list under this name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Name {
    id: u32,
    name: String,
}

impl Change for Name {
    type State = BTreeMap<u32, Place>;
    type Record = Place;

    fn record(&self) -> String {
        self.id.to_string()
    }
    fn apply(&self, places: &mut Self::State) {
        let version = places.get(&self.id).map_or(0, |place| place.version);
        places.insert(self.id, Place { name: self.name.clone(), version });
    }
    fn adopt(&self, theirs: &Place, places: &mut Self::State) {
        places.insert(self.id, theirs.clone());
    }
    fn on_conflict(&self, _: &Place) -> Resolution<Self> {
        Resolution::Ask
    }
}

#[derive(Default)]
struct Service {
    places: BTreeMap<u32, Place>,
    done: BTreeMap<String, u32>,
    writes: u32,
}

impl Service {
    fn answer(&mut self, request: &Incoming) -> (u16, String) {
        if request.header("Authorization") != Some("Bearer ada") {
            return (401, "{}".into());
        }
        let id = request.path.strip_prefix("/places/").and_then(|id| id.parse().ok());
        let Some(id) = id else { return (200, json!(self.places).to_string()) };
        let key = request.header("Idempotency-Key").expect("a write without a key").to_owned();
        if let Some(version) = self.done.get(&key) {
            return (200, json!({ "name": "", "version": version }).to_string());
        }
        let now = self.places.get(&id).map_or(0, |place| place.version);
        if request.header("If-Match") != (now > 0).then(|| now.to_string()).as_deref() {
            return (409, json!(self.places[&id]).to_string());
        }
        let mut place: Place = serde_json::from_str(&request.body).unwrap();
        if place.name.is_empty() {
            return (422, "a place has a name".into());
        }
        place.version = now + 1;
        self.done.insert(key, place.version);
        self.writes += 1;
        self.places.insert(id, place.clone());
        (200, json!(place).to_string())
    }
}

struct Fixture {
    service: Arc<Mutex<Service>>,
    /// The next answer is lost, after the work is done.
    lose_one: Arc<AtomicBool>,
    port: u16,
}

fn fixture() -> Fixture {
    let service = Arc::new(Mutex::new(Service::default()));
    let lose_one = Arc::new(AtomicBool::new(false));
    let (handler, lose) = (Arc::clone(&service), Arc::clone(&lose_one));
    let (port, _) = serve(move |request| {
        let (status, body) = handler.lock().unwrap().answer(&request);
        // Garbage in the place of the status line is a broken connection to the client.
        if lose.swap(false, Ordering::SeqCst) { Some("\r\n\r\n".into()) } else { Some(common::json(status, &body)) }
    });
    Fixture { service, lose_one, port }
}

fn change(api: &Client, entry: &Entry<Name>) -> Request {
    let mut request = api.post(&format!("/places/{}", entry.change.id)).idempotency_key(&entry.key);
    if let Some(version) = &entry.based_on {
        request = request.header("If-Match", version);
    }
    request.json(&json!({ "name": entry.change.name })).unwrap()
}

/// What an app writes once: the server's words for what the queue understands.
async fn send(api: Client, entry: Entry<Name>) -> Result<Reply<Place>, Failure> {
    let request = change(&api, &entry);
    let method = request.method;
    let response = api.exchange(request).await?.response;
    match response.status {
        409 => {
            let theirs: Place = response.json()?;
            Ok(Reply::Conflict { version: Some(theirs.version.to_string()), theirs })
        }
        400 | 422 => Ok(Reply::Refused(response.text())),
        _ => {
            let saved: Place = response.outcome(method)?.json()?;
            Ok(Reply::Done { version: Some(saved.version.to_string()) })
        }
    }
}

/// One pass over the queue, as an app does it, and what came of each entry.
fn sync(rt: &mut Runtime, api: &Client, replica: &Rc<RefCell<Replica<Name>>>) -> Vec<Settled> {
    let settled = rt.create_signal(Vec::new());
    let over = rt.create_signal(false);
    let (api, replica) = (api.clone(), Rc::clone(replica));
    rt.spawn_local(async move {
        let run = replica.borrow_mut().begin_run();
        loop {
            let Some(entry) = replica.borrow().next(run) else { break };
            let number = entry.number;
            let answer = send(api.clone(), entry).await;
            let result = replica.borrow_mut().settle(run, number, answer);
            settled.update(|v| v.push(result));
        }
        over.set(true);
    });
    run_until(rt, || over.get_untracked());
    settled.get_untracked()
}

fn api(port: u16) -> Client {
    let api = Client::with(format!("http://127.0.0.1:{port}"), Retry::NEVER, Duration::from_secs(5));
    api.set_header("Authorization", Some("Bearer ada"));
    api
}

fn name(id: u32, name: &str) -> Name {
    Name { id, name: name.into() }
}

#[test]
fn a_list_edited_offline_reaches_the_server_once_and_in_full() {
    let Fixture { service, lose_one, port } = fixture();
    let mut rt = Runtime::new();
    let replica = Rc::new(RefCell::new(Replica::new("phone", BTreeMap::new())));
    for (id, text) in [(1, "Lisbon"), (2, "Porto"), (3, "")] {
        replica.borrow_mut().change(name(id, text), 1);
    }

    // Nobody listens there: a connection that is refused. Nothing was sent, and nothing will be before there is one.
    let nobody = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    let settled = sync(&mut rt, &api(nobody), &replica);
    assert!(matches!(settled[..], [Settled::Waiting(Failure::Blocked(_))]), "one is enough to tell: {settled:?}");
    assert_eq!(replica.borrow().view()[&1].name, "Lisbon");

    // The server does one of them, and the answer is lost.
    lose_one.store(true, Ordering::SeqCst);
    let settled = sync(&mut rt, &api(port), &replica);
    assert!(matches!(settled[..], [Settled::Waiting(Failure::Inconclusive(_))]), "{settled:?}");
    assert_eq!(service.lock().unwrap().writes, 1);

    // Killed here. The next launch reads what was saved.
    let saved = serde_json::to_vec(&*replica.borrow()).unwrap();
    let replica = Rc::new(RefCell::new(serde_json::from_slice(&saved).unwrap()));
    let settled = sync(&mut rt, &api(port), &replica);
    assert_eq!(settled.iter().filter(|s| **s == Settled::Synced).count(), 2, "{settled:?}");
    assert!(settled.contains(&Settled::Held(Held::Refused("a place has a name".into()))), "{settled:?}");
    let service = service.lock().unwrap();
    assert_eq!((service.writes, service.places[&1].name.as_str(), service.places[&2].name.as_str()), (2, "Lisbon", "Porto"));
    assert_eq!(replica.borrow().waiting(), 1, "what the server refused is still here for the user");
}

#[test]
fn a_session_that_ended_and_a_place_somebody_else_renamed() {
    let Fixture { service, port, .. } = fixture();
    service.lock().unwrap().places.insert(1, Place { name: "Lisbon".into(), version: 1 });
    let mut rt = Runtime::new();
    let mut fresh = Replica::new("phone", BTreeMap::new());
    let ticket = fresh.ask();
    assert!(fresh.refresh(ticket, service.lock().unwrap().places.clone(), BTreeMap::from([("1".into(), "1".into())])));
    let number = fresh.change(name(1, "Lisboa"), 1);
    let replica = Rc::new(RefCell::new(fresh));

    let api = api(port);
    api.set_header("Authorization", None);
    assert!(matches!(sync(&mut rt, &api, &replica)[..], [Settled::Waiting(Failure::Blocked(_))]));

    api.set_header("Authorization", Some("Bearer ada"));
    service.lock().unwrap().places.insert(1, Place { name: "Lissabon".into(), version: 2 });
    assert_eq!(sync(&mut rt, &api, &replica), [Settled::Held(Held::Conflict)]);
    assert_eq!(service.lock().unwrap().places[&1].name, "Lissabon", "it was written over and nobody was asked");
    assert!(replica.borrow_mut().retry(number));
    assert_eq!(sync(&mut rt, &api, &replica), [Settled::Synced]);
    assert_eq!(service.lock().unwrap().places[&1], Place { name: "Lisboa".into(), version: 3 });
}
