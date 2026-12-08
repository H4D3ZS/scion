//! `hello-lippie` — Reference Project Scion demo application.
//!
//! 100% Safe Rust, zero Swift/Obj-C/Kotlin/Java files, zero Xcode/Gradle projects.
//! Demonstrates:
//! - Reactive counter driven by a `Copy` `Signal<i32>` and native button taps
//! - Native two-way `TextInput` bound to `Signal<String>`
//! - Responsive `AutoGrid` cards reflowing automatically from 1 column (`375pt`)
//!   to multi-column (`834pt+`)

#![deny(unsafe_code)]

use scion_ui::prelude::*;

/// Handles to key `hello-lippie` UI nodes for tests and inspection.
pub struct HelloLippieHandles {
    /// Reactive greeting + counter label.
    pub counter_label: NodeId,
    /// Primary increment button.
    pub increment_button: NodeId,
    /// Reset button.
    pub reset_button: NodeId,
    /// Two-way text input node.
    pub name_input: NodeId,
    /// Responsive AutoGrid card nodes.
    pub cards: Vec<NodeId>,
}

/// Constructs the `hello-lippie` interface in `rt`.
pub fn build_hello_lippie(rt: &mut Runtime) -> HelloLippieHandles {
    let count = rt.create_signal(0i32);
    let name = rt.create_signal(String::from("Lippie"));

    let mut counter_label = NodeId::default();
    let mut increment_button = NodeId::default();
    let mut reset_button = NodeId::default();
    let mut name_input = NodeId::default();
    let mut cards = Vec::new();

    const BG_SCREEN: u32 = 0xF6F7_FBFF;
    const TEXT_PRIMARY: u32 = 0x1118_27FF;
    const TEXT_MUTED: u32 = 0x4B55_63FF;
    const ACCENT_BLUE: u32 = 0x2563_EBFF;
    const SURFACE_CARD: u32 = 0xFFFF_FFFF;
    const BORDER_SOFT: u32 = 0xE5E7_EBFF;
    const RESET_BG: u32 = 0xE5E7_EBFF;

    let card_specs = [
        ("Flat Arena", "SlotMap<NodeId, UiNode> with generational FFI handles."),
        ("Copy Signals", "Fine-grained dependency tracking with zero Rc::clone."),
        ("Taffy 0.16.1", "Single geometry authority with DPI pixel snapping."),
        ("Native Views", "Direct OS views on iOS & Android — zero transpilation."),
    ];

    rt.build(|cx| {
        cx.screen(|cx| {
            cx.scroll_view(ScrollAxis::Vertical, |cx| {
                cx.vstack(|cx| {
                    cx.text("Hello Lippie")
                        .tag("title")
                        .font_size(30.0)
                        .font_weight(700)
                        .text_color(TEXT_PRIMARY);

                    counter_label = cx
                        .reactive_text(move || {
                            let who = name.get();
                            let display = if who.trim().is_empty() {
                                "Lippie".to_string()
                            } else {
                                who
                            };
                            format!("Welcome, {display}! Taps: {}", count.get())
                        })
                        .tag("counter_label")
                        .font_size(18.0)
                        .font_weight(500)
                        .text_color(TEXT_MUTED)
                        .id();

                    name_input = cx
                        .text_input(name)
                        .tag("name_input")
                        .placeholder("Enter your name...")
                        .font_size(16.0)
                        .text_color(TEXT_PRIMARY)
                        .background(SURFACE_CARD)
                        .corner_radius(10.0)
                        .border(1.0, BORDER_SOFT)
                        .height(Dimension::Px(46.0))
                        .id();

                    cx.hstack(|cx| {
                        increment_button = cx
                            .button("Increment (+1)")
                            .tag("increment_button")
                            .font_size(17.0)
                            .font_weight(600)
                            .text_color(0xFFFF_FFFF)
                            .background(ACCENT_BLUE)
                            .corner_radius(12.0)
                            .height(Dimension::Px(50.0))
                            .flex_grow(1.0)
                            .on_tap(move || count.update(|c| *c += 1))
                            .id();

                        reset_button = cx
                            .button("Reset")
                            .tag("reset_button")
                            .font_size(16.0)
                            .font_weight(600)
                            .text_color(TEXT_PRIMARY)
                            .background(RESET_BG)
                            .corner_radius(12.0)
                            .height(Dimension::Px(50.0))
                            .width(Dimension::Px(96.0))
                            .on_tap(move || count.set(0))
                            .id();
                    })
                    .gap(12.0);

                    cx.auto_grid(180.0, |cx| {
                        for (idx, (heading, body)) in card_specs.iter().enumerate() {
                            let card_id = cx
                                .vstack(|cx| {
                                    cx.text(*heading)
                                        .font_size(17.0)
                                        .font_weight(700)
                                        .text_color(TEXT_PRIMARY);
                                    cx.text(*body)
                                        .font_size(14.0)
                                        .font_weight(400)
                                        .text_color(TEXT_MUTED);
                                })
                                .tag(format!("card_{idx}"))
                                .padding_all(14.0)
                                .gap(6.0)
                                .min_height(Dimension::Px(104.0))
                                .background(SURFACE_CARD)
                                .corner_radius(14.0)
                                .border(1.0, BORDER_SOFT)
                                .id();
                            cards.push(card_id);
                        }
                    })
                    .tag("feature_grid")
                    .gap(12.0)
                    .width(Dimension::Percent(100.0));
                })
                .padding_all(20.0)
                .gap(16.0)
                .width(Dimension::Percent(100.0));
            })
            .width(Dimension::Percent(100.0))
            .flex_grow(1.0);
        })
        .background(BG_SCREEN)
        .avoid_keyboard(KeyboardBehavior::PadBottom);
    });

    HelloLippieHandles {
        counter_label,
        increment_button,
        reset_button,
        name_input,
        cards,
    }
}

scion_ui::android_entry!(build_hello_lippie);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_lippie_counter_text_input_and_responsive_grid() {
        let phone = Viewport {
            width: 375.0,
            height: 812.0,
            scale_factor: 3.0,
            font_scale: 1.0,
            dark_mode: false,
            safe_insets: Insets {
                top: 47.0,
                bottom: 34.0,
                left: 0.0,
                right: 0.0,
            },
            keyboard_height: 0.0,
        };
        let mut rt = Runtime::with_viewport(phone);
        let handles = build_hello_lippie(&mut rt);

        let mount_ops = rt.flush_mutations();
        let mut layout = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();
        let _ = layout.compute(&mut rt, &mut measurer);

        // Phone (375pt): 4 cards stack in 1 column.
        let c0_phone = layout.frame(handles.cards[0]).unwrap();
        let c1_phone = layout.frame(handles.cards[1]).unwrap();
        assert_eq!(c0_phone.x, c1_phone.x);
        assert!(c1_phone.y > c0_phone.y);

        // Tap Increment twice and verify reactive text delta.
        let tap_handler = mount_ops
            .iter()
            .find_map(|op| match op {
                MutationOp::BindEvent {
                    id,
                    event: EventKind::Tap,
                    handler_id,
                } if *id == handles.increment_button => Some(*handler_id),
                _ => None,
            })
            .expect("increment tap handler");
        assert!(rt.dispatch_event(tap_handler, EventPayload::Click));
        assert!(rt.dispatch_event(tap_handler, EventPayload::Click));

        let diff = rt.flush_mutations();
        assert!(diff.contains(&MutationOp::SetText {
            id: handles.counter_label,
            text: "Welcome, Lippie! Taps: 2".to_string(),
        }));

        // Update name via TextInput event.
        let text_handler = mount_ops
            .iter()
            .find_map(|op| match op {
                MutationOp::BindEvent {
                    id,
                    event: EventKind::TextChanged,
                    handler_id,
                } if *id == handles.name_input => Some(*handler_id),
                _ => None,
            })
            .expect("name input handler");
        assert!(rt.dispatch_event(text_handler, EventPayload::Text("Scion".to_string())));
        let diff2 = rt.flush_mutations();
        assert!(diff2.contains(&MutationOp::SetText {
            id: handles.counter_label,
            text: "Welcome, Scion! Taps: 2".to_string(),
        }));

        // Tablet (834pt): AutoGrid reflows into multiple columns on row 0.
        rt.set_viewport(Viewport {
            width: 834.0,
            height: 1194.0,
            ..phone
        });
        let _ = layout.compute(&mut rt, &mut measurer);
        let c0_tab = layout.frame(handles.cards[0]).unwrap();
        let c1_tab = layout.frame(handles.cards[1]).unwrap();
        assert_eq!(c0_tab.y, c1_tab.y);
        assert!(c1_tab.x > c0_tab.x);
    }
}
