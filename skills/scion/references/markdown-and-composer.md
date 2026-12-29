### Streaming Markdown, Collapsible Diffs, Composer & Platform Bridges

```rust
use scion::prelude::*;

pub fn render_reply(rt: &mut Runtime) {
    let draft = rt.create_signal(String::new());
    let model = rt.create_signal(0usize);
    let voice = rt.create_signal(false);
    let streaming = rt.create_signal(false);
    rt.build(move |cx| {
        let theme = Preset::Shadcn.resolve(cx);
        let hunks = parse_diff_hunks("@@ -1,1 +1,1 @@\n-old\n+new\n");
        cx.screen(move |cx| {
            markdown_view(cx, "Tap a link, or ~~skip it~~.", theme, |_| {});
            diff_view(cx, "src/lib.rs", &hunks, theme);
            composer_dock(
                cx,
                ComposerConfig {
                    draft,
                    models: vec!["Claude Sonnet".into(), "GPT-5 Codex".into()],
                    active_model: model,
                    voice_active: voice,
                    is_streaming: streaming,
                    placeholder: "Message agent...".into(),
                    on_send: Box::new(|_| {}),
                    on_stop: Box::new(|| {}),
                    on_voice_toggle: Box::new(move || voice.update(|v| *v = !*v)),
                },
                theme,
            );
        });
    });
}

fn main() {
    render_reply(&mut Runtime::new());
}
```

- `scion_ui::markdown`: `parse_markdown` / `markdown_view` (`pulldown-cmark`, GFM tables, strict double-tilde strikethrough only so single `~` prose like `"~15 MB"` never breaks, copyable code blocks) and collapsible `diff_view`.
- `scion_ui::composer`: keyboard-aware `composer_dock` with model selector pills, voice trigger, and Send/Stop toggle.
- `scion_net::reconnect`: `ReconnectingWebSocket` and `ReconnectingSse` with exponential backoff, auth headers, `Last-Event-ID`, and `pause()`/`resume()` lifecycle hooks.
- `scion_platform`: `secure::FileFallbackStorage` (host tests), `qr::QR_SCANNER_SLOT` + pure-Rust `qr::decode_qr_luma` (`rqrr`, zero MLKit/Play Services), `browser::open_in_app` (`SFSafariViewController` on iOS; Android opens the default browser), and `speech::open` (dictation: **not implemented** on iOS or Android; starting it returns an unavailable error).
