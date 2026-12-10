# Warm Commerce

Cream surfaces, terracotta accent, soft radii: hospitality, food, lifestyle shops.
Use for storefronts, booking and anything that should feel handmade rather than technical.

## Tokens
```rust
let theme = Preset::Warm.resolve(cx);
```
`theme.surface` (cream) · `theme.surface_elevated` (warm white card) · `theme.stage` (product
stage) · `theme.accent` (terracotta), `theme.accent_ink` (text on it) · `theme.accent_soft`
(badges, selected rings) · `theme.star` (ratings amber) · `theme.ink`, `theme.ink_muted` ·
`theme.radius_card` (16pt), `theme.radius_pill` (capsule CTAs).

## Surfaces
- Listings: `listing_card`, `hero_carousel`, `filter_chip_rail`, `price_breakdown_card`,
  `sticky_checkout_bar` (`scion::commerce`) on `surface_elevated`.
- Primary CTA: `button(cx, "Add to bag", ButtonVariant::Primary, theme)` as a capsule.
- Badges: `badge(cx, "NEW", theme.accent_soft, theme.accent)`; ratings with `theme.star`.

## Type
`TextStyle::headline(theme)` on product names, `TextStyle::body(theme)` descriptions,
prices in `TextStyle::title(theme).tabular()`; `sale_price` strikes the old price.

## Motion
`Spring::bouncy()` only on `like_burst` and badge pops; `Spring::landing()` for the checkout
bar; `Spring::sheet()` for the bag sheet.

## Don't
- No cold grays for text; `ink_muted` is warm on purpose.
- No more than one terracotta element per card.
- No square corners on CTAs; this theme is all capsules and 16pt cards.
