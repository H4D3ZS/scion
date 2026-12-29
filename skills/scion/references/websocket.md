### 13. WebSocket chat

```rust,no_run
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Social.resolve(cx);
        let log = cx.use_state(Vec::<String>::new());
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.reactive_text(move || log.with(|lines| lines.join("\n")))
                .text_style(TextStyle::body(theme));
            cx.spawn(async move {
                let mut socket = match ws::connect("wss://chat.example.com/room/1") {
                    Ok(socket) => socket,
                    Err(e) => return log.update(|l| l.push(format!("cannot connect: {}", e.text()))),
                };
                socket.send_text("hello");
                while let Some(msg) = socket.next().await {
                    match msg {
                        Ok(ws::Message::Text(text)) => log.update(|l| l.push(text)),
                        Ok(ws::Message::Binary(_)) => {}
                        Err(e) => {
                            log.update(|l| l.push(format!("closed: {}", e.text())));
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
