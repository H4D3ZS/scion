//! Brownfield embedding: run one Scion screen inside an existing native app.
//!
//! The host app (Swift / UIKit or Kotlin / Android) keeps its `AppDelegate` / `MainActivity` and
//! its router; Scion contributes screens. The contract is the same on both platforms:
//!
//! 1. The Rust side registers screens by name with [`register_screen`] (at start-up, from the
//!    app crate the host links: `scion_app_main` on iOS, `JNI_OnLoad` via `android_entry!` on
//!    Android).
//! 2. The host creates a container for a screen with initial **props** (a JSON document):
//!    `ScionViewController` on iOS (`scion_embed_view_controller("checkout", json)` from Swift,
//!    [`scion_ios::brownfield::ScionViewController::new`] from Rust), `ScionFragment.newInstance
//!    ("checkout", json)` on Android. The screen reads them with `cx.host_props()`.
//! 3. The screen talks back with [`emit_event`] (`navigate`, `analytics`, `dismiss`, ...: name
//!    plus JSON). The container forwards each event to the host's listener after the flush that
//!    emitted it: `scion_embed_set_event_sink` (C) / `set_event_sink` (Rust) on iOS,
//!    `ScionFragment.setEventListener` on Android.
//!
//! Day 1 limit: one Scion runtime per process, so one embedded screen (or the whole-app UI) at a
//! time.
//!
//! ```
//! use scion_ui::prelude::*;
//! use scion_ui::brownfield;
//!
//! pub fn build_checkout(rt: &mut Runtime) {
//!     rt.build(|cx| {
//!         let theme = Preset::Shadcn.resolve(cx);
//!         // Props arrive as JSON; decode them into your own type (`serde_json`).
//!         let props: serde_json::Value = serde_json::from_str(&cx.host_props()).unwrap_or_default();
//!         let cart_id = props["cart_id"].as_u64().unwrap_or(0);
//!         PageScaffold::new(theme).mount(cx, move |cx| {
//!             cx.text(format!("Cart #{cart_id}")).text_style(TextStyle::title(theme));
//!             button(cx, "Done", ButtonVariant::Primary, theme)
//!                 .on_tap(move || brownfield::emit_event("dismiss", format!(r#"{{"cart_id":{cart_id}}}"#)));
//!         });
//!     });
//! }
//!
//! brownfield::register_screen("checkout", build_checkout);
//! // A desktop host (tests, `scion verify`) mounts it the way a container would:
//! let mut rt = Runtime::new();
//! assert!(brownfield::build_screen("checkout", r#"{"cart_id":42}"#, &mut rt));
//! assert!(rt.nodes().any(|(_, n)| n.text.as_deref() == Some("Cart #42")));
//! ```

#[cfg(not(any(target_os = "ios", target_os = "android")))]
use std::cell::RefCell;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
use std::collections::HashMap;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
use std::rc::Rc;

use scion_core::Runtime;
pub use scion_core::host::{HostEvent, emit_event, props as host_props, take_events};

#[cfg(not(any(target_os = "ios", target_os = "android")))]
type ScreenBuilder = Rc<dyn Fn(&mut Runtime)>;

#[cfg(not(any(target_os = "ios", target_os = "android")))]
thread_local! {
    static SCREENS: RefCell<HashMap<String, ScreenBuilder>> = RefCell::new(HashMap::new());
}

/// Registers the screen `name` builds for the platform containers (`ScionViewController`,
/// `ScionFragment`). On a desktop host the registry is in-process, for tests and `scion verify`.
pub fn register_screen(name: impl Into<String>, builder: impl Fn(&mut Runtime) + Send + Sync + 'static) {
    #[cfg(target_os = "ios")]
    scion_ios::brownfield::register_screen(name, builder);
    #[cfg(target_os = "android")]
    scion_android::register_screen(name, builder);
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    SCREENS.with(|s| {
        s.borrow_mut().insert(name.into(), Rc::new(builder));
    });
}

/// Builds the registered screen `name` into `rt` (desktop hosts: tests and the verify harness
/// mount a brownfield screen the way its container would).
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub fn build_screen(name: &str, props: impl Into<String>, rt: &mut Runtime) -> bool {
    let Some(builder) = SCREENS.with(|s| s.borrow().get(name).cloned()) else {
        return false;
    };
    scion_core::host::set_props(props);
    builder(rt);
    true
}
