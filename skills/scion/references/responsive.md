### 5. Responsive grid that reflows from phone to tablet

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Warm.resolve(cx);
        let columns = cx.responsive("1 column", "2 columns", "3+ columns");
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.text(columns).text_style(TextStyle::caption(theme));
            // `with_min_width` compiles to a CSS-grid auto-fit track: no breakpoint code.
            ResponsiveGrid::with_min_width(160.0).gap(theme.m).mount_items(
                cx,
                &[("Status", "Online"), ("Latency", "42 ms"), ("Uptime", "99.9%")],
                |cx, _, (label, value)| {
                    stat_tile(cx, *label, *value, theme);
                },
            );
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### Responsive & Fluid by Default (rules)

Every screen must adapt and animate without per-screen hand-wiring. `scion check --strict`
enforces the width rule (SCION022) and the orientation rule (SCION023).

- **Never hardcode a fixed width `> 360.0`** (clips on 320–375pt phones). Use flex/`Fill`,
  a `ReadableContainer` / `PageScaffold` `max_width`, or `scion::responsive` helpers
  (`ResponsiveValue::by_width`, `columns_for_min_width`, `column_width`, `fluid_font`).
- **Never lock orientation or set `resizeableActivity="false"`** — it breaks Android 16+
  large-screen compliance. Keep activities resizeable and orientation-agnostic.
- **Reach for the adaptive widgets** instead of manual breakpoints: `AdaptiveScaffold`
  (bottom bar → nav rail → drawer by `WidthClass`), `ListDetailPane` (single column on
  Compact, split pane on Expanded+), `ResponsiveGrid` (auto columns from `min_item_width`),
  and `ReadableContainer` (centers content at a `max_width`, default `680`).
- **Classify with the canonical model**: `WindowSizeClass::from_viewport(&cx.viewport())`
  → `WidthClass` (`Compact <600`, `Medium 600..840`, `Expanded 840..1200`, `Large
  1200..1600`, `ExtraLarge ≥1600`) and `HeightClass` (`Compact <480`, `Medium 480..900`,
  `Expanded ≥900`). Use `fluid_font(base, min, max, &metrics)` so type honors Dynamic Type
  without clipping.
- **Motion is built in**: reactive-visibility overlays (`Toast`, `Dialog`, `BottomSheet`)
  already animate via a calibrated `Spring` transition, and `ListDetailPane` carries a
  `.layout_transition` by default. For nodes that actually mount/unmount — list add/remove,
  FLIP reorder, dynamically shown cards — reach for the `scion::motion` presets directly:
  `.entering(scion::motion::Preset::FadeInUp(16.0))` (the prelude's `Preset` is the theme one),
  `.exiting(scion::motion::Preset::FadeOutDown(24.0))`,
  `.layout_transition(SpringConfig::snappy())`, with a `.tag(..)` of its own on each list
  item. All of it collapses automatically under OS Reduce Motion. See "Motion" above.
