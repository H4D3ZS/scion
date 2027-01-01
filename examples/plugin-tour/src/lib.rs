//! `plugin-tour` — the plugins of the catalogue whose native half is written, one section for each, with what its calls
//! answered. `examples/plugin-probe` has the first of them, `device-power`, by itself.
//!
//! Their crates are in `.scion/plugins/`, as `scion plugin add` wrote them, so what runs here is what an app gets.
//! What needs nobody runs by itself when the screen opens. What asks a person has a button. Every answer is one line,
//! on the screen and in the log: the plugin, the call, and in which of the six states it ended.
//! `docs/evidence/framework-10/native-adapters.md` has what they said.

#![deny(unsafe_code)]

use std::path::PathBuf;

use scion::prelude::*;
use scion_plugin_app_tracking::AppTrackingPlugin;
use scion_plugin_apple_fm::AppleFmPlugin;
use scion_plugin_apple_mapkit::AppleMapkitPlugin;
use scion_plugin_calendar::CalendarPlugin;
use scion_plugin_contacts::ContactsPlugin;
use scion_plugin_image_editor::ImageEditorPlugin;
use scion_plugin_passkeys::PasskeysPlugin;
use scion_plugin_pdf_kit::PdfKitPlugin;
use scion_plugin_rating_prompt::RatingPromptPlugin;
use scion_plugin_secure_storage::{PluginError, SecureStoragePlugin};
use scion_plugin_text_to_speech::TextToSpeechPlugin;
use scion_plugin_vision_ocr::{NativeFailure, VisionOcrPlugin, json};

/// A picture with three lines of text, and a document of two pages.
const RECEIPT: &[u8] = include_bytes!("samples/receipt.png");
const MANUAL: &[u8] = include_bytes!("samples/manual.pdf");

type Answer = Result<String, NativeFailure>;

/// Has the two tables of each plugin compared when the app starts.
pub fn on_launch() {
    AppTrackingPlugin::declare();
    AppleFmPlugin::declare();
    AppleMapkitPlugin::declare();
    CalendarPlugin::declare();
    ContactsPlugin::declare();
    ImageEditorPlugin::declare();
    PasskeysPlugin::declare();
    PdfKitPlugin::declare();
    RatingPromptPlugin::declare();
    SecureStoragePlugin::declare();
    TextToSpeechPlugin::declare();
    VisionOcrPlugin::declare();
}

/// Writes a sample where the native half can read it.
fn sample(name: &str, bytes: &[u8]) -> String {
    let path: PathBuf = std::env::temp_dir().join(name);
    // Without the file the call fails and says so.
    let _ = std::fs::write(&path, bytes);
    path.display().to_string()
}

/// A line in the system's log. Android throws away what a process prints, and an app of safe Rust has no other way in
/// than the `log` command that is on every device.
fn say(line: &str) {
    #[cfg(target_os = "android")]
    let _ = std::process::Command::new("/system/bin/log").args(["-t", "PluginTour", line]).status();
    #[cfg(not(target_os = "android"))]
    println!("{line}");
}

/// What one plugin said, on the screen.
#[derive(Clone, Copy)]
struct Said(Signal<String>);

impl Said {
    fn line(self, plugin: &str, call: &str, answer: Answer) {
        self.text(plugin, call, &answer.map_or_else(|failure| failure.text(), |value| format!("passed {value}")));
    }

    fn text(self, plugin: &str, call: &str, line: &str) {
        say(&format!("{plugin}.{call}: {line}"));
        self.0.update(|all| {
            if !all.is_empty() {
                all.push('\n');
            }
            all.push_str(&format!("{call}: {line}"));
        });
    }
}

fn section(cx: &mut UiContext<'_>, plugin: &'static str) -> Said {
    let said = Said(cx.use_state(String::new()));
    cx.text(plugin).font_size(20.0).id();
    cx.reactive_text(move || said.0.get()).test_id(format!("tour.{plugin}")).id();
    said
}

fn button(cx: &mut UiContext<'_>, label: &str, id: &'static str, asked: Signal<u32>) {
    cx.button(label).test_id(format!("tour.{id}")).min_height(48.0).on_tap(move || asked.update(|n| *n += 1)).id();
}

/// Runs `work` each time a button counts `asked` up.
fn when_asked<F>(cx: &mut UiContext<'_>, asked: Signal<u32>, work: impl Fn() -> F + 'static)
where
    F: Future<Output = ()> + 'static,
{
    cx.keyed(ContainerKind::VStack, move || (1..=asked.get()).last().into_iter().collect::<Vec<u32>>(), move |cx, _: &u32| {
        cx.spawn(work());
        cx.view(|_| {})
    });
}

/// The app's root, under the name `scion verify` looks for.
pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.scroll_view(ScrollAxis::Vertical, |cx| {
                cx.vstack(|cx| {
                    text_to_speech(cx);
                    vision_ocr(cx);
                    pdf_kit(cx);
                    image_editor(cx);
                    apple_mapkit(cx);
                    apple_fm(cx);
                    app_tracking(cx);
                    contacts(cx);
                    calendar(cx);
                    passkeys(cx);
                    rating_prompt(cx);
                    secure_storage(cx);
                })
                .padding(Insets { top: 16.0, bottom: 16.0, left: 16.0, right: 16.0 })
                .gap(12.0)
                .id();
            })
            .flex_grow(1.0)
            .id();
        })
        .id();
    });
}

/// The plugin, or its failure as the only line of its section.
fn linked<P>(said: Said, name: &str, plugin: Result<P, NativeFailure>) -> Option<P> {
    plugin.map_err(|failure| said.line(name, "linked", Err(failure))).ok()
}

fn text_to_speech(cx: &mut UiContext<'_>) {
    const NAME: &str = "text-to-speech";
    let said = section(cx, NAME);
    let Some(plugin) = linked(said, NAME, TextToSpeechPlugin::linked()) else { return };
    let heard = plugin.clone();
    cx.spawn(async move {
        let mut events = heard.watch_speech();
        while let Some(event) = events.next().await {
            let is_end = event.as_ref().map_or(true, |event| event.event == "stopped");
            said.line(NAME, "watch_speech", event.map(|event| format!("{} start={:?} length={:?}", event.event, event.start, event.length)));
            if is_end {
                break;
            }
        }
    });
    cx.spawn(async move {
        said.line(NAME, "voices", plugin.voices(Some("en")).await.map(|found| format!("{} in English", found.voices.len())));
        said.line(NAME, "speak", plugin.speak("One, two.", Some("en-US"), None, None).await.map(|end| format!("finished={}", end.finished)));
        said.line(NAME, "speak (a voice that is not there)", plugin.speak("One", Some("xx-XX"), None, None).await.map(|end| format!("finished={}", end.finished)));
        // Asked for in this order, and the second cuts the first short.
        let long = plugin.speak("This sentence is stopped long before it comes to its end.", Some("en-US"), None, None);
        said.line(NAME, "stop", plugin.stop().await.map(|()| "asked".to_string()));
        said.line(NAME, "speak (stopped)", long.await.map(|end| format!("finished={}", end.finished)));
    });
}

fn vision_ocr(cx: &mut UiContext<'_>) {
    const NAME: &str = "vision-ocr";
    let said = section(cx, NAME);
    let Some(plugin) = linked(said, NAME, VisionOcrPlugin::linked()) else { return };
    cx.spawn(async move {
        said.line(NAME, "supported_languages", plugin.supported_languages().await.map(|found| format!("{} languages", found.languages.len())));
        let page = plugin.recognize_text(&sample("receipt.png", RECEIPT), &["en-US"]).await;
        said.line(NAME, "recognize_text", page.map(|page| format!("{} lines: {}", page.lines.len(), page.text.replace('\n', " | "))));
        said.line(NAME, "recognize_text (no file)", plugin.recognize_text("/nowhere.png", &[]).await.map(|page| page.text));
    });
}

fn pdf_kit(cx: &mut UiContext<'_>) {
    const NAME: &str = "pdf-kit";
    let said = section(cx, NAME);
    let Some(plugin) = linked(said, NAME, PdfKitPlugin::linked()) else { return };
    let path = sample("manual.pdf", MANUAL);
    // The view is told to go to another page once it is there, and says when it has.
    let page = cx.use_state(0);
    match plugin.document_view() {
        Ok(slot) => {
            let at = path.clone();
            let params = move |page: i32| json!({ "path": at, "page": page }).to_string();
            cx.platform_view_with(slot, params(0)).test_id("tour.pdf").height(240.0).reactive(move |patch| patch.set_platform_params(params(page.get()))).id();
        }
        Err(failure) => said.line(NAME, "document view", Err(failure)),
    }
    let turned = plugin.clone();
    cx.spawn(async move {
        let mut events = turned.watch_document();
        while let Some(event) = events.next().await {
            let is_last = event.as_ref().map_or(true, |event| event.page == 1);
            said.line(NAME, "watch_document", event.map(|event| format!("page {} of {}", event.page, event.pages)));
            if is_last {
                break;
            }
        }
    });
    cx.spawn(async move {
        said.line(NAME, "page_count", plugin.page_count(&path).await.map(|found| found.pages.to_string()));
        said.line(NAME, "page_text", plugin.page_text(&path, 1).await.map(|page| page.text.trim().to_string()));
        let drawn = plugin.render_page(&path, 0, 306).await;
        if let (Ok(page), Ok(reader)) = (plugin.render_page(&path, 0, 1224).await, VisionOcrPlugin::linked()) {
            let seen = reader.recognize_text(&sample("page.png", &page.png), &["en-US"]).await;
            said.line(NAME, "render_page (what is on it)", seen.map(|seen| seen.text));
        }
        said.line(NAME, "render_page", drawn.map(|page| format!("{} x {}, png={}", page.width, page.height, page.png.starts_with(b"\x89PNG"))));
        page.set(1);
        said.line(NAME, "page_text (page 9)", plugin.page_text(&path, 9).await.map(|page| page.text));
    });
}

fn image_editor(cx: &mut UiContext<'_>) {
    const NAME: &str = "image-editor";
    let said = section(cx, NAME);
    let Some(plugin) = linked(said, NAME, ImageEditorPlugin::linked()) else { return };
    let original = sample("picture.png", RECEIPT);
    cx.spawn(async move {
        said.line(NAME, "crop", plugin.crop(&original, 40, 20, 300, 200).await.map(|made| format!("{} x {}", made.width, made.height)));
        said.line(NAME, "crop (outside)", plugin.crop(&original, 600, 0, 300, 200).await.map(|made| made.path));
        let small = plugin.resize(&original, 320, 200).await;
        let path = small.as_ref().map(|made| made.path.clone()).unwrap_or_default();
        said.line(NAME, "resize", small.map(|made| format!("{} x {}", made.width, made.height)));
        said.line(NAME, "rotate", plugin.rotate(&path, 1).await.map(|made| format!("{} x {}", made.width, made.height)));
        for filter in ["grayscale", "sepia", "invert", "brightness", "contrast", "vintage"] {
            let made = plugin.apply_filter(&path, filter, 0.8).await;
            said.line(NAME, &format!("apply_filter {filter}"), made.map(|made| format!("{} x {}", made.width, made.height)));
        }
    });
}

fn apple_mapkit(cx: &mut UiContext<'_>) {
    const NAME: &str = "apple-mapkit";
    let said = section(cx, NAME);
    let Some(plugin) = linked(said, NAME, AppleMapkitPlugin::linked()) else { return };
    match plugin.map_view() {
        Ok(slot) => {
            let marker = json!({ "id": "louvre", "title": "Louvre", "latitude": 48.8606, "longitude": 2.3376 });
            let params = json!({ "name": "paris", "latitude": 48.8606, "longitude": 2.3376, "span_meters": 3000, "markers": [marker] });
            cx.platform_view_with(slot, params.to_string()).test_id("tour.map").height(260.0).id();
        }
        Err(failure) => said.line(NAME, "map view", Err(failure)),
    }
    let moved = plugin.clone();
    cx.spawn(async move {
        let mut events = moved.watch_map();
        while let Some(event) = events.next().await {
            let is_drawn = event.as_ref().map_or(true, |event| event.event == "drawn");
            said.line(NAME, "watch_map", event.map(|event| format!("{} {} at {:.2}, {:.2}", event.map, event.event, event.latitude, event.longitude)));
            if is_drawn {
                break;
            }
        }
    });
    cx.spawn(async move {
        let found = plugin.search("museum", Some(48.8606), Some(2.3376)).await;
        said.line(NAME, "search", found.map(|found| format!("{} places, first {}", found.places.len(), found.places.first().map_or(json!(null), |place| place["name"].clone()))));
        let route = plugin.directions(48.8606, 2.3376, 48.8738, 2.2950, true).await;
        said.line(NAME, "directions", route.map(|route| format!("{:.0} m over {} points", route.meters, route.points.len())));
    });
}

fn apple_fm(cx: &mut UiContext<'_>) {
    const NAME: &str = "apple-fm";
    let said = section(cx, NAME);
    let Some(plugin) = linked(said, NAME, AppleFmPlugin::linked()) else { return };
    cx.spawn(async move {
        let state = plugin.availability().await;
        said.line(NAME, "availability", state.map(|state| format!("available={} reason={:?}", state.available, state.reason)));
        said.line(NAME, "respond", plugin.respond("Answer with the word yes.", None).await.map(|answer| answer.text));
    });
}

fn app_tracking(cx: &mut UiContext<'_>) {
    const NAME: &str = "app-tracking";
    let said = section(cx, NAME);
    let Some(plugin) = linked(said, NAME, AppTrackingPlugin::linked()) else { return };
    let asked = cx.use_state(0);
    button(cx, "Ask to track", "ask-tracking", asked);
    let ask = plugin.clone();
    when_asked(cx, asked, move || {
        let ask = ask.clone();
        async move { said.line(NAME, "request_tracking", ask.request_tracking().await.map(|access| format!("{access:?}"))) }
    });
    cx.spawn(async move {
        said.line(NAME, "tracking_access", plugin.tracking_access().await.map(|access| format!("{access:?}")));
        said.line(NAME, "advertising_id", plugin.advertising_id().await.map(|found| format!("is there: {}", found.id.is_some())));
    });
}

fn contacts(cx: &mut UiContext<'_>) {
    const NAME: &str = "contacts";
    let said = section(cx, NAME);
    let Some(plugin) = linked(said, NAME, ContactsPlugin::linked()) else { return };
    let (asked, picked) = (cx.use_state(0), cx.use_state(0));
    button(cx, "Ask for the contacts", "ask-contacts", asked);
    button(cx, "Pick a contact", "pick-contact", picked);
    let (ask, pick) = (plugin.clone(), plugin.clone());
    when_asked(cx, asked, move || {
        let ask = ask.clone();
        async move { said.line(NAME, "request_contacts", ask.request_contacts().await.map(|access| format!("{access:?}"))) }
    });
    when_asked(cx, picked, move || {
        let pick = pick.clone();
        async move { said.line(NAME, "pick_contact", pick.pick_contact().await.map(|found| found.contact["given"].to_string())) }
    });
    cx.spawn(async move {
        said.line(NAME, "contacts_access", plugin.contacts_access().await.map(|access| format!("{access:?}")));
        let made = plugin.create_contact("Scion", "Probe", Some("+1 555 0100"), Some("probe@example.com")).await;
        let id = made.as_ref().map(|made| made.id.clone()).ok();
        said.line(NAME, "create_contact", made.map(|made| format!("has an id: {}", !made.id.is_empty())));
        let found = plugin.search_contacts("Scion").await;
        said.line(NAME, "search_contacts", found.map(|found| format!("{:?}", found.contacts.iter().map(|it| format!("{} {} {}", it["given"], it["family"], it["phones"])).collect::<Vec<_>>())));
        said.line(NAME, "list_contacts", plugin.list_contacts(3).await.map(|found| format!("{} of them", found.contacts.len())));
        if let Some(id) = id {
            said.line(NAME, "delete_contact", plugin.delete_contact(&id).await.map(|()| "gone".to_string()));
            said.line(NAME, "delete_contact (again)", plugin.delete_contact(&id).await.map(|()| "gone".to_string()));
        }
        said.line(NAME, "delete_contact (no id)", plugin.delete_contact("nobody").await.map(|()| "gone".to_string()));
    });
}

fn calendar(cx: &mut UiContext<'_>) {
    const NAME: &str = "calendar";
    /// 1 January 2030, and an hour later.
    const FROM: i64 = 1_893_456_000_000;
    const TO: i64 = FROM + 3_600_000;
    let said = section(cx, NAME);
    let Some(plugin) = linked(said, NAME, CalendarPlugin::linked()) else { return };
    let asked = cx.use_state(0);
    button(cx, "Ask for the calendar", "ask-calendar", asked);
    let ask = plugin.clone();
    when_asked(cx, asked, move || {
        let ask = ask.clone();
        async move { said.line(NAME, "request_calendar", ask.request_calendar().await.map(|access| format!("{access:?}"))) }
    });
    cx.spawn(async move {
        said.line(NAME, "calendar_access", plugin.calendar_access().await.map(|access| format!("{access:?}")));
        let made = plugin.create_event("Scion probe", FROM, TO, Some("Here"), None).await;
        let id = made.as_ref().map(|made| made.id.clone()).ok();
        said.line(NAME, "create_event", made.map(|made| format!("has an id: {}", !made.id.is_empty())));
        let found = plugin.list_events(FROM - 1000, TO + 1000).await;
        said.line(NAME, "list_events", found.map(|found| format!("{:?}", found.events.iter().map(|it| format!("{} {} {}", it["title"], it["starts_ms"], it["place"])).collect::<Vec<_>>())));
        if let Some(id) = id {
            said.line(NAME, "delete_event", plugin.delete_event(&id).await.map(|()| "gone".to_string()));
            said.line(NAME, "delete_event (again)", plugin.delete_event(&id).await.map(|()| "gone".to_string()));
        }
        said.line(NAME, "delete_event (no id)", plugin.delete_event("nothing").await.map(|()| "gone".to_string()));
        said.line(NAME, "create_event (backwards)", plugin.create_event("Scion probe", TO, FROM, None, None).await.map(|made| made.id));
        // `scripts/android-plugins.sh` puts one there that repeats. No other is touched.
        let weekly = plugin.list_events(FROM - 1000, TO + 1000).await.ok().and_then(|found| found.events.into_iter().find(|it| it["title"] == "Scion weekly"));
        if let Some(id) = weekly.and_then(|it| it["id"].as_str().map(str::to_string)) {
            said.line(NAME, "delete_event (repeats)", plugin.delete_event(&id).await.map(|()| "gone".to_string()));
        }
    });
}

fn passkeys(cx: &mut UiContext<'_>) {
    const NAME: &str = "passkeys";
    let said = section(cx, NAME);
    let Some(plugin) = linked(said, NAME, PasskeysPlugin::linked()) else { return };
    let asked = cx.use_state(0);
    button(cx, "Sign in with a passkey", "ask-passkey", asked);
    when_asked(cx, asked, move || {
        let plugin = plugin.clone();
        async move {
            let bad = plugin.authenticate(&json!({ "rpId": "example.com" })).await;
            said.line(NAME, "authenticate (no challenge)", bad.map(|found| found.credential.to_string()));
            // Nobody's server knows this app, so the most that can come back is the system's refusal.
            let options = json!({ "rpId": "example.com", "challenge": "c2VydmVyIGNoYWxsZW5nZQ" });
            said.line(NAME, "authenticate", plugin.authenticate(&options).await.map(|found| found.credential["type"].to_string()));
        }
    });
}

fn rating_prompt(cx: &mut UiContext<'_>) {
    const NAME: &str = "rating-prompt";
    let said = section(cx, NAME);
    let Some(plugin) = linked(said, NAME, RatingPromptPlugin::linked()) else { return };
    let asked = cx.use_state(0);
    button(cx, "Ask for a rating", "ask-rating", asked);
    let ask = plugin.clone();
    when_asked(cx, asked, move || {
        let ask = ask.clone();
        async move { said.line(NAME, "request_review", ask.request_review().await.map(|()| "asked".to_string())) }
    });
    cx.spawn(async move { said.line(NAME, "open_store_page (no number)", plugin.open_store_page("x").await.map(|()| "opened".to_string())) });
}

/// The one whose native half every app has. What is written here is read at the next start: a build without a vault keeps it in
/// memory, which would pass everything else.
fn secure_storage(cx: &mut UiContext<'_>) {
    const NAME: &str = "secure-storage";
    const KEPT: &str = "tour.kept";
    /// `a secret of the tour`, as the plugin takes it.
    const SECRET: &str = "YSBzZWNyZXQgb2YgdGhlIHRvdXI=";
    let said = section(cx, NAME);
    let plugin = match SecureStoragePlugin::linked() {
        Ok(plugin) => plugin,
        Err(error) => return said.text(NAME, "linked", &error.text()),
    };
    // Its calls block. These few are short; an app with more of them makes them off this thread.
    cx.spawn(async move {
        let read = |key: &str| plugin.get(&json!({ "key": key })).map(|found| match found["value_base64"].as_str() {
            None => "nothing".to_string(),
            Some(SECRET) => "the secret".to_string(),
            Some(_) => "something else".to_string(),
        });
        let line = |call: &str, answer: Result<String, PluginError>| {
            said.text(NAME, call, &answer.map_or_else(|error| format!("failed: {}", error.text()), |value| format!("passed {value}")));
        };
        line("get (from the last start)", read(KEPT));
        line("set", plugin.set(&json!({ "key": KEPT, "value_base64": SECRET })).map(|_| "written".to_string()));
        line("get", read(KEPT));
        line("set (another)", plugin.set(&json!({ "key": "tour.gone", "value_base64": SECRET })).map(|_| "written".to_string()));
        line("delete", plugin.delete(&json!({ "key": "tour.gone" })).map(|_| "gone".to_string()));
        line("get (deleted)", read("tour.gone"));
        line("set (no base64)", plugin.set(&json!({ "key": "tour.gone", "value_base64": "?" })).map(|_| "written".to_string()));
    });
}

scion::android_entry!(build_app, launch = on_launch);

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, PoisonError};

    /// Both tests open the whole app, and what it stores is one for the process.
    static ONE_APP: Mutex<()> = Mutex::new(());

    /// On a desktop there is no native half: each section says so in its one line, and nothing is asked.
    #[test]
    fn without_a_native_half_each_section_says_that_it_is_blocked() {
        let _alone = ONE_APP.lock().unwrap_or_else(PoisonError::into_inner);
        let mut rt = Runtime::new();
        build_app(&mut rt);
        rt.flush_mutations();
        let lines: Vec<String> = rt.nodes().filter_map(|(_, node)| node.text.clone()).filter(|text| text.starts_with("linked: ")).collect();
        assert_eq!(lines.len(), 11, "{lines:?}");
        assert!(lines.iter().all(|line| line.starts_with("linked: blocked (")), "{lines:?}");
    }

    /// Here it is memory, and the second start is a second runtime.
    #[test]
    fn what_is_stored_is_there_at_the_next_start() {
        let _alone = ONE_APP.lock().unwrap_or_else(PoisonError::into_inner);
        SecureStoragePlugin::linked().unwrap().delete(&json!({ "key": "tour.kept" })).unwrap();
        let start = || {
            let mut rt = Runtime::new();
            build_app(&mut rt);
            rt.flush_mutations();
            rt.flush_mutations();
            rt.nodes().filter_map(|(_, node)| node.text.clone()).find(|text| text.starts_with("get (from the last start)")).expect("the section")
        };
        let wrong = "set (no base64): failed: ";
        let (first, second) = (start(), start());
        assert!(first.starts_with("get (from the last start): passed nothing\nset: passed written\nget: passed the secret\n"), "{first}");
        assert!(first.contains("\ndelete: passed gone\nget (deleted): passed nothing\n") && first.contains(wrong), "{first}");
        assert!(second.starts_with("get (from the last start): passed the secret\n"), "{second}");
    }
}
