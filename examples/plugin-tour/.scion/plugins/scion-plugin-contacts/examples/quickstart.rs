//! Quickstart for `scion-plugin-contacts`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_contacts::{ContactsPlugin, NativeFailure};

pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = ContactsPlugin::linked()?;
    println!("{:?}", plugin.request_contacts().await?);
    let found = plugin.search_contacts("Ada").await?;
    println!("{} people", found.contacts.len());
    Ok(())
}

fn main() {}
