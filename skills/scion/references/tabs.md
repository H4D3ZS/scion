### 6. Bottom tabs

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
