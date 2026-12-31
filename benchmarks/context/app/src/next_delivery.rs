//! What the widget `next-delivery` shows. Scion makes the Swift type from this one, so it has only what Swift reads the
//! same way: text, numbers, bool, `Option`, `Vec`, and structs and plain enums of this file.

use scion::prelude::Failure;
use serde::Serialize;

/// What it shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct NextDelivery {
    /// The first line.
    pub title: String,
    /// The second line.
    pub detail: String,
    /// Where a tap leads: a deep link of the app.
    pub link: Option<String>,
}

/// Gives the widget what it shows from now on, and has iOS draw it.
///
/// # Errors
/// Where there is no widget: on Android, and in a build without Xcode.
pub async fn show_next_delivery(order: u32, when: &str) -> Result<(), Failure> {
    let next = NextDelivery {
        title: format!("Order {order}"),
        detail: format!("Arrives {when}"),
        link: Some(format!("shop://order/{order}")),
    };
    scion::sdk::app_group::show("next-delivery", &next)?;
    scion_plugin_home_widgets::HomeWidgetsPlugin::linked()?.reload(Some("next-delivery")).await?;
    Ok(())
}
