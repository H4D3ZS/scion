//! What can only be judged on a device about leaving the app and coming back: that what is typed is there again, that the app is
//! built again without harm, and that a sign-out takes the last person's files and sounds along. Everything is written on the
//! page, so that it can be followed from outside.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use scion::prelude::*;
use scion::scion_core::region::{region, today};
use scion::sdk::{audio, filesystem, photos};

/// How often this process has built the app. A new process begins with 1.
static BUILT: AtomicU32 = AtomicU32::new(0);
/// What the last sign-out left, and what the picker answered: both come when the page that asked may be another one.
static SAID: Mutex<String> = Mutex::new(String::new());

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Form,
    Files,
}

impl Route for Page {
    fn route_id(&self) -> String {
        format!("{self:?}")
    }

    fn from_route_id(id: &str) -> Option<Self> {
        [Self::Form, Self::Files].into_iter().find(|page| page.route_id() == id)
    }
}

fn say(what: impl Into<String>) {
    if let Ok(mut said) = SAID.lock() {
        *said = what.into();
    }
}

pub fn build_app(rt: &mut Runtime) {
    let is_again = rt.is_restyling();
    let built = BUILT.fetch_add(1, Ordering::Relaxed) + 1;
    rt.build(|cx| {
        // As an app does that brings its data up to the new day: nobody has changed it, and the builder counts it up.
        let revision = cx.use_state(0_u32);
        cx.restores(revision);
        if is_again {
            revision.update(|n| *n += 1);
        }
        let router = Router::create_with_tabs(cx, vec![Page::Form]);
        RouterHost::new(router).mount(cx, move |cx, page| {
            let theme = if cx.viewport().dark_mode { Theme::dark() } else { Theme::light() };
            match page {
                Page::Form => form(cx, router, theme, built, revision),
                Page::Files => files(cx, theme),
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

fn action(cx: &mut UiContext<'_>, id: &'static str, label: impl Into<String>, theme: Theme, on: impl Fn() + 'static) {
    cx.button(label)
        .test_id(id)
        .min_height(48.0)
        .text_color(theme.accent)
        .background(theme.chip_bg)
        .corner_radius(12.0)
        .width(Dimension::Percent(100.0))
        .on_tap(on);
}

fn says(cx: &mut UiContext<'_>, id: &'static str, theme: Theme, text: impl Fn() -> String + 'static) {
    cx.reactive_text(text).test_id(id).font_size(15.0).text_color(theme.ink);
}

/// A draft, a number, and a day that starts from today. `built` says whether this is another process, and `counted` whether the
/// builder could change what it had made.
fn form(cx: &mut UiContext<'_>, router: Router<Page>, theme: Theme, built: u32, revision: Signal<u32>) {
    let note = Field::plain(cx, "");
    let number = Field::new(cx, "", vec![Rule::number("A number, please")]);
    let day = cx.create_signal(today());
    cx.restores_over(day);
    let afresh = cx.started_afresh();
    paper(cx, "Form", theme, move |cx| {
        says(cx, "built", theme, move || format!("built {built}, counted {}, afresh {afresh}", revision.get()));
        says(cx, "today", theme, move || format!("today {}, chosen {}", region().write_date(today()), region().write_date(day.get())));
        note.mount(cx, "Note", "", theme);
        number.mount(cx, "Number", "", theme);
        says(cx, "read", theme, move || format!("the number is {:?}", number.number()));
        action(cx, "day", "A day earlier", theme, move || day.update(|day| *day = day.add_days(-1)));
        action(cx, "go.files", "Files", theme, move || router.push(Page::Files));
    });
}

/// How many files are in `folder` of the cache, in every folder of it.
fn count(folder: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(folder) else { return 0 };
    entries.flatten().map(|entry| if entry.path().is_dir() { count(&entry.path()) } else { 1 }).sum()
}

fn files(cx: &mut UiContext<'_>, theme: Theme) {
    let look = || {
        let cache = filesystem::cache_dir();
        let said = SAID.lock().map(|said| said.clone()).unwrap_or_default();
        format!("loaded {}, taken {}. {said}", count(&cache.join("scion-images")), count(&cache.join("scion-taken")))
    };
    let seen = cx.create_signal(look());
    paper(cx, "Files", theme, move |cx| {
        says(cx, "seen", theme, move || seen.get());
        action(cx, "look", "Look again", theme, move || seen.set(look()));
        action(cx, "pick", "Pick a photo", theme, || {
            photos::pick(photos::PhotoPickerOptions::default(), Box::new(|answer| say(match answer {
                Ok(items) => format!("picked {}", items.len()),
                Err(error) => format!("the picker said {error}"),
            })));
        });
        action(cx, "play", "Play a sound", theme, || {
            say(match tone().and_then(|path| audio::play(path, true, 1.0).map_err(|error| error.to_string())) {
                Ok(_) => "it plays".to_owned(),
                Err(error) => error,
            });
        });
        action(cx, "sign.out", "Sign out", theme, || {
            let left: Vec<String> = signed_out().left.iter().map(|left| format!("{}: {}", left.what, left.why.message())).collect();
            say(if left.is_empty() { "signed out, nothing is left".to_owned() } else { format!("still there: {}", left.join("; ")) });
        });
        cx.image(ImageSource::Url("https://rust-lang.org/static/images/rust-social-wide.jpg".into()))
            .a11y_label("A picture that was loaded")
            .width(Dimension::Percent(100.0))
            .height(Dimension::Px(160.0));
    });
}

/// Two seconds of one tone.
fn tone() -> Result<std::path::PathBuf, String> {
    const RATE: u32 = 8000;
    let samples: Vec<u8> = (0..RATE * 2)
        .flat_map(|i| (((i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 2000.0) as i16).to_le_bytes())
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
    std::fs::write(&path, wav).map_err(|error| error.to_string())?;
    Ok(path)
}

#[cfg(target_os = "android")]
scion::android_entry!(build_app);

#[cfg(test)]
mod tests {
    use super::*;

    /// What the emulator is asked, as far as a computer can answer it: typed, dark, and everything is there.
    #[test]
    fn the_form_outlives_being_built_again() {
        let mut rt = Runtime::new();
        build_app(&mut rt);
        rt.flush_mutations();
        let field = rt.nodes().find(|(_, node)| node.kind == WidgetKind::TextInput).map(|(id, _)| id).expect("the note");
        assert!(rt.enter_text(field, "dear Ada"));
        rt.set_viewport(Viewport { dark_mode: true, ..rt.viewport() });
        let mut next = rt.successor();
        build_app(&mut next);
        next.flush_mutations();
        let texts: Vec<String> = next.nodes().filter_map(|(_, node)| node.text.clone()).collect();
        assert!(texts.iter().any(|text| text == "dear Ada"), "{texts:?}");
        assert!(texts.iter().any(|text| text.contains("counted 1")), "{texts:?}");
    }
}
