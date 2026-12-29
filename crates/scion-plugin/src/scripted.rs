//! A native half that a test writes, behind the same bridge the platforms use.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use scion_platform::plugin_bridge::{Bridge, CONTRACT_VERSION, Contract, Invocation, NativeFailure, Outcome, Plugin, PluginHost};
use serde_json::{Value, json};

enum Script {
    /// Events, and then this end. A call has no events.
    Ends(Vec<Value>, Result<Value, NativeFailure>),
    /// It stays open: for [`ScriptedNative::emit`], a deadline or a cancel.
    Stays,
}

/// Scripts the native half of a plugin. It has everything the contract asks for, less what
/// [`Self::without`] takes away, and answers what it is told to.
///
/// A call nobody scripted ends as [`Outcome::NotExecuted`] with the code `unscripted`. It never passes:
/// a test of a purchase that passes because nobody thought about the purchase proves nothing.
#[derive(Default)]
pub struct ScriptedNative {
    scripts: HashMap<String, Script>,
    table: Option<Vec<String>>,
    without: BTreeSet<String>,
    contract: OnceLock<&'static Contract>,
    bridge: OnceLock<Weak<Bridge>>,
    calls: Mutex<Vec<(String, Value)>>,
    open: Mutex<HashMap<String, u64>>,
    cancelled: Mutex<Vec<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ScriptedNative {
    /// A native half that has every method and answers none.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `method` passes with `value`.
    #[must_use]
    pub fn answers(self, method: &str, value: Value) -> Self {
        self.script(method, Script::Ends(Vec::new(), Ok(value)))
    }

    /// `method` ends without passing.
    #[must_use]
    pub fn refuses(self, method: &str, failure: NativeFailure) -> Self {
        self.script(method, Script::Ends(Vec::new(), Err(failure)))
    }

    /// The stream `method` sends `events` and ends.
    #[must_use]
    pub fn streams(self, method: &str, events: Vec<Value>) -> Self {
        self.script(method, Script::Ends(events, Ok(Value::Null)))
    }

    /// `method` is taken and never answered. Send its events with [`Self::emit`].
    #[must_use]
    pub fn stays_open(self, method: &str) -> Self {
        self.script(method, Script::Stays)
    }

    fn script(mut self, method: &str, script: Script) -> Self {
        self.scripts.insert(method.to_owned(), script);
        self
    }

    /// Takes a method, permission, hook or view out of the native half.
    #[must_use]
    pub fn without(mut self, name: &str) -> Self {
        self.without.insert(name.to_owned());
        self
    }

    /// Uses the method table in the `source` of a Swift, Kotlin or Java adapter instead of the
    /// contract's, as if each line of it were written. It says whether the two halves still agree.
    #[must_use]
    pub fn with_table_of(mut self, source: &str) -> Self {
        self.table = Some(table_of(source));
        self
    }

    /// The plugin over this native half, which goes on recording what it is asked.
    #[must_use]
    pub fn connect(self, contract: &'static Contract) -> (Plugin, Arc<Self>) {
        let native = Arc::new(self);
        let bridge = Bridge::new(Arc::clone(&native) as Arc<dyn PluginHost>);
        // Neither was set before: `self` was not shared.
        let _ = native.contract.set(contract);
        let _ = native.bridge.set(Arc::downgrade(&bridge));
        (Plugin::over(bridge, contract), native)
    }

    /// Every method that was called, with its arguments.
    #[must_use]
    pub fn calls(&self) -> Vec<(String, Value)> {
        lock(&self.calls).clone()
    }

    /// Every method whose caller went before it was over.
    #[must_use]
    pub fn cancelled(&self) -> Vec<String> {
        lock(&self.cancelled).clone()
    }

    /// Sends `event` on the open stream `method`. `false` when nobody listens.
    pub fn emit(&self, method: &str, event: Value) -> bool {
        self.say(method, &json!({ "event": event }))
    }

    /// Ends the open `method`. `false` when nobody waits for it.
    pub fn end(&self, method: &str, end: Result<Value, NativeFailure>) -> bool {
        let was_open = lock(&self.open).contains_key(method);
        self.say(method, &message(end));
        was_open
    }

    fn say(&self, method: &str, message: &Value) -> bool {
        let id = lock(&self.open).get(method).copied();
        id.is_some_and(|id| self.deliver(id, message))
    }

    fn deliver(&self, id: u64, message: &Value) -> bool {
        let open = self.bridge.get().and_then(Weak::upgrade).is_some_and(|bridge| bridge.deliver(id, &message.to_string()));
        if !open {
            lock(&self.open).retain(|_, open| *open != id);
        }
        open
    }

    fn has(&self, name: &str) -> bool {
        !self.without.contains(name)
    }
}

fn message(end: Result<Value, NativeFailure>) -> Value {
    match end {
        Ok(value) => json!({ "passed": value }),
        Err(failure) => json!({ failure.outcome.key(): { "code": failure.code, "message": failure.message } }),
    }
}

/// The quoted lines of `source` that are method signatures: `"name call .."` or `"name stream .."`.
fn table_of(source: &str) -> Vec<String> {
    let code = source.lines().filter(|line| !line.trim_start().starts_with("//"));
    code.flat_map(|line| line.split('"').skip(1).step_by(2))
        .filter(|text| matches!(text.split(' ').nth(1), Some("call" | "stream")))
        .map(str::to_owned)
        .collect()
}

impl PluginHost for ScriptedNative {
    fn platform(&self) -> &str {
        // Whichever the plugin has: a test on a desktop is neither.
        self.contract.get().and_then(|contract| contract.platforms.first()).copied().unwrap_or("test")
    }

    fn describe(&self, plugin: &str) -> Result<Option<String>, String> {
        let Some(contract) = self.contract.get() else { return Ok(None) };
        let named = |names: &[&str]| names.iter().filter(|name| self.has(name)).map(|name| (*name).to_owned()).collect::<Vec<_>>();
        let mut methods =
            self.table.clone().unwrap_or_else(|| contract.methods.iter().map(|method| method.signature.to_owned()).collect());
        methods.retain(|line| self.has(line.split(' ').next().unwrap_or(line)));
        let described = json!({
            "contract": CONTRACT_VERSION,
            "plugin": plugin,
            "methods": methods,
            "permissions": named(contract.permissions),
            "hooks": named(contract.hooks),
            "views": named(contract.views),
        });
        Ok(Some(described.to_string()))
    }

    fn invoke(&self, call: &Invocation<'_>) -> Result<(), String> {
        let args = serde_json::from_str(call.args).map_err(|e| e.to_string())?;
        lock(&self.calls).push((call.method.to_owned(), args));
        lock(&self.open).insert(call.method.to_owned(), call.id);
        let unscripted = || {
            let why = format!("the test says nothing about `{}`", call.method);
            message(Err(NativeFailure::new(Outcome::NotExecuted, "unscripted", why)))
        };
        let (events, end) = match self.scripts.get(call.method) {
            Some(Script::Ends(events, end)) => (events.as_slice(), Some(message(end.clone()))),
            Some(Script::Stays) => (&[][..], None),
            None => (&[][..], Some(unscripted())),
        };
        for event in events {
            self.deliver(call.id, &json!({ "event": event }));
        }
        if let Some(end) = end {
            self.deliver(call.id, &end);
        }
        Ok(())
    }

    fn cancel(&self, _: &str, id: u64) {
        let gone = {
            let mut open = lock(&self.open);
            let method = open.iter().find(|(_, open)| **open == id).map(|(method, _)| method.clone());
            method.inspect(|method| {
                open.remove(method);
            })
        };
        lock(&self.cancelled).extend(gone);
    }

    fn notify(&self, _: &str, hook: &str, payload: &str) {
        let payload = serde_json::from_str(payload).unwrap_or(Value::Null);
        lock(&self.calls).push((hook.to_owned(), payload));
    }

    fn register_view(&self, _: &str, _: &str) {}

    fn on_main_thread(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_platform::plugin_bridge::{Method, Part};

    static CONTRACT: Contract = Contract {
        plugin: "shop",
        platforms: &["ios"],
        methods: &[Method::new("purchase call product:text -> receipt:text"), Method::new("watch stream -> receipt:text")],
        permissions: &[],
        hooks: &["background"],
        views: &["card"],
    };

    #[test]
    fn a_purchase_nobody_scripted_does_not_pass() {
        let (plugin, native) = ScriptedNative::new().connect(&CONTRACT);
        let end = plugin.call("purchase", &json!({ "product": "pro" })).wait();
        assert_eq!(end.map_err(|failure| (failure.outcome, failure.code)), Err((Outcome::NotExecuted, "unscripted".into())));
        assert_eq!(native.calls(), [("purchase".to_owned(), json!({ "product": "pro" }))]);
    }

    #[test]
    fn a_stopped_call_can_only_be_ended_by_the_test() {
        let (plugin, native) = ScriptedNative::new().stays_open("watch").connect(&CONTRACT);
        let mut events = plugin.listen("watch", &json!({}), Ok);
        assert!(native.emit("watch", json!(1)));
        assert_eq!(events.wait_next(), Some(Ok(json!(1))));
        drop(events);
        assert_eq!(native.cancelled(), ["watch"]);
        assert!(!native.emit("watch", json!(2)), "nobody listens any more");
    }

    #[test]
    fn the_table_of_an_adapter_is_read_from_its_source() {
        let swift = "// \"old call -> nothing\": gone\nlet table = [\n  \"purchase call product:text -> receipt:text\": .missing(\"not written yet\"),\n]\n";
        assert_eq!(table_of(swift), ["purchase call product:text -> receipt:text"]);
        let (plugin, _) = ScriptedNative::new().with_table_of(swift).without("card").connect(&CONTRACT);
        let support = plugin.support();
        assert_eq!(support.check(Part::Method, "purchase"), Ok(()));
        let gaps: Vec<_> = support.gaps().iter().map(|gap| gap.name).collect();
        assert_eq!(gaps, ["watch", "card"]);
    }
}
