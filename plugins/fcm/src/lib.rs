//! Firebase Cloud Messaging as the push service of `scion::sdk::push` on Android, which has none of its own.
//!
//! ```
//! fn on_launch() {
//!     // On iOS this does nothing: Apple's service is part of the system.
//!     scion_plugin_fcm::install();
//! }
//! # on_launch();
//! ```
//!
//! From there on everything is `sdk::push`: `device_token()` registers and answers with the installation id, a push with
//! data alone reaches `on_background_push`, one with a title is shown by Google's own code while the app is closed and by
//! `on_present` while it is open, and a tap opens the `link` of the payload in the router.
//!
//! `[android] google_services = "google-services.json"` in `scion.toml` names the file of the Firebase project. What
//! is in it is no secret. `[plugins.fcm] path = ".."` there names this crate, so that a build takes its native half; `scion plugin
//! lock` once pins Google's library. A **service account** is one, and belongs on a server (`scion-push-server`).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use scion_platform::PlatformError;
use scion_platform::sdk::push::{self, Done, RemotePushProvider};
pub use scion_plugin::{NativeFailure, Outcome, Reply, ScriptedNative, Support};
use scion_plugin::{Contract, Method, Plugin, wire};
use serde_json::json;

/// The name the native half answers to.
pub const SLUG: &str = "fcm";

/// What this crate and its native half agree on.
pub static CONTRACT: Contract = Contract {
    plugin: SLUG,
    platforms: &["android"],
    methods: &[
        Method::new("register call -> nothing"),
        Method::new("unregister call -> nothing"),
        Method::new("topic call name:text on:bool -> nothing"),
    ],
    permissions: &[],
    hooks: &[],
    views: &[],
};

/// The adapter, `native/android/FcmPlugin.java`.
pub const ADAPTER: &str = include_str!("../native/android/FcmPlugin.java");

/// The library the adapter is written for.
pub const LIBRARY: &str = "com.google.firebase:firebase-messaging:26.0.3";

/// Firebase, for what `sdk::push` has no word for.
#[derive(Clone)]
pub struct Fcm(Plugin);

impl Default for Fcm {
    fn default() -> Self {
        Self(Plugin::connect(&CONTRACT))
    }
}

impl Fcm {
    /// Firebase over a native half that a test writes, and what was asked of it.
    #[must_use]
    pub fn scripted(native: ScriptedNative) -> (Self, std::sync::Arc<ScriptedNative>) {
        let (plugin, native) = native.connect(&CONTRACT);
        (Self(plugin), native)
    }

    /// Whether there is a native half in this build.
    #[must_use]
    pub fn support(&self) -> std::sync::Arc<Support> {
        self.0.support()
    }

    /// Asks Google to register this installation. Its id comes to `push::on_token`, which `push::device_token` waits for.
    pub fn register(&self) -> Reply<()> {
        self.0.ask("register", &json!({}), wire::nothing)
    }

    /// Ends the registration. `push::unregister` does it for a sign-out, and goes on trying when there is no connection.
    pub fn unregister(&self) -> Reply<()> {
        self.0.ask("unregister", &json!({}), wire::nothing)
    }

    /// Subscribes this installation to a topic, or takes it back. **Anybody who has the app can do so**: nothing private
    /// goes to a topic.
    pub fn topic(&self, name: &str, on: bool) -> Reply<()> {
        self.0.ask("topic", &json!({ "name": name, "on": on }), wire::nothing)
    }
}

struct Transport(Fcm);

impl RemotePushProvider for Transport {
    /// The answer takes a connection, and this may be the main thread.
    fn start(&self) -> Result<(), PlatformError> {
        self.0.support().adapter().map_err(|why| PlatformError::Unavailable(why.text()))?;
        let fcm = self.0.clone();
        let asked = std::thread::Builder::new().name("scion-fcm".to_owned()).spawn(move || {
            if let Err(why) = fcm.register().wait() {
                push::dispatch_registration_failed(&why.into());
            }
        });
        asked.map(drop).map_err(|e| PlatformError::System(e.to_string()))
    }

    fn name(&self) -> &'static str {
        SLUG
    }

    /// Google has to hear it, which takes a connection.
    fn stop(&self, done: Done<()>) {
        if let Err(why) = self.0.support().adapter() {
            return done.finish(Err(why.into()));
        }
        let fcm = self.0.clone();
        // Without a thread `done` is dropped, which is an end, too.
        let _ = std::thread::Builder::new().name("scion-fcm".to_owned()).spawn(move || {
            done.finish(fcm.unregister().wait().map_err(Into::into));
        });
    }
}

/// Makes Firebase the push service of an Android app. Call it before the app is built. On iOS and elsewhere it does
/// nothing.
pub fn install() {
    scion_platform::plugin_bridge::declare(&CONTRACT);
    if cfg!(target_os = "android") {
        install_over(Fcm::default());
    }
}

/// [`install`] on any platform, over the native half that a test writes.
pub fn install_over(fcm: Fcm) {
    push::install_remote(Transport(fcm));
}
