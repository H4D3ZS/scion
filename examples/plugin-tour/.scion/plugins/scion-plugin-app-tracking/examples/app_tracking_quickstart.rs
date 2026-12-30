//! Quickstart for `scion-plugin-app-tracking`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_app_tracking::{AppTrackingPlugin, NativeFailure};

pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = AppTrackingPlugin::linked()?;
    println!("{:?}", plugin.request_tracking().await?);
    println!("{:?}", plugin.advertising_id().await?.id);
    Ok(())
}

fn main() {}
