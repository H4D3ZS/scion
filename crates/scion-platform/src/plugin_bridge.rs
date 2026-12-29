//! The bridge between the Rust half of a plugin and its native half.
//!
//! Both halves carry the same table: one line per method, such as `keep_awake call on:bool ->
//! nothing`. On the native side that table is also what dispatches the calls, so an adapter cannot
//! promise a method it does not have. [`Bridge::discover`] compares the two tables, and what does not
//! match is [`Outcome::Unsupported`] before anything is called.
//!
//! A call crosses with a number, never with a pointer. It ends once, in one of six ways: `Ok`, or a
//! [`NativeFailure`] whose [`Outcome`] says which of the other five. An answer that comes after the
//! caller has gone finds no number and is dropped.
//!
//! The hosts (`scion-ios`, `scion-android`) [`install`] a [`PluginHost`]; the crates that
//! `scion plugin add` generates bring the [`Contract`]. Nothing here knows either.

mod call;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use scion_core::{LaunchReason, LifecycleEvent, NativeViewSlot};
use serde_json::{Value, json};

use call::{Heard, Slot, Ticket};
pub use call::{Call, Events, Reply, Stopper};

/// Version of the wire both halves speak. A native half of another one is unsupported as a whole.
pub const CONTRACT_VERSION: u64 = 1;

/// How long a call waits for its answer when its [`Method`] says nothing else.
pub const DEADLINE_MS: u64 = 60_000;

/// How an operation that did not pass ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// It ran, and the answer was no.
    Failed,
    /// This device, system version or build cannot do it, however often it is asked.
    Unsupported,
    /// It was never started, or the user declined.
    NotExecuted,
    /// Something has to be there first: an adapter, a permission, an entitlement, an account.
    Blocked,
    /// It was sent, and nothing says how it ended. It may have taken effect: do not repeat it
    /// without asking, least of all when it costs money.
    Inconclusive,
}

impl Outcome {
    /// The key this outcome has on the wire.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Unsupported => "unsupported",
            Self::NotExecuted => "not_executed",
            Self::Blocked => "blocked",
            Self::Inconclusive => "inconclusive",
        }
    }

    const ALL: [Self; 5] = [Self::Failed, Self::Unsupported, Self::NotExecuted, Self::Blocked, Self::Inconclusive];
}

/// Why an operation has no value to show.
///
/// It is not `Display` on purpose. Error types that wrap "anything printable" would take it with `?`
/// and keep the text alone, and an inconclusive purchase would arrive as a failed one. Use
/// [`Self::text`] to print it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeFailure {
    /// Which of the five it is.
    pub outcome: Outcome,
    /// What happened, for code: a name of the bridge's own such as `deadline`, or the vendor's.
    pub code: String,
    /// What happened, for people.
    pub message: String,
}

impl NativeFailure {
    /// A failure with its reason.
    #[must_use]
    pub fn new(outcome: Outcome, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self { outcome, code: code.into(), message: message.into() }
    }

    /// `unsupported (method_missing): ...`, for a log.
    #[must_use]
    pub fn text(&self) -> String {
        format!("{} ({}): {}", self.outcome.key(), self.code, self.message)
    }
}

/// The same five ends, under the name an app's own operations have for them. **The state is kept**: what
/// was inconclusive stays so, and [`scion_core::Failure::may_retry`] is false for it. That is the reason
/// this type cannot be printed: `Failure` takes anything printable with `?`, and calls it failed.
impl From<NativeFailure> for scion_core::Failure {
    fn from(failure: NativeFailure) -> Self {
        let text = format!("{}: {}", failure.code, failure.message);
        match failure.outcome {
            Outcome::Failed => Self::Failed(text),
            Outcome::Unsupported => Self::Unsupported(text),
            Outcome::NotExecuted => Self::NotExecuted(text),
            Outcome::Blocked => Self::Blocked(text),
            Outcome::Inconclusive => Self::Inconclusive(text),
        }
    }
}

/// What becomes of the events of a stream that nobody reads fast enough.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Flow {
    /// Every one counts, such as a purchase. When [`Flow::KEPT`] wait, the stream fails with the
    /// code `overflow` after they are read: a gap is never silent.
    #[default]
    Ordered,
    /// Only the newest counts, such as a battery level.
    Latest,
    /// A measurement: the oldest go when [`Flow::KEPT`] wait, and [`Events::dropped`] counts them.
    Samples,
}

impl Flow {
    /// How many events wait at most.
    pub const KEPT: usize = 1024;
}

/// One line of the table, and what only the Rust half has to know about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Method {
    /// The line both halves carry: `name call|stream argument:type.. -> field:type..`.
    pub signature: &'static str,
    /// Whether the adapter is called on the main thread.
    pub main: bool,
    /// How long to wait for the answer. `None` for one a person gives.
    pub deadline_ms: Option<u64>,
    /// For a stream, what may be lost.
    pub flow: Flow,
}

impl Method {
    /// A method that runs off the main thread and answers within [`DEADLINE_MS`].
    #[must_use]
    pub const fn new(signature: &'static str) -> Self {
        Self { signature, main: false, deadline_ms: Some(DEADLINE_MS), flow: Flow::Ordered }
    }

    /// Calls the adapter on the main thread.
    #[must_use]
    pub const fn on_main(mut self) -> Self {
        self.main = true;
        self
    }

    /// Waits `ms` for the answer.
    #[must_use]
    pub const fn within(mut self, ms: u64) -> Self {
        self.deadline_ms = Some(ms);
        self
    }

    /// Waits as long as it takes, for an answer a person gives.
    #[must_use]
    pub const fn for_a_person(mut self) -> Self {
        self.deadline_ms = None;
        self
    }

    /// Says what may be lost of a stream.
    #[must_use]
    pub const fn flowing(mut self, flow: Flow) -> Self {
        self.flow = flow;
        self
    }

    /// The first word of the line.
    #[must_use]
    pub fn name(&self) -> &'static str {
        name_of(self.signature)
    }
}

fn name_of(signature: &str) -> &str {
    signature.split(' ').next().unwrap_or(signature)
}

/// What the two halves of a plugin agree on.
#[derive(Debug, PartialEq, Eq)]
pub struct Contract {
    /// The plugin's slug.
    pub plugin: &'static str,
    /// Where it has a native half: `ios`, `android`.
    pub platforms: &'static [&'static str],
    /// The table.
    pub methods: &'static [Method],
    /// Permissions it can be asked about, by the names the catalog gives them.
    pub permissions: &'static [&'static str],
    /// What it is told of the app: `launch`, `foreground`, `inactive`, `background`, `low_memory`.
    pub hooks: &'static [&'static str],
    /// Native views it can make.
    pub views: &'static [&'static str],
}

/// The parts of a contract that are compared one by one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A call or a stream.
    Method,
    /// A permission.
    Permission,
    /// Something the plugin is told.
    Hook,
    /// A native view.
    View,
}

impl Part {
    /// The word this part has on the wire.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Method => "method",
            Self::Permission => "permission",
            Self::Hook => "hook",
            Self::View => "view",
        }
    }
}

/// Something the Rust half has and the native half does not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    /// What kind of thing it is.
    pub part: Part,
    /// Its name.
    pub name: &'static str,
    /// What using it ends in.
    pub failure: NativeFailure,
}

/// What became of comparing a [`Contract`] with the native half.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Support {
    adapter: Option<NativeFailure>,
    gaps: Vec<Gap>,
    extra: Vec<String>,
}

impl Support {
    /// Whether there is a native half to talk to at all.
    ///
    /// # Errors
    /// With why nothing of this plugin can work here.
    pub fn adapter(&self) -> Result<(), NativeFailure> {
        self.adapter.clone().map_or(Ok(()), Err)
    }

    /// Whether `name` can be used.
    ///
    /// # Errors
    /// With what using it would end in.
    pub fn check(&self, part: Part, name: &str) -> Result<(), NativeFailure> {
        match self.gaps.iter().find(|gap| gap.part == part && gap.name == name) {
            Some(gap) => Err(gap.failure.clone()),
            None => Ok(()),
        }
    }

    /// Everything that cannot be used.
    #[must_use]
    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }

    /// Lines the native half has and this contract does not. They do no harm: the adapter is newer.
    #[must_use]
    pub fn extra(&self) -> &[String] {
        &self.extra
    }

    /// The same failure for all of `contract`.
    fn none(contract: &'static Contract, failure: NativeFailure) -> Self {
        let methods = contract.methods.iter().map(|method| (Part::Method, method.name()));
        let named = |part, names: &'static [&'static str]| names.iter().map(move |name| (part, *name));
        let gaps = methods
            .chain(named(Part::Permission, contract.permissions))
            .chain(named(Part::Hook, contract.hooks))
            .chain(named(Part::View, contract.views))
            .map(|(part, name)| Gap { part, name, failure: failure.clone() })
            .collect();
        Self { adapter: Some(failure), gaps, extra: Vec::new() }
    }

    fn compare(contract: &'static Contract, platform: &str, described: Result<Option<String>, String>) -> Self {
        let none = |outcome, code: &str, message: String| Self::none(contract, NativeFailure::new(outcome, code, message));
        let plugin = contract.plugin;
        if !contract.platforms.contains(&platform) {
            return none(Outcome::Unsupported, "platform", format!("`{plugin}` has no native half for {platform}"));
        }
        let text = match described {
            Ok(Some(text)) => text,
            Ok(None) => {
                return none(Outcome::Blocked, "adapter_missing", format!("the native half of `{plugin}` is not in this build"));
            }
            Err(why) => return none(Outcome::Blocked, "adapter_broken", format!("`{plugin}` cannot say what it does: {why}")),
        };
        let Ok(native) = serde_json::from_str::<Value>(&text) else {
            return none(Outcome::Blocked, "adapter_broken", format!("`{plugin}` describes itself in no JSON"));
        };
        if native["contract"].as_u64() != Some(CONTRACT_VERSION) {
            let theirs = &native["contract"];
            return none(
                Outcome::Unsupported,
                "contract_version",
                format!("the native half of `{plugin}` speaks contract {theirs}, this app {CONTRACT_VERSION}"),
            );
        }
        if native["plugin"].as_str() != Some(plugin) {
            return none(Outcome::Blocked, "adapter_broken", format!("the adapter found for `{plugin}` says it is {}", native["plugin"]));
        }

        let list = |key: &str| -> Vec<&str> {
            native[key].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
        };
        let mut gaps = Vec::new();
        // What the adapter lists as missing is in its table and not written, or needs a newer system.
        let mut gap = |part: Part, name: &'static str, code: &str, message: String| {
            let why = native["missing"][format!("{} {name}", part.key())].as_str();
            let (code, message) = why.map_or((code, message), |why| ("not_implemented", why.to_owned()));
            gaps.push(Gap { part, name, failure: NativeFailure::new(Outcome::Unsupported, code, message) });
        };
        let table = list("methods");
        for method in contract.methods {
            let name = method.name();
            match table.iter().find(|line| name_of(line) == name) {
                Some(line) if *line == method.signature => {}
                Some(line) => {
                    let message = format!("the app has `{}`, the native half `{line}`", method.signature);
                    gap(Part::Method, name, "signature_mismatch", message);
                }
                None => gap(Part::Method, name, "method_missing", format!("the native half of `{plugin}` has no `{name}`")),
            }
        }
        for (part, key, names) in [
            (Part::Permission, "permissions", contract.permissions),
            (Part::Hook, "hooks", contract.hooks),
            (Part::View, "views", contract.views),
        ] {
            let theirs = list(key);
            for name in names.iter().filter(|name| !theirs.contains(name)) {
                let message = format!("the native half of `{plugin}` has no {} `{name}`", part.key());
                gap(part, name, &format!("{}_missing", part.key()), message);
            }
        }
        let known = |line: &&str| contract.methods.iter().any(|method| method.name() == name_of(line));
        let extra = table.iter().filter(|line| !known(line)).map(|line| (*line).to_owned()).collect();
        Self { adapter: None, gaps, extra }
    }
}

/// One call on its way to the native half.
#[derive(Clone, Copy, Debug)]
pub struct Invocation<'a> {
    /// The number to [`deliver`] every message under.
    pub id: u64,
    /// The plugin's slug.
    pub plugin: &'a str,
    /// The method's name.
    pub method: &'a str,
    /// A JSON object.
    pub args: &'a str,
    /// Whether to call the adapter on the main thread. Otherwise never on it.
    pub main: bool,
}

/// The platform's end of the bridge. `scion-ios` finds adapters as Objective-C classes,
/// `scion-android` as Java classes; a test scripts one.
///
/// Every message goes to [`Bridge::deliver`] with the number of its call. None of these methods may
/// be called back into while they hold a lock of the host.
pub trait PluginHost: Send + Sync + 'static {
    /// `ios`, `android`, or another name for a host with neither.
    fn platform(&self) -> &str;

    /// What the adapter of `plugin` says about itself, or `None` without one in this build.
    ///
    /// # Errors
    /// When there is an adapter and it could not answer.
    fn describe(&self, plugin: &str) -> Result<Option<String>, String>;

    /// Hands `call` over and returns at once.
    ///
    /// # Errors
    /// When nothing was handed over, so nothing happened.
    fn invoke(&self, call: &Invocation<'_>) -> Result<(), String>;

    /// The caller of `id` has gone, or asks for an early end.
    fn cancel(&self, plugin: &str, id: u64);

    /// Tells `plugin` about the app. `payload` is a JSON object.
    fn notify(&self, plugin: &str, hook: &str, payload: &str);

    /// Makes `view` of `plugin` mountable as the platform view `<plugin>/<view>`.
    fn register_view(&self, plugin: &str, view: &str);

    /// Whether this is the thread `main` calls run on. Waiting here would be waiting for oneself.
    fn on_main_thread(&self) -> bool;

    /// A line for the platform's log, about something that cannot be used.
    fn note(&self, line: &str) {
        let _ = line;
    }
}

/// Calls in flight, and what is known about each plugin.
pub struct Bridge {
    host: Arc<dyn PluginHost>,
    known: Mutex<HashMap<&'static str, (&'static Contract, Arc<Support>)>>,
    pending: Mutex<HashMap<u64, (&'static str, Arc<Slot>)>>,
    next: AtomicU64,
    late: AtomicU64,
}

/// No lock here is held while a host, an adapter or a waker runs: each may come back in.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Bridge {
    /// A bridge of its own over `host`, for a test. An app has the one that its host [`install`]ed.
    #[must_use]
    pub fn new(host: Arc<dyn PluginHost>) -> Arc<Self> {
        Arc::new(Self {
            host,
            known: Mutex::default(),
            pending: Mutex::default(),
            next: AtomicU64::new(1),
            late: AtomicU64::new(0),
        })
    }

    /// Compares `contract` with the native half, once per plugin.
    pub fn discover(&self, contract: &'static Contract) -> Arc<Support> {
        if let Some((_, support)) = lock(&self.known).get(contract.plugin) {
            return Arc::clone(support);
        }
        let described = self.host.describe(contract.plugin);
        let support = Arc::new(Support::compare(contract, self.host.platform(), described));
        {
            // Another thread may have been faster; then its answer stands.
            let mut known = lock(&self.known);
            if let Some((_, support)) = known.get(contract.plugin) {
                return Arc::clone(support);
            }
            known.insert(contract.plugin, (contract, Arc::clone(&support)));
        }
        for view in contract.views.iter().filter(|view| support.check(Part::View, view).is_ok()) {
            self.host.register_view(contract.plugin, view);
        }
        match &support.adapter {
            Some(failure) => self.host.note(&format!("plugin `{}`: {}", contract.plugin, failure.text())),
            None => {
                for gap in &support.gaps {
                    self.host.note(&format!("plugin `{}`, {} `{}`: {}", contract.plugin, gap.part.key(), gap.name, gap.failure.text()));
                }
            }
        }
        support
    }

    /// Takes one message of the native half: `{"event": ..}`, `{"passed": ..}` or, under the key of
    /// an [`Outcome`], `{"code": .., "message": ..}`. Returns whether the call is still open.
    pub fn deliver(&self, id: u64, message: &str) -> bool {
        let message = call::read(message);
        let found = {
            let mut pending = lock(&self.pending);
            // An end goes first, or a reader that wakes meanwhile would cancel what is over.
            if message.is_end() { pending.remove(&id) } else { pending.get(&id).cloned() }
        };
        let Some((plugin, slot)) = found else {
            self.late.fetch_add(1, Ordering::Relaxed);
            return false;
        };
        match slot.accept(message) {
            Heard::Open => true,
            Heard::Ended => false,
            // It ended here and not there.
            Heard::Refused => {
                self.abandon(plugin, id);
                false
            }
        }
    }

    /// Messages that came for a call that was over.
    #[must_use]
    pub fn late(&self) -> u64 {
        self.late.load(Ordering::Relaxed)
    }

    /// Calls and streams that have not ended.
    #[must_use]
    pub fn open(&self) -> usize {
        lock(&self.pending).len()
    }

    /// Tells every plugin that asked for `hook`. Hosts call it, through [`notify`].
    pub fn notify(&self, hook: &str, payload: &Value) {
        let asked: Vec<&'static str> = lock(&self.known)
            .values()
            .filter(|(contract, support)| contract.hooks.contains(&hook) && support.check(Part::Hook, hook).is_ok())
            .map(|(contract, _)| contract.plugin)
            .collect();
        let payload = payload.to_string();
        for plugin in asked {
            self.host.notify(plugin, hook, &payload);
        }
    }

    fn start(
        self: &Arc<Self>,
        plugin: &'static str,
        method: &Method,
        args: &Value,
        flow: Option<Flow>,
    ) -> Result<(Arc<Slot>, Ticket), NativeFailure> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let slot = Arc::new(Slot::new(flow));
        // First: an adapter may answer before `invoke` returns.
        lock(&self.pending).insert(id, (plugin, Arc::clone(&slot)));
        let args = args.to_string();
        let call = Invocation { id, plugin, method: method.name(), args: &args, main: method.main };
        if let Err(why) = self.host.invoke(&call) {
            lock(&self.pending).remove(&id);
            return Err(NativeFailure::new(Outcome::NotExecuted, "not_sent", why));
        }
        Ok((slot, Ticket::new(Arc::clone(self), plugin, id)))
    }

    /// Forgets `id` and tells the native half, unless it has ended.
    fn abandon(&self, plugin: &str, id: u64) {
        if lock(&self.pending).remove(&id).is_some() {
            self.host.cancel(plugin, id);
        }
    }

    /// Asks for an early end of `id` and goes on waiting for it.
    fn ask_to_stop(&self, plugin: &str, id: u64) {
        let open = lock(&self.pending).contains_key(&id);
        if open {
            self.host.cancel(plugin, id);
        }
    }
}

struct Installed {
    bridge: Option<Arc<Bridge>>,
    declared: Vec<&'static Contract>,
}

static INSTALLED: Mutex<Installed> = Mutex::new(Installed { bridge: None, declared: Vec::new() });

/// Host only: makes `host` the app's, and checks every plugin that was [`declare`]d. A second call
/// changes nothing: an activity that is made again must not end the calls of the one before.
pub fn install(host: Arc<dyn PluginHost>) {
    let (bridge, declared) = {
        let mut installed = lock(&INSTALLED);
        if installed.bridge.is_some() {
            return;
        }
        let bridge = Bridge::new(host);
        installed.bridge = Some(Arc::clone(&bridge));
        (bridge, installed.declared.clone())
    };
    for contract in declared {
        bridge.discover(contract);
    }
}

/// The app's bridge, once its host has one.
#[must_use]
pub fn installed() -> Option<Arc<Bridge>> {
    lock(&INSTALLED).bridge.clone()
}

/// Has the native half of `contract` checked when the app starts, or now if it has. Without it the
/// check happens at the first use.
pub fn declare(contract: &'static Contract) {
    let bridge = {
        let mut installed = lock(&INSTALLED);
        if !installed.declared.contains(&contract) {
            installed.declared.push(contract);
        }
        installed.bridge.clone()
    };
    if let Some(bridge) = bridge {
        bridge.discover(contract);
    }
}

/// Host only: [`Bridge::deliver`] on the app's bridge.
pub fn deliver(id: u64, message: &str) -> bool {
    installed().is_some_and(|bridge| bridge.deliver(id, message))
}

/// Host only: [`Bridge::notify`] on the app's bridge.
pub fn notify(hook: &str, payload: &Value) {
    if let Some(bridge) = installed() {
        bridge.notify(hook, payload);
    }
}

/// Host only: tells the plugins that the app moved. Call it where the runtime is told.
pub fn lifecycle(event: LifecycleEvent) {
    let hook = match event {
        LifecycleEvent::Foreground => "foreground",
        LifecycleEvent::Inactive => "inactive",
        LifecycleEvent::Background => "background",
        LifecycleEvent::LowMemory => "low_memory",
    };
    notify(hook, &json!({}));
}

/// Host only: tells the plugins why the app was opened, each time the runtime is told. It comes from outside
/// the app, and so does the payload: an adapter treats it as input.
pub fn launched(reason: &LaunchReason) {
    let payload = match reason {
        LaunchReason::User => json!({ "reason": "user" }),
        LaunchReason::Link { url } => json!({ "reason": "link", "link": url }),
        LaunchReason::Notification { id, action, link, payload_json } => {
            json!({ "reason": "notification", "id": id, "action": action, "link": link, "payload": payload_json })
        }
        LaunchReason::BackgroundTask { identifier } => json!({ "reason": "background_task", "id": identifier }),
        LaunchReason::Restored => json!({ "reason": "restored" }),
        _ => json!({ "reason": "unknown" }),
    };
    notify("launch", &payload);
}

/// `device-power` as the native half names its class: `DevicePower`.
#[must_use]
pub fn native_name(slug: &str) -> String {
    slug.split('-')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| first.to_ascii_uppercase().to_string() + chars.as_str())
        })
        .collect()
}

/// The user's answer about a permission, as the system has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Yes.
    Granted,
    /// Yes to less than was asked: some photos, a rough location.
    Limited,
    /// No. Asking again shows nothing; only the system's settings change it.
    Denied,
    /// The user cannot say yes: parental controls, or a managed device.
    Restricted,
    /// Nobody asked yet, or the user closed the question.
    NotAsked,
}

impl Access {
    fn read(value: Value) -> Result<Self, NativeFailure> {
        match value["status"].as_str() {
            Some("granted") => Ok(Self::Granted),
            Some("limited") => Ok(Self::Limited),
            Some("denied") => Ok(Self::Denied),
            Some("restricted") => Ok(Self::Restricted),
            Some("not_asked") => Ok(Self::NotAsked),
            _ => Err(NativeFailure::new(Outcome::Inconclusive, "unreadable_reply", format!("no permission status: {value}"))),
        }
    }
}

const PERMISSION_STATUS: Method = Method::new("permission.status call permission:text -> status:text").on_main();
const PERMISSION_REQUEST: Method = Method::new("permission.request call permission:text -> nothing").on_main().for_a_person();

/// The Rust half's handle on its native half. The generated clients wrap one.
#[derive(Clone)]
pub struct Plugin {
    contract: &'static Contract,
    /// `None` for the app's, which may be installed after this was made.
    bridge: Option<Arc<Bridge>>,
}

impl Plugin {
    /// The plugin in this app.
    #[must_use]
    pub const fn connect(contract: &'static Contract) -> Self {
        Self { contract, bridge: None }
    }

    /// The plugin over a bridge of its own.
    #[must_use]
    pub fn over(bridge: Arc<Bridge>, contract: &'static Contract) -> Self {
        Self { contract, bridge: Some(bridge) }
    }

    /// What of the contract can be used here.
    #[must_use]
    pub fn support(&self) -> Arc<Support> {
        match self.bridge() {
            Ok(bridge) => bridge.discover(self.contract),
            Err(failure) => Arc::new(Support::none(self.contract, failure)),
        }
    }

    /// Calls `method`. An app uses the generated function, which knows the types.
    pub fn call(&self, method: &str, args: &Value) -> Call {
        match self.method(method) {
            Ok((bridge, method)) => Call::start(&bridge, self.contract.plugin, method, args),
            Err(failure) => Call::over(failure),
        }
    }

    /// Calls `method` and reads the answer with `read`.
    pub fn ask<T>(&self, method: &str, args: &Value, read: fn(Value) -> Result<T, NativeFailure>) -> Reply<T> {
        Reply::new(self.call(method, args), read)
    }

    /// Opens the stream `method` and reads its events with `read`. It ends when it is dropped, so
    /// give it to the task or the screen (`cx.own`) that it belongs to.
    pub fn listen<T>(&self, method: &str, args: &Value, read: fn(Value) -> Result<T, NativeFailure>) -> Events<T> {
        match self.method(method) {
            Ok((bridge, method)) => Events::start(&bridge, self.contract.plugin, method, args, read),
            Err(failure) => Events::over(failure, read),
        }
    }

    /// Whether waiting on this thread would stop the thread that has to answer.
    #[must_use]
    pub fn must_not_wait(&self) -> bool {
        self.bridge().is_ok_and(|bridge| bridge.host.on_main_thread())
    }

    /// What the system says about `permission` now. It asks nobody.
    pub fn permission(&self, permission: &str) -> Reply<Access> {
        let call = self.about_permission(&PERMISSION_STATUS, permission);
        Reply::new(call, Access::read)
    }

    /// Asks the user, waits for the answer, and then reads the status from the system. What it
    /// returns and what [`Self::permission`] says are therefore the same thing.
    ///
    /// # Errors
    /// When the question could not be asked, or its answer not be read.
    pub async fn request_permission(&self, permission: &str) -> Result<Access, NativeFailure> {
        self.about_permission(&PERMISSION_REQUEST, permission).await?;
        self.permission(permission).await
    }

    fn about_permission(&self, method: &'static Method, permission: &str) -> Call {
        match self.usable(Part::Permission, permission, self.contract.permissions.contains(&permission)) {
            Ok(bridge) => Call::start(&bridge, self.contract.plugin, method, &json!({ "permission": permission })),
            Err(failure) => Call::over(failure),
        }
    }

    /// The slot to mount `view` with: `cx.platform_view(plugin.view("map")?)`.
    ///
    /// # Errors
    /// When the native half cannot make it. A slot that nobody fills would be an empty rectangle.
    pub fn view(&self, view: &str) -> Result<NativeViewSlot, NativeFailure> {
        self.usable(Part::View, view, self.contract.views.contains(&view))?;
        Ok(view_slot(self.contract.plugin, view))
    }

    fn bridge(&self) -> Result<Arc<Bridge>, NativeFailure> {
        self.bridge.clone().or_else(installed).ok_or_else(|| {
            NativeFailure::new(Outcome::Blocked, "no_host", format!("nothing native runs `{}` here", self.contract.plugin))
        })
    }

    fn method(&self, name: &str) -> Result<(Arc<Bridge>, &'static Method), NativeFailure> {
        let method = self.contract.methods.iter().find(|method| method.name() == name);
        let bridge = self.usable(Part::Method, name, method.is_some())?;
        method.map(|method| (bridge, method)).ok_or_else(|| self.unknown(Part::Method, name))
    }

    fn usable(&self, part: Part, name: &str, in_contract: bool) -> Result<Arc<Bridge>, NativeFailure> {
        if !in_contract {
            return Err(self.unknown(part, name));
        }
        let bridge = self.bridge()?;
        bridge.discover(self.contract).check(part, name)?;
        Ok(bridge)
    }

    fn unknown(&self, part: Part, name: &str) -> NativeFailure {
        let message = format!("`{}` declares no {} `{name}`", self.contract.plugin, part.key());
        NativeFailure::new(Outcome::Unsupported, "not_in_contract", message)
    }
}

/// The platform-view slot of `view`: `<plugin>/<view>`. Hosts register it, [`Plugin::view`] mounts it.
#[must_use]
pub fn view_slot(plugin: &str, view: &str) -> NativeViewSlot {
    NativeViewSlot::new(format!("{plugin}/{view}"))
}
