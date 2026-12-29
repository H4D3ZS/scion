### 8. Theme tokens and dark mode

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        // Seven curated, contrast-checked systems; `resolve` follows the OS dark mode.
        let theme = Preset::Midnight.resolve(cx);
        // A second system for one accent action. Custom brand seeds (`Theme::material3(seed)`)
        // belong in a `theme.rs` module: screens may not contain raw color literals.
        let brand = Preset::Material3.resolve(cx);
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.text("Account").text_style(TextStyle::headline(theme));
            card(cx, theme, move |cx| {
                cx.text("Balance").text_style(TextStyle::label(theme));
                cx.text("$1,204.50").text_style(TextStyle::display(theme).tabular());
            });
            cx.vstack(move |cx| {
                cx.text("Danger zone").text_style(TextStyle::title(theme).color(theme.danger));
                button(cx, "Delete account", ButtonVariant::Destructive, theme);
            })
            .padding(Theme::inset(theme.m))
            .background(theme.surface_elevated)
            .corner_radius(theme.radius_card)
            .border(theme.hairline_width, theme.hairline)
            .gap(theme.s);
            button(cx, "Brand action", ButtonVariant::Primary, brand);
        });
    });
}

fn main() {
    run_app(build_app);
}
```

Icons are SF Symbols names on every platform: iOS draws the system symbol, Android and the web a bundled
drawing of the names in `scion_core::SYMBOL_NAMES`. `scion check` flags a name only iOS can draw (SCION025).

```rust
# use scion::prelude::*;
# Runtime::new().build(|cx| {
# let theme = Preset::Midnight.resolve(cx);
Icon::system("heart.fill", 20.0, theme.accent).mount(cx);
# });
```
