### 12. Live updates over Server-Sent Events

```rust,no_run
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Fintech.resolve(cx);
        let price = cx.use_state(String::from("—"));
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.text("BTC / USD").text_style(TextStyle::label(theme));
            cx.reactive_text(move || price.get())
                .text_style(TextStyle::display(theme).tabular());
            cx.spawn(async move {
                let mut stream = sse(Request::get("https://api.example.com/ticker"));
                while let Some(event) = stream.next().await {
                    match event {
                        Ok(e) => price.set(e.data),
                        Err(e) => {
                            price.set(format!("offline: {}", e.text()));
                            break;
                        }
                    }
                }
            });
        });
    });
}

fn main() {
    run_app(build_app);
}
```
