//! Design tokens for `__SCION_APP_NAME__`: the one module colors, spacing, radii and type come
//! from. Screens never hold color literals (`scion check` SCION009); they take a `Theme`.

#![deny(unsafe_code)]

use scion::prelude::*;

/// The app's theme for the current OS appearance. Swap the preset (or build one with
/// `Theme::material3(seed)`) here and every screen follows.
#[must_use]
pub fn theme(dark_mode: bool) -> Theme {
    Theme::for_mode(dark_mode)
}
