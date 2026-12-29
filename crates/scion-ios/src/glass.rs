//! What a `scion:glass` node looks like, decided without UIKit: its material, tint, shape and
//! whether it answers a touch. `mounter/glass.rs` hands the answers to the system's own effects.

use scion_core::{Corners, EventKind, MutationOp, NodeId, Runtime, ScrollAxis, WidgetKind, native};

/// The material a `scion:glass[:clear|:thin|:thick]` tag names (`GlassBlur` in `scion-ui`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlassMaterial {
    /// The system's chrome.
    Regular,
    /// The most transparent, over photos and video.
    Clear,
    /// Lighter than [`Self::Regular`].
    Thin,
    /// Heavier than [`Self::Regular`].
    Thick,
}

impl GlassMaterial {
    /// Parses a glass tag; `None` for every other tag. An option it does not know is ignored.
    #[must_use]
    pub fn parse(tag: &str) -> Option<Self> {
        let options = tag.strip_prefix(native::GLASS)?;
        if !(options.is_empty() || options.starts_with(':')) {
            return None;
        }
        let named = |option| match option {
            "clear" => Some(Self::Clear),
            "thin" => Some(Self::Thin),
            "thick" => Some(Self::Thick),
            _ => None,
        };
        Some(options.split(':').find_map(named).unwrap_or(Self::Regular))
    }

    /// The node's fill as a tint of the material, or `None` for a fill that is not there. This is what
    /// tells the thicknesses apart on iOS 26, where `UIGlassEffectStyle` has a regular and a clear one.
    #[must_use]
    pub fn tint(self, fill: u32) -> Option<u32> {
        let percent = match self {
            Self::Clear => 25,
            Self::Thin => 35,
            Self::Regular => 65,
            Self::Thick => 85,
        };
        let alpha = (fill & 0xFF) * percent / 100;
        (alpha > 0).then_some((fill & !0xFF) | alpha)
    }
}

/// How a glass node is drawn: compared before UIKit is asked for a new effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlassLook {
    /// Faded out: no effect. An effect view under alpha 1 may draw its effect wrong, or not at all.
    Gone,
    /// The system's material, tinted, reacting to touches or not.
    Material {
        /// See [`GlassMaterial::tint`].
        tint: Option<u32>,
        /// Whether it moves under a finger.
        interactive: bool,
    },
    /// Reduce Transparency is on: the fill without its alpha, or the system's background for a node
    /// that has none, because nothing may show through.
    Solid(Option<u32>),
}

impl GlassLook {
    /// The look of `material` over a node filled with `fill`, at an `opacity` that thins the tint.
    #[must_use]
    pub fn of(
        material: GlassMaterial,
        fill: u32,
        opacity: f32,
        interactive: bool,
        reduce_transparency: bool,
    ) -> Self {
        if opacity <= 0.0 {
            return Self::Gone;
        }
        if reduce_transparency {
            return Self::Solid((fill & 0xFF > 0).then_some(fill | 0xFF));
        }
        let faded = |tint: u32| (tint & !0xFF) | ((tint & 0xFF) as f32 * opacity.min(1.0)) as u32;
        Self::Material { tint: material.tint(fill).map(faded).filter(|tint| tint & 0xFF > 0), interactive }
    }
}

/// The outline of a glass node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GlassShape {
    /// Round ends, whatever the size becomes.
    Capsule,
    /// A radius for each corner: top left, top right, bottom left, bottom right.
    Fixed([f32; 4]),
}

impl GlassShape {
    /// The shape of a `width` by `height` node with this radius on these corners. Asked again for
    /// every frame: a radius that rounded the ends of a low bar does not round those of a tall one.
    #[must_use]
    pub fn of(radius: f32, corners: Corners, width: f32, height: f32) -> Self {
        if radius > 0.0 && radius * 2.0 >= height && corners == Corners::ALL {
            return Self::Capsule;
        }
        let radius = clamp_corner_radius(radius, width, height);
        let at = |corner| if corners.contains(corner) { radius } else { 0.0 };
        Self::Fixed([Corners::TOP_LEFT, Corners::TOP_RIGHT, Corners::BOTTOM_LEFT, Corners::BOTTOM_RIGHT].map(at))
    }
}

/// Whether the glass at `id` is chrome: it stays where it is while what lies under it scrolls. Liquid
/// Glass is for that layer only. Glass that scrolls with the page is a part of the content, such as a
/// card, and gets one of the system's standard materials.
#[must_use]
pub fn is_chrome(runtime: &Runtime, id: NodeId) -> bool {
    let mut at = runtime.get_node(id);
    while let Some(node) = at {
        // A menu or a dialog floats over the page it was made in.
        if node.is_overlay {
            return true;
        }
        at = node.parent.and_then(|parent| runtime.get_node(parent));
        // A strip of buttons that scrolls sideways can be chrome itself.
        if at.is_some_and(|parent| {
            matches!(parent.kind, WidgetKind::ScrollView | WidgetKind::LazyList)
                && parent.layout.scroll_axis != ScrollAxis::Horizontal
        }) {
            return false;
        }
    }
    true
}

/// Clamps a corner radius so pills/capsules get true semicircular ends: a radius larger than half
/// the shorter side renders as a pinched "football" on `CALayer`, so cap it at `min(w, h) / 2`.
/// A zero-sized view (not yet laid out) keeps the authored radius; it is re-clamped on first frame.
pub(crate) fn clamp_corner_radius(wanted: f32, width: f32, height: f32) -> f32 {
    let shorter = width.min(height);
    if shorter <= 0.0 {
        return wanted;
    }
    wanted.min(shorter / 2.0)
}

/// Whether a touch on `id` does something: it, or something in it, has a `Tap` handler.
#[must_use]
pub fn takes_taps(runtime: &Runtime, id: NodeId) -> bool {
    let mut stack = vec![id];
    while let Some(next) = stack.pop() {
        let Some(node) = runtime.get_node(next) else { continue };
        if node.event_handlers.contains_key(&EventKind::Tap) {
            return true;
        }
        stack.extend(&node.children);
    }
    false
}

/// Whether applying `op` can change what [`takes_taps`] answers. The arena is not complete when a
/// view is created: a keyed list gives its container children later.
#[must_use]
pub fn moves_taps(op: &MutationOp) -> bool {
    matches!(
        op,
        MutationOp::BindEvent { event: EventKind::Tap, .. }
            | MutationOp::AttachChild { .. }
            | MutationOp::DetachChild { .. }
            | MutationOp::DestroyView { .. }
    )
}
