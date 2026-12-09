//! Multi-viewport automated gate for the whole design system.
//!
//! Mounts the complete gallery (every component, every block, all four flagship screens, and
//! the theme lab) for each of the five presets in light and dark, at 320pt (iPhone SE), 375pt
//! (iPhone XR), 430pt (iPhone 16 Pro Max), and 768pt (iPad), on every tab, and asserts:
//!
//! 1. Zero horizontal overflow: every visible node satisfies `x >= 0` and
//!    `x + width <= viewport_width`, except content inside explicit horizontal scrollers.
//! 2. Every interactive control (tap targets and text inputs) is at least 44pt in both axes and
//!    carries a non-empty VoiceOver name.
//! 3. Every rendered text node meets WCAG contrast against its actual composited background:
//!    `>= 4.5:1` for body text, `>= 3:1` for large text (`>= 18pt`, or `>= 14pt` bold).

mod common;

use common::{Harness, WIDTHS, viewport};
use scion_gallery::{GalleryHandles, TABS, build_gallery};
use scion_ui::prelude::*;

struct Gallery {
    h: Harness,
    handles: GalleryHandles,
}

impl std::ops::Deref for Gallery {
    type Target = Harness;
    fn deref(&self) -> &Harness {
        &self.h
    }
}

impl std::ops::DerefMut for Gallery {
    fn deref_mut(&mut self) -> &mut Harness {
        &mut self.h
    }
}

impl Gallery {
    fn new(preset: Preset, vp: Viewport) -> Self {
        let mut handles = None;
        let h = Harness::mount(vp, preset.theme(vp.dark_mode).surface, |rt| {
            handles = Some(build_gallery(rt, preset));
        });
        Self { h, handles: handles.expect("gallery handles") }
    }
}

fn audit_preset(preset: Preset) -> Vec<String> {
    let mut violations = Vec::new();
    for dark in [false, true] {
        for width in WIDTHS {
            let mut h = Gallery::new(preset, viewport(width, dark));
            for (i, (_, tab_name)) in TABS.iter().enumerate() {
                h.handles.tab.set(i);
                let subpages = if *tab_name == "Lab" { scion_gallery::LAB_PAGES.len() } else { 1 };
                for sub in 0..subpages {
                    h.handles.catalog.set(sub);
                    h.relayout();
                    let what = format!(
                        "{}/{}/{}pt/{tab_name}/{}",
                        preset.name(),
                        if dark { "dark" } else { "light" },
                        width,
                        if *tab_name == "Lab" { scion_gallery::LAB_PAGES[sub] } else { "" }
                    );
                    violations.extend(h.audit(&what));
                }
            }
            h.handles.catalog.set(0);
            h.handles.tab.set(0);
            // Overlays open (one at a time so each surface is audited on top).
            for (name, sig) in [
                ("sheet", h.handles.sheet),
                ("actions", h.handles.actions),
                ("alert", h.handles.alert),
                ("toast", h.handles.toast),
            ] {
                sig.set(true);
                h.relayout();
                let what = format!(
                    "{}/{}/{}pt/overlay-{name}",
                    preset.name(),
                    if dark { "dark" } else { "light" },
                    width
                );
                violations.extend(h.audit(&what));
                sig.set(false);
            }
            // Hero destinations: the lightbox (on the Feed) and the product sheet (on the Store).
            for (name, tab) in [("lightbox", 0), ("detail", 1)] {
                h.handles.tab.set(tab);
                if name == "lightbox" { h.handles.lightbox.show(3) } else { h.handles.detail.show(2) }
                h.relayout();
                let what = format!(
                    "{}/{}/{}pt/overlay-{name}",
                    preset.name(),
                    if dark { "dark" } else { "light" },
                    width
                );
                violations.extend(h.audit(&what));
                if name == "lightbox" { h.handles.lightbox.close() } else { h.handles.detail.close() }
                h.relayout();
            }
            h.handles.tab.set(0);
        }
    }
    violations
}

#[test]
fn hero_transitions_pair_cards_with_their_destinations() {
    use scion_ui::motion::MotionKind;
    let mut h = Gallery::new(Preset::Editorial, viewport(375.0, false));
    let _ = scion_layout::motion::drain();
    for (tab, (open, close, src, dst)) in [0usize, 1].into_iter().zip([
        (
            Box::new(|h: &Gallery| h.handles.lightbox.show(4)) as Box<dyn Fn(&Gallery)>,
            Box::new(|h: &Gallery| h.handles.lightbox.close()) as Box<dyn Fn(&Gallery)>,
            Lightbox::tile_key(4),
            Lightbox::page_key(4),
        ),
        (
            Box::new(|h: &Gallery| h.handles.detail.show(1)),
            Box::new(|h: &Gallery| h.handles.detail.close()),
            ProductDetail::card_key(1),
            ProductDetail::stage_key(1),
        ),
    ]) {
        h.handles.tab.set(tab);
        h.relayout();
        let _ = scion_layout::motion::drain();
        let (s, d) = (scion_ui::hero::node(&src).expect("src"), scion_ui::hero::node(&dst).expect("dst"));
        open(&h);
        h.relayout();
        assert!(!h.hidden(d), "{dst} visible after open");
        let flights = scion_layout::motion::drain();
        assert!(flights.iter().any(|c| c.node == d && matches!(c.kind, MotionKind::Hero { from, .. } if from == s)));
        // Source and destination have real, non-empty frames to morph between.
        for id in [s, d] {
            let f = h.layout.frame(id).expect("frame");
            assert!(f.width >= 44.0 && f.height >= 44.0, "{f:?}");
        }
        close(&h);
        h.relayout();
        assert!(h.hidden(d) || h.layout.frame(d).is_none_or(|f| f.width == 0.0));
        let back = scion_layout::motion::drain();
        assert!(back.iter().any(|c| c.node == s && matches!(c.kind, MotionKind::Hero { from, .. } if from == d)));
    }
}

fn assert_clean(preset: Preset) {
    let v = audit_preset(preset);
    let total = v.len();
    let shown: Vec<String> = v.into_iter().take(40).collect();
    assert!(total == 0, "{total} violations, first {}:\n{}", shown.len(), shown.join("\n"));
}

#[test]
fn editorial_passes_every_viewport() {
    assert_clean(Preset::Editorial);
}

#[test]
fn shadcn_passes_every_viewport() {
    assert_clean(Preset::Shadcn);
}

#[test]
fn material3_passes_every_viewport() {
    assert_clean(Preset::Material3);
}

#[test]
fn every_preset_has_an_audit() {
    // Guards against adding a preset without auditing it.
    assert_eq!(Preset::ALL.len(), 7, "add a *_passes_every_viewport test for the new preset");
}

#[test]
fn social_passes_every_viewport() {
    assert_clean(Preset::Social);
}

#[test]
fn fintech_passes_every_viewport() {
    assert_clean(Preset::Fintech);
}

#[test]
fn warm_passes_every_viewport() {
    assert_clean(Preset::Warm);
}

#[test]
fn midnight_passes_every_viewport() {
    assert_clean(Preset::Midnight);
}

#[test]
fn gallery_mounts_the_full_catalog() {
    let h = Gallery::new(Preset::Editorial, viewport(375.0, false));
    let tags: std::collections::BTreeSet<String> = h.rt.nodes().filter_map(|(_, n)| n.tag.clone()).collect();
    for expected in [
        "adaptive-nav", "nav-rail", "story-rail", "post-card", "media-collage", "comment-thread",
        "reaction-pill-bar", "profile-header", "composer-bar", "listing-card", "hero-carousel",
        "filter-chip-rail", "price-breakdown", "order-timeline", "review-summary",
        "sticky-checkout-bar", "chat-input-dock", "conversation-row", "typing-indicator",
        "bubble-in", "bubble-out", "metric-card", "ledger-row", "data-list-card", "key-value-row",
        "progress-ring", "avatar-stack", "otp-pin-input", "radio-group", "select-picker",
        "date-picker-row", "action-sheet", "theme-midnight-dark", "theme-warm-light",
        "swipe-action-row", "parallax-scroll-header", "like-burst", "sparkline",
        "reaction-summary", "profile-stats",
    ] {
        assert!(tags.contains(expected), "gallery is missing `{expected}`");
    }
    assert!(h.rt.node_count() > 1_000, "only {} nodes", h.rt.node_count());
}

#[test]
fn navigation_morphs_live_between_dock_and_rail() {
    let mut h = Gallery::new(Preset::Editorial, viewport(375.0, false));
    let find = |h: &Gallery, tag: &str| {
        h.rt.nodes().find(|(_, n)| n.tag.as_deref() == Some(tag)).map(|(id, _)| id).expect(tag)
    };
    let rail = find(&h, "nav-rail");
    // Other glass surfaces (the Lab's floating pill) share the tag; the dock is the largest.
    let subtree = |h: &Gallery, id| {
        let mut stack = vec![id];
        let mut count = 0;
        while let Some(n) = stack.pop() {
            count += 1;
            stack.extend(h.rt.get_node(n).map(|n| n.children.clone()).unwrap_or_default());
        }
        count
    };
    let dock = h
        .rt
        .nodes()
        .filter(|(_, n)| n.tag.as_deref() == Some(GLASS_DOCK_TAG))
        .map(|(id, _)| id)
        .max_by_key(|&id| subtree(&h, id))
        .expect(GLASS_DOCK_TAG);
    assert!(h.hidden(rail) && !h.hidden(dock), "phone: dock, no rail");
    let mut wide = viewport(768.0, false);
    wide.width = 1024.0;
    wide.height = 768.0;
    h.rt.set_viewport(wide);
    h.relayout();
    assert!(!h.hidden(rail) && h.hidden(dock), "expanded: rail, no dock");
    let rail_frame = h.layout.frame(rail).expect("rail frame");
    assert!((rail_frame.width - NAV_RAIL_WIDTH).abs() < 0.5);
    assert!(h.audit("live-1024").is_empty(), "{:?}", h.audit("live-1024"));
    h.rt.set_viewport(viewport(375.0, false));
    h.relayout();
    assert!(h.hidden(rail) && !h.hidden(dock), "back to phone");
}

#[test]
fn expanded_content_is_centered_and_capped() {
    let mut vp = viewport(768.0, false);
    vp.width = 1366.0;
    let mut h = Gallery::new(Preset::Editorial, vp);
    h.relayout();
    let widest = h
        .rt
        .nodes()
        .filter(|(id, n)| n.kind == WidgetKind::View && !h.hidden(*id) && n.layout.max_width == Dimension::Px(scion_gallery::MAX_CONTENT_WIDTH))
        .filter_map(|(id, _)| h.layout.frame(id))
        .next()
        .expect("content column");
    assert!(widest.width <= scion_gallery::MAX_CONTENT_WIDTH + 0.5);
    let left_gap = widest.x - NAV_RAIL_WIDTH;
    let right_gap = 1366.0 - (widest.x + widest.width);
    assert!((left_gap - right_gap).abs() < 2.0, "not centered: {left_gap} vs {right_gap}");
}

#[test]
fn dynamic_type_never_overflows() {
    let mut problems = Vec::new();
    // Every tab, every Lab sub-page and both hero destinations, at 1.5x and 2x, light and dark,
    // across all four audit widths.
    for scale in [1.5f32, 2.0] {
        for width in common::WIDTHS {
            for dark in [false, true] {
                let mut vp = viewport(width, dark);
                vp.font_scale = scale;
                let mut h = Gallery::new(Preset::Editorial, vp);
                let mode = if dark { "dark" } else { "light" };
                let mut check = |h: &mut Gallery, what: String| {
                    h.relayout();
                    problems.extend(h.audit(&what).into_iter().filter(|v| v.contains("overflow")));
                };
                for (i, (_, name)) in TABS.iter().enumerate() {
                    h.handles.tab.set(i);
                    let subpages = if *name == "Lab" { scion_gallery::LAB_PAGES.len() } else { 1 };
                    for sub in 0..subpages {
                        h.handles.catalog.set(sub);
                        check(&mut h, format!("{scale}x/{width}pt/{mode}/{name}/{sub}"));
                    }
                }
                h.handles.tab.set(0);
                h.handles.lightbox.show(3);
                check(&mut h, format!("{scale}x/{width}pt/{mode}/lightbox"));
                h.handles.lightbox.close();
                h.handles.tab.set(1);
                h.handles.detail.show(2);
                check(&mut h, format!("{scale}x/{width}pt/{mode}/detail"));
                h.handles.detail.close();
            }
        }
    }
    let n = problems.len();
    problems.truncate(30);
    assert!(n == 0, "{n} Dynamic Type overflows:\n{}", problems.join("\n"));
}

#[test]
fn display_text_caps_dynamic_type() {
    let display = |scale: f32| {
        let mut vp = viewport(375.0, false);
        vp.font_scale = scale;
        let h = Gallery::new(Preset::Editorial, vp);
        let (id, _) = h
            .rt
            .nodes()
            .find(|(id, n)| {
                !h.hidden(*id)
                    && n.text.as_deref() == Some("For you")
                    && n.text_style.font_family.as_deref().is_some_and(|f| f.contains("cap=1.35"))
            })
            .expect("display header");
        h.layout.frame(id).expect("frame").height
    };
    let capped = display(1.35);
    assert!((display(3.0) - capped).abs() < 0.5, "display text grew past the 1.35x cap");
    assert!(display(1.0) < capped, "display text should still grow up to the cap");
}

#[test]
fn audit_checks_each_rich_span_contrast() {
    // A rich node whose second span is near-invisible must fail even though the base ink passes.
    let theme = Preset::Editorial.theme(false);
    let vp = viewport(375.0, false);
    let mut h = common::Harness::mount(vp, theme.surface, |rt| {
        rt.build(|cx| {
            cx.screen(move |cx| {
                rich_text(cx, &[Span::new("Fine "), Span::new("faint").color(0xF2F2_F2FF)], TextStyle::body(theme));
            })
            .background(theme.surface);
        });
    });
    h.relayout();
    let found = h.audit("rich-probe");
    assert!(found.iter().any(|v| v.contains("span \"faint\"")), "{found:?}");
    assert!(!found.iter().any(|v| v.contains("span \"Fine \"")), "{found:?}");
}

/// Frame of the first node carrying `tag`.
fn tagged(h: &common::Harness, tag: &str) -> Option<(NodeId, scion_ui::prelude::Frame)> {
    h.rt.nodes()
        .filter(|(id, n)| n.tag.as_deref() == Some(tag) && !h.hidden(*id))
        .find_map(|(id, _)| h.layout.frame(id).map(|f| (id, f)))
}

#[test]
fn tab_dock_geometry_and_top_clearance_across_viewports() {
    use scion_ui::components::{TAB_DOCK_ROW_HEIGHT, TAB_DOCK_ROW_TAG};
    let mut docks_checked = 0;
    for width in WIDTHS {
        let vp = viewport(width, false);
        let mut h = Gallery::new(Preset::Material3, vp);
        for tab in 0..TABS.len() {
            h.handles.tab.set(tab);
            h.relayout();
            // Topmost visible text never collides with the status bar / notch.
            let top_text = h
                .rt
                .nodes()
                .filter(|(id, n)| matches!(n.kind, WidgetKind::Text | WidgetKind::Button) && !h.hidden(*id))
                .filter_map(|(id, _)| h.layout.frame(id))
                .filter(|f| f.height > 0.0)
                .map(|f| f.y)
                .fold(f32::MAX, f32::min);
            assert!(top_text >= vp.safe_insets.top + 8.0, "{width}pt tab {tab}: top text at {top_text}");
            assert!(top_text < 2.0 * vp.safe_insets.top + 24.0, "{width}pt tab {tab}: top inset double-counted ({top_text})");
        }
        // Dock: edge-to-edge glass, a 52pt row, safe area underneath, pill clear of the border.
        let Some((dock_id, dock)) = tagged(&h, GLASS_DOCK_TAG).filter(|(_, f)| f.width >= width - 1.0) else {
            continue; // wide layouts use the side rail
        };
        let (row_id, row) = tagged(&h, TAB_DOCK_ROW_TAG).expect("row");
        assert!((dock.y + dock.height - vp.height).abs() < 0.5, "{width}pt: dock reaches the bottom edge {dock:?}");
        assert!((dock.height - (TAB_DOCK_ROW_HEIGHT + vp.safe_insets.bottom)).abs() < 0.5, "{width}pt: dock = 52 + safe.bottom, got {}", dock.height);
        assert!((row.height - TAB_DOCK_ROW_HEIGHT).abs() < 0.5);
        assert!(row.width <= 520.5, "items capped at 520pt");
        let item = h.rt.get_node(row_id).unwrap().children[0];
        let pill = h.layout.frame(h.rt.get_node(item).unwrap().children[0]).unwrap();
        assert!(pill.y - dock.y >= 6.0, "{width}pt: pill clears the top border by {}", pill.y - dock.y);
        let label = h.layout.frame(*h.rt.get_node(item).unwrap().children.last().unwrap()).unwrap();
        assert!(label.y + label.height <= row.y + row.height + 0.5, "{width}pt: label inside the row");
        assert!(row.y + row.height - (label.y + label.height) <= 12.0, "{width}pt: no excess space under labels");
        let _ = dock_id;
        docks_checked += 1;
    }
    assert!(docks_checked >= 3, "dock geometry verified on the phone widths ({docks_checked})");
}

#[test]
fn page_scaffold_owns_the_top_inset_once() {
    let theme = Preset::Shadcn.theme(false);
    for (with_bar, expected) in [(true, 8.0), (false, 12.0)] {
        let vp = viewport(375.0, false);
        let mut h = common::Harness::mount(vp, theme.surface, |rt| {
            rt.build(|cx| {
                let scaffold = PageScaffold::new(theme);
                if with_bar {
                    scaffold.mount_with_chrome(
                        cx,
                        |cx| {
                            app_bar(cx, "Title", theme, None::<fn()>).tag("probe");
                        },
                        |cx| {
                            styled_text(cx, "Body", TextStyle::body(theme));
                        },
                        |cx| {
                            styled_text(cx, "Footer", TextStyle::body(theme));
                        },
                    );
                } else {
                    scaffold.mount(cx, |cx| {
                        styled_text(cx, "Heading", TextStyle::display(theme)).tag("probe");
                    });
                }
            });
        });
        h.relayout();
        let y = h.rt.nodes().find(|(_, n)| n.tag.as_deref() == Some("probe")).and_then(|(id, _)| h.layout.frame(id)).unwrap().y;
        assert!((y - (vp.safe_insets.top + expected)).abs() < 0.5, "app bar {with_bar}: y {y}");
    }
}

#[test]
fn progress_ring_label_clears_the_stroke() {
    let theme = Preset::Fintech.theme(false);
    let mut vp = viewport(375.0, false);
    vp.font_scale = 2.0;
    let mut h = common::Harness::mount(vp, theme.surface, |rt| {
        let p = rt.create_signal(0.6f32);
        rt.build(|cx| {
            cx.screen(move |cx| {
                progress_ring(cx, p, 120.0, "Weekly goal", theme);
            });
        });
    });
    h.relayout();
    let ring = tagged(&h, "progress-ring").unwrap().1;
    let label = tagged(&h, "progress-ring-label").unwrap().1;
    let inset = (120.0f32 * 0.1).clamp(4.0, 12.0) + scion_ui::controls::RING_LABEL_GAP;
    assert!(label.x >= ring.x + inset - 0.5 && label.x + label.width <= ring.x + ring.width - inset + 0.5, "{label:?} in {ring:?}");
}
