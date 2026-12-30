//! Quickstart for `scion-plugin-rating-prompt`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_rating_prompt::{NativeFailure, RatingPromptPlugin};

pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = RatingPromptPlugin::linked()?;
    plugin.request_review().await?;
    Ok(())
}

fn main() {}
