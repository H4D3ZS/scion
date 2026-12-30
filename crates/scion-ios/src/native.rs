//! What this host answers [`scion_core::native::supports`] with.

use scion_core::native;

/// Every tag the mounter acts on, for [`native::declare`]. Glass is there on every version of iOS: before
/// 26 it is a `UIBlurEffect`, which is a system material as well. The sheet, the menus and the pickers are
/// as old as the oldest version a build runs on, or older.
///
/// `scion_ui` builds nothing else where one of these is asked for, so a tag is added in the commit that
/// mounts it.
pub const DECLARED: [&str; 21] = [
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
    native::ALERT,
    native::ACTION_SHEET,
    native::MENU,
    native::CONTEXT_MENU,
    native::SELECT,
    native::DATE,
    native::TIME,
    native::CALENDAR,
    native::SEGMENTED,
    native::STEPPER,
    native::SEARCH,
];
