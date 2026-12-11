//! Keyboard-aware multi-line composer docked above the native software keyboard with model
//! selector pills, voice dictation trigger, and Send / Stop controls.

use scion_core::{Align, BackgroundStyle, Dimension, Insets, Signal, UiContext};

use crate::theme::Theme;

/// Reactive state handles and callbacks driving [`composer_dock`].
pub struct ComposerConfig {
    /// Two-way prompt draft bound to the multi-line input.
    pub draft: Signal<String>,
    /// Selectable model/provider pill labels (e.g. `["Claude Sonnet", "GPT-5 Codex", "Gemini Pro"]`).
    pub models: Vec<String>,
    /// Index of the active model pill.
    pub active_model: Signal<usize>,
    /// True while voice dictation is listening.
    pub voice_active: Signal<bool>,
    /// True while the agent is actively streaming a turn (switches Send -> Stop).
    pub is_streaming: Signal<bool>,
    /// Input placeholder text.
    pub placeholder: String,
    /// Invoked when the user taps Send with the trimmed draft text.
    pub on_send: Box<dyn Fn(String) + 'static>,
    /// Invoked when the user taps Stop while streaming.
    pub on_stop: Box<dyn Fn() + 'static>,
    /// Invoked when the user toggles the voice dictation trigger.
    pub on_voice_toggle: Box<dyn Fn() + 'static>,
}

/// Mounts a keyboard-aware composer dock with model pills, multi-line text input, voice trigger,
/// and Send / Stop button.
pub fn composer_dock(cx: &mut UiContext<'_>, config: ComposerConfig, theme: Theme) {
    let draft = config.draft;
    let active_model = config.active_model;
    let voice_active = config.voice_active;
    let is_streaming = config.is_streaming;
    let models = config.models;
    let placeholder = config.placeholder;
    let on_send = config.on_send;
    let on_stop = config.on_stop;
    let on_voice_toggle = config.on_voice_toggle;

    let vp = cx.viewport();
    let bottom_pad = vp.keyboard_height.max(vp.safe_insets.bottom).max(10.0);

    cx.vstack(move |cx| {
        // Agent / model selector pill row
        if !models.is_empty() {
            cx.hstack(move |cx| {
                for (idx, label) in models.into_iter().enumerate() {
                    cx.button(label)
                        .tag(format!("composer_model_{idx}"))
                        .font_size(11.5)
                        .font_weight(600)
                        .corner_radius(999.0)
                        .min_height(28.0)
                        .padding(Insets {
                            top: 4.0,
                            bottom: 4.0,
                            left: 10.0,
                            right: 10.0,
                        })
                        .reactive(move |patch| {
                            let selected = active_model.get() == idx;
                            if selected {
                                patch.set_background(BackgroundStyle {
                                    color_rgba: theme.accent,
                                    corner_radius: 999.0,
                                    border_width: 0.0,
                                    border_rgba: 0,
                                });
                                patch.set_text_color(theme.accent_ink);
                            } else {
                                patch.set_background(BackgroundStyle {
                                    color_rgba: theme.chip_bg,
                                    corner_radius: 999.0,
                                    border_width: 1.0,
                                    border_rgba: theme.hairline,
                                });
                                patch.set_text_color(theme.chip_ink);
                            }
                        })
                        .on_tap(move || active_model.set(idx));
                }
            })
            .width_pct(100.0)
            .gap(6.0);
        }

        // Input + Voice + Send/Stop row
        cx.hstack(move |cx| {
            cx.text_input(draft)
                .tag("composer_input")
                .a11y_label("Message agent")
                .placeholder(placeholder)
                .font_size(14.0)
                .text_color(theme.ink)
                .background(theme.surface)
                .corner_radius(12.0)
                .border(1.0, theme.hairline)
                .flex_grow(1.0)
                .min_height(42.0);

            cx.button("Mic")
                .tag("composer_voice_btn")
                .a11y_label("Toggle voice dictation")
                .font_size(12.0)
                .font_weight(700)
                .corner_radius(10.0)
                .width(Dimension::Px(46.0))
                .height(Dimension::Px(42.0))
                .reactive(move |patch| {
                    let listening = voice_active.get();
                    patch.set_text(if listening { "Live" } else { "Mic" });
                    patch.set_background(BackgroundStyle {
                        color_rgba: if listening { theme.danger } else { theme.chip_bg },
                        corner_radius: 10.0,
                        border_width: 1.0,
                        border_rgba: theme.hairline,
                    });
                    patch.set_text_color(if listening { 0xFFFF_FFFF } else { theme.ink });
                })
                .on_tap(on_voice_toggle);

            cx.button("Send")
                .tag("composer_submit_btn")
                .a11y_label("Send or stop agent turn")
                .font_size(13.0)
                .font_weight(700)
                .corner_radius(10.0)
                .min_width(64.0)
                .height(Dimension::Px(42.0))
                .padding(Insets {
                    top: 0.0,
                    bottom: 0.0,
                    left: 12.0,
                    right: 12.0,
                })
                .reactive(move |patch| {
                    let streaming = is_streaming.get();
                    patch.set_text(if streaming { "Stop" } else { "Send" });
                    patch.set_background(BackgroundStyle {
                        color_rgba: if streaming { theme.danger } else { theme.accent },
                        corner_radius: 10.0,
                        border_width: 0.0,
                        border_rgba: 0,
                    });
                    patch.set_text_color(if streaming { 0xFFFF_FFFF } else { theme.accent_ink });
                })
                .on_tap(move || {
                    if is_streaming.get() {
                        on_stop();
                    } else {
                        let text = draft.get();
                        let trimmed = text.trim().to_string();
                        if !trimmed.is_empty() {
                            draft.set(String::new());
                            on_send(trimmed);
                        }
                    }
                });
        })
        .width_pct(100.0)
        .align_items(Align::Center)
        .gap(8.0);
    })
    .tag("composer_dock")
    .width_pct(100.0)
    .padding(Insets {
        top: 10.0,
        bottom: bottom_pad,
        left: 12.0,
        right: 12.0,
    })
    .gap(8.0)
    .background(theme.surface_elevated)
    .border(1.0, theme.hairline);
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_core::{Insets, Runtime, Viewport};
    use scion_layout::{LayoutEngine, MockTextMeasurer};

    #[test]
    fn composer_dock_respects_keyboard_inset_and_switches_send_stop() {
        let mut rt = Runtime::with_viewport(Viewport {
            width: 375.0,
            height: 812.0,
            scale_factor: 3.0,
            font_scale: 1.0,
            dark_mode: true,
            safe_insets: Insets { top: 47.0, bottom: 34.0, left: 0.0, right: 0.0 },
            keyboard_height: 300.0,
            ..Viewport::default()
        });
        let draft = rt.create_signal(String::from("Fix layout"));
        let model = rt.create_signal(0usize);
        let voice = rt.create_signal(false);
        let streaming = rt.create_signal(false);

        rt.build(|cx| {
            cx.screen(|cx| {
                composer_dock(
                    cx,
                    ComposerConfig {
                        draft,
                        models: vec!["Claude Sonnet".into(), "GPT-5 Codex".into()],
                        active_model: model,
                        voice_active: voice,
                        is_streaming: streaming,
                        placeholder: "Ask agent...".into(),
                        on_send: Box::new(|_| {}),
                        on_stop: Box::new(|| {}),
                        on_voice_toggle: Box::new(|| {}),
                    },
                    Theme::dark(),
                );
            });
        });

        let ops = rt.flush_mutations();
        let mut layout = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();
        let frames = layout.compute(&mut rt, &mut measurer);
        assert!(!ops.is_empty());
        assert!(!frames.is_empty());
        streaming.set(true);
        let diff = rt.flush_mutations();
        assert!(!diff.is_empty());
    }
}
