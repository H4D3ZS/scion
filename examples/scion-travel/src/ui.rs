//! The pieces this application builds out of the framework: a picture with words on it, a poster, a row with a small
//! picture, a facts strip, a save control, and the handle every screen is given.
//!
//! Nothing here reimplements a Scion component. Each one is an arrangement of them with this
//! application's data in it.

use std::rc::Rc;

use scion::motion::reduced_motion;
use scion::prelude::*;
use scion::storage::StorageFault;

use crate::data::{
    Attraction, Budget, City, Country, Interest, PlaceKind, PlaceRef, Region, Season, interest_mask, interests_of,
};
use crate::domain::discovery::Filter;
use crate::format::{days, initials, money, temperature};
use crate::media::{self, Picture};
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
    /// The picture that was touched to open a page, until the page has taken it up.
    pub flight: Signal<Option<String>>,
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

    /// Says so if the last change is not on the disk. For a change that shows itself, such as a switch.
    pub fn warn_if_unsaved(&self) {
        if let Some(fault) = self.store.storage_fault().filter(|fault| !matches!(fault, StorageFault::SetAside { .. })) {
            self.toasts.show(StatusKind::Danger, fault.title());
        }
    }

    /// Says what was taken away, with a button that brings it back for a few seconds. When the save failed it says that.
    pub fn can_undo(&self, message: impl Into<String>, undo: impl Fn() + 'static) {
        match self.store.storage_fault() {
            Some(StorageFault::SetAside { .. }) | None => {
                self.toasts.show_with_action(StatusKind::Info, message, 6_000, "Undo", undo);
            }
            Some(fault) => {
                self.toasts.show(StatusKind::Danger, fault.title());
            }
        }
    }

    /// The page of a place, whatever kind it is.
    #[must_use]
    pub const fn route_of(place: PlaceRef) -> Route {
        match place.kind {
            PlaceKind::Country => Route::Country(place.id),
            PlaceKind::City => Route::City(place.id),
            PlaceKind::Attraction => Route::Attraction(place.id),
        }
    }
}

/// The colours, the type and the corners of the application, for one appearance: paper and warm ink in light, a dark room in
/// dark. Pictures bring the colour, so the page brings none.
#[must_use]
pub fn theme_for(dark: bool) -> Theme {
    let preset = Preset::Warm.theme(dark);
    let colours = if dark {
        Theme {
            surface: 0x100E_0DFF,
            surface_elevated: 0x1E1B_19FF,
            stage: 0x2A26_23FF,
            chip_bg: 0x2C28_25FF,
            hairline: 0x332E_2AFF,
            ..preset
        }
    } else {
        Theme { surface: 0xF9F6_F2FF, chip_bg: 0xEFE9_E1FF, hairline: 0xE8E1_D8FF, ..preset }
    };
    Theme { title: 27.0, body: 16.0, meta: 14.0, caption: 12.5, radius_card: 22.0, shadow: 0, ..colours }
}

/// The ink that reads on the dark tone of every picture.
pub const ON_MEDIA: u32 = 0xFFFF_FFFF;

/// A group of things that belong together: a lighter sheet on the page, without an outline and without a shadow.
pub fn card<'a>(cx: &'a mut UiContext<'_>, theme: Theme, content: impl FnOnce(&mut UiContext<'_>)) -> NodeBuilder<'a> {
    scion::prelude::card(cx, theme, content).border(0.0, theme.transparent)
}

/// Builds `content` again each time the atlas changes, and only that: the page around it keeps its bar and how far it is
/// scrolled.
pub fn live<'a>(cx: &'a mut UiContext<'_>, app: App, content: impl Fn(&mut UiContext<'_>) + 'static) -> NodeBuilder<'a> {
    let gap = app.theme.m;
    let content = Rc::new(content);
    cx.dynamic(ContainerKind::VStack, move || app.store.revision(), move |cx, _| {
        let content = Rc::clone(&content);
        cx.vstack(move |cx| content(cx)).gap(gap).width(Dimension::Percent(100.0))
    })
    .width(Dimension::Percent(100.0))
}

/// `style`, which grows with the traveller's type until the longest word of `text` fills a line of `fit`, and stops there. Type
/// has no other limit in this application.
#[must_use]
pub fn fills(fit: Fit, style: TextStyle, text: &str) -> TextStyle {
    let longest = text.split_whitespace().max_by_key(|word| word.chars().count()).unwrap_or("");
    fixed_place(style, longest, fit.room())
}

/// A picture that fills what it is in. Its own dark tone is seen while the file is decoded away from the main thread; the
/// fade in is the image pipeline's.
pub fn photo<'a>(cx: &'a mut UiContext<'_>, picture: &'static Picture) -> NodeBuilder<'a> {
    cx.image(picture.source())
        .content_mode(ContentMode::Cover)
        .a11y_label(picture.shows)
        .background(picture.dark)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0))
}

/// A picture with words on it. Its lower part runs out into a dark tone of its own, and the words stand on that, so they are
/// legible on every picture and nothing looks like a box that was laid over it.
///
/// `caption` is given the height it needs, and the picture has what is left of `height`.
pub fn stage<'a>(
    cx: &'a mut UiContext<'_>,
    picture: &'static Picture,
    height: f32,
    theme: Theme,
    caption: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    let dark = picture.dark;
    cx.zstack(move |cx| {
        photo(cx, picture);
        let fade = (height * 0.36).clamp(56.0, 170.0).round();
        cx.zstack(move |cx| {
            // Three stops and not two: a straight run of alpha looks like a line where it begins. It goes on under the words for a
            // point, or a height that is no whole pixel leaves a line of the picture between the two.
            let clear = dark & 0xFFFF_FF00;
            cx.view(|_| {})
                .width(Dimension::Percent(100.0))
                .height(Dimension::Px(fade + 1.0))
                .align_self(Align::Start)
                .gradient(Gradient::with_stops(GradientShape::Linear { angle_deg: 90.0 }, [(clear, 0.0), (clear | 0x73, 0.5), (dark, 1.0)]))
                .a11y_hidden(true);
            cx.vstack(caption)
                .gap(2.0)
                .padding(Insets { top: 0.0, bottom: theme.l, left: theme.l, right: theme.l })
                .margin(Insets { top: fade, ..Insets::ZERO })
                .width(Dimension::Percent(100.0))
                .background(dark);
        })
        .width(Dimension::Percent(100.0))
        .align_self(Align::End);
    })
    .width(Dimension::Percent(100.0))
    .height(Dimension::Px(height))
    .justify_content(Justify::End)
}

/// How high a stage has to be for its picture to be seen above the caption: `usual`, and more where large type makes the lines
/// of the caption more or higher. `room` is the width of the caption, and `lines` are what it says with how.
#[must_use]
pub fn stage_height(viewport: Viewport, room: f32, usual: f32, lines: &[(&str, TextStyle, u16)]) -> f32 {
    let fit = Fit::of(viewport).within(room);
    let words: f32 = lines.iter().map(|(text, style, most)| fit.height(text, *style, *most) + 4.0).sum();
    // The words end 16 points over the edge, and over them the picture fades for 0.36 of the height, but for no more than 170.
    let held = words + 24.0;
    let least = if held / 0.64 < 472.0 { held / 0.64 } else { held + 170.0 };
    usual.max(words + usual * 0.42).max(least)
}

/// What says temperatures and prices, built again when the traveller has them in another unit.
pub fn in_units(cx: &mut UiContext<'_>, app: App, content: impl Fn(&mut UiContext<'_>) + 'static) {
    let content = Rc::new(content);
    cx.dynamic(ContainerKind::VStack, move || (app.store.units(), app.currency()), move |cx, _| {
        let content = Rc::clone(&content);
        cx.vstack(move |cx| content(cx)).gap(app.theme.m).width(Dimension::Percent(100.0))
    })
    .width(Dimension::Percent(100.0));
}

/// The small line over a title on a picture.
pub fn eyebrow(cx: &mut UiContext<'_>, text: impl Into<String>, theme: Theme) {
    cx.text(text.into()).text_style(eyebrow_style(theme)).max_lines(2);
}

/// How [`eyebrow`] is written.
#[must_use]
pub fn eyebrow_style(theme: Theme) -> TextStyle {
    TextStyle::label(theme).weight(600).color(ON_MEDIA)
}

/// The name of a place on its picture, in the application's editorial serif.
#[must_use]
pub fn headline_style(theme: Theme) -> TextStyle {
    TextStyle::display(theme).size(38.0).weight(700).color(ON_MEDIA).family("serif").letter_spacing(-0.02)
}

/// A line of supporting text on a picture.
#[must_use]
pub fn line_style(theme: Theme) -> TextStyle {
    TextStyle::body(theme).color(ON_MEDIA).line_height(1.35)
}

/// The caption of a hero: where, what, and why, the first in the smallest type.
pub fn hero_caption(cx: &mut UiContext<'_>, theme: Theme, over: String, title: String, line: String) {
    let fit = Fit::of(cx.viewport()).within(cx.viewport().usable_width() - 2.0 * theme.l);
    let style = fills(fit, headline_style(theme), &title);
    if !over.is_empty() {
        eyebrow(cx, over, theme);
    }
    cx.text(title).text_style(style).max_lines(3).a11y_role(A11yRole::Header);
    if !line.is_empty() {
        cx.text(line).text_style(line_style(theme)).max_lines(3);
    }
}

/// The height of the hero of a page about one place: more than half of a phone, because the picture is why people come.
#[must_use]
pub fn hero_height(viewport: Viewport, theme: Theme, over: &str, title: &str, line: &str) -> f32 {
    let usual = (viewport.height * 0.54).clamp(320.0, 560.0);
    let room = viewport.usable_width() - 2.0 * theme.l;
    stage_height(viewport, room, usual, &[(over, eyebrow_style(theme), 2), (title, headline_style(theme), 3), (line, line_style(theme), 3)])
}

/// The optional `(label, on_tap)` a section heading shows on its right.
pub type HeadingAction<'a> = (&'a str, Box<dyn Fn()>);

/// A heading over a group, with an optional action on the right.
pub fn section_heading(cx: &mut UiContext<'_>, title: &str, theme: Theme, action: Option<HeadingAction<'_>>) {
    let title = title.to_string();
    let has_action = action.is_some();
    let style = fills(Fit::of(cx.viewport()), TextStyle::title(theme).size(23.0).weight(700).family("serif"), &title);
    cx.hstack(move |cx| {
        cx.text(title).text_style(style).a11y_role(A11yRole::Header).flex_grow(1.0);
        if let Some((label, on_tap)) = action {
            link_button(cx, label, theme).on_tap(on_tap);
        }
    })
    .flex_wrap(true)
    .align_items(Align::Center)
    // More air above a heading than below it, so that it belongs to what follows. The 44 points of the action are part of it.
    .margin(Insets { top: if has_action { theme.s } else { theme.l }, bottom: if has_action { -theme.s } else { -theme.xs }, ..Insets::ZERO })
    .width(Dimension::Percent(100.0));
}

/// A paragraph of the application's reading text.
pub fn prose(cx: &mut UiContext<'_>, text: impl Into<String>, theme: Theme) {
    cx.text(text.into())
        .text_style(TextStyle::body(theme).color(theme.ink_secondary).line_height(1.5))
        .width(Dimension::Percent(100.0));
}

/// Saves a place, or takes it off again, and says which.
pub fn toggle_saved(app: App, place: PlaceRef) {
    let (name, _) = app.store.describe(place);
    let now = app.store.toggle_saved(place);
    app.confirm(
        if now { StatusKind::Success } else { StatusKind::Info },
        if now { format!("{name} saved") } else { format!("{name} removed") },
    );
}

/// The bookmark control on a picture: 44pt, named, and reactive, so tapping it on one screen shows on another.
pub fn save_toggle<'a>(cx: &'a mut UiContext<'_>, app: App, place: PlaceRef) -> NodeBuilder<'a> {
    let (theme, store) = (app.theme, app.store);
    let (name, _) = store.describe(place);
    cx.zstack(move |cx| {
        Icon::system("bookmark", 17.0, theme.ink).weight(600).mount(cx).a11y_hidden(true).reactive(move |patch| {
            let on = store.is_saved(place);
            let symbol = if on { "bookmark.fill" } else { "bookmark" };
            patch.set_image(
                ImageSource::Asset(format!("{}{symbol}", scion::scion_ui::icon::SYSTEM_SYMBOL_PREFIX)),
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
    .a11y_label(format!("Save {name}"))
    .a11y_role(A11yRole::Button)
    .reactive(move |patch| patch.set_a11y_state(A11yState::selected(store.is_saved(place))))
    .haptic(HapticStyle::Light)
    .interactive_press()
    .on_tap(move || toggle_saved(app, place))
}

/// What a place on this screen is called for a flight. The same place can be in two rails, so `spot` says which one.
#[must_use]
pub fn flight_key(spot: &str, place: PlaceRef) -> String {
    format!("travel:{spot}:{:?}:{}", place.kind, place.id)
}

/// Opens a place with its picture: the one that was touched grows into the head of the page. The page takes the flight up
/// ([`land`]) once it is there.
pub fn fly_to(app: App, from: String, place: PlaceRef) {
    let can_fly = scion::scion_ui::hero::node(&from).is_some() && !reduced_motion();
    app.flight.set(can_fly.then_some(from));
    let route = App::route_of(place);
    // The picture is the way in, so the page under it does not slide as well.
    app.router.push_animated(route, !can_fly);
}

/// Has the head of a page come from the picture that was touched, if one was.
pub fn land(app: App, stage: NodeId) {
    let Some(from) = app.flight.get_untracked() else { return };
    app.flight.set(None);
    if let Some(from) = scion::scion_ui::hero::node(&from) {
        scion::scion_ui::hero::morph_nodes(from, stage, scion::scion_ui::hero::HERO_SPRING);
    }
}

/// A place as a poster: its picture, its name and a line on it, and a bookmark. `spot` is where on the screen it stands.
///
/// Touching it opens the place. Pressing it long has the rest: save it, file it, see where it is.
pub fn poster(cx: &mut UiContext<'_>, app: App, spot: &str, place: PlaceRef, size: (f32, f32), line: String) {
    let (theme, store) = (app.theme, app.store);
    let (name, _) = store.describe(place);
    let (width, height) = size;
    let key = flight_key(spot, place);
    let spoken = format!("{name}, {line}");
    let menu = cx.create_signal(false);
    let title = poster_title(theme, cx.viewport(), &name, width);
    let title_key = key.clone();
    let anchor = cx
        .zstack(move |cx| {
            stage(cx, media::of_place(place), height, theme, move |cx| {
                cx.text(name).text_style(title).max_lines(2);
                cx.text(line).text_style(TextStyle::label(theme).weight(500).color(ON_MEDIA)).max_lines(2);
            })
            .corner_radius(theme.radius_card)
            .hero(title_key);
        })
        .width(Dimension::Px(width))
        .height(Dimension::Px(height))
        .flex_shrink(0.0)
        .corner_radius(theme.radius_card)
        .a11y_label(spoken)
        .a11y_role(A11yRole::Button)
        .interactive_press()
        .on_long_press(move || menu.set(true))
        .on_tap(move || fly_to(app, key.clone(), place))
        .id();
    place_menu(cx, app, menu, anchor, place);
}

/// How the name on a poster `width` points wide is written.
fn poster_title(theme: Theme, viewport: Viewport, name: &str, width: f32) -> TextStyle {
    let style = TextStyle::title(theme).size(24.0).weight(700).family("serif").color(ON_MEDIA).letter_spacing(-0.01);
    fills(Fit::of(viewport).within(width - 2.0 * theme.l), style, name)
}

/// What else can be done with a place, on a long press.
pub fn place_menu(cx: &mut UiContext<'_>, app: App, open: Signal<bool>, anchor: NodeId, place: PlaceRef) {
    let store = app.store;
    let (name, _) = store.describe(place);
    let mut items = vec![
        MenuItem::new("Save or remove").icon("bookmark"),
        MenuItem::new("Add to a list").icon("folder"),
    ];
    let city = match place.kind {
        PlaceKind::Country => None,
        PlaceKind::City => Some(place.id),
        PlaceKind::Attraction => store.attraction(place.id).map(|sight| sight.city),
    };
    if city.is_some() {
        items.push(MenuItem::new("Show on the map").icon("map").separated());
    }
    native_context_menu(cx, name, open, anchor, &items, app.theme, move |choice| match (choice, city) {
        (0, _) => toggle_saved(app, place),
        (1, _) => app.filing.set(Some(place)),
        (_, Some(city)) => app.router.present(Route::Map(city)),
        _ => {}
    });
}

/// The line on the poster of a city: how long it is worth, and what a day there costs.
#[must_use]
pub fn city_short(app: App, city: &City) -> String {
    format!("{}, {} a day", days(city.ideal_days), money(city.day_cost, &app.currency()))
}

/// How large the posters of a rail are: `usual`, and as much more as the longest word of a name and two lines under it need.
#[must_use]
pub fn poster_size<'a>(viewport: Viewport, theme: Theme, usual: (f32, f32), names: impl Iterator<Item = &'a str>) -> (f32, f32) {
    let fit = Fit::of(viewport);
    let title = TextStyle::title(theme).size(24.0).weight(700);
    let names: Vec<&str> = names.collect();
    let word = names.iter().map(|name| fit.word(name, title)).fold(0.0, f32::max);
    let width = (word + 2.0 * theme.l).clamp(usual.0, usual.0.max(fit.room() - theme.xl));
    let longest = names.iter().max_by_key(|name| name.chars().count()).copied().unwrap_or("");
    let line = ("3 days, $150 a day", TextStyle::label(theme), 2);
    (width, stage_height(viewport, width - 2.0 * theme.l, usual.1, &[(longest, title, 2), line]))
}

/// A sight as a row: its picture, what it is, and how long and how much.
pub fn sight_row(cx: &mut UiContext<'_>, app: App, spot: &str, sight: &Attraction) {
    let place = PlaceRef::new(PlaceKind::Attraction, sight.id);
    let line = attraction_line(sight, &app.currency());
    place_row(cx, app, spot, place, sight.tagline.clone(), Some(line));
}

/// Any place as a row with its picture at the start, and a chevron at the end. A long press has the rest.
pub fn place_row(cx: &mut UiContext<'_>, app: App, spot: &str, place: PlaceRef, line: String, more: Option<String>) {
    let (name, _) = app.store.describe(place);
    let key = flight_key(spot, place);
    let (picture_key, is_found) = (key.clone(), spot == "search");
    let spoken = format!("{name}, {line}");
    let menu = cx.create_signal(false);
    let anchor = thumb_row(cx, app, media::of_place(place), Some(picture_key), name, line, more)
        .a11y_group()
        .a11y_label(spoken)
        .a11y_role(A11yRole::Button)
        .interactive_press()
        .on_long_press(move || menu.set(true))
        .on_tap(move || {
            // Typing is not asking. Opening something that was found is.
            if is_found {
                app.store.remember_search(&app.query.get_untracked());
            }
            fly_to(app, key.clone(), place);
        })
        .id();
    place_menu(cx, app, menu, anchor, place);
}

/// A small picture, a name and up to two lines, and a chevron: what every list of places here is made of.
pub fn thumb_row<'a>(
    cx: &'a mut UiContext<'_>,
    app: App,
    picture: &'static Picture,
    key: Option<String>,
    name: String,
    line: String,
    more: Option<String>,
) -> NodeBuilder<'a> {
    let theme = app.theme;
    let fit = Fit::of(cx.viewport());
    // Where a word and the picture do not fit beside each other, the words go under it.
    let title = fills(fit, TextStyle::body(theme).weight(600), &name);
    let under = fills(fit, TextStyle::label(theme).weight(400).color(theme.ink_secondary), &line);
    let stacked = !fit.beside(theme.m, &[76.0, fit.word(&name, title).max(fit.word(&line, under)), 14.0]);
    cx.hstack(move |cx| {
        let shot = cx
            .zstack(move |cx| {
                photo(cx, picture).a11y_hidden(true);
            })
            .width(Dimension::Px(76.0))
            .height(Dimension::Px(76.0))
            .flex_shrink(0.0)
            .corner_radius(16.0)
            .background(picture.dark);
        if let Some(key) = key {
            shot.hero(key);
        }
        cx.vstack(move |cx| {
            cx.text(name).text_style(title).max_lines(2);
            cx.text(line).text_style(under).max_lines(2);
            if let Some(more) = more {
                cx.text(more).text_style(TextStyle::caption(theme).weight(600).color(theme.ink_secondary)).max_lines(2);
            }
        })
        .gap(2.0)
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
        if !stacked {
            Icon::system(chevron_forward(cx.viewport()), 13.0, theme.ink_secondary).mount(cx).a11y_hidden(true);
        }
    })
    .flex_wrap(stacked)
    .gap(theme.m)
    .align_items(Align::Center)
    .min_height(Dimension::Px(84.0))
    .width(Dimension::Percent(100.0))
}

/// One cell of a facts strip: a symbol, what it is, and what it says.
pub fn fact(cx: &mut UiContext<'_>, symbol: &str, label: &str, value: &str, theme: Theme) {
    let (symbol, label, value) = (symbol.to_string(), label.to_string(), value.to_string());
    let spoken = format!("{label}: {value}");
    // One figure, however many parts: "1h 30m" without its end is another time.
    let value = value.replace(' ', "\u{a0}");
    cx.vstack(move |cx| {
        Icon::system(symbol, 20.0, theme.accent).mount(cx).a11y_hidden(true);
        cx.text(value).text_style(TextStyle::body(theme).weight(700)).max_lines(1);
        cx.text(label).text_style(TextStyle::caption(theme).color(theme.ink_secondary)).max_lines(2);
    })
    .gap(2.0)
    .flex_grow(1.0)
    .min_width(Dimension::Px(0.0))
    .padding(Theme::inset_vh(theme.s, 0.0))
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
    #[track_caller]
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
