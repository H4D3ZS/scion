//! Quickstart for `scion-plugin-device-power`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_device_power::{DevicePowerPlugin, NativeFailure};

pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = DevicePowerPlugin::linked()?;
    let battery = plugin.battery_state().await?;
    println!("{:?}, charging: {}", battery.level, battery.charging);
    Ok(())
}

fn main() {}
