//! What a notification says, when it comes, and what the user can do with it.

use std::path::PathBuf;

use scion_core::Failure;
use serde_json::{Map, Value, json};

use super::response::Hidden;
use super::{LINK_KEY, LocalNotification};

/// The channel a notification goes to on Android when it names none.
pub const DEFAULT_CHANNEL: &str = "scion_default";

/// A notification that this phone shows by itself, with no server.
///
/// ```
/// use scion_platform::sdk::push::{Level, Notification, Trigger};
/// let reminder = Notification::new("water", "Water the plants", "The fern first")
///     .when(Trigger::Daily { hour: 8, minute: 30 })
///     .link("garden://plants/fern")
///     .level(Level::TimeSensitive);
/// assert!(reminder.check().is_ok());
/// ```
#[derive(Clone, PartialEq)]
pub struct Notification {
    /// Names it: a second one with the same name takes the place of the first.
    pub id: String,
    /// The first line.
    pub title: String,
    /// A line between title and body.
    pub subtitle: String,
    /// The text.
    pub body: String,
    /// When it comes.
    pub trigger: Trigger,
    /// Where a tap leads: a deep link of the app.
    pub link: Option<String>,
    /// The number on the app's icon once it is shown.
    pub badge: Option<u32>,
    /// What is heard.
    pub sound: Sound,
    /// A [`Category`] declared with [`super::categories`], for its buttons.
    pub category: Option<String>,
    /// Notifications with the same thread are shown as one group.
    pub thread: Option<String>,
    /// How much it may interrupt.
    pub level: Level,
    /// A picture on this phone.
    pub image: Option<PathBuf>,
    /// Android: a [`Channel`] declared with [`super::channels`]. iOS has none.
    pub channel: Option<String>,
    /// What the app gets back with a tap, beside the link.
    pub data: Map<String, Value>,
}

/// Without its words and what it carries, which are the user's: this ends up in logs.
impl std::fmt::Debug for Notification {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notification")
            .field("id", &self.id)
            .field("title", &Hidden(self.title.len()))
            .field("body", &Hidden(self.body.len()))
            .field("trigger", &self.trigger)
            .field("category", &self.category)
            .field("channel", &self.channel)
            .finish_non_exhaustive()
    }
}

/// When a notification comes. The phone keeps the time, also while the app is closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Trigger {
    /// At once.
    #[default]
    Now,
    /// Once, after so many seconds.
    After(u32),
    /// Again and again, every so many seconds: 60 at least, which is Apple's limit.
    Every(u32),
    /// Once, at a moment in milliseconds since 1970.
    At(i64),
    /// Every day at a time on the user's clock.
    Daily {
        /// 0 to 23.
        hour: u8,
        /// 0 to 59.
        minute: u8,
    },
    /// Every week, on a day and at a time on the user's clock.
    Weekly {
        /// 1 is Monday and 7 is Sunday.
        weekday: u8,
        /// 0 to 23.
        hour: u8,
        /// 0 to 59.
        minute: u8,
    },
}

/// What is heard when a notification comes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Sound {
    /// The phone's own.
    #[default]
    Default,
    /// None.
    Silent,
    /// A file in the app's package: `ping.caf`. Android takes the sound of the [`Channel`] instead.
    File(String),
}

/// How much a notification may interrupt. On Android 8 and later its [`Channel`] decides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    /// Into the list, without light or sound.
    Passive,
    /// As usual.
    #[default]
    Active,
    /// Through a Focus, for what is due now. iOS wants the entitlement
    /// `com.apple.developer.usernotifications.time-sensitive`, and shows it as usual without.
    TimeSensitive,
    /// Through silence and Do Not Disturb. Apple gives the entitlement on request, for health and safety.
    Critical,
}

impl Notification {
    /// One that comes at once.
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: String::new(),
            body: body.into(),
            trigger: Trigger::Now,
            link: None,
            badge: None,
            sound: Sound::Default,
            category: None,
            thread: None,
            level: Level::Active,
            image: None,
            channel: None,
            data: Map::new(),
        }
    }

    /// Sets when it comes.
    #[must_use]
    pub fn when(mut self, trigger: Trigger) -> Self {
        self.trigger = trigger;
        self
    }

    /// Sets the line between title and body.
    #[must_use]
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = subtitle.into();
        self
    }

    /// Sets where a tap leads.
    #[must_use]
    pub fn link(mut self, link: impl Into<String>) -> Self {
        self.link = Some(link.into());
        self
    }

    /// Sets the number on the app's icon.
    #[must_use]
    pub fn badge(mut self, count: u32) -> Self {
        self.badge = Some(count);
        self
    }

    /// Sets what is heard.
    #[must_use]
    pub fn sound(mut self, sound: Sound) -> Self {
        self.sound = sound;
        self
    }

    /// Gives it the buttons of a declared [`Category`].
    #[must_use]
    pub fn category(mut self, category: impl Into<String>) -> Self {
        self.category = Some(category.into());
        self
    }

    /// Groups it with the others of `thread`.
    #[must_use]
    pub fn thread(mut self, thread: impl Into<String>) -> Self {
        self.thread = Some(thread.into());
        self
    }

    /// Sets how much it may interrupt.
    #[must_use]
    pub fn level(mut self, level: Level) -> Self {
        self.level = level;
        self
    }

    /// Shows a picture that is on this phone.
    #[must_use]
    pub fn image(mut self, path: impl Into<PathBuf>) -> Self {
        self.image = Some(path.into());
        self
    }

    /// Sends it to a declared Android [`Channel`].
    #[must_use]
    pub fn channel(mut self, channel: impl Into<String>) -> Self {
        self.channel = Some(channel.into());
        self
    }

    /// Adds a value that comes back with a tap.
    #[must_use]
    pub fn data(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.data.insert(key.into(), value.into());
        self
    }

    /// Whether a phone could show it, before one is asked.
    ///
    /// # Errors
    /// [`Failure::Failed`] with what is wrong.
    pub fn check(&self) -> Result<(), Failure> {
        let fail = |why: String| Err(Failure::Failed(format!("notification `{}`: {why}", self.id)));
        if self.id.is_empty() {
            return fail("it has no id".to_owned());
        }
        if self.title.is_empty() && self.body.is_empty() {
            return fail("it has neither a title nor a body, and the phone would show nothing".to_owned());
        }
        if self.data.contains_key(LINK_KEY) {
            return fail(format!("`{LINK_KEY}` is where a tap leads: set it with `.link()`"));
        }
        let (weekday, hour, minute) = match self.trigger {
            Trigger::Every(secs) if secs < 60 => {
                return fail(format!("it repeats every {secs} seconds, and 60 is the least iOS allows"));
            }
            Trigger::Daily { hour, minute } => (1, hour, minute),
            Trigger::Weekly { weekday, hour, minute } => (weekday, hour, minute),
            _ => return Ok(()),
        };
        if !(1..=7).contains(&weekday) || hour > 23 || minute > 59 {
            return fail(format!("there is no day {weekday} at {hour}:{minute:02}"));
        }
        Ok(())
    }

    /// The payload a tap brings back: the data and the link. Without `null`, which iOS has no word for
    /// in a notification and ends the app over.
    #[must_use]
    pub fn payload(&self) -> Map<String, Value> {
        let mut payload = self.data.clone();
        without_null(&mut payload);
        if let Some(link) = &self.link {
            payload.insert(LINK_KEY.to_owned(), Value::from(link.as_str()));
        }
        payload
    }

    /// Host only: everything the Android runner needs, which keeps it until the notification is due and
    /// may post it in a process without Rust.
    #[doc(hidden)]
    #[must_use]
    pub fn to_wire(&self, category: Option<&Category>) -> String {
        let trigger = match self.trigger {
            Trigger::Now => json!({ "kind": "after", "secs": 0 }),
            Trigger::After(secs) => json!({ "kind": "after", "secs": secs }),
            Trigger::Every(secs) => json!({ "kind": "every", "secs": secs }),
            Trigger::At(ms) => json!({ "kind": "at", "ms": ms }),
            Trigger::Daily { hour, minute } => json!({ "kind": "clock", "hour": hour, "minute": minute }),
            Trigger::Weekly { weekday, hour, minute } => {
                json!({ "kind": "clock", "weekday": weekday, "hour": hour, "minute": minute })
            }
        };
        let buttons: Vec<Value> = category
            .into_iter()
            .flat_map(|category| &category.buttons)
            .map(|button| {
                json!({
                    "id": button.id,
                    "title": button.title,
                    "opens": button.opens_app,
                    "unlock": button.needs_unlock,
                    "reply": button.reply.as_ref().map(|reply| reply.placeholder.as_str()),
                })
            })
            .collect();
        json!({
            "id": self.id,
            "title": self.title,
            "subtitle": self.subtitle,
            "body": self.body,
            "trigger": trigger,
            "link": self.link.as_deref().unwrap_or_default(),
            "badge": self.badge.unwrap_or_default(),
            "silent": self.sound == Sound::Silent || self.level == Level::Passive,
            "thread": self.thread.as_deref().unwrap_or_default(),
            "level": match self.level {
                Level::Passive => 0,
                Level::Active => 1,
                Level::TimeSensitive => 2,
                Level::Critical => 3,
            },
            "image": self.image.as_ref().map(|path| path.to_string_lossy()).unwrap_or_default(),
            "channel": self.channel.as_deref().unwrap_or(DEFAULT_CHANNEL),
            "category": self.category.as_deref().unwrap_or_default(),
            "dismissal": category.is_some_and(|category| category.hears_dismissal),
            "buttons": buttons,
            "data": self.payload(),
        })
        .to_string()
    }
}

fn without_null(data: &mut Map<String, Value>) {
    fn inside(value: &mut Value) {
        match value {
            Value::Object(object) => without_null(object),
            Value::Array(items) => {
                items.retain(|item| !item.is_null());
                items.iter_mut().for_each(inside);
            }
            _ => {}
        }
    }
    data.retain(|_, value| !value.is_null());
    data.values_mut().for_each(inside);
}

impl From<&LocalNotification> for Notification {
    fn from(local: &LocalNotification) -> Self {
        let mut full = Self::new(local.id.to_string(), &local.title, &local.body);
        full.trigger = if local.delay_secs == 0 { Trigger::Now } else { Trigger::After(local.delay_secs) };
        full.badge = local.badge;
        full
    }
}

/// A kind of notification with buttons. Declare all of them with [`super::categories`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Category {
    /// Its name, which a notification and a server's payload give.
    pub id: String,
    /// The buttons, the ones that matter first: a phone that is short of room shows two.
    pub buttons: Vec<Button>,
    /// Whether the app hears that the user swiped one away.
    pub hears_dismissal: bool,
    /// iOS: what is shown for the body while previews are hidden.
    pub hidden_body: String,
}

impl Category {
    /// One without buttons.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self { id: id.into(), ..Self::default() }
    }

    /// Adds a button.
    #[must_use]
    pub fn button(mut self, button: Button) -> Self {
        self.buttons.push(button);
        self
    }

    /// Tells the app when the user swipes one away.
    #[must_use]
    pub fn hears_dismissal(mut self) -> Self {
        self.hears_dismissal = true;
        self
    }

    /// Sets what iOS shows for the body while previews are hidden.
    #[must_use]
    pub fn hidden_body(mut self, text: impl Into<String>) -> Self {
        self.hidden_body = text.into();
        self
    }
}

/// A button of a notification.
///
/// One that [`Self::opens_app`] is a tap: it leads where the notification leads. Any other runs
/// `push::on_response` with no screen, perhaps on a locked phone and in a process that was just started.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Button {
    /// Its name, unlike that of any other button of the app.
    pub id: String,
    /// What it says.
    pub title: String,
    /// Whether it brings the app to the front.
    pub opens_app: bool,
    /// iOS: whether it is shown as one that destroys something.
    pub destructive: bool,
    /// Whether the phone has to be unlocked first.
    pub needs_unlock: bool,
    /// Whether it asks for a text.
    pub reply: Option<Reply>,
}

/// The text field of a button.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    /// iOS: what the button beside the field says.
    pub send: String,
    /// What the empty field says.
    pub placeholder: String,
}

impl Button {
    /// A button that works without a screen.
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self { id: id.into(), title: title.into(), ..Self::default() }
    }

    /// Brings the app to the front.
    #[must_use]
    pub fn opens_app(mut self) -> Self {
        self.opens_app = true;
        self
    }

    /// Shows it as one that destroys something.
    #[must_use]
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// Asks for the phone to be unlocked first.
    #[must_use]
    pub fn needs_unlock(mut self) -> Self {
        self.needs_unlock = true;
        self
    }

    /// Asks for a text.
    #[must_use]
    pub fn reply(mut self, send: impl Into<String>, placeholder: impl Into<String>) -> Self {
        self.reply = Some(Reply { send: send.into(), placeholder: placeholder.into() });
        self
    }
}

/// What is wrong with `categories`, which are declared all at once.
pub(super) fn check_categories(categories: &[Category]) -> Result<(), Failure> {
    let mut names = std::collections::BTreeSet::new();
    let mut buttons = std::collections::BTreeSet::new();
    for category in categories {
        if category.id.is_empty() || !names.insert(&category.id) {
            return Err(Failure::Failed(format!("two notification categories are called `{}`, or it has no name", category.id)));
        }
        // iOS shows ten at most, and takes a button's name for the same button in every category.
        if category.buttons.len() > 10 {
            return Err(Failure::Failed(format!("category `{}` has {} buttons, and ten is the most", category.id, category.buttons.len())));
        }
        for button in &category.buttons {
            if button.id.is_empty() || button.title.is_empty() || !buttons.insert(&button.id) {
                return Err(Failure::Failed(format!(
                    "button `{}` of category `{}`: its id has to be its own in the whole app, and it needs a title",
                    button.id, category.id
                )));
            }
        }
    }
    Ok(())
}

/// How loud an Android channel is. After the first time only the user can change it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Importance {
    /// No sound, and at the bottom of the list.
    Min,
    /// No sound.
    Low,
    /// Sound.
    #[default]
    Default,
    /// Sound, and it slides over what the user does.
    High,
}

/// A kind of notification that the user of an Android phone can turn off by itself (Android 8 and
/// later). iOS has none and leaves them out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    /// Its name in code. It lasts: another one is another channel.
    pub id: String,
    /// What the system's settings call it, in the user's language.
    pub name: String,
    /// What the settings say about it.
    pub description: String,
    /// How loud it is.
    pub importance: Importance,
    /// Whether it puts a dot on the app's icon.
    pub badge: bool,
}

impl Channel {
    /// One with sound and a dot.
    #[must_use]
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: String::new(),
            importance: Importance::Default,
            badge: true,
        }
    }

    /// Sets what the settings say about it.
    #[must_use]
    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = text.into();
        self
    }

    /// Sets how loud it is.
    #[must_use]
    pub fn importance(mut self, importance: Importance) -> Self {
        self.importance = importance;
        self
    }

    /// Leaves the app's icon alone.
    #[must_use]
    pub fn no_badge(mut self) -> Self {
        self.badge = false;
        self
    }
}

/// Host only: the channels as the Android runner reads them.
#[doc(hidden)]
#[must_use]
pub fn channels_to_wire(channels: &[Channel]) -> String {
    let channels: Vec<Value> = channels
        .iter()
        .map(|channel| {
            json!({
                "id": channel.id,
                "name": channel.name,
                "description": channel.description,
                // Android's own numbers.
                "importance": match channel.importance {
                    Importance::Min => 1,
                    Importance::Low => 2,
                    Importance::Default => 3,
                    Importance::High => 4,
                },
                "badge": channel.badge,
            })
        })
        .collect();
    Value::from(channels).to_string()
}

/// iOS keeps 64 waiting notifications of an app and drops the rest without a word.
pub const MOST_PENDING: usize = 64;

/// Host only: whether one more fits beside `pending`.
///
/// # Errors
/// [`Failure::Failed`] when iOS would drop it.
#[doc(hidden)]
pub fn room_for(id: &str, pending: &[String]) -> Result<(), Failure> {
    if pending.len() < MOST_PENDING || pending.iter().any(|waiting| waiting == id) {
        return Ok(());
    }
    Err(Failure::Failed(format!(
        "{MOST_PENDING} notifications wait already, and iOS drops one more without a word: cancel some, or schedule the next ones later"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_no_phone_would_show_is_refused_before_one_is_asked() {
        let ok = Notification::new("a", "Title", "");
        assert!(ok.check().is_ok());
        for wrong in [
            Notification::new("", "Title", "Body"),
            Notification::new("a", "", ""),
            ok.clone().when(Trigger::Every(59)),
            ok.clone().when(Trigger::Daily { hour: 24, minute: 0 }),
            ok.clone().when(Trigger::Weekly { weekday: 0, hour: 1, minute: 0 }),
            ok.clone().data("link", "app://x"),
        ] {
            assert!(matches!(wrong.check(), Err(Failure::Failed(_))), "{wrong:?}");
        }
        assert!(ok.when(Trigger::Every(60)).check().is_ok());
    }

    #[test]
    fn a_button_has_one_meaning_in_the_whole_app() {
        let order = Category::new("order").button(Button::new("track", "Track").opens_app());
        assert!(check_categories(&[order.clone(), Category::new("chat").button(Button::new("reply", "Reply"))]).is_ok());
        assert!(check_categories(&[order.clone(), order.clone()]).is_err());
        assert!(check_categories(&[order, Category::new("chat").button(Button::new("track", "Follow"))]).is_err());
        let crowd = (0..11).fold(Category::new("crowd"), |it, n| it.button(Button::new(n.to_string(), "x")));
        assert!(check_categories(&[crowd]).is_err());
    }

    #[test]
    fn the_link_and_the_data_come_back_together() {
        let sent = Notification::new("a", "T", "B").link("shop://orders/42").data("order", 42);
        assert_eq!(Value::from(sent.payload()), json!({ "link": "shop://orders/42", "order": 42 }));
        let nulls = sent.clone().data("gift", Value::Null).data("lines", json!([{ "note": null, "n": 1 }, null]));
        assert_eq!(Value::from(nulls.payload()), json!({ "link": "shop://orders/42", "order": 42, "lines": [{ "n": 1 }] }));
        let category = Category::new("order").button(Button::new("say", "Reply").reply("Send", "Your answer"));
        let wire: Value = serde_json::from_str(&sent.category("order").to_wire(Some(&category))).unwrap();
        assert_eq!(wire["buttons"][0]["reply"], "Your answer");
        assert_eq!(wire["channel"], DEFAULT_CHANNEL);
        assert_eq!(wire["trigger"], json!({ "kind": "after", "secs": 0 }));
    }

    #[test]
    fn the_65th_notification_is_refused_and_a_replacement_is_not() {
        let pending: Vec<String> = (0..MOST_PENDING).map(|n| n.to_string()).collect();
        assert!(matches!(room_for("new", &pending), Err(Failure::Failed(_))));
        assert!(room_for("7", &pending).is_ok());
        assert!(room_for("new", &pending[1..]).is_ok());
    }
}
