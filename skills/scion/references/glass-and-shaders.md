### 9. Glass and live shader surfaces

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Midnight.resolve(cx);
        PageScaffold::new(theme).mount(cx, move |cx| {
            // A GPU shader (Metal / AGSL) behind native text; standard widgets stay native views.
            cx.vstack(move |cx| {
                cx.text("Aurora").text_style(TextStyle::display(theme));
                cx.hstack(|cx| {
                    cx.text("Frosted glass").text_style(TextStyle::body(theme));
                })
                .padding(Theme::inset(theme.m))
                .corner_radius(theme.radius_card)
                .glass_blur(GlassBlur::Clear);
            })
            .padding(Theme::inset(theme.xl))
            .corner_radius(28.0)
            .shader(Shader::aurora_from(&theme));
        });
    });
}

fn main() {
    run_app(build_app);
}
```
