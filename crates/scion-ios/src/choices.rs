//! What UIKit's dialogs, menus and pickers show for a `scion:native:*` request, decided without UIKit.
//! `mounter/dialogs.rs`, `mounter/menus.rs` and `mounter/pickers.rs` carry it out.
//!
//! As with the bars ([`crate::navigation`]), the arena has the answer. A control reports what the user did
//! to the handler of one of the request's parts, and after that it is compared with the arena again, also
//! when nothing changed there: that is what puts back a choice the app refused.

use std::ops::Range;

use scion_core::native::{self, NativeItem, NativeModel};
use scion_core::{Frame, NodeId, ROUTE_TAG, Runtime, node_id_from_u64};

use crate::navigation::on_screen;

/// A control of UIKit's that is shown in place, in the container of its request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    /// A `UIButton` that says the choice and opens a `UIMenu` of all of them.
    Select,
    /// `UIDatePicker`, compact, for a day.
    Date,
    /// `UIDatePicker`, compact, for a time of day.
    Time,
    /// `UIDatePicker`, a month that is always open.
    Calendar,
    /// `UISegmentedControl`.
    Segmented,
    /// `UIStepper`.
    Stepper,
}

/// A question over the screen: a `UIAlertController`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dialog {
    /// In the middle of it.
    Alert,
    /// A list of actions: a sheet on an iPhone, and a popover on an iPad.
    ActionSheet,
}

/// What opens a menu on its anchor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuBy {
    /// A tap: a button that shows its menu.
    Tap,
    /// A long press: a `UIContextMenuInteraction`.
    Press,
}

/// One choice as UIKit is told of it. Its handler is not in it: that changes with every rebuild and is
/// looked up when it is picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// What it reads.
    pub label: String,
    /// What VoiceOver says.
    pub spoken: String,
    /// Its SF Symbol.
    pub symbol: Option<String>,
    /// Closes without choosing.
    pub cancel: bool,
    /// Deletes or loses something.
    pub destructive: bool,
    /// Starts a new group.
    pub separated: bool,
    /// Whether it can be picked.
    pub enabled: bool,
}

impl From<&NativeItem> for Choice {
    fn from(item: &NativeItem) -> Self {
        Self {
            label: item.label.clone(),
            spoken: item.spoken.clone(),
            symbol: item.symbol.clone(),
            cancel: item.cancel,
            destructive: item.destructive,
            separated: item.separated,
            enabled: item.enabled,
        }
    }
}

/// What a control or a menu is made of. The chosen item and the value are not in it: they are compared with
/// what the control itself has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    /// Its name for VoiceOver.
    pub label: Option<String>,
    /// The spoken hint.
    pub hint: Option<String>,
    /// The accent (`0xRRGGBBAA`), when the theme has one.
    pub tint: Option<u32>,
    /// The choices, in order.
    pub choices: Vec<Choice>,
    /// Lowest and highest value, for a control that has one.
    pub range: Option<(f32, f32)>,
    /// Whether the value may be changed.
    pub enabled: bool,
}

impl Content {
    /// What `model` asks for.
    #[must_use]
    pub fn of(model: &NativeModel) -> Self {
        let value = model.value.as_ref().map(|(control, _)| control);
        Self {
            label: model.label.clone(),
            hint: model.hint.clone(),
            tint: model.tint,
            choices: model.items.iter().map(Choice::from).collect(),
            range: value.map(|control| (control.min, control.max)),
            enabled: value.is_none_or(|control| control.enabled),
        }
    }

    /// The choices between two dividers, in order. None of the groups is empty.
    #[must_use]
    pub fn groups(&self) -> Vec<Range<usize>> {
        let mut starts: Vec<usize> = (0..self.choices.len()).filter(|&i| i == 0 || self.choices[i].separated).collect();
        starts.push(self.choices.len());
        starts.windows(2).map(|pair| pair[0]..pair[1]).collect()
    }
}

/// The choice that Return makes in an alert, which UIKit also draws as the main one: the first that neither
/// closes the alert nor destroys something.
#[must_use]
pub fn main_choice(choices: &[Choice]) -> Option<usize> {
    choices.iter().position(|choice| !choice.cancel && !choice.destructive && choice.enabled)
}

/// The node a menu or an action sheet belongs to.
#[must_use]
pub fn anchor(model: &NativeModel) -> Option<NodeId> {
    model.option("anchor")?.parse().ok().map(node_id_from_u64)
}

/// Whether the dialog asked for at `id` should be on screen now: its `open` part is on, and the page that
/// asks for it can be seen. One whose screen went behind a gate closes, and opens again with the screen.
///
/// The request itself is hidden, and so is the wrapper `scion_ui` puts around it, because neither takes
/// room. That says nothing about the page.
#[must_use]
pub fn wants_dialog(runtime: &Runtime, id: NodeId) -> bool {
    let open = native::read(runtime, id).and_then(|model| model.open);
    open.is_some_and(|(open, _)| open) && page_shows(runtime, id)
}

/// Whether the page that holds the request at `id` can be seen.
#[must_use]
pub fn page_shows(runtime: &Runtime, id: NodeId) -> bool {
    let above = |id: NodeId| runtime.get_node(id).and_then(|node| node.parent);
    let Some(mut page) = above(id) else { return true };
    if let Some(node) = runtime.get_node(page)
        && node.visibility.hidden
        && node.children.len() == 1
        && !node.tag.as_deref().is_some_and(|tag| tag.starts_with(ROUTE_TAG))
    {
        match above(page) {
            Some(above) => page = above,
            None => return true,
        }
    }
    on_screen(runtime, page)
}

const DAY: f64 = 86_400.0;

/// Seconds since 1970, in UTC, for a picker that shows the day `days` after it. Noon, so that nothing that
/// rounds ends up a day away. A day on a calendar is no moment, so the picker's time zone is UTC as well.
#[must_use]
pub fn moment_of_day(days: f32) -> f64 {
    f64::from(days) * DAY + DAY / 2.0
}

/// The day a picker shows that says `seconds`.
#[must_use]
pub fn day_of_moment(seconds: f64) -> f32 {
    (seconds / DAY).floor() as f32
}

/// The first and the last moment a picker may show for days from `min` to `max`.
#[must_use]
pub fn day_range(min: f32, max: f32) -> (f64, f64) {
    (f64::from(min) * DAY, f64::from(max) * DAY + DAY - 1.0)
}

/// Seconds since 1970, in UTC, for a picker that shows the time `minutes` after midnight.
#[must_use]
pub fn moment_of_time(minutes: f32) -> f64 {
    f64::from(minutes) * 60.0
}

/// The minutes after midnight a picker shows that says `seconds`, on whatever day.
#[must_use]
pub fn time_of_moment(seconds: f64) -> f32 {
    (seconds.rem_euclid(DAY) / 60.0).floor() as f32
}

/// Where a control with a size of its own goes in the box Rust computed for it: at the end of the row, in
/// the middle of its height, and never wider than the box.
#[must_use]
pub fn at_the_end((width, height): (f32, f32), (own_width, own_height): (f32, f32), rtl: bool) -> Frame {
    let own_width = own_width.min(width);
    let x = if rtl { 0.0 } else { width - own_width };
    Frame { x, y: (height - own_height) / 2.0, width: own_width, height: own_height }
}
