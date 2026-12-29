//! **Motion Lab (browser)** — the `wasm32-unknown-unknown` acceptance harness for
//! `scion::motion` in a real browser, through the generated Website View loader.
//!
//! Every scenario the cross-platform acceptance matrix names has a control here, so the browser
//! runtime can be exercised the same way a phone is rather than inferred from unit tests:
//!
//! | Control | Scenario |
//! |---|---|
//! | the Lab mounting | startup, entering animation |
//! | `+ Add` / `- Remove` | entering, exiting, ghost cleanup, rapid mount/unmount |
//! | `Remove middle` | the same exit, with the siblings below it closing the gap |
//! | `Toggle height` | FLIP layout transition |
//! | the scroller | scroll-linked motion on the header |
//! | the flick card | pan gesture, flick and spring release, snap, cancellation mid-flight |
//! | hiding the tab | background and foreground lifecycle |
//! | OS reduced motion | reduced motion |
//! | resizing the shell | responsive layout change |
//! | leaving it alone | idle frame-loop shutdown |
//!
//! Kept deliberately plain: this is a test instrument, so each control does exactly one thing and
//! the motion is large enough to see without a frame capture.

#![deny(unsafe_code)]

use scion_core::motion::{
    Channel, PanMotionAxis, PanMotionConfig, Preset, ReleasePhysics, ScrollMotionBinding,
    ScrollStop, SpringConfig,
};
// `Preset` above is the motion preset; the prelude's same-named theme preset is not used here.
use scion_ui::prelude::*;

/// Upper bound on the add/remove list, so rapid clicking cannot grow it without limit.
const MAX_ITEMS: usize = 8;

thread_local! {
    /// The ids the add/remove list shows, in order. This deliberately lives *outside* the runtime:
    /// `request_rebuild` re-runs the root builder on a fresh runtime with fresh signals, so a list
    /// stored in a `Signal` would reset on every rebuild. `scion_layout::lifecycle` says as much,
    /// and the Lab is the place that has to get it right.
    static ITEMS: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The id the next added item gets. Ids are never reused, so each row's `.tag` names one item
    /// for good and a rebuild can tell the removed row from the ones that moved up.
    static NEXT_ITEM: std::cell::Cell<usize> = const { std::cell::Cell::new(1) };
}

/// Appends one item, up to [`MAX_ITEMS`].
fn add_item() {
    ITEMS.with_borrow_mut(|items| {
        if items.len() < MAX_ITEMS {
            items.push(NEXT_ITEM.replace(NEXT_ITEM.get() + 1));
        }
    });
}

/// Removes the item at the index `pick` chooses from the current length.
fn remove_item(pick: impl FnOnce(usize) -> usize) {
    ITEMS.with_borrow_mut(|items| {
        if !items.is_empty() {
            items.remove(pick(items.len()));
        }
    });
}

/// Reactive handles the Lab's controls drive.
#[derive(Clone, Copy)]
struct LabHandles {
    /// Whether the FLIP card is expanded (a pure style change: no rebuild, so a signal is right).
    expanded: Signal<bool>,
}

/// Builds the browser Motion Lab tree.
pub fn build_motion_lab(rt: &mut Runtime) {
    let handles = LabHandles { expanded: rt.create_signal(false) };
    if NEXT_ITEM.get() == 1 {
        (0..3).for_each(|_| add_item());
    }
    let mut header_id: Option<scion_core::NodeId> = None;

    rt.build(|cx| {
        cx.screen(|cx| {
        // Collapsing header, driven by the scroller's offset rather than by any re-render.
        let header = cx
            .vstack(|cx| {
                cx.text("Scion Motion Lab").font_size(22.0).font_weight(800).text_color(0xFFFFFFFF);
                cx.text("browser runtime acceptance")
                    .font_size(12.0)
                    .text_color(0xFFFFFFCC);
            })
            .gap(4.0)
            .padding(Insets::all(16.0))
            .background(0x3355FFFF)
            .width(Dimension::Percent(100.0))
            .id();
        header_id = Some(header);

        let scroller = cx.scroll_view(ScrollAxis::Vertical, |cx| {
            cx.vstack(|cx| {
                entrance_card(cx, "FadeIn", Preset::FadeIn);
                entrance_card(cx, "FadeInUp", Preset::FadeInUp(24.0));
                entrance_card(cx, "SlideInRight", Preset::SlideInRight(48.0));
                entrance_card(cx, "ZoomIn", Preset::ZoomIn(0.85));

                // --- FLIP layout transition -------------------------------------------------
                let expanded = handles.expanded;
                cx.vstack(|cx| {
                    cx.text("Toggle height (FLIP)")
                        .font_size(15.0)
                        .font_weight(700)
                        .text_color(0x111827FF);
                    cx.reactive_text(move || {
                        if expanded.get() { "Expanded".to_string() } else { "Collapsed".to_string() }
                    })
                    .font_size(12.0)
                    .text_color(0x6B7280FF);
                })
                .gap(4.0)
                .padding(Insets::all(14.0))
                .background(0xF3F4F6FF)
                .corner_radius(14.0)
                .width(Dimension::Percent(100.0))
                .layout_transition(SpringConfig::snappy())
                .on_tap(move || expanded.update(|e| *e = !*e))
                .reactive(move |patch| {
                    patch.set_min_height(if expanded.get() { 170.0 } else { 64.0 });
                });

                // --- Pan, flick, snap, mid-flight interruption ------------------------------
                cx.vstack(|cx| {
                    cx.text("drag / flick me").font_size(15.0).font_weight(800).text_color(0xFFFFFFFF);
                    cx.text("snaps to -120, 0 or 120; grab it mid-spring")
                        .font_size(11.0)
                        .text_color(0xFFFFFFCC);
                })
                .gap(4.0)
                .padding(Insets::all(16.0))
                .background(0x7C3AEDFF)
                .corner_radius(14.0)
                .min_height(76.0)
                .width(Dimension::Percent(100.0))
                .on_pan_motion(
                    PanMotionConfig::new(PanMotionAxis::X)
                        .bounds_x(-150.0, 150.0)
                        .snap_x(vec![-120.0, 0.0, 120.0])
                        .release(ReleasePhysics::Spring(SpringConfig::snappy())),
                );

                // --- Add / remove: entrances, exits, ghost cleanup, sibling FLIP ------------
                cx.hstack(move |cx| {
                    cx.button("+ Add")
                        .font_size(14.0)
                        .font_weight(700)
                        .min_height(40.0)
                        .corner_radius(10.0)
                        .flex_grow(1.0)
                        .on_tap(move || {
                            add_item();
                            request_rebuild();
                        });
                    cx.button("- Remove")
                        .font_size(14.0)
                        .font_weight(700)
                        .min_height(40.0)
                        .corner_radius(10.0)
                        .flex_grow(1.0)
                        .on_tap(move || {
                            remove_item(|len| len - 1);
                            request_rebuild();
                        });
                    cx.button("Remove middle")
                        .font_size(14.0)
                        .font_weight(700)
                        .min_height(40.0)
                        .corner_radius(10.0)
                        .flex_grow(1.0)
                        .on_tap(move || {
                            remove_item(|len| len / 2);
                            request_rebuild();
                        });
                })
                .gap(10.0)
                .width(Dimension::Percent(100.0));

                let items = ITEMS.with_borrow(Clone::clone);
                cx.vstack(move |cx| {
                    for id in items {
                        cx.hstack(move |cx| {
                            cx.text(format!("Item {id}"))
                                .font_size(14.0)
                                .font_weight(700)
                                .text_color(0x111827FF)
                                .flex_grow(1.0);
                        })
                        .align_items(Align::Center)
                        .padding(Insets::all(14.0))
                        .background(0xE5E7EBFF)
                        .corner_radius(12.0)
                        .width(Dimension::Percent(100.0))
                        .tag(format!("item-{id}"))
                        .entering(Preset::FadeInUp(16.0))
                        .exiting(Preset::FadeOutDown(24.0))
                        .layout_transition(SpringConfig::snappy());
                    }
                })
                .gap(8.0)
                .width(Dimension::Percent(100.0));

                // Tail space, so the scroller has something to scroll past the header.
                cx.view(|_| {}).height(Dimension::Px(320.0));
            })
            .gap(12.0)
            .padding(Insets::all(16.0))
            .width(Dimension::Percent(100.0));
        });

        // Scroll-linked header collapse: offset drives scale, opacity and parallax directly.
        if let Some(header) = header_id {
            scroller.on_scroll_motion(ScrollMotionBinding::new(
                header,
                ScrollAxis::Vertical,
                vec![
                    ScrollStop::new(Channel::ScaleY, vec![0.0, 160.0], vec![1.0, 0.75]),
                    ScrollStop::new(Channel::Opacity, vec![0.0, 120.0], vec![1.0, 0.3]),
                    ScrollStop::new(Channel::TranslateY, vec![0.0, 160.0], vec![0.0, -24.0]),
                ],
            ));
            }
        });
    });
}

/// One card that plays `preset` exactly once, when its view is created.
fn entrance_card(cx: &mut UiContext<'_>, label: &str, preset: Preset) {
    cx.hstack(|cx| {
        cx.text(label).font_size(14.0).font_weight(700).text_color(0x111827FF).flex_grow(1.0);
        cx.text("entered").font_size(11.0).text_color(0x6B7280FF);
    })
    .align_items(Align::Center)
    .padding(Insets::all(14.0))
    .background(0xF9FAFBFF)
    .corner_radius(12.0)
    .width(Dimension::Percent(100.0))
    .entering(preset);
}

scion_wasm_abi::export_guest_app!(build_motion_lab);
