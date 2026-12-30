//! Quickstart for `scion-plugin-apple-mapkit`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_apple_mapkit::{AppleMapkitPlugin, NativeFailure};

/// Mount the slot with `cx.platform_view_with(plugin.map_view()?, r#"{"latitude":48.85,"longitude":2.35,"span_meters":4000}"#)`.
pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = AppleMapkitPlugin::linked()?;
    let found = plugin.search("museum", Some(48.85), Some(2.35)).await?;
    println!("{} places", found.places.len());
    Ok(())
}

fn main() {}
