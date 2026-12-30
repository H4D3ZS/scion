//! Bars that only a controller of UIKit's gives: a large title that collapses, and a search tab that stands apart.
//!
//! **The controller is chrome and nothing else.** A `UINavigationController` here has one page, for good, and
//! that page is empty: there is nothing to push and nothing to pop. A `UITabBarController` has as many empty
//! pages as there are tabs, and asks before it goes to one: the router has answered by then. So neither knows
//! where the user is, and neither can be wrong about it. The app's own scroll view, which stays in Scion's
//! view tree with the frame Rust gave it, is only named to the title's controller (`setContentScrollView:forEdge:`),
//! which follows it.
//!
//! A bar on its own cannot do this: a `UINavigationBar` that is made lower hides its large title and never
//! shows the small one. What does not work this way is the tab bar of iOS 26 that shrinks while a page is
//! scrolled: `tabBarMinimizeBehavior` ignores a scroll view that is not in the controller's own page.

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{NSArray, NSObjectProtocol, NSString};
#[cfg(scion_mac)]
use objc2_ui_kit::UIMutableTraits;
use objc2_ui_kit::{
    NSDirectionalRectEdge, UIDevice, UIEvent, UINavigationBar, UINavigationController,
    UINavigationItemLargeTitleDisplayMode, UIRectEdge, UIScrollEdgeElementContainerInteraction, UIScrollView, UISearchTab, UITab, UITabBar, UITabBarController,
    UIUserInterfaceIdiom, UIView, UIViewController,
};

use super::native::{ScionBarTarget, ScionTabsTarget};
use super::pickers::symbol;
use crate::navigation::{BarButton, BarContent};

define_class!(
    /// The container of a bar. A touch that hits neither the bar nor anything in it goes to the page under it: a
    /// controller fills more room than its bar does.
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionChromeView"]
    pub(super) struct ScionChromeView;

    unsafe impl NSObjectProtocol for ScionChromeView {}

    impl ScionChromeView {
        #[unsafe(method_id(hitTest:withEvent:))]
        fn hit_test(&self, point: CGPoint, event: Option<&UIEvent>) -> Option<Retained<UIView>> {
            // SAFETY: `hitTest:withEvent:` of the superclass.
            let hit: Option<Retained<UIView>> = unsafe { msg_send![super(self), hitTest: point, withEvent: event] };
            hit.filter(|hit| self.is_in_a_bar(hit))
        }
    }
);

impl ScionChromeView {
    pub(super) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `initWithFrame:` is `UIView`'s designated initializer; the class has no ivars.
        unsafe { msg_send![mtm.alloc::<Self>(), initWithFrame: CGRect::ZERO] }
    }

    fn is_in_a_bar(&self, hit: &UIView) -> bool {
        let mut at = Some(objc2::Message::retain(hit));
        while let Some(view) = at {
            if std::ptr::eq::<UIView>(&*view, &**self) {
                return false;
            }
            let bar = view.downcast_ref::<UINavigationBar>().is_some()
                || view.downcast_ref::<UITabBar>().is_some()
                || view.downcast_ref::<objc2_ui_kit::UIToolbar>().is_some();
            if bar {
                return true;
            }
            at = view.superview();
        }
        false
    }
}

/// A page with nothing in it, and see-through.
fn empty_page(mtm: MainThreadMarker) -> Retained<UIViewController> {
    let page = UIViewController::new(mtm);
    if let Some(view) = page.view() {
        view.setBackgroundColor(None);
    }
    page
}

/// Puts the view of `chrome` in `room`, as a child of the controller Scion is shown by.
fn adopt(chrome: &UIViewController, parent: &UIViewController, room: &UIView, frame: CGRect) {
    parent.addChildViewController(chrome);
    if let Some(view) = chrome.view() {
        view.setBackgroundColor(None);
        view.setFrame(frame);
        room.addSubview(&view);
    }
    chrome.didMoveToParentViewController(Some(parent));
}

fn release(chrome: &UIViewController) {
    chrome.willMoveToParentViewController(None);
    if let Some(view) = chrome.viewIfLoaded() {
        view.removeFromSuperview();
    }
    chrome.removeFromParentViewController();
}

/// A navigation bar whose title is large at the top of the page and small once it has scrolled.
pub(super) struct TitleChrome {
    nav: Retained<UINavigationController>,
    page: Retained<UIViewController>,
    /// Fades the page under the bar, from iOS 26. A controller does it for a scroll view in its own page only.
    fade: Option<Retained<UIScrollEdgeElementContainerInteraction>>,
}

impl TitleChrome {
    pub(super) fn new(parent: &UIViewController, room: &UIView, frame: CGRect, mtm: MainThreadMarker) -> Self {
        let page = empty_page(mtm);
        page.navigationItem().setLargeTitleDisplayMode(UINavigationItemLargeTitleDisplayMode::Always);
        let nav = UINavigationController::initWithRootViewController(mtm.alloc(), &page);
        nav.navigationBar().setPrefersLargeTitles(true);
        if let Some(gesture) = nav.interactivePopGestureRecognizer() {
            // It has nothing to pop. The way back is the router's.
            gesture.setEnabled(false);
        }
        adopt(&nav, parent, room, frame);
        let fade = AnyClass::get(c"UIScrollEdgeElementContainerInteraction").map(|_| {
            let fade = UIScrollEdgeElementContainerInteraction::new(mtm);
            fade.setEdge(UIRectEdge::Top);
            nav.navigationBar().addInteraction(ProtocolObject::from_ref(&*fade));
            fade
        });
        Self { nav, page, fade }
    }

    pub(super) fn view(&self) -> Option<Retained<UIView>> {
        self.nav.viewIfLoaded()
    }

    pub(super) fn bar(&self) -> Retained<UINavigationBar> {
        self.nav.navigationBar()
    }

    pub(super) fn show(&self, content: &BarContent, target: &ScionBarTarget, mtm: MainThreadMarker) {
        let item = self.page.navigationItem();
        item.setTitle(Some(&NSString::from_str(content.title.as_deref().unwrap_or_default())));
        // From iOS 26.
        if item.respondsToSelector(sel!(setSubtitle:)) {
            item.setSubtitle(content.subtitle.as_deref().map(NSString::from_str).as_deref());
        }
        item.setLeftBarButtonItem(content.back.as_ref().map(|back| target.button(back, mtm)).as_deref());
        let actions: Vec<_> = content.buttons.iter().map(|button| target.button(button, mtm)).rev().collect();
        item.setRightBarButtonItems(Some(&NSArray::from_retained_slice(&actions)));
    }

    /// Names the scroll view whose offset the title follows.
    pub(super) fn follow(&self, scroller: Option<&UIScrollView>) {
        if self.page.contentScrollViewForEdge(NSDirectionalRectEdge::Top).as_deref() != scroller {
            self.page.setContentScrollView_forEdge(scroller, NSDirectionalRectEdge::Top);
        }
        if let Some(fade) = self.fade.as_ref().filter(|fade| fade.scrollView().as_deref() != scroller) {
            fade.setScrollView(scroller);
        }
    }

    pub(super) fn detach(&self) {
        self.follow(None);
        release(&self.nav);
    }
}

/// A tab bar with what only its controller can do.
pub(super) struct TabChrome {
    tabs: Retained<UITabBarController>,
    /// The controller does not retain it.
    delegate: Retained<ScionTabsTarget>,
}

impl TabChrome {
    /// Whether this system has any of it. On an iPad the controller puts its bar at the top of the window, which
    /// is not where Rust has made room for it.
    pub(super) fn is_available(mtm: MainThreadMarker) -> bool {
        let phone = UIDevice::currentDevice(mtm).userInterfaceIdiom() == UIUserInterfaceIdiom::Phone;
        #[cfg(scion_mac)]
        let phone = phone || crate::mac::has_bars_of_a_phone();
        phone && super::glass::liquid_glass_available()
    }

    pub(super) fn new(
        parent: &UIViewController,
        room: &UIView,
        frame: CGRect,
        delegate: Retained<ScionTabsTarget>,
        mtm: MainThreadMarker,
    ) -> Self {
        let tabs = UITabBarController::new(mtm);
        #[cfg(scion_mac)]
        if crate::mac::has_bars_of_a_phone() {
            let traits = tabs.traitOverrides();
            traits.setUserInterfaceIdiom(UIUserInterfaceIdiom::Phone);
            traits.setHorizontalSizeClass(objc2_ui_kit::UIUserInterfaceSizeClass::Compact);
        }
        tabs.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        adopt(&tabs, parent, room, frame);
        Self { tabs, delegate }
    }

    pub(super) fn view(&self) -> Option<Retained<UIView>> {
        self.tabs.viewIfLoaded()
    }

    pub(super) fn bar(&self) -> Retained<UITabBar> {
        self.tabs.tabBar()
    }

    pub(super) fn show(&self, content: &BarContent, mtm: MainThreadMarker) {
        let tabs: Vec<Retained<UITab>> = content.buttons.iter().map(|button| tab(button, mtm)).collect();
        self.tabs.setTabs(&NSArray::from_retained_slice(&tabs));
        self.badge(content);
    }

    pub(super) fn badge(&self, content: &BarContent) {
        for (tab, button) in self.tabs.tabs().iter().zip(&content.buttons) {
            tab.setBadgeValue(button.badge.as_deref().map(NSString::from_str).as_deref());
        }
    }

    pub(super) fn current(&self) -> Option<usize> {
        place(&self.tabs, &*self.tabs.selectedTab()?)
    }

    pub(super) fn select(&self, index: Option<usize>) {
        if let Some(tab) = index.and_then(|index| self.tabs.tabs().iter().nth(index)) {
            self.tabs.setSelectedTab(Some(&tab));
        }
    }

    pub(super) fn detach(&self) {
        self.tabs.setDelegate(None);
        release(&self.tabs);
        // It may be answering right now, and what it was asked is why the bar goes.
        let _ = Retained::autorelease_ptr(self.delegate.clone());
    }
}

/// The place of `tab` in the bar, which is that of its item in the request. A search tab has an identifier of
/// its own, so that cannot say it.
pub(super) fn place(tabs: &UITabBarController, tab: &UITab) -> Option<usize> {
    tabs.tabs().iter().position(|one| std::ptr::eq(&*one, tab))
}

fn tab(button: &BarButton, mtm: MainThreadMarker) -> Retained<UITab> {
    let title = NSString::from_str(&button.label);
    let image = button.symbol.as_deref().and_then(symbol);
    let page = RcBlock::new(move |_: std::ptr::NonNull<UITab>| match MainThreadMarker::new() {
        Some(mtm) => Retained::autorelease_ptr(empty_page(mtm)),
        None => std::ptr::null_mut(),
    });
    // SAFETY: the initializers take these types; the block returns an autoreleased controller and is copied.
    let tab: Retained<UITab> = unsafe {
        if button.search {
            let tab: Retained<UISearchTab> =
                msg_send![mtm.alloc::<UISearchTab>(), initWithViewControllerProvider: &*page];
            tab.into_super()
        } else {
            msg_send![
                mtm.alloc::<UITab>(),
                initWithTitle: &*title,
                image: image.as_deref(),
                identifier: &*NSString::from_str(&button.index.to_string()),
                viewControllerProvider: &*page
            ]
        }
    };
    if button.search {
        // It comes with the system's word and magnifier, and the app may have better ones.
        tab.setTitle(&title);
        if image.is_some() {
            tab.setImage(image.as_deref());
        }
    }
    tab.setEnabled(button.enabled);
    tab
}
