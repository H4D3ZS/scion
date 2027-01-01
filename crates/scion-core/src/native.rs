//! Native components: which ones this thread's host mounts, and what a request for one says.
//!
//! A node asks for a native component with a `scion:native:*` tag, and carries the data in hidden
//! children, its *parts*. No widget kind and no [`MutationOp`](crate::MutationOp) is involved.
//!
//! - A host [`declare`]s what it mounts before the app is built.
//! - `scion_ui` asks [`supports`] while it builds, and makes either the request or the component it
//!   draws itself, never both. Where nothing was declared (the web, a test, an over-the-air guest)
//!   that is always the drawn one.
//! - A host that meets a tag it does not honour says so with [`refuse`]. Nothing is ignored in
//!   silence.
//! - Hosts take a request's data from [`read`], never from the ops of its parts: the core puts off
//!   the ops of hidden subtrees after an adopted rebuild, and parts are always hidden.
//!
//! ```
//! use scion_core::{Runtime, native};
//! native::declare(&[native::ALERT]);
//! assert!(native::supports("scion:native:alert:persistent"));
//! assert!(!native::supports(native::SHEET));
//!
//! let mut rt = Runtime::new();
//! let (open, alert) = rt.build(|cx| {
//!     let open = cx.create_signal(true);
//!     let alert = cx
//!         .view(|cx| {
//!             cx.text("Delete the file?").tag(native::part::TITLE).hidden(true);
//!             cx.button("Delete").tag("scion:part:item:destructive").hidden(true).on_tap(move || open.set(false));
//!             cx.switch(open).tag(native::part::OPEN).hidden(true);
//!         })
//!         .tag(native::ALERT)
//!         .hidden(true)
//!         .id();
//!     (open, alert)
//! });
//! let model = native::read(&rt, alert).unwrap();
//! assert_eq!(model.title.as_deref(), Some("Delete the file?"));
//! // What a host does when the user picks the item:
//! rt.dispatch_event(model.items[0].tap.unwrap(), scion_core::EventPayload::Click);
//! assert!(!open.get_untracked());
//! # native::declare(&[]);
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::control::ControlStyle;
use crate::id::{HandlerId, NodeId};
use crate::mutation::{EventKind, WidgetKind};
use crate::node::{ResolvedTextStyle, UiNode};
use crate::runtime::Runtime;

/// An alert with a title, a message and up to two choices.
pub const ALERT: &str = "scion:native:alert";
/// A list of actions over the screen.
pub const ACTION_SHEET: &str = "scion:native:action-sheet";
/// A menu that a tap on its anchor opens.
pub const MENU: &str = "scion:native:menu";
/// A menu that a long press on its anchor opens.
pub const CONTEXT_MENU: &str = "scion:native:context-menu";
/// One choice out of several, shown in place.
pub const SELECT: &str = "scion:native:select";
/// A day, shown in place.
pub const DATE: &str = "scion:native:date";
/// A time of day, shown in place.
pub const TIME: &str = "scion:native:time";
/// A day, on a month that is always open.
pub const CALENDAR: &str = "scion:native:calendar";
/// A sheet the user can drag, with content of the app's.
pub const SHEET: &str = "scion:native:sheet";
/// One choice out of a few, side by side.
pub const SEGMENTED: &str = "scion:native:segmented";
/// Two buttons that change a number.
pub const STEPPER: &str = "scion:native:stepper";
/// A search field. It goes on a [`WidgetKind::TextInput`] and has no parts: the host only picks
/// another class for it, so [`read`] has nothing to say about it.
pub const SEARCH: &str = "scion:native:search";
/// A bar of tabs.
pub const TAB_BAR: &str = "scion:native:tab-bar";
/// A bar with a title.
pub const NAV_BAR: &str = "scion:native:nav-bar";
/// A bar of actions.
pub const TOOLBAR: &str = "scion:native:toolbar";

/// A material that shows what is behind it.
pub const GLASS: &str = "scion:glass";
/// The content of the sheet a [`PresentSheet`](crate::MutationOp::PresentSheet) op opens.
pub const SHEET_CONTENT: &str = "scion:sheet";
/// A horizontal scroller that stops at whole pages.
pub const PAGED: &str = "scion:paged";
/// A scroller that goes back to its start each time it is shown.
pub const SCROLL_RESET: &str = "scion:scroll-reset";
/// A scroller that reports every tick, not only where it settled.
pub const LIVE_SCROLL: &str = "scion:live-scroll";
/// A node that cuts its children off at its edges.
pub const CLIP: &str = "scion:clip";

/// Tags on the children that carry a request's data. All but [`CONTENT`](part::CONTENT) are hidden.
pub mod part {
    /// A `Text`: the title.
    pub const TITLE: &str = "scion:part:title";
    /// A `Text`: the message.
    pub const MESSAGE: &str = "scion:part:message";
    /// A `Button`: one choice, in order. Options: `cancel`, `destructive`, `separated`, `back` and
    /// `symbol=<name>`. In a bar of tabs also `search`. The value of its accessibility state is its badge.
    pub const ITEM: &str = "scion:part:item";
    /// A `Slider`: a number with its range, step, enabled state and color.
    pub const VALUE: &str = "scion:part:value";
    /// A `Switch`: whether a presented component is showing.
    pub const OPEN: &str = "scion:part:open";
    /// A `View`: content the native container hosts. Laid out and visible.
    pub const CONTENT: &str = "scion:part:content";
}

/// The requests that have parts: every row of the contract's table but [`SEARCH`], and the content of a
/// router's sheet, whose `open` part is told when the user swipes the sheet away.
const MODELS: [&str; 15] = [
    ALERT, ACTION_SHEET, MENU, CONTEXT_MENU, SELECT, DATE, TIME, CALENDAR, SHEET, SEGMENTED, STEPPER, TAB_BAR,
    NAV_BAR, TOOLBAR, SHEET_CONTENT,
];

thread_local! {
    static DECLARED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    static REFUSED: RefCell<Vec<(String, &'static str)>> = const { RefCell::new(Vec::new()) };
    static TAB_BAR_MEASURE: RefCell<Option<TabBarMeasure>> = const { RefCell::new(None) };
    /// What it answered, once something was built with it.
    static TAB_BAR_SAID: Cell<Option<f32>> = const { Cell::new(None) };
}

/// Says which bases this thread's host mounts, in place of what was declared before. Hosts call it
/// before the app is built; a test that wants the native tree calls it too, and `declare(&[])` when
/// it ends.
pub fn declare(bases: &[&'static str]) {
    DECLARED.with(|declared| *declared.borrow_mut() = bases.to_vec());
}

/// Asks the platform how high its tab bar is. `None` where it cannot say now.
pub type TabBarMeasure = Rc<dyn Fn() -> Option<f32>>;

/// Says how to ask the platform for the height of its [`TAB_BAR`] above the bottom inset. A host whose platform decides that
/// itself calls it before the app is built. Nobody asks in an app without such a bar.
pub fn set_tab_bar_measure(measure: Option<TabBarMeasure>) {
    TAB_BAR_MEASURE.with(|kept| *kept.borrow_mut() = measure);
    TAB_BAR_SAID.set(None);
}

fn ask_for_tab_bar() -> Option<f32> {
    let measure = TAB_BAR_MEASURE.with(|kept| kept.borrow().clone())?;
    // A bar is neither lower than a finger nor a good part of the screen. What says so does not know yet.
    measure().filter(|height| (40.0..=100.0).contains(height)).map(f32::round)
}

/// The height of the platform's tab bar above the bottom inset, in points. `None` where the host does not say. The same answer
/// until [`tab_bar_height_changed`] asks again, so that a tree is of one piece.
///
/// ```
/// use scion_core::native;
/// assert_eq!(native::tab_bar_height(), None);
/// native::set_tab_bar_measure(Some(std::rc::Rc::new(|| Some(62.0))));
/// assert_eq!(native::tab_bar_height(), Some(62.0));
/// # native::set_tab_bar_measure(None);
/// ```
#[must_use]
pub fn tab_bar_height() -> Option<f32> {
    if TAB_BAR_SAID.get().is_none() {
        TAB_BAR_SAID.set(ask_for_tab_bar());
    }
    TAB_BAR_SAID.get()
}

/// Asks again, after the window has changed. `true` when a tree was built with another height, and has to be built anew
/// ([`Runtime::restyle`](crate::Runtime::restyle)). An app that has no such bar is not asked about it.
#[must_use]
pub fn tab_bar_height_changed() -> bool {
    let Some(before) = TAB_BAR_SAID.get() else { return false };
    let now = ask_for_tab_bar();
    TAB_BAR_SAID.set(now.or(Some(before)));
    now.is_some_and(|now| now != before)
}

/// Whether the host moves the view with this `tag` into a sheet of the system, which lies in front of the root.
#[must_use]
pub fn is_presented(tag: Option<&str>) -> bool {
    tag.is_some_and(|tag| matches!(base(tag), part::CONTENT | SHEET_CONTENT)) && supports(SHEET)
}

/// Whether the host mounts `tag` natively. Options are ignored: `scion:native:alert:persistent` is
/// supported where [`ALERT`] is. `false` when nothing was declared.
#[must_use]
pub fn supports(tag: &str) -> bool {
    let base = base(tag);
    DECLARED.with(|declared| declared.borrow().iter().any(|known| self::base(known) == base))
}

/// Records that a host met `tag` and did not honour it. `true` the first time for this base and
/// reason, which is when the host logs it.
pub fn refuse(tag: &str, why: &'static str) -> bool {
    let base = base(tag);
    REFUSED.with(|refused| {
        let mut refused = refused.borrow_mut();
        let new = !refused.iter().any(|(known, reason)| known == base && *reason == why);
        if new {
            refused.push((base.to_owned(), why));
        }
        new
    })
}

/// What was refused so far on this thread, each base and reason once, oldest first. For DevTools,
/// `scion mcp` and tests.
#[must_use]
pub fn refused() -> Vec<(String, &'static str)> {
    REFUSED.with(|refused| refused.borrow().clone())
}

/// `tag` without its options: `scion:native:menu:anchor=7` is `scion:native:menu`.
pub(crate) fn base(tag: &str) -> &str {
    let Some(name) = tag.strip_prefix("scion:") else { return tag };
    let name = name.strip_prefix("native:").or_else(|| name.strip_prefix("part:")).unwrap_or(name);
    let start = tag.len() - name.len();
    name.find([':', '=']).map_or(tag, |end| &tag[..start + end])
}

/// The options of `tag`, in order.
fn options(tag: &str) -> impl Iterator<Item = &str> {
    tag[base(tag).len()..].split(':').filter(|option| !option.is_empty())
}

fn has_flag(tag: &str, name: &str) -> bool {
    options(tag).any(|option| option == name)
}

fn value_of<'t>(tag: &'t str, key: &str) -> Option<&'t str> {
    options(tag).find_map(|option| option.strip_prefix(key)?.strip_prefix('='))
}

/// What a request says, read off its parts by [`read`].
#[derive(Clone, Debug, PartialEq)]
pub struct NativeModel {
    /// The request's tag, with its options.
    pub tag: String,
    /// What a screen reader calls the control.
    pub label: Option<String>,
    /// The spoken hint.
    pub hint: Option<String>,
    /// The accent (`0xRRGGBBAA`): the request's text color, when it set one.
    pub tint: Option<u32>,
    /// The title.
    pub title: Option<String>,
    /// The message.
    pub message: Option<String>,
    /// The choices, in order.
    pub items: Vec<NativeItem>,
    /// The number, and what to send a [`Value`](crate::EventPayload::Value) to when the user changes it.
    pub value: Option<(ControlStyle, Option<HandlerId>)>,
    /// Whether it is showing, and what to send `Value(0.0)` to when the user closes it.
    pub open: Option<(bool, Option<HandlerId>)>,
    /// The node whose view goes inside the native container.
    pub content: Option<NodeId>,
}

/// One choice of a [`NativeModel`].
#[derive(Clone, Debug, PartialEq)]
pub struct NativeItem {
    /// The part itself.
    pub node: NodeId,
    /// What it reads.
    pub label: String,
    /// What a screen reader says: its own label, or else [`Self::label`].
    pub spoken: String,
    /// Name of its system symbol.
    pub symbol: Option<String>,
    /// Closes without choosing.
    pub cancel: bool,
    /// Deletes or loses something.
    pub destructive: bool,
    /// Has a divider above it.
    pub separated: bool,
    /// Goes back.
    pub back: bool,
    /// The tab that searches.
    pub search: bool,
    /// Whether it can be picked.
    pub enabled: bool,
    /// Whether it is the current choice.
    pub selected: bool,
    /// What its badge says. Empty is a badge without words: a dot.
    pub badge: Option<String>,
    /// What to send a [`Click`](crate::EventPayload::Click) to when the user picks it.
    pub tap: Option<HandlerId>,
}

impl NativeModel {
    /// Whether the tag has the option `name`, such as `persistent`.
    #[must_use]
    pub fn flag(&self, name: &str) -> bool {
        has_flag(&self.tag, name)
    }

    /// The value of the option `key`, such as `anchor`.
    #[must_use]
    pub fn option(&self, key: &str) -> Option<&str> {
        value_of(&self.tag, key)
    }
}

/// The data of the request at `id` as the arena has it now, or `None` when its tag is not one of a
/// request with parts, or not on a `View`. Read it after a flush, so that what the app has just
/// changed is in it.
#[must_use]
pub fn read(runtime: &Runtime, id: NodeId) -> Option<NativeModel> {
    let node = runtime.get_node(id)?;
    let tag = node.tag.as_deref().filter(|tag| MODELS.contains(&base(tag)))?;
    if node.kind != WidgetKind::View {
        return None;
    }
    let color = node.text_style.color_rgba;
    let mut model = NativeModel {
        tag: tag.to_owned(),
        label: node.a11y_label.clone(),
        hint: node.a11y_hint.clone(),
        tint: (color != ResolvedTextStyle::default().color_rgba).then_some(color),
        title: None,
        message: None,
        items: Vec::new(),
        value: None,
        open: None,
        content: None,
    };
    for part in node.children.iter().filter_map(|&child| runtime.get_node(child)) {
        let Some(tag) = part.tag.as_deref() else { continue };
        let changed = part.event_handlers.get(&EventKind::ValueChanged).copied();
        match base(tag) {
            part::TITLE => model.title.clone_from(&part.text),
            part::MESSAGE => model.message.clone_from(&part.text),
            part::ITEM => model.items.push(item(part, tag)),
            part::VALUE => model.value = part.control.map(|control| (control, changed)),
            part::OPEN => model.open = part.control.map(|control| (control.is_on(), changed)),
            part::CONTENT => model.content = Some(part.id),
            _ => {}
        }
    }
    Some(model)
}

fn item(part: &UiNode, tag: &str) -> NativeItem {
    let label = part.text.clone().unwrap_or_default();
    NativeItem {
        node: part.id,
        spoken: part.a11y_label.clone().unwrap_or_else(|| label.clone()),
        label,
        symbol: value_of(tag, "symbol").map(str::to_owned),
        cancel: has_flag(tag, "cancel"),
        destructive: has_flag(tag, "destructive"),
        separated: has_flag(tag, "separated"),
        back: has_flag(tag, "back"),
        search: has_flag(tag, "search"),
        enabled: !part.a11y_disabled,
        selected: part.a11y_state.selected == Some(true),
        badge: part.a11y_state.value.clone(),
        tap: part.event_handlers.get(&EventKind::Tap).copied(),
    }
}
