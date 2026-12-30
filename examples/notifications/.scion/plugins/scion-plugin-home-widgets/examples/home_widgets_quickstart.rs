//! Quickstart for `scion-plugin-home-widgets`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_home_widgets::{HomeWidgetsPlugin, NativeFailure};

pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = HomeWidgetsPlugin::linked()?;
    println!("on the screen: {}", plugin.installed().await?.names.join(", "));
    plugin.reload(Some("glance")).await
}

fn main() {}
