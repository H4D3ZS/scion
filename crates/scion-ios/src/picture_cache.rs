//! The decoded pictures that are kept, and which of them does for a place, without UIKit. `images.rs` does the decoding.
//!
//! A picture is decoded in the size it is shown in, so the same one is here in several sizes. One that is large enough is as good
//! as its own size. One that is too small still says more than an empty place, and stands in until the sharp one is there.

use std::collections::VecDeque;

use scion_core::ContentMode;

/// The place a picture is for, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// How wide it is.
    pub width: u32,
    /// How high it is.
    pub height: u32,
    /// How the picture fills it.
    pub mode: ContentMode,
}

/// A decoded picture and what is known of it.
#[derive(Clone, Debug)]
pub struct Decoded<T> {
    /// The picture.
    pub picture: T,
    /// How wide it was decoded, in pixels.
    pub width: f64,
    /// How high it was decoded, in pixels.
    pub height: f64,
    /// Whether it has every pixel the source has, so that no other size of it would be sharper.
    pub is_whole: bool,
}

/// What there is for a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept<T> {
    /// Nothing better would come of decoding it again.
    Sharp(T),
    /// The same picture, too small or much too large. It does until the right one is there.
    StandIn(T),
}

struct Entry<T> {
    source: String,
    mode: ContentMode,
    decoded: Decoded<T>,
}

impl<T> Entry<T> {
    fn bytes(&self) -> usize {
        (self.decoded.width * self.decoded.height * 4.0).max(1.0) as usize
    }

    fn is_sharp_in(&self, place: Place) -> bool {
        let across = self.decoded.width / f64::from(place.width.max(1));
        let down = self.decoded.height / f64::from(place.height.max(1));
        // A tenth less is not seen. More than twice as many pixels as there are places for them flicker when it moves.
        let (least, most) = match place.mode {
            ContentMode::Contain => (across.max(down), across.max(down)),
            ContentMode::Cover | ContentMode::Fill => (across.min(down), across.min(down)),
        };
        (least >= 0.9 || self.decoded.is_whole) && most <= 2.0
    }
}

/// Decoded pictures up to a number of bytes. The one that was not shown for the longest time goes first.
pub struct PictureCache<T> {
    /// The oldest first.
    entries: VecDeque<Entry<T>>,
    bytes: usize,
    budget: usize,
}

impl<T: Clone> PictureCache<T> {
    /// A cache for `budget` bytes.
    #[must_use]
    pub const fn new(budget: usize) -> Self {
        Self { entries: VecDeque::new(), bytes: 0, budget }
    }

    /// The bytes that are kept.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.bytes
    }

    /// What there is of `source` for `place`. One that was stretched to fill a place has lost its proportions, and does only for
    /// another place that stretches it.
    pub fn find(&mut self, source: &str, place: Place) -> Option<Kept<T>> {
        let fits = |entry: &Entry<T>| {
            entry.source == source && ((entry.mode == ContentMode::Fill) == (place.mode == ContentMode::Fill) || entry.decoded.is_whole)
        };
        let known = self.entries.iter().enumerate().filter(|(_, entry)| fits(entry));
        let sharp = known.clone().find(|(_, entry)| entry.is_sharp_in(place));
        let largest = || known.max_by(|(_, a), (_, b)| a.decoded.width.total_cmp(&b.decoded.width));
        let is_sharp = sharp.is_some();
        let (at, _) = sharp.or_else(largest)?;
        let entry = self.entries.remove(at)?;
        let picture = entry.decoded.picture.clone();
        self.entries.push_back(entry);
        Some(if is_sharp { Kept::Sharp(picture) } else { Kept::StandIn(picture) })
    }

    /// Keeps `decoded`, which was made for a place with `mode`.
    pub fn keep(&mut self, source: String, mode: ContentMode, decoded: Decoded<T>) {
        let entry = Entry { source, mode, decoded };
        let same = |other: &Entry<T>| {
            other.source == entry.source
                && other.mode == entry.mode
                && (other.decoded.width, other.decoded.height) == (entry.decoded.width, entry.decoded.height)
        };
        if let Some(old) = self.entries.iter().position(same).and_then(|at| self.entries.remove(at)) {
            self.bytes -= old.bytes();
        }
        self.bytes += entry.bytes();
        self.entries.push_back(entry);
        while self.bytes > self.budget
            && let Some(oldest) = self.entries.pop_front()
        {
            self.bytes -= oldest.bytes();
        }
    }

    /// Gives everything back.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn cover(width: u32, height: u32) -> Place {
        Place { width, height, mode: ContentMode::Cover }
    }

    fn decoded(name: &'static str, width: f64, height: f64) -> Decoded<&'static str> {
        Decoded { picture: name, width, height, is_whole: false }
    }

    #[test]
    fn a_small_one_stands_in_until_the_sharp_one_is_there() {
        let mut cache = PictureCache::new(usize::MAX);
        assert_eq!(cache.find("kyoto", cover(1206, 900)), None);
        cache.keep("kyoto".into(), ContentMode::Cover, decoded("small", 480.0, 324.0));
        cache.keep("lisbon".into(), ContentMode::Cover, decoded("another", 1335.0, 900.0));
        assert_eq!(cache.find("kyoto", cover(1206, 900)), Some(Kept::StandIn("small")));
        cache.keep("kyoto".into(), ContentMode::Cover, decoded("large", 1335.0, 900.0));
        assert_eq!(cache.find("kyoto", cover(1206, 900)), Some(Kept::Sharp("large")));
        assert_eq!(cache.find("kyoto", cover(480, 300)), Some(Kept::Sharp("small")), "each place has the one that fits it");
    }

    #[test]
    fn one_that_is_nearly_large_enough_or_whole_is_not_decoded_again() {
        let mut cache = PictureCache::new(usize::MAX);
        cache.keep("a".into(), ContentMode::Cover, decoded("a", 1000.0, 700.0));
        assert_eq!(cache.find("a", cover(1080, 600)), Some(Kept::Sharp("a")), "a tenth is not seen");
        assert_eq!(cache.find("a", cover(1300, 600)), Some(Kept::StandIn("a")));
        cache.keep("b".into(), ContentMode::Cover, Decoded { is_whole: true, ..decoded("b", 1080.0, 728.0) });
        assert_eq!(cache.find("b", cover(2400, 1600)), Some(Kept::Sharp("b")), "the file has no more");
        assert_eq!(cache.find("b", cover(300, 200)), Some(Kept::StandIn("b")), "and is far too large for a card");
    }

    #[test]
    fn a_stretched_one_does_not_stand_in_for_one_with_its_proportions() {
        let mut cache = PictureCache::new(usize::MAX);
        cache.keep("a".into(), ContentMode::Fill, decoded("stretched", 500.0, 100.0));
        assert_eq!(cache.find("a", cover(400, 90)), None);
        assert_eq!(cache.find("a", Place { mode: ContentMode::Fill, ..cover(400, 90) }), Some(Kept::Sharp("stretched")));
    }

    #[test]
    fn the_one_that_was_not_shown_for_longest_goes_first() {
        let mut cache = PictureCache::new(3 * 4 * 100 * 100);
        for name in ["a", "b", "c"] {
            cache.keep(name.into(), ContentMode::Cover, decoded(name, 100.0, 100.0));
        }
        let _ = cache.find("a", cover(100, 100));
        cache.keep("d".into(), ContentMode::Cover, decoded("d", 100.0, 100.0));
        assert_eq!(cache.find("b", cover(100, 100)), None);
        assert!(["a", "c", "d"].iter().all(|name| cache.find(name, cover(100, 100)).is_some()));
        assert_eq!(cache.bytes(), 3 * 4 * 100 * 100);
        cache.keep("d".into(), ContentMode::Cover, decoded("again", 100.0, 100.0));
        assert_eq!((cache.bytes(), cache.find("d", cover(100, 100))), (3 * 4 * 100 * 100, Some(Kept::Sharp("again"))));
        cache.clear();
        assert_eq!((cache.bytes(), cache.find("a", cover(100, 100))), (0, None));
    }
}
