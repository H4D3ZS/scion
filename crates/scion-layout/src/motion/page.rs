//! Where a page is while it grows out of the card that opened it, follows a finger back, and goes into the card again.
//!
//! The page is one view that is moved, drawn smaller and cut to a rounded rectangle; nothing in it is laid out again. A host
//! measures the page, the card and the picture they share, and has the rest from here, so that both draw the same way. The
//! Android runner has the same arithmetic in Java (`ScionPage`).

use super::{Spring, spring_state};

/// How much smaller a page is once the finger has crossed the screen with it.
const HELD_SHRINKS: f32 = 0.35;
/// The corners of a page that a finger holds, in points on the screen.
const HELD_RADIUS: f32 = 36.0;
/// Part of the width after which a held page has its corners.
const HELD_ROUNDS: f32 = 0.08;

/// The spring a page grows out of a card and goes back into it with.
pub const PAGE_SPRING: Spring = Spring { response: 0.40, damping_ratio: 0.92 };

/// A rectangle: left, top, width and height.
pub type Area = [f32; 4];

/// Where a page is drawn. Every number is a point on the screen, measured from where the page is laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PagePose {
    /// How large it is drawn, about its middle.
    pub scale: f32,
    /// How far its middle is moved.
    pub x: f32,
    /// How far its middle is moved.
    pub y: f32,
    /// What of the screen it covers. The rest of it is cut away.
    pub seen: Area,
    /// The corners of `seen`.
    pub radius: f32,
}

impl PagePose {
    /// A page of `size` in its place.
    #[must_use]
    pub const fn open(size: (f32, f32)) -> Self {
        Self { scale: 1.0, x: 0.0, y: 0.0, seen: [0.0, 0.0, size.0, size.1], radius: 0.0 }
    }

    /// A page of `size` whose `picture` lies on `card`, cut to the card. The picture covers the card as one that is cropped
    /// to fill does, so what is seen of it is what the card shows.
    ///
    /// A picture that is scrolled away, or none, has the page as a whole lie on the card.
    #[must_use]
    pub fn on_card(size: (f32, f32), picture: Option<Area>, card: Area, radius: f32) -> Self {
        let page = [0.0, 0.0, size.0, size.1];
        let picture = picture.filter(|picture| overlaps(*picture, page)).unwrap_or(page);
        let scale = (card[2] / picture[2].max(1.0)).max(card[3] / picture[3].max(1.0));
        let (from, to, middle) = (centre(picture), centre(card), centre(page));
        Self {
            scale,
            x: to.0 - middle.0 - scale * (from.0 - middle.0),
            y: to.1 - middle.1 - scale * (from.1 - middle.1),
            seen: card,
            radius,
        }
    }

    /// A page that has no card to go to: a little smaller where it is. It fades meanwhile.
    #[must_use]
    pub fn away(self, size: (f32, f32)) -> Self {
        self.held(size, (self.seen[0] + self.seen[2] / 2.0, self.seen[1] + self.seen[3] / 2.0), (0.0, 0.0), 0.92)
    }

    /// This page once the finger that took it at `at` has moved by `by`. What was under the finger stays under it.
    #[must_use]
    pub fn dragged(self, size: (f32, f32), at: (f32, f32), by: (f32, f32)) -> Self {
        let way = (by.0.abs() / size.0.max(1.0)).clamp(0.0, 1.0);
        let smaller = 1.0 - HELD_SHRINKS * way * (2.0 - way);
        let mut page = self.held(size, at, by, smaller);
        page.radius = page.radius.max(HELD_RADIUS * (way / HELD_ROUNDS).min(1.0));
        page
    }

    fn held(self, size: (f32, f32), at: (f32, f32), by: (f32, f32), smaller: f32) -> Self {
        let middle = (size.0 / 2.0, size.1 / 2.0);
        let moved = |point: f32, at: f32, by: f32| at + by + smaller * (point - at);
        Self {
            scale: self.scale * smaller,
            x: moved(middle.0 + self.x, at.0, by.0) - middle.0,
            y: moved(middle.1 + self.y, at.1, by.1) - middle.1,
            seen: [
                moved(self.seen[0], at.0, by.0),
                moved(self.seen[1], at.1, by.1),
                self.seen[2] * smaller,
                self.seen[3] * smaller,
            ],
            radius: self.radius,
        }
    }

    /// `part` of the way from this pose to `other`.
    #[must_use]
    pub fn toward(self, other: Self, part: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * part;
        Self {
            scale: mix(self.scale, other.scale),
            x: mix(self.x, other.x),
            y: mix(self.y, other.y),
            seen: std::array::from_fn(|i| mix(self.seen[i], other.seen[i]).max(if i < 2 { f32::MIN } else { 0.0 })),
            radius: mix(self.radius, other.radius).max(0.0),
        }
    }

    /// What is left of the page, as a rectangle and its corners in the page's own points: the shape of its mask.
    #[must_use]
    pub fn mask(self, size: (f32, f32)) -> (Area, f32) {
        let scale = self.scale.max(1e-3);
        let own = |point: f32, middle: f32, moved: f32| (point - middle - moved) / scale + middle;
        let [left, top, width, height] = self.seen;
        let area = [own(left, size.0 / 2.0, self.x), own(top, size.1 / 2.0, self.y), width / scale, height / scale];
        (area, self.radius / scale)
    }
}

fn centre([left, top, width, height]: Area) -> (f32, f32) {
    (left + width / 2.0, top + height / 2.0)
}

fn overlaps(a: Area, b: Area) -> bool {
    let along = |i: usize| a[i] < b[i] + b[i + 2] && b[i] < a[i] + a[i + 2] && a[i + 2] >= 1.0;
    along(0) && along(1)
}

/// A page on its way from one pose to another.
#[derive(Clone, Copy, Debug)]
pub struct PageFlight {
    /// Where it set out.
    pub from: PagePose,
    /// Where it goes.
    pub to: PagePose,
    /// How it goes.
    pub spring: Spring,
    /// How fast it set out, in ways a second.
    pub launch: f32,
    /// Whether it goes into the card or away, and not to its place.
    pub leaves: bool,
}

impl PageFlight {
    /// Sets out from a pose, with what is seen of the page moving at `speed` points a second.
    #[must_use]
    pub fn new(from: PagePose, to: PagePose, spring: Spring, speed: (f32, f32), leaves: bool) -> Self {
        let (a, b) = (centre(from.seen), centre(to.seen));
        let way = (b.0 - a.0, b.1 - a.1);
        let length = way.0 * way.0 + way.1 * way.1;
        // A short way and a fast finger would throw the page across the screen.
        let launch = if length > 1.0 { ((speed.0 * way.0 + speed.1 * way.1) / length).clamp(-12.0, 12.0) } else { 0.0 };
        Self { from, to, spring, launch, leaves }
    }

    /// Which part of the way is behind it after `secs`. A spring may go a little past the end.
    #[must_use]
    pub fn part(&self, secs: f32) -> f32 {
        1.0 - spring_state(self.spring, self.launch, secs).0
    }

    /// Where it is after `secs`.
    #[must_use]
    pub fn at(&self, secs: f32) -> PagePose {
        self.from.toward(self.to, self.part(secs))
    }

    /// How fast what is seen of it moves after `secs`, in points a second.
    #[must_use]
    pub fn speed(&self, secs: f32) -> (f32, f32) {
        let rate = -spring_state(self.spring, self.launch, secs).1;
        let (a, b) = (centre(self.from.seen), centre(self.to.seen));
        (rate * (b.0 - a.0), rate * (b.1 - a.1))
    }
}

/// How much is seen of a page and of the card under it, `part` of the way into the card. The page has the card's shape and
/// picture by then, but not its words, so they change over at the very end, where both have nearly one size, and never let what is behind both shine through.
#[must_use]
pub fn hand_over(part: f32) -> (f32, f32) {
    let ramp = |from: f32, to: f32| ((part - from) / (to - from)).clamp(0.0, 1.0);
    (1.0 - ramp(0.93, 0.995), ramp(0.8, 0.93))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: (f32, f32) = (390.0, 844.0);
    const PICTURE: Area = [0.0, 0.0, 390.0, 420.0];
    const CARD: Area = [24.0, 500.0, 160.0, 220.0];

    /// Where a point of the page is drawn.
    fn drawn(pose: PagePose, point: (f32, f32)) -> (f32, f32) {
        let middle = (PAGE.0 / 2.0, PAGE.1 / 2.0);
        (
            middle.0 + pose.x + pose.scale * (point.0 - middle.0),
            middle.1 + pose.y + pose.scale * (point.1 - middle.1),
        )
    }

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
    }

    #[test]
    fn the_picture_of_the_page_lies_on_the_card_and_covers_it() {
        let pose = PagePose::on_card(PAGE, Some(PICTURE), CARD, 20.0);
        assert!(near(drawn(pose, centre(PICTURE)), centre(CARD)));
        let (first, last) = (drawn(pose, (0.0, 0.0)), drawn(pose, (390.0, 420.0)));
        assert!(first.0 <= 24.01 && first.1 <= 500.01 && last.0 >= 183.99 && last.1 >= 719.99, "{first:?} {last:?}");
        assert_eq!((pose.seen, pose.radius), (CARD, 20.0));
        let (mask, radius) = pose.mask(PAGE);
        assert!(near(drawn(pose, (mask[0], mask[1])), (24.0, 500.0)));
        assert!((radius * pose.scale - 20.0).abs() < 1e-3);
    }

    #[test]
    fn a_picture_that_is_scrolled_away_leaves_the_page_to_fly_as_a_whole() {
        let away = PagePose::on_card(PAGE, Some([0.0, -500.0, 390.0, 420.0]), CARD, 0.0);
        assert_eq!(away, PagePose::on_card(PAGE, None, CARD, 0.0));
        assert!(near(drawn(away, centre([0.0, 0.0, PAGE.0, PAGE.1])), centre(CARD)));
    }

    #[test]
    fn what_was_under_the_finger_stays_under_it() {
        let at = (12.0, 300.0);
        for by in [(0.0, 0.0), (60.0, -20.0), (200.0, 90.0), (390.0, 400.0)] {
            let pose = PagePose::open(PAGE).dragged(PAGE, at, by);
            assert!(near(drawn(pose, at), (at.0 + by.0, at.1 + by.1)), "{by:?}");
            let first = drawn(pose, (0.0, 0.0));
            assert!(near(first, (pose.seen[0], pose.seen[1])), "the cut goes along with the page");
        }
        // Also when it is caught on its way out of the card.
        let flight = PageFlight::new(
            PagePose::on_card(PAGE, Some(PICTURE), CARD, 20.0),
            PagePose::open(PAGE),
            PAGE_SPRING,
            (0.0, 0.0),
            false,
        );
        let caught = flight.at(0.1);
        let (scale, middle) = (caught.scale, (PAGE.0 / 2.0, PAGE.1 / 2.0));
        let own = ((at.0 - middle.0 - caught.x) / scale + middle.0, (at.1 - middle.1 - caught.y) / scale + middle.1);
        let taken = caught.dragged(PAGE, at, (0.0, 0.0));
        assert!((taken.scale, taken.radius) == (caught.scale, caught.radius) && near((taken.x, taken.y), (caught.x, caught.y)));
        assert!(near(drawn(caught.dragged(PAGE, at, (50.0, 30.0)), own), (62.0, 330.0)));
    }

    #[test]
    fn the_page_covers_what_is_seen_of_it_all_the_way() {
        let card = PagePose::on_card(PAGE, Some(PICTURE), CARD, 20.0);
        for i in 0..=20 {
            let pose = PagePose::open(PAGE).toward(card, i as f32 / 20.0);
            let (first, last) = (drawn(pose, (0.0, 0.0)), drawn(pose, PAGE));
            let [left, top, width, height] = pose.seen;
            assert!(first.0 <= left + 0.01 && first.1 <= top + 0.01, "step {i}");
            assert!(last.0 >= left + width - 0.01 && last.1 >= top + height - 0.01, "step {i}");
        }
    }

    #[test]
    fn a_flight_goes_on_with_the_speed_it_was_let_go_with() {
        let card = PagePose::on_card(PAGE, Some(PICTURE), CARD, 20.0);
        let from = PagePose::open(PAGE).dragged(PAGE, (10.0, 400.0), (150.0, 40.0));
        let flight = PageFlight::new(from, card, PAGE_SPRING, (0.0, 900.0), true);
        assert_eq!(flight.at(0.0), from);
        assert!(flight.launch > 0.0);
        let speed = flight.speed(0.0);
        let (a, b) = (centre(from.seen), centre(card.seen));
        let along = |v: (f32, f32)| v.0 * (b.0 - a.0) + v.1 * (b.1 - a.1);
        assert!((along(speed) - along((0.0, 900.0))).abs() < 1.0, "the part of it that points to the card");
        let end = flight.at(super::super::spring_settle_time(PAGE_SPRING));
        assert!((end.scale - card.scale).abs() < 0.01 && (end.seen[2] - card.seen[2]).abs() < 1.5);
        assert_eq!(PageFlight::new(card, card, PAGE_SPRING, (900.0, 0.0), true).launch, 0.0);
    }

    #[test]
    fn the_card_is_there_before_the_page_goes() {
        assert_eq!(hand_over(0.0), (1.0, 0.0));
        assert_eq!(hand_over(1.0), (0.0, 1.0));
        for i in 0..=100 {
            let (page, card) = hand_over(i as f32 / 100.0);
            assert!(page == 1.0 || card == 1.0, "at {i} one of them is whole");
        }
    }
}
