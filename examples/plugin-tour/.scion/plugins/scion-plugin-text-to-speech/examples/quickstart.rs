//! Quickstart for `scion-plugin-text-to-speech`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_text_to_speech::{NativeFailure, TextToSpeechPlugin};

pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = TextToSpeechPlugin::linked()?;
    let spoken = plugin.speak("Hello from Scion", Some("en-US"), None, None).await?;
    println!("said to the end: {}", spoken.finished);
    Ok(())
}

fn main() {}
