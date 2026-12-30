//! Quickstart for `scion-plugin-passkeys`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_passkeys::{NativeFailure, PasskeysPlugin, json};

pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = PasskeysPlugin::linked()?;
    let options = json!({ "rpId": "example.com", "challenge": "c2VydmVyIGNoYWxsZW5nZQ" });
    let signed = plugin.authenticate(&options).await?;
    println!("{}", signed.credential);
    Ok(())
}

fn main() {}
