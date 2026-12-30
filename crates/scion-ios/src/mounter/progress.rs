//! The progress bar: `UIProgressView`, as high as Rust says and in the app's colours, and one that moves
//! while nobody knows how long it will take, which UIKit has none of.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSNumber, NSObject, NSString};
use objc2_quartz_core::{CABasicAnimation, CALayer, CAMediaTiming, CATransaction};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIAccessibilityIsReduceMotionEnabled, UIColor, UIProgressView, UIResponder, UIView,
};
use scion_core::ProgressValue;

use super::any_ref;

/// How much of the bar the moving part covers.
const PART: f64 = 0.35;

pub(super) struct ProgressIvars {
    /// The height Rust computed. UIKit asks the view for its height, and has 4 points for an answer.
    height: Cell<f64>,
    /// What moves, while the length is unknown, and the width it moves in.
    part: Cell<Option<Retained<CALayer>>>,
    moves_in: Cell<f64>,
}

define_class!(
    #[unsafe(super(UIProgressView, UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionProgressView"]
    #[ivars = ProgressIvars]
    pub(super) struct ScionProgressView;

    unsafe impl NSObjectProtocol for ScionProgressView {}

    impl ScionProgressView {
        #[unsafe(method(sizeThatFits:))]
        fn size_that_fits(&self, size: CGSize) -> CGSize {
            // SAFETY: `sizeThatFits:` of the superclass.
            let own: CGSize = unsafe { msg_send![super(self), sizeThatFits: size] };
            let height = self.ivars().height.get();
            if height > 0.0 { CGSize::new(own.width, height) } else { own }
        }

        #[unsafe(method(layoutSubviews))]
        fn layout_subviews(&self) {
            // SAFETY: `layoutSubviews` of the superclass.
            let _: () = unsafe { msg_send![super(self), layoutSubviews] };
            self.run(false);
        }

        /// Core Animation drops what moves when the app goes to the background or the view leaves the window.
        #[unsafe(method(didMoveToWindow))]
        fn did_move_to_window(&self) {
            // SAFETY: `didMoveToWindow` of the superclass.
            let _: () = unsafe { msg_send![super(self), didMoveToWindow] };
            self.run(true);
        }
    }
);

impl ScionProgressView {
    pub(super) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let ivars = ProgressIvars { height: Cell::new(0.0), part: Cell::new(None), moves_in: Cell::new(0.0) };
        let this = mtm.alloc::<Self>().set_ivars(ivars);
        // SAFETY: `initWithFrame:` is `UIView`'s designated initializer.
        unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] }
    }

    /// To be called before the frame is set.
    pub(super) fn set_height(&self, height: f64) {
        self.ivars().height.set(height);
    }

    /// The colour of what is done and of what is left. `None` leaves the one there is.
    pub(super) fn set_colors(&self, done: Option<&UIColor>, rest: Option<&UIColor>) {
        if done.is_some() {
            self.setProgressTintColor(done);
            self.run(true);
        }
        if rest.is_some() {
            self.setTrackTintColor(rest);
        }
    }

    pub(super) fn show(&self, value: ProgressValue) {
        let mtm = self.mtm();
        match value {
            ProgressValue::Determinate(fraction) => {
                if let Some(part) = self.ivars().part.take() {
                    part.removeFromSuperlayer();
                    self.setAccessibilityValue(None, mtm);
                }
                self.setProgress(fraction.clamp(0.0, 1.0));
            }
            ProgressValue::Indeterminate => {
                self.setProgress(0.0);
                let part = self.ivars().part.take().unwrap_or_else(|| {
                    let part = CALayer::new();
                    self.layer().addSublayer(&part);
                    self.setClipsToBounds(true);
                    // UIKit would say "0 per cent", which nobody has said.
                    self.setAccessibilityValue(Some(&NSString::new()), mtm);
                    part
                });
                self.ivars().part.set(Some(part));
                self.run(true);
            }
        }
    }

    /// Has the part move from one end to the other, for as long as there is one. `again` is for when it was
    /// stopped, or has another colour.
    fn run(&self, again: bool) {
        let ivars = self.ivars();
        let Some(part) = ivars.part.take() else { return };
        let size = self.bounds().size;
        if (again || ivars.moves_in.get() != size.width) && size.width > 0.0 {
            ivars.moves_in.set(size.width);
            let color = self.progressTintColor().or_else(|| self.tintColor());
            let (width, middle) = (size.width * PART, size.height / 2.0);
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            part.setBounds(CGRect::new(CGPoint::ZERO, CGSize::new(width, size.height)));
            part.setCornerRadius(middle);
            // SAFETY: the colour is alive for the duration of the `CGColor()` borrow.
            part.setBackgroundColor(color.as_deref().map(|color| unsafe { color.CGColor() }).as_deref());
            part.setPosition(CGPoint::new(size.width / 2.0, middle));
            CATransaction::commit();
            // For someone who asked for less motion it stays where it is, and fades instead.
            let (path, from, to) = if UIAccessibilityIsReduceMotionEnabled() {
                ("opacity", 1.0, 0.35)
            } else {
                ("position.x", -width / 2.0, size.width + width / 2.0)
            };
            let path = NSString::from_str(path);
            let run = CABasicAnimation::animationWithKeyPath(Some(&path));
            // SAFETY: both key paths take numbers.
            unsafe {
                run.setFromValue(Some(any_ref(&*NSNumber::numberWithDouble(from))));
                run.setToValue(Some(any_ref(&*NSNumber::numberWithDouble(to))));
            }
            run.setDuration(1.3);
            run.setRepeatCount(f32::INFINITY);
            run.setAutoreverses(UIAccessibilityIsReduceMotionEnabled());
            run.setRemovedOnCompletion(false);
            crate::pacing::pace_ambient_animation(&run);
            part.removeAllAnimations();
            part.addAnimation_forKey(&run, Some(&path));
        }
        ivars.part.set(Some(part));
    }
}
