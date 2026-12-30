//! `hello-lippie` — Reference Project Scion demo application.
//!
//! 100% Safe Rust, zero Swift/Obj-C/Kotlin/Java files, zero Xcode/Gradle projects.
//! Demonstrates:
//! - Reactive counter driven by a `Store<CounterBloc>` and native button taps
//! - Native two-way `TextInput` bound to `Signal<String>`
//! - Zero-boilerplate responsive layout (`readable_container`, `fluid_font`, `adaptive_stack`,
//!   and `AutoGrid`) adapting smoothly from `320pt` Split View through `852×393` landscape
//!   and `1024×1366` tablets

#![deny(unsafe_code)]

use scion_ui::prelude::*;

/// Tap counter business logic.
pub struct CounterBloc;

/// Events handled by [`CounterBloc`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CounterEvent {
    /// Adds one.
    Increment,
    /// Returns to zero.
    Reset,
}

impl Bloc for CounterBloc {
    type State = i32;
    type Event = CounterEvent;

    fn reduce(taps: &mut i32, event: CounterEvent) -> Effect<CounterEvent> {
        *taps = match event {
            CounterEvent::Increment => taps.saturating_add(1),
            CounterEvent::Reset => 0,
        };
        Effect::none()
    }
}

/// Handles to key `hello-lippie` UI nodes for tests and inspection.
pub struct HelloLippieHandles {
    /// Reactive greeting + counter label.
    pub counter_label: NodeId,
    /// Primary increment button.
    pub increment_button: NodeId,
    /// Reset button.
    pub reset_button: NodeId,
    /// Adaptive button container (`VStack` < 360pt, `HStack` >= 360pt).
    pub action_row: NodeId,
    /// Centered readable content wrapper (`max_width = 720pt`).
    pub readable_body: NodeId,
    /// Two-way text input node.
    pub name_input: NodeId,
    /// Responsive AutoGrid card nodes.
    pub cards: Vec<NodeId>,
}

/// Constructs the `hello-lippie` interface in `rt`.
pub fn build_hello_lippie(rt: &mut Runtime) -> HelloLippieHandles {
    let name = rt.create_signal(String::from("Lippie"));

    let mut counter_label = NodeId::default();
    let mut increment_button = NodeId::default();
    let mut reset_button = NodeId::default();
    let mut action_row = NodeId::default();
    let mut readable_body = NodeId::default();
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
        ("Native Views", "Direct OS views on iOS & Android — nothing is transpiled."),
    ];

    rt.build(|cx| {
        let counter = cx.create_store::<CounterBloc>(0);
        let taps = counter.select(|taps| *taps);

        cx.screen(|cx| {
            cx.scroll_view(ScrollAxis::Vertical, |cx| {
                readable_body = cx
                    .readable_container(720.0, |cx| {
                        cx.text("Hello Lippie")
                            .tag("title")
                            .fluid_font(22.0, 5.5, 32.0)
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
                                format!("Welcome, {display}! Taps: {}", taps.get())
                            })
                            .tag("counter_label")
                            .fluid_font(15.0, 3.8, 19.0)
                            .font_weight(500)
                            .text_color(TEXT_MUTED)
                            .id();

                        name_input = cx
                            .text_input(name)
                            .tag("name_input")
                            .a11y_label("Your name")
                            .a11y_role(A11yRole::Input)
                            .placeholder("Enter your name...")
                            .fluid_font(14.0, 3.6, 17.0)
                            .text_color(TEXT_PRIMARY)
                            .background(SURFACE_CARD)
                            .corner_radius(10.0)
                            .border(1.0, BORDER_SOFT)
                            .min_height(46.0)
                            .id();

                        action_row = cx
                            .adaptive_stack(360.0, |cx| {
                                increment_button = cx
                                    .button("Increment (+1)")
                                    .tag("increment_button")
                                    .a11y_label("Increment tap counter")
                                    .a11y_role(A11yRole::Button)
                                    .fluid_font(15.0, 3.8, 18.0)
                                    .font_weight(600)
                                    .text_color(0xFFFF_FFFF)
                                    .background(ACCENT_BLUE)
                                    .corner_radius(12.0)
                                    .min_height(48.0)
                                    .flex_grow(1.0)
                                    .on_tap(move || counter.dispatch(CounterEvent::Increment))
                                    .id();

                                reset_button = cx
                                    .button("Reset")
                                    .tag("reset_button")
                                    .a11y_label("Reset tap counter")
                                    .a11y_role(A11yRole::Button)
                                    .fluid_font(15.0, 3.6, 17.0)
                                    .font_weight(600)
                                    .text_color(TEXT_PRIMARY)
                                    .background(RESET_BG)
                                    .corner_radius(12.0)
                                    .min_height(48.0)
                                    .min_width(96.0)
                                    .flex_shrink(0.0)
                                    .on_compact_narrow(|s| s.width_pct(100.0))
                                    .on_tap(move || counter.dispatch(CounterEvent::Reset))
                                    .id();
                            })
                            .tag("action_row")
                            // Large type puts the second button below the first, before a word of either breaks.
                            .flex_wrap(true)
                            .fluid_gap(10.0, 2.5, 14.0)
                            .width_pct(100.0)
                            .id();

                        // A card grows with the type, up to the whole width, so its longest word keeps a line.
                        let vp = cx.viewport();
                        let card = (180.0 * vp.font_scale.max(1.0)).min((vp.usable_width() - 48.0).max(180.0));
                        cx.auto_grid(card, |cx| {
                            for (idx, (heading, body)) in card_specs.iter().enumerate() {
                                let card_id = cx
                                    .vstack(|cx| {
                                        cx.text(*heading)
                                            .fluid_font(15.0, 3.6, 18.0)
                                            .font_weight(700)
                                            .text_color(TEXT_PRIMARY);
                                        cx.text(*body)
                                            .fluid_font(13.0, 3.2, 15.0)
                                            .font_weight(400)
                                            .text_color(TEXT_MUTED);
                                    })
                                    .tag(format!("card_{idx}"))
                                    .fluid_padding(12.0, 3.0, 16.0)
                                    .gap(6.0)
                                    .min_height(104.0)
                                    .background(SURFACE_CARD)
                                    .corner_radius(14.0)
                                    .border(1.0, BORDER_SOFT)
                                    .id();
                                cards.push(card_id);
                            }
                        })
                        .tag("feature_grid")
                        .fluid_gap(10.0, 2.5, 14.0)
                        .width_pct(100.0);
                    })
                    .tag("readable_body")
                    .fluid_padding(12.0, 4.0, 24.0)
                    .fluid_gap(12.0, 3.2, 18.0)
                    .id();
            })
            .width_pct(100.0)
            .flex_grow(1.0);
        })
        .background(BG_SCREEN)
        .avoid_keyboard(KeyboardBehavior::PadBottom);
    });

    HelloLippieHandles {
        counter_label,
        increment_button,
        reset_button,
        action_row,
        readable_body,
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
            ..Viewport::default()
        };
        let mut rt = Runtime::with_viewport(phone);
        let handles = build_hello_lippie(&mut rt);

        let mount_ops = rt.flush_mutations();
        let mut layout = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();
        let _ = layout.compute(&mut rt, &mut measurer);

        // Phone (375pt >= 360pt): buttons sit side-by-side and 4 cards stack in 1 column.
        let inc_375 = layout.frame(handles.increment_button).unwrap();
        let rst_375 = layout.frame(handles.reset_button).unwrap();
        assert_eq!(inc_375.y, rst_375.y);
        assert!(rst_375.x > inc_375.x);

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

        // Narrow 320pt (CompactNarrow < 360pt): adaptive_stack flips buttons vertically.
        rt.set_viewport(Viewport {
            width: 320.0,
            height: 568.0,
            ..phone
        });
        let _ = layout.compute(&mut rt, &mut measurer);
        let inc_320 = layout.frame(handles.increment_button).unwrap();
        let rst_320 = layout.frame(handles.reset_button).unwrap();
        assert_eq!(inc_320.x, rst_320.x);
        assert!(rst_320.y > inc_320.y);

        // Tablet (1024pt): readable_container caps width at 720pt and centers horizontally;
        // AutoGrid reflows into multiple columns on row 0.
        rt.set_viewport(Viewport {
            width: 1024.0,
            height: 1366.0,
            ..phone
        });
        let _ = layout.compute(&mut rt, &mut measurer);
        let body_tab = layout.frame(handles.readable_body).unwrap();
        assert!(body_tab.width <= 720.5);
        assert!(body_tab.x > 100.0);

        let c0_tab = layout.frame(handles.cards[0]).unwrap();
        let c1_tab = layout.frame(handles.cards[1]).unwrap();
        assert_eq!(c0_tab.y, c1_tab.y);
        assert!(c1_tab.x > c0_tab.x);
    }
}
