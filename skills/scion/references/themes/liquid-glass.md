# Liquid Glass

iOS 26 glass over content: translucent chrome, true-black stage, one luminous accent.
Use for media, maps, players and any screen where content sits behind the controls.

## Tokens
```rust
let theme = Preset::Midnight.resolve(cx);          // true-black OLED surfaces, glass-ready inks
let brand = theme.with_accent(0x5AC8FAFF);          // only in design-tokens: one cool accent
```
`theme.surface` (black stage) · `theme.surface_elevated` (card over glass) · `theme.ink`,
`theme.ink_secondary` · `theme.accent`, `theme.accent_ink` · `theme.hairline` (0.5pt edge) ·
`theme.scrim` (behind sheets) · `theme.radius_card` (28pt feels right over photos).

## Surfaces
- Docks and bars: `cx.hstack(..).glass()` (`NativeChrome`), or `.glass_blur(GlassBlur::Clear)`
  over photos and video, `GlassBlur::Thick` under dense text.
- Content cards: `card(cx, theme, ..)` keeps `theme.surface_elevated`; never glass on glass.
- Live surfaces: `.shader(Shader::aurora_from(&theme))` behind a hero, `specular_foil_from`
  for a premium badge; standard widgets stay native views on top.

## Type
`TextStyle::display(theme)` for one hero line, `TextStyle::body(theme)` elsewhere,
`.tabular()` on counters. Text over glass uses `theme.ink`; never lower the alpha.

## Motion
`Spring::sheet()` for sheets (`BottomSheet` has it), `Spring::landing()` for toasts, `Tactile`
bloom feedback (`FeedbackStyle::Bloom` is the Midnight default).

## Don't
- No hex literals in screens (SCION009); the accent lives in `design-tokens`.
- No opaque backgrounds on chrome; glass needs content behind it.
- No `GlassBlur::Clear` under body text (contrast fails on bright photos).
