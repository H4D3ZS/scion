### 6. Bottom tabs

An app made by `scion new` has its tabs already, in `crates/app-shell`. **`scion new feature wishlist` adds one**: a crate with
a screen and its test in `crates/features/wishlist`, and the tab in `TABS`. `scion new screen <name> --feature <feature>` adds a
screen without a tab: give it a variant of `AppRoute` and `router.push` it. The bar below is for an app without a router.

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Social.resolve(cx);
        let tab = cx.use_state(0usize);
        PageScaffold::new(theme).mount_with_footer(
            cx,
            move |cx| {
                // Every tab stays mounted; hide the inactive ones so state survives switches.
                for (i, title) in ["Home", "Search", "Profile"].into_iter().enumerate() {
                    cx.vstack(move |cx| {
                        app_bar(cx, title, theme);
                        cx.text(format!("{title} content")).text_style(TextStyle::body(theme));
                    })
                    .gap(theme.m)
                    .width(Dimension::Percent(100.0))
                    .reactive(move |patch| patch.set_hidden(tab.get() != i));
                }
            },
            move |cx| {
                tab_dock(
                    cx,
                    &[("house", "Home"), ("magnifyingglass", "Search"), ("person", "Profile")],
                    theme,
                    move |i| tab.get() == i,
                    move |i| tab.set(i),
                );
            },
        );
    });
}

fn main() {
    run_app(build_app);
}
```
