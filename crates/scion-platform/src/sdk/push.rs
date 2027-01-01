//! `scion::sdk::push`: notifications, from this phone and from a server.
//!
//! Three things are declared once, in the function that runs before the app is built (`on_launch` in
//! `scion::android_entry!(build_app, launch = on_launch)`), because a phone may start the app for them
//! without a screen: [`categories`], [`channels`], and who hears what the user did, [`on_response`].
//!
//! ```
//! use scion_platform::sdk::push::{self, Button, Category, Channel, Importance};
//!
//! fn on_launch() {
//!     let declared = push::categories(vec![
//!         Category::new("order").button(Button::new("track", "Track").opens_app()),
//!         Category::new("chat").button(Button::new("answer", "Reply").reply("Send", "Your answer")),
//!     ]);
//!     assert!(declared.is_ok());
//!     let _ = push::channels(vec![Channel::new("orders", "Orders").importance(Importance::High)]);
//!     // On a thread of its own, also while the app is closed. It is done when it returns.
//!     push::on_response(|response| {
//!         if let Some(text) = &response.text {
//!             println!("send {text} to the server");
//!         }
//!     });
//! }
//! # on_launch();
//! ```
//!
//! In a screen, everything that asks the system is awaited in `cx.spawn`, and says how it ended:
//!
//! ```
//! use scion_core::Failure;
//! use scion_platform::sdk::push::{self, Ask, Authorization, Notification, Trigger};
//!
//! async fn remind() -> Result<(), Failure> {
//!     // A refusal is an answer and no error.
//!     if push::authorize(Ask::default()).await? == Authorization::Denied {
//!         return Ok(());
//!     }
//!     let tea = Notification::new("tea", "Tea is ready", "Four minutes are over");
//!     push::schedule(&tea.when(Trigger::After(240)).link("kitchen://timers/tea")).await
//! }
//! ```
//!
//! **A tap opens the link** in the app's router: cold, warm, and behind a sign-in, where it waits. A
//! server names it in one key beside `aps`, `"link": "kitchen://timers/tea"`. It only navigates.
//!
//! **From a server.** [`device_token`] registers and answers with the token, or with why there is none.
//! Ask at every launch and send the answer to your server each time. On iOS the transport is Apple's; on
//! Android, and for another service on iOS, one is installed with [`install_remote`].

use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::SystemTime;

use scion_core::{Failure, Redacted};

use crate::PlatformError;

pub use super::PermissionStatus;

mod answer;
mod apns;
mod kept;
mod notification;
mod response;
mod whom;

pub use answer::{Answer, Done};
pub use apns::{ApnsEnvironment, registration_failure, token_would_arrive};
pub use kept::{expect, keep_in, settle, unfinished};
pub use notification::{
    Button, Category, Channel, DEFAULT_CHANNEL, Importance, Level, MOST_PENDING, Notification, Reply, Sound, Trigger,
    channels_to_wire, room_for,
};
pub use response::{
    Action, BACKGROUND_PUSH_MS, BackgroundPush, Fetched, HANDLER_MS, Present, Response, run_again, run_background, run_response,
};

pub(crate) use whom::{is_anybody, nobody};
pub use whom::{WHOM_KEY, drop_misdirected, is_misdirected, on_misdirected, person, signed_in};

use response::Inbox;

/// A remote-push registration token (APNs hex on iOS; an FCM token on Android in Wave 2). Its `Debug` leaves out
/// the token, which is what it takes to send this device a message.
#[derive(Clone, PartialEq, Eq)]
pub struct PushToken {
    /// `"ios"` or `"android"`.
    pub platform: &'static str,
    /// Lowercase hex APNs token, or the FCM registration id.
    pub token: String,
}

impl std::fmt::Debug for PushToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushToken")
            .field("platform", &self.platform)
            .field("token", &scion_core::Redacted::new(&self.token))
            .finish()
    }
}

/// A notification scheduled on the device, shown after `delay_secs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalNotification {
    /// Stable id, used by [`cancel_local`].
    pub id: u32,
    /// Alert title.
    pub title: String,
    /// Alert body.
    pub body: String,
    /// Delay before presentation, in seconds (`0` fires as soon as the OS allows).
    pub delay_secs: u32,
    /// Optional app-icon badge to set when it fires.
    pub badge: Option<u32>,
}

/// A received or tapped notification payload (flattened `userInfo` / `data` as JSON).
#[derive(Clone, PartialEq, Eq)]
pub struct PushMessage {
    /// Title, when present.
    pub title: Option<String>,
    /// Body, when present.
    pub body: Option<String>,
    /// Raw JSON payload (`userInfo` on iOS, intent extras on Android).
    pub payload_json: String,
}

/// Without what it says, which is the user's: this ends up in logs.
impl std::fmt::Debug for PushMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hidden = |text: &Option<String>| text.as_ref().map(|text| response::Hidden(text.len()));
        f.debug_struct("PushMessage")
            .field("title", &hidden(&self.title))
            .field("body", &hidden(&self.body))
            .field("payload", &response::Hidden(self.payload_json.len()))
            .finish()
    }
}

/// The key of a payload that says where the notification leads: a deep link of the app. Local and
/// remote notifications use the same one, on both platforms.
pub const LINK_KEY: &str = "link";

/// The native notification backend installed by the platform host.
pub trait PushProvider: Send + Sync {
    /// Prompts for notification authorization and returns the result.
    fn request_permission(&self) -> PermissionStatus;
    /// Current notification authorization without prompting.
    fn permission_status(&self) -> PermissionStatus;
    /// Begins remote-notification registration; the token arrives via [`on_token`].
    ///
    /// # Errors
    /// When the platform cannot start registration.
    fn register(&self) -> Result<(), PlatformError>;
    /// Schedules a local notification.
    ///
    /// # Errors
    /// When the OS rejects the request (e.g. not authorized).
    fn schedule_local(&self, notification: &LocalNotification) -> Result<(), PlatformError>;
    /// [`Self::schedule_local`] with the deep link a tap opens. A backend that cannot carry one
    /// refuses it, so that nothing is posted that leads nowhere.
    ///
    /// # Errors
    /// As [`Self::schedule_local`], and when there is a `link` the backend cannot carry.
    fn schedule_local_to(&self, notification: &LocalNotification, link: Option<&str>) -> Result<(), PlatformError> {
        match link {
            None => self.schedule_local(notification),
            Some(_) => Err(PlatformError::Unavailable("this backend's notifications carry no link".to_string())),
        }
    }
    /// Cancels one pending/delivered local notification by id.
    fn cancel_local(&self, id: u32);
    /// Cancels every pending and delivered notification.
    ///
    /// # Errors
    /// When the platform says that it did not work.
    fn cancel_all(&self) -> Result<(), Failure>;
    /// Sets the app-icon badge count.
    fn set_badge(&self, count: u32);

    /// Asks the user. `done` gets the answer once there is one.
    fn authorize(&self, ask: Ask, done: Done<Authorization>) {
        let _ = ask;
        done.finish(Err(cannot("ask for permission this way")));
    }
    /// Reads what the user allows.
    fn settings(&self, done: Done<Settings>) {
        done.finish(Err(cannot("read the settings")));
    }
    /// Schedules `notification`, which was checked, with the buttons of `category`.
    fn schedule(&self, notification: &Notification, category: Option<&Category>, done: Done<()>) {
        let _ = (notification, category);
        done.finish(Err(cannot("schedule a notification")));
    }
    /// The ids that wait to be shown.
    fn pending(&self, done: Done<Vec<String>>) {
        done.finish(Err(cannot("list what waits")));
    }
    /// Takes one back by its id, waiting or shown.
    fn cancel(&self, id: &str) {
        if let Ok(id) = id.parse() {
            self.cancel_local(id);
        }
    }
    /// Takes the complete set of categories, in place of an earlier one.
    fn set_categories(&self, categories: &[Category]) {
        let _ = categories;
    }
    /// Takes the channels. Those there are keep what the user chose.
    fn set_channels(&self, channels: &[Channel]) {
        let _ = channels;
    }
    /// Ends the registration with the platform's own service. `Ok` where there is none to end.
    fn unregister(&self, done: Done<()>) {
        done.finish(Ok(()));
    }
    /// Which service the platform's own tokens belong to.
    ///
    /// # Errors
    /// When the app is not set up for it.
    fn service(&self) -> Result<Service, Failure> {
        Err(cannot("register with a push service"))
    }
    /// Whether this is the thread that must not wait.
    fn is_main_thread(&self) -> bool {
        false
    }
}

fn cannot(what: &str) -> Failure {
    Failure::Unsupported(format!("this backend cannot {what}"))
}

/// What to ask the user for. iOS shows one question, once for each install.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    /// Banners and the list.
    pub alert: bool,
    /// Sound.
    pub sound: bool,
    /// The number on the icon.
    pub badge: bool,
    /// iOS: do not ask. Notifications go to the list without a sound, and the user decides there.
    pub provisional: bool,
    /// iOS: through silence and Do Not Disturb. Needs an entitlement that Apple gives on request.
    pub critical: bool,
}

impl Default for Ask {
    fn default() -> Self {
        Self { alert: true, sound: true, badge: true, provisional: false, critical: false }
    }
}

/// What the user allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Authorization {
    /// Nobody asked yet.
    NotAsked,
    /// No. Asking again shows nothing: only the system's settings change it.
    Denied,
    /// iOS: into the list alone, without a sound, until the user decides.
    Provisional,
    /// iOS: for the few hours an App Clip lives.
    Ephemeral,
    /// Yes.
    Authorized,
}

impl Authorization {
    /// Whether a notification reaches the user at all.
    #[must_use]
    pub const fn shows(self) -> bool {
        matches!(self, Self::Provisional | Self::Ephemeral | Self::Authorized)
    }
}

impl From<Authorization> for PermissionStatus {
    fn from(authorization: Authorization) -> Self {
        match authorization {
            Authorization::NotAsked => Self::NotDetermined,
            Authorization::Denied => Self::Denied,
            _ => Self::Granted,
        }
    }
}

/// What the user allows, one by one. The system's settings change it at any time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The answer to the question.
    pub authorization: Authorization,
    /// Banners.
    pub alert: bool,
    /// Sound.
    pub sound: bool,
    /// The number on the icon.
    pub badge: bool,
    /// Whether [`Level::TimeSensitive`] comes through a Focus.
    pub time_sensitive: bool,
    /// Whether [`Level::Critical`] comes through silence.
    pub critical: bool,
}

/// Where a server sends what is meant for this phone.
#[derive(Clone, Debug)]
pub struct DeviceToken {
    /// `"ios"` or `"android"`.
    pub platform: &'static str,
    /// The token, of any length. `Debug` leaves it out: it is all it takes to send to this phone.
    pub token: Redacted<String>,
    /// Who issued it.
    pub service: Service,
}

impl PartialEq for DeviceToken {
    fn eq(&self, other: &Self) -> bool {
        (self.platform, self.token.expose(), &self.service) == (other.platform, other.token.expose(), &other.service)
    }
}

/// Who issued a [`DeviceToken`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Service {
    /// Apple. A server sends to the host of `environment`, with `topic` as `apns-topic`.
    Apns {
        /// Which of the two, as the app was signed.
        environment: ApnsEnvironment,
        /// The bundle ID.
        topic: String,
    },
    /// The transport of [`install_remote`], by its name.
    Transport(&'static str),
}

/// A push service of somebody else: Firebase on Android, or a custom one. iOS needs none, because
/// Apple's is part of the system; one that is installed there takes its place.
pub trait RemotePushProvider: Send + Sync {
    /// Starts the transport and requests a registration token, which it gives to [`dispatch_token`]. One
    /// that learns later that there is none says so with [`dispatch_registration_failed`]. Called with
    /// nothing locked, at every [`register`], so it may answer before it returns.
    ///
    /// # Errors
    /// When the transport cannot start.
    fn start(&self) -> Result<(), PlatformError>;
    /// The transport's name (`"apns"`, `"fcm"`, ...), for diagnostics.
    fn name(&self) -> &'static str;
    /// Ends the registration, so that nothing reaches this phone any more, and says when the service has it.
    fn stop(&self, done: Done<()>) {
        done.finish(Err(Failure::Unsupported(format!(
            "the push service `{}` has no way to stop: this phone goes on being reached until the server forgets its token",
            self.name()
        ))));
    }
}

type Provider = Arc<dyn PushProvider>;
type Handler<T, R = ()> = Arc<dyn Fn(T) -> R + Send + Sync>;
type Decide = Arc<dyn Fn(&PushMessage) -> Present + Send + Sync>;

struct Registry {
    provider: Option<Provider>,
    remote: Option<Arc<dyn RemotePushProvider>>,
    categories: Vec<Category>,
    channels: Vec<Channel>,
    on_message: Option<Handler<PushMessage>>,
    /// Handler for a tapped notification; carries the same `PushMessage` as `on_message`.
    on_tap: Option<Handler<PushMessage>>,
    on_token: Option<Handler<PushToken>>,
    on_registration_failed: Option<Handler<Failure>>,
    on_response: Option<Handler<Response>>,
    on_background: Option<Handler<BackgroundPush, Fetched>>,
    on_present: Option<Decide>,
    /// What came before anybody listened.
    tap: Inbox<PushMessage>,
    response: Inbox<Response>,
    /// Who waits for a token.
    waiting: Vec<Done<DeviceToken>>,
}

impl Registry {
    const fn new() -> Self {
        Self {
            provider: None,
            remote: None,
            categories: Vec::new(),
            channels: Vec::new(),
            on_message: None,
            on_tap: None,
            on_token: None,
            on_registration_failed: None,
            on_response: None,
            on_background: None,
            on_present: None,
            tap: Inbox::new(),
            response: Inbox::new(),
            waiting: Vec::new(),
        }
    }
}

fn registry() -> &'static Mutex<Registry> {
    static REG: OnceLock<Mutex<Registry>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(Registry::new()))
}

/// Never held while a backend or the app runs: both may come back in here. What is to be called is
/// cloned out first.
fn with_registry<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    f(&mut registry().lock().unwrap_or_else(PoisonError::into_inner))
}

fn provider() -> Option<Provider> {
    with_registry(|r| r.provider.clone())
}

fn response_handler() -> Option<Handler<Response>> {
    with_registry(|r| r.on_response.clone())
}

fn background_handler() -> Option<Handler<BackgroundPush, Fetched>> {
    with_registry(|r| r.on_background.clone())
}

fn keep_response(response: Response) {
    with_registry(|r| r.response.keep(SystemTime::now(), response));
}

fn no_backend() -> PlatformError {
    PlatformError::Unavailable(
        "no push backend installed (scion-ios / scion-android install one at boot)".to_string(),
    )
}

fn blocked() -> Failure {
    Failure::Blocked("nothing native shows notifications here".to_owned())
}

/// Installs the native push backend (platform host only), and gives it what the app declared before.
pub fn install(provider: impl PushProvider + 'static) {
    let provider: Provider = Arc::new(provider);
    let (categories, channels) = with_registry(|r| {
        r.provider = Some(Arc::clone(&provider));
        (r.categories.clone(), r.channels.clone())
    });
    if !categories.is_empty() {
        provider.set_categories(&categories);
    }
    if !channels.is_empty() {
        provider.set_channels(&channels);
    }
    name_what_a_person_leaves();
    // Before any handler: what the last person left must not reach the next one's.
    whom::settle();
    // Storage and the network are there now, which a handler is promised.
    run_again(|| {});
    end_what_is_owed();
}

/// Installs a push service of somebody else. [`register`] and [`device_token`] start it from then on,
/// in place of the platform's own.
pub fn install_remote(remote: impl RemotePushProvider + 'static) {
    with_registry(|r| r.remote = Some(Arc::new(remote)));
    end_what_is_owed();
}

/// Tries once more to end a registration that an earlier process could not end. It takes the platform for the storage and
/// the transport for the asking, whichever is there last.
fn end_what_is_owed() {
    let both = with_registry(|r| r.remote.is_some() && r.provider.is_some());
    if both && kept::owes_unregister() {
        drop(unregister());
    }
}

/// The installed remote transport's name, if any.
#[must_use]
pub fn remote_transport() -> Option<&'static str> {
    with_registry(|r| r.remote.as_ref().map(|t| t.name()))
}

/// Declares every category there is, in place of what was declared before.
///
/// # Errors
/// [`Failure::Failed`] when two categories or two buttons have the same name.
pub fn categories(all: Vec<Category>) -> Result<(), Failure> {
    notification::check_categories(&all)?;
    let provider = with_registry(|r| {
        r.categories.clone_from(&all);
        r.provider.clone()
    });
    if let Some(provider) = provider {
        provider.set_categories(&all);
    }
    Ok(())
}

/// Declares the channels of an Android app. iOS has none and ignores them.
///
/// # Errors
/// [`Failure::Failed`] when one has no name, or two have the same id.
pub fn channels(all: Vec<Channel>) -> Result<(), Failure> {
    for (at, channel) in all.iter().enumerate() {
        if channel.id.is_empty() || channel.name.is_empty() || all[..at].iter().any(|other| other.id == channel.id) {
            return Err(Failure::Failed(format!(
                "notification channel `{}`: it needs an id of its own and a name for the settings",
                channel.id
            )));
        }
    }
    let provider = with_registry(|r| {
        r.channels.clone_from(&all);
        r.provider.clone()
    });
    if let Some(provider) = provider {
        provider.set_channels(&all);
    }
    Ok(())
}

/// Registers a handler for a notification that comes while the app is on the screen. How it is shown is
/// [`on_present`]'s to say.
pub fn on_message(callback: impl Fn(PushMessage) + Send + Sync + 'static) {
    with_registry(|r| r.on_message = Some(Arc::new(callback)));
}

/// Registers who decides how a notification is shown while the app is on the screen. It has to answer at
/// once. Without one every notification is shown as if the app were closed. Android always shows what this
/// phone posts.
pub fn on_present(decide: impl Fn(&PushMessage) -> Present + Send + Sync + 'static) {
    with_registry(|r| r.on_present = Some(Arc::new(decide)));
}

/// Registers a handler for a tapped notification. A tap that came before it is given to it if it is only a
/// few minutes old, and only the newest. Where the tap leads is the router's business already; see
/// `Runtime::on_launch` for a handler that ends with the screen that registered it.
pub fn on_tap(callback: impl Fn(PushMessage) + Send + Sync + 'static) {
    let callback: Handler<PushMessage> = Arc::new(callback);
    let waiting = with_registry(|r| {
        r.on_tap = Some(Arc::clone(&callback));
        r.tap.take(SystemTime::now())
    });
    if let Some(message) = waiting {
        callback(message);
    }
}

/// Registers a handler for everything the user does with a notification: opening it, a button, a typed
/// answer, and swiping it away where the [`Category`] asks. Register it before the app is built: a button
/// that does not open the app starts the process with no screen.
///
/// It runs on a thread of its own, with storage and the network and without signals, and is done when it
/// returns. It has [`HANDLER_MS`]. The app is opened by the system and led by the router; a handler
/// that navigates as well would do it twice.
///
/// **It can be given the same response twice**: each is on disk until the handler has returned, and if the process ended
/// before that, the next one gets it again, with [`Response::given_before`] and the same [`Response::key`]. Android starts
/// the app for it after a minute, after ten and after an hour; on iOS it waits for the next start.
pub fn on_response(callback: impl Fn(Response) + Send + Sync + 'static) {
    let waiting = with_registry(|r| {
        r.on_response = Some(Arc::new(callback));
        r.response.take(SystemTime::now())
    });
    if let Some(response) = waiting {
        run_response(response, || {});
    }
    if provider().is_some() {
        run_again(|| {});
    }
}

/// Registers a handler for pushes that show nothing. Register it before the app is built, and see
/// [`on_response`] for where it runs. iOS gives them to an app that has the `background-push` module.
pub fn on_background_push(callback: impl Fn(BackgroundPush) -> Fetched + Send + Sync + 'static) {
    with_registry(|r| r.on_background = Some(Arc::new(callback)));
}

/// Registers a handler for the async remote-registration token. It is called for every token, also one
/// that nobody asked for: after a restore the phone gets a new one.
pub fn on_token(callback: impl Fn(PushToken) + Send + Sync + 'static) {
    with_registry(|r| r.on_token = Some(Arc::new(callback)));
}

/// Registers a handler for a registration that failed after [`register`] had said that it began.
pub fn on_registration_failed(callback: impl Fn(Failure) + Send + Sync + 'static) {
    with_registry(|r| r.on_registration_failed = Some(Arc::new(callback)));
}

/// Native code calls this when a remote notification is received in the foreground.
pub fn dispatch_message(message: PushMessage) {
    if drop_misdirected(&message.payload_json) {
        return;
    }
    if let Some(callback) = with_registry(|r| r.on_message.clone()) {
        callback(message);
    }
}

/// Native code asks this how to show `message` while the app is on the screen.
#[must_use]
pub fn present(message: &PushMessage) -> Present {
    if whom::somebody_else(&message.payload_json).is_some() {
        return Present::Silent;
    }
    with_registry(|r| r.on_present.clone()).map_or(Present::default(), |decide| decide(message))
}

/// Native code calls this when a notification is tapped (foreground, background, or cold launch).
pub fn dispatch_tap(message: PushMessage) {
    let callback = with_registry(|r| {
        if r.on_tap.is_none() {
            r.tap.keep(SystemTime::now(), message.clone());
        }
        r.on_tap.clone()
    });
    if let Some(callback) = callback {
        callback(message);
    }
}

/// Native code asks this whether what the user touched brings the app to the front. A button does if it
/// was declared so; one that nobody declared leads nowhere.
#[must_use]
pub fn opens_app(action: &Action) -> bool {
    match action {
        Action::Open => true,
        Action::Dismiss => false,
        Action::Button(id) => with_registry(|r| {
            r.categories.iter().flat_map(|category| &category.buttons).any(|button| button.id == *id && button.opens_app)
        }),
    }
}

/// Native code calls this when a remote-registration token arrives.
pub fn dispatch_token(token: PushToken) {
    let (callback, waiting, remote, provider) = with_registry(|r| {
        (r.on_token.clone(), std::mem::take(&mut r.waiting), r.remote.clone(), r.provider.clone())
    });
    // Also one that nobody asked for.
    kept::registers();
    if !waiting.is_empty() {
        let service = match (remote, provider) {
            (Some(remote), _) => Ok(Service::Transport(remote.name())),
            (None, Some(provider)) => provider.service(),
            (None, None) => Err(blocked()),
        };
        for done in waiting {
            done.finish(service.clone().map(|service| DeviceToken {
                platform: token.platform,
                token: Redacted::new(token.token.clone()),
                service,
            }));
        }
    }
    if let Some(callback) = callback {
        callback(token);
    }
}

/// Native code and a transport call this when there will be no token.
pub fn dispatch_registration_failed(failure: &Failure) {
    let (callback, waiting) = with_registry(|r| (r.on_registration_failed.clone(), std::mem::take(&mut r.waiting)));
    for done in waiting {
        done.finish(Err(failure.clone()));
    }
    if let Some(callback) = callback {
        callback(failure.clone());
    }
}

/// Asks the user, and answers when the user has. A refusal is `Ok(Authorization::Denied)`. The system
/// shows its question once; asked again, it answers what the user said then.
pub fn authorize(ask: Ask) -> Answer<Authorization> {
    // No deadline: a person answers.
    question(|provider, done| provider.authorize(ask, done))
}

/// What the user allows now.
pub fn settings() -> Answer<Settings> {
    question(|provider, done| provider.settings(done)).within(10_000, "the system did not say what is allowed")
}

/// Schedules `notification`. `Ok` is that the phone took it.
///
/// [`Failure::Blocked`] is that the user has not allowed notifications, or was never asked. The phone
/// would drop it without a word.
pub fn schedule(notification: &Notification) -> Answer<()> {
    if let Err(wrong) = notification.check() {
        return Answer::over(Err(wrong));
    }
    let category = match &notification.category {
        None => None,
        Some(name) => {
            let found = with_registry(|r| r.categories.iter().find(|category| category.id == *name).cloned());
            if found.is_none() {
                let why = format!("notification `{}`: category `{name}` was never declared with `push::categories`", notification.id);
                return Answer::over(Err(Failure::Failed(why)));
            }
            found
        }
    };
    if let Some(channel) = &notification.channel
        && !with_registry(|r| r.channels.iter().any(|known| known.id == *channel))
    {
        let why = format!("notification `{}`: channel `{channel}` was never declared with `push::channels`", notification.id);
        return Answer::over(Err(Failure::Failed(why)));
    }
    question(|provider, done| provider.schedule(notification, category.as_ref(), done))
        .within(10_000, "the system did not say whether it took the notification")
}

/// The ids of the notifications that wait to be shown.
pub fn pending() -> Answer<Vec<String>> {
    question(|provider, done| provider.pending(done)).within(10_000, "the system did not say what waits")
}

/// Takes a notification back by its id, whether it waits or is shown.
pub fn cancel(id: &str) {
    if let Some(provider) = provider() {
        provider.cancel(id);
    }
}

/// Registers this phone and answers with its token.
///
/// Ask at every launch and send the answer to your server each time: a token changes, and a stored one says
/// nothing. It needs no permission from the user, who may still refuse to be shown anything.
///
/// [`Failure::Blocked`] is that the app is not signed or set up for push, [`Failure::Inconclusive`] that
/// nobody answered in 30 seconds: Apple says nothing while the phone is offline. A token that comes later
/// goes to [`on_token`].
pub fn device_token() -> Answer<DeviceToken> {
    let (done, answer) = Answer::open();
    with_registry(|r| r.waiting.push(done));
    if let Err(error) = register() {
        // Those who asked earlier wait for the same service, and it did not start.
        dispatch_registration_failed(&match error {
            PlatformError::Unavailable(why) => Failure::Blocked(why),
            other => Failure::Failed(other.to_string()),
        });
    }
    answer.within(30_000, "no token came in 30 seconds; one that comes later goes to `push::on_token`")
}

/// Ends the registration: nothing comes from the server until [`device_token`] is called again. Tell the server first,
/// which is what stops it for certain.
///
/// With Firebase it takes a connection. **It is not forgotten without one**: until it has worked, or the app registers
/// again, it is tried again at every start.
pub fn unregister() -> Answer<()> {
    let (waiting, remote, provider) = with_registry(|r| (std::mem::take(&mut r.waiting), r.remote.clone(), r.provider.clone()));
    for done in waiting {
        done.finish(Err(Failure::NotExecuted("the registration was ended".to_owned())));
    }
    let (done, answer) = Answer::open();
    match (remote, provider) {
        (Some(remote), _) => {
            let which = kept::unregisters();
            let again = Arc::clone(&remote);
            remote.stop(done.and_if_passed(move || {
                if !kept::is_unregistered(which) && kept::is_wanted() {
                    // Somebody has registered since and is still here, and the service may have ended that one with the other.
                    let _ = again.start();
                }
            }));
        }
        (None, Some(provider)) => provider.unregister(done),
        (None, None) => done.finish(Err(blocked())),
    }
    answer.within(30_000, "the push service did not say within 30 seconds that it stops; it is asked again at the next start")
}

/// Names what this module keeps for the person who uses the app ([`scion_core::signed_out`]).
fn name_what_a_person_leaves() {
    scion_core::forgets("notifications", forget_shown);
    scion_core::forgets("answers to notifications", kept::forget);
    scion_core::forgets("the push token", forget_token);
    scion_core::forgets("whom pushes are for", whom::nobody);
}

/// What waits to be shown and what is shown, the number on the icon, and what waits for a handler.
fn forget_shown() -> Result<(), Failure> {
    with_registry(|r| {
        r.tap = Inbox::new();
        r.response = Inbox::new();
    });
    provider().map_or(Ok(()), |provider| {
        provider.set_badge(0);
        provider.cancel_all()
    })
}

fn forget_token() -> Result<(), Failure> {
    // Nobody can reach a phone that was never registered, and there is nothing to end.
    if remote_transport().is_some() && !kept::is_registered() {
        return Ok(());
    }
    unregister().now(
        "the push service was asked to stop, and has not answered yet. It is asked again at every start until it has; until \
         then only the server can keep what is meant for the last person from this phone",
    )
}

fn question<T>(ask: impl FnOnce(&dyn PushProvider, Done<T>)) -> Answer<T> {
    let Some(provider) = provider() else { return Answer::over(Err(blocked())) };
    let (done, answer) = Answer::open();
    ask(&*provider, done);
    answer
}

/// Prompts for notification authorization, and returns what is known before the user has answered.
/// Returns [`PermissionStatus::NotDetermined`] with no backend. [`authorize`] waits for the answer.
#[must_use]
pub fn request_permission() -> PermissionStatus {
    provider().map_or(PermissionStatus::NotDetermined, |p| p.request_permission())
}

/// Current notification authorization.
#[must_use]
pub fn permission_status() -> PermissionStatus {
    provider().map_or(PermissionStatus::NotDetermined, |p| p.permission_status())
}

/// Begins remote-notification registration with the transport of [`install_remote`], or with the
/// platform's own; the token arrives via [`on_token`], and a failure via [`on_registration_failed`].
/// [`device_token`] waits for either.
///
/// # Errors
/// [`PlatformError::Unavailable`] when no backend is installed.
pub fn register() -> Result<(), PlatformError> {
    let (remote, provider) = with_registry(|r| (r.remote.clone(), r.provider.clone()));
    match (remote, provider) {
        (Some(remote), _) => {
            kept::registers();
            remote.start()
        }
        (None, Some(provider)) => provider.register(),
        (None, None) => Err(no_backend()),
    }
}

/// Schedules a local notification. [`schedule`] can do more, and hears of every refusal.
///
/// # Errors
/// [`PlatformError::PermissionDenied`] when the user has not allowed notifications,
/// [`PlatformError::Unavailable`] when no backend is installed, or the backend's error.
pub fn schedule_local(notification: &LocalNotification) -> Result<(), PlatformError> {
    provider().ok_or_else(no_backend)?.schedule_local(notification)
}

/// [`schedule_local`] for a notification that leads somewhere: a tap opens `link` in the app's router,
/// also when the tap starts the app, and behind the same sign-in gate as any other deep link.
///
/// # Errors
/// As [`schedule_local`].
pub fn schedule_local_link(notification: &LocalNotification, link: &str) -> Result<(), PlatformError> {
    provider().ok_or_else(no_backend)?.schedule_local_to(notification, Some(link))
}

/// Cancels one pending/delivered local notification.
pub fn cancel_local(id: u32) {
    if let Some(provider) = provider() {
        provider.cancel_local(id);
    }
}

/// Cancels every pending and delivered notification.
///
/// # Errors
/// When the platform says that it did not work.
pub fn cancel_all() -> Result<(), Failure> {
    provider().map_or(Ok(()), |provider| provider.cancel_all())
}

/// Sets the app-icon badge count. Android has no such number: there a launcher counts what is shown.
pub fn set_badge(count: u32) {
    if let Some(provider) = provider() {
        provider.set_badge(count);
    }
}

/// Forgets everything. Test-only: the registry is the process's.
#[cfg(test)]
fn reset() {
    with_registry(|r| *r = Registry::new());
    whom::another_process();
}

/// Encodes a raw APNs device token as the lowercase hex string APNs servers expect.
#[must_use]
pub fn apns_token_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex as StdMutex};

    static GUARD: StdMutex<()> = StdMutex::new(());

    #[test]
    fn apns_token_hex_is_lowercase_and_zero_padded() {
        assert_eq!(apns_token_hex(&[]), "");
        assert_eq!(apns_token_hex(&[0x00, 0x0f, 0xa0, 0xff]), "000fa0ff");
        let token: Vec<u8> = (0u8..32).collect();
        let hex = apns_token_hex(&token);
        assert_eq!(hex.len(), 64);
        assert!(hex.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn register_without_backend_is_unavailable() {
        let _g = guard();
        with_registry(|r| r.provider = None);
        assert!(matches!(register(), Err(PlatformError::Unavailable(_))));
        assert_eq!(permission_status(), PermissionStatus::NotDetermined);
    }

    #[test]
    fn token_and_tap_callbacks_fire_and_persist() {
        let _g = guard();
        let tokens = Arc::new(StdMutex::new(Vec::new()));
        let t2 = Arc::clone(&tokens);
        on_token(move |t| t2.lock().unwrap().push(t.token));
        dispatch_token(PushToken { platform: "ios", token: "0fa1".to_string() });
        dispatch_token(PushToken { platform: "ios", token: "beef".to_string() });
        assert_eq!(*tokens.lock().unwrap(), ["0fa1", "beef"], "handler persists across dispatches");

        let taps = Arc::new(AtomicU32::new(0));
        let t3 = Arc::clone(&taps);
        on_tap(move |_| {
            t3.fetch_add(1, Ordering::SeqCst);
        });
        dispatch_tap(PushMessage { title: None, body: None, payload_json: "{}".to_string() });
        dispatch_tap(PushMessage { title: None, body: None, payload_json: "{}".to_string() });
        assert_eq!(taps.load(Ordering::SeqCst), 2);
        // Clean up shared registry for other tests.
        with_registry(|r| {
            r.on_token = None;
            r.on_tap = None;
        });
    }

    /// One test at a time, and each as a new process finds it: what a failed one left must not make the next ones fail or wait.
    pub(super) fn guard() -> std::sync::MutexGuard<'static, ()> {
        let guard = GUARD.lock().unwrap_or_else(PoisonError::into_inner);
        reset();
        kept::another_process(None);
        guard
    }

    /// No test waits for ever: it would hold up whoever runs it.
    pub(super) const LONG: std::time::Duration = std::time::Duration::from_secs(30);

    /// A phone that says what it is told to.
    #[derive(Default)]
    struct Phone {
        allowed: bool,
        registered: Arc<AtomicU32>,
        categories: Arc<StdMutex<Vec<String>>>,
    }

    impl PushProvider for Phone {
        fn request_permission(&self) -> PermissionStatus {
            self.permission_status()
        }
        fn permission_status(&self) -> PermissionStatus {
            if self.allowed { PermissionStatus::Granted } else { PermissionStatus::Denied }
        }
        fn register(&self) -> Result<(), PlatformError> {
            self.registered.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn schedule_local(&self, _: &LocalNotification) -> Result<(), PlatformError> {
            Ok(())
        }
        fn cancel_local(&self, _: u32) {}
        fn cancel_all(&self) -> Result<(), Failure> {
            Ok(())
        }
        fn set_badge(&self, _: u32) {}
        fn schedule(&self, _: &Notification, _: Option<&Category>, done: Done<()>) {
            done.finish(if self.allowed { Ok(()) } else { Err(Failure::Blocked("not allowed".into())) });
        }
        fn set_categories(&self, categories: &[Category]) {
            *self.categories.lock().unwrap() = categories.iter().map(|category| category.id.clone()).collect();
        }
        fn service(&self) -> Result<Service, Failure> {
            Ok(Service::Apns { environment: ApnsEnvironment::Production, topic: "com.example.app".into() })
        }
    }

    /// P3: `register` said `Ok`, and that Apple refused went to an event nobody reads.
    #[test]
    fn a_registration_that_fails_later_is_heard_by_who_waits_and_who_listens() {
        let _g = guard();
        install(Phone::default());
        let heard = Arc::new(StdMutex::new(Vec::new()));
        let hears = Arc::clone(&heard);
        on_registration_failed(move |failure| hears.lock().unwrap().push(failure));
        let answer = device_token();
        let why = registration_failure("NSCocoaErrorDomain", 3000, "no valid aps-environment");
        dispatch_registration_failed(&why);
        assert_eq!(answer.wait(), Err(why.clone()));
        assert_eq!(*heard.lock().unwrap(), [why]);

        let answer = device_token();
        dispatch_token(PushToken { platform: "ios", token: "0fa1".into() });
        let token = answer.wait().unwrap();
        assert_eq!(token.token.expose(), "0fa1");
        assert_eq!(token.service, Service::Apns { environment: ApnsEnvironment::Production, topic: "com.example.app".into() });
        assert!(!format!("{token:?}").contains("0fa1"), "a token does not get into a log");
        reset();
    }

    /// P4: what `install_remote` was given was never started. One that answers from inside `start` waited
    /// for the lock that `register` held.
    #[test]
    fn an_installed_transport_is_started_and_may_answer_at_once() {
        struct Fcm;
        impl RemotePushProvider for Fcm {
            fn start(&self) -> Result<(), PlatformError> {
                dispatch_token(PushToken { platform: "android", token: "fid".into() });
                Ok(())
            }
            fn name(&self) -> &'static str {
                "fcm"
            }
        }
        let _g = guard();
        let phone = Phone::default();
        let registered = Arc::clone(&phone.registered);
        install(phone);
        install_remote(Fcm);
        assert_eq!(device_token().wait().unwrap().service, Service::Transport("fcm"));
        assert_eq!(registered.load(Ordering::SeqCst), 0, "the platform's own service is not asked as well");
        reset();
    }

    /// P6: a notification that the user had not allowed was reported as scheduled.
    #[test]
    fn a_notification_that_is_not_allowed_is_not_ok() {
        let _g = guard();
        let tea = Notification::new("tea", "Tea is ready", "");
        assert!(matches!(schedule(&tea).wait(), Err(Failure::Blocked(_))), "no phone");
        install(Phone::default());
        assert!(matches!(schedule(&tea).wait(), Err(Failure::Blocked(_))));
        install(Phone { allowed: true, ..Phone::default() });
        assert_eq!(schedule(&tea).wait(), Ok(()));
        assert!(matches!(schedule(&tea.clone().category("order")).wait(), Err(Failure::Failed(_))), "never declared");
        assert!(matches!(schedule(&tea.channel("orders")).wait(), Err(Failure::Failed(_))), "never declared");
        reset();
    }

    /// P11: a tap was dropped when nobody listened yet.
    #[test]
    fn a_tap_waits_for_the_handler_once_and_only_the_newest() {
        let _g = guard();
        let tap = |payload: &str| dispatch_tap(PushMessage { title: None, body: None, payload_json: payload.into() });
        tap("first");
        tap("second");
        let heard = Arc::new(StdMutex::new(Vec::new()));
        for _ in 0..2 {
            let hears = Arc::clone(&heard);
            on_tap(move |message| hears.lock().unwrap().push(message.payload_json));
        }
        assert_eq!(*heard.lock().unwrap(), ["second"]);
        tap("third");
        assert_eq!(*heard.lock().unwrap(), ["second", "third"]);
        reset();
    }

    /// P12: a button that was made to work without a screen must not lead the router anywhere.
    #[test]
    fn only_a_tap_and_a_button_declared_so_open_the_app() {
        let _g = guard();
        let phone = Phone::default();
        let told = Arc::clone(&phone.categories);
        let order = Category::new("order").button(Button::new("track", "Track").opens_app()).button(Button::new("mute", "Mute"));
        categories(vec![order]).unwrap();
        install(phone);
        assert_eq!(*told.lock().unwrap(), ["order"], "a backend that comes later is told");
        assert!(opens_app(&Action::Open) && opens_app(&Action::Button("track".into())));
        for quiet in [Action::Dismiss, Action::Button("mute".into()), Action::Button("unknown".into())] {
            assert!(!opens_app(&quiet), "{quiet:?}");
        }
        let message = PushMessage { title: None, body: None, payload_json: "{}".into() };
        assert_eq!(present(&message), Present::BannerWithSound);
        on_present(|_| Present::Silent);
        assert_eq!(present(&message), Present::Silent);
        reset();
    }

    #[test]
    fn a_response_that_nobody_heard_waits_for_the_handler() {
        let _g = guard();
        let (tell, told) = std::sync::mpsc::channel();
        let done = tell.clone();
        let answered = Response { key: "k-1".into(), given_before: false, id: "chat-1".into(), action: Action::Button("answer".into()), text: Some("On my way".into()), link: None, payload_json: "{}".into() };
        run_response(answered.clone(), move || done.send(None).unwrap());
        assert_eq!(told.recv_timeout(LONG).unwrap(), None, "the system is not kept waiting");
        let tell = StdMutex::new(tell);
        on_response(move |response| tell.lock().unwrap().send(Some(response)).unwrap());
        assert_eq!(told.recv_timeout(LONG).unwrap(), Some(answered));
        reset();
    }

    /// A service that needs a connection to stop, and has one or not.
    struct Transport {
        online: bool,
        asked: Arc<AtomicU32>,
    }

    impl RemotePushProvider for Transport {
        fn start(&self) -> Result<(), PlatformError> {
            Ok(())
        }
        fn name(&self) -> &'static str {
            "test"
        }
        fn stop(&self, done: Done<()>) {
            self.asked.fetch_add(1, Ordering::SeqCst);
            done.finish(if self.online { Ok(()) } else { Err(Failure::Failed("offline".into())) });
        }
    }

    /// A service that says later that it has stopped.
    #[derive(Clone, Default)]
    struct Slow {
        starts: Arc<AtomicU32>,
        stops: Arc<StdMutex<Vec<Done<()>>>>,
    }

    impl RemotePushProvider for Slow {
        fn start(&self) -> Result<(), PlatformError> {
            self.starts.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn name(&self) -> &'static str {
            "slow"
        }
        fn stop(&self, done: Done<()>) {
            self.stops.lock().unwrap().push(done);
        }
    }

    #[test]
    fn no_log_has_what_was_typed_or_what_a_push_said() {
        let message = PushMessage { title: Some("secret".into()), body: Some("secret".into()), payload_json: r#"{"a":"secret"}"#.into() };
        let response = Response {
            key: "k-1".into(),
            id: "chat".into(),
            action: Action::Open,
            text: Some("secret".into()),
            link: Some("app://secret".into()),
            payload_json: r#"{"a":"secret"}"#.into(),
            given_before: false,
        };
        let mut note = Notification::new("chat", "secret", "secret").link("app://secret");
        note.data.insert("a".into(), "secret".into());
        let opened = scion_core::LaunchReason::Notification {
            id: "chat".into(),
            action: None,
            link: Some("app://secret".into()),
            payload_json: r#"{"a":"secret"}"#.into(),
        };
        let link = scion_core::LaunchReason::Link { url: "app://secret".into() };
        let shown = format!("{message:?} {response:?} {note:?} {opened:?} {link:?}");
        assert!(!shown.contains("secret") && shown.contains("chat") && shown.contains("bytes"), "{shown}");
    }

    #[test]
    fn a_registration_that_could_not_end_is_ended_by_a_later_start() {
        struct Endless;
        impl RemotePushProvider for Endless {
            fn start(&self) -> Result<(), PlatformError> {
                Ok(())
            }
            fn name(&self) -> &'static str {
                "endless"
            }
        }
        let _guard = guard();
        let folder = std::env::temp_dir().join(format!("scion-unregister-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let asked = Arc::new(AtomicU32::new(0));
        // Each of these is a start of the app.
        let start = |online| {
            reset();
            kept::another_process(Some(&folder));
            install_remote(Transport { online, asked: Arc::clone(&asked) });
            install(Phone::default());
        };
        start(false);
        assert_eq!((asked.load(Ordering::SeqCst), forget_token()), (0, Ok(())), "it was never registered, so nobody is asked");
        register().unwrap();
        assert_eq!(unregister().wait(), Err(Failure::Failed("offline".into())));
        start(true);
        start(true);
        assert_eq!(asked.load(Ordering::SeqCst), 2, "once more, and then it had worked");
        // Who registers again wants to be reached.
        start(false);
        assert!(unregister().wait().is_err());
        register().unwrap();
        start(true);
        assert_eq!(asked.load(Ordering::SeqCst), 3);

        // Mia's `stop` is still on its way when Ben registers, and ends after that.
        let slow = Slow::default();
        reset();
        kept::another_process(Some(&folder));
        install(Phone::default());
        install_remote(slow.clone());
        register().unwrap();
        let _mias = unregister();
        register().unwrap();
        slow.stops.lock().unwrap().pop().unwrap().finish(Ok(()));
        assert!(kept::is_registered(), "it was taken for the end of Ben's");
        assert_eq!(slow.starts.load(Ordering::SeqCst), 3, "the service may have ended Ben's with it, so it is asked again");
        assert!(matches!(forget_token(), Err(Failure::Inconclusive(_))), "and his sign-out ends his");
        assert_eq!(slow.stops.lock().unwrap().len(), 1);
        // Clara registers and leaves, too, before Ben's has ended. Nobody is here who wants to be reached again.
        register().unwrap();
        let _claras = unregister();
        slow.stops.lock().unwrap().remove(0).finish(Ok(()));
        assert_eq!(slow.starts.load(Ordering::SeqCst), 4, "everybody has signed out, and the phone registers by itself");
        assert!(kept::is_registered(), "hers has not ended");
        slow.stops.lock().unwrap().remove(0).finish(Ok(()));
        assert!(!kept::is_registered());

        install_remote(Endless);
        register().unwrap();
        assert!(matches!(unregister().wait(), Err(Failure::Unsupported(why)) if why.contains("endless") && why.contains("token")));
        assert!(matches!(forget_token(), Err(Failure::Unsupported(_))), "a sign-out says so");
        reset();
        kept::another_process(None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nothing_of_who_used_the_app_stays() {
        let _guard = guard();
        let folder = std::env::temp_dir().join(format!("scion-forget-{}", std::process::id()));
        kept::another_process(Some(&folder));
        install(Phone::default());
        // Mia's: a tap that waits for the screen, and an answer that nobody has heard.
        dispatch_tap(PushMessage { title: None, body: None, payload_json: r#"{"order":"mia"}"#.into() });
        run_response(
            Response {
                key: String::new(),
                id: "chat".into(),
                action: Action::Button("answer".into()),
                text: Some("mia".into()),
                link: None,
                payload_json: "{}".into(),
                given_before: false,
            },
            || {},
        );
        assert_eq!(unfinished().len(), 1);
        assert_eq!((forget_shown(), kept::forget(), forget_token()), (Ok(()), Ok(()), Ok(())));
        // Ben's app listens.
        let heard = Arc::new(StdMutex::new(Vec::new()));
        let (taps, answers) = (Arc::clone(&heard), Arc::clone(&heard));
        on_tap(move |tap| taps.lock().unwrap().push(tap.payload_json));
        on_response(move |response| answers.lock().unwrap().push(response.text.unwrap_or_default()));
        assert_eq!((heard.lock().unwrap().clone(), unfinished()), (Vec::<String>::new(), Vec::new()));
        reset();
        kept::another_process(None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Mia signed out, and a push for her comes all the same: the server had not heard it.
    #[test]
    fn a_push_for_somebody_else_opens_nothing_and_reaches_no_handler() {
        let _guard = guard();
        whom::another_process();
        let folder = std::env::temp_dir().join(format!("scion-whom-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        kept::another_process(Some(&folder));
        let heard = Arc::new(StdMutex::new(Vec::new()));
        let hear = |what: &'static str| {
            let heard = Arc::clone(&heard);
            move || heard.lock().unwrap().push(what)
        };
        let (message, response, silent) = (hear("message"), hear("response"), hear("silent"));
        on_message(move |_| message());
        on_response(move |_| response());
        on_background_push(move |_| {
            silent();
            Fetched::New
        });
        // Everything that a push can lead to. Returns how it would be shown, and what was heard.
        let comes = |payload: &str| {
            let message = PushMessage { title: Some("Order".into()), body: None, payload_json: payload.into() };
            let (tell, told) = std::sync::mpsc::channel();
            let shown = present(&message);
            dispatch_message(message);
            let answered = Response {
                key: "k-9".into(),
                id: "order".into(),
                action: Action::Button("answer".into()),
                text: Some("yes".into()),
                link: None,
                payload_json: payload.into(),
                given_before: false,
            };
            let done = tell.clone();
            run_response(answered, move || done.send(()).unwrap());
            told.recv_timeout(LONG).unwrap();
            run_background(payload.into(), move |_| tell.send(()).unwrap());
            told.recv_timeout(LONG).unwrap();
            let mut heard = std::mem::take(&mut *heard.lock().unwrap());
            heard.sort_unstable();
            (shown, heard)
        };
        let (for_mia, for_ben, for_nobody) = (r#"{"scion_for":"mia"}"#, r#"{"scion_for":"ben"}"#, r#"{"order":"scion_for"}"#);
        let (all, nothing) = ((Present::BannerWithSound, vec!["message", "response", "silent"]), (Present::Silent, Vec::new()));
        assert_eq!(comes(for_mia), all, "this app has never said who uses it");

        signed_in("mia").unwrap();
        assert_eq!((comes(for_mia), comes(for_nobody), comes(for_ben)), (all.clone(), all.clone(), nothing.clone()));
        // Another process, that the system started for the push. `tests/whose_phone_tests.rs` has real ones.
        whom::settle();
        assert_eq!((comes(for_mia), comes(for_ben)), (all.clone(), nothing.clone()));

        whom::nobody().unwrap();
        let named = Arc::new(StdMutex::new(Vec::new()));
        let names = Arc::clone(&named);
        on_misdirected(move |name| names.lock().unwrap().push(name.to_owned()));
        assert_eq!((comes(for_mia), comes(for_nobody)), (nothing.clone(), all.clone()), "nobody is signed in");
        assert_eq!(*named.lock().unwrap(), ["mia"; 3], "once for each");
        assert_eq!(signed_in("ben"), Ok(None));
        assert_eq!((comes(for_mia), comes(for_ben)), (nothing.clone(), all.clone()));

        // A server without the crate writes a number. What cannot be read is for somebody else.
        whom::nobody().unwrap();
        signed_in("41").unwrap();
        assert_eq!((comes(r#"{"scion_for":41}"#), comes(r#"{"scion_for":"41"}"#)), (all.clone(), all));
        for other in [r#"{"scion_for":42}"#, r#"{"scion_for":""}"#, r#"{"scion_for":null}"#, r#"{"scion_for":["41"]}"#, r#"{"scion_for":41"#] {
            assert_eq!(comes(other), nothing, "{other}");
        }
        assert!(unfinished().is_empty() && signed_in("").is_err());

        whom::another_process();
        reset();
        kept::another_process(None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
