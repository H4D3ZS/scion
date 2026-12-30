//! Quickstart for `scion-plugin-live-activities`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_live_activities::{LiveActivitiesPlugin, NativeFailure, json};

pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = LiveActivitiesPlugin::linked()?;
    let ride = plugin.start("ride", &json!({ "title": "On its way", "detail": "12 minutes" }), None, false).await?;
    plugin.update(&ride.id, &json!({ "title": "Almost there", "detail": "2 minutes" }), None).await?;
    plugin.end(&ride.id, None, None).await
}

fn main() {}
