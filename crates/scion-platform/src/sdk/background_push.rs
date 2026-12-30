//! `scion::sdk::background_push` — pushes that show nothing and start the app in the background. It is part of
//! [`push`](super::push); the module of its own is what asks iOS for the background mode.
//!
//! ```
//! use scion_platform::sdk::background_push::{self, Fetched};
//!
//! fn on_launch() {
//!     background_push::on_background_push(|push| {
//!         // On a thread of its own, with 25 seconds, storage and the network. Done when it returns.
//!         println!("the server has something new: {}", push.payload_json);
//!         Fetched::New
//!     });
//! }
//! # on_launch();
//! ```

pub use super::push::{BackgroundPush, Fetched, on_background_push};
