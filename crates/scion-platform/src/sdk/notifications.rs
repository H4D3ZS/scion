//! `scion::sdk::notifications`: what the phone shows by itself, now or later, with no server. It is the half of
//! [`push`](super::push) that needs no entitlement and no provisioning profile; `scion add push` adds the other.
//!
//! ```
//! use scion_core::Failure;
//! use scion_platform::sdk::notifications::{self, Notification, Trigger};
//!
//! async fn remind() -> Result<(), Failure> {
//!     let water = Notification::new("water", "Water the plants", "The fern first");
//!     notifications::schedule(&water.when(Trigger::Daily { hour: 8, minute: 30 }).link("garden://plants/fern")).await
//! }
//! ```

pub use super::push::{
    Action, Answer, Ask, Authorization, Button, Category, Channel, Importance, Level, Notification, Present, Response, Settings,
    Sound, Trigger, authorize, cancel, cancel_all, categories, channels, on_present, on_response, pending, schedule, set_badge,
    settings, settle, unfinished,
};
