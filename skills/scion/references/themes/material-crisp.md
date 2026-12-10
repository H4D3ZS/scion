# Material Crisp

Material 3 Expressive from a seed: tonal surfaces, no hairlines, ripple feedback.
Use for Android-first products, utilities and anything that must feel like the OS on Pixel.

## Tokens
```rust
let theme = Preset::Material3.resolve(cx);                 // baseline seed #6750A4
let brand = Theme::material3(MATERIAL3_BASELINE_SEED);     // or your seed, in design-tokens
```
`theme.surface`, `theme.surface_elevated` (tonal lift, no border) · `theme.accent` (primary) ·
`theme.accent_soft` (secondary container) · `theme.chip_bg`, `theme.chip_ink` · `theme.ink`,
`theme.ink_secondary` · `theme.radius_card` (12-16pt) · `theme.radius_pill` (capsules).

## Surfaces
- Elevation is tone, not shadow: `.background(theme.surface_elevated)` with
  `.corner_radius(theme.radius_card)` and no `.border(..)`.
- Buttons: `button(cx, ..., ButtonVariant::Primary, theme)` is a filled tonal capsule;
  `ButtonVariant::Secondary` a tonal container; `ButtonVariant::Ghost` text-only.
- Chips and segments: `chip`, `segmented_control`; selection fills with `theme.accent_soft`.

## Type
`TextStyle::headline(theme)` on screen titles, `TextStyle::label(theme)` on chips and tabs.

## Motion
`FeedbackStyle::Ripple` is the Material default (`Tactile::touch_feedback`); controls use
`Spring::tactile()`; sheets `Spring::sheet()`. Keep stagger at `DEFAULT_STAGGER_MS`.

## Don't
- No hairline borders on cards; tone does the separation.
- No two accents on one screen; the seed derives everything.
- No 1pt dividers inside lists; use `theme.border_muted` only for tables.
