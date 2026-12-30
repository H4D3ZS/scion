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

### Words stay whole at every type size (rules)

`scion verify` fails on an amount without its end (`value_cut`) and on a word broken inside (`word_broken`). A small phone at
the usual size and a large one at 1.5x are the same problem, so decide by what fits and never by a type size.

- **A row does it by itself.** `.flex_grow(1.0)` on the text is all it needs. Where a word would break, the long text takes more
  lines beside its neighbour, and where the words do not fit beside each other the row wraps. `.flex_wrap(false)` forbids it,
  for a row that is one line by its nature: tabs, the days of a week, the columns of a table. A row with a height is left alone
  too, so give it `.min_height(..)` instead.
- **`.flex_wrap(true)` is for a row of many**, such as chips and tiles: each asks for its whole line first. Add
  `.min_width(Dimension::Px(0.0))` to a growing child and it asks for its longest word only, and equal children stay equal.
- **`Fit` answers it while you build**, for two forms that are not the same nodes:
  `Fit::of(cx.viewport()).in_card(theme).beside(gap, &[a, b])`, with `fit.line(text, style)` and `fit.word(text, style)` for
  the widths. `row_or_column(cx, beside, gap, |cx| ..)` puts two `button(..)`s beside or below each other.
- **The components do it already**: `segmented_control` becomes a group in several lines, `swipe_action_row` keeps the symbols
  and drops the words, `key_value_row`, `select_picker`, `date_picker_row` and `ListRow` put the value below the label,
  `alert_dialog` puts its buttons below each other. Names, roles, state and order stay the same.
- **`link_button(cx, "See all", theme)`** is the action beside a heading. A text with `.min_height(theme.min_hit)` stands at
  the top of its 44 points, beside nothing.
- **Type stops growing only where the place cannot grow**: a day in the seven columns of a month, a figure in a ring, a label
  under its bar. `fixed_place(style, widest, width)` lets it grow until it fills the place. Not for a label, a body text or a
  button.
- A bar's title and `empty_state` grow until their longest word fills the page; `title_that_fits` does it for a title of your own.
- **Wide windows:** `two_columns(cx, theme, |cx| .., |cx| ..)` is two columns where both hold about 28 letters in a line, and one below
  the other everywhere else, so a phone needs no code of its own. `MasterDetail` keeps a list beside what is chosen in it. Both tell
  `Fit` how much room there is; a `cx.dynamic` inside says it again with `in_room`.
- `edge_to_edge(strip, Fit::of(cx.viewport()).margin())` lets a strip that scrolls sideways reach both edges of the window.
- `chevron_forward(cx.viewport())` and `chevron_back(..)` point the way one reads.
- Write a figure of two parts with a space that does not break (`"1h\u{a0}30m"`).
