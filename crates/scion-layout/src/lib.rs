//! `scion-layout` — Responsive `taffy 0.16.1` layout engine for Project Scion.
//!
//! Synchronizes 1:1 with `scion-core`'s flat `SlotMap<NodeId, UiNode>` arena, injects
//! safe-area and IME keyboard insets on `Screen` nodes, compiles `AutoGrid` to CSS Grid
//! `repeat(auto-fit, minmax(min_item_width, 1fr))`, measures native text leaves with
//! Dynamic Type `font_scale`, snaps coordinates to physical DPI pixels, and provides
//! deterministic hit-testing and scroll-snap parity math.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod engine;
mod give_way;
mod glyph_cache;
mod hit;
pub mod lifecycle;
mod measure;
pub mod motion;
pub mod rich;
mod snap;
mod style;
pub use crate::style::{
    ABOVE_BAR_TAG, SAFE_BOTTOM_TAG, SAFE_NO_BOTTOM_TAG, SAFE_SIDES_TAG, SAFE_TOP_IF_IMMERSIVE_TAG,
    SAFE_TOP_TAG, OVER_KEYBOARD_TAG, OVER_PAGE_TAG, UNDER_BAR_TAG,
};
mod traits;
mod words;

pub use crate::engine::LayoutEngine;
pub use crate::words::{breaks_nowhere, can_wrap, ends_a_line, is_value, needs_no_space, unbroken};
pub use crate::glyph_cache::{CachedTextMeasurer, GlyphRunCache};
pub use crate::hit::{HitShape, MIN_TOUCH_TARGET, hit_test_frame, hit_test_shape};
pub use crate::measure::{MockTextMeasurer, TextMeasurer, register_fonts};
pub use crate::traits::{FontFamily,
    GRID_COLUMNS_TAG_PREFIX, GridColumns, TEXT_TRAITS_PREFIX, TextTraits, is_text_traits,
};
pub use crate::snap::{
    ScrollSnapAlign, ScrollSnapTarget, compute_scroll_snap, snap_frame, snap_pixel, snap_size,
};
pub use taffy::prelude::{AvailableSpace, RepetitionCount as GridTrackRepetition, Size as TaffySize};
