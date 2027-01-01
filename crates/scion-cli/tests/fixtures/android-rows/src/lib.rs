//! A page for each thing about Android's own controls that can only be judged on a device. What a touch did is written on the
//! page, so that it can be followed from outside.

use std::sync::Mutex;

use scion::prelude::*;
use scion::social::{Lightbox, MediaTile, media_collage_with_lightbox, media_lightbox};
use scion::scion_ui::kit::popover::dropdown_menu;
use scion::sdk::{audio, filesystem};

/// The sound that plays. It is the process's, as the players are: a page that is built anew still knows it.
static SOUND: Mutex<Option<audio::SoundId>> = Mutex::new(None);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Home,
    Overlays,
    Keyboards,
    Secrets,
    Search,
    Controls,
    Sound,
}

impl Page {
    const ALL: [Self; 7] =
        [Self::Home, Self::Overlays, Self::Keyboards, Self::Secrets, Self::Search, Self::Controls, Self::Sound];
}

impl Route for Page {
    fn route_id(&self) -> String {
        format!("{self:?}")
    }

    fn from_route_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|page| page.route_id() == id)
    }
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let router = Router::create_with_tabs(cx, vec![Page::Home]);
        RouterHost::new(router).mount(cx, move |cx, page| {
            let theme = if cx.viewport().dark_mode { Theme::dark() } else { Theme::light() };
            let page = page.clone();
            match page {
                Page::Home => home(cx, router, theme),
                Page::Overlays => overlays(cx, theme),
                Page::Keyboards => keyboards(cx, theme),
                Page::Secrets => secrets(cx, theme),
                Page::Search => search(cx, theme),
                Page::Controls => controls(cx, theme),
                Page::Sound => sound(cx, theme),
            }
        });
    });
}

fn paper(cx: &mut UiContext<'_>, name: &'static str, theme: Theme, content: impl FnOnce(&mut UiContext<'_>)) {
    cx.screen(move |cx| {
        cx.scroll_view(ScrollAxis::Vertical, move |cx| {
            cx.vstack(move |cx| {
                cx.text(format!("Page {name}")).font_size(22.0).font_weight(700).text_color(theme.ink);
                content(cx);
            })
            .gap(12.0)
            .padding(Theme::inset(16.0))
            .width(Dimension::Percent(100.0));
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .avoid_keyboard(KeyboardBehavior::PadBottom)
    .background(theme.surface);
}

fn action(cx: &mut UiContext<'_>, id: &'static str, label: impl Into<String>, theme: Theme, on: impl Fn() + 'static) -> NodeId {
    cx.button(label)
        .test_id(id)
        .min_height(48.0)
        .text_color(theme.accent)
        .background(theme.chip_bg)
        .corner_radius(12.0)
        .width(Dimension::Percent(100.0))
        .on_tap(on)
        .id()
}

fn says(cx: &mut UiContext<'_>, id: &'static str, theme: Theme, text: impl Fn() -> String + 'static) {
    cx.reactive_text(text).test_id(id).font_size(15.0).text_color(theme.ink);
}

fn home(cx: &mut UiContext<'_>, router: Router<Page>, theme: Theme) {
    paper(cx, "Home", theme, move |cx| {
        for (id, page) in [
            ("go.overlays", Page::Overlays),
            ("go.keyboards", Page::Keyboards),
            ("go.secrets", Page::Secrets),
            ("go.search", Page::Search),
            ("go.controls", Page::Controls),
            ("go.sound", Page::Sound),
        ] {
            let label = page.route_id();
            action(cx, id, label, theme, move || router.push(page.clone()));
        }
    });
}

/// One of each thing that Scion draws over a page, on a page that is not the first. What is open is written beneath them.
fn overlays(cx: &mut UiContext<'_>, theme: Theme) {
    let open: [Signal<bool>; 6] = std::array::from_fn(|_| cx.create_signal(false));
    let [sheet, over_sheet, menu, dialog, asks, modal] = open;
    let tiles = [MediaTile::new(0x2E86_ABFF, "photo", "A lake"), MediaTile::new(0xE457_2EFF, "heart", "A heart")];
    let photo = Lightbox::new(cx, tiles.len());
    let for_page = tiles.clone();
    paper(cx, "Overlays", theme, move |cx| {
        says(cx, "open", theme, move || {
            let names = ["sheet", "over-sheet", "menu", "dialog", "asks", "modal"];
            let mut shown: Vec<&str> = names.iter().zip(open).filter(|(_, open)| open.get()).map(|(name, _)| *name).collect();
            if photo.is_open() {
                shown.push("photo");
            }
            format!("open: {}", if shown.is_empty() { "nothing".into() } else { shown.join(" ") })
        });
        action(cx, "open.sheet", "Sheet", theme, move || sheet.set(true));
        let anchor = action(cx, "open.menu", "Menu", theme, move || menu.set(true));
        dropdown_menu(cx, menu, anchor, &[MenuItem::new("Edit"), MenuItem::new("Share")], theme, |_| {});
        action(cx, "open.dialog", "Dialog", theme, move || dialog.set(true));
        action(cx, "open.asks", "Dialog that wants an answer", theme, move || asks.set(true));
        action(cx, "open.modal", "Modal", theme, move || modal.set(true));
        media_collage_with_lightbox(cx, &for_page, photo, 0, theme);
    });
    BottomSheet::new(theme).title("A sheet").mount(cx, sheet, move |cx| {
        action(cx, "open.over", "A dialog over it", theme, move || over_sheet.set(true));
    });
    AlertDialog::new("A dialog", "A tap outside closes it.", theme).mount(cx, dialog, || {});
    AlertDialog::new("Over the sheet", "Back closes this one first.", theme).mount(cx, over_sheet, || {});
    AlertDialog::new("Answer me", "Nothing but the button closes this.", theme)
        .dismiss_on_backdrop(false)
        .mount(cx, asks, || {});
    Modal::new(theme).dismissible(false).mount(cx, modal, move |cx| {
        cx.text("A modal that a tap outside leaves open").text_color(theme.ink);
    });
    media_lightbox(cx, photo, &tiles, theme);
}

fn field(cx: &mut UiContext<'_>, id: &'static str, text: Signal<String>, ask: impl FnOnce(NodeBuilder<'_>) -> NodeBuilder<'_>) {
    ask(cx.text_input(text).test_id(id).a11y_label(id).placeholder(id)).height(48.0).width(Dimension::Percent(100.0));
}

/// Without a background, so that a line of the theme's would show.
fn keyboards(cx: &mut UiContext<'_>, theme: Theme) {
    paper(cx, "Keyboards", theme, |cx| {
        let text: [Signal<String>; 8] = std::array::from_fn(|_| cx.create_signal(String::new()));
        field(cx, "kb.text", text[0], |f| f);
        field(cx, "kb.email", text[1], |f| f.keyboard(Keyboard::Email));
        field(cx, "kb.number", text[2], |f| f.keyboard(Keyboard::Number));
        field(cx, "kb.decimal", text[3], |f| f.keyboard(Keyboard::Decimal));
        field(cx, "kb.phone", text[4], |f| f.keyboard(Keyboard::Phone));
        field(cx, "kb.url", text[5], |f| f.keyboard(Keyboard::Url));
        field(cx, "kb.name", text[6], |f| f.content_type(TextContent::Name));
        // Formatted by the app: the keyboard has digits alone, and the spaces have to stay.
        text[7].set("4111 1111 1111 1111".into());
        field(cx, "kb.card", text[7], |f| f.content_type(TextContent::CardNumber));
    });
}

/// A field of each kind of secret, and one that is none, by which the search for them shows that it can find anything.
fn secrets(cx: &mut UiContext<'_>, theme: Theme) {
    paper(cx, "Secrets", theme, |cx| {
        // A line each: a signal has the line that makes it for a name, and what one line makes for many is not kept.
        let plain = cx.use_state(String::new());
        let password = cx.use_state(String::new());
        let code = cx.use_state(String::new());
        let private = cx.use_state(String::new());
        let search = cx.use_state(String::new());
        let text = [plain, password, code, private, search];
        let shown = cx.create_signal(false);
        field(cx, "s.plain", text[0], |f| f);
        field(cx, "s.password", text[1], |f| {
            f.font_family("scion:secure").content_type(TextContent::Password).reactive(move |patch| {
                let font_family = (!shown.get()).then(|| "scion:secure".to_string());
                patch.set_text_style(scion::scion_core::ResolvedTextStyle { font_family, ..Default::default() });
            })
        });
        action(cx, "s.eye", "Show the password", theme, move || shown.update(|on| *on = !*on));
        field(cx, "s.code", text[2], |f| f.content_type(TextContent::OneTimeCode));
        field(cx, "s.private", text[3], |f| f.private());
        cx.text_input(text[4])
            .tag(scion::scion_core::native::SEARCH)
            .test_id("s.search")
            .a11y_label("s.search")
            .height(48.0)
            .width(Dimension::Percent(100.0))
            .private();
        says(cx, "s.length", theme, move || format!("lengths: {}", text.map(|t| t.get().len().to_string()).join(" ")));
    });
}

fn search(cx: &mut UiContext<'_>, theme: Theme) {
    paper(cx, "Search", theme, move |cx| {
        let (find, sent) = (cx.create_signal(String::new()), cx.create_signal(0u32));
        SearchBar::new("Search trips", theme).mount_native(cx, find, || {});
        says(cx, "find", theme, move || format!("find: [{}] sent {}", find.get(), sent.get()));
        let kyoto = cx.create_signal("Kyoto".to_string());
        cx.text_input(kyoto)
            .tag(scion::scion_core::native::SEARCH)
            .test_id("search.sent")
            .a11y_label("Search with a handler")
            .text_color(theme.ink)
            .height(56.0)
            .width(Dimension::Percent(100.0))
            .on_submit(move || sent.update(|n| *n += 1));
    });
}

fn controls(cx: &mut UiContext<'_>, theme: Theme) {
    paper(cx, "Controls", theme, move |cx| {
        for height in [4.0, 8.0, 16.0] {
            cx.progress_bar(ProgressValue::Determinate(0.3))
                .test_id(format!("bar.{height}"))
                .a11y_label(format!("A bar {height} points high"))
                .text_color(theme.accent)
                .background(theme.chip_bg)
                .corner_radius(height / 2.0)
                .height(height)
                .width(Dimension::Percent(100.0));
        }
        let level = cx.create_signal(30.0f32);
        cx.slider(level, 0.0..=100.0).a11y_label("Level").width(Dimension::Percent(100.0));
        let class = cx.create_signal(1usize);
        native_select_picker(cx, "Class", &["Economy", "Premium", "Business"], class, theme);
        let day = cx.create_signal(CalendarDate { year: 2027, month: 1, day: 13 });
        let all = CalendarDate { year: 2027, month: 1, day: 1 }..=CalendarDate { year: 2027, month: 1, day: 31 };
        native_calendar_picker(cx, "Day", day, all, theme);
    });
}

/// Two seconds of a tone as a WAV file, which every Android plays.
fn tone() -> Result<std::path::PathBuf, String> {
    const RATE: u32 = 8000;
    let samples: Vec<u8> = (0..RATE * 2)
        .flat_map(|i| (((i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 8000.0) as i16).to_le_bytes())
        .collect();
    let length = samples.len() as u32;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + length).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend(length.to_le_bytes());
    wav.extend(samples);
    let path = filesystem::cache_dir().join("tone.wav");
    std::fs::write(&path, wav).map_err(|e| e.to_string())?;
    Ok(path)
}

fn sound(cx: &mut UiContext<'_>, theme: Theme) {
    paper(cx, "Sound", theme, move |cx| {
        let said = cx.create_signal(format!("sound kept: {}", SOUND.lock().is_ok_and(|sound| sound.is_some())));
        says(cx, "said", theme, move || said.get());
        action(cx, "play", "Play", theme, move || {
            let played = tone().and_then(|path| audio::play(path, true, 1.0).map_err(|e| e.to_string()));
            said.set(format!("play: {played:?}"));
            if let (Ok(id), Ok(mut sound)) = (played, SOUND.lock()) {
                *sound = Some(id);
            }
        });
        action(cx, "stop", "Stop", theme, move || {
            if let Some(id) = SOUND.lock().ok().and_then(|mut sound| sound.take()) {
                audio::stop(id);
                said.set("stopped".into());
            }
        });
        action(cx, "record", "Record", theme, move || {
            let path = filesystem::cache_dir().join("voice.m4a");
            said.set(format!("record: {:?}", audio::start_recording(path)));
        });
        action(cx, "ask", "Is it recording?", theme, move || said.set(format!("recording: {}", audio::is_recording())));
    });
}

#[cfg(target_os = "android")]
scion::android_entry!(build_app);
