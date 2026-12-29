//! The plugin bridge over a native half that a test writes: what discovery finds, the six ways a call
//! ends, and that each ends once.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use scion_core::{ContainerKind, Runtime};
use scion_platform::plugin_bridge::{
    Access, Bridge, Contract, Flow, Invocation, Method, NativeFailure, Outcome, Part, Plugin, PluginHost,
};
use serde_json::{Value, json};

static CONTRACT: Contract = Contract {
    plugin: "lamp",
    platforms: &["ios", "android"],
    methods: &[
        Method::new("level call -> level:float"),
        Method::new("switch call on:bool -> nothing").on_main().within(500),
        Method::new("buy call product:text -> receipt:text").for_a_person(),
        Method::new("watch stream -> level:float"),
        Method::new("follow stream -> level:float").flowing(Flow::Latest),
        Method::new("measure stream -> level:float").flowing(Flow::Samples),
    ],
    permissions: &["light"],
    hooks: &["background"],
    views: &["bulb"],
};

/// Answers with what is written down, and writes down what it is asked.
#[derive(Default)]
struct Lamp {
    platform: Option<&'static str>,
    describe: Mutex<Option<Result<Option<String>, String>>>,
    answers: Mutex<HashMap<&'static str, String>>,
    seen: Mutex<Vec<String>>,
    last: Mutex<u64>,
    refuses: bool,
    main: bool,
    bridge: OnceLock<Weak<Bridge>>,
}

impl PluginHost for Lamp {
    fn platform(&self) -> &str {
        self.platform.unwrap_or("ios")
    }
    fn describe(&self, _: &str) -> Result<Option<String>, String> {
        self.describe.lock().unwrap().clone().unwrap_or_else(|| Ok(Some(description().to_string())))
    }
    fn invoke(&self, call: &Invocation<'_>) -> Result<(), String> {
        if self.refuses {
            return Err("the process is going down".into());
        }
        *self.last.lock().unwrap() = call.id;
        self.saw(format!("{} {}{}", call.method, call.args, if call.main { " main" } else { "" }));
        let answer = self.answers.lock().unwrap().get(call.method).cloned();
        if let Some(answer) = answer {
            self.say(call.id, &answer);
        }
        Ok(())
    }
    fn cancel(&self, _: &str, id: u64) {
        self.saw(format!("cancel {}", if id == *self.last.lock().unwrap() { "last" } else { "other" }));
    }
    fn notify(&self, plugin: &str, hook: &str, payload: &str) {
        self.saw(format!("{plugin} {hook} {payload}"));
    }
    fn register_view(&self, plugin: &str, view: &str) {
        self.saw(format!("view {plugin}/{view}"));
    }
    fn on_main_thread(&self) -> bool {
        self.main
    }
}

impl Lamp {
    fn saw(&self, what: String) {
        self.seen.lock().unwrap().push(what);
    }
    fn say(&self, id: u64, message: &str) -> bool {
        self.bridge.get().and_then(Weak::upgrade).unwrap().deliver(id, message)
    }
    fn answering(self, method: &'static str, message: Value) -> Self {
        self.answers.lock().unwrap().insert(method, message.to_string());
        self
    }
    fn describing(self, description: Value) -> Self {
        *self.describe.lock().unwrap() = Some(Ok(Some(description.to_string())));
        self
    }
    fn plug(self) -> (Plugin, Arc<Self>, Arc<Bridge>) {
        let lamp = Arc::new(self);
        let bridge = Bridge::new(Arc::clone(&lamp) as Arc<dyn PluginHost>);
        lamp.bridge.set(Arc::downgrade(&bridge)).unwrap();
        (Plugin::over(Arc::clone(&bridge), &CONTRACT), lamp, bridge)
    }
    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
    fn calls(&self) -> Vec<String> {
        self.seen().into_iter().filter(|line| !line.starts_with("view ")).collect()
    }
}

/// A native half that has everything.
fn description() -> Value {
    json!({
        "contract": 1,
        "plugin": "lamp",
        "methods": CONTRACT.methods.iter().map(|m| m.signature).collect::<Vec<_>>(),
        "permissions": ["light"],
        "hooks": ["background"],
        "views": ["bulb"],
    })
}

fn failure<T: std::fmt::Debug>(end: Result<T, NativeFailure>) -> (Outcome, String) {
    let failure = end.expect_err("it must not pass");
    (failure.outcome, failure.code)
}

/// Runs `body` in `cx.spawn` and returns the runtime, with the place its value will appear in.
fn run<T: 'static>(body: impl Future<Output = T> + 'static) -> (Runtime, Rc<RefCell<Option<T>>>) {
    let mut rt = Runtime::new();
    let end = Rc::new(RefCell::new(None));
    let place = Rc::clone(&end);
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.spawn(async move {
                let value = body.await;
                *place.borrow_mut() = Some(value);
            });
        });
    });
    rt.flush_mutations();
    (rt, end)
}

#[test]
fn a_full_native_half_has_no_gaps_and_its_views_are_registered() {
    let (plugin, lamp, _) = Lamp::default().plug();
    let support = plugin.support();
    assert_eq!(support.adapter(), Ok(()));
    assert!(support.gaps().is_empty());
    assert_eq!(plugin.view("bulb").unwrap().name(), "lamp/bulb");
    let _ = plugin.support();
    assert_eq!(lamp.seen(), ["view lamp/bulb"], "once, however often it is asked");
}

/// The planted fault: the native table loses one line. The app must know before it calls.
#[test]
fn a_method_the_native_half_lost_is_unsupported_before_any_call() {
    let mut described = description();
    described["methods"].as_array_mut().unwrap().retain(|line| !line.as_str().unwrap().starts_with("switch "));
    let (plugin, lamp, _) = Lamp::default().describing(described).answering("switch", json!({ "passed": null })).plug();

    let support = plugin.support();
    let gaps: Vec<_> = support.gaps().iter().map(|gap| (gap.part, gap.name, gap.failure.outcome)).collect();
    assert_eq!(gaps, [(Part::Method, "switch", Outcome::Unsupported)]);

    let end = failure(plugin.call("switch", &json!({ "on": true })).wait());
    assert_eq!(end, (Outcome::Unsupported, "method_missing".into()));
    assert_eq!(lamp.calls(), Vec::<String>::new(), "nothing crossed");
}

#[test]
fn what_differs_is_named_and_what_is_new_does_no_harm() {
    let mut described = description();
    described["methods"][0] = json!("level call -> level:int");
    described["methods"].as_array_mut().unwrap().push(json!("dim call by:float -> nothing"));
    described["missing"] = json!({ "method watch": "needs iOS 17" });
    described["methods"].as_array_mut().unwrap().retain(|line| !line.as_str().unwrap().starts_with("watch "));
    described["views"] = json!([]);
    let (plugin, lamp, _) = Lamp::default().describing(described).plug();
    let support = plugin.support();
    let codes: Vec<_> = support.gaps().iter().map(|gap| (gap.name, gap.failure.code.as_str())).collect();
    assert_eq!(codes, [("level", "signature_mismatch"), ("watch", "not_implemented"), ("bulb", "view_missing")]);
    assert_eq!(support.check(Part::Method, "watch").unwrap_err().message, "needs iOS 17");
    assert_eq!(support.extra(), ["dim call by:float -> nothing"]);
    assert_eq!(failure(plugin.view("bulb")).0, Outcome::Unsupported);
    assert!(lamp.seen().is_empty(), "a view nobody makes is not registered");
}

#[test]
fn no_adapter_is_blocked_and_no_platform_is_unsupported() {
    let end = |lamp: Lamp| failure(lamp.plug().0.call("level", &json!({})).wait());
    let describing = |answer| Lamp { describe: Mutex::new(Some(answer)), ..Lamp::default() };
    assert_eq!(end(describing(Ok(None))), (Outcome::Blocked, "adapter_missing".into()));
    assert_eq!(end(describing(Err("ClassNotFoundException".into()))), (Outcome::Blocked, "adapter_broken".into()));
    assert_eq!(end(describing(Ok(Some("no json".into())))), (Outcome::Blocked, "adapter_broken".into()));
    let web = Lamp { platform: Some("web"), ..Lamp::default() };
    assert_eq!(end(web), (Outcome::Unsupported, "platform".into()));
    for (key, value, code) in [("contract", json!(2), "contract_version"), ("plugin", json!("torch"), "adapter_broken")] {
        let mut described = description();
        described[key] = value;
        assert_eq!(end(Lamp::default().describing(described)).1, code);
    }
    // No host at all: a desktop build, or a test that forgot to script one.
    let here = Plugin::connect(&CONTRACT);
    assert_eq!(failure(here.call("level", &json!({})).wait()), (Outcome::Blocked, "no_host".into()));
    assert!(here.support().adapter().is_err());
}

#[test]
fn a_call_ends_the_way_the_native_half_says() {
    let ask = |message: Value| Lamp::default().answering("level", message).plug().0.call("level", &json!({})).wait();
    assert_eq!(ask(json!({ "passed": { "level": 0.5 } })), Ok(json!({ "level": 0.5 })));
    for (key, outcome) in [
        ("failed", Outcome::Failed),
        ("unsupported", Outcome::Unsupported),
        ("not_executed", Outcome::NotExecuted),
        ("blocked", Outcome::Blocked),
        ("inconclusive", Outcome::Inconclusive),
    ] {
        let end = ask(json!({ key: { "code": "c", "message": "m" } }));
        assert_eq!(end, Err(NativeFailure::new(outcome, "c", "m")));
    }
    // What nobody can read may have worked: it is not a failure, and never a success.
    for odd in [json!({ "result": 1 }), json!({ "passed": 1, "failed": {} }), json!([]), json!({ "event": 1 })] {
        assert_eq!(failure(ask(odd)).0, Outcome::Inconclusive);
    }
    let refused = Lamp { refuses: true, ..Lamp::default() }.plug().0;
    assert_eq!(failure(refused.call("level", &json!({})).wait()), (Outcome::NotExecuted, "not_sent".into()));
}

#[test]
fn a_call_carries_its_thread_and_what_is_not_in_the_contract_never_leaves() {
    let (plugin, lamp, _) = Lamp::default().answering("switch", json!({ "passed": null })).plug();
    assert_eq!(plugin.call("switch", &json!({ "on": true })).wait(), Ok(Value::Null));
    assert_eq!(failure(plugin.call("explode", &json!({})).wait()), (Outcome::Unsupported, "not_in_contract".into()));
    assert_eq!(lamp.calls(), [r#"switch {"on":true} main"#]);
}

#[test]
fn an_answer_reaches_the_task_that_waits_for_it() {
    let (plugin, lamp, bridge) = Lamp::default().plug();
    let (mut rt, end) = run(async move { plugin.call("level", &json!({})).await });
    assert!(end.borrow().is_none());
    let id = *lamp.last.lock().unwrap();
    assert!(!lamp.say(id, r#"{"passed":{"level":1.0}}"#));
    rt.flush_mutations();
    assert_eq!(end.borrow().clone(), Some(Ok(json!({ "level": 1.0 }))));
    assert_eq!((bridge.open(), bridge.late()), (0, 0));
    assert_eq!(lamp.calls().len(), 1, "an answered call is not cancelled");

    // The adapter answers twice. The second one has nowhere to go.
    assert!(!lamp.say(id, r#"{"failed":{}}"#));
    assert_eq!(bridge.late(), 1);
}

#[test]
fn a_silent_native_half_is_inconclusive_after_the_deadline_and_told() {
    let (plugin, lamp, bridge) = Lamp::default().plug();
    let (mut rt, end) = run(async move { plugin.call("switch", &json!({ "on": true })).await });
    rt.flush_mutations();
    rt.advance_clock(499);
    rt.flush_mutations();
    assert!(end.borrow().is_none());
    rt.advance_clock(1);
    rt.flush_mutations();
    assert_eq!(end.borrow_mut().take().map(failure), Some((Outcome::Inconclusive, "deadline".into())));
    assert_eq!(lamp.calls().last().map(String::as_str), Some("cancel last"));
    assert_eq!(bridge.open(), 0);

    // On a thread of its own the clock is the real one.
    let (plugin, _, _) = Lamp::default().plug();
    assert_eq!(failure(plugin.call("switch", &json!({})).wait()), (Outcome::Inconclusive, "deadline".into()));
}

#[test]
fn a_call_a_person_answers_has_no_deadline_and_can_be_stopped() {
    let (plugin, lamp, _) = Lamp::default().plug();
    let call = plugin.call("buy", &json!({ "product": "pro" }));
    let stopper = call.stopper();
    let (mut rt, end) = run(call);
    rt.flush_mutations();
    rt.advance_clock(3_600_000);
    rt.flush_mutations();
    assert!(end.borrow().is_none());

    stopper.stop();
    assert_eq!(lamp.calls().last().map(String::as_str), Some("cancel last"));
    // It was too late to stop it, and the app hears so.
    let id = *lamp.last.lock().unwrap();
    lamp.say(id, r#"{"passed":{"receipt":"r"}}"#);
    rt.flush_mutations();
    assert_eq!(end.borrow().clone(), Some(Ok(json!({ "receipt": "r" }))));
    stopper.stop();
    assert_eq!(lamp.calls().len(), 2, "what is over is not cancelled");
}

#[test]
fn a_call_ends_with_the_screen_that_made_it() {
    let (plugin, lamp, bridge) = Lamp::default().plug();
    let mut rt = Runtime::new();
    let open = rt.build(|cx| {
        let open = cx.use_state(vec![0]);
        cx.keyed(ContainerKind::VStack, move || open.get(), move |cx, _: &i32| {
            let plugin = plugin.clone();
            cx.own(plugin.listen("watch", &json!({}), Ok));
            cx.spawn(async move {
                let _ = plugin.call("buy", &json!({})).await;
            });
            cx.text("shop")
        });
        open
    });
    rt.flush_mutations();
    assert_eq!(bridge.open(), 2);
    open.set(Vec::new());
    rt.flush_mutations();
    assert_eq!(bridge.open(), 0);
    assert_eq!(lamp.calls().iter().filter(|line| line.starts_with("cancel")).count(), 2);
}

fn levels(plugin: &Plugin, lamp: &Lamp, stream: &str, sent: usize) -> (Vec<Value>, Option<NativeFailure>, u64) {
    let mut events = plugin.listen(stream, &json!({}), Ok::<Value, NativeFailure>);
    let id = *lamp.last.lock().unwrap();
    for level in 0..sent {
        lamp.say(id, &json!({ "event": level }).to_string());
    }
    lamp.say(id, r#"{"passed":null}"#);
    let mut read = Vec::new();
    while let Some(event) = events.wait_next() {
        match event {
            Ok(event) => read.push(event),
            Err(failure) => {
                assert!(events.wait_next().is_none(), "nothing follows an error");
                return (read, Some(failure), events.dropped());
            }
        }
    }
    (read, None, events.dropped())
}

#[test]
fn each_kind_of_stream_loses_only_what_it_says() {
    let (plugin, lamp, bridge) = Lamp::default().plug();
    assert_eq!(levels(&plugin, &lamp, "watch", 3), (vec![json!(0), json!(1), json!(2)], None, 0));
    assert_eq!(levels(&plugin, &lamp, "follow", 3), (vec![json!(2)], None, 2));
    let (read, none, dropped) = levels(&plugin, &lamp, "measure", Flow::KEPT + 5);
    assert_eq!((read.len(), read[0].clone(), none, dropped), (Flow::KEPT, json!(5), None, 5));

    // An ordered stream has no gaps. It says so and ends, on both sides.
    let (read, failure, dropped) = levels(&plugin, &lamp, "watch", Flow::KEPT + 1);
    assert_eq!((read.len(), dropped), (Flow::KEPT, 0));
    assert_eq!(failure.map(|f| (f.outcome, f.code)), Some((Outcome::Failed, "overflow".into())));
    assert_eq!(lamp.calls().last().map(String::as_str), Some("cancel last"));
    assert_eq!(bridge.open(), 0);
}

#[test]
fn an_event_that_does_not_fit_its_type_ends_the_stream() {
    let (plugin, lamp, _) = Lamp::default().plug();
    let odd = |value: Value| Err::<(), _>(NativeFailure::new(Outcome::Inconclusive, "unreadable_reply", value.to_string()));
    let mut events = plugin.listen("watch", &json!({}), odd);
    let id = *lamp.last.lock().unwrap();
    assert!(lamp.say(id, r#"{"event":"x"}"#));
    assert_eq!(events.wait_next().map(failure), Some((Outcome::Inconclusive, "unreadable_reply".into())));
    assert!(events.wait_next().is_none());
    assert_eq!(lamp.calls().last().map(String::as_str), Some("cancel last"));
}

/// The adapter says the question passed, and the system says no. The system is right.
#[test]
fn a_permission_request_returns_what_the_status_says() {
    let lamp = Lamp::default()
        .answering("permission.request", json!({ "passed": { "status": "granted" } }))
        .answering("permission.status", json!({ "passed": { "status": "denied" } }));
    let (plugin, lamp, _) = lamp.plug();
    assert_eq!(plugin.permission("light").wait(), Ok(Access::Denied));
    let asking = plugin.clone();
    let (_, end) = run(async move { asking.request_permission("light").await });
    assert_eq!(end.borrow().clone(), Some(Ok(Access::Denied)));
    assert_eq!(lamp.calls().len(), 3);
    assert_eq!(failure(plugin.permission("camera").wait()).1, "not_in_contract");

    // A request that could not be shown does not turn into a status.
    let blocked = json!({ "blocked": { "code": "not_declared", "message": "the manifest lacks it" } });
    let (plugin, _, _) = Lamp::default().answering("permission.request", blocked).plug();
    let (_, end) = run(async move { plugin.request_permission("light").await });
    assert_eq!(end.borrow_mut().take().map(failure), Some((Outcome::Blocked, "not_declared".into())));
}

#[test]
fn a_plugin_hears_only_what_it_asked_for() {
    let (plugin, lamp, bridge) = Lamp::default().plug();
    bridge.notify("background", &json!({}));
    assert!(lamp.calls().is_empty(), "nobody has looked at it yet");
    let _ = plugin.support();
    bridge.notify("foreground", &json!({}));
    bridge.notify("background", &json!({}));
    assert_eq!(lamp.calls(), ["lamp background {}"]);
}

#[test]
fn the_main_thread_must_not_wait() {
    let (plugin, lamp, _) = Lamp { main: true, ..Lamp::default() }.plug();
    assert!(plugin.must_not_wait());
    assert_eq!(failure(plugin.call("buy", &json!({})).wait()), (Outcome::Inconclusive, "main_thread".into()));
    assert_eq!(lamp.calls().last().map(String::as_str), Some("cancel last"));
    let mut events = plugin.listen("watch", &json!({}), Ok);
    assert_eq!(events.wait_next().map(failure), Some((Outcome::Inconclusive, "main_thread".into())));
    assert!(events.wait_next().is_none());
    assert!(!Lamp::default().plug().0.must_not_wait());
}

/// An app that keeps its own errors as `scion_core::Failure` takes a plugin's with `?`. The purchase that
/// nobody can vouch for must not arrive there as one that failed: that one may be sent again.
#[test]
fn a_failure_of_the_bridge_keeps_its_state_through_a_question_mark() {
    use scion_core::Failure;
    fn through(outcome: Outcome) -> Result<(), Failure> {
        let answer: Result<(), NativeFailure> = Err(NativeFailure::new(outcome, "store", "no word from the store"));
        Ok(answer?)
    }
    let text = || "store: no word from the store".to_string();
    assert_eq!(through(Outcome::Failed), Err(Failure::Failed(text())));
    assert_eq!(through(Outcome::Unsupported), Err(Failure::Unsupported(text())));
    assert_eq!(through(Outcome::NotExecuted), Err(Failure::NotExecuted(text())));
    assert_eq!(through(Outcome::Blocked), Err(Failure::Blocked(text())));
    assert_eq!(through(Outcome::Inconclusive), Err(Failure::Inconclusive(text())));
    let again: Vec<bool> = [Outcome::Failed, Outcome::Unsupported, Outcome::NotExecuted, Outcome::Blocked, Outcome::Inconclusive]
        .into_iter()
        .map(|outcome| through(outcome).unwrap_err().may_retry())
        .collect();
    assert_eq!(again, [true, false, false, false, false], "only a clear no may be sent again unasked");
}
