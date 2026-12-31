//! The tree of native views as JSON: what each is, where it is in the window, what it says and to whom.
//!
//! A view that Scion mounted also carries what Rust knows of it, so that the two can be compared: the frame Rust
//! computed, the text as Apple measures it and as the headless audit does. For a control the window is asked where a
//! touch reaches it, as UIKit itself does for a finger.

use std::collections::HashMap;
use std::fmt::Write;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSNumber, NSString};
use objc2_ui_kit::{
    UIAccessibilityTraitAdjustable, UIAccessibilityTraitButton, UIAccessibilityTraitHeader, UIAccessibilityTraitImage,
    UIAccessibilityTraitLink, UIAccessibilityTraitNotEnabled, UIAccessibilityTraitSearchField,
    UIAccessibilityTraitSelected, UIAccessibilityTraitStaticText, UIAccessibilityTraitTabBar,
    UIAccessibilityTraitUpdatesFrequently, UIAccessibilityTraits, UIButton, UILabel, UIScrollView, UITextField,
    UITextView, UITraitEnvironment, UIUserInterfaceStyle, UIView, UIWindow,
};
use scion_core::devtools::json;
use scion_core::{ContainerKind, NodeId, UiNode, WidgetKind, node_id_to_u64};
use scion_layout::{MockTextMeasurer, TextMeasurer, TextTraits};

use super::Look;
use crate::app::IosAppState;
use crate::measure::IosTextMeasurer;

/// How far from the middle of a control a touch is tried.
const REACH: f64 = 44.0;

struct Walk<'a> {
    state: &'a IosAppState,
    window: &'a UIWindow,
    mounted: HashMap<*const UIView, NodeId>,
    apple: IosTextMeasurer,
    mock: MockTextMeasurer,
    mtm: MainThreadMarker,
    out: String,
}

/// The window of `state` and everything in it.
pub(super) fn describe(state: &IosAppState, window: &UIWindow, look: &Look, mtm: MainThreadMarker) -> String {
    let mounted = state.mounter.mounted_views().map(|(id, view)| (std::ptr::from_ref(view), id)).collect();
    let mut walk = Walk {
        state,
        window,
        mounted,
        apple: IosTextMeasurer::new(mtm),
        mock: MockTextMeasurer::new(),
        mtm,
        out: String::new(),
    };
    let viewport = state.runtime.viewport();
    let _ = write!(
        walk.out,
        "{{\"look\":{},\"asked\":[{},{}],\"window\":[{},{}],\"insets\":[{},{}],\"dark\":{},\"font_scale\":{},\"rtl\":{},\"tree\":",
        json::string(&look.name),
        if look.width > 0.0 { look.width } else { viewport.width },
        if look.width > 0.0 { look.height } else { viewport.height },
        viewport.width,
        viewport.height,
        viewport.safe_insets.top,
        viewport.safe_insets.bottom,
        viewport.dark_mode,
        viewport.font_scale,
        viewport.direction.is_rtl(),
    );
    #[cfg(scion_mac)]
    if let Some((width, height)) = crate::mac::built_for() {
        // Before the tree, which is the last key.
        let at = walk.out.len() - "\"tree\":".len();
        walk.out.insert_str(at, &format!("\"built_for\":[{width},{height}],"));
    }
    walk.view(window, Some(window.bounds()), false, None);
    if let Some(sheet) = super::sheet_window(state) {
        let size = sheet.bounds().size;
        let _ = write!(walk.out, ",\"sheet\":{{\"window\":[{},{}],\"tree\":", size.width, size.height);
        walk.window = &sheet;
        walk.view(&sheet, Some(sheet.bounds()), false, None);
        walk.out.push('}');
        return walk.out + "}";
    }
    walk.out.push('}');
    walk.out
}

fn overlap(a: CGRect, b: CGRect) -> Option<CGRect> {
    let (x, y) = (a.origin.x.max(b.origin.x), a.origin.y.max(b.origin.y));
    let width = (a.origin.x + a.size.width).min(b.origin.x + b.size.width) - x;
    let height = (a.origin.y + a.size.height).min(b.origin.y + b.size.height) - y;
    (width > 0.0 && height > 0.0).then(|| CGRect::new(CGPoint::new(x, y), CGSize::new(width, height)))
}

fn middle(of: CGRect) -> CGPoint {
    CGPoint::new(of.origin.x + of.size.width / 2.0, of.origin.y + of.size.height / 2.0)
}

impl Walk<'_> {
    fn rect(&mut self, name: &str, rect: CGRect) {
        let short = |v: f64| (v * 100.0).round() / 100.0;
        let (at, size) = (rect.origin, rect.size);
        let _ = write!(self.out, ",\"{name}\":[{},{},{},{}]", short(at.x), short(at.y), short(size.width), short(size.height));
    }

    fn pair(&mut self, name: &str, (first, second): (f32, f32)) {
        let _ = write!(self.out, ",\"{name}\":[{first:.2},{second:.2}]");
    }

    fn text(&mut self, name: &str, text: Option<String>) {
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            let _ = write!(self.out, ",\"{name}\":{}", json::string(&text));
        }
    }

    /// `room` is what of the window `view` can show anything in, `turned` whether something above it is transformed,
    /// and `above` the view of the nearest node above it.
    fn view(&mut self, view: &UIView, room: Option<CGRect>, turned: bool, above: Option<(NodeId, &UIView)>) {
        let node = self.mounted.get(&std::ptr::from_ref(view)).copied();
        let frame = view.convertRect_toView(view.bounds(), None);
        let window: &UIView = self.window;
        let is_window = std::ptr::eq(view, window);
        let hidden = !is_window && (view.isHidden() || view.alpha() < 0.01);
        let seen = room.filter(|_| !hidden).and_then(|room| overlap(room, frame));
        let class = view.class().name().to_string_lossy().into_owned();
        let _ = write!(self.out, "{{\"class\":{}", json::string(&class));
        self.rect("frame", frame);
        match seen {
            Some(seen) if seen != frame => self.rect("seen", seen),
            Some(_) => {}
            None => self.out.push_str(",\"seen\":null"),
        }
        if hidden {
            self.out.push_str(",\"hidden\":true");
        }
        self.spoken(view);
        if let Some(scroll) = view.downcast_ref::<UIScrollView>().filter(|scroll| scroll.isScrollEnabled()) {
            // In points of the window, as the frame is.
            let (at, content, by) = (scroll.contentOffset(), scroll.contentSize(), Self::shrunk(view));
            let at = CGPoint::new(at.x * by, at.y * by);
            self.rect("content", CGRect::new(at, CGSize::new(content.width * by, content.height * by)));
        }
        // SAFETY: reading a plain property on the main thread.
        let t = view.transform();
        let moved = (t.a, t.b, t.c, t.d, t.tx, t.ty) != (1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
        let turned = turned || moved;
        if let Some(id) = node
            && let Some(node) = self.state.runtime.get_node(id)
        {
            self.node(id, node, view, seen, turned, above);
        }
        self.own_text(view, node);

        if !hidden {
            let clips = view.clipsToBounds() || view.downcast_ref::<UIScrollView>().is_some();
            let room = if clips { seen } else { room };
            let above = node.map(|id| (id, view)).or(above);
            let children = view.subviews();
            if children.count() > 0 {
                self.out.push_str(",\"children\":[");
                for (at, child) in children.iter().enumerate() {
                    if at > 0 {
                        self.out.push(',');
                    }
                    self.view(&child, room, turned, above);
                }
                self.out.push(']');
            }
        }
        self.out.push('}');
    }

    /// What a screen reader is told.
    fn spoken(&mut self, view: &UIView) {
        // SAFETY: the informal accessibility protocol, which every `NSObject` answers, on the main thread.
        let (element, traits): (bool, UIAccessibilityTraits) =
            unsafe { (msg_send![view, isAccessibilityElement], msg_send![view, accessibilityTraits]) };
        // SAFETY: as above.
        let [label, value, hint]: [Option<Retained<NSString>>; 3] = unsafe {
            [msg_send![view, accessibilityLabel], msg_send![view, accessibilityValue], msg_send![view, accessibilityHint]]
        };
        if element {
            self.out.push_str(",\"element\":true");
        }
        self.text("label", label.map(|text| text.to_string()));
        self.text("value", value.map(|text| text.to_string()));
        self.text("hint", hint.map(|text| text.to_string()));
        // SAFETY: constants of UIKit.
        let known = unsafe {
            [
                ("button", UIAccessibilityTraitButton),
                ("link", UIAccessibilityTraitLink),
                ("header", UIAccessibilityTraitHeader),
                ("image", UIAccessibilityTraitImage),
                ("selected", UIAccessibilityTraitSelected),
                ("static-text", UIAccessibilityTraitStaticText),
                ("search-field", UIAccessibilityTraitSearchField),
                ("adjustable", UIAccessibilityTraitAdjustable),
                ("not-enabled", UIAccessibilityTraitNotEnabled),
                ("updates-frequently", UIAccessibilityTraitUpdatesFrequently),
                ("tab-bar", UIAccessibilityTraitTabBar),
            ]
        };
        let names: Vec<String> = known.iter().filter(|(_, bit)| traits & bit != 0).map(|(name, _)| json::string(name)).collect();
        if !names.is_empty() {
            let _ = write!(self.out, ",\"traits\":[{}]", names.join(","));
        }
    }

    /// How large `view` is on the screen for each point it has. UIKit draws a sheet at a part of its height a little
    /// smaller than it is: what is in it is neither cut nor too small for a finger because of that.
    fn shrunk(view: &UIView) -> f64 {
        let (own, shown) = (view.bounds().size.width, view.convertRect_toView(view.bounds(), None).size.width);
        if own > 0.0 && shown > 0.0 { shown / own } else { 1.0 }
    }

    /// The text of a view that UIKit draws, and how much room UIKit wants for it.
    fn own_text(&mut self, view: &UIView, node: Option<NodeId>) {
        if let Some(label) = view.downcast_ref::<UILabel>() {
            let text = label.text().map(|text| text.to_string()).unwrap_or_default();
            if !text.is_empty() {
                let has = label.bounds().size;
                let width = if label.numberOfLines() == 1 { f64::MAX } else { has.width };
                let wants = label.sizeThatFits(CGSize::new(width, f64::MAX));
                self.text("text", Some(text));
                self.pair("needs", (wants.width as f32, wants.height as f32));
                // SAFETY: reading the font of a label on the main thread.
                let shrinks = label.adjustsFontSizeToFitWidth();
                if wants.width > has.width + 0.5 && label.numberOfLines() == 1 && !shrinks {
                    self.out.push_str(",\"cut\":true");
                }
            }
        } else if let Some(field) = view.downcast_ref::<UITextField>() {
            let text = field.text().map(|text| text.to_string()).filter(|text| !text.is_empty());
            // What is typed into a password field is nobody's business.
            // Asked by name: a field hands this method on to another object, and the bindings refuse to send it.
            // SAFETY: a key every text field has, whose value is a number.
            let secure: Option<Retained<NSNumber>> = unsafe { msg_send![field, valueForKey: &*NSString::from_str("secureTextEntry")] };
            let secure = secure.is_some_and(|secure| secure.boolValue());
            self.text("text", if secure { text.map(|text| "\u{2022}".repeat(text.chars().count())) } else { text });
            self.text("placeholder", field.placeholder().map(|text| text.to_string()));
        } else if let Some(field) = view.downcast_ref::<UITextView>() {
            self.text("text", Some(field.text().to_string()));
        } else if let Some(button) = view.downcast_ref::<UIButton>()
            && node.is_none()
        {
            self.text("text", button.currentTitle().map(|text| text.to_string()));
        }
    }

    /// What Rust knows about the node `view` was mounted for.
    fn node(
        &mut self,
        id: NodeId,
        node: &UiNode,
        view: &UIView,
        seen: Option<CGRect>,
        turned: bool,
        above: Option<(NodeId, &UIView)>,
    ) {
        let state = self.state;
        let viewport = state.runtime.viewport();
        let _ = write!(self.out, ",\"node\":{{\"id\":{},\"kind\":\"{:?}\"", node_id_to_u64(id), node.kind);
        self.text("tag", node.tag.clone());
        if node.is_interactive() {
            self.out.push_str(",\"interactive\":true");
            // Switches, cursors and the keyboard draw themselves light or dark, whatever Scion paints around them.
            // SAFETY: reading a trait on the main thread.
            let dark = unsafe { view.traitCollection().userInterfaceStyle() } == UIUserInterfaceStyle::Dark;
            let _ = write!(self.out, ",\"dark\":{dark}");
        }
        if state.runtime.is_a11y_hidden(id) {
            self.out.push_str(",\"a11y_hidden\":true");
        }
        if state.runtime.is_inside_a11y_group(id) {
            self.out.push_str(",\"in_group\":true");
        }
        if matches!(node.resolved_layout(&viewport).container, ContainerKind::ZStack) {
            self.out.push_str(",\"zstack\":true");
        }
        if turned {
            self.out.push_str(",\"moved\":true");
        }
        // Both frames as the nearest node above has them, so that scrolling does not matter.
        if let (Some(own), Some((parent, over))) = (state.layout.frame(id), above)
            && let Some(base) = state.layout.frame(parent)
            && state.runtime.get_node(id).is_some_and(|node| is_inside(state, node, parent))
        {
            let native = view.convertRect_toView(view.bounds(), Some(over));
            let rust = CGRect::new(
                CGPoint::new(f64::from(own.x - base.x), f64::from(own.y - base.y)),
                CGSize::new(f64::from(own.width), f64::from(own.height)),
            );
            self.rect("rust", rust);
            self.rect("native", native);
        }
        if matches!(node.kind, WidgetKind::Text | WidgetKind::Button) {
            self.measured(id, node, view);
        }
        if let Some(seen) = seen.filter(|_| node.is_interactive()) {
            self.touch(id, view, seen);
        }
        self.out.push('}');
    }

    /// The text of `node` as Apple lays it out in the room it has, and as the headless audit would.
    fn measured(&mut self, id: NodeId, node: &UiNode, view: &UIView) {
        let Some(text) = node.text.clone().filter(|text| !text.is_empty()) else { return };
        let viewport = self.state.runtime.viewport();
        let traits = TextTraits::parse(node.text_style.font_family.as_deref());
        let size = node.resolved_font_size(&viewport) * traits.effective_font_scale(viewport.font_scale);
        let _ = write!(self.out, ",\"font\":{size:.2},\"weight\":{}", node.text_style.weight);
        if traits.max_lines > 0 {
            let _ = write!(self.out, ",\"max_lines\":{}", traits.max_lines);
        }
        let fit = self.state.mounter.text_fit(id, self.mtm);
        let shown = traits.effective_font_scale(viewport.font_scale) * fit.as_ref().map_or(1.0, |fit| fit.smaller);
        if shown < viewport.font_scale - 0.005 {
            self.pair("type", (shown, viewport.font_scale));
        }
        if let Some(fit) = &fit {
            let shrunk = Self::shrunk(view) as f32;
            self.pair("needs", (fit.needs.0 * shrunk, fit.needs.1 * shrunk));
            if fit.cut {
                self.out.push_str(",\"cut\":true");
            }
        }
        if traits.rich {
            self.out.push_str(",\"rich\":true");
            let plain: String = scion_layout::rich::decode(&text).iter().map(|span| span.text.as_str()).collect();
            self.text("text", Some(plain));
            return;
        }
        self.text("text", Some(text.clone()));
        let room = view.bounds().size.width as f32;
        let weight = node.text_style.weight;
        let free = TextTraits { max_lines: 0, ..traits };
        let apple = (
            self.apple.measure_with_traits(&text, size, weight, free, None).0,
            self.apple.measure_with_traits(&text, size, weight, traits, Some(room)).1,
        );
        let mock = (
            self.mock.measure_with_traits(&text, size, weight, free, None).0,
            self.mock.measure_with_traits(&text, size, weight, traits, Some(room)).1,
        );
        // One line's width, and the height in the width there is.
        self.pair("apple", apple);
        self.pair("mock", mock);
        if let Some(fit) = fit {
            let _ = write!(self.out, ",\"lines\":{}", fit.lines);
            self.text("broken", fit.broken);
        }
    }

    /// Whether a touch at `point` reaches the node `id`, or something in it. What else it reaches, if it does not.
    fn reaches(&self, id: NodeId, point: CGPoint) -> Result<(), (String, Option<Retained<UIView>>)> {
        let Some(hit) = self.window.hitTest_withEvent(point, None) else { return Err(("nothing".to_string(), None)) };
        let mut cursor = Some(hit.clone());
        while let Some(view) = cursor {
            if let Some(owner) = self.mounted.get(&Retained::as_ptr(&view)) {
                let mut inside = Some(*owner);
                while let Some(at) = inside {
                    if at == id {
                        return Ok(());
                    }
                    inside = self.state.runtime.get_node(at).and_then(|node| node.parent);
                }
                let node = self.state.runtime.get_node(*owner);
                let name = node.and_then(|node| node.tag.clone().or_else(|| node.text.clone()));
                let kind = node.map(|node| format!("{:?}", node.kind)).unwrap_or_default();
                return Err((format!("{kind} `{}`", name.unwrap_or_default()), Some(hit)));
            }
            cursor = view.superview();
        }
        Err((hit.class().name().to_string_lossy().into_owned(), Some(hit)))
    }

    /// Whether a person can bring what is covered into the open: by swiping the row it lies under, or by scrolling it
    /// from under something that does not scroll with it.
    fn comes_free(&self, id: NodeId, view: &UIView, over: Option<&UIView>) -> bool {
        let mut cursor = Some(id);
        while let Some(at) = cursor {
            if self.state.mounter.is_swipe_row(at) {
                return true;
            }
            cursor = self.state.runtime.get_node(at).and_then(|node| node.parent);
        }
        let mut cursor = view.superview();
        while let Some(at) = cursor {
            if at.downcast_ref::<UIScrollView>().is_some() {
                return over.is_none_or(|over| !over.isDescendantOfView(&at));
            }
            cursor = at.superview();
        }
        false
    }

    fn touch(&mut self, id: NodeId, view: &UIView, seen: CGRect) {
        let at = middle(seen);
        if let Err((instead, over)) = self.reaches(id, at) {
            self.text("touch_reaches", Some(instead));
            if self.comes_free(id, view, over.as_deref()) {
                self.out.push_str(",\"comes_free\":true");
            }
            return;
        }
        // Only a small control has to be asked how far around it a finger still lands on it.
        if seen.size.width >= REACH && seen.size.height >= REACH {
            return;
        }
        let far = |dx: f64, dy: f64| {
            let (mut near, mut far) = (0.0, REACH);
            while far - near > 0.5 {
                let half = f64::midpoint(near, far);
                match self.reaches(id, CGPoint::new(at.x + dx * half, at.y + dy * half)) {
                    Ok(()) => near = half,
                    Err(_) => far = half,
                }
            }
            far
        };
        let (across, down) = (far(-1.0, 0.0) + far(1.0, 0.0), far(0.0, -1.0) + far(0.0, 1.0));
        let shrunk = Self::shrunk(view);
        self.pair("touch", ((across / shrunk) as f32, (down / shrunk) as f32));
    }
}

/// Whether `node` is somewhere below `above` in the arena too. A sheet is not below what it covers.
fn is_inside(state: &IosAppState, node: &UiNode, above: NodeId) -> bool {
    let mut cursor = node.parent;
    while let Some(id) = cursor {
        if id == above {
            return true;
        }
        cursor = state.runtime.get_node(id).and_then(|node| node.parent);
    }
    false
}
