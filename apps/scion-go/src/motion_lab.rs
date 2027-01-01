//! Interactive **Motion & Responsive Lab** — a scrollable showcase of `scion::responsive` and
//! `scion::motion` running on real native UIKit (120Hz / 60Hz ProMotion) layers.
//!
//! - Live [`ViewportMetrics`](scion::prelude::Viewport) + [`WindowSizeClass`] readout (reflects the
//!   latest layout: rotate the device or resize the window and reopen/rebuild to see it change).
//! - [`ResponsiveGrid`] of stat tiles auto-reflowing by available width.
//! - [`ListDetailPane`] (stacked on Compact, split on Expanded) with a `.layout_transition` FLIP.
//! - [`ReadableContainer`] capping body text at a comfortable measure.
//! - `.entering(..)` entrance presets (fire once when the Lab mounts) and
//!   `.layout_transition(SpringConfig::snappy())` FLIP cards that spring between collapsed and
//!   expanded heights. All motion collapses automatically under OS Reduce Motion.

use std::cell::Cell;
use std::rc::Rc;

use scion::motion::{
    Channel, MotionModifiers, PanMotionAxis, PanMotionConfig, Preset, ReleasePhysics,
    ScrollMotionBinding, ScrollStop, SpringConfig,
};
use scion::prelude::*;

/// Maximum items in the Ghost Pool add/remove demo.
const MAX_GHOST_ITEMS: usize = 8;

thread_local! {
    /// The ids the Ghost Pool list shows, in order, and the id the next one gets. Kept outside the
    /// runtime because `request_rebuild` starts over with fresh signals. Ids are never reused, so a
    /// row's `.tag` names one item for good.
    static GHOST_ITEMS: std::cell::RefCell<(Vec<usize>, usize)> =
        std::cell::RefCell::new((vec![1, 2, 3], 4));
}

/// Appends one item to the Ghost Pool list, up to [`MAX_GHOST_ITEMS`].
fn add_ghost_item() {
    GHOST_ITEMS.with_borrow_mut(|(items, next)| {
        if items.len() < MAX_GHOST_ITEMS {
            items.push(*next);
            *next += 1;
        }
    });
}

/// Removes the item at the index `pick` chooses from the current length.
fn remove_ghost_item(pick: impl FnOnce(usize) -> usize) {
    GHOST_ITEMS.with_borrow_mut(|(items, _)| {
        if !items.is_empty() {
            items.remove(pick(items.len()));
        }
    });
}

/// Copy-able reactive handles for the Motion & Responsive Lab.
#[derive(Clone, Copy)]
pub struct MotionLabHandles {
    /// Selected row in the list/detail demo.
    pub selected: Signal<usize>,
    /// Whether the FLIP demo card is expanded.
    pub expanded: Signal<bool>,
}

impl MotionLabHandles {
    /// Allocates the Lab's signals on `rt`.
    #[must_use]
    pub fn new(rt: &mut Runtime) -> Self {
        Self {
            selected: rt.create_signal(0usize),
            expanded: rt.create_signal(false),
        }
    }
}

fn section(cx: &mut UiContext<'_>, theme: Theme, title: &str) {
    cx.text(title)
        .font_size(12.0)
        .font_weight(800)
        .text_color(theme.accent);
}

fn stat_tile(cx: &mut UiContext<'_>, theme: Theme, label: &str, value: &str) {
    cx.vstack(|cx| {
        cx.text(value).font_size(18.0).font_weight(800).text_color(theme.ink);
        cx.text(label).font_size(11.0).text_color(theme.ink_secondary);
    })
    .gap(2.0)
    .padding(Insets::all(12.0))
    .background(theme.surface_elevated)
    .corner_radius(12.0)
    .min_width(Dimension::Px(0.0));
}

/// Builds the Motion & Responsive Lab into `cx`.
#[allow(clippy::too_many_lines, reason = "a single showcase screen wires every responsive + motion primitive into one scroll view")]
pub fn build_motion_lab(cx: &mut UiContext<'_>, theme: Theme, h: MotionLabHandles) {
    let vp = cx.viewport();
    let wsc = WindowSizeClass::from_viewport(&vp);
    let metrics = format!(
        "{:.0} x {:.0} pt  @{:.0}x\nwidth: {:?}   height: {:?}\nfont scale: {:.2}   safe-top: {:.0}",
        vp.width, vp.height, vp.scale_factor, wsc.width, wsc.height, vp.font_scale, vp.safe_insets.top
    );

    // The collapsing-header target id, captured during the build so the scroll binding (applied to
    // the scroll container after the closure runs) can address it.
    let header_id: Rc<Cell<Option<NodeId>>> = Rc::new(Cell::new(None));
    let hid = Rc::clone(&header_id);

    let scroller = cx.scroll_view(ScrollAxis::Vertical, move |cx| {
        cx.vstack(move |cx| {
            // --- Collapsing header (driven by .on_scroll_motion) ----------------------------
            let header = cx.vstack(|cx| {
                cx.text("Collapsing Header")
                    .font_size(20.0)
                    .font_weight(800)
                    .text_color(theme.accent_ink);
                cx.text("scroll up — I scale, fade, and parallax-shift")
                    .font_size(12.0)
                    .text_color(theme.accent_ink);
            })
            .gap(4.0)
            .padding(Insets::all(18.0))
            .background(theme.accent)
            .corner_radius(16.0)
            .width(Dimension::Percent(100.0))
            .min_height(120.0);
            hid.set(Some(header.id()));

            cx.text("Motion & Responsive Lab")
                .font_size(22.0)
                .font_weight(800)
                .text_color(theme.ink);

            // --- Live viewport metrics -------------------------------------------------------
            section(cx, theme, "LIVE VIEWPORT & WINDOW SIZE CLASS");
            cx.text(metrics)
                .font_size(13.0)
                .text_color(theme.ink)
                .padding(Insets::all(12.0))
                .background(theme.surface_elevated)
                .corner_radius(12.0)
                .width(Dimension::Percent(100.0));

            // --- Responsive grid -------------------------------------------------------------
            section(cx, theme, "RESPONSIVE GRID (auto columns by width)");
            ResponsiveGrid::with_min_width(150.0).gap(10.0).mount_items(
                cx,
                &[
                    ("Width class", "adaptive"),
                    ("Columns", "min 150pt"),
                    ("Gap", "10 pt"),
                    ("Reflow", "1 → 4"),
                ],
                |cx, _, (label, value)| stat_tile(cx, theme, label, value),
            );

            // --- Readable container ----------------------------------------------------------
            section(cx, theme, "READABLE CONTAINER (max 680pt, centered)");
            ReadableContainer::new(theme).max_width(680.0).mount(cx, |cx| {
                cx.text(
                    "Long-form text and forms stay at a comfortable reading measure instead of \
                     stretching edge-to-edge on tablets and wide web — centered above the cap, \
                     full-bleed (minus padding) below it.",
                )
                .font_size(14.0)
                .text_color(theme.ink_secondary);
            });

            // --- List / detail pane with FLIP ------------------------------------------------
            section(cx, theme, "LIST / DETAIL PANE (splits on Expanded, FLIP on resize)");
            let selected = h.selected;
            ListDetailPane::new(theme)
                .layout_transition(SpringConfig::snappy())
                .mount(
                    cx,
                    move |cx| {
                        cx.vstack(move |cx| {
                            for (i, name) in ["Inbox", "Starred", "Archive"].into_iter().enumerate() {
                                cx.button(name)
                                    .font_size(14.0)
                                    .font_weight(700)
                                    .min_height(44.0)
                                    .corner_radius(10.0)
                                    .width(Dimension::Percent(100.0))
                                    .on_tap(move || selected.set(i))
                                    .reactive(move |patch| {
                                        let active = selected.get() == i;
                                        patch.set_background(BackgroundStyle {
                                            color_rgba: if active { theme.accent } else { theme.chip_bg },
                                            corner_radius: 10.0,
                                            border_width: 0.0,
                                            border_rgba: 0,
                                        });
                                        patch.set_text_color(if active { theme.accent_ink } else { theme.chip_ink });
                                    });
                            }
                        })
                        .gap(8.0);
                    },
                    move |cx| {
                        cx.reactive_text(move || {
                            let names = ["Inbox", "Starred", "Archive"];
                            format!("Detail: {}", names[selected.get().min(2)])
                        })
                        .font_size(16.0)
                        .font_weight(700)
                        .text_color(theme.ink);
                    },
                );

            // --- Entrance presets ------------------------------------------------------------
            section(cx, theme, "ENTRANCE PRESETS (play on mount; only fade under Reduce Motion)");
            entrance_card(cx, theme, "FadeInUp", Preset::FadeInUp(16.0));
            entrance_card(cx, theme, "ZoomIn", Preset::ZoomIn(0.85));
            entrance_card(cx, theme, "SlideInRight", Preset::SlideInRight(0.0));

            // --- FLIP expand / collapse ------------------------------------------------------
            section(cx, theme, "FLIP LAYOUT TRANSITION (tap to expand / collapse)");
            let expanded = h.expanded;
            cx.vstack(move |cx| {
                cx.text("Tap me — my height springs via FLIP")
                    .font_size(13.0)
                    .font_weight(700)
                    .text_color(theme.ink);
                cx.reactive_text(move || if expanded.get() { "Expanded — the layout_transition spring plays the height change at the panel's max refresh rate instead of snapping." } else { "Collapsed." }.to_string())
                    .font_size(12.0)
                    .text_color(theme.ink_secondary);
            })
            .padding(Insets::all(14.0))
            .background(theme.surface_elevated)
            .corner_radius(14.0)
            .width(Dimension::Percent(100.0))
            .layout_transition(SpringConfig::snappy())
            .on_tap(move || expanded.update(|e| *e = !*e))
            .reactive(move |patch| {
                patch.set_hidden(false);
                // Taller when expanded: the frame change drives the FLIP spring.
                patch.set_min_height(if expanded.get() { 160.0 } else { 64.0 });
            });

            // --- Interruptible flick card (.on_pan_motion) -----------------------------------
            section(cx, theme, "FLICK CARD (drag / flick to snap, catch mid-flight)");
            cx.vstack(|cx| {
                cx.text("← drag me →")
                    .font_size(15.0)
                    .font_weight(800)
                    .text_color(theme.accent_ink);
                cx.text("flick to snap to a detent; grab it mid-spring")
                    .font_size(11.0)
                    .text_color(theme.accent_ink);
            })
            .gap(4.0)
            .padding(Insets::all(16.0))
            .background(theme.accent)
            .corner_radius(14.0)
            .min_height(72.0)
            .width(Dimension::Percent(100.0))
            .on_pan_motion(
                PanMotionConfig::new(PanMotionAxis::X)
                    .bounds_x(-150.0, 150.0)
                    .snap_x(vec![-120.0, 0.0, 120.0])
                    .release(ReleasePhysics::Spring(SpringConfig::snappy())),
            );

            // --- Ghost Pool add / remove list (.entering + .exiting + .layout_transition) ----
            section(cx, theme, "GHOST POOL LIST (add / remove — exit + sibling FLIP)");
            cx.hstack(move |cx| {
                cx.button("+ Add")
                    .font_size(14.0)
                    .font_weight(700)
                    .min_height(40.0)
                    .corner_radius(10.0)
                    .flex_grow(1.0)
                    .on_tap(move || {
                        add_ghost_item();
                        request_rebuild();
                    });
                cx.button("– Remove")
                    .font_size(14.0)
                    .font_weight(700)
                    .min_height(40.0)
                    .corner_radius(10.0)
                    .flex_grow(1.0)
                    .on_tap(move || {
                        remove_ghost_item(|len| len - 1);
                        request_rebuild();
                    });
                cx.button("Remove middle")
                    .font_size(14.0)
                    .font_weight(700)
                    .min_height(40.0)
                    .corner_radius(10.0)
                    .flex_grow(1.0)
                    .on_tap(move || {
                        remove_ghost_item(|len| len / 2);
                        request_rebuild();
                    });
            })
            .gap(10.0)
            .width(Dimension::Percent(100.0));

            let items = GHOST_ITEMS.with_borrow(|(items, _)| items.clone());
            cx.vstack(move |cx| {
                for id in items {
                    cx.hstack(move |cx| {
                        cx.text(format!("Item {id}"))
                            .font_size(14.0)
                            .font_weight(700)
                            .text_color(theme.ink)
                            .flex_grow(1.0);
                    })
                    .align_items(Align::Center)
                    .padding(Insets::all(14.0))
                    .background(theme.surface_elevated)
                    .corner_radius(12.0)
                    .width(Dimension::Percent(100.0))
                    .tag(format!("ghost-item-{id}"))
                    .entering(Preset::FadeInUp(16.0))
                    .exiting(Preset::FadeOutDown(24.0))
                    .layout_transition(SpringConfig::snappy());
                }
            })
            .gap(8.0)
            .width(Dimension::Percent(100.0));

            cx.view(|_| {}).height(Dimension::Px(40.0));
        })
        .gap(12.0)
        .padding(Insets::all(16.0))
        .width(Dimension::Percent(100.0));
    });

    // Link the scroll offset to the collapsing header's scale / opacity / parallax shift.
    if let Some(header) = header_id.get() {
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
}

fn entrance_card(cx: &mut UiContext<'_>, theme: Theme, label: &str, preset: Preset) {
    cx.hstack(|cx| {
        cx.text(label).font_size(14.0).font_weight(700).text_color(theme.ink).flex_grow(1.0);
        cx.text("entered").font_size(11.0).text_color(theme.ink_secondary);
    })
    .align_items(Align::Center)
    .padding(Insets::all(14.0))
    .background(theme.surface_elevated)
    .corner_radius(12.0)
    .width(Dimension::Percent(100.0))
    .entering(preset);
}
