//! Shadow, gradient and corner choice of a node (`MutationOp::SetSurface`), on the view's own
//! layer: Core Animation draws all three, nothing is rasterized here.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{ClassType, msg_send};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGColor;
use objc2_foundation::{NSArray, NSObjectNSKeyValueCoding, NSString};
use objc2_quartz_core::{
    CABasicAnimation, CACornerMask, CAGradientLayer, CALayer, CAMediaTiming, CAMediaTimingFunction, CATransaction,
    kCAGradientLayerAxial, kCAGradientLayerRadial, kCAMediaTimingFunctionEaseInEaseOut,
};
use objc2_ui_kit::{UIBezierPath, UIRectCorner};
use scion_core::{Corners, Gradient, GradientShape, NodeId, Shadow, SurfaceStyle, WidgetKind};

use super::{IosMounter, clamp_corner_radius, number_array, set_continuous_corner, uicolor_from_rgba};

/// A node's surface and the layer that paints its gradient.
#[derive(Default)]
pub(super) struct Surface {
    pub(super) style: SurfaceStyle,
    gradient: Option<Retained<CAGradientLayer>>,
}

fn cg_color(rgba: u32) -> Retained<CGColor> {
    // SAFETY: the returned colour is retained, so it outlives the `UIColor` it was read from.
    unsafe { uicolor_from_rgba(rgba).CGColor() }
}

pub(super) fn corner_mask(corners: Corners) -> CACornerMask {
    CACornerMask::from_bits_retain(corners.bits().into())
}

/// The outline a shadow is cast from: the box, grown by the spread, with its own corners.
fn shadow_outline(width: f32, height: f32, radius: f32, corners: Corners, spread: f32) -> Retained<UIBezierPath> {
    let rect = CGRect::new(
        CGPoint::new((-spread).into(), (-spread).into()),
        CGSize::new((width + 2.0 * spread).max(0.0).into(), (height + 2.0 * spread).max(0.0).into()),
    );
    let radius = if radius > 0.0 { (radius + spread).max(0.0) } else { 0.0 };
    UIBezierPath::bezierPathWithRoundedRect_byRoundingCorners_cornerRadii(
        rect,
        UIRectCorner::from_bits_retain(corners.bits().into()),
        CGSize::new(radius.into(), radius.into()),
    )
}

fn paint_gradient(layer: &CAGradientLayer, gradient: &Gradient) {
    let colors: Vec<_> = gradient.stops.iter().map(|s| cg_color(s.color_rgba)).collect();
    let pointers: Vec<*const AnyObject> = colors.iter().map(|c| (&raw const **c).cast()).collect();
    // SAFETY: every `CGColor` outlives the array's construction, which retains it, and `setColors:`
    // takes an array of them. The type names are immutable QuartzCore constants.
    unsafe {
        let array: Retained<NSArray<AnyObject>> =
            msg_send![<NSArray<AnyObject>>::class(), arrayWithObjects: pointers.as_ptr(), count: pointers.len()];
        layer.setColors(Some(&array));
        layer.setType(match gradient.shape {
            GradientShape::Linear { .. } => kCAGradientLayerAxial,
            GradientShape::Radial { .. } => kCAGradientLayerRadial,
        });
    }
    let positions: Vec<f64> = gradient.stops.iter().map(|s| s.position.into()).collect();
    layer.setLocations(Some(&number_array(&positions)));
}

impl IosMounter {
    pub(super) fn set_surface(&mut self, id: NodeId, style: &SurfaceStyle) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        let glass = self.glass.get(&id);
        // A gradient on glass lies over the material, not under it.
        let host = glass.map_or_else(|| view.layer(), |glass| glass.content.layer());
        let surface = self.surfaces.entry(id).or_default();
        match &style.gradient {
            Some(gradient) => {
                let layer = surface.gradient.get_or_insert_with(|| {
                    let layer = CAGradientLayer::new();
                    host.insertSublayer_atIndex(&layer, 0);
                    // Its place in the list is not enough: UIKit puts a child that is attached later at the same place, and
                    // the gradient then lies over it.
                    layer.setZPosition(-1.0);
                    layer
                });
                paint_gradient(layer, gradient);
            }
            None => {
                if let Some(layer) = surface.gradient.take() {
                    layer.removeFromSuperlayer();
                }
            }
        }
        surface.style = style.clone();
        if let Some(glass) = glass {
            glass.set_corners(style.corners);
            if style.shadow.as_ref().is_some_and(Shadow::is_visible) {
                glass.refuse_shadow();
            }
            self.applied_corners.borrow_mut().remove(&id);
        } else {
            host.setMaskedCorners(corner_mask(style.corners));
            self.restyle_shadow(id);
        }
        self.fit_corners(id, None);
    }

    /// The shadow `id` casts, if any.
    fn shadow_of(&self, id: NodeId) -> Option<Shadow> {
        self.surfaces
            .get(&id)
            .and_then(|s| s.style.shadow)
            .filter(Shadow::is_visible)
            // What holds its content by clipping it cannot also draw outside its bounds.
            .filter(|_| !self.always_clips(id) && !self.glass.contains_key(&id))
    }

    fn always_clips(&self, id: NodeId) -> bool {
        self.clipped.contains(&id)
            || matches!(
                self.kinds.get(&id),
                Some(
                    WidgetKind::PlatformView
                        | WidgetKind::WebView
                        | WidgetKind::Image
                        | WidgetKind::ScrollView
                        | WidgetKind::LazyList
                )
            )
    }

    /// Puts the node's shadow on its layer, and clips to its rounded corners only without one.
    pub(super) fn restyle_shadow(&self, id: NodeId) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        let layer = view.layer();
        let shadow = self.shadow_of(id);
        if let Some(s) = shadow {
            layer.setShadowColor(Some(&cg_color(s.color_rgba | 0xFF)));
            layer.setShadowOpacity((s.color_rgba & 0xFF) as f32 / 255.0);
            // A layer's shadow radius is the standard deviation: half the blur.
            layer.setShadowRadius((s.blur.max(0.0) / 2.0).into());
            layer.setShadowOffset(CGSize::new(s.x.into(), s.y.into()));
        } else {
            layer.setShadowOpacity(0.0);
            layer.setShadowPath(None);
        }
        // The outline is laid again even if the box keeps its size.
        self.applied_corners.borrow_mut().remove(&id);
        let rounded = self.corner_radii.get(&id).is_some_and(|&r| r > 0.0);
        view.setClipsToBounds((rounded && shadow.is_none()) || self.always_clips(id));
    }

    /// Fits corner radius, shadow outline and gradient to the node's frame, over `duration`
    /// seconds if the frame itself animates.
    pub(super) fn fit_corners(&self, id: NodeId, duration: Option<f64>) {
        let (Some(view), Some(frame)) = (self.views.get(&id), self.applied_frames.borrow().get(&id).copied()) else {
            return;
        };
        let glass = self.glass.get(&id);
        if let Some(glass) = glass {
            glass.fit(frame.width, frame.height);
        }
        let surface = self.surfaces.get(&id);
        let shadow = self.shadow_of(id);
        let gradient = surface.and_then(|s| Some((s.gradient.as_ref()?, s.style.gradient.as_ref()?)));
        let wanted = self.corner_radii.get(&id).copied();
        if wanted.is_none() && shadow.is_none() && gradient.is_none() {
            return;
        }
        // True capsule: never let the radius exceed half the shorter side.
        let radius = clamp_corner_radius(wanted.unwrap_or(0.0), frame.width, frame.height);
        let sized = shadow.is_some() || gradient.is_some();
        let key = if sized { (radius, frame.width, frame.height) } else { (radius, 0.0, 0.0) };
        if self.applied_corners.borrow_mut().insert(id, key) == Some(key) {
            return;
        }
        let layer = view.layer();
        if wanted.is_some() && glass.is_none() {
            set_continuous_corner(&layer, radius);
        }
        let corners = surface.map_or(Corners::ALL, |s| s.style.corners);
        if let Some(s) = shadow {
            let path = shadow_outline(frame.width, frame.height, radius, corners, s.spread).CGPath();
            if let Some(duration) = duration {
                animate_shadow_path(&layer, duration);
            }
            layer.setShadowPath(Some(&path));
        }
        if let Some((paint, gradient)) = gradient {
            CATransaction::begin();
            CATransaction::setDisableActions(duration.is_none());
            CATransaction::setAnimationDuration(duration.unwrap_or(0.0));
            paint.setFrame(CGRect::new(CGPoint::ZERO, CGSize::new(frame.width.into(), frame.height.into())));
            set_continuous_corner(paint, radius);
            paint.setMaskedCorners(corner_mask(corners));
            let (start, end) = gradient.shape.unit_points(frame.width, frame.height);
            paint.setStartPoint(CGPoint::new(start.0.into(), start.1.into()));
            paint.setEndPoint(CGPoint::new(end.0.into(), end.1.into()));
            CATransaction::commit();
        }
    }

    /// Keeps a gradient's corners on its host's while an animation drives them.
    pub(super) fn follow_corner(&self, id: NodeId, radius: CGFloat) {
        if let Some(layer) = self.surfaces.get(&id).and_then(|s| s.gradient.as_ref()) {
            layer.setCornerRadius(radius);
        }
    }
}

/// `shadowPath` has no implicit animation: starts one from the outline now on `layer` to the one
/// about to be set.
fn animate_shadow_path(layer: &CALayer, duration: CGFloat) {
    let key = NSString::from_str("shadowPath");
    let Some(from) = layer.valueForKey(&key) else {
        return;
    };
    let animation = CABasicAnimation::animationWithKeyPath(Some(&key));
    // SAFETY: `from` is the layer's own `shadowPath`, the type the animation expects; the timing
    // name is an immutable QuartzCore constant.
    unsafe {
        animation.setFromValue(Some(&from));
        animation.setTimingFunction(Some(&CAMediaTimingFunction::functionWithName(
            kCAMediaTimingFunctionEaseInEaseOut,
        )));
    }
    animation.setDuration(duration);
    layer.addAnimation_forKey(&animation, Some(&key));
}
