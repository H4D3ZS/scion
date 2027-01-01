//! What each [`WidgetKind`] is, in one row: how it is made, what it is on each host, what it takes and
//! raises, how it is announced and how large it is.
//!
//! The row is the authority. A fact that a crate used to repeat is read from here, and a fact that only
//! a host can know is compared with that host by a test named `d1_*`. The rest of this page is what
//! happens to someone who adds a widget and forgets a part of it.
//!
//! **It does not compile** without a row, without a field of the row, with rows out of the order of the
//! enum, or with a row that contradicts itself: a value that goes only one way, a control that takes
//! input and is not announced as one, a host that raises an event of a component it does not have, or a
//! component that is missing somewhere and does not say why. A new [`MutationOp`] does not compile
//! before [`MutationOp::reach`] says which components it is for.
//!
//! **A test fails** when a host has no view for the kind or another class than the row says, when a wire
//! number differs, when a value written by the user does not reach the signal or the other way round,
//! and when a host does not deliver an event the row promises.
//!
//! **Nothing checks** how a control looks or feels, or that the class a host mounts behaves: that takes
//! a device.
//!
//! # Adding a component
//!
//! 1. Add the variant at the end of [`WidgetKind`]. Its position is its number on every wire.
//! 2. Add its row at the end of the table below, and its `cx.` method.
//! 3. Mount it: `create_view` in `scion-ios`, `createView` in `ScionViewMounter.java`, and `dom.rs` and
//!    `controls.js` in `scion-web`. Rust's two mounters compile only for their own targets.
//! 4. `cargo test --workspace d1_` names what is left.

use crate::mutation::{EventKind, MutationOp, WidgetKind};
use crate::native;
use crate::semantics::SemanticsRole;
use crate::text_traits::{Capitals, Keyboard, TextContent};

/// A set of hosts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hosts(u8);

impl Hosts {
    /// No host.
    pub const NONE: Self = Self(0);
    /// `scion-ios`.
    pub const IOS: Self = Self(1);
    /// `scion-android` and its Java runner.
    pub const ANDROID: Self = Self(2);
    /// `scion-web`.
    pub const WEB: Self = Self(4);
    /// Both phones.
    pub const PHONES: Self = Self::IOS.and(Self::ANDROID);
    /// Every host.
    pub const ALL: Self = Self::PHONES.and(Self::WEB);

    /// These hosts and `other`.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether every host of `other` is one of these.
    #[must_use]
    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// A thing only some components have, set by the ops that [`MutationOp::reach`] gives it to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Property {
    /// The string it shows.
    Text,
    /// Room between its frame and its text.
    Insets,
    /// The hint of an empty field.
    Placeholder,
    /// The color of that hint, or what an image shows before it has loaded.
    PlaceholderColor,
    /// What the keyboard's return key says.
    ReturnKey,
    /// What is typed in it: the keyboard, what the system may offer to fill in, capitals and correction.
    /// No op of its own: it travels in the traits of `SetTextStyle` ([`TextEntry`](crate::TextEntry)), and
    /// [`EntryNames`] has what each host calls it.
    Entry,
    /// The picture.
    Image,
    /// How far a progress bar is.
    Progress,
    /// A [`ControlStyle`](crate::ControlStyle): value, range, enabled state and colors.
    Control,
    /// Which way it scrolls and how much there is.
    Scrolling,
    /// The pull-to-refresh spinner.
    Refreshing,
    /// Rows that a host would recycle.
    Rows,
    /// A page and where it may navigate.
    Page,
    /// A view the app registered.
    PlatformView,
}

/// What an op is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Any node, or no node in particular.
    Any,
    /// Only a component that takes this.
    Only(Property),
}

impl MutationOp {
    /// Which components the op is for. A component that takes the property is on the hosts its row
    /// names; to send it to another does nothing, on any host.
    #[must_use]
    pub const fn reach(&self) -> Reach {
        match self {
            Self::SetText { .. } => Reach::Only(Property::Text),
            Self::SetTextInsets { .. } => Reach::Only(Property::Insets),
            Self::SetPlaceholder { .. } => Reach::Only(Property::Placeholder),
            Self::SetImagePlaceholder { .. } => Reach::Only(Property::PlaceholderColor),
            Self::SetReturnKeyType { .. } => Reach::Only(Property::ReturnKey),
            Self::SetImage { .. } => Reach::Only(Property::Image),
            Self::SetProgress { .. } => Reach::Only(Property::Progress),
            Self::SetControl { .. } => Reach::Only(Property::Control),
            Self::SetScrollAxis { .. } | Self::SetContentSize { .. } => Reach::Only(Property::Scrolling),
            Self::SetRefreshing { .. } => Reach::Only(Property::Refreshing),
            Self::BindListTemplate { .. } | Self::UpdateListItem { .. } => Reach::Only(Property::Rows),
            Self::LoadWebView { .. } => Reach::Only(Property::Page),
            Self::BindPlatformView { .. } | Self::UpdatePlatformView { .. } => Reach::Only(Property::PlatformView),
            Self::CreateView { .. }
            | Self::DestroyView { .. }
            | Self::AttachChild { .. }
            | Self::DetachChild { .. }
            | Self::SetFrame { .. }
            | Self::SetTextStyle { .. }
            | Self::SetBackground { .. }
            | Self::SetVisibility { .. }
            | Self::BindEvent { .. }
            | Self::SetAccessibility { .. }
            | Self::PushRoute { .. }
            | Self::PopRoute { .. }
            | Self::PresentSheet { .. }
            | Self::DismissSheet { .. }
            | Self::RegisterFont { .. }
            | Self::SetFocus { .. }
            | Self::PresentOverlay { .. }
            | Self::DismissOverlay { .. }
            | Self::SetTransform { .. }
            | Self::PerformHaptic { .. }
            | Self::RetainGhost { .. }
            | Self::SetSurface { .. }
            | Self::SetA11yState { .. }
            | Self::SetA11yTree { .. }
            | Self::AnnounceScreen { .. } => Reach::Any,
        }
    }
}

impl EventKind {
    /// Whether any node can raise it, whatever its kind. The others belong to the components whose
    /// [`raises`](Component::raises) names them.
    #[must_use]
    pub const fn is_common(self) -> bool {
        match self {
            Self::Tap | Self::LongPress | Self::Swipe | Self::Pan => true,
            Self::TextChanged
            | Self::FocusChanged
            | Self::Scroll
            | Self::Submit
            | Self::Refresh
            | Self::Navigation
            | Self::ValueChanged => false,
        }
    }
}

/// What each host calls one choice of a [`TextEntry`](crate::TextEntry). A host whose name is `None` has not said yet; one
/// that honours [`Property::Entry`] names them all, and the `d1_*` tests look for each name in its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryNames {
    /// UIKit's constant.
    pub ios: &'static str,
    /// Android's: flags of `InputType`, or the autofill hint of a [`TextContent`]. There is no hint for a web address, which
    /// has its keyboard.
    pub android: Option<&'static str>,
    /// The value of the HTML attribute: `inputmode`, `autocomplete` or `autocapitalize`.
    pub web: Option<&'static str>,
}

const fn entry(ios: &'static str, android: Option<&'static str>, web: &'static str) -> EntryNames {
    EntryNames { ios, android, web: Some(web) }
}

impl Keyboard {
    /// `UIKeyboardType`, `InputType` and `inputmode`.
    #[must_use]
    pub const fn names(self) -> EntryNames {
        match self {
            Self::Text => entry("UIKeyboardType::Default", Some("TYPE_CLASS_TEXT"), "text"),
            Self::Email => entry("UIKeyboardType::EmailAddress", Some("TYPE_TEXT_VARIATION_EMAIL_ADDRESS"), "email"),
            // `NumberPad` has the digits of the user's language, which `str::parse` does not read.
            Self::Number => entry("UIKeyboardType::ASCIICapableNumberPad", Some("TYPE_CLASS_NUMBER"), "numeric"),
            Self::Decimal => entry("UIKeyboardType::DecimalPad", Some("TYPE_NUMBER_FLAG_DECIMAL"), "decimal"),
            Self::Phone => entry("UIKeyboardType::PhonePad", Some("TYPE_CLASS_PHONE"), "tel"),
            Self::Url => entry("UIKeyboardType::URL", Some("TYPE_TEXT_VARIATION_URI"), "url"),
        }
    }
}

impl TextContent {
    /// `UITextContentType`, the autofill hint and `autocomplete`.
    #[must_use]
    pub const fn names(self) -> EntryNames {
        match self {
            Self::Name => entry("UITextContentTypeName", Some("name"), "name"),
            Self::GivenName => entry("UITextContentTypeGivenName", Some("personGivenName"), "given-name"),
            Self::FamilyName => entry("UITextContentTypeFamilyName", Some("personFamilyName"), "family-name"),
            Self::Email => entry("UITextContentTypeEmailAddress", Some("emailAddress"), "email"),
            Self::Phone => entry("UITextContentTypeTelephoneNumber", Some("phone"), "tel"),
            Self::Url => entry("UITextContentTypeURL", Some("TYPE_TEXT_VARIATION_URI"), "url"),
            Self::Username => entry("UITextContentTypeUsername", Some("username"), "username"),
            Self::Password => entry("UITextContentTypePassword", Some("password"), "current-password"),
            Self::NewPassword => entry("UITextContentTypeNewPassword", Some("newPassword"), "new-password"),
            Self::OneTimeCode => entry("UITextContentTypeOneTimeCode", Some("smsOTPCode"), "one-time-code"),
            Self::StreetAddress => entry("UITextContentTypeFullStreetAddress", Some("streetAddress"), "street-address"),
            Self::PostalCode => entry("UITextContentTypePostalCode", Some("postalCode"), "postal-code"),
            Self::CardNumber => entry("UITextContentTypeCreditCardNumber", Some("creditCardNumber"), "cc-number"),
            // Of iOS 17, so that host does not ask for it.
            Self::CardSecurityCode => entry("UITextContentTypeCreditCardSecurityCode", Some("creditCardSecurityCode"), "cc-csc"),
        }
    }
}

impl Capitals {
    /// `UITextAutocapitalizationType`, `InputType` and `autocapitalize`.
    #[must_use]
    pub const fn names(self) -> EntryNames {
        match self {
            Self::Never => entry("UITextAutocapitalizationType::None", Some("TYPE_CLASS_TEXT"), "none"),
            Self::Words => entry("UITextAutocapitalizationType::Words", Some("TYPE_TEXT_FLAG_CAP_WORDS"), "words"),
            Self::Sentences => entry("UITextAutocapitalizationType::Sentences", Some("TYPE_TEXT_FLAG_CAP_SENTENCES"), "sentences"),
            Self::All => entry("UITextAutocapitalizationType::AllCharacters", Some("TYPE_TEXT_FLAG_CAP_CHARACTERS"), "characters"),
        }
    }
}

/// A value the component shows and the user changes. The signal it is made with goes out through
/// [`Self::property`] and comes back through [`Self::event`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// A `Signal<String>`.
    Text,
    /// A `Signal<f32>`, within the control's range and on its steps.
    Number,
    /// A `Signal<bool>`.
    Toggle,
}

impl Binding {
    /// What shows the value.
    #[must_use]
    pub const fn property(self) -> Property {
        match self {
            Self::Text => Property::Text,
            Self::Number | Self::Toggle => Property::Control,
        }
    }

    /// What reports a new one.
    #[must_use]
    pub const fn event(self) -> EventKind {
        match self {
            Self::Text => EventKind::TextChanged,
            Self::Number | Self::Toggle => EventKind::ValueChanged,
        }
    }
}

/// How large a component is where the app does not say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Extent {
    /// As its children need.
    Children,
    /// As its text needs.
    Text,
    /// As wide as its place, and as high as the picture's aspect ratio makes it.
    Picture,
    /// This many points, and never stretched. The second is what iOS draws it at.
    Fixed((f32, f32), (f32, f32)),
    /// As wide as its place. The width is for where that is not known.
    Wide((f32, f32), (f32, f32)),
    /// **Nothing.** One that the app gives no size is not on screen.
    Unsized,
}

/// What a component is on one host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    /// The platform's class, or the HTML element.
    pub class: &'static str,
    /// Scion's own subclass of it, or empty.
    pub own: &'static str,
}

const fn view(class: &'static str) -> View {
    View { class, own: "" }
}

const fn own(own: &'static str, class: &'static str) -> View {
    View { class, own }
}

/// What a widget kind is and does.
#[derive(Clone, Copy, Debug)]
pub struct Component {
    /// The kind.
    pub kind: WidgetKind,
    /// The variant's name.
    pub name: &'static str,
    /// The `cx.` calls that make one, as the reference prints them.
    pub calls: &'static [&'static str],
    /// The hosts it does its job on. Elsewhere it is an empty view, and [`Self::note`] says so.
    pub works_on: Hosts,
    /// What `create_view` in `scion-ios` makes.
    pub ios: View,
    /// What `createView` in `ScionViewMounter.java` makes.
    pub android: View,
    /// The element the browser shell makes.
    pub web: View,
    /// Its size where the app gives none.
    pub extent: Extent,
    /// What a screen reader calls it when the app does not say.
    pub role: Option<SemanticsRole>,
    /// Whether a person uses it, so that it has to have a name for a screen reader.
    pub interactive: bool,
    /// The value it shares with a signal.
    pub binds: Option<Binding>,
    /// The properties it has, and the hosts that honour each.
    pub takes: &'static [(Property, Hosts)],
    /// The events of its own that it raises, and the hosts that deliver each. Any node can raise those
    /// that are [common](EventKind::is_common).
    pub raises: &'static [(EventKind, Hosts)],
    /// The `scion:` requests a node of this kind may carry. A host reads the others on no kind but
    /// their own. [`native::supports`] says whether the host has it.
    pub asks: &'static [&'static str],
    /// What the rest does not say.
    pub note: &'static str,
}

impl Component {
    /// The hosts that honour `property` on it.
    #[must_use]
    pub const fn takes(&self, property: Property) -> Hosts {
        let mut i = 0;
        while i < self.takes.len() {
            if self.takes[i].0 as u8 == property as u8 {
                return self.takes[i].1;
            }
            i += 1;
        }
        Hosts::NONE
    }

    /// The hosts that deliver `event` from it.
    #[must_use]
    pub const fn raises(&self, event: EventKind) -> Hosts {
        if event.is_common() {
            return Hosts::ALL;
        }
        let mut i = 0;
        while i < self.raises.len() {
            if self.raises[i].0 as u8 == event as u8 {
                return self.raises[i].1;
            }
            i += 1;
        }
        Hosts::NONE
    }

    /// Whether a node of this kind may carry `tag`. One that asks no host for anything always may.
    #[must_use]
    pub fn may_ask(&self, tag: &str) -> bool {
        !WidgetKind::ALL.iter().any(|kind| kind.component().names(tag)) || self.names(tag)
    }

    fn names(&self, tag: &str) -> bool {
        self.asks.iter().any(|base| tag.strip_prefix(base).is_some_and(|rest| rest.is_empty() || rest.starts_with(':')))
    }

    /// Fails to compile when the row contradicts itself.
    const fn check(&self) {
        assert!(!self.calls.is_empty(), "a component that nothing makes");
        assert!(
            self.works_on.has(Hosts::ALL) || !self.note.is_empty(),
            "a component that is missing on a host has to say so in `note`"
        );
        let mut i = 0;
        while i < self.takes.len() {
            assert!(self.takes[i].1.0 != 0, "a property that no host honours: leave it out");
            i += 1;
        }
        i = 0;
        while i < self.raises.len() {
            assert!(!self.raises[i].0.is_common(), "any node raises this event: leave it out");
            assert!(self.raises[i].1.0 != 0, "an event that no host delivers: leave it out");
            i += 1;
        }
        if let Some(binding) = self.binds {
            assert!(self.takes(binding.property()).has(self.works_on), "a bound value that a host does not show");
            assert!(self.raises(binding.event()).has(self.works_on), "a bound value that a host does not report");
            assert!(self.interactive && self.role.is_some(), "a control that takes input needs a role and a name");
        } else {
            let input = self.raises(EventKind::TextChanged).0 | self.raises(EventKind::ValueChanged).0;
            assert!(input == 0, "a control that takes input binds a signal");
        }
        if let Extent::Fixed(size, ios) | Extent::Wide(size, ios) = self.extent {
            assert!(size.0 > 0.0 && size.1 > 0.0 && ios.0 > 0.0 && ios.1 > 0.0, "a size of its own is not zero");
        }
    }
}

macro_rules! components {
    ($($kind:ident { $($row:tt)* })*) => {
        impl WidgetKind {
            /// Every kind, in the order of their numbers.
            pub const ALL: &'static [Self] = &[$(Self::$kind),*];

            /// What this kind is and does.
            #[must_use]
            pub const fn component(self) -> &'static Component {
                match self {
                    $(Self::$kind => {
                        const ROW: Component = Component { kind: WidgetKind::$kind, name: stringify!($kind), $($row)* };
                        &ROW
                    })*
                }
            }
        }
    };
}

impl WidgetKind {
    /// Its number on every wire: Android's packed frames, the guest's bytes and the browser shell.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// The kind with this number.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        if (code as usize) < Self::ALL.len() { Some(Self::ALL[code as usize]) } else { None }
    }
}

const _: () = {
    let mut i = 0;
    while i < WidgetKind::ALL.len() {
        assert!(WidgetKind::ALL[i] as usize == i, "the rows of `components!` are in the order of `WidgetKind`");
        WidgetKind::ALL[i].component().check();
        i += 1;
    }
};

const TEXT_FIELD: &[(Property, Hosts)] = &[
    (Property::Text, Hosts::ALL),
    (Property::Placeholder, Hosts::ALL),
    (Property::PlaceholderColor, Hosts::ALL),
    (Property::ReturnKey, Hosts::ALL),
    (Property::Entry, Hosts::ALL),
];

const SCROLLER: &[(Property, Hosts)] = &[
    (Property::Scrolling, Hosts::ALL),
    // Android's needs androidx, which the runner does not bundle.
    (Property::Refreshing, Hosts::IOS),
];

const SCROLLER_EVENTS: &[(EventKind, Hosts)] = &[(EventKind::Scroll, Hosts::ALL), (EventKind::Refresh, Hosts::IOS)];

const SCROLLER_TAGS: &[&str] = &[native::PAGED, native::SCROLL_RESET, native::LIVE_SCROLL];

/// Requests are plain containers: a host puts the native view inside.
const CONTAINER_TAGS: &[&str] = &[
    native::GLASS,
    native::CLIP,
    native::SHEET_CONTENT,
    native::ALERT,
    native::ACTION_SHEET,
    native::MENU,
    native::CONTEXT_MENU,
    native::SELECT,
    native::DATE,
    native::TIME,
    native::CALENDAR,
    native::SHEET,
    native::SEGMENTED,
    native::STEPPER,
    native::TAB_BAR,
    native::NAV_BAR,
    native::TOOLBAR,
];

components! {
    Screen {
        calls: &["screen(|cx| ...)"],
        works_on: Hosts::ALL,
        ios: view("UIView"),
        android: own("ScionFrameLayout", "FrameLayout"),
        web: view("div"),
        extent: Extent::Children,
        role: None,
        interactive: false,
        binds: None,
        takes: &[],
        raises: &[],
        asks: &[],
        note: "",
    }
    View {
        calls: &["view(|cx| ...)", "vstack(|cx| ...)", "hstack(|cx| ...)", "zstack(|cx| ...)", "auto_grid(min_item_width, |cx| ...)"],
        works_on: Hosts::ALL,
        ios: view("UIView"),
        android: own("ScionFrameLayout", "FrameLayout"),
        web: view("div"),
        extent: Extent::Children,
        role: None,
        interactive: false,
        binds: None,
        takes: &[],
        raises: &[],
        asks: CONTAINER_TAGS,
        note: "",
    }
    Text {
        calls: &["text(str)", "reactive_text(|| String)"],
        works_on: Hosts::ALL,
        ios: own("ScionTextView", "UIView"),
        android: view("TextView"),
        web: view("span"),
        extent: Extent::Text,
        role: None,
        interactive: false,
        binds: None,
        takes: &[(Property::Text, Hosts::ALL), (Property::Insets, Hosts::ALL)],
        // The links of a rich text.
        raises: &[(EventKind::Navigation, Hosts::PHONES)],
        asks: &[],
        note: "iOS draws plain text into the view's layer; a UILabel is mounted only for rich text",
    }
    Button {
        calls: &["button(label)"],
        works_on: Hosts::ALL,
        ios: own("ScionButton", "UIButton"),
        android: view("Button"),
        web: view("button"),
        extent: Extent::Text,
        role: Some(SemanticsRole::Button),
        interactive: true,
        binds: None,
        takes: &[(Property::Text, Hosts::ALL)],
        raises: &[],
        asks: &[],
        note: "",
    }
    TextInput {
        calls: &["text_input(Signal<String>)"],
        works_on: Hosts::ALL,
        ios: view("UITextField"),
        android: view("EditText"),
        web: view("input"),
        extent: Extent::Text,
        role: Some(SemanticsRole::TextInput),
        interactive: true,
        binds: Some(Binding::Text),
        takes: TEXT_FIELD,
        raises: &[
            (EventKind::TextChanged, Hosts::ALL),
            (EventKind::FocusChanged, Hosts::ALL),
            (EventKind::Submit, Hosts::ALL),
        ],
        asks: &[native::SEARCH],
        note: "multiline is a UITextView on iOS; it has no box or line of its own on a phone: the app paints it",
    }
    ScrollView {
        calls: &["scroll_view(axis, |cx| ...)"],
        works_on: Hosts::ALL,
        ios: own("ScionScrollView", "UIScrollView"),
        android: own("VerticalScroll", "ScrollView"),
        web: view("div"),
        extent: Extent::Children,
        role: None,
        interactive: false,
        binds: None,
        takes: SCROLLER,
        raises: SCROLLER_EVENTS,
        asks: SCROLLER_TAGS,
        note: "a horizontal one is a HorizontalScrollView on Android",
    }
    LazyList {
        calls: &["lazy_list"],
        works_on: Hosts::NONE,
        ios: own("ScionScrollView", "UIScrollView"),
        android: own("VerticalScroll", "ScrollView"),
        web: view("div"),
        extent: Extent::Children,
        role: Some(SemanticsRole::List),
        interactive: false,
        binds: None,
        takes: SCROLLER,
        raises: SCROLLER_EVENTS,
        asks: SCROLLER_TAGS,
        note: "an empty scroll view: no host builds its rows; use virtual_list",
    }
    MetalSurface {
        calls: &["metal_surface()"],
        works_on: Hosts::PHONES,
        ios: own("ScionMetalView", "UIView"),
        android: view("SurfaceView"),
        web: view("div"),
        extent: Extent::Unsized,
        role: None,
        interactive: false,
        binds: None,
        takes: &[],
        raises: &[],
        asks: &[],
        note: "an empty element on the web",
    }
    Image {
        calls: &["image(ImageSource)"],
        works_on: Hosts::ALL,
        ios: view("UIImageView"),
        android: view("ImageView"),
        web: view("img"),
        extent: Extent::Picture,
        role: Some(SemanticsRole::Image),
        interactive: false,
        binds: None,
        takes: &[(Property::Image, Hosts::ALL), (Property::PlaceholderColor, Hosts::ALL)],
        raises: &[],
        asks: &[],
        note: "",
    }
    ProgressBar {
        calls: &["progress_bar(ProgressValue)"],
        works_on: Hosts::ALL,
        ios: own("ScionProgressView", "UIProgressView"),
        android: own("Bar", "ProgressBar"),
        web: view("progress"),
        extent: Extent::Unsized,
        role: None,
        interactive: false,
        binds: None,
        takes: &[(Property::Progress, Hosts::ALL)],
        raises: &[],
        asks: &[],
        note: "",
    }
    Shimmer {
        calls: &["shimmer()"],
        works_on: Hosts::PHONES,
        ios: own("ScionShimmerView", "UIView"),
        android: view("FrameLayout"),
        web: view("div"),
        extent: Extent::Unsized,
        role: None,
        interactive: false,
        binds: None,
        takes: &[],
        raises: &[],
        asks: &[],
        note: "an empty element on the web",
    }
    WebView {
        calls: &["web_view(WebViewConfig)"],
        works_on: Hosts::ALL,
        ios: view("WKWebView"),
        android: view("WebView"),
        web: view("iframe"),
        extent: Extent::Unsized,
        role: None,
        interactive: true,
        binds: None,
        takes: &[(Property::Page, Hosts::ALL)],
        raises: &[(EventKind::Navigation, Hosts::PHONES)],
        asks: &[],
        note: "the web's does not enforce the list of hosts",
    }
    RichTextInput {
        calls: &["rich_text_input(Signal<String>)"],
        works_on: Hosts::ALL,
        ios: view("UITextView"),
        android: view("EditText"),
        web: view("textarea"),
        extent: Extent::Text,
        role: Some(SemanticsRole::TextInput),
        interactive: true,
        binds: Some(Binding::Text),
        takes: &[
            (Property::Text, Hosts::ALL),
            (Property::Placeholder, Hosts::ALL),
            (Property::PlaceholderColor, Hosts::ALL),
            // The mounter of iOS sets it on a `UITextField` only.
            (Property::ReturnKey, Hosts::ANDROID.and(Hosts::WEB)),
            (Property::Entry, Hosts::ALL),
        ],
        raises: &[
            (EventKind::TextChanged, Hosts::ALL),
            (EventKind::FocusChanged, Hosts::ALL),
            // Return starts a new line. A browser has Cmd or Ctrl with it to submit; the phones do not.
            (EventKind::Submit, Hosts::WEB),
        ],
        asks: &[],
        note: "",
    }
    PlatformView {
        calls: &["platform_view(slot)", "platform_view_with(slot, params_json)"],
        works_on: Hosts::PHONES,
        ios: view("UIView"),
        android: own("ScionFrameLayout", "FrameLayout"),
        web: view("div"),
        extent: Extent::Unsized,
        role: None,
        interactive: false,
        binds: None,
        takes: &[(Property::PlatformView, Hosts::PHONES)],
        raises: &[],
        asks: &[],
        note: "a container for the view the app registers with register_platform_view; empty on the web",
    }
    Slider {
        calls: &["slider(Signal<f32>, 0.0..=100.0)"],
        works_on: Hosts::ALL,
        ios: own("ScionSlider", "UISlider"),
        android: own("Slider", "SeekBar"),
        web: view("input"),
        // As tall as a finger needs, whatever the platform draws in it. UIKit takes a touch in all of 44.
        extent: Extent::Wide((160.0, 48.0), (160.0, 44.0)),
        role: Some(SemanticsRole::Slider),
        interactive: true,
        binds: Some(Binding::Number),
        takes: &[(Property::Control, Hosts::ALL)],
        raises: &[(EventKind::ValueChanged, Hosts::ALL)],
        asks: &[],
        note: "",
    }
    Switch {
        calls: &["switch(Signal<bool>)"],
        works_on: Hosts::ALL,
        ios: own("ScionSwitch", "UISwitch"),
        android: own("Toggle", "Switch"),
        web: view("input"),
        // iOS 26 has a wider one than the systems before it, so `scion-ios` asks UIKit.
        extent: Extent::Fixed((52.0, 32.0), (51.0, 31.0)),
        role: Some(SemanticsRole::Switch),
        interactive: true,
        binds: Some(Binding::Toggle),
        takes: &[(Property::Control, Hosts::ALL)],
        raises: &[(EventKind::ValueChanged, Hosts::ALL)],
        asks: &[],
        note: "lower than a finger: a host gives it touches from the room around it, and leaves its frame alone",
    }
    Spinner {
        calls: &["spinner()"],
        works_on: Hosts::ALL,
        ios: view("UIActivityIndicatorView"),
        android: view("ProgressBar"),
        web: view("div"),
        extent: Extent::Fixed((24.0, 24.0), (20.0, 20.0)),
        role: None,
        interactive: false,
        binds: None,
        takes: &[(Property::Control, Hosts::ALL)],
        raises: &[],
        asks: &[],
        note: "",
    }
}
