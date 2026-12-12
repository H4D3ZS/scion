//! Native `wasm-bindgen` + `web-sys` HTML DOM mounter for `wasm32-unknown-unknown` targets.
//!
//! Mounts `Vec<MutationOp>` into authentic HTML DOM nodes (`div`, `span`, `button`, `input`,
//! `img`, scrollable containers) with absolute snapped coordinates inside a root container.

use std::collections::HashMap;

use scion_core::{
    A11yRole, ContentMode, Frame, ImageSource, MutationOp, NodeId, ProgressValue, ScrollAxis, WidgetKind,
    node_id_to_u64,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{Document, Element, HtmlElement, HtmlImageElement, HtmlInputElement};

/// Stateful browser DOM mounter applying Project Scion [`MutationOp`] batches directly via `web-sys`.
pub struct DomMounter {
    document: Document,
    root: Element,
    elements: HashMap<NodeId, Element>,
    parents: HashMap<NodeId, NodeId>,
    frames: HashMap<NodeId, Frame>,
}

impl DomMounter {
    /// Creates a new [`DomMounter`] attached to `root` inside `document`.
    pub fn new(document: Document, root: Element) -> Self {
        Self {
            document,
            root,
            elements: HashMap::new(),
            parents: HashMap::new(),
            frames: HashMap::new(),
        }
    }

    /// Applies an ordered batch of [`MutationOp`] instructions to the live browser DOM.
    pub fn apply(&mut self, ops: &[MutationOp]) -> Result<(), JsValue> {
        for op in ops {
            match op {
                MutationOp::CreateView { id, kind } => {
                    let tag = match kind {
                        WidgetKind::Text => "span",
                        WidgetKind::Button => "button",
                        WidgetKind::TextInput => "input",
                        WidgetKind::Image => "img",
                        WidgetKind::ProgressBar => "progress",
                        WidgetKind::RichTextInput => "textarea",
                        WidgetKind::WebView => "iframe",
                        WidgetKind::Screen
                        | WidgetKind::View
                        | WidgetKind::ScrollView
                        | WidgetKind::LazyList
                        | WidgetKind::MetalSurface
                        | WidgetKind::Shimmer
                        | WidgetKind::PlatformView => "div",
                    };
                    let el = self.document.create_element(tag)?;
                    el.set_attribute("data-scion-id", &node_id_to_u64(*id).to_string())?;
                    if let Ok(html) = el.clone().dyn_into::<HtmlElement>() {
                        let style = html.style();
                        let _ = style.set_property("position", "absolute");
                        let _ = style.set_property("box-sizing", "border-box");
                        if matches!(kind, WidgetKind::ScrollView | WidgetKind::LazyList) {
                            let _ = style.set_property("overflow-y", "auto");
                        }
                        if *kind == WidgetKind::Button {
                            let _ = style.set_property("border", "none");
                            let _ = style.set_property("cursor", "pointer");
                        }
                    }
                    if *kind == WidgetKind::Screen {
                        let _ = self.root.append_child(&el);
                    }
                    self.elements.insert(*id, el);
                }
                MutationOp::DestroyView { id } => {
                    if let Some(el) = self.elements.remove(id) {
                        el.remove();
                    }
                    self.parents.remove(id);
                    self.frames.remove(id);
                }
                MutationOp::AttachChild { parent, child, .. } => {
                    if let (Some(p), Some(c)) =
                        (self.elements.get(parent), self.elements.get(child))
                    {
                        let _ = p.append_child(c);
                        self.parents.insert(*child, *parent);
                    }
                }
                MutationOp::DetachChild { child, .. } => {
                    if let Some(c) = self.elements.get(child) {
                        c.remove();
                    }
                    self.parents.remove(child);
                }
                MutationOp::SetFrame {
                    id,
                    x,
                    y,
                    width,
                    height,
                    transition,
                } => {
                    let frame = Frame {
                        x: *x,
                        y: *y,
                        width: *width,
                        height: *height,
                    };
                    self.frames.insert(*id, frame);
                    let parent_origin = self
                        .parents
                        .get(id)
                        .and_then(|pid| self.frames.get(pid))
                        .copied()
                        .unwrap_or_default();
                    if let Some(html) = self
                        .elements
                        .get(id)
                        .and_then(|e| e.clone().dyn_into::<HtmlElement>().ok())
                    {
                        let style = html.style();
                        if let Some(spec) = transition {
                            let _ = style.set_property(
                                "transition",
                                &format!("all {}ms ease", spec.duration_ms),
                            );
                        } else {
                            let _ = style.set_property("transition", "none");
                        }
                        let _ = style.set_property("left", &format!("{}px", x - parent_origin.x));
                        let _ = style.set_property("top", &format!("{}px", y - parent_origin.y));
                        let _ = style.set_property("width", &format!("{width}px"));
                        let _ = style.set_property("height", &format!("{height}px"));
                    }
                }
                MutationOp::SetContentSize { .. } => {}
                MutationOp::SetText { id, text } => {
                    if let Some(el) = self.elements.get(id) {
                        if let Ok(input) = el.clone().dyn_into::<HtmlInputElement>() {
                            input.set_value(text);
                        } else {
                            el.set_text_content(Some(text));
                        }
                    }
                }
                MutationOp::SetTextStyle {
                    id,
                    font_size,
                    weight,
                    color_rgba,
                    font_family,
                } => {
                    if let Some(html) = self
                        .elements
                        .get(id)
                        .and_then(|e| e.clone().dyn_into::<HtmlElement>().ok())
                    {
                        let style = html.style();
                        let _ = style.set_property("font-size", &format!("{font_size}px"));
                        let _ = style.set_property("font-weight", &weight.to_string());
                        let _ = style.set_property("color", &rgba_to_css(*color_rgba));
                        // `scion:` families are text traits, not a font; the browser keeps its
                        // system font for those.
                        match font_family.as_deref().filter(|f| !scion_layout::is_text_traits(Some(f))) {
                            Some(family) => {
                                let _ = style.set_property("font-family", &format!("\"{family}\""));
                            }
                            None => {
                                let _ = style.remove_property("font-family");
                            }
                        }
                    }
                }
                MutationOp::SetBackground {
                    id,
                    color_rgba,
                    corner_radius,
                    border_width,
                    border_rgba,
                } => {
                    if let Some(html) = self
                        .elements
                        .get(id)
                        .and_then(|e| e.clone().dyn_into::<HtmlElement>().ok())
                    {
                        let style = html.style();
                        let _ = style.set_property("background", &rgba_to_css(*color_rgba));
                        let _ = style.set_property("border-radius", &format!("{corner_radius}px"));
                        if *border_width > 0.0 {
                            let _ = style.set_property(
                                "border",
                                &format!("{border_width}px solid {}", rgba_to_css(*border_rgba)),
                            );
                        }
                    }
                }
                MutationOp::SetVisibility {
                    id,
                    hidden,
                    opacity,
                    transition,
                } => {
                    if let Some(html) = self
                        .elements
                        .get(id)
                        .and_then(|e| e.clone().dyn_into::<HtmlElement>().ok())
                    {
                        let style = html.style();
                        if let Some(spec) = transition {
                            let _ = style.set_property(
                                "transition",
                                &format!("opacity {}ms ease", spec.duration_ms),
                            );
                        }
                        let _ = style.set_property("display", if *hidden { "none" } else { "" });
                        let _ = style.set_property("opacity", &opacity.to_string());
                    }
                }
                MutationOp::SetImage {
                    id,
                    source,
                    content_mode,
                } => {
                    if let Some(img) = self
                        .elements
                        .get(id)
                        .and_then(|e| e.clone().dyn_into::<HtmlImageElement>().ok())
                    {
                        let fit = match content_mode {
                            ContentMode::Cover => "cover",
                            ContentMode::Contain => "contain",
                            ContentMode::Fill => "fill",
                        };
                        let _ = img.style().set_property("object-fit", fit);
                        if let ImageSource::Url(url) | ImageSource::Asset(url) = source {
                            img.set_src(url);
                        }
                    }
                }
                MutationOp::SetAccessibility { id, label, role, hint, disabled, test_id } => {
                    if let Some(el) = self.elements.get(id) {
                        if let Some(text) = label {
                            let _ = el.set_attribute("aria-label", text);
                        }
                        match test_id {
                            Some(test_id) => {
                                let _ = el.set_attribute("data-testid", test_id);
                            }
                            None => {
                                let _ = el.remove_attribute("data-testid");
                            }
                        }
                        match hint {
                            Some(text) => {
                                let _ = el.set_attribute("aria-description", text);
                            }
                            None => {
                                let _ = el.remove_attribute("aria-description");
                            }
                        }
                        if *disabled {
                            let _ = el.set_attribute("aria-disabled", "true");
                        } else {
                            let _ = el.remove_attribute("aria-disabled");
                        }
                        let aria_role = match role {
                            A11yRole::Button => Some("button"),
                            A11yRole::Header => Some("heading"),
                            A11yRole::Image => Some("img"),
                            A11yRole::Input => Some("textbox"),
                            A11yRole::Link => Some("link"),
                            A11yRole::Tab => Some("tab"),
                            A11yRole::List => Some("list"),
                            A11yRole::Alert => Some("alert"),
                            A11yRole::Text | A11yRole::None => None,
                        };
                        if let Some(r) = aria_role {
                            let _ = el.set_attribute("role", r);
                        }
                    }
                }
                MutationOp::SetTransform {
                    id,
                    translate_x,
                    translate_y,
                    scale_x,
                    scale_y,
                    rotation_rad,
                    opacity,
                } => {
                    if let Some(html) = self
                        .elements
                        .get(id)
                        .and_then(|e| e.clone().dyn_into::<HtmlElement>().ok())
                    {
                        let style = html.style();
                        // Same composition order as the native mounters: scale, rotate, translate.
                        let _ = style.set_property(
                            "transform",
                            &format!(
                                "translate({translate_x}px, {translate_y}px) rotate({rotation_rad}rad) scale({scale_x}, {scale_y})"
                            ),
                        );
                        let _ = style.set_property("opacity", &opacity.to_string());
                    }
                }
                MutationOp::SetProgress { id, value } => {
                    if let Some(el) = self.elements.get(id) {
                        // A `<progress>` without a value is the indeterminate one.
                        match value {
                            ProgressValue::Determinate(fraction) => {
                                let _ = el.set_attribute("max", "1");
                                let _ = el.set_attribute("value", &fraction.clamp(0.0, 1.0).to_string());
                            }
                            ProgressValue::Indeterminate => {
                                let _ = el.remove_attribute("value");
                            }
                        }
                    }
                }
                MutationOp::SetScrollAxis { id, axis } => {
                    if let Some(html) = self
                        .elements
                        .get(id)
                        .and_then(|e| e.clone().dyn_into::<HtmlElement>().ok())
                    {
                        let style = html.style();
                        let (x, y) = match axis {
                            ScrollAxis::Vertical => ("hidden", "auto"),
                            ScrollAxis::Horizontal => ("auto", "hidden"),
                            ScrollAxis::Both => ("auto", "auto"),
                        };
                        let _ = style.set_property("overflow-x", x);
                        let _ = style.set_property("overflow-y", y);
                    }
                }
                MutationOp::SetFocus { id } => {
                    let focused = id
                        .and_then(|id| self.elements.get(&id))
                        .and_then(|e| e.clone().dyn_into::<HtmlElement>().ok());
                    match focused {
                        Some(html) => {
                            let _ = html.focus();
                        }
                        None => {
                            if let Some(active) = self
                                .document
                                .active_element()
                                .and_then(|e| e.dyn_into::<HtmlElement>().ok())
                            {
                                let _ = active.blur();
                            }
                        }
                    }
                }
                MutationOp::LoadWebView { id, config } => {
                    if let Some(el) = self.elements.get(id) {
                        let _ = el.set_attribute("src", config.url());
                    }
                }
                // Native-only: list recycling, navigation, sheets and overlays are laid out as
                // plain subtrees here; fonts, haptics, keyboard keys, pull-to-refresh and
                // platform views have no DOM counterpart.
                MutationOp::BindEvent { .. }
                | MutationOp::BindListTemplate { .. }
                | MutationOp::UpdateListItem { .. }
                | MutationOp::PushRoute { .. }
                | MutationOp::PopRoute { .. }
                | MutationOp::PresentSheet { .. }
                | MutationOp::DismissSheet { .. }
                | MutationOp::PresentOverlay { .. }
                | MutationOp::DismissOverlay { .. }
                | MutationOp::RegisterFont { .. }
                | MutationOp::SetImagePlaceholder { .. }
                | MutationOp::SetReturnKeyType { .. }
                | MutationOp::SetRefreshing { .. }
                | MutationOp::PerformHaptic { .. }
                | MutationOp::BindPlatformView { .. }
                | MutationOp::UpdatePlatformView { .. } => {}
            }
        }
        Ok(())
    }

    /// Applies one frame of the Rust-driven [`scion_core::MotionEngine`] directly to DOM element
    /// styles — `transform` (`translate3d`/`scale`/`rotate`), `opacity`, `background-color`, and
    /// `border-radius` — without re-diffing or re-laying-out the tree. Nodes without a mounted
    /// element (detached/exiting and already freed) are skipped.
    pub fn apply_motion_batch(&self, batch: &scion_core::MotionBatch) {
        for frame in batch.frames() {
            let Some(el) = self.elements.get(&frame.node) else {
                continue;
            };
            let Ok(html) = el.clone().dyn_into::<HtmlElement>() else {
                continue;
            };
            let style = html.style();
            if frame.has_transform() {
                let t = frame.transform();
                let css = format!(
                    "translate3d({}px, {}px, 0) scale({}, {}) rotate({}deg)",
                    t.translate_x, t.translate_y, t.scale_x, t.scale_y, t.rotate_deg
                );
                let _ = style.set_property("transform", &css);
            }
            if frame.has(scion_core::Channel::Opacity) {
                let _ = style.set_property("opacity", &format!("{}", frame.opacity.clamp(0.0, 1.0)));
            }
            if frame.has(scion_core::Channel::CornerRadius) {
                let _ = style.set_property("border-radius", &format!("{}px", frame.corner_radius.max(0.0)));
            }
            if frame.has_color() {
                let _ = style.set_property("background-color", &rgba_to_css(frame.color_rgba));
            }
        }
    }
}

/// Whether the browser requests reduced motion (`prefers-reduced-motion: reduce`); defaults to
/// `false` when the media query is unavailable. Feed the result into
/// [`MotionEngine::set_system_reduce_motion`](scion_core::MotionEngine::set_system_reduce_motion).
#[must_use]
pub fn prefers_reduced_motion() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(prefers-reduced-motion: reduce)").ok().flatten())
        .is_some_and(|mql| mql.matches())
}

fn rgba_to_css(rgba: u32) -> String {
    let r = (rgba >> 24) & 0xFF;
    let g = (rgba >> 16) & 0xFF;
    let b = (rgba >> 8) & 0xFF;
    let a = (rgba & 0xFF) as f32 / 255.0;
    format!("rgba({r}, {g}, {b}, {a:.3})")
}
