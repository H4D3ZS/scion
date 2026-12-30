//! Shared headless audit harness: overflow, 44pt targets, VoiceOver names, WCAG contrast.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use scion_ui::prelude::*;

pub const WIDTHS: [f32; 4] = [320.0, 375.0, 430.0, 768.0];
pub const EPS: f32 = 0.75;

pub fn viewport(width: f32, dark: bool) -> Viewport {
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
        ..Viewport::default()
    }
}

/// An empty directory for one test. It goes when the test ends, also when it fails.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{}-{name}-{}", env!("CARGO_PKG_NAME"), std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a directory for the test");
        Self(dir)
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct Harness {
    pub rt: Runtime,
    pub layout: LayoutEngine,
    measurer: MockTextMeasurer,
    /// Canvas color used when no opaque ancestor background exists.
    pub canvas: u32,
}

impl Harness {
    /// Mounts whatever `build` puts into a runtime at `vp`, then lays it out.
    pub fn mount(vp: Viewport, canvas: u32, build: impl FnOnce(&mut Runtime)) -> Self {
        let mut rt = Runtime::with_viewport(vp);
        build(&mut rt);
        let mut h = Self {
            rt,
            layout: LayoutEngine::new(),
            measurer: MockTextMeasurer::new(),
            canvas,
        };
        h.relayout();
        h
    }

    /// Taps the first visible node whose VoiceOver name is `label` (and role `role`).
    pub fn tap(&mut self, label: &str, role: A11yRole) -> bool {
        let target = self
            .rt
            .nodes()
            .find(|(id, n)| {
                n.a11y_role == role && n.a11y_label.as_deref() == Some(label) && !self.hidden(*id)
            })
            .and_then(|(_, n)| n.event_handlers.get(&EventKind::Tap).copied());
        match target {
            Some(handler) => {
                self.rt.dispatch_event(handler, EventPayload::Click);
                self.relayout();
                true
            }
            None => false,
        }
    }

    /// Taps the first visible node that carries `text` itself, whatever its role: a button says
    /// its label in its own text, not in an accessibility name.
    pub fn tap_text(&mut self, text: &str) -> bool {
        let target = self
            .rt
            .nodes()
            .find(|(id, n)| {
                n.event_handlers.contains_key(&EventKind::Tap)
                    && !self.hidden(*id)
                    && (n.text.as_deref() == Some(text)
                        || n.children.iter().any(|c| {
                            self.rt.get_node(*c).and_then(|k| k.text.clone()).as_deref() == Some(text)
                        }))
            })
            .and_then(|(_, n)| n.event_handlers.get(&EventKind::Tap).copied());
        match target {
            Some(handler) => {
                self.rt.dispatch_event(handler, EventPayload::Click);
                self.relayout();
                true
            }
            None => false,
        }
    }

    /// Replaces the text of the visible field named `field` (its accessibility name, which
    /// `Field::mount` sets from the label) and settles the tree.
    pub fn enter(&mut self, field: &str, text: &str) -> bool {
        let target = self.rt.nodes().find(|(id, n)| {
            n.kind == WidgetKind::TextInput
                && !self.hidden(*id)
                && (n.a11y_label.as_deref() == Some(field) || n.placeholder.as_deref() == Some(field))
        });
        match target.map(|(id, _)| id) {
            Some(id) => {
                let entered = self.rt.enter_text(id, text);
                self.relayout();
                entered
            }
            None => false,
        }
    }

    /// Moves focus off the field named `field`, which is when a field checks itself.
    pub fn leave(&mut self, field: &str) -> bool {
        let target = self
            .rt
            .nodes()
            .find(|(id, n)| {
                n.kind == WidgetKind::TextInput && !self.hidden(*id) && n.a11y_label.as_deref() == Some(field)
            })
            .and_then(|(_, n)| n.event_handlers.get(&EventKind::FocusChanged).copied());
        match target {
            Some(handler) => {
                self.rt.dispatch_event(handler, EventPayload::Focus(false));
                self.relayout();
                true
            }
            None => false,
        }
    }

    /// Every visible piece of text, with rich-text spans flattened.
    pub fn texts(&self) -> Vec<String> {
        self.rt
            .nodes()
            .filter(|(id, n)| !self.hidden(*id) && n.text.is_some())
            .map(|(_, n)| {
                scion_layout::rich::decode(n.text.as_deref().unwrap_or_default())
                    .iter()
                    .map(|s| s.text.clone())
                    .collect::<String>()
            })
            .collect()
    }

    /// Whether any visible text contains `needle`.
    pub fn shows(&self, needle: &str) -> bool {
        self.texts().iter().any(|t| t.contains(needle))
    }

    pub fn relayout(&mut self) {
        let _ = self.rt.flush_mutations();
        let _ = self.layout.compute(&mut self.rt, &mut self.measurer);
        // A second pass settles anything a reactive flush changed during layout.
        let _ = self.rt.flush_mutations();
        let _ = self.layout.compute(&mut self.rt, &mut self.measurer);
    }

    pub fn hidden(&self, id: NodeId) -> bool {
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

    pub fn in_horizontal_scroller(&self, id: NodeId) -> bool {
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

    pub fn label(&self, id: NodeId) -> String {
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
    pub fn backdrop(&self, id: NodeId) -> u32 {
        let mut layers = Vec::new();
        let mut cur = Some(id);
        let mut base = self.canvas;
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
    pub fn audit(&self, what: &str) -> Vec<String> {
        let vp = self.rt.viewport();
        let mut out = Vec::new();
        // 0. System symbols that do not exist draw nothing at all, on every platform, and the
        //    tile looks merely empty. `scion check` only sees the names written at the call site.
        for (_, n) in self.rt.nodes() {
            let Some((ImageSource::Asset(asset), _)) = &n.image else { continue };
            let Some(symbol) = asset.strip_prefix(scion_ui::icon::SYSTEM_SYMBOL_PREFIX) else { continue };
            if !scion::scion_core::has_symbol(symbol) {
                out.push(format!("{what}: unknown system symbol `{symbol}`, which draws nothing"));
            }
        }
        for (id, n) in self.rt.nodes() {
            if self.hidden(id) {
                continue;
            }
            let Some(f) = self.layout.frame(id) else { continue };
            if f.width <= 0.0 && f.height <= 0.0 {
                continue;
            }
            // A neighbour that does not give way presses a text to nothing.
            if f.width <= 0.0 && n.text.as_deref().is_some_and(|t| !t.trim().is_empty()) {
                out.push(format!("{what}: no room for a text :: {}", self.label(id)));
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
                // A group is called by all the texts in it, however deep.
                let named = self.rt.effective_a11y_label(id).is_some_and(|s| !s.trim().is_empty())
                    || n.text.as_deref().is_some_and(|s| !s.trim().is_empty())
                    || n.placeholder.as_deref().is_some_and(|s| !s.trim().is_empty())
                    || n.children.iter().any(|c| {
                        self.rt
                            .get_node(*c)
                            .and_then(|k| k.text.clone())
                            .is_some_and(|t| !t.trim().is_empty())
                    });
                // A node hidden from the accessibility tree is never announced, so it cannot be
                // an unnamed control; it is still checked for size above, because a sighted
                // finger still lands on it.
                if !named && !self.rt.is_a11y_hidden(id) {
                    out.push(format!("{what}: unnamed control :: {}", self.label(id)));
                }
            }
            // 3. Text contrast.
            if matches!(n.kind, WidgetKind::Text | WidgetKind::Button)
                && n.text.as_deref().is_some_and(|t| !t.trim().is_empty())
            {
                let bg = self.backdrop(id);
                let base_size = n.resolved_font_size(&vp);
                // Rich text: every span is checked with its own color, size and weight.
                let spans = scion_layout::rich::decode(n.text.as_deref().unwrap_or_default());
                for span in spans.iter().filter(|s| !s.text.trim().is_empty()) {
                    let ink = span.color.unwrap_or(n.text_style.color_rgba);
                    if ink & 0xFF < 0xF0 {
                        continue;
                    }
                    let size = base_size * span.effective_scale();
                    let weight = span.weight.unwrap_or(n.text_style.weight);
                    let large = size >= 18.0 || (size >= 14.0 && weight >= 700);
                    let min = if large { 3.0 } else { 4.5 };
                    let ratio = contrast_ratio(ink, bg);
                    if ratio < min {
                        out.push(format!(
                            "{what}: contrast {ratio:.2} < {min} (ink {ink:08X} on {bg:08X}) span {:?} :: {}",
                            span.text,
                            self.label(id)
                        ));
                    }
                }
            }
        }
        out
    }
}

