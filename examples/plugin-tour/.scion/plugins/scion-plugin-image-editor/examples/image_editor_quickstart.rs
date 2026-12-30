//! Quickstart for `scion-plugin-image-editor`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_image_editor::{ImageEditorPlugin, NativeFailure};

pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = ImageEditorPlugin::linked()?;
    let small = plugin.resize("/photo.jpg", 640, 480).await?;
    let gray = plugin.apply_filter(&small.path, "grayscale", 1.0).await?;
    println!("{}", gray.path);
    Ok(())
}

fn main() {}
