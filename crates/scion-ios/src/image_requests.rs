//! Which picture each node wants, and the size it was last asked for: what decides whether a load
//! starts, without UIKit. `images.rs` does the loading.
//!
//! A node is a number, and the next tree starts counting again. A record that outlives its view says of
//! the next view with that number that its picture is on the way, and it stays empty.

use std::collections::HashMap;

use scion_core::{ContentMode, ImageSource};

struct Wanted {
    source: ImageSource,
    mode: ContentMode,
    requested: Option<(u32, u32)>,
}

/// The pictures wanted by the nodes that are mounted.
#[derive(Default)]
pub struct ImageRequests(HashMap<u64, Wanted>);

impl ImageRequests {
    /// Records that `node` shows `source`. `false` when it does so already.
    pub fn want(&mut self, node: u64, source: &ImageSource, mode: ContentMode) -> bool {
        if self.0.get(&node).is_some_and(|wanted| &wanted.source == source && wanted.mode == mode) {
            return false;
        }
        self.0.insert(node, Wanted { source: source.clone(), mode, requested: None });
        true
    }

    /// What to load for `node` now that its frame is `width` by `height` pixels: nothing if what was
    /// asked for is as large, give or take a tenth. One that shrinks keeps the sharper picture.
    pub fn start(&mut self, node: u64, (width, height): (u32, u32)) -> Option<(ImageSource, ContentMode)> {
        let wanted = self.0.get_mut(&node)?;
        let grew = wanted.requested.is_none_or(|(w, h)| width * 10 > w * 11 || height * 10 > h * 11);
        if !grew {
            return None;
        }
        wanted.requested = Some((width, height));
        Some((wanted.source.clone(), wanted.mode))
    }

    /// What `node` shows.
    #[must_use]
    pub fn source(&self, node: u64) -> Option<&ImageSource> {
        self.0.get(&node).map(|wanted| &wanted.source)
    }

    /// The view of `node` is gone.
    pub fn forget(&mut self, node: u64) {
        self.0.remove(&node);
    }
}
