//! `scion:native:*` bars and sheets, and the router's sheet. What they show and when they come and go is
//! decided in [`crate::navigation`]; this hands it to UIKit and reports back what the user did.
//!
//! Everything is settled at the end of a flush, from the arena, and also when the flush changed nothing:
//! an app that refuses a tab changes nothing, and the bar must go back all the same.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, NSObjectProtocol, ProtocolObject};
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSObject, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIAdaptivePresentationControllerDelegate, UIBarButtonItem, UIBarButtonItemStyle,
    UIBarPosition, UIBarPositioning, UIBarPositioningDelegate, UIColor, UIModalPresentationStyle,
    UINavigationBar, UINavigationBarDelegate, UINavigationItem, UIPresentationController, UISemanticContentAttribute,
    UIMutableTraits, UISheetPresentationControllerDetent, UISheetPresentationControllerDetentResolutionContext, UITabBar,
    UIScrollView, UITab, UITabBarController, UITabBarControllerDelegate, UITabBarDelegate, UITabBarItem, UIToolbar, UIToolbarDelegate, UITraitEnvironment, UIUserInterfaceSizeClass, UIUserInterfaceStyle,
    UIView, UIViewAutoresizing, UIViewController,
};
use scion_core::native::NativeModel;
use scion_core::{EventPayload, Frame, HandlerId, NodeId, Runtime, WidgetKind, native};

use super::backdrop::background_alpha;
use super::chrome::{TabChrome, TitleChrome, place};
use super::dialogs::Talk;
use super::glass::liquid_glass_available;
use super::menus::MountedMenu;
use super::pickers::{MountedControl, symbol};
use super::{IosMounter, TAG_SHEET, uicolor_from_rgba, user_interface_style};
use crate::app::{enqueue_event_and_flush, flush_soon, log_unsupported_once};
use crate::navigation::{
    Bar, BarButton, BarContent, BarStep, Detent, Request, Sheet, SheetDesk, SheetStep, bar_height, detent_option,
    detents, on_screen, selected, taps, wants_sheet,
};

/// The native requests that are mounted.
#[derive(Default)]
pub(super) struct Natives {
    /// Every request node, oldest first.
    pub(super) requests: Vec<(NodeId, Request)>,
    bars: HashMap<NodeId, MountedBar>,
    desk: SheetDesk,
    hosted: Option<Hosted>,
    /// Detents of the sheet the router's ops say is open, and whether it comes animated.
    router_sheet: Option<(Vec<f32>, bool)>,
    /// How often a window was waited for in a row.
    pub(super) no_window: Cell<u8>,
    /// The scroll view under each bar that follows one.
    pub(super) scrollers: HashMap<NodeId, NodeId>,
    /// The plain colour each bar of Liquid Glass lies over, where the app painted one.
    pub(super) behind: HashMap<NodeId, Option<u32>>,
    /// The dialog on screen, and how far UIKit is with it.
    pub(super) dialogs: SheetDesk,
    pub(super) talk: Option<Talk>,
    pub(super) controls: HashMap<NodeId, MountedControl>,
    pub(super) menus: HashMap<NodeId, MountedMenu>,
    /// Whether the router's sheet goes at once. A gate that closes over it asks for that.
    router_cut: bool,
}

impl Natives {
    /// Whether the bar in `id` fades the page under it by itself.
    pub(super) fn fades_itself(&self, id: NodeId) -> bool {
        self.bars.get(&id).is_some_and(|bar| matches!(bar.view, BarView::Title(_)))
    }

    /// The containers of the system bars.
    pub(super) fn bars(&self) -> impl Iterator<Item = NodeId> {
        self.requests.iter().filter(|(_, request)| matches!(request, Request::Bar(_))).map(|(id, _)| *id)
    }

    /// Whose content `id` is, while it is in a sheet.
    pub(super) fn sheet_of(&self, id: NodeId) -> Option<Sheet> {
        self.hosted.as_ref().filter(|hosted| hosted.content == Some(id)).map(|hosted| hosted.sheet)
    }
}

/// A sheet on screen, and the node whose view is in it.
struct Hosted {
    sheet: Sheet,
    content: Option<NodeId>,
    controller: Retained<UIViewController>,
    delegate: Retained<ScionSheetDelegate>,
}

enum BarView {
    Tabs(Retained<UITabBar>),
    Navigation(Retained<UINavigationBar>),
    Toolbar(Retained<UIToolbar>),
    /// A navigation bar with a title that collapses.
    Title(TitleChrome),
    /// A tab bar with a search tab.
    TabsPlus(TabChrome),
}

struct MountedBar {
    kind: Bar,
    view: BarView,
    target: Retained<ScionBarTarget>,
    shown: Option<BarContent>,
}

pub(super) struct BarIvars {
    /// The handler of each item, as the app last built them.
    taps: RefCell<Vec<Option<HandlerId>>>,
    /// The tab the app wants, as of the last flush.
    wanted: Cell<Option<usize>>,
    position: UIBarPosition,
}

define_class!(
    /// Delegate of a system bar and target of its buttons. An item is named by its `tag`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionBarTarget"]
    #[ivars = BarIvars]
    pub(super) struct ScionBarTarget;

    unsafe impl NSObjectProtocol for ScionBarTarget {}

    unsafe impl UIBarPositioningDelegate for ScionBarTarget {
        /// Which edge of the window the bar is at, so that its background runs on to it.
        #[unsafe(method(positionForBar:))]
        fn position_for_bar(&self, _bar: &ProtocolObject<dyn UIBarPositioning>) -> UIBarPosition {
            self.ivars().position
        }
    }

    unsafe impl UINavigationBarDelegate for ScionBarTarget {}

    unsafe impl UIToolbarDelegate for ScionBarTarget {}

    unsafe impl UITabBarDelegate for ScionBarTarget {
        #[unsafe(method(tabBar:didSelectItem:))]
        fn did_select(&self, _bar: &UITabBar, item: &UITabBarItem) {
            self.press(item.tag());
        }
    }

    impl ScionBarTarget {
        #[unsafe(method(pressItem:))]
        fn press_item(&self, item: &UIBarButtonItem) {
            self.press(item.tag());
        }
    }
);

define_class!(
    /// Answers a `UITabBarController`. A class of its own, because its method came with iOS 18: a debug build ends when a class
    /// is made that has a method of a protocol the system does not know, and every bar has a [`ScionBarTarget`].
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionTabsTarget"]
    #[ivars = Retained<ScionBarTarget>]
    pub(super) struct ScionTabsTarget;

    unsafe impl NSObjectProtocol for ScionTabsTarget {}

    unsafe impl UITabBarControllerDelegate for ScionTabsTarget {
        /// The router is asked first. It has answered when the press returns, and only a tab it went to is selected. Where the
        /// answer has to wait, the flush that brings it selects the tab.
        ///
        /// The flush may also have given the bar other tabs. UIKit ends the app when it is told to select one that is gone.
        #[unsafe(method(tabBarController:shouldSelectTab:))]
        fn should_select(&self, tabs: &UITabBarController, tab: &UITab) -> bool {
            place(tabs, tab).is_some_and(|index| {
                self.ivars().press(index as isize);
                self.ivars().ivars().wanted.get() == Some(index) && place(tabs, tab) == Some(index)
            })
        }
    }
);

impl ScionTabsTarget {
    fn new(bar: &Retained<ScionBarTarget>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(bar.clone());
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }
}

impl ScionBarTarget {
    fn new(position: UIBarPosition, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(BarIvars { taps: RefCell::default(), wanted: Cell::new(None), position });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }

    /// Runs the handler of item `tag`. The flush after it puts the bar where the app says.
    fn press(&self, tag: isize) {
        let tap = usize::try_from(tag).ok().and_then(|index| self.ivars().taps.borrow().get(index).copied().flatten());
        match tap {
            Some(tap) => enqueue_event_and_flush(tap, EventPayload::Click),
            None => flush_soon(),
        }
    }

    pub(super) fn button(&self, button: &BarButton, mtm: MainThreadMarker) -> Retained<UIBarButtonItem> {
        let image = button.symbol.as_deref().and_then(symbol);
        // SAFETY: this implements `pressItem:`, and [`MountedBar::detach`] takes it off the items before
        // it goes, as they do not retain it.
        let item = unsafe {
            match &image {
                Some(image) => UIBarButtonItem::initWithImage_style_target_action(
                    mtm.alloc(),
                    Some(image),
                    UIBarButtonItemStyle::Plain,
                    Some(self.as_ref()),
                    Some(sel!(pressItem:)),
                ),
                None => UIBarButtonItem::initWithTitle_style_target_action(
                    mtm.alloc(),
                    Some(&NSString::from_str(&button.label)),
                    UIBarButtonItemStyle::Plain,
                    Some(self.as_ref()),
                    Some(sel!(pressItem:)),
                ),
            }
        };
        item.setTag(button.index as isize);
        item.setEnabled(button.enabled);
        item.setAccessibilityLabel(Some(&NSString::from_str(&button.spoken)), mtm);
        if button.destructive {
            item.setTintColor(Some(&UIColor::systemRedColor()));
        }
        item
    }
}

impl MountedBar {
    /// Puts the bar in `room`. One that needs a controller becomes a child of `parent`; without a parent it is
    /// the plain bar.
    fn new(kind: Bar, model: &NativeModel, room: &UIView, parent: Option<&UIViewController>, frame: CGRect, mtm: MainThreadMarker) -> Self {
        let position = if kind == Bar::Navigation { UIBarPosition::TopAttached } else { UIBarPosition::Bottom };
        let target = ScionBarTarget::new(position, mtm);
        let searches = model.items.iter().any(|item| item.search);
        let view = match (kind, parent) {
            (Bar::Navigation, Some(parent)) if model.flag("large") => {
                BarView::Title(TitleChrome::new(parent, room, frame, mtm))
            }
            (Bar::Tabs, Some(parent)) if searches && TabChrome::is_available(mtm) => {
                let delegate = ScionTabsTarget::new(&target, mtm);
                BarView::TabsPlus(TabChrome::new(parent, room, frame, delegate, mtm))
            }
            (Bar::Tabs, _) => {
                let bar = UITabBar::initWithFrame(mtm.alloc(), frame);
                bar.setDelegate(Some(ProtocolObject::from_ref(&*target)));
                BarView::Tabs(bar)
            }
            (Bar::Navigation, _) => {
                let bar = UINavigationBar::initWithFrame(mtm.alloc(), frame);
                bar.setDelegate(Some(ProtocolObject::from_ref(&*target)));
                BarView::Navigation(bar)
            }
            (Bar::Toolbar, _) => {
                let bar = UIToolbar::initWithFrame(mtm.alloc(), frame);
                bar.setDelegate(Some(ProtocolObject::from_ref(&*target)));
                BarView::Toolbar(bar)
            }
        };
        let mounted = Self { kind, view, target, shown: None };
        if let Some(bar) = mounted.outer().filter(|bar| bar.superview().is_none()) {
            room.addSubview(&bar);
        }
        mounted
    }

    /// The bar itself.
    fn bar(&self) -> Retained<UIView> {
        match &self.view {
            BarView::Tabs(bar) => bar.clone().into_super(),
            BarView::Navigation(bar) => bar.clone().into_super(),
            BarView::Toolbar(bar) => bar.clone().into_super(),
            BarView::Title(chrome) => chrome.bar().into_super(),
            BarView::TabsPlus(chrome) => chrome.bar().into_super(),
        }
    }

    /// What stands in the container: the bar, or the view of its controller.
    fn outer(&self) -> Option<Retained<UIView>> {
        match &self.view {
            BarView::Title(chrome) => chrome.view(),
            BarView::TabsPlus(chrome) => chrome.view(),
            _ => Some(self.bar()),
        }
    }

    fn follow(&self, scroller: Option<&UIScrollView>) {
        if let BarView::Title(chrome) = &self.view {
            chrome.follow(scroller);
        }
    }

    /// The tab the bar itself has selected.
    fn current(&self) -> Option<usize> {
        match &self.view {
            BarView::Tabs(bar) => bar.selectedItem().and_then(|item| usize::try_from(item.tag()).ok()),
            BarView::TabsPlus(chrome) => chrome.current(),
            _ => None,
        }
    }

    /// Writes the badges on the tabs there are.
    fn badge(&self, content: &BarContent) {
        if let BarView::TabsPlus(chrome) = &self.view {
            chrome.badge(content);
        }
        let BarView::Tabs(bar) = &self.view else { return };
        for (item, tab) in bar.items().iter().flat_map(|items| items.iter()).zip(&content.buttons) {
            item.setBadgeValue(tab.badge.as_deref().map(NSString::from_str).as_deref());
        }
    }

    fn show(&mut self, content: BarContent, wanted: Option<usize>, mtm: MainThreadMarker) {
        let wanted = wanted.filter(|_| self.kind == Bar::Tabs);
        if self.shown.as_ref().is_some_and(|shown| content.has_the_items_of(shown)) {
            self.dress(&content);
            self.badge(&content);
            self.shown = Some(content.clone());
        }
        self.target.ivars().wanted.set(wanted);
        let step = BarStep::of(self.shown.as_ref(), self.current(), &content, wanted);
        if step.rebuild {
            self.rebuild(&content, mtm);
            self.shown = Some(content);
        }
        if let (Some(tab), BarView::TabsPlus(chrome)) = (step.select, &self.view)
            // A controller has always one selected, also just after it got its tabs.
            && chrome.current() != tab
        {
            chrome.select(tab);
        }
        if let (Some(tab), BarView::Tabs(bar)) = (step.select, &self.view) {
            // UIKit tells the delegate about the user's choices only, never about this one.
            let item = tab.and_then(|tab| bar.items()?.iter().find(|item| item.tag() == tab as isize));
            bar.setSelectedItem(item.as_deref());
        }
    }

    /// Light or dark, and its accent.
    fn dress(&self, content: &BarContent) {
        let bar = self.bar();
        bar.setOverrideUserInterfaceStyle(user_interface_style(content.dark));
        // SAFETY: a live color, or none for the system's.
        unsafe { bar.setTintColor(content.tint.map(uicolor_from_rgba).as_deref()) };
    }

    fn rebuild(&self, content: &BarContent, mtm: MainThreadMarker) {
        match &self.view {
            BarView::Title(chrome) => chrome.show(content, &self.target, mtm),
            BarView::TabsPlus(chrome) => chrome.show(content, mtm),
            _ => {}
        }
        self.dress(content);
        let buttons = || content.buttons.iter().map(|button| self.target.button(button, mtm));
        match &self.view {
            BarView::Tabs(bar) => {
                let tabs: Vec<_> = content
                    .buttons
                    .iter()
                    .map(|tab| {
                        let image = tab.symbol.as_deref().and_then(symbol);
                        let title = NSString::from_str(&tab.label);
                        let item = UITabBarItem::initWithTitle_image_tag(
                            mtm.alloc(),
                            Some(&title),
                            image.as_deref(),
                            tab.index as isize,
                        );
                        item.setEnabled(tab.enabled);
                        if tab.spoken != tab.label {
                            item.setAccessibilityLabel(Some(&NSString::from_str(&tab.spoken)), mtm);
                        }
                        item
                    })
                    .collect();
                bar.setItems(Some(&NSArray::from_retained_slice(&tabs)));
                self.badge(content);
            }
            BarView::Navigation(bar) => {
                let title = NSString::from_str(content.title.as_deref().unwrap_or_default());
                let item = UINavigationItem::initWithTitle(mtm.alloc(), &title);
                let back = content.back.as_ref().map(|back| self.target.button(back, mtm));
                item.setLeftBarButtonItem(back.as_deref());
                // UIKit places them from the end inwards.
                let actions: Vec<_> = buttons().rev().collect();
                item.setRightBarButtonItems(Some(&NSArray::from_retained_slice(&actions)));
                bar.setItems(Some(&NSArray::from_retained_slice(&[item])));
            }
            BarView::Toolbar(bar) => {
                // Buttons next to each other share one piece of glass. An app that makes no groups has each of
                // them on its own.
                let grouped = content.buttons.iter().skip(1).any(|button| button.separated);
                let mut items = Vec::new();
                for (shown, button) in content.buttons.iter().zip(buttons()) {
                    if !items.is_empty() && (shown.separated || !grouped) {
                        items.push(UIBarButtonItem::flexibleSpaceItem(mtm));
                    }
                    items.push(button);
                }
                bar.setItems(Some(&NSArray::from_retained_slice(&items)));
            }
            BarView::Title(_) | BarView::TabsPlus(_) => {}
        }
    }

    /// Takes the target off the bar and lets go of it: neither the bar nor its items retain it, and an
    /// exiting view outlives its node.
    fn detach(self) {
        let release = |items: Option<Retained<NSArray<UIBarButtonItem>>>| {
            for item in items.iter().flat_map(|items| items.iter()) {
                // SAFETY: no target is a valid target.
                unsafe { item.setTarget(None) };
            }
        };
        match &self.view {
            BarView::Tabs(bar) => bar.setDelegate(None),
            BarView::TabsPlus(chrome) => chrome.detach(),
            BarView::Title(chrome) => {
                // Its bar belongs to its controller, which is the delegate.
                for item in chrome.bar().items().iter().flat_map(|items| items.iter()) {
                    release(item.leftBarButtonItems());
                    release(item.rightBarButtonItems());
                }
                chrome.detach();
            }
            BarView::Navigation(bar) => {
                bar.setDelegate(None);
                for item in bar.items().iter().flat_map(|items| items.iter()) {
                    release(item.leftBarButtonItems());
                    release(item.rightBarButtonItems());
                }
            }
            BarView::Toolbar(bar) => {
                bar.setDelegate(None);
                release(bar.items());
            }
        }
        // The press being handled may be what removes the bar: let its action return first.
        let _ = Retained::autorelease_ptr(self.target);
    }
}

struct SheetIvars {
    /// The `ValueChanged` handler of the sheet's `open` part.
    open: Cell<Option<HandlerId>>,
    /// Whether the sheet has left the screen.
    gone: Cell<bool>,
}

define_class!(
    /// Hears from UIKit that a sheet was swiped away. UIKit does not say so when code dismisses it.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionSheetDelegate"]
    #[ivars = SheetIvars]
    struct ScionSheetDelegate;

    unsafe impl NSObjectProtocol for ScionSheetDelegate {}

    unsafe impl UIAdaptivePresentationControllerDelegate for ScionSheetDelegate {
        #[unsafe(method(presentationControllerDidDismiss:))]
        fn did_dismiss(&self, _controller: &UIPresentationController) {
            self.ivars().gone.set(true);
            // The app's answer is in the arena when the flush this causes settles the sheets.
            match self.ivars().open.get() {
                Some(open) => enqueue_event_and_flush(open, EventPayload::Value(0.0)),
                None => flush_soon(),
            }
        }
    }
);

impl ScionSheetDelegate {
    fn new(open: Option<HandlerId>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(SheetIvars { open: Cell::new(open), gone: Cell::new(false) });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }
}

/// The system's detent for `detent`.
fn system_detent(detent: Detent, mtm: MainThreadMarker) -> Retained<UISheetPresentationControllerDetent> {
    type Context = ProtocolObject<dyn UISheetPresentationControllerDetentResolutionContext>;
    match detent {
        Detent::Medium => UISheetPresentationControllerDetent::mediumDetent(mtm),
        Detent::Large => UISheetPresentationControllerDetent::largeDetent(mtm),
        Detent::Fraction(fraction) => {
            let resolver = RcBlock::new(move |context: NonNull<Context>| -> CGFloat {
                // SAFETY: UIKit passes a context that lives for the call.
                unsafe { context.as_ref() }.maximumDetentValue() * CGFloat::from(fraction)
            });
            UISheetPresentationControllerDetent::customDetentWithIdentifier_resolver(None, &resolver, mtm)
        }
    }
}

/// Whether a sheet can rest at any height (iOS 16).
fn has_custom_detents() -> bool {
    let detent: &AnyClass = UISheetPresentationControllerDetent::class();
    detent.class_method(sel!(customDetentWithIdentifier:resolver:)).is_some()
}

/// Gives `controller` and what UIKit puts around it the app's appearance. The material of a sheet and its
/// grabber are not in the view of the controller: they belong to its presentation, which has the traits of
/// the window.
pub(super) fn set_appearance(controller: &UIViewController, style: UIUserInterfaceStyle) {
    controller.setOverrideUserInterfaceStyle(style);
    // From iOS 17. Before 26 a sheet is painted, and there is no material to give it to.
    if let Some(presentation) = controller.presentationController()
        && presentation.respondsToSelector(sel!(traitOverrides))
    {
        presentation.traitOverrides().setUserInterfaceStyle(style);
    }
}

/// How high UIKit makes a tab bar in `room`, above the bottom inset. It is not the same on an iPhone, in a narrow window of an iPad
/// and in a wide one, and in a bar that is lower than that the icons stand on their labels.
fn tab_bar_height(room: &UIView, mtm: MainThreadMarker) -> f32 {
    let size = room.bounds().size;
    /// Where it stands decides which inset it has.
    const NEAR_THE_EDGE: CGFloat = 60.0;
    let frame = CGRect::new(CGPoint::new(0.0, size.height - NEAR_THE_EDGE), CGSize::new(size.width, NEAR_THE_EDGE));
    let bar = UITabBar::initWithFrame(mtm.alloc(), frame);
    let items = [0, 1].map(|tag| {
        UITabBarItem::initWithTitle_image_tag(mtm.alloc(), Some(&NSString::from_str("Tab")), symbol("circle").as_deref(), tag)
    });
    bar.setItems(Some(&NSArray::from_retained_slice(&items)));
    room.addSubview(&bar);
    let height = bar.sizeThatFits(CGSize::new(size.width, size.height)).height - bar.safeAreaInsets().bottom;
    bar.removeFromSuperview();
    height as f32
}

impl IosMounter {
    /// Has the layout ask UIKit how high a tab bar is, once an app builds one.
    pub(crate) fn offer_tab_bar_height(&self) {
        let (room, mtm) = (objc2::rc::Weak::from_retained(&self.root_container), self.mtm);
        native::set_tab_bar_measure(Some(std::rc::Rc::new(move || room.load().map(|room| tab_bar_height(&room, mtm)))));
    }

    /// Remembers `id` when its tag asks for a native component; says so when it is one iOS lacks.
    pub(super) fn note_request(&mut self, id: NodeId, runtime: &Runtime) {
        let Some(node) = runtime.get_node(id) else { return };
        let Some(tag) = node.tag.as_deref() else { return };
        match Request::of(tag, node.kind) {
            // The class was all there is to it.
            Some(Ok(Request::Search)) => {}
            Some(Ok(request)) => self.native.requests.push((id, request)),
            Some(Err(why)) if native::refuse(tag, why) => log_unsupported_once(&format!("`{tag}`: {why}")),
            _ => {}
        }
    }

    /// Forgets `id`: its bar goes, and a sheet it opened or fills closes without a report.
    pub(super) fn forget_request(&mut self, id: NodeId) {
        self.native.requests.retain(|(node, _)| *node != id);
        self.native.behind.remove(&id);
        self.native.scrollers.remove(&id);
        if let Some(bar) = self.native.bars.remove(&id) {
            bar.detach();
        }
        self.forget_control(id);
        self.forget_menu(id);
        self.native.dialogs.orphan(Sheet::Request(id));
        self.native.desk.orphan(Sheet::Request(id));
        if let Some(sheet) = self.native.sheet_of(id) {
            self.native.desk.orphan(sheet);
            if sheet == Sheet::Router {
                self.native.router_sheet = None;
            }
        }
    }

    /// The router's ops say that its sheet is open. It is presented when the flush settles, once the
    /// content has its frames.
    pub(super) fn open_router_sheet(&mut self, detents: &[f32], animated: bool) {
        self.native.router_sheet = Some((if detents.is_empty() { vec![0.6, 0.99] } else { detents.to_vec() }, animated));
    }

    /// The router's ops say that it is closed.
    pub(super) fn close_router_sheet(&mut self, animated: bool) {
        self.native.router_sheet = None;
        self.native.router_cut = !animated;
    }

    /// Brings every bar and sheet in line with what the arena says now. Not to be called while input
    /// still waits for the app: a tab or a swipe it has not heard of yet would look refused.
    pub(crate) fn settle_native(&mut self, runtime: &Runtime) {
        self.settle_appearance(runtime);
        self.settle_bars(runtime);
        self.settle_controls(runtime);
        self.settle_menus(runtime);
        self.settle_sheets(runtime);
        self.settle_dialogs(runtime);
    }

    /// Gives what UIKit draws the app's own appearance, which need not be the system's: materials,
    /// switches, spinners, text cursors, the keyboard and web pages take theirs from the view they are
    /// in. The root view keeps the system's, because that is where the host reads it.
    fn settle_appearance(&mut self, runtime: &Runtime) {
        let dark = runtime.viewport().dark_mode;
        if self.dark.replace(dark) == Some(dark) {
            return;
        }
        let style = user_interface_style(dark);
        for (id, view) in &self.views {
            if runtime.root() == Some(*id) || self.kinds.get(id) == Some(&WidgetKind::Screen) {
                view.setOverrideUserInterfaceStyle(style);
            }
        }
        if let Some(hosted) = &self.native.hosted {
            set_appearance(&hosted.controller, style);
        }
        if let Some(talk) = &self.native.talk {
            talk.wear(style);
        }
    }

    /// The controller whose view Scion is in: its own root controller, or that of the app it is embedded in.
    fn controller_around(&self) -> Option<Retained<UIViewController>> {
        let mut at = self.root_container.nextResponder();
        while let Some(responder) = at {
            match responder.downcast::<UIViewController>() {
                Ok(controller) => return Some(controller),
                Err(other) => at = other.nextResponder(),
            }
        }
        None
    }

    fn settle_bars(&mut self, runtime: &Runtime) {
        let viewport = runtime.viewport();
        let parent = self.controller_around();
        for &(id, request) in &self.native.requests {
            let Request::Bar(kind) = request else { continue };
            let (Some(model), Some(container)) = (native::read(runtime, id), self.views.get(&id)) else { continue };
            let size = container.bounds().size;
            // Behind an introduction or a lock the bar has no size yet. UIKit fits the labels of a tab bar when it gets its tabs,
            // and one that got them without a width shows none, or "Dis…", until each tab has been chosen once.
            if size.width <= 0.0 && !self.native.bars.contains_key(&id) {
                continue;
            }
            let height = bar_height(kind, size.height as f32, viewport.safe_insets.bottom);
            let frame = CGRect::new(CGPoint::ZERO, CGSize::new(size.width, height.into()));
            let bar = self.native.bars.entry(id).or_insert_with(|| {
                let bar = MountedBar::new(kind, &model, container, parent.as_deref(), frame, self.mtm);
                if viewport.direction.is_rtl() {
                    bar.bar().setSemanticContentAttribute(UISemanticContentAttribute::ForceRightToLeft);
                }
                bar
            });
            if let Some(outer) = bar.outer().filter(|outer| outer.frame() != frame) {
                outer.setFrame(frame);
            }
            let scroller = self.native.scrollers.get(&id).and_then(|id| self.views.get(id));
            bar.follow(scroller.and_then(|view| view.downcast_ref::<UIScrollView>()));
            bar.target.ivars().taps.replace(taps(&model));
            let behind = self.native.behind.get(&id).copied().flatten();
            bar.show(BarContent::of(kind, &model, viewport.dark_mode).over(behind), selected(&model), self.mtm);
        }
    }

    fn settle_sheets(&mut self, runtime: &Runtime) {
        if let Some(hosted) = &self.native.hosted {
            // Not to be found on screen without a word from UIKit: it never got there, or the app Scion is
            // embedded in dismissed what it stood on.
            let lost = self.native.desk.is_open()
                && !hosted.controller.isBeingPresented()
                && hosted.controller.presentingViewController().is_none();
            let open = self.open_handler(hosted.sheet, hosted.content, runtime);
            hosted.delegate.ivars().open.set(open);
            let told = hosted.delegate.ivars().gone.get();
            if told || lost {
                self.release_sheet(runtime);
                if let (false, Some(open)) = (told, open) {
                    // Settled again after the app has heard.
                    enqueue_event_and_flush(open, EventPayload::Value(0.0));
                    return;
                }
            }
        }
        let mut wanted: Vec<Sheet> = self.native.router_sheet.iter().map(|_| Sheet::Router).collect();
        let requests = self.native.requests.iter().filter(|(_, request)| *request == Request::Sheet);
        wanted.extend(requests.filter(|(id, _)| wants_sheet(runtime, *id)).map(|&(id, _)| Sheet::Request(id)));
        self.hide_waiting(runtime);
        // A sheet cannot stand on a dialog, and its end leads back here.
        if self.native.desk.showing().is_none()
            && !wanted.is_empty()
            && (self.native.dialogs.showing().is_some() || self.must_wait())
        {
            return;
        }
        match self.native.desk.next(&wanted) {
            Some(SheetStep::Present(sheet)) => self.present(sheet, runtime),
            // One whose screen was hidden goes at once: nothing of it may show over a gate.
            Some(SheetStep::Close(Sheet::Request(id))) => self.dismiss_hosted(on_screen(runtime, id)),
            Some(SheetStep::Close(Sheet::Router)) => self.dismiss_hosted(!self.native.router_cut),
            None => {}
        }
    }

    /// Hides the content of every sheet that is not on screen. The arena shows it from the moment the sheet is
    /// asked for, and it would lie on the page while another sheet is still up.
    fn hide_waiting(&self, runtime: &Runtime) {
        for (id, _) in self.native.requests.iter().filter(|(_, request)| *request == Request::Sheet) {
            let content = native::read(runtime, *id).and_then(|model| model.content);
            let waits = content.filter(|content| self.native.sheet_of(*content).is_none());
            if let Some(view) = waits.and_then(|content| self.views.get(&content)) {
                view.setHidden(true);
            }
        }
    }

    /// What is told `Value(0.0)` when the user closes `sheet`.
    fn open_handler(&self, sheet: Sheet, content: Option<NodeId>, runtime: &Runtime) -> Option<HandlerId> {
        let node = match sheet {
            Sheet::Request(id) => Some(id),
            Sheet::Router => content,
        };
        native::read(runtime, node?)?.open?.1
    }

    /// The controller on top of everything in Scion's window. Presenting from the navigation controller
    /// alone fails when the app has something up already, and an embedded app may have none.
    pub(super) fn topmost_controller(&self) -> Option<Retained<UIViewController>> {
        let window = self.root_container.window()?;
        let mut top = window.rootViewController().or_else(|| Some(self.nav_controller.clone()?.into_super()))?;
        while let Some(next) = top.presentedViewController().filter(|next| !next.isBeingDismissed()) {
            top = next;
        }
        Some(top)
    }

    fn present(&mut self, sheet: Sheet, runtime: &Runtime) {
        let model = match sheet {
            Sheet::Request(id) => native::read(runtime, id),
            Sheet::Router => None,
        };
        let content = match sheet {
            Sheet::Request(_) => model.as_ref().and_then(|model| model.content),
            Sheet::Router => self.find_tagged(TAG_SHEET, runtime),
        };
        let open = self.open_handler(sheet, content, runtime);
        let Some(presenter) = self.topmost_controller() else {
            let why = "there is no window to present it in";
            if native::refuse(native::SHEET, why) {
                log_unsupported_once(&format!("a sheet: {why}"));
            }
            self.native.desk.gone();
            self.native.router_sheet = self.native.router_sheet.take().filter(|_| sheet != Sheet::Router);
            // The app's signal must not stay on for a sheet nobody sees.
            if let Some(open) = open {
                enqueue_event_and_flush(open, EventPayload::Value(0.0));
            }
            return;
        };
        let (fractions, animated) = match (&model, &self.native.router_sheet) {
            (None, Some((fractions, animated))) => (fractions.clone(), *animated),
            (model, _) => (model.as_ref().map(detent_option).unwrap_or_default(), true),
        };
        let controller = UIViewController::new(self.mtm);
        let size = content.and_then(|id| self.applied_frames.borrow().get(&id).copied());
        // SAFETY: a plain read on the main thread.
        let width = unsafe { presenter.traitCollection().horizontalSizeClass() };
        if width == UIUserInterfaceSizeClass::Regular {
            controller.setModalPresentationStyle(UIModalPresentationStyle::FormSheet);
            if let Some(size) = size {
                controller.setPreferredContentSize(CGSize::new(size.width.into(), size.height.into()));
            }
        } else {
            controller.setModalPresentationStyle(UIModalPresentationStyle::PageSheet);
        }
        set_appearance(&controller, user_interface_style(runtime.viewport().dark_mode));
        controller.setModalInPresentation(model.is_some_and(|model| model.flag("persistent")));
        if let Some(sheet) = controller.sheetPresentationController() {
            let detents = detents(&fractions, has_custom_detents());
            let stops: Vec<_> = detents.iter().map(|&detent| system_detent(detent, self.mtm)).collect();
            sheet.setDetents(&NSArray::from_retained_slice(&stops));
            sheet.setPrefersGrabberVisible(true);
            sheet.setPrefersScrollingExpandsWhenScrolledToEdge(stops.len() > 1);
        }
        let delegate = ScionSheetDelegate::new(open, self.mtm);
        if let Some(presentation) = controller.presentationController() {
            // SAFETY: UIKit holds it weakly, and `Hosted` keeps it until the sheet has gone.
            unsafe { presentation.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
        }
        // The keyboard would cover it.
        self.root_container.endEditing(true);
        let hosted = Hosted { sheet, content, controller, delegate };
        self.host_content(&hosted, size);
        let controller = hosted.controller.clone();
        self.native.hosted = Some(hosted);
        let shown = RcBlock::new(flush_soon);
        presenter.presentViewController_animated_completion(&controller, animated, Some(&shown));
    }

    /// Moves the view of the sheet's content into it.
    fn host_content(&self, hosted: &Hosted, size: Option<Frame>) {
        let Some(sheet) = hosted.controller.view() else { return };
        let Some(content) = hosted.content.and_then(|id| self.views.get(&id)) else {
            sheet.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
            return;
        };
        // The rest of the sheet is the content's colour, and not a second one under it. Content that paints
        // nothing leaves the sheet to the system, which has a material for it from iOS 26.
        if background_alpha(content) > 0.0 {
            sheet.setBackgroundColor(content.backgroundColor().as_deref());
        } else if !liquid_glass_available() {
            sheet.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
        }
        content.setHidden(false);
        match (hosted.sheet, size) {
            (Sheet::Request(_), Some(size)) => {
                let size = CGSize::new(size.width.into(), size.height.into());
                super::place(content, CGRect::new(CGPoint::ZERO, size));
            }
            _ => {
                content.setFrame(sheet.bounds());
                content.setAutoresizingMask(UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight);
            }
        }
        sheet.addSubview(content);
    }

    /// Asks UIKit to close the sheet. Only this one: a controller that presents nothing passes a dismissal
    /// on to whoever presented *it*, which in an embedded app is a screen of the host's.
    fn dismiss_hosted(&self, animated: bool) {
        let Some(hosted) = &self.native.hosted else { return };
        let delegate = hosted.delegate.clone();
        let gone = RcBlock::new(move || {
            delegate.ivars().gone.set(true);
            flush_soon();
        });
        match hosted.controller.presentingViewController() {
            Some(presenter) => presenter.dismissViewControllerAnimated_completion(animated, Some(&gone)),
            None => gone.call(()),
        }
    }

    /// The sheet has left the screen: its content goes back where the arena has it, with the frame and
    /// the visibility that were kept from it meanwhile.
    fn release_sheet(&mut self, runtime: &Runtime) {
        let by_user = self.native.desk.gone().is_some_and(|(_, by_user)| by_user);
        let Some(hosted) = self.native.hosted.take() else { return };
        if by_user && hosted.sheet == Sheet::Router {
            // An op opened it, so only another one opens it again.
            self.native.router_sheet = None;
        }
        let Some(id) = hosted.content else { return };
        let Some(content) = self.views.get(&id).cloned() else { return };
        if content.superview() != hosted.controller.view() {
            // A view made since then, for a node with the same id.
            return;
        }
        content.removeFromSuperview();
        content.setAutoresizingMask(UIViewAutoresizing(0));
        let hidden = match hosted.sheet {
            Sheet::Request(_) => self.last_hidden.get(&id).copied().unwrap_or(false),
            // Its content has no other place to be seen in.
            Sheet::Router => true,
        };
        self.set_visibility(id, hidden, self.opacities.get(&id).copied().unwrap_or(1.0));
        self.applied_frames.borrow_mut().remove(&id);
        let home = runtime.get_node(id).and_then(|node| node.parent);
        let index = home
            .and_then(|parent| runtime.get_node(parent))
            .and_then(|parent| parent.children.iter().position(|child| *child == id));
        match (home, index) {
            (Some(home), Some(index)) => self.attach_child(home, id, index),
            _ => self.root_container.addSubview(&content),
        }
    }

    /// Lets go of every bar and sheet, before the mounter goes.
    pub(super) fn drop_natives(&mut self) {
        for (_, bar) in self.native.bars.drain() {
            bar.detach();
        }
        for (_, control) in self.native.controls.drain() {
            control.detach();
        }
        for (_, menu) in self.native.menus.drain() {
            menu.detach();
        }
        self.take_back();
        self.dismiss_hosted(false);
        self.native = Natives::default();
    }
}
