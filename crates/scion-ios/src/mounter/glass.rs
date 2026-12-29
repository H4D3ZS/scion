//! `scion:glass` nodes: Liquid Glass from iOS 26 where the node is chrome, and a system blur before it
//! and for content. UIKit draws the material; what it is asked for is decided in [`crate::glass`].

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_ui_kit::{
    UIAccessibilityIsReduceTransparencyEnabled, UIBlurEffect, UIBlurEffectStyle, UIColor, UICornerConfiguration,
    UICornerRadius, UIGlassEffect, UIGlassEffectStyle, UIView, UIVisualEffectView,
};
use scion_core::{Corners, MutationOp, Runtime, native};

use super::surface::corner_mask;
use super::{IosMounter, set_continuous_corner, uicolor_from_rgba};
use crate::app::log_unsupported_once;
use crate::glass::{GlassLook, GlassMaterial, GlassShape, clamp_corner_radius, moves_taps, takes_taps};

/// Whether the system has Liquid Glass. `UICornerConfiguration` came with it.
pub(super) fn liquid_glass_available() -> bool {
    AnyClass::get(c"UIGlassEffect").is_some()
}

/// A mounted glass node. What the ops say is kept here, and UIKit hears of it only when the outcome
/// is another one.
pub(super) struct Glass {
    pub(super) view: Retained<UIVisualEffectView>,
    /// The effect view's `contentView`: children and paint go in it, over the material.
    pub(super) content: Retained<UIView>,
    /// Whether the material is Liquid Glass.
    liquid: bool,
    /// The line along the top of a bar of blur, one pixel high. Liquid Glass draws its own edge.
    hairline: Option<Retained<UIView>>,
    material: GlassMaterial,
    fill: Cell<u32>,
    radius: Cell<f32>,
    corners: Cell<Corners>,
    interactive: Cell<bool>,
    opacity: Cell<f32>,
    scale: Cell<f32>,
    size: Cell<(f32, f32)>,
    /// The look and the outline (with its radius on a layer) the view has now.
    shown: Cell<Option<GlassLook>>,
    outline: Cell<Option<(GlassShape, f32)>>,
}

impl Glass {
    /// The effect waits for [`Self::render`], after the ops that style the node. `chrome` is what
    /// [`is_chrome`](crate::glass::is_chrome) says of it, which holds as long as the node does.
    pub(super) fn new(material: GlassMaterial, chrome: bool, mtm: MainThreadMarker) -> Self {
        let has_liquid = liquid_glass_available();
        if has_liquid && !chrome {
            let why = "Liquid Glass is for chrome over content; glass that scrolls with the page is a system material";
            if native::refuse(native::GLASS, why) {
                log_unsupported_once(&format!("`{}`: {why}", native::GLASS));
            }
        }
        let liquid = has_liquid && chrome;
        let view = UIVisualEffectView::initWithEffect(mtm.alloc(), None);
        let content = view.contentView();
        let hairline = (chrome && !liquid).then(|| {
            let line = UIView::initWithFrame(mtm.alloc(), CGRect::ZERO);
            // A colour of the system's, which follows light and dark by itself.
            line.setBackgroundColor(Some(&UIColor::separatorColor()));
            line.setUserInteractionEnabled(false);
            content.addSubview(&line);
            line
        });
        Self {
            view,
            content,
            liquid,
            hairline,
            material,
            fill: Cell::new(0),
            radius: Cell::new(0.0),
            corners: Cell::new(Corners::ALL),
            interactive: Cell::new(false),
            opacity: Cell::new(1.0),
            scale: Cell::new(1.0),
            size: Cell::new((0.0, 0.0)),
            shown: Cell::new(None),
            outline: Cell::new(None),
        }
    }

    pub(super) fn is_liquid(&self) -> bool {
        self.liquid
    }

    pub(super) fn set_fill(&self, fill: u32) {
        self.fill.set(fill);
    }

    pub(super) fn set_radius(&self, radius: f32) {
        self.radius.set(radius);
    }

    pub(super) fn set_corners(&self, corners: Corners) {
        self.corners.set(corners);
    }

    /// Fades the content; the effect follows in [`Self::render`]. UIKit wants the effect view itself
    /// at alpha 1, and animates an effect that comes or goes inside an animation block.
    pub(super) fn set_opacity(&self, opacity: f32) {
        self.opacity.set(opacity);
        self.content.setAlpha(opacity.into());
        self.view.setAlpha(1.0);
    }

    pub(super) fn opacity(&self) -> f32 {
        self.opacity.get()
    }

    /// Fades the whole view, for an opacity that arrives frame by frame: an effect has no strength
    /// to set, so it would be there in full until the last frame and then gone.
    pub(super) fn fade_whole(&self, opacity: f32) {
        self.set_opacity(1.0);
        self.view.setAlpha(opacity.into());
    }

    /// Shapes the node for a radius that is being animated.
    pub(super) fn morph(&self, radius: f32) {
        self.radius.set(radius.max(0.0));
        let (width, height) = self.size.get();
        self.fit(width, height);
    }

    /// Draws the border an author asked for, over the material's own edge.
    pub(super) fn set_border(&self, width: f32, color: u32) {
        let layer = self.content.layer();
        layer.setBorderWidth(width.max(0.0).into());
        // SAFETY: the `UIColor` is alive for the duration of the `CGColor()` borrow.
        layer.setBorderColor((width > 0.0).then(|| unsafe { uicolor_from_rgba(color).CGColor() }).as_deref());
    }

    /// Says that a shadow on glass is not drawn: under the material it would show through, and before
    /// iOS 26 it would be cut off with the blur.
    pub(super) fn refuse_shadow(&self) {
        let why = "the material has the system's own depth";
        if native::refuse(native::GLASS, why) {
            log_unsupported_once(&format!("a shadow on `{}`: {why}", native::GLASS));
        }
    }

    /// Mounts a child, under the hairline.
    pub(super) fn insert(&self, child: &UIView, index: isize) {
        self.content.insertSubview_atIndex(child, index);
        if let Some(line) = &self.hairline {
            self.content.bringSubviewToFront(line);
        }
    }

    /// Shapes the node for a frame of this size. Inside an animation block, UIKit animates it.
    pub(super) fn fit(&self, width: f32, height: f32) {
        self.size.set((width, height));
        self.fit_hairline();
        let shape = GlassShape::of(self.radius.get(), self.corners.get(), width, height);
        // A layer's capsule is a number, and another one at another size.
        let on_layer = if self.is_liquid() { 0.0 } else { clamp_corner_radius(self.radius.get(), width, height) };
        if self.outline.replace(Some((shape, on_layer))) == Some((shape, on_layer)) {
            return;
        }
        if !self.is_liquid() {
            // The content has them for its border; the view cuts the blur and the children to them.
            for layer in [self.view.layer(), self.content.layer()] {
                set_continuous_corner(&layer, on_layer);
                layer.setMaskedCorners(corner_mask(self.corners.get()));
            }
            self.view.setClipsToBounds(on_layer > 0.0);
            return;
        }
        let configuration = match shape {
            GlassShape::Capsule => UICornerConfiguration::capsuleConfiguration(),
            GlassShape::Fixed(radii) => {
                let [top_left, top_right, bottom_left, bottom_right] =
                    radii.map(|radius| UICornerRadius::fixedRadius(radius.into()));
                UICornerConfiguration::configurationWithTopLeftRadius_topRightRadius_bottomLeftRadius_bottomRightRadius(
                    Some(&top_left),
                    Some(&top_right),
                    Some(&bottom_left),
                    Some(&bottom_right),
                )
            }
        };
        self.view.setCornerConfiguration(&configuration);
        // The content is a view of its own, with the border and, when there is no material, the fill.
        self.content.setCornerConfiguration(&configuration);
    }

    fn fit_hairline(&self) {
        if let Some(line) = &self.hairline {
            let height = 1.0 / CGFloat::from(self.scale.get().max(1.0));
            line.setFrame(CGRect::new(CGPoint::ZERO, CGSize::new(self.size.get().0.into(), height)));
        }
    }

    /// Gives the view the effect and the paint of its current state, if they are not what it has.
    pub(super) fn render(&self) {
        // The tint of a blur is painted on the content, which has the opacity already.
        let opacity = if self.is_liquid() { self.opacity.get() } else { self.opacity.get().ceil() };
        let look = GlassLook::of(
            self.material,
            self.fill.get(),
            opacity,
            self.interactive.get() && self.is_liquid(),
            UIAccessibilityIsReduceTransparencyEnabled(),
        );
        if self.shown.replace(Some(look)) == Some(look) {
            return;
        }
        match look {
            GlassLook::Gone => {
                self.view.setEffect(None);
                self.content.setBackgroundColor(None);
            }
            GlassLook::Material { tint, interactive } if self.is_liquid() => {
                let style = match self.material {
                    GlassMaterial::Clear => UIGlassEffectStyle::Clear,
                    _ => UIGlassEffectStyle::Regular,
                };
                let effect = UIGlassEffect::effectWithStyle(style, self.view.mtm());
                effect.setInteractive(interactive);
                effect.setTintColor(tint.map(uicolor_from_rgba).as_deref());
                self.view.setEffect(Some(&effect));
                self.content.setBackgroundColor(None);
            }
            GlassLook::Material { tint, .. } => {
                let style = match self.material {
                    GlassMaterial::Regular => UIBlurEffectStyle::SystemChromeMaterial,
                    GlassMaterial::Clear => UIBlurEffectStyle::SystemUltraThinMaterial,
                    GlassMaterial::Thin => UIBlurEffectStyle::SystemThinMaterial,
                    GlassMaterial::Thick => UIBlurEffectStyle::SystemThickMaterial,
                };
                self.view.setEffect(Some(&UIBlurEffect::effectWithStyle(style, self.view.mtm())));
                self.content.setBackgroundColor(tint.map(uicolor_from_rgba).as_deref());
            }
            GlassLook::Solid(fill) => {
                self.view.setEffect(None);
                let fill = fill.map_or_else(UIColor::systemBackgroundColor, uicolor_from_rgba);
                self.content.setBackgroundColor(Some(&fill));
            }
        }
    }
}

/// Sets the opacity of a node's view, glass or not. Inside an animation block, UIKit animates it.
pub(super) fn set_opacity(view: &UIView, glass: Option<&Glass>, opacity: f32) {
    let opacity = opacity.clamp(0.0, 1.0);
    match glass {
        Some(glass) => {
            glass.set_opacity(opacity);
            glass.render();
        }
        None => view.setAlpha(opacity.into()),
    }
}

impl IosMounter {
    /// Renders the glass a batch of ops has styled, once, whatever the number of ops.
    pub(super) fn settle_glass(&self, ops: &[MutationOp], runtime: &Runtime) {
        if self.glass.is_empty() {
            return;
        }
        let scale = runtime.viewport().scale_factor;
        let taps = ops.iter().any(moves_taps);
        for (&id, glass) in &self.glass {
            if taps {
                glass.interactive.set(takes_taps(runtime, id));
            }
            if glass.scale.replace(scale) != scale {
                glass.fit_hairline();
            }
            glass.render();
        }
    }

    /// Draws every glass node again after Reduce Transparency was turned on or off.
    pub(crate) fn refresh_glass(&self) {
        self.glass.values().chain(self.ghost_glass.values()).for_each(|glass| glass.render());
    }
}
