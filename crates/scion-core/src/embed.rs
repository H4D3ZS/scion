//! Embedded native content: the `PlatformView` escape hatch and the sandboxed `WebView`.

use std::fmt;

use crate::node::Frame;

/// Name a platform host uses to find the factory for an embedded native view.
///
/// Register the factory with `scion_ios::register_platform_view` or
/// `scion_android::register_platform_view`, then mount it with [`crate::UiContext::platform_view`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NativeViewSlot(String);

impl NativeViewSlot {
    /// Creates a slot named `name`.
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    /// The slot name.
    pub fn name(&self) -> &str {
        &self.0
    }
}

impl From<&str> for NativeViewSlot {
    fn from(name: &str) -> Self {
        Self::new(name)
    }
}

/// Who wins a touch that starts on an embedded native view inside a Scion scroll container.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GestureOwnership {
    /// Scion's containers may take the gesture: a vertical drag that begins on the native view
    /// still scrolls the page (a static map thumbnail, an ad, a chart).
    #[default]
    ScionFirst,
    /// The native view keeps every touch that begins on it: the page does not scroll while the
    /// user pans a live map or draws on a canvas.
    HostFirst,
}

impl GestureOwnership {
    /// Stable wire code (`0` Scion first, `1` host first).
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::ScionFirst => 0,
            Self::HostFirst => 1,
        }
    }

    /// Decodes [`Self::code`].
    #[must_use]
    pub const fn from_code(code: i32) -> Self {
        if code == 1 { Self::HostFirst } else { Self::ScionFirst }
    }
}

/// Where an embedded native view is laid out, from [`crate::Runtime::platform_view_state`].
///
/// Inside a scroll container this is its place in the content, before any scrolling. Native views
/// scroll and clip there by themselves, without telling Rust.
#[derive(Clone, Debug, PartialEq)]
pub struct PlatformViewState {
    /// The slot mounted at this node.
    pub slot: NativeViewSlot,
    /// Bounds computed by `taffy`.
    pub bounds: Frame,
    /// The part of `bounds` inside the screen. Inside a scroll container, all of it.
    pub clip: Frame,
    /// `false` when the node or an ancestor is hidden, or when `clip` is empty.
    pub visible: bool,
}

/// Overlap of two frames, or a zero-sized frame when they do not touch.
pub(crate) fn intersect(a: Frame, b: Frame) -> Frame {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    Frame {
        x,
        y,
        width: ((a.x + a.width).min(b.x + b.width) - x).max(0.0),
        height: ((a.y + a.height).min(b.y + b.height) - y).max(0.0),
    }
}

/// Why a URL, host pattern or callback was refused by a [`WebViewPolicy`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebViewError {
    /// The URL scheme is not `https`.
    NotHttps,
    /// The URL is ambiguous or malformed: embedded credentials, whitespace, backslashes, a
    /// non-ASCII host, or a port other than 443.
    MalformedUrl,
    /// The host is not on the allowlist.
    HostNotAllowed(String),
    /// An allowlist entry is not `host.tld` or `*.host.tld`.
    InvalidHostPattern(String),
    /// A callback is not `scheme://...`, or uses a scheme that can run code or read files.
    InvalidCallback(String),
}

impl fmt::Display for WebViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotHttps => write!(f, "WebView only loads https URLs"),
            Self::MalformedUrl => write!(f, "malformed or ambiguous URL"),
            Self::HostNotAllowed(host) => write!(f, "host '{host}' is not on the WebView allowlist"),
            Self::InvalidHostPattern(p) => write!(f, "invalid WebView host pattern '{p}'"),
            Self::InvalidCallback(c) => write!(f, "invalid WebView callback '{c}'"),
        }
    }
}

impl std::error::Error for WebViewError {}

/// What the native web view must do with a navigation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavigationDecision {
    /// Load the page.
    Allow,
    /// Cancel the load and hand the URL to the app (OAuth redirect, 3-D Secure completion).
    Callback,
    /// Cancel the load.
    Block(WebViewError),
}

/// HTTPS-only navigation allowlist for a [`crate::WidgetKind::WebView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebViewPolicy {
    allowed_hosts: Vec<String>,
    callbacks: Vec<String>,
}

impl WebViewPolicy {
    /// Allows `https` navigation to `hosts`. `*.example.com` allows every subdomain of
    /// `example.com`, but not `example.com` itself.
    pub fn new<S: AsRef<str>>(hosts: impl IntoIterator<Item = S>) -> Result<Self, WebViewError> {
        let allowed_hosts = hosts
            .into_iter()
            .map(|host| {
                let raw = host.as_ref();
                let pattern = raw.to_ascii_lowercase();
                let domain = pattern.strip_prefix("*.").unwrap_or(&pattern);
                if is_dns_name(domain) && domain.contains('.') {
                    Ok(pattern)
                } else {
                    Err(WebViewError::InvalidHostPattern(raw.to_string()))
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            allowed_hosts,
            callbacks: Vec::new(),
        })
    }

    /// Hands navigations to `callback` back to the app instead of loading them, such as
    /// `myapp://oauth` or `https://app.example.com/3ds-complete`.
    pub fn with_callback(mut self, callback: impl Into<String>) -> Result<Self, WebViewError> {
        let callback = callback.into();
        let valid = callback.split_once("://").is_some_and(|(scheme, rest)| {
            let scheme = scheme.to_ascii_lowercase();
            let well_formed = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
            let safe = !matches!(
                scheme.as_str(),
                "http" | "file" | "data" | "blob" | "javascript" | "about" | "content" | "intent"
            );
            well_formed && safe && !rest.is_empty()
        });
        if !valid {
            return Err(WebViewError::InvalidCallback(callback));
        }
        self.callbacks.push(callback);
        Ok(self)
    }

    /// The allowlisted host patterns.
    pub fn allowed_hosts(&self) -> &[String] {
        &self.allowed_hosts
    }

    /// The URLs handed back to the app.
    pub fn callbacks(&self) -> &[String] {
        &self.callbacks
    }

    /// Decides what to do with a navigation to `url`. Platform hosts call this for every one.
    pub fn decide(&self, url: &str) -> NavigationDecision {
        if self.callbacks.iter().any(|c| matches_callback(url, c)) {
            return NavigationDecision::Callback;
        }
        match https_host(url) {
            Err(reason) => NavigationDecision::Block(reason),
            Ok(host) if self.allows_host(&host) => NavigationDecision::Allow,
            Ok(host) => NavigationDecision::Block(WebViewError::HostNotAllowed(host)),
        }
    }

    fn allows_host(&self, host: &str) -> bool {
        self.allowed_hosts.iter().any(|pattern| {
            match pattern.strip_prefix('*') {
                // `.example.com`, so `evilexample.com` does not match.
                Some(suffix) => host.len() > suffix.len() && host.ends_with(suffix),
                None => host == pattern,
            }
        })
    }
}

/// A validated starting URL and [`WebViewPolicy`] for [`crate::UiContext::web_view`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebViewConfig {
    url: String,
    policy: WebViewPolicy,
}

impl WebViewConfig {
    /// Validates that `policy` allows loading `url`.
    pub fn new(url: impl Into<String>, policy: WebViewPolicy) -> Result<Self, WebViewError> {
        let url = url.into();
        // What RFC 3986 allows. WebKit on older iOS versions refuses to parse anything else.
        let is_url_byte = |b: u8| b.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=%".contains(&b);
        if !url.bytes().all(is_url_byte) {
            return Err(WebViewError::MalformedUrl);
        }
        match policy.decide(&url) {
            NavigationDecision::Allow => Ok(Self { url, policy }),
            NavigationDecision::Callback => Err(WebViewError::InvalidCallback(url)),
            NavigationDecision::Block(reason) => Err(reason),
        }
    }

    /// The starting URL.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The navigation policy.
    pub fn policy(&self) -> &WebViewPolicy {
        &self.policy
    }
}

/// Stage of a web view navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum NavigationPhase {
    /// A page started loading.
    Started,
    /// A page finished loading.
    Finished,
    /// A page failed to load.
    Failed,
    /// The policy refused a navigation.
    Blocked,
    /// A navigation reached one of the policy's callbacks.
    Callback,
}

/// Navigation event delivered to [`crate::NodeBuilder::on_navigation`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct NavigationEvent {
    /// Stage reached.
    pub phase: NavigationPhase,
    /// URL involved. Callback URLs can carry authorization codes, so do not log them.
    pub url: String,
}

fn is_dns_name(name: &str) -> bool {
    name.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Extracts the lowercase host of an `https` URL, refusing anything a browser's URL parser could
/// read differently from this one.
fn https_host(url: &str) -> Result<String, WebViewError> {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) || url.contains('\\') {
        return Err(WebViewError::MalformedUrl);
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return Err(WebViewError::NotHttps);
    };
    if !scheme.eq_ignore_ascii_case("https") {
        return Err(WebViewError::NotHttps);
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.strip_suffix(":443").unwrap_or(authority);
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    if is_dns_name(&host) {
        Ok(host)
    } else {
        Err(WebViewError::MalformedUrl)
    }
}

/// Matches `callback` exactly or as a prefix ending at a URL delimiter, so `myapp://oauth` does not
/// match `myapp://oauth-evil` or `myapp://oauth@evil`.
fn matches_callback(url: &str, callback: &str) -> bool {
    let (Some((url_scheme, url_rest)), Some((scheme, rest))) =
        (url.split_once("://"), callback.split_once("://"))
    else {
        return false;
    };
    url_scheme.eq_ignore_ascii_case(scheme)
        && url_rest.strip_prefix(rest).is_some_and(|tail| {
            tail.is_empty() || rest.ends_with('/') || tail.starts_with(['/', '?', '#'])
        })
}
