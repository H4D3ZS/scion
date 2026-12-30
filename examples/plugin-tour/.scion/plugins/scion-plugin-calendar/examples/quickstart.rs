//! Quickstart for `scion-plugin-calendar`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_calendar::{CalendarPlugin, NativeFailure};

pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = CalendarPlugin::linked()?;
    println!("{:?}", plugin.request_calendar().await?);
    let event = plugin.create_event("Tea", 1_800_000_000_000, 1_800_003_600_000, None, None).await?;
    println!("{}", event.id);
    Ok(())
}

fn main() {}
