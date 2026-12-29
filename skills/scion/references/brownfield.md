### 16. Embedding a Scion screen in an existing app (brownfield)

```rust
use scion::prelude::*;
use scion::brownfield::{emit_event, host_props, register_screen};

// Called from the Rust library the host app links. Props come in as JSON, events go out typed.
pub fn register() {
    register_screen("checkout", |rt| {
        rt.build(|cx| {
            let theme = Preset::Material3.resolve(cx);
            let props: serde_json::Value = serde_json::from_str(&host_props()).unwrap_or_default();
            let order_id = props["order_id"].as_str().unwrap_or("").to_string();
            Column::new(cx, move |cx| {
                cx.text(format!("Order {order_id}")).text_style(TextStyle::title(theme));
                let paid_id = order_id.clone();
                button(cx, "Pay", ButtonVariant::Primary, theme)
                    .test_id("checkout.pay")
                    .on_tap(move || emit_event("paid", format!(r#"{{"order_id":"{paid_id}"}}"#)));
            })
            .gap(theme.m);
        });
    });
}

fn main() {
    register();
}
```

Host side: iOS `ScionViewController` via `scion_embed_view_controller("checkout", props_json)`
with `scion_embed_set_event_sink` / `scion_embed_set_crash_sink`; Android
`ScionFragment.newInstance("checkout", propsJson)` with `setEventListener` and
`ScionHost.setCrashListener`. One Scion runtime per process is the Day-1 limit.

On Android the host app's own backup rules decide what a new phone gets. Leave out `scion_secure.xml` and
`scion_permissions.xml` (`<exclude domain="sharedpref" ../>`) in both `android:fullBackupContent` and
`android:dataExtractionRules`: the secrets cannot be decrypted there. Apps that Scion packages have these rules.

`.test_id("checkout.pay")` becomes `accessibilityIdentifier` (XCUITest), the Android view tag
and `resource-id` (`<package>:id/checkout.pay`, Espresso / UIAutomator / Appium) and
`data-testid` on the web. It never replaces the spoken `.a11y_label`. Every FFI entry runs
behind a panic firewall: a Rust panic becomes a structured `CrashReport` for the host instead
of a process abort, and `scion build --release --platform ios|android` writes the matching
dSYM / unstripped `.so` under `dist/symbols/`.
