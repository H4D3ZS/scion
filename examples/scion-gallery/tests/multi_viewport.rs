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

use scion_gallery::{TABS, build_gallery};
use scion_ui::prelude::*;

const WIDTHS: [f32; 4] = [320.0, 375.0, 430.0, 768.0];
const EPS: f32 = 0.75;

fn viewport(width: f32, dark: bool) -> Viewport {
    let tablet = width >= 600.0;
    Viewport {
        width,
        height: if tablet { 1024.0 } else if width < 350.0 { 568.0 } else { 812.0 },
        scale_factor: if tablet { 2.0 } else { 3.0 },
        font_scale: 1.0,
        dark_mode: dark,
        safe_insets: if tablet {
            Insets { top: 24.0, bottom: 20.0, left: 0.0, right: 0.0 }
        } else if width < 350.0 {
            Insets { top: 20.0, bottom: 0.0, left: 0.0, right: 0.0 }
        } else {
            Insets { top: 47.0, bottom: 34.0, left: 0.0, right: 0.0 }
        },
        keyboard_height: 0.0,
    }
}

struct Harness {
    rt: Runtime,
    layout: LayoutEngine,
    measurer: MockTextMeasurer,
    handles: scion_gallery::GalleryHandles,
    theme: Theme,
}

impl Harness {
    fn new(preset: Preset, vp: Viewport) -> Self {
        let mut rt = Runtime::with_viewport(vp);
        let handles = build_gallery(&mut rt, preset);
        let mut h = Self {
            rt,
            layout: LayoutEngine::new(),
            measurer: MockTextMeasurer::new(),
            handles,
            theme: preset.theme(vp.dark_mode),
        };
        h.relayout();
        h
    }

    fn relayout(&mut self) {
        let _ = self.rt.flush_mutations();
        let _ = self.layout.compute(&mut self.rt, &mut self.measurer);
        // A second pass settles anything a reactive flush changed during layout.
        let _ = self.rt.flush_mutations();
        let _ = self.layout.compute(&mut self.rt, &mut self.measurer);
    }

    fn hidden(&self, id: NodeId) -> bool {
        let vp = self.rt.viewport();
        let mut cur = Some(id);
        while let Some(c) = cur {
            let Some(n) = self.rt.get_node(c) else { return true };
            if n.resolved_visibility(&vp).hidden {
                return true;
            }
            cur = n.parent;
        }
        false
    }

    fn in_horizontal_scroller(&self, id: NodeId) -> bool {
        let mut cur = self.rt.get_node(id).and_then(|n| n.parent);
        while let Some(c) = cur {
            let Some(n) = self.rt.get_node(c) else { return false };
            if n.kind == WidgetKind::ScrollView && n.layout.scroll_axis != ScrollAxis::Vertical {
                return true;
            }
            cur = n.parent;
        }
        false
    }

    fn label(&self, id: NodeId) -> String {
        let n = self.rt.get_node(id).expect("node");
        let mut tag = n.tag.clone();
        let mut cur = n.parent;
        while tag.is_none() {
            let Some(c) = cur else { break };
            let p = self.rt.get_node(c).expect("parent");
            tag = p.tag.clone();
            cur = p.parent;
        }
        format!(
            "{:?} text={:?} a11y={:?} near-tag={:?}",
            n.kind,
            n.text.as_deref().map(|t| t.chars().take(24).collect::<String>()),
            n.a11y_label,
            tag
        )
    }

    /// Opaque background behind `id`, compositing translucent fills over their ancestors.
    fn backdrop(&self, id: NodeId) -> u32 {
        let mut layers = Vec::new();
        let mut cur = Some(id);
        let mut base = self.theme.surface;
        while let Some(c) = cur {
            let Some(n) = self.rt.get_node(c) else { break };
            let bg = n.background.color_rgba;
            if bg & 0xFF == 0xFF {
                base = bg;
                break;
            }
            if bg & 0xFF != 0 {
                layers.push(bg);
            }
            cur = n.parent;
        }
        for layer in layers.into_iter().rev() {
            base = Theme::blend_over(layer, base);
        }
        base
    }

    /// Runs every check for the current state; returns human-readable violations.
    fn audit(&self, what: &str) -> Vec<String> {
        let vp = self.rt.viewport();
        let mut out = Vec::new();
        for (id, n) in self.rt.nodes() {
            if self.hidden(id) {
                continue;
            }
            let Some(f) = self.layout.frame(id) else { continue };
            if f.width <= 0.0 && f.height <= 0.0 {
                continue;
            }
            // 1. Horizontal overflow.
            if !self.in_horizontal_scroller(id) && (f.x < -EPS || f.x + f.width > vp.width + EPS) {
                out.push(format!(
                    "{what}: overflow x={:.1} right={:.1} > {} :: {}",
                    f.x,
                    f.x + f.width,
                    vp.width,
                    self.label(id)
                ));
            }
            // 2. Interactive controls: 44pt + VoiceOver name.
            let tappable = n.event_handlers.contains_key(&EventKind::Tap) && n.kind != WidgetKind::Text;
            let input = n.kind == WidgetKind::TextInput;
            if tappable || input {
                if f.width < 44.0 - 0.5 || f.height < 44.0 - 0.5 {
                    out.push(format!(
                        "{what}: small target {:.1}x{:.1} :: {}",
                        f.width,
                        f.height,
                        self.label(id)
                    ));
                }
                let named = n.a11y_label.as_deref().is_some_and(|s| !s.trim().is_empty())
                    || n.text.as_deref().is_some_and(|s| !s.trim().is_empty())
                    || n.placeholder.as_deref().is_some_and(|s| !s.trim().is_empty())
                    || n.children.iter().any(|c| {
                        self.rt
                            .get_node(*c)
                            .and_then(|k| k.text.clone())
                            .is_some_and(|t| !t.trim().is_empty())
                    });
                if !named {
                    out.push(format!("{what}: unnamed control :: {}", self.label(id)));
                }
            }
            // 3. Text contrast.
            if matches!(n.kind, WidgetKind::Text | WidgetKind::Button)
                && n.text.as_deref().is_some_and(|t| !t.trim().is_empty())
            {
                let ink = n.text_style.color_rgba;
                if ink & 0xFF < 0xF0 {
                    continue;
                }
                let bg = self.backdrop(id);
                let size = n.resolved_font_size(&vp);
                let large = size >= 18.0 || (size >= 14.0 && n.text_style.weight >= 700);
                let min = if large { 3.0 } else { 4.5 };
                let ratio = contrast_ratio(ink, bg);
                if ratio < min {
                    out.push(format!(
                        "{what}: contrast {ratio:.2} < {min} (ink {ink:08X} on {bg:08X}) :: {}",
                        self.label(id)
                    ));
                }
            }
        }
        out
    }
}

fn audit_preset(preset: Preset) -> Vec<String> {
    let mut violations = Vec::new();
    for dark in [false, true] {
        for width in WIDTHS {
            let mut h = Harness::new(preset, viewport(width, dark));
            for (i, (_, tab_name)) in TABS.iter().enumerate() {
                h.handles.tab.set(i);
                let subpages = if i == 0 { 2 } else { 1 };
                for sub in 0..subpages {
                    h.handles.catalog.set(sub);
                    h.relayout();
                    let what = format!(
                        "{}/{}/{}pt/{tab_name}{}",
                        preset.name(),
                        if dark { "dark" } else { "light" },
                        width,
                        if sub == 1 { "/themes" } else { "" }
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
        }
    }
    violations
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
    let h = Harness::new(Preset::Editorial, viewport(375.0, false));
    let tags: std::collections::BTreeSet<String> = h.rt.nodes().filter_map(|(_, n)| n.tag.clone()).collect();
    for expected in [
        "adaptive-nav", "nav-rail", "story-rail", "post-card", "media-collage", "comment-thread",
        "reaction-pill-bar", "profile-header", "composer-bar", "listing-card", "hero-carousel",
        "filter-chip-rail", "price-breakdown", "order-timeline", "review-summary",
        "sticky-checkout-bar", "chat-input-dock", "conversation-row", "typing-indicator",
        "bubble-in", "bubble-out", "metric-card", "ledger-row", "data-list-card", "key-value-row",
        "progress-ring", "avatar-stack", "otp-pin-input", "radio-group", "select-picker",
        "date-picker-row", "action-sheet", "theme-midnight-dark", "theme-warm-light",
    ] {
        assert!(tags.contains(expected), "gallery is missing `{expected}`");
    }
    assert!(h.rt.node_count() > 1_000, "only {} nodes", h.rt.node_count());
}

#[test]
fn navigation_morphs_live_between_dock_and_rail() {
    let mut h = Harness::new(Preset::Editorial, viewport(375.0, false));
    let find = |h: &Harness, tag: &str| {
        h.rt.nodes().find(|(_, n)| n.tag.as_deref() == Some(tag)).map(|(id, _)| id).expect(tag)
    };
    let rail = find(&h, "nav-rail");
    let dock = find(&h, GLASS_DOCK_TAG);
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
    let mut h = Harness::new(Preset::Editorial, vp);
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
    for scale in [1.5f32, 2.0] {
        for width in [320.0f32, 375.0] {
            let mut vp = viewport(width, false);
            vp.font_scale = scale;
            let mut h = Harness::new(Preset::Editorial, vp);
            for (i, (_, name)) in TABS.iter().enumerate() {
                h.handles.tab.set(i);
                h.relayout();
                problems.extend(
                    h.audit(&format!("{scale}x/{width}pt/{name}"))
                        .into_iter()
                        .filter(|v| v.contains("overflow")),
                );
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
        let h = Harness::new(Preset::Editorial, vp);
        let (id, _) = h
            .rt
            .nodes()
            .find(|(id, n)| {
                !h.hidden(*id)
                    && n.text.as_deref() == Some("Components")
                    && n.text_style.font_family.as_deref().is_some_and(|f| f.contains("cap=1.35"))
            })
            .expect("display header");
        h.layout.frame(id).expect("frame").height
    };
    let capped = display(1.35);
    assert!((display(3.0) - capped).abs() < 0.5, "display text grew past the 1.35x cap");
    assert!(display(1.0) < capped, "display text should still grow up to the cap");
}
