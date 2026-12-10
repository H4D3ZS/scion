# High-Contrast Utility

Neutral zinc, 1px borders, 6-8pt radii, no decoration: shadcn-style clarity.
Use for forms, settings, admin and any screen that must pass a WCAG AA audit on day one.

## Tokens
```rust
let theme = Preset::Shadcn.resolve(cx);
```
`theme.surface` · `theme.surface_elevated` · `theme.ink` (zinc 950 / 50) · `theme.ink_secondary`
(zinc 500) · `theme.hairline` (1px border, `theme.hairline_width`) · `theme.accent` (ink-dark
primary) · `theme.danger` · `theme.min_hit` (44pt) · `theme.radius_card` (6-8pt).

## Surfaces
- Forms: `form_field`, `text_field`, `password_field`, `select_picker`, `toggle_switch`,
  `checkbox`, `radio_group`; every control at `.min_height(theme.min_hit)`.
- Grouping: `card(cx, theme, ..)` with its 1px hairline; `divider(cx, theme)` between rows.
- Feedback: `status_banner(cx, StatusKind::Info, ..)`, `alert_dialog` for destructive confirms.

## Contrast
`contrast_ratio(theme.ink, theme.surface)` ≥ 7:1 and `ink_secondary` ≥ 4.5:1 in both modes.
`scion verify` enforces 4.5:1 (3:1 for large text) as a floor finding: use only `ink*` on
`surface*`, never a custom text tint.

## Type
`TextStyle::title(theme)` for section heads, `TextStyle::body(theme)` for everything else,
`TextStyle::caption(theme)` for helper text under fields.

## Motion
Minimal: `Spring::tactile()` on switches and segments, `Spring::landing()` on banners.

## Don't
- No tonal elevation or shadows; the border is the edge.
- No accent-colored body text.
- No icon-only buttons without `.a11y_label(..)`.
