//! What this host answers [`scion_core::native::supports`] with.

use scion_core::native;

/// Every tag the mounter acts on, for [`native::declare`]. Glass is there on every version of iOS: before
/// 26 it is a `UIBlurEffect`, which is a system material as well. So is the sheet: the oldest version a
/// build runs on is the first that has it.
///
/// `scion_ui` builds nothing else where one of these is asked for, so a tag is added in the commit that
/// mounts it.
pub const DECLARED: [&str; 10] = [
    native::GLASS,
    native::SHEET_CONTENT,
    native::PAGED,
    native::SCROLL_RESET,
    native::LIVE_SCROLL,
    native::CLIP,
    native::TAB_BAR,
    native::NAV_BAR,
    native::TOOLBAR,
    native::SHEET,
];
