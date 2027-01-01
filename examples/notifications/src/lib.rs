//! `notifications`: what an app does with notifications, in one place.
//!
//! [`on_launch`] is what has to be there before a screen is, and [`build_app`] is the app: things to
//! schedule, an order that a tap leads to, and a sign-in that a tap waits behind. The first screen shows what
//! the app was told, also while it was closed.

#![deny(unsafe_code)]
#![warn(missing_docs)]

use std::future::Future;

use scion::scion_core::Failure;
use scion::prelude::*;
use scion::sdk::app_group;
use scion::sdk::background_tasks::{self, TaskKind};
use scion::sdk::transfers::{self, State, Transfer, What};
use scion::sdk::push::{
    self, Action, Ask, Authorization, Button, Category, Channel, Fetched, Importance, Level, Notification, Trigger,
};
use scion::storage::{app_data_path, kv};
use scion_plugin_home_widgets::HomeWidgetsPlugin;
use scion_plugin_live_activities::LiveActivitiesPlugin;

pub mod delivery;
pub mod glance;
pub mod heard;

const PARCEL: &[u8] = include_bytes!("parcel.png");
const REFRESH: &str = "dev.scion.notifications.refresh";
const TIDY: &str = "dev.scion.notifications.tidy";
const EXPORT: &str = "dev.scion.notifications.export";
const SIGNED_IN: &str = "signed_in";
const STARTS: &str = "starts";
const LAST_ORDER: &str = "last_order";
/// A server on the computer that the phone hangs on: `scripts/android-notifications.sh` has one, and nobody else.
const SERVER: &str = "https://localhost:8443";

/// The screens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    /// What can be scheduled, and what was heard.
    Home,
    /// An order: where a notification leads.
    Order(u32),
    /// What a tap waits behind.
    SignIn,
}

impl Route for Screen {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "notifications://home".to_owned(),
            Self::Order(number) => format!("notifications://orders/{number}"),
            Self::SignIn => "notifications://sign-in".to_owned(),
        }
    }

    fn parse_deep_link(url: &str) -> Option<Self> {
        let path = url.strip_prefix("notifications://")?;
        match path.split_once('/') {
            Some(("orders", number)) => number.parse().ok().map(Self::Order),
            None if path == "home" => Some(Self::Home),
            _ => None,
        }
    }

    fn every_route() -> Vec<RouteFixture<Self>> {
        vec![
            RouteFixture::new(Self::Home),
            RouteFixture::new(Self::Order(42)).deep_link("notifications://orders/42"),
            RouteFixture::new(Self::SignIn).signed_out(),
        ]
    }
}

/// Nobody, until somebody has signed in. And nobody when it cannot be read: an error is not a yes.
fn signed_in() -> bool {
    kv().get(SIGNED_IN).unwrap_or_else(|why| {
        println!("[notifications] whether somebody is signed in cannot be read: {why}");
        None
    }) == Some(true)
}

/// The one place where somebody is signed in, by the name that the server has for them and writes into its pushes. The
/// framework keeps it, so nothing says it again at the next start.
fn enter(name: &str) {
    if push::person().is_some_and(|before| !before.is_empty() && before != name) {
        // Their sign-in had run out, and somebody else has the phone now.
        leave();
    }
    match push::signed_in(name) {
        Ok(None) => {}
        Ok(Some(before)) => {
            for left in before.left {
                heard::note(format!("still there: {}: {}", left.what, left.why.message()));
            }
        }
        // Somebody else's pushes would come, so nobody is let in.
        Err(why) => return heard::note(format!("not signed in: {}", why.message())),
    }
    if let Err(why) = kv().set(SIGNED_IN, &true) {
        // Not half: pushes for somebody who is not let in would come all the same.
        leave();
        heard::note(format!("not signed in: {why}"));
    }
}

/// Whose phone it is, in words.
fn whose() -> String {
    match push::person().as_deref() {
        None => "Nobody has signed in on this phone.".to_owned(),
        Some("") => "Nobody is signed in.".to_owned(),
        Some(name) => format!("Pushes are for {name}."),
    }
}

/// The one place where somebody is signed out. A server is told before: what runs in the app ends here.
fn leave() {
    // First what is the app's own.
    heard::clear();
    if let Err(why) = kv().set(SIGNED_IN, &false) {
        heard::note(format!("still there: who is signed in: {why}"));
    }
    for left in signed_out().left {
        heard::note(format!("still there: {}: {}", left.what, left.why.message()));
    }
}

/// Ends the Live Activities. iOS answers on the main thread, which is waiting for this, so nobody knows yet how it went.
fn end_activities() -> Result<(), Failure> {
    let Ok(activities) = LiveActivitiesPlugin::linked() else { return Ok(()) };
    std::thread::spawn(move || {
        for id in activities.running().wait().map(|running| running.ids).unwrap_or_default() {
            if let Err(why) = activities.end(&id, None, None).wait() {
                heard::note(format!("the activity {id} goes on: {why:?}"));
            }
        }
    });
    Err(Failure::Inconclusive("iOS was asked to end them".to_owned()))
}

/// What a phone may start the app for with no screen: a button of a notification, a push that shows nothing,
/// and work in the background. It runs before the app is built.
pub fn on_launch() {
    let declared = push::categories(vec![
        Category::new("order")
            .button(Button::new("track", "Track").opens_app())
            .button(Button::new("mute", "Mute this order").destructive())
            .hears_dismissal(),
        Category::new("chat")
            .button(Button::new("answer", "Reply").reply("Send", "Your answer"))
            .button(Button::new("write", "Reply in the app").opens_app().reply("Send", "Your answer")),
        Category::new("tip").button(Button::new("thanks", "Thanks")),
    ])
    .and_then(|()| {
        push::channels(vec![
            Channel::new("orders", "Orders").description("Where your parcel is").importance(Importance::High),
            Channel::new("tips", "Tips").importance(Importance::Low),
        ])
    });
    if let Err(why) = declared {
        heard::note(format!("declared: {}", why.message()));
    }
    // Every start counts, whatever the system started the app for. The app's files can be read here; the vault cannot yet.
    match kv().get::<u32>(STARTS).and_then(|starts| kv().set(STARTS, &(starts.unwrap_or(0) + 1))) {
        Ok(()) => {}
        Err(why) => println!("[notifications] this start is not counted: {why}"),
    }
    // Here the app would tell its server that this phone is no longer theirs.
    push::on_misdirected(|name| heard::note(format!("dropped a push for {name}")));
    forgets("Live Activities", end_activities);
    app_group::redraw_with(|widget| Ok(HomeWidgetsPlugin::linked()?.reload(widget).wait()?));
    app_group::on_received(|| heard::note("something was shared"));
    push::on_response(|response| {
        if response.text.as_deref().is_some_and(|text| text.starts_with("slow")) {
            // A bad network. The system waits for less than this, and may end the process in the middle.
            heard::note(format!("began with {}", response.id));
            std::thread::sleep(std::time::Duration::from_secs(12));
        }
        if response.text.as_deref() == Some("SignMeOut") {
            // As when a server answers that the session is over. There is no screen, so what the screens named goes at the next start.
            leave();
        }
        if response.text.as_deref() == Some("map") {
            // With no screen, from the answer to a message.
            note_end("map", transfers::start(&Transfer::download("map", format!("{SERVER}/map"), "map.bin")));
        }
        let what = match &response.action {
            Action::Open => "opened".to_owned(),
            Action::Dismiss => "dismissed".to_owned(),
            Action::Button(id) => format!("button {id}"),
        };
        let text = response.text.map(|text| format!(" with \"{text}\"")).unwrap_or_default();
        let again = if response.given_before { ", given again" } else { "" };
        heard::note(format!("{what}: {}{text}{again}", response.id));
    });
    transfers::on_event(|event| {
        let end = match event.state {
            State::Moving { .. } => return,
            State::Done { status, file } => format!("{status}{}", if file.is_some() { " with a file" } else { "" }),
            State::Ended(why) => format!("{why:?}"),
        };
        heard::note(format!("transfer {}: {end}", event.id));
        if event.id == "map" {
            // The app may be closed, and the user waits for it.
            let there = Notification::new("map", "Your map is there", end).channel("tips");
            note_end("told", push::schedule(&there).wait());
        }
    });
    push::on_background_push(|push| {
        heard::note(format!("silent push {}", push.payload_json));
        Fetched::New
    });
    for (task, kind) in [(REFRESH, TaskKind::Refresh), (TIDY, TaskKind::Processing)] {
        let registered = background_tasks::handle(task, kind, move |run| {
            heard::note(format!("ran {task}"));
            run.finish(true);
        });
        if let Err(why) = registered {
            heard::note(format!("{task}: {why}"));
        }
    }
}

fn note_end(what: &str, end: Result<(), Failure>) {
    if let Err(why) = end {
        heard::note(format!("{what}: {why:?}"));
    }
}

/// The app's root.
pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        build(cx);
    });
}

scion::android_entry!(build_app, launch = on_launch);

/// Builds the app and hands its router back, for a test.
pub fn build(cx: &mut UiContext<'_>) -> Router<Screen> {
    push::on_tap(|tap| heard::note(format!("tap {}", tap.payload_json)));
    push::on_message(|message| heard::note(format!("while open: {}", message.title.unwrap_or_default())));
    push::on_registration_failed(|why| heard::note(format!("no token: {}", why.message())));
    cx.forgets("the order that was looked at last", || {
        kv().remove(LAST_ORDER).map_err(|why| Failure::Failed(why.to_string()))
    });
    let router = Router::create(cx, Screen::Home);
    router.gate(signed_in, Screen::SignIn);
    let theme = Preset::Shadcn.resolve(cx);
    RouterHost::new(router).mount(cx, move |cx, screen: &Screen| match screen {
        Screen::Home => home(cx, router, theme),
        Screen::Order(number) => order(cx, router, *number, theme),
        Screen::SignIn => sign_in(cx, router, theme),
    });
    router
}

fn order(cx: &mut UiContext<'_>, router: Router<Screen>, number: u32, theme: Theme) {
    if let Err(why) = kv().set(LAST_ORDER, &number) {
        println!("[notifications] the order that was looked at is not kept: {why}");
    }
    PageScaffold::new(theme).mount(cx, move |cx| {
        app_bar_with_back(cx, format!("Order {number}"), theme, move || {
            router.pop();
        });
        cx.text("It is on its way and arrives by 18:00.").text_style(TextStyle::body(theme)).test_id("order.text");
    });
}

fn sign_in(cx: &mut UiContext<'_>, router: Router<Screen>, theme: Theme) {
    PageScaffold::new(theme).mount(cx, move |cx| {
        app_bar(cx, "Sign in", theme);
        cx.text("A notification that you tap now opens after you have signed in.").text_style(TextStyle::body(theme));
        for (label, name) in [("I am Mia", "mia"), ("I am Ben", "ben")] {
            button(cx, label, ButtonVariant::Primary, theme).test_id(name).on_tap(move || {
                enter(name);
                router.refresh_gate();
            });
        }
    });
}

fn home(cx: &mut UiContext<'_>, router: Router<Screen>, theme: Theme) {
    let lines = cx.use_state(heard::all());
    let post = cx.ui_poster();
    heard::on_change(move || post(Box::new(move || lines.set(heard::all()))));
    PageScaffold::new(theme).mount(cx, move |cx| {
        app_bar(cx, "Notifications", theme);
        cx.text(whose()).text_style(TextStyle::caption(theme)).test_id("whose");
        act(cx, theme, "Allow notifications", "allow", || async {
            Ok(match push::authorize(Ask::default()).await? {
                Authorization::Denied => "the user said no".to_owned(),
                answer => format!("{answer:?}"),
            })
        });
        act(cx, theme, "Order update in 5 s", "order", || async {
            let picture = app_data_path("parcel.png");
            std::fs::write(&picture, PARCEL)?;
            let order = Notification::new("order-42", "Your order is on its way", "Arrives by 18:00")
                .when(Trigger::After(5))
                .link("notifications://orders/42")
                .category("order")
                .channel("orders")
                .thread("order-42")
                .image(picture)
                .badge(1)
                .data("order", 42);
            push::schedule(&order).await?;
            Ok("scheduled".to_owned())
        });
        act(cx, theme, "Message in 5 s", "chat", || async {
            let chat = Notification::new("chat-7", "Mia", "When will you be home?").when(Trigger::After(5)).category("chat");
            push::schedule(&chat).await?;
            Ok("scheduled".to_owned())
        });
        act(cx, theme, "Quiet tip, every day at 8:30", "tip", || async {
            let tip = Notification::new("tip", "Tip of the day", "Swipe an order to mute it")
                .when(Trigger::Daily { hour: 8, minute: 30 })
                .level(Level::Passive)
                .category("tip")
                .channel("tips");
            push::schedule(&tip).await?;
            Ok(format!("waiting: {}", push::pending().await?.join(", ")))
        });
        act(cx, theme, "Work in the background", "work", || async {
            background_tasks::request(REFRESH, 15 * 60)?;
            background_tasks::request(TIDY, 60 * 60)?;
            Ok("requested".to_owned())
        });
        act(cx, theme, "Export, also after I leave", "export", || async {
            background_tasks::carry_on(EXPORT, "Exporting orders", "2026", |work| {
                for month in 1..=12 {
                    if work.is_expired() {
                        return heard::note(format!("export: stopped after {} months", month - 1));
                    }
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    work.progress(month, 12);
                }
                heard::note("export: all 12 months");
                work.finish(true);
            })?;
            Ok("started".to_owned())
        });
        act(cx, theme, "Widget and Live Activity", "activity", || async {
            let link = Some("notifications://orders/42".to_owned());
            let shown = glance::Glance { title: "Order 42".into(), detail: "Arrives by 18:00".into(), link: link.clone() };
            // iOS is asked to draw it again by what `on_launch` gave to `redraw_with`.
            app_group::show("glance", &shown)?;
            let state = delivery::Delivery { title: "Order 42".into(), detail: "2 stops before you".into(), link };
            let activity = LiveActivitiesPlugin::linked()?.start("delivery", &serde_json::to_value(state)?, None, false).await?;
            Ok(format!("shown, activity started{}", if activity.id.is_empty() { " without a name" } else { "" }))
        });
        act(cx, theme, "What was shared with me", "shared", || async {
            let received = app_group::received()?;
            let lines: Vec<String> = received
                .iter()
                .map(|it| format!("{} {} {} files", it.text.as_deref().unwrap_or("-"), it.url.as_deref().unwrap_or("-"), it.files.len()))
                .collect();
            for item in received {
                item.remove()?;
            }
            Ok(if lines.is_empty() { "nothing".to_owned() } else { lines.join("; ") })
        });
        act(cx, theme, "Send my order", "send", || async {
            let order = app_data_path("order.bin");
            std::fs::write(&order, vec![7_u8; 200_000])?;
            let mut send = Transfer::upload("order", format!("{SERVER}/order"), order);
            // It buys something: once, or the app asks the server.
            send.what = What::Upload { from: app_data_path("order.bin"), method: "POST" };
            transfers::start(&send)?;
            Ok("on its way".to_owned())
        });
        act(cx, theme, "Send my film", "film", || async {
            let film = app_data_path("film.bin");
            std::fs::write(&film, vec![7_u8; 20_000_000])?;
            transfers::start(&Transfer::upload("film", format!("{SERVER}/film"), film))?;
            Ok("on its way".to_owned())
        });
        act(cx, theme, "Seventy reminders", "seventy", || async {
            for number in 0..70 {
                let one = Notification::new(format!("n-{number}"), "Reminder", number.to_string()).when(Trigger::After(86_400 + number));
                if let Err(why) = push::schedule(&one).await {
                    return Ok(format!("{number} wait, and then {}", why.message()));
                }
            }
            Ok("all of them wait".to_owned())
        });
        act(cx, theme, "Token for a server", "token", || async {
            let token = push::device_token().await?;
            Ok(format!("a token of {:?}", token.service))
        });
        button(cx, "My sign-in has run out", ButtonVariant::Secondary, theme).test_id("expired").on_tap(move || {
            let _ = kv().set(SIGNED_IN, &false);
            router.refresh_gate();
        });
        button(cx, "Sign out", ButtonVariant::Secondary, theme).test_id("sign_out").on_tap(leave);
        button(cx, "Take everything back", ButtonVariant::Secondary, theme).test_id("clear").on_tap(|| {
            if let Err(why) = push::cancel_all() {
                heard::note(format!("taken back: {}", why.message()));
            }
            push::set_badge(0);
            heard::clear();
        });
        cx.reactive_text(move || {
            let lines = lines.get();
            if lines.is_empty() { "Nothing was heard yet.".to_owned() } else { lines.join("\n") }
        })
        .text_style(TextStyle::caption(theme))
        .test_id("heard");
    });
}

/// A button that asks the system for something and notes how it ended.
fn act<F>(cx: &mut UiContext<'_>, theme: Theme, label: &'static str, name: &'static str, ask: fn() -> F)
where
    F: Future<Output = Result<String, Failure>> + 'static,
{
    let asking = cx.use_state(false);
    button(cx, label, ButtonVariant::Primary, theme).test_id(name).on_tap(move || asking.set(true));
    // The question belongs to a child of its own, and ends with the screen. It is over once it is answered: iOS has the
    // tree built again when the app is left, for its pictures in light and dark, and would ask a second time.
    cx.keyed(ContainerKind::VStack, move || if asking.get() { vec![()] } else { vec![] }, move |cx, (): &()| {
        cx.spawn(async move {
            let end = ask().await;
            heard::note(format!("{name}: {}", end.unwrap_or_else(|failure| format!("{failure:?}"))));
            asking.set(false);
        });
        cx.view(|_| {})
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tap waits behind the sign-in and leads to the order after it. The phones hand the link of a
    /// notification to the router in this call.
    #[test]
    fn a_tapped_order_opens_after_the_sign_in() {
        let mut rt = Runtime::new();
        let mut router = None;
        rt.build(|cx| {
            router = Some(build(cx));
        });
        let router = router.unwrap();
        router.gate(|| false, Screen::SignIn);
        rt.enter(|| router.handle_deep_link("notifications://orders/42"));
        assert_eq!(router.current(), Screen::SignIn);
        router.gate(|| true, Screen::SignIn);
        assert_eq!(router.current(), Screen::Order(42));
    }

    /// What was asked once is not asked again when the tree is built again, as it is when an iPhone app is left.
    #[test]
    fn a_question_is_asked_once_for_each_tap() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static ASKED: AtomicU32 = AtomicU32::new(0);
        let mut rt = Runtime::new();
        rt.build(|cx| {
            cx.screen(|cx| {
                let theme = Preset::Shadcn.resolve(cx);
                act(cx, theme, "Ask", "ask", || async {
                    ASKED.fetch_add(1, Ordering::SeqCst);
                    Ok("answered".to_owned())
                });
            });
        });
        rt.flush_mutations();
        let ask = rt.nodes().find(|(_, node)| node.test_id.as_deref() == Some("ask")).map(|(id, _)| id).unwrap();
        let before = rt.nodes().count();
        for times in 1..=2 {
            rt.tap(ask);
            for _ in 0..3 {
                rt.flush_mutations();
            }
            assert_eq!(ASKED.load(Ordering::SeqCst), times);
            assert_eq!((rt.nodes().count(), rt.live_tasks()), (before, 0), "the child that asked is gone, so nothing asks again");
        }
    }

    #[test]
    fn every_screen_has_its_link() {
        for screen in [Screen::Home, Screen::Order(7)] {
            assert_eq!(Screen::parse_deep_link(&screen.route_id()), Some(screen));
        }
        assert_eq!(Screen::parse_deep_link("notifications://orders/../home"), None);
    }
}
