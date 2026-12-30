//! What the native bars and sheets show, and when a sheet comes or goes, decided without UIKit.
//! `mounter/native.rs` carries it out.
//!
//! **Nothing here remembers where the user is.** The router (or the app's signal) does. UIKit draws
//! what the arena says now, reports what the user did through the handler of one of the request's
//! parts, and is put back when the app did not agree. That is why no route is
//! pushed on a `UINavigationController` and none is the page of a `UITabBarController`: either would keep a
//! second answer. Where only a controller has a bar we want, it is there for the bar, with empty pages
//! (`mounter/chrome.rs`).

use scion_core::native::{self, NativeItem, NativeModel};
use scion_core::{HandlerId, NodeId, Runtime, WidgetKind};

use crate::choices::{Control, Dialog, MenuBy};
use crate::edges::{contrast, is_dark};

/// A bar the system draws, on its own: no controller stands behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bar {
    /// `UITabBar`.
    Tabs,
    /// `UINavigationBar`, with one item, so that it has nothing to pop.
    Navigation,
    /// `UIToolbar`.
    Toolbar,
}

/// A `scion:native:*` tag this host mounts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// A bar in the page.
    Bar(Bar),
    /// A sheet over it.
    Sheet,
    /// A control in the page.
    Control(Control),
    /// A question over the page.
    Dialog(Dialog),
    /// A menu at another node.
    Menu(MenuBy),
    /// Another class for a text field, picked when it is made. There is nothing to keep in line after that.
    Search,
}

impl Request {
    /// What `tag` on a node of `kind` asks for. `None` when it is not a native request, and the reason
    /// when it is one that this host does not honour: the node is then the plain view it would be
    /// without the tag.
    #[must_use]
    pub fn of(tag: &str, kind: WidgetKind) -> Option<Result<Self, &'static str>> {
        let name = tag.strip_prefix("scion:native:")?;
        let base = &tag[..tag.len() - name.len() + name.find(':').unwrap_or(name.len())];
        let request = match base {
            native::TAB_BAR => Self::Bar(Bar::Tabs),
            native::NAV_BAR => Self::Bar(Bar::Navigation),
            native::TOOLBAR => Self::Bar(Bar::Toolbar),
            native::SHEET => Self::Sheet,
            native::SELECT => Self::Control(Control::Select),
            native::DATE => Self::Control(Control::Date),
            native::TIME => Self::Control(Control::Time),
            native::CALENDAR => Self::Control(Control::Calendar),
            native::SEGMENTED => Self::Control(Control::Segmented),
            native::STEPPER => Self::Control(Control::Stepper),
            native::ALERT => Self::Dialog(Dialog::Alert),
            native::ACTION_SHEET => Self::Dialog(Dialog::ActionSheet),
            native::MENU => Self::Menu(MenuBy::Tap),
            native::CONTEXT_MENU => Self::Menu(MenuBy::Press),
            native::SEARCH => Self::Search,
            _ => return Some(Err("iOS has no such component")),
        };
        Some(match (request, kind) {
            (Self::Search, WidgetKind::TextInput) => Ok(request),
            (Self::Search, _) => Err("a search field is asked for on a text input"),
            (Self::Menu(_), WidgetKind::View) if !name.contains(":anchor=") => Err("a menu needs an anchor=<node> option"),
            (_, WidgetKind::View) => Ok(request),
            _ => Err("a native request is a plain container"),
        })
    }
}

/// One button of a bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarButton {
    /// Its place among the request's items, which is what a press is reported by.
    pub index: usize,
    /// What it reads, where it shows text.
    pub label: String,
    /// What VoiceOver says.
    pub spoken: String,
    /// The SF Symbol it shows.
    pub symbol: Option<String>,
    /// Shown in the system's red.
    pub destructive: bool,
    /// Whether it can be pressed.
    pub enabled: bool,
    /// Whether a group begins with it.
    pub separated: bool,
    /// The tab that searches.
    pub search: bool,
    /// What its badge says; empty for a dot.
    pub badge: Option<String>,
}

/// What a bar draws. The handlers are not in it: they change with every rebuild and are looked up when
/// a button is pressed ([`taps`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarContent {
    /// The title of a navigation bar.
    pub title: Option<String>,
    /// The line under it, from iOS 26.
    pub subtitle: Option<String>,
    /// Its button at the start.
    pub back: Option<BarButton>,
    /// The tabs or actions, in order.
    pub buttons: Vec<BarButton>,
    /// The accent (`0xRRGGBBAA`), when the theme has one.
    pub tint: Option<u32>,
    /// Whether its text is light: the app is dark, whatever the system is, or what the bar lies over is
    /// ([`Self::over`]).
    pub dark: bool,
}

/// The symbol of a back button. It points the other way in a right-to-left layout by itself.
const BACK_SYMBOL: &str = "chevron.backward";

impl BarContent {
    /// What `bar` draws for `model`.
    #[must_use]
    pub fn of(bar: Bar, model: &NativeModel, dark: bool) -> Self {
        let button = |(index, item): (usize, &NativeItem)| BarButton {
            index,
            label: item.label.clone(),
            spoken: item.spoken.clone(),
            symbol: item.symbol.clone().or_else(|| item.back.then(|| BACK_SYMBOL.to_owned())),
            destructive: item.destructive,
            enabled: item.enabled,
            separated: item.separated,
            search: item.search,
            badge: item.badge.clone(),
        };
        // Only a navigation bar has a place to go back from.
        let goes_back = |item: &NativeItem| bar == Bar::Navigation && item.back;
        let items = || model.items.iter().enumerate();
        Self {
            title: model.title.clone().filter(|_| bar == Bar::Navigation),
            subtitle: model.message.clone().filter(|_| bar == Bar::Navigation),
            back: items().find(|(_, item)| goes_back(item)).map(button),
            buttons: items().filter(|(_, item)| !goes_back(item)).map(button).collect(),
            tint: model.tint,
            dark,
        }
    }

    /// The same bar over a plain colour of the app's. A bar of Liquid Glass has no colour of its own to
    /// read on: its title is on what is behind it, and so is the accent of the chosen tab, near enough. An
    /// accent that cannot be told from there gives way to white or black.
    #[must_use]
    pub fn over(mut self, behind: Option<u32>) -> Self {
        /// What WCAG asks of large text and of the parts of a control.
        const LEGIBLE: f32 = 3.0;
        if let Some(behind) = behind {
            self.dark = is_dark(behind);
            let label = if self.dark { 0xFFFF_FFFF } else { 0x0000_00FF };
            self.tint = self.tint.map(|tint| if contrast(tint, behind) < LEGIBLE { label } else { tint });
        }
        self
    }
}

impl BarContent {
    /// Whether `shown` has the same items, and only its badges, its accent or its appearance differ. Those are written on the
    /// items there are: new items would have the chosen tab light up again each time a message comes or the page behind the bar
    /// changes its colour.
    #[must_use]
    pub fn has_the_items_of(&self, shown: &Self) -> bool {
        let bare = |content: &Self| {
            let mut content = Self { tint: None, dark: false, ..content.clone() };
            content.buttons.iter_mut().for_each(|button| button.badge = None);
            content
        };
        self != shown && bare(self) == bare(shown)
    }
}

/// The handler of each of the request's items.
#[must_use]
pub fn taps(model: &NativeModel) -> Vec<Option<HandlerId>> {
    model.items.iter().map(|item| item.tap).collect()
}

/// The current tab: the item the router says is selected.
#[must_use]
pub fn selected(model: &NativeModel) -> Option<usize> {
    model.items.iter().position(|item| item.selected)
}

/// What to change on a bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarStep {
    /// Give it all its items again.
    pub rebuild: bool,
    /// Make this the current tab, or none.
    pub select: Option<Option<usize>>,
}

impl BarStep {
    /// How a bar that shows `shown`, with `current` selected **on the bar itself**, comes to show
    /// `content` with `wanted` selected.
    ///
    /// UIKit selects the tab under the finger before it says so. Asking the bar, and not what was
    /// last written to it, is what puts it back when a gate or the app kept the user where they were:
    /// nothing in the arena has changed then.
    #[must_use]
    pub fn of(shown: Option<&BarContent>, current: Option<usize>, content: &BarContent, wanted: Option<usize>) -> Self {
        let rebuild = shown != Some(content);
        // New items come with none of them selected.
        let current = if rebuild { None } else { current };
        Self { rebuild, select: (current != wanted).then_some(wanted) }
    }
}

/// How tall a bar is in a container `height` points tall that ends in the bottom inset.
///
/// A tab bar covers the inset and keeps its items out of it. A toolbar stands on the inset, and the
/// system carries its background down. Where something else already keeps the inset clear, the
/// container is only the row.
#[must_use]
pub fn bar_height(bar: Bar, height: f32, safe_bottom: f32) -> f32 {
    /// What a toolbar needs, on every iPhone and iPad.
    const ROW: f32 = 44.0;
    match bar {
        Bar::Tabs | Bar::Navigation => height,
        Bar::Toolbar => (height - safe_bottom).max(height.min(ROW)),
    }
}

/// Whether `id` can be seen: neither it nor anything it is in is hidden. A sheet is not in the page, so
/// this is what closes one whose screen went behind a gate, another tab or a pushed screen, as the
/// drawn one goes with its screen. The app's signal is not touched, and it opens again with the screen.
#[must_use]
pub fn on_screen(runtime: &Runtime, id: NodeId) -> bool {
    let viewport = runtime.viewport();
    let mut at = Some(id);
    while let Some(id) = at {
        let Some(node) = runtime.get_node(id) else { return false };
        if node.resolved_visibility(&viewport).hidden {
            return false;
        }
        at = node.parent;
    }
    true
}

/// Whether the sheet request at `id` should be on screen now.
#[must_use]
pub fn wants_sheet(runtime: &Runtime, id: NodeId) -> bool {
    let open = native::read(runtime, id).and_then(|model| model.open);
    open.is_some_and(|(open, _)| open) && on_screen(runtime, id)
}

/// A height a sheet rests at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Detent {
    /// The system's half height.
    Medium,
    /// The system's full height.
    Large,
    /// This part of the tallest a sheet can be. From iOS 16.
    Fraction(f32),
}

/// The heights for `fractions`, lowest first and each once: two equal ones are a stop at which a drag
/// does nothing. Without `custom` (iOS 15) there are only the system's two.
#[must_use]
pub fn detents(fractions: &[f32], custom: bool) -> Vec<Detent> {
    let mut fractions: Vec<f32> = fractions.iter().copied().filter(|f| f.is_finite() && *f > 0.0).collect();
    fractions.sort_by(f32::total_cmp);
    if fractions.is_empty() {
        fractions.push(0.65);
    }
    let mut detents: Vec<Detent> = fractions
        .into_iter()
        .map(|fraction| match fraction {
            f if f >= 0.99 => Detent::Large,
            f if custom => Detent::Fraction(f),
            f if f >= 0.85 => Detent::Large,
            _ => Detent::Medium,
        })
        .collect();
    detents.dedup();
    detents
}

/// The fractions in the `detents=a/b` option of a sheet's tag.
#[must_use]
pub fn detent_option(model: &NativeModel) -> Vec<f32> {
    model.option("detents").unwrap_or_default().split('/').filter_map(|f| f.parse().ok()).collect()
}

/// Who wants a sheet open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    /// A `scion:native:sheet` node whose `open` part is on.
    Request(NodeId),
    /// The router's, opened and closed by `PresentSheet` and `DismissSheet`.
    Router,
}

/// What to do about sheets now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetStep {
    /// Present it.
    Present(Sheet),
    /// Dismiss it, and say when it has gone ([`SheetDesk::gone`]).
    Close(Sheet),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Open,
    /// On screen, but what it was opened for no longer exists.
    Orphaned,
    Closing,
}

/// The one sheet on screen. It is not a record of what should be open: that is asked for each time,
/// and this only holds how far UIKit is with the last answer.
#[derive(Debug, Default)]
pub struct SheetDesk {
    showing: Option<(Sheet, Phase)>,
}

impl SheetDesk {
    /// The sheet on screen, from being presented until it has gone.
    #[must_use]
    pub fn showing(&self) -> Option<Sheet> {
        self.showing.map(|(sheet, _)| sheet)
    }

    /// Whether it was presented and nobody but the user can have closed it.
    #[must_use]
    pub fn is_open(&self) -> bool {
        matches!(self.showing, Some((_, Phase::Open)))
    }

    /// The step towards `wanted`, oldest first. One sheet at a time: the next waits until the last has
    /// finished closing, and opens if it is still wanted then.
    pub fn next(&mut self, wanted: &[Sheet]) -> Option<SheetStep> {
        match self.showing {
            None => {
                let sheet = *wanted.first()?;
                self.showing = Some((sheet, Phase::Open));
                Some(SheetStep::Present(sheet))
            }
            Some((_, Phase::Closing)) => None,
            Some((sheet, Phase::Open)) if wanted.contains(&sheet) => None,
            Some((sheet, _)) => {
                self.showing = Some((sheet, Phase::Closing));
                Some(SheetStep::Close(sheet))
            }
        }
    }

    /// The node or op behind `sheet` is gone. A rebuilt tree may use the same id again at once, for
    /// something else, so asking whether it is still wanted would not close it.
    pub fn orphan(&mut self, sheet: Sheet) {
        if self.showing == Some((sheet, Phase::Open)) {
            self.showing = Some((sheet, Phase::Orphaned));
        }
    }

    /// It has left the screen, whoever closed it. `true` with it when that was the user.
    pub fn gone(&mut self) -> Option<(Sheet, bool)> {
        self.showing.take().map(|(sheet, phase)| (sheet, phase == Phase::Open))
    }
}

/// Whether a touch on a view stops at it, on the way from a finger to the scrim behind: it paints
/// something. A material paints without a background colour, and so does a bar of the system's.
#[must_use]
pub fn stops_backdrop_tap(background_alpha: f64, has_material: bool, is_bar: bool) -> bool {
    background_alpha > 0.01 || has_material || is_bar
}
