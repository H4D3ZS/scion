//! `scion::sdk::background_tasks` — work the system starts the app for while nobody looks at it: a
//! refresh, a long clean-up (iOS `BGTaskScheduler`, Android `JobScheduler`). It is
//! [`scion_core::background`], which says what a handler may do and what the system promises, with what
//! the two phones want in the package.
//!
//! Register the handlers in a function that runs before the app is built, and name it in
//! `scion::android_entry!(build_app, launch = on_launch)`: the system may start the process for a task
//! with no screen to follow.
//!
//! ```
//! use scion_platform::sdk::background_tasks::{self, TaskKind};
//!
//! const REFRESH: &str = "com.example.shop.refresh";
//!
//! fn on_launch() {
//!     let registered = background_tasks::handle(REFRESH, TaskKind::Refresh, |task| {
//!         // The system keeps no schedule: ask for the next run first.
//!         let _ = background_tasks::request(REFRESH, 60 * 60);
//!         task.finish(true);
//!     });
//!     assert!(registered.is_ok());
//! }
//! # on_launch();
//! // A desktop has nothing that would start it, and says so.
//! assert!(background_tasks::request(REFRESH, 60).is_err());
//! ```
//!
//! `scion add background-tasks` declares the service on Android and the background modes on iOS. iOS also
//! wants every identifier in the package, under `[sdk.usage]` of `scion.toml`:
//! `BGTaskSchedulerPermittedIdentifiers = ["com.example.shop.refresh"]`. It refuses one that is not there.

pub use scion_core::background::{BackgroundError, BackgroundTask, TaskKind, carry_on, handle, request};
