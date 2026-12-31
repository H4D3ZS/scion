//! A page that grows out of the card that opened it, follows a finger back, and goes into the card again
//! ([`MotionKind::OpenFrom`](scion_layout::motion::MotionKind::OpenFrom)).
//!
//! The page is moved and made smaller by its transform and cut by a mask view. Where it is at a moment comes from
//! [`scion_layout::motion::page`]. While a finger holds it, that is set directly. A flight is worked out once, as keyframes
//! for the render server, so no Rust runs while it plays; and as the same arithmetic says where it is at any time, a finger or
//! a tap on Back catches it in mid-air.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_core_foundation::{CGAffineTransform, CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use objc2_quartz_core::{CACurrentMediaTime, CALayer, CATransaction, kCACornerCurveContinuous};
use objc2_ui_kit::{UIColor, UIView};
use scion_layout::motion::page::{Area, PageFlight, PagePose, hand_over};
use scion_layout::motion::{Spring, spring_settle_time};

use super::motion::keyframes;

/// How many keyframes a second of flight has. The render server fills in what is between them.
const KEYFRAMES_A_SECOND: f32 = 60.0;

/// What is at the end of a flight that is not the page's own place.
#[derive(Clone, Copy)]
enum Far {
    /// The card. Page and card change over there.
    Card,
    /// Where a finger left the page, which is seen all the way.
    Hand,
    /// Nothing: the card is not to be seen, and the page fades.
    Nothing,
}

/// The way between a page and its card.
pub(super) struct Way {
    card: Retained<UIView>,
    /// What the page shares with the card. `None`: nothing in particular.
    picture: Option<Retained<UIView>>,
    spring: Cell<Spring>,
    pose: Cell<PagePose>,
    /// The flight under way, and when it began.
    flight: Cell<Option<(PageFlight, f64)>>,
    /// The pose in which a finger took the page, and where.
    held: Cell<Option<(PagePose, (f32, f32))>>,
    /// How fast a finger let it go, until a flight has taken that over.
    speed: Cell<(f32, f32)>,
    /// How opaque the card is by itself, while it is hidden.
    card_alpha: Cell<Option<CGFloat>>,
    /// Counts the flights, so that the end of one that was caught is told from the end of the last.
    turn: Cell<u32>,
    /// The layers that a flight has animations on, with their keys.
    moving: RefCell<Vec<(Retained<CALayer>, &'static str)>>,
}

fn size_of(page: &UIView) -> (f32, f32) {
    let size = page.bounds().size;
    (size.width as f32, size.height as f32)
}

fn area(rect: CGRect) -> Area {
    [rect.origin.x as f32, rect.origin.y as f32, rect.size.width as f32, rect.size.height as f32]
}

impl Way {
    pub(super) fn new(page: &UIView, card: Retained<UIView>, picture: Option<Retained<UIView>>, spring: Spring) -> Rc<Self> {
        Rc::new(Self {
            card,
            picture,
            spring: Cell::new(spring),
            pose: Cell::new(PagePose::open(size_of(page))),
            flight: Cell::new(None),
            held: Cell::new(None),
            speed: Cell::new((0.0, 0.0)),
            card_alpha: Cell::new(None),
            turn: Cell::new(0),
            moving: RefCell::new(Vec::new()),
        })
    }

    /// The card, measured from where the page is laid out, or `None` when it is not to be seen any more.
    fn card_area(&self, page: &UIView) -> Option<Area> {
        let around = page.superview()?;
        self.card.window()?;
        let mut view = Some(self.card.clone());
        while let Some(at) = view {
            if at.isHidden() {
                return None;
            }
            view = at.superview().filter(|parent| !std::ptr::eq(Retained::as_ptr(parent), Retained::as_ptr(&around)));
        }
        let (rect, middle, size) =
            (self.card.convertRect_toView(self.card.bounds(), Some(&around)), page.center(), page.bounds().size);
        let mut card = area(rect);
        card[0] -= (middle.x - size.width / 2.0) as f32;
        card[1] -= (middle.y - size.height / 2.0) as f32;
        let (width, height) = size_of(page);
        let on_screen = card[0] < width && card[1] < height && card[0] + card[2] > 0.0 && card[1] + card[3] > 0.0;
        (on_screen && card[2] >= 1.0 && card[3] >= 1.0).then_some(card)
    }

    /// The pose of the page on its card, or without one near where it is, and what is seen of the page there.
    fn on_card(&self, page: &UIView, now: PagePose) -> (PagePose, Far) {
        let size = size_of(page);
        let Some(card) = self.card_area(page) else {
            return (now.away(size), Far::Nothing);
        };
        let picture = self.picture.as_ref().map(|picture| area(picture.convertRect_toView(picture.bounds(), Some(page))));
        (PagePose::on_card(size, picture, card, self.card.layer().cornerRadius() as f32), Far::Card)
    }

    /// Where the page is now, and how fast what is seen of it moves.
    fn now(&self) -> (PagePose, (f32, f32)) {
        match self.flight.get() {
            Some((flight, began)) => {
                let secs = (CACurrentMediaTime() - began).max(0.0) as f32;
                if secs >= spring_settle_time(flight.spring) { (flight.to, (0.0, 0.0)) } else { (flight.at(secs), flight.speed(secs)) }
            }
            None => (self.pose.get(), self.speed.get()),
        }
    }

    /// Lets the page grow out of its card.
    pub(super) fn open_out(self: &Rc<Self>, page: &UIView, mtm: MainThreadMarker) {
        let open = PagePose::open(size_of(page));
        let (from, far) = self.on_card(page, open);
        self.fly(page, PageFlight::new(from, open, self.spring.get(), (0.0, 0.0), false), far, mtm);
    }

    /// Lets the page go back into its card, from wherever it is.
    pub(super) fn close(self: &Rc<Self>, page: &UIView, spring: Spring, mtm: MainThreadMarker) {
        let (from, speed) = self.now();
        let (to, far) = self.on_card(page, from);
        self.fly(page, PageFlight::new(from, to, spring, speed, true), far, mtm);
    }

    /// Whether a finger holds the page.
    pub(super) fn is_held(&self) -> bool {
        self.held.get().is_some()
    }

    /// Whether the page is on its way.
    pub(super) fn is_flying(&self) -> bool {
        self.flight.get().is_some()
    }

    /// A finger takes the page at `at`, measured from where the page is laid out.
    pub(super) fn take(&self, page: &UIView, at: (f32, f32), mtm: MainThreadMarker) {
        let (pose, _) = self.now();
        self.stop();
        self.hide_card();
        page.setAlpha(1.0);
        self.held.set(Some((pose, at)));
        self.show(page, pose, mtm);
    }

    /// The finger has moved by `by` since it took the page.
    pub(super) fn drag(&self, page: &UIView, by: (f32, f32), mtm: MainThreadMarker) {
        if let Some((pose, at)) = self.held.get() {
            self.show(page, pose.dragged(size_of(page), at, by), mtm);
        }
    }

    /// The finger lets the page go, at `speed` points a second. Whoever hears of it closes the page, or else [`Self::settle`].
    pub(super) fn let_go(&self, speed: (f32, f32)) {
        self.held.set(None);
        self.speed.set(speed);
    }

    /// Has the page go back to its place from where the finger left it.
    pub(super) fn settle(self: &Rc<Self>, page: &UIView, mtm: MainThreadMarker) {
        let (from, speed) = self.now();
        let open = PagePose::open(size_of(page));
        self.fly(page, PageFlight::new(from, open, self.spring.get(), speed, false), Far::Hand, mtm);
    }

    /// Ends whatever the page does, and leaves it in its place with its card back: something else moves it from here.
    pub(super) fn finish(&self, page: &UIView) {
        if self.flight.get().is_none() && self.held.take().is_none() {
            return;
        }
        self.stop();
        self.rest(page);
    }

    /// The page goes: its card is what it was.
    pub(super) fn detach(&self) {
        self.stop();
        self.show_card();
    }

    fn hide_card(&self) {
        if self.card_alpha.get().is_none() {
            self.card_alpha.set(Some(self.card.alpha()));
        }
        self.card.setAlpha(0.0);
    }

    fn show_card(&self) {
        if let Some(alpha) = self.card_alpha.take() {
            self.card.setAlpha(alpha);
        }
    }

    /// Takes the animations off. The turn goes first: taking them off tells the flight that it is over.
    fn stop(&self) {
        self.turn.set(self.turn.get().wrapping_add(1));
        self.flight.set(None);
        for (layer, key) in self.moving.take() {
            layer.removeAnimationForKey(&NSString::from_str(key));
        }
    }

    fn rest(&self, page: &UIView) {
        page.setMaskView(None);
        page.setTransform(CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 });
        self.pose.set(PagePose::open(size_of(page)));
        self.speed.set((0.0, 0.0));
        self.show_card();
    }

    /// Draws the page in `pose`.
    fn show(&self, page: &UIView, pose: PagePose, mtm: MainThreadMarker) {
        self.pose.set(pose);
        let scale = CGFloat::from(pose.scale);
        page.setTransform(CGAffineTransform {
            a: scale,
            b: 0.0,
            c: 0.0,
            d: scale,
            tx: CGFloat::from(pose.x),
            ty: CGFloat::from(pose.y),
        });
        let mask = page.maskView().unwrap_or_else(|| {
            let mask = UIView::new(mtm);
            mask.setBackgroundColor(Some(&UIColor::blackColor()));
            // SAFETY: immutable QuartzCore constant.
            mask.layer().setCornerCurve(unsafe { kCACornerCurveContinuous });
            page.setMaskView(Some(&mask));
            mask
        });
        let ([left, top, width, height], radius) = pose.mask(size_of(page));
        mask.setFrame(CGRect::new(
            CGPoint::new(left.into(), top.into()),
            CGSize::new(width.into(), height.into()),
        ));
        mask.layer().setCornerRadius(radius.into());
    }

    /// Plays a flight, whose end away from the page's own place is `far`.
    fn fly(self: &Rc<Self>, page: &UIView, flight: PageFlight, far: Far, mtm: MainThreadMarker) {
        self.stop();
        let turn = self.turn.get();
        let size = size_of(page);
        let secs = spring_settle_time(flight.spring);
        let frames = (secs * KEYFRAMES_A_SECOND).ceil().max(2.0) as usize;

        self.hide_card();
        let card_alpha = self.card_alpha.get().unwrap_or(1.0);
        self.show(page, flight.to, mtm);
        page.setAlpha(if flight.leaves { 0.0 } else { 1.0 });
        if flight.leaves {
            self.show_card();
        }

        let mut times = Vec::with_capacity(frames + 1);
        let mut tracks: [Vec<f64>; 10] = std::array::from_fn(|_| Vec::with_capacity(frames + 1));
        for frame in 0..=frames {
            let part = frame as f32 / frames as f32;
            let gone = flight.part(secs * part);
            let pose = flight.from.toward(flight.to, gone);
            let ([left, top, width, height], radius) = pose.mask(size);
            // How near the card it is, from whichever end.
            let near = if flight.leaves { gone } else { 1.0 - gone };
            let (page, card) = match far {
                Far::Card => hand_over(near),
                Far::Hand => (1.0, 0.0),
                Far::Nothing => ((1.0 - near).clamp(0.0, 1.0), 1.0),
            };
            times.push(f64::from(part));
            let row = [
                pose.scale, pose.x, pose.y, page,
                left + width / 2.0, top + height / 2.0, width, height, radius,
                card,
            ];
            for (track, value) in tracks.iter_mut().zip(row) {
                track.push(f64::from(value));
            }
        }
        for value in &mut tracks[9] {
            *value *= card_alpha;
        }
        const KEYS: [(&str, &str); 10] = [
            ("transform.scale", "scion.page.s"),
            ("transform.translation.x", "scion.page.x"),
            ("transform.translation.y", "scion.page.y"),
            ("opacity", "scion.page.o"),
            ("position.x", "scion.page.x"),
            ("position.y", "scion.page.y"),
            ("bounds.size.width", "scion.page.w"),
            ("bounds.size.height", "scion.page.h"),
            ("cornerRadius", "scion.page.r"),
            ("opacity", "scion.page.o"),
        ];
        let Some(mask) = page.maskView() else { return };
        let layers = [page.layer(), mask.layer(), self.card.layer()];

        let (way, view) = (Rc::clone(self), Retained::from(page));
        let done = RcBlock::new(move || {
            if way.turn.get() != turn {
                return;
            }
            way.flight.set(None);
            way.moving.take();
            if !flight.leaves {
                way.rest(&view);
            }
        });
        CATransaction::begin();
        // SAFETY: a heap block that touches retained views, on the main thread.
        unsafe { CATransaction::setCompletionBlock(Some(&done)) };
        let mut moving = Vec::with_capacity(KEYS.len());
        for (index, ((path, key), values)) in KEYS.into_iter().zip(&tracks).enumerate() {
            let layer = &layers[match index { 0..=3 => 0, 4..=8 => 1, _ => 2 }];
            layer.addAnimation_forKey(&keyframes(path, values, &times, f64::from(secs)), Some(&NSString::from_str(key)));
            moving.push((layer.clone(), key));
        }
        CATransaction::commit();
        self.moving.replace(moving);
        self.speed.set((0.0, 0.0));
        self.flight.set(Some((flight, CACurrentMediaTime())));
    }
}
