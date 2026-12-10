# Editorial Paper

Monochrome, high-contrast, typographic: paper surfaces, ink text, crisp hairlines.
Use for commerce, publishing and portfolios where the product photography is the color.

## Tokens
```rust
let theme = Preset::Editorial.resolve(cx);
```
`theme.surface` (paper) · `theme.surface_elevated` (card) · `theme.stage` (product stage behind
artwork) · `theme.ink` (near black) · `theme.ink_muted`, `theme.ink_secondary` · `theme.hairline`
with `theme.hairline_width` (0.5pt) · `theme.watermark` (oversized monogram) · `theme.accent`
(one ink-adjacent accent, used sparingly).

## Surfaces
- Cards: `card(cx, theme, ..)` = `surface_elevated` + hairline border + `radius_card` (small).
- Product art on `theme.stage` with `.corner_radius(theme.radius_card)`; a `watermark` monogram
  behind it is the signature.
- Dividers: `divider(cx, theme)` between list rows; `divider_labeled` for sections.

## Type
Big: `TextStyle::display(theme)` for one headline per screen, `TextStyle::title(theme)` on
cards, `TextStyle::caption(theme)` in small caps for kickers (`"AUTUMN / WINTER"`). Prices in
`TextStyle::title(theme).tabular()`.

## Motion
Restrained: `Spring::gentle()` for parallax headers (`parallax_scroll_header`),
`Spring::landing()` for toasts, `FeedbackStyle::Compress` on press (the Editorial default).

## Don't
- No colored surfaces; color comes from photos.
- No rounded capsules on primary CTAs; use `theme.radius_card`.
- No drop shadows; hairlines and stage tones separate layers.
