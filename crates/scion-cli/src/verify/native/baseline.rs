//! Pictures compared with stored ones.
//!
//! UIKit smooths edges and text, and a new system does it a little differently. A smoothed pixel has a colour between
//! those next to it. So a pixel has changed only when its colour is far off and outside what was around it, and a picture
//! only when enough pixels have.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::png::Image;

/// How far a channel may be off, of 255.
const NEAR: u8 = 26;
/// Pixels that may differ, in a million.
const FEW_IN_A_MILLION: usize = 60;

/// One picture that is not what it was.
#[derive(Clone, Debug, Serialize)]
pub struct Changed {
    /// The screen and the look.
    pub scenario: String,
    /// The screen.
    #[serde(skip)]
    pub route: String,
    /// Pixels that differ, of 100.
    pub percent: f64,
    /// The part of the picture they are in: left, top, width, height, in pixels.
    pub inside: [usize; 4],
    /// A picture with what differs in red.
    pub difference: String,
    /// Why no pixels were compared.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Changed {
    pub(super) fn message(&self) -> String {
        match &self.reason {
            Some(reason) => reason.clone(),
            None => {
                let [x, y, width, height] = self.inside;
                format!("{:.2}% of the picture changed, inside {width}x{height} at {x},{y}; see {}", self.percent, self.difference)
            }
        }
    }
}

/// What came of a comparison, or of writing the pictures to compare with.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Comparison {
    /// The directory.
    pub directory: String,
    /// Pictures written there, when that was asked for.
    pub written: usize,
    /// Pictures that are what they were.
    pub same: usize,
    /// Those that are not.
    pub changed: Vec<Changed>,
    /// Screens without a stored picture. Nothing is known about them, and nothing was written for them.
    pub without: Vec<String>,
    /// Why it could not be done.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Comparison {
    /// Whether every picture was compared and is what it was, or was written.
    #[must_use]
    pub fn holds(&self) -> bool {
        self.changed.is_empty() && self.without.is_empty() && self.error.is_none()
    }
}

/// The scenario, the route and the file of each picture.
type Pictures = [(String, String, PathBuf)];

pub(super) fn write(to: &Path, from: &Path, pictures: &Pictures) -> Comparison {
    let mut out = Comparison { directory: to.display().to_string(), ..Comparison::default() };
    for (_, _, picture) in pictures {
        let at = to.join(picture);
        let written = at.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::copy(from.join(picture), &at));
        match written {
            Ok(_) => out.written += 1,
            Err(e) => out.error = Some(format!("{}: {e}", at.display())),
        }
    }
    out
}

pub(super) fn compare(with: &Path, from: &Path, pictures: &Pictures) -> Comparison {
    let mut out = Comparison { directory: with.display().to_string(), ..Comparison::default() };
    for (scenario, route, picture) in pictures {
        let Ok(before) = fs::read(with.join(picture)) else {
            out.without.push(scenario.clone());
            continue;
        };
        let now = fs::read(from.join(picture)).unwrap_or_default();
        if before == now {
            out.same += 1;
            continue;
        }
        let difference = from.join(picture).with_extension("diff.png");
        let changed = match (Image::decode(&before), Image::decode(&now)) {
            (Ok(before), Ok(now)) => difference_of(&before, &now).map(|(found, picture)| {
                let written = picture.encode().and_then(|png| fs::write(&difference, png).map_err(|e| e.to_string()));
                (found, written.err())
            }),
            (Err(e), _) => Some((Found::unreadable(), Some(format!("the stored picture cannot be read: {e}")))),
            (_, Err(e)) => Some((Found::unreadable(), Some(format!("the new picture cannot be read: {e}")))),
        };
        match changed {
            None => out.same += 1,
            Some((found, reason)) => out.changed.push(Changed {
                scenario: scenario.clone(),
                route: route.clone(),
                percent: found.percent,
                inside: found.inside,
                difference: difference.display().to_string(),
                reason: reason.or(found.reason),
            }),
        }
    }
    out
}

struct Found {
    percent: f64,
    inside: [usize; 4],
    reason: Option<String>,
}

impl Found {
    const fn unreadable() -> Self {
        Self { percent: 100.0, inside: [0; 4], reason: None }
    }
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) <= NEAR)
}

/// What differs between two pictures, and a picture of it. `None` when nothing that matters does.
fn difference_of(before: &Image, now: &Image) -> Option<(Found, Image)> {
    if (before.width, before.height) != (now.width, now.height) {
        let reason = format!("the picture was {}x{} and is {}x{}", before.width, before.height, now.width, now.height);
        return Some((Found { percent: 100.0, inside: [0, 0, now.width, now.height], reason: Some(reason) }, now.clone()));
    }
    let (width, height) = (now.width, now.height);
    // Whether `colour` lies, in every channel, between the pixels around this place. On an edge that is only smoothed in
    // another way the old colour does so in the new picture and the new one in the old. What went or came does not.
    let between = |picture: &Image, x: usize, y: usize, colour: [u8; 4]| {
        let (mut low, mut high) = ([255_u8; 4], [0_u8; 4]);
        for y in y.saturating_sub(1)..=(y + 1).min(height - 1) {
            for x in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                for (channel, value) in picture.pixels[y * width + x].into_iter().enumerate() {
                    (low[channel], high[channel]) = (low[channel].min(value), high[channel].max(value));
                }
            }
        }
        (0..4).all(|c| (low[c].saturating_sub(NEAR)..=high[c].saturating_add(NEAR)).contains(&colour[c]))
    };
    let mut marked = Image { width, height, pixels: Vec::with_capacity(now.pixels.len()) };
    let (mut count, mut left, mut top, mut right, mut bottom) = (0_usize, width, height, 0, 0);
    for y in 0..height {
        for x in 0..width {
            let (old, new) = (before.pixels[y * width + x], now.pixels[y * width + x]);
            if !near(old, new) && !(between(now, x, y, old) && between(before, x, y, new)) {
                count += 1;
                (left, right, top, bottom) = (left.min(x), right.max(x + 1), top.min(y), bottom.max(y + 1));
                marked.pixels.push([230, 0, 40, 255]);
            } else {
                // The rest, pale, so that one sees where on the screen it is.
                let pale = |c: u8| 191 + c / 4;
                marked.pixels.push([pale(new[0]), pale(new[1]), pale(new[2]), 255]);
            }
        }
    }
    if count * 1_000_000 <= FEW_IN_A_MILLION * width * height {
        return None;
    }
    let percent = count as f64 * 100.0 / (width * height) as f64;
    Some((Found { percent, inside: [left, top, right - left, bottom - top], reason: None }, marked))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// White, with a black block of `side` pixels at `at`, whose edges are `edge` dark.
    fn block(at: usize, side: usize, edge: u8) -> Image {
        Image::square(200, |x, y| {
            let inside = |v: usize| (at..at + side).contains(&v);
            let on_edge = |v: usize| v == at || v == at + side - 1;
            match (inside(x) && inside(y), on_edge(x) || on_edge(y)) {
                (true, true) => [edge, edge, edge, 255],
                (true, false) => [0, 0, 0, 255],
                _ => [255; 4],
            }
        })
    }

    #[test]
    fn a_smoother_edge_is_the_same_picture() {
        assert!(difference_of(&block(50, 40, 90), &block(50, 40, 150)).is_none());
        assert!(difference_of(&block(50, 40, 90), &block(50, 40, 90)).is_none());
    }

    #[test]
    fn something_that_moved_or_went_is_not() {
        let (found, picture) = difference_of(&block(50, 40, 90), &block(60, 40, 90)).unwrap();
        assert_eq!(found.inside[..2], [50, 50]);
        assert!(found.percent > 1.0 && picture.pixels.contains(&[230, 0, 40, 255]));
        assert!(difference_of(&block(50, 40, 90), &block(50, 1, 255)).is_some());
        // As small as a full stop in body text, at two pixels a point.
        assert!(difference_of(&block(50, 4, 0), &block(50, 0, 0).clone()).is_some());
    }

    /// A hairline of one pixel has no inside, and must still be missed when it goes.
    #[test]
    fn a_hairline_that_went_is_a_change() {
        let line = |there: bool| Image::square(200, |_, y| if there && y == 100 { [200, 200, 200, 255] } else { [255; 4] });
        assert!(difference_of(&line(true), &line(false)).is_some());
        assert!(difference_of(&line(false), &line(true)).is_some());
    }

    #[test]
    fn another_size_is_another_picture() {
        let small = Image::square(100, |_, _| [255; 4]);
        assert!(difference_of(&small, &block(50, 4, 0)).unwrap().0.reason.unwrap().contains("100x100"));
    }

    #[test]
    fn nothing_is_stored_unless_it_is_asked_for() {
        let dir = std::env::temp_dir().join(format!("scion_baseline_{}", std::process::id()));
        let (stored, new) = (dir.join("stored"), dir.join("new"));
        fs::create_dir_all(new.join("home")).unwrap();
        let picture = PathBuf::from("home/phone-light.png");
        let pictures = [("home on phone-light".to_string(), "home".to_string(), picture.clone())];
        fs::write(new.join(&picture), block(50, 40, 90).encode().unwrap()).unwrap();
        let first = compare(&stored, &new, &pictures);
        assert!(!first.holds() && first.without == ["home on phone-light"] && !stored.exists());
        assert!(write(&stored, &new, &pictures).holds());
        assert_eq!(compare(&stored, &new, &pictures).same, 1);
        fs::write(new.join(&picture), block(90, 40, 90).encode().unwrap()).unwrap();
        let moved = compare(&stored, &new, &pictures);
        assert!(!moved.holds() && new.join("home/phone-light.diff.png").is_file());
        fs::remove_dir_all(&dir).unwrap();
    }
}
