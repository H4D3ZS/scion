//! Design tokens for `shop`: the one module colors, spacing, radii and type come
//! from. Screens never hold color literals (`scion check` SCION009); they take a `Theme`.

#![deny(unsafe_code)]

use scion::prelude::*;

/// Our green.
const BRAND: u32 = 0x0B6E_4FFF;
/// The same green, light enough to be read on black.
const BRAND_ON_DARK: u32 = 0x3FBF_8FFF;

/// The app's theme for the current OS appearance. Swap the preset (or build one with
/// `Theme::material3(seed)`) here and every screen follows.
#[must_use]
pub fn theme(dark_mode: bool) -> Theme {
    Theme::for_mode(dark_mode).with_accent(if dark_mode { BRAND_ON_DARK } else { BRAND })
}
