//! LRU cache of measured glyph runs, so an unchanged label costs no native text layout.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::measure::TextMeasurer;

/// Everything besides the text that decides a run's size. Floats are compared by bit pattern.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct RunStyle {
    font_size: u32,
    weight: u16,
    max_width: Option<u32>,
}

struct Run {
    size: (f32, f32),
    last_used: u64,
}

/// Bounded least-recently-used cache of [`TextMeasurer`] results.
///
/// Platform hosts keep one for the life of the app and lend it out per layout pass with
/// [`Self::wrap`]. Font sizes reach the measurer already multiplied by the Dynamic Type scale, so a
/// scale change never returns a stale size; [`Self::set_font_scale`] only frees the old entries.
pub struct GlyphRunCache {
    capacity: usize,
    // Grouped by style so a lookup can borrow the text instead of allocating a key.
    runs: HashMap<RunStyle, HashMap<Rc<str>, Run>>,
    by_age: BTreeMap<u64, (RunStyle, Rc<str>)>,
    clock: u64,
    font_scale: f32,
    hits: u64,
    misses: u64,
}

impl Default for GlyphRunCache {
    fn default() -> Self {
        Self::new(Self::DEFAULT_CAPACITY)
    }
}

impl GlyphRunCache {
    /// Runs kept by [`Self::default`].
    pub const DEFAULT_CAPACITY: usize = 2048;

    /// Longest text cached, in bytes. Longer text is usually being edited, so each keystroke would
    /// keep another copy of it that nothing asks for again.
    pub const MAX_TEXT_LEN: usize = 256;

    /// Creates a cache holding at most `capacity` runs.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            runs: HashMap::new(),
            by_age: BTreeMap::new(),
            clock: 0,
            font_scale: 1.0,
            hits: 0,
            misses: 0,
        }
    }

    /// Returns a [`TextMeasurer`] that answers from this cache and falls back to `inner`.
    pub fn wrap<'a, M: TextMeasurer>(&'a mut self, inner: &'a mut M) -> CachedTextMeasurer<'a, M> {
        CachedTextMeasurer { cache: self, inner }
    }

    /// Discards every run when the OS Dynamic Type scale changes, because none of them will be
    /// asked for again.
    pub fn set_font_scale(&mut self, font_scale: f32) {
        if self.font_scale != font_scale {
            self.font_scale = font_scale;
            self.clear();
        }
    }

    /// Discards every run, for changes the cache cannot see such as a newly registered font.
    pub fn clear(&mut self) {
        self.runs.clear();
        self.by_age.clear();
    }

    /// Number of cached runs.
    pub fn len(&self) -> usize {
        self.by_age.len()
    }

    /// Returns `true` when nothing is cached.
    pub fn is_empty(&self) -> bool {
        self.by_age.is_empty()
    }

    /// Measurements answered from the cache.
    pub fn hits(&self) -> u64 {
        self.hits
    }

    /// Measurements that needed the native measurer.
    pub fn misses(&self) -> u64 {
        self.misses
    }

    fn get(&mut self, style: RunStyle, text: &str) -> Option<(f32, f32)> {
        let run = self.runs.get_mut(&style)?.get_mut(text)?;
        self.clock += 1;
        let previous = std::mem::replace(&mut run.last_used, self.clock);
        let size = run.size;
        if let Some(key) = self.by_age.remove(&previous) {
            self.by_age.insert(self.clock, key);
        }
        self.hits += 1;
        Some(size)
    }

    fn insert(&mut self, style: RunStyle, text: &str, size: (f32, f32)) {
        self.misses += 1;
        while self.by_age.len() >= self.capacity {
            let Some((_, (old_style, old_text))) = self.by_age.pop_first() else {
                break;
            };
            if let Some(group) = self.runs.get_mut(&old_style) {
                group.remove(&old_text);
                if group.is_empty() {
                    self.runs.remove(&old_style);
                }
            }
        }
        self.clock += 1;
        let text: Rc<str> = Rc::from(text);
        self.by_age.insert(self.clock, (style, Rc::clone(&text)));
        self.runs.entry(style).or_default().insert(
            text,
            Run {
                size,
                last_used: self.clock,
            },
        );
    }
}

/// A [`TextMeasurer`] backed by a [`GlyphRunCache`]. Created by [`GlyphRunCache::wrap`].
pub struct CachedTextMeasurer<'a, M> {
    cache: &'a mut GlyphRunCache,
    inner: &'a mut M,
}

impl<M: TextMeasurer> TextMeasurer for CachedTextMeasurer<'_, M> {
    fn measure(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        if text.len() > GlyphRunCache::MAX_TEXT_LEN {
            return self.inner.measure(text, font_size, weight, max_width);
        }
        let style = RunStyle {
            font_size: font_size.to_bits(),
            weight,
            max_width: max_width.map(f32::to_bits),
        };
        if let Some(size) = self.cache.get(style, text) {
            return size;
        }
        let size = self.inner.measure(text, font_size, weight, max_width);
        self.cache.insert(style, text, size);
        size
    }
}
