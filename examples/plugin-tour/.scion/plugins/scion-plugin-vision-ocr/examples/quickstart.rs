//! Quickstart for `scion-plugin-vision-ocr`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_vision_ocr::{NativeFailure, VisionOcrPlugin};

pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = VisionOcrPlugin::linked()?;
    let page = plugin.recognize_text("file:///receipt.jpg", &["en-US"]).await?;
    println!("{}", page.text);
    Ok(())
}

fn main() {}
