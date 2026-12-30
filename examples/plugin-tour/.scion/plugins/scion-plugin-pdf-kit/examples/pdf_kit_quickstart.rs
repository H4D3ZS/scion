//! Quickstart for `scion-plugin-pdf-kit`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_pdf_kit::{NativeFailure, PdfKitPlugin};

/// Mount the slot with `cx.platform_view_with(plugin.document_view()?, r#"{"path":"/manual.pdf"}"#)`.
pub async fn quickstart() -> Result<(), NativeFailure> {
    let plugin = PdfKitPlugin::linked()?;
    let first = plugin.page_text("/manual.pdf", 0).await?;
    println!("{}", first.text);
    Ok(())
}

fn main() {}
