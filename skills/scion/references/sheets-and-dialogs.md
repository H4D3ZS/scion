### 14. Sheets, dialogs and feedback

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Material3.resolve(cx);
        let (filters, confirm, saved) = (cx.use_state(false), cx.use_state(false), cx.use_state(false));
        PageScaffold::new(theme).mount(cx, move |cx| {
            button(cx, "Filters", ButtonVariant::Secondary, theme).on_tap(move || filters.set(true));
            button(cx, "Delete draft", ButtonVariant::Destructive, theme).on_tap(move || confirm.set(true));
            BottomSheet::new(theme).title("Filters").mount(cx, filters, move |cx| {
                toggle_switch(cx, "In stock only", saved, theme);
            });
            alert_dialog(cx, "Delete draft?", "This cannot be undone.", "Delete", confirm, theme, move || {
                saved.set(false);
            });
            status_banner(cx, StatusKind::Info, "Drafts sync when you are online.", theme);
        });
    });
}

fn main() {
    run_app(build_app);
}
```
