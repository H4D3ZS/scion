//! Native `wasm-bindgen` + `web-sys` HTML DOM mounter for `wasm32-unknown-unknown` targets.
//!
//! Mounts `Vec<MutationOp>` into authentic HTML DOM nodes (`div`, `span`, `button`, `input`,
//! `img`, scrollable containers) with absolute snapped coordinates inside a root container.

use std::collections::HashMap;

use scion_core::{
    A11yRole, ContentMode, Corners, Frame, Gradient, GradientShape, ImageSource, MutationOp, NodeId, ProgressValue,
    ScrollAxis, Shadow, WidgetKind,
    node_id_to_u64,
};
use scion_layout::TextTraits;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{Document, Element, HtmlElement, HtmlImageElement, HtmlInputElement};

/// The CSS for a text's traits; an empty value removes the property.
fn text_css(traits: &TextTraits) -> [(&'static str, String); 5] {
    let family = traits.family.map_or_else(String::new, |family| match family.name() {
        "rounded" => "ui-rounded, system-ui, sans-serif".to_string(),
        "serif" => "ui-serif, Georgia, serif".to_string(),
        "monospace" => "ui-monospace, Menlo, Consolas, monospace".to_string(),
        name => format!("{name:?}, system-ui, sans-serif"),
    });
    let spacing = if traits.letter_spacing == 0.0 { String::new() } else { format!("{}em", traits.letter_spacing) };
    [
        ("font-family", family),
        ("font-variant-numeric", if traits.tabular_numerals { "tabular-nums" } else { "" }.to_string()),
        ("line-height", traits.line_height.map_or_else(String::new, |multiple| multiple.to_string())),
        ("letter-spacing", spacing),
        ("text-align", traits.align.name().to_string()),
    ]
}

/// The CSS of a node's corners, clockwise from the top left (`cornerCss` in `surface.js`).
fn corner_css(radius: f32, corners: Corners) -> String {
    [Corners::TOP_LEFT, Corners::TOP_RIGHT, Corners::BOTTOM_RIGHT, Corners::BOTTOM_LEFT]
        .map(|corner| if corners.contains(corner) { format!("{radius}px") } else { "0px".into() })
        .join(" ")
}

/// A control's color; `0` leaves it to the stylesheet.
fn color_css(rgba: u32) -> String {
    if rgba == 0 { String::new() } else { rgba_to_css(rgba) }
}

fn shadow_css(shadow: Option<Shadow>) -> String {
    shadow.filter(Shadow::is_visible).map_or_else(String::new, |s| {
        format!("{}px {}px {}px {}px {}", s.x, s.y, s.blur.max(0.0), s.spread, rgba_to_css(s.color_rgba))
    })
}

fn gradient_css(gradient: Option<&Gradient>) -> String {
    let Some(gradient) = gradient else { return String::new() };
    let stops = gradient
        .stops
        .iter()
        .map(|s| format!("{} {}%", rgba_to_css(s.color_rgba), s.position * 100.0))
        .collect::<Vec<_>>()
        .join(", ");
    match gradient.shape {
        // CSS's 0deg points up.
        GradientShape::Linear { angle_deg } => format!("linear-gradient({}deg, {stops})", angle_deg + 90.0),
        GradientShape::Radial { x, y, radius } => {
            let reach = radius.max(0.0) * 100.0;
            format!("radial-gradient(ellipse {reach}% {reach}% at {}% {}%, {stops})", x * 100.0, y * 100.0)
        }
    }
}

/// Stateful browser DOM mounter applying Project Scion [`MutationOp`] batches directly via `web-sys`.
pub struct DomMounter {
    document: Document,
    root: Element,
    elements: HashMap<NodeId, Element>,
    parents: HashMap<NodeId, NodeId>,
    frames: HashMap<NodeId, Frame>,
    /// Corner radius and the corners it applies to, which arrive in different operations.
    corners: HashMap<NodeId, (f32, Corners)>,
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
            corners: HashMap::new(),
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
                        WidgetKind::TextInput | WidgetKind::Slider | WidgetKind::Switch => "input",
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
                        | WidgetKind::PlatformView
                        | WidgetKind::Spinner => "div",
                    };
                    let el = self.document.create_element(tag)?;
                    el.set_attribute("data-scion-id", &node_id_to_u64(*id).to_string())?;
                    // What each is drawn by is in the shell's stylesheet.
                    if let Some((class, attribute, value)) = match kind {
                        WidgetKind::Slider => Some(("scion-slider", "type", "range")),
                        WidgetKind::Switch => Some(("scion-switch", "type", "checkbox")),
                        WidgetKind::Spinner => Some(("scion-spinner", "role", "progressbar")),
                        _ => None,
                    } {
                        el.set_attribute("class", class)?;
                        el.set_attribute(attribute, value)?;
                    }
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
                        // The browser draws a white box; a phone's field is clear until it is given a fill.
                        if *kind == WidgetKind::TextInput {
                            let _ = style.set_property("border", "none");
                            let _ = style.set_property("background-color", "transparent");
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
                    self.corners.remove(id);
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
                            el.set_text_content(Some(&scion_layout::rich::plain(text)));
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
                        let traits = TextTraits::parse(font_family.as_deref());
                        for (property, value) in text_css(&traits) {
                            let _ = style.set_property(property, &value);
                        }
                        if let Some(field) = html.dyn_ref::<HtmlInputElement>()
                            && matches!(field.type_().as_str(), "text" | "password")
                        {
                            field.set_type(if traits.secure { "password" } else { "text" });
                            // They stay when the password is shown: it is one all the same.
                            if traits.secure {
                                for (name, value) in [("autocomplete", "off"), ("autocorrect", "off"), ("spellcheck", "false")] {
                                    let _ = field.set_attribute(name, value);
                                }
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
                        // The colour alone: `background` would also drop the gradient over it.
                        let _ = style.set_property("background-color", &rgba_to_css(*color_rgba));
                        let corners = self.corners.entry(*id).or_default();
                        corners.0 = *corner_radius;
                        let _ = style.set_property("border-radius", &corner_css(corners.0, corners.1));
                        let border = if *border_width > 0.0 {
                            format!("{border_width}px solid {}", rgba_to_css(*border_rgba))
                        } else {
                            "none".to_owned()
                        };
                        let _ = style.set_property("border", &border);
                    }
                }
                MutationOp::SetSurface { id, surface } => {
                    if let Some(html) = self
                        .elements
                        .get(id)
                        .and_then(|e| e.clone().dyn_into::<HtmlElement>().ok())
                    {
                        let style = html.style();
                        let corners = self.corners.entry(*id).or_default();
                        corners.1 = surface.corners;
                        let _ = style.set_property("border-radius", &corner_css(corners.0, corners.1));
                        let _ = style.set_property("box-shadow", &shadow_css(surface.shadow));
                        let gradient = surface.gradient.as_ref();
                        let _ = style.set_property("background-image", &gradient_css(gradient));
                        // Under the border as well, as on the phones.
                        let origin = if gradient.is_some() { "border-box" } else { "" };
                        let _ = style.set_property("background-origin", origin);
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
                        if let ImageSource::Url(url) | ImageSource::Asset(url) = source
                            && !url.starts_with("sf:")
                        {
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
                            A11yRole::Switch => Some("switch"),
                            A11yRole::Checkbox => Some("checkbox"),
                            A11yRole::Radio => Some("radio"),
                            A11yRole::Slider => Some("slider"),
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
                MutationOp::SetControl { id, control } => {
                    if let Some(html) = self
                        .elements
                        .get(id)
                        .and_then(|e| e.clone().dyn_into::<HtmlElement>().ok())
                    {
                        let style = html.style();
                        let span = (control.max - control.min).max(f32::MIN_POSITIVE);
                        for (property, value) in [
                            ("--scion-active", color_css(control.active_rgba)),
                            ("--scion-track", color_css(control.track_rgba)),
                            ("--scion-thumb", color_css(control.thumb_rgba)),
                            ("--scion-at", ((control.value - control.min) / span).to_string()),
                        ] {
                            let _ = style.set_property(property, &value);
                        }
                        if let Ok(input) = html.dyn_into::<HtmlInputElement>() {
                            input.set_disabled(!control.enabled);
                            input.set_checked(control.is_on());
                            // The range first: the browser keeps the value inside it.
                            input.set_min(&control.min.to_string());
                            input.set_max(&control.max.to_string());
                            let step = if control.step > 0.0 { control.step.to_string() } else { "any".to_owned() };
                            input.set_step(&step);
                            if input.type_() == "range" {
                                input.set_value(&control.value.to_string());
                            }
                        }
                    }
                }
                MutationOp::SetA11yState { id, state } => {
                    if let Some(el) = self.elements.get(id) {
                        let said = |on: Option<bool>| on.map(|on| on.to_string());
                        for (name, value) in [
                            ("aria-checked", said(state.checked)),
                            ("aria-selected", said(state.selected)),
                            ("aria-expanded", said(state.expanded)),
                            ("aria-valuetext", state.value.clone()),
                        ] {
                            let _ = match value {
                                Some(value) => el.set_attribute(name, &value),
                                None => el.remove_attribute(name),
                            };
                        }
                    }
                }
                MutationOp::SetA11yTree { id, tree } => {
                    if let Some(el) = self.elements.get(id) {
                        match tree {
                            scion_core::A11yTree::Auto => {
                                let _ = el.remove_attribute("aria-hidden");
                                let _ = el.remove_attribute("aria-modal");
                                let _ = el.remove_attribute("data-a11y-tree");
                            }
                            scion_core::A11yTree::Group => {
                                let _ = el.remove_attribute("aria-hidden");
                                let _ = el.remove_attribute("aria-modal");
                                let _ = el.set_attribute("data-a11y-tree", "group");
                            }
                            scion_core::A11yTree::Modal => {
                                let _ = el.remove_attribute("aria-hidden");
                                let _ = el.set_attribute("aria-modal", "true");
                                if el.get_attribute("role").is_none() {
                                    let _ = el.set_attribute("role", "dialog");
                                }
                                let _ = el.set_attribute("data-a11y-tree", "modal");
                            }
                            scion_core::A11yTree::Hidden => {
                                let _ = el.remove_attribute("aria-modal");
                                let _ = el.set_attribute("aria-hidden", "true");
                                let _ = el.set_attribute("data-a11y-tree", "hidden");
                            }
                        }
                    }
                }
                // A reader keeps its place in the page: the new screen takes the focus so that it
                // starts reading there.
                MutationOp::AnnounceScreen { id } => {
                    if let Some(html) = self
                        .elements
                        .get(id)
                        .and_then(|e| e.clone().dyn_into::<HtmlElement>().ok())
                    {
                        if !html.has_attribute("tabindex") {
                            let _ = html.set_attribute("tabindex", "-1");
                        }
                        html.focus().ok();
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
                MutationOp::RetainGhost { id, ghost } => {
                    if let Some(el) = self.elements.remove(id) {
                        let _ = el.set_attribute("inert", "");
                        let _ = el.set_attribute("aria-hidden", "true");
                        self.elements.insert(*ghost, el);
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
                | MutationOp::SetPlaceholder { .. }
                | MutationOp::SetTextInsets { .. }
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
                let corners = self.corners.get(&frame.node).map_or(Corners::ALL, |c| c.1);
                let _ = style.set_property("border-radius", &corner_css(frame.corner_radius.max(0.0), corners));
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
