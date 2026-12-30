//! Quickstart for `scion-plugin-apple-fm`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_apple_fm::{AppleFmPlugin, NativeFailure};

pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = AppleFmPlugin::linked()?;
    if plugin.availability().await?.available {
        println!("{}", plugin.respond("Name three fruits", None).await?.text);
    }
    Ok(())
}

fn main() {}
