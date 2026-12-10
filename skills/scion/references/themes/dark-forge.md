# Dark Forge

Dense dark tooling: charcoal surfaces, amber or green accent, tabular everything.
Use for dashboards, trading, ops consoles and developer tools.

## Tokens
```rust
let theme = Preset::Fintech.dark().with_accent(0xF5A524FF); // in design-tokens only
// or follow the OS: Preset::Fintech.resolve(cx)
```
`theme.surface` (charcoal) · `theme.surface_elevated` (panel) · `theme.ink`,
`theme.ink_secondary` · `theme.accent` (amber) · `theme.success`, `theme.warning`,
`theme.danger` (semantic, AA-legible on both surfaces) · `theme.hairline`, `theme.border_muted`
(table rules) · `theme.popover` (menus, command palette).

## Surfaces
- Panels: `metric_card`, `data_list_card`, `key_value_row`, `activity_ledger_row`
  (`scion::dashboard`) on `surface_elevated`.
- Tables: `data_table(cx, columns, rows, theme)` with `theme.border_muted` rules.
- Commands: `command_palette` on `theme.popover`; `status_pill(cx, "Live", Tone::Success, theme)` for states.

## Type
`TextStyle::label(theme)` for column heads, `TextStyle::body(theme).tabular()` for every
number, `TextStyle::caption(theme)` for timestamps. Trend: `theme.success` / `theme.danger`.

## Motion
`animated_counter` for live values, `sparkline_points` paths redrawn natively,
`Spring::tactile()` on segments. Reduced motion collapses all of it.

## Don't
- No pure black (`0x000000FF`) panels; use the preset's charcoal.
- No red/green as the only signal; pair with a glyph or label.
- No hex literals in screens; the accent is set once in `design-tokens`.
