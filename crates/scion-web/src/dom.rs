//! Native `wasm-bindgen` + `web-sys` HTML DOM mounter for `wasm32-unknown-unknown` targets.
//!
//! Mounts `Vec<MutationOp>` into authentic HTML DOM nodes (`div`, `span`, `button`, `input`,
//! `img`, scrollable containers) with absolute snapped coordinates inside a root container.

use std::collections::HashMap;

use scion_core::{
    A11yRole, ContentMode, Frame, ImageSource, MutationOp, NodeId, WidgetKind, node_id_to_u64,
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
                        WidgetKind::Screen
                        | WidgetKind::View
                        | WidgetKind::ScrollView
                        | WidgetKind::LazyList
                        | WidgetKind::MetalSurface => "div",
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
                MutationOp::SetAccessibility { id, label, role } => {
                    if let Some(el) = self.elements.get(id) {
                        if let Some(text) = label {
                            let _ = el.set_attribute("aria-label", text);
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
                MutationOp::BindEvent { .. }
                | MutationOp::BindListTemplate { .. }
                | MutationOp::UpdateListItem { .. }
                | MutationOp::PushRoute { .. }
                | MutationOp::PopRoute { .. }
                | MutationOp::PresentSheet { .. }
                | MutationOp::DismissSheet { .. } => {}
            }
        }
        Ok(())
    }
}

fn rgba_to_css(rgba: u32) -> String {
    let r = (rgba >> 24) & 0xFF;
    let g = (rgba >> 16) & 0xFF;
    let b = (rgba >> 8) & 0xFF;
    let a = (rgba & 0xFF) as f32 / 255.0;
    format!("rgba({r}, {g}, {b}, {a:.3})")
}
