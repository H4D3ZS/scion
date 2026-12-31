### Home screen widgets, Live Activities, the share sheet, Siri (iOS)

Each is a program of its own that iOS starts, made from one Rust struct and a small Swift file that is yours. Only a build with Xcode has it:
`scion open ios`, or `scion ship --stage` with `[ios] team_id`. Any other build says that it leaves it out. Android has none of these here.

```sh
scion add app-group                                              # the folder that the app and the widget share
scion plugin add home-widgets                                    # asks iOS to draw it again
scion open ios --new-extension next-delivery --kind widget       # also: live-activity, share, notification-service
```

The last one writes `src/next_delivery.rs` (what the widget shows), its SwiftUI file in `native/ios/extensions/next-delivery/`, and

```toml
[ios.extensions.next-delivery]
kind = "widget"
app_groups = ["group.com.example.shop"]
state = "src/next_delivery.rs::NextDelivery"
```

Name the file in `src/lib.rs` (`pub mod next_delivery;`), and give the crate `serde`. The struct holds only what Swift reads the same way:
text, numbers, `bool`, `Option`, `Vec`, and structs and plain enums of that file. Then, whenever it changes:

```rust,ignore
use scion::prelude::*;
use scion::sdk::app_group;

/// What the widget shows.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct NextDelivery {
    /// The first line.
    pub title: String,
    /// The second line.
    pub detail: String,
    /// Where a tap leads: a deep link of the app.
    pub link: Option<String>,
}

/// Gives the widget what it shows from now on. `Failure::Unsupported` on Android.
pub fn show_next_delivery(order: u32, when: &str) -> Result<(), Failure> {
    let next = NextDelivery {
        title: format!("Order {order}"),
        detail: format!("Arrives {when}"),
        link: Some(format!("shop://order/{order}")),
    };
    app_group::show("next-delivery", &next)
}
```

- `scion_plugin_home_widgets::HomeWidgetsPlugin::linked()?.reload(Some("next-delivery")).await` has iOS draw it now.
- `app_group::show_timeline` gives what comes later too, each with its time, so that the widget changes without the app.
- A Live Activity: `--kind live-activity` and `scion plugin add live-activities`. What the share sheet brought: `app_group::received()`.
- Siri and Shortcuts need no Swift: `[ios.intents.track]` in `scion.toml` with `title`, `link = "shop://order/{number:int}"` and
  `phrases = ["Track an order in {app}"]`.
