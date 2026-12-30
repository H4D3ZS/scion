//! The pieces this application builds out of the framework: a plate, a hero, a place card, a
//! facts strip, a save control, and the handle every screen is given.
//!
//! Nothing here reimplements a Scion component. Each one is an arrangement of them with this
//! application's data in it.

use std::rc::Rc;

use scion::prelude::*;
use scion::storage::StorageFault;

use crate::data::{
    Attraction, Budget, City, Country, Interest, PlaceKind, PlaceRef, Region, Season, interest_mask, interests_of,
};
use crate::domain::discovery::Filter;
use crate::format::{days, initials, money, temperature};
use crate::media::{alt_text, plate_url};
use crate::routes::Route;
use crate::screens::discover::{mask_of, picked};
use crate::store::Store;

/// Everything a screen needs, in one `Copy` handle.
#[derive(Clone, Copy)]
pub struct App {
    /// The data.
    pub store: Store,
    /// Where the application is, and how to go somewhere else.
    pub router: Router<Route>,
    /// Colours, type and spacing, already resolved for the appearance in force.
    pub theme: Theme,
    /// Where a confirmation goes.
    pub toasts: ToastQueue,
    /// What discovery is narrowed to.
    pub filter: Signal<Rc<Filter>>,
    /// What is in the search box.
    pub query: Signal<String>,
    /// The two cities the comparison screen is holding.
    pub compare: Signal<(u32, u32)>,
    /// Which list a place is being filed into, if the sheet is open.
    pub filing: Signal<Option<PlaceRef>>,
}

/// A place as two numbers, for saved state.
#[must_use]
pub const fn place_as_pair((kind, id): (PlaceKind, u32)) -> (u8, u32) {
    let kind = match kind {
        PlaceKind::Country => 0,
        PlaceKind::City => 1,
        PlaceKind::Attraction => 2,
    };
    (kind, id)
}

/// The place [`place_as_pair`] made `pair` of.
#[must_use]
pub const fn place_from_pair((kind, id): (u8, u32)) -> Option<(PlaceKind, u32)> {
    match kind {
        0 => Some((PlaceKind::Country, id)),
        1 => Some((PlaceKind::City, id)),
        2 => Some((PlaceKind::Attraction, id)),
        _ => None,
    }
}

/// `filter` as [`filter_from_text`] reads it: which of each list is chosen, and the days.
#[must_use]
pub fn filter_as_text(filter: &Filter) -> String {
    let lists = (mask_of(&Region::ALL, &filter.regions), mask_of(&Season::ALL, &filter.seasons));
    let more = (mask_of(&Budget::ALL, &filter.budgets), interest_mask(&filter.interests));
    ((lists, more), filter.min_days).save()
}

/// The filter that was saved as `text`.
#[must_use]
pub fn filter_from_text(text: &str) -> Option<Filter> {
    let (((regions, seasons), (budgets, interests)), min_days) = Restore::restore(text)?;
    Some(Filter {
        regions: picked(&Region::ALL, regions),
        seasons: picked(&Season::ALL, seasons),
        budgets: picked(&Budget::ALL, budgets),
        interests: interests_of(interests),
        min_days,
    })
}

impl App {
    /// The currency every figure is written in, read once per build.
    #[must_use]
    pub fn currency(&self) -> String {
        self.store.currency()
    }

    /// Reads the filter without cloning the whole thing.
    pub fn with_filter<R>(&self, read: impl FnOnce(&Filter) -> R) -> R {
        self.filter.with(|f| read(f))
    }

    /// Changes the filter.
    pub fn set_filter(&self, filter: Filter) {
        self.filter.set(Rc::new(filter));
    }

    /// Says what a change did, once it has been made.
    ///
    /// A change is in memory whether or not the disk took it, so only this can tell the traveller
    /// which: when the save failed, it says that instead of `message`. A save that was *set aside* at
    /// launch is not such a failure — the ones after it work — and stays in the alerts.
    pub fn confirm(&self, kind: StatusKind, message: impl Into<String>) {
        match self.store.storage_fault() {
            Some(StorageFault::SetAside { .. }) | None => self.toasts.show(kind, message),
            Some(fault) => {
                self.toasts.show(StatusKind::Danger, fault.title());
            }
        }
    }

    /// Opens whatever kind of place this is.
    pub fn open(&self, place: PlaceRef) {
        self.router.push(match place.kind {
            PlaceKind::Country => Route::Country(place.id),
            PlaceKind::City => Route::City(place.id),
            PlaceKind::Attraction => Route::Attraction(place.id),
        });
    }
}

/// `(the dark hero media fades into, the ink that reads on it)`.
///
/// A plate is a photograph as far as the application is concerned, so the ink over it cannot come
/// from the theme: it has to read in light **and** dark, over sky and over rock. One fixed pair
/// does that, and the headless contrast audit checks it at every viewport in both appearances.
#[must_use]
pub const fn on_media() -> (u32, u32) {
    (0x0B12_20FF, 0xF8FA_FCFF)
}

/// The plate of a place, as a native image over a stage fill.
///
/// The fill is what is seen while the file is being decoded off the main thread, and on a guest
/// with no filesystem it is all there is; the fade in is the image pipeline's.
pub fn plate<'a>(cx: &'a mut UiContext<'_>, seed: u32, place: &str, theme: Theme) -> NodeBuilder<'a> {
    cx.image(ImageSource::Url(plate_url(seed)))
        .content_mode(ContentMode::Cover)
        .a11y_label(alt_text(place))
        .background(theme.stage)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0))
}

/// An edge-to-edge hero: the plate, a fade into the dark the caption sits on, and the caption.
///
/// `height` is the whole stage. The caption band is opaque, and the strip above it fades into it,
/// so the image appears to dissolve into the words rather than having a box dropped on top.
pub fn hero<'a>(
    cx: &'a mut UiContext<'_>,
    seed: u32,
    place: &str,
    height: f32,
    theme: Theme,
    caption: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    let (dark, _) = on_media();
    let name = place.to_string();
    cx.zstack(move |cx| {
        plate(cx, seed, &name, theme);
        cx.vstack(move |cx| {
            // The fade. Decorative only: nothing is read on it, so it carries no fill of its own.
            cx.view(|_| {})
                .width(Dimension::Percent(100.0))
                .height(Dimension::Px(96.0))
                .gradient(Gradient::linear(90.0, [dark & 0xFFFF_FF00, dark]))
                .a11y_hidden(true);
            cx.vstack(caption)
                .gap(theme.xs)
                .padding(Theme::inset_vh(theme.m, theme.l))
                .width(Dimension::Percent(100.0))
                .background(dark);
        })
        .width(Dimension::Percent(100.0))
        .align_self(Align::End)
        .justify_content(Justify::End);
    })
    .width(Dimension::Percent(100.0))
    .height(Dimension::Px(height))
    .justify_content(Justify::End)
}

/// How high a stage has to be for its picture to be seen above the caption: `usual`, and more where large type makes the lines
/// of the caption more or higher. `meta` are the lines under the title.
#[must_use]
pub fn stage_height(cx: &UiContext<'_>, theme: Theme, usual: f32, title: &str, meta: &[&str]) -> f32 {
    let viewport = cx.viewport();
    let fit = Fit::of(viewport).within(viewport.usable_width().min(Fit::of(viewport).room() + 2.0 * theme.l) - 2.0 * theme.l);
    let words: f32 = meta.iter().map(|line| fit.height(line, TextStyle::body(theme).line_height(1.35), 3) + theme.xs).sum();
    let caption = fit.height("EYEBROW", TextStyle::caption(theme).weight(800), 1)
        + fit.height(title, TextStyle::display(theme).weight(800), 2)
        + words
        + 2.0 * theme.m;
    usual.max(caption + PICTURE)
}

/// What stays of the picture above a caption at least.
const PICTURE: f32 = 120.0;

/// How many plates a place's gallery holds.
pub const GALLERY_PLATES: usize = 6;

/// The plates of one place's gallery, spread across the set so neighbouring places do not share
/// a run of them.
#[must_use]
pub fn gallery_seeds(base: u32) -> Vec<u32> {
    (0..GALLERY_PLATES as u32).map(|i| base + i * 5).collect()
}

/// The eyebrow over a hero title: small, wide-tracked, upper case.
pub fn eyebrow(cx: &mut UiContext<'_>, text: impl Into<String>, theme: Theme) {
    let (_, ink) = on_media();
    cx.text(text.into().to_uppercase())
        .text_style(TextStyle::caption(theme).weight(800).color(ink).letter_spacing(0.1))
        .max_lines(1);
}

/// The headline of a hero, in the application's editorial serif.
pub fn hero_title(cx: &mut UiContext<'_>, text: impl Into<String>, theme: Theme) {
    let (_, ink) = on_media();
    cx.text(text.into())
        .text_style(TextStyle::display(theme).weight(800).color(ink).family("serif").letter_spacing(-0.02))
        .max_lines(2)
        .a11y_role(A11yRole::Header);
}

/// A line of supporting text on a hero.
pub fn hero_meta(cx: &mut UiContext<'_>, text: impl Into<String>, theme: Theme) {
    let (_, ink) = on_media();
    cx.text(text.into()).text_style(TextStyle::body(theme).color(ink).line_height(1.35)).max_lines(3);
}

/// The optional `(label, on_tap)` a section heading shows on its right.
pub type HeadingAction<'a> = (&'a str, Box<dyn Fn()>);

/// A heading over a group, with an optional action on the right.
pub fn section_heading(cx: &mut UiContext<'_>, title: &str, theme: Theme, action: Option<HeadingAction<'_>>) {
    let title = title.to_string();
    let has_action = action.is_some();
    cx.hstack(move |cx| {
        cx.text(title)
            .text_style(TextStyle::label(theme).weight(800).color(theme.ink_secondary).letter_spacing(0.08))
            .flex_grow(1.0);
        if let Some((label, on_tap)) = action {
            link_button(cx, label, theme).on_tap(on_tap);
        }
    })
    .flex_wrap(true)
    .align_items(Align::Center)
    // The 44 points of the action reach into the gaps, so the air around every heading is the same.
    .margin(Insets::symmetric(if has_action { -theme.s } else { 0.0 }, 0.0))
    .width(Dimension::Percent(100.0));
}

/// An editorial section title: the serif line that heads a block of an editorial page.
pub fn editorial_title(cx: &mut UiContext<'_>, title: impl Into<String>, theme: Theme) {
    cx.text(title.into())
        .text_style(TextStyle::title(theme).weight(800).family("serif").letter_spacing(-0.01))
        .a11y_role(A11yRole::Header);
}

/// A paragraph of the application's reading text.
pub fn prose(cx: &mut UiContext<'_>, text: impl Into<String>, theme: Theme) {
    cx.text(text.into())
        .text_style(TextStyle::body(theme).color(theme.ink_secondary).line_height(1.5))
        .width(Dimension::Percent(100.0));
}

/// The bookmark control: 44pt, named, and reactive, so tapping it on one screen shows on another.
pub fn save_toggle<'a>(cx: &'a mut UiContext<'_>, app: App, place: PlaceRef) -> NodeBuilder<'a> {
    let (theme, store) = (app.theme, app.store);
    let (name, _, _) = store.describe(place);
    let saved_name = format!("Save {name}");
    cx.zstack(move |cx| {
        Icon::system("bookmark", 18.0, theme.ink).mount(cx).a11y_hidden(true).reactive(move |patch| {
            let on = store.is_saved(place);
            patch.set_image(
                ImageSource::Asset(format!(
                    "{}{}",
                    scion::scion_ui::icon::SYSTEM_SYMBOL_PREFIX,
                    if on { "bookmark.fill" } else { "bookmark" }
                )),
                ContentMode::Contain,
            );
            patch.set_text_color(if on { theme.accent } else { theme.ink });
        });
    })
    .width(Dimension::Px(theme.min_hit))
    .height(Dimension::Px(theme.min_hit))
    .justify_content(Justify::Center)
    .align_items(Align::Center)
    .corner_radius(theme.min_hit / 2.0)
    .background(theme.surface_elevated)
    .a11y_label(saved_name)
    .a11y_role(A11yRole::Button)
    .reactive(move |patch| patch.set_a11y_state(A11yState::selected(store.is_saved(place))))
    .haptic(HapticStyle::Light)
    .interactive_press()
    .on_tap(move || {
        let now = store.toggle_saved(place);
        app.confirm(
            if now { StatusKind::Success } else { StatusKind::Info },
            if now { format!("{name} saved") } else { format!("{name} removed") },
        );
    })
}

/// The hero key a place card registers, so the screen it opens can fly in from it.
#[must_use]
pub fn card_key(place: PlaceRef) -> String {
    format!("travel:card:{:?}:{}", place.kind, place.id)
}

/// The hero key a detail screen's own stage registers.
#[must_use]
pub fn stage_key(place: PlaceRef) -> String {
    format!("travel:stage:{:?}:{}", place.kind, place.id)
}

/// An editorial card for any place: its plate, its name, what it is, and a bookmark.
///
/// The stage registers a hero key, so opening the card flies its media into the detail screen's
/// own stage rather than cutting to it.
pub fn place_card(
    cx: &mut UiContext<'_>,
    app: App,
    place: PlaceRef,
    footer: impl FnOnce(&mut UiContext<'_>),
) {
    let (theme, store) = (app.theme, app.store);
    let (name, what, seed) = store.describe(place);
    let (title, label) = (name.clone(), format!("{name}, {what}"));
    let key = card_key(place);
    let stage = stage_key(place);
    MediaCard::new(theme)
        .aspect_ratio(3.0 / 2.0)
        .mount(
            cx,
            move |cx| {
                plate(cx, seed, &name, theme).hero(key);
            },
            move |cx| {
                save_toggle(cx, app, place).margin(Theme::inset(theme.xs));
            },
            move |cx| {
                cx.text(title).text_style(TextStyle::title(theme).weight(700).family("serif")).max_lines(2);
                cx.text(what).text_style(TextStyle::caption(theme).color(theme.ink_secondary)).max_lines(1);
                footer(cx);
            },
        )
        .a11y_label(label)
        .a11y_role(A11yRole::Button)
        .interactive_press()
        .on_tap(move || {
            scion::scion_ui::hero::morph(&card_key(place), &stage);
            app.open(place);
        });
}

/// A card for a city, with the line a city card says: its country, how long it is worth, and
/// what a day there costs.
pub fn city_card(cx: &mut UiContext<'_>, app: App, city: &City) {
    let theme = app.theme;
    let currency = app.currency();
    let line = format!("{} \u{b7} {}/day", days(city.ideal_days), money(city.day_cost, &currency));
    place_card(cx, app, PlaceRef::new(PlaceKind::City, city.id), move |cx| {
        cx.text(line)
            .text_style(TextStyle::caption(theme).weight(600).color(theme.ink_secondary))
            .max_lines(1);
    });
}

/// A narrow card for a horizontal rail: the same card, pinned to a slide width.
pub fn rail_card(cx: &mut UiContext<'_>, app: App, city: &City, width: f32) {
    let theme = app.theme;
    cx.vstack(|cx| city_card(cx, app, city))
        .width(Dimension::Px(width))
        .min_width(Dimension::Px(width))
        .flex_shrink(0.0)
        .gap(theme.s);
}

/// How wide and how high the cards of a rail are: `usual` points, and as much more as the longest word of a name needs.
/// Under the 3:2 picture stand the name, what it is, and the line below that.
#[must_use]
pub fn rail_size<'a>(viewport: Viewport, theme: Theme, usual: f32, names: impl Iterator<Item = &'a str>) -> (f32, f32) {
    let fit = Fit::of(viewport);
    let title = TextStyle::title(theme).weight(700);
    let word = names.map(|name| fit.word(name, title)).fold(0.0, f32::max);
    let width = (word + 2.0 * theme.l).clamp(usual, usual.max(viewport.usable_width() - theme.s));
    // A name may take two lines, and does so at large type.
    let lines = if viewport.font_scale > 1.2 { 140.0 } else { 108.0 };
    (width, width * 2.0 / 3.0 + lines * viewport.font_scale)
}

/// One cell of a facts strip: a symbol, what it is, and what it says.
pub fn fact(cx: &mut UiContext<'_>, symbol: &str, label: &str, value: &str, theme: Theme) {
    let (symbol, label, value) = (symbol.to_string(), label.to_string(), value.to_string());
    let spoken = format!("{label}: {value}");
    // One figure, however many parts: "1h 30m" without its end is another time.
    let value = value.replace(' ', "\u{a0}");
    cx.vstack(move |cx| {
        Icon::system(symbol, 18.0, theme.accent).mount(cx).a11y_hidden(true);
        cx.text(value).text_style(TextStyle::body(theme).weight(700)).max_lines(1);
        cx.text(label)
            .text_style(TextStyle::caption(theme).color(theme.ink_secondary).letter_spacing(0.04))
            .max_lines(2);
    })
    .gap(theme.xs)
    .flex_grow(1.0)
    .min_width(Dimension::Px(0.0))
    .padding(Theme::inset_vh(theme.m, theme.s))
    .a11y_group()
    .a11y_label(spoken);
}

/// A row of what a place is good for, as quiet pills.
pub fn interest_row(cx: &mut UiContext<'_>, interests: &[Interest], theme: Theme) {
    let interests = interests.to_vec();
    cx.hstack(move |cx| {
        for interest in interests {
            cx.hstack(move |cx| {
                Icon::system(interest.symbol(), 13.0, theme.chip_ink).mount(cx).a11y_hidden(true);
                cx.text(interest.label().to_string())
                    .text_style(TextStyle::caption(theme).weight(700).color(theme.chip_ink))
                    .max_lines(1);
            })
            .gap(4.0)
            .align_items(Align::Center)
            .padding(Theme::inset_vh(6.0, theme.s))
            .corner_radius(theme.radius_pill)
            .background(theme.chip_bg)
            .a11y_group()
            .a11y_label(format!("Good for {}", interest.label().to_lowercase()));
        }
    })
    .gap(theme.xs)
    .flex_wrap(true)
    .width(Dimension::Percent(100.0));
}

/// What the traveller is after: a chip per interest, and the rule that at least one is picked.
///
/// The introduction and the profile sheet both ask, and both hold to the rule by putting
/// [`Self::answered`] in their form.
#[derive(Clone, Copy)]
pub struct InterestPicker {
    /// The chips are a field too, so one `form.submit()` decides the whole screen and the message
    /// lands under the chips rather than in a toast that has gone by the time you look.
    pub answered: Field,
    picked: Signal<u32>,
}

impl InterestPicker {
    /// A picker with `already` picked.
    #[must_use]
    pub fn new(cx: &UiContext<'_>, already: &[Interest]) -> Self {
        let picker = Self {
            answered: Field::new(
                cx,
                if already.is_empty() { "" } else { "some" },
                vec![Rule::required("Pick at least one thing you are after")],
            ),
            picked: cx.create_signal(interest_mask(already)),
        };
        cx.restores(picker.picked);
        picker
    }

    /// What is picked, in the order it is offered.
    #[must_use]
    pub fn interests(self) -> Vec<Interest> {
        interests_of(self.picked.get())
    }

    /// The chips, and what is wrong with them.
    pub fn mount(self, cx: &mut UiContext<'_>, theme: Theme) {
        let Self { answered, picked } = self;
        cx.hstack(move |cx| {
            for (bit, interest) in Interest::ALL.iter().enumerate() {
                let flag = 1u32 << bit;
                let label = interest.label();
                chip(cx, label, false, theme)
                    .a11y_label(label)
                    .reactive(move |patch| {
                        let on = picked.get() & flag != 0;
                        let (bg, ink) = chip_colors(theme, on);
                        patch.set_background_color(bg);
                        patch.set_text_color(ink);
                        patch.set_a11y_state(A11yState::selected(on));
                    })
                    .on_tap(move || {
                        picked.update(|m| *m ^= flag);
                        // The field follows the chips, so leaving the screen half-answered
                        // still shows the message against them.
                        answered.reset(if picked.get_untracked() == 0 { "" } else { "some" });
                    });
            }
        })
        .gap(theme.xs)
        .flex_wrap(true)
        .width(Dimension::Percent(100.0));
        cx.reactive_text(move || answered.error().unwrap_or_default())
            .text_style(TextStyle::caption(theme).color(theme.danger))
            .reactive(move |patch| patch.set_hidden(answered.error().is_none()));
    }
}

/// The traveller's circle.
pub fn traveller_badge(cx: &mut UiContext<'_>, name: &str, size: f32, theme: Theme) {
    avatar(cx, initials(name), size, theme);
}

/// The loading state a premium application shows: the shape of the content, shimmering, rather
/// than a spinner over nothing.
pub fn loading_cards(cx: &mut UiContext<'_>, count: usize, theme: Theme) {
    cx.vstack(move |cx| {
        for _ in 0..count {
            cx.vstack(move |cx| {
                skeleton(cx, Dimension::Percent(100.0), 180.0, theme);
                skeleton(cx, Dimension::Percent(60.0), 20.0, theme);
                skeleton(cx, Dimension::Percent(35.0), 14.0, theme);
            })
            .gap(theme.s)
            .width(Dimension::Percent(100.0));
        }
    })
    .gap(theme.l)
    .width(Dimension::Percent(100.0))
    .a11y_label("Loading places")
    .a11y_group();
}

/// A screen with nothing on it yet, and the thing to do about it.
pub fn nothing_here(
    cx: &mut UiContext<'_>,
    symbol: &str,
    title: &str,
    body: &str,
    theme: Theme,
    action: Option<HeadingAction<'_>>,
) {
    let (symbol, title, body) = (symbol.to_string(), title.to_string(), body.to_string());
    empty_state(cx, symbol, title, body, theme, move |cx| {
        if let Some((label, on_tap)) = action {
            button(cx, label, ButtonVariant::Primary, theme)
                .width(Dimension::Percent(100.0))
                .max_width(Dimension::Px(260.0))
                .on_tap(on_tap);
        }
    });
}

/// The line a country card says under its name.
#[must_use]
pub fn country_line(country: &Country) -> String {
    format!(
        "{} \u{b7} best in {} \u{b7} {}",
        country.region.label(),
        country.season.label().to_lowercase(),
        country.budget.label().to_lowercase()
    )
}

/// The line a city row says: how warm it is, how long it is worth, what a day costs.
#[must_use]
pub fn city_line(city: &City, currency: &str, units: crate::data::Units) -> String {
    format!(
        "{} \u{b7} {} \u{b7} {}/day",
        temperature(city.warmth, units),
        days(city.ideal_days),
        money(city.day_cost, currency)
    )
}

/// The line an attraction row says: what it is, how long to allow, what it costs.
#[must_use]
pub fn attraction_line(attraction: &Attraction, currency: &str) -> String {
    format!(
        "{} \u{b7} {} \u{b7} {}",
        attraction.kind,
        crate::format::duration(attraction.minutes),
        crate::format::entry_price(attraction.price, currency)
    )
}
