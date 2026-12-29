### 15. Native SDK view inside a Scion screen (`PlatformView`)

```rust
use scion::prelude::*;

// Register once at startup, per platform (any UIView / android.view.View):
// scion_ios::register_platform_view_with("map", PlatformViewHandlers { create, update, unmount })
// scion_android::register_platform_view_with("map", PlatformViewHandlers { .. })
pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Material3.resolve(cx);
        Column::new(cx, move |cx| {
            cx.text("Store map").text_style(TextStyle::title(theme));
            // Typed params travel as a JSON string; a changed string emits `UpdatePlatformView`.
            cx.platform_view_with("map", r#"{"lat":14.59,"lng":120.98,"zoom":12}"#)
                .height(Dimension::Px(240.0))
                .width(Dimension::Percent(100.0))
                .corner_radius(theme.radius_card)
                // The map pans itself; Scion's scroll views must not steal the gesture.
                .gesture_ownership(GestureOwnership::HostFirst)
                .test_id("store.map")
                .on_dispose(|| {});
        })
        .gap(theme.m);
    });
}

fn main() {
    run_app(build_app);
}
```

Scion owns the frame, clip, z-order and visibility of the slot (`rt.platform_view_state(id)`);
the host owns the view inside it. `GestureOwnership::ScionFirst` (default) lets Scion scroll
views and pressables win; `HostFirst` gives the native view the touch sequence.
