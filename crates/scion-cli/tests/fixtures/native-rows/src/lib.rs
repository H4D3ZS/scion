//! One screen for each thing about Apple's own chrome that can only be judged by looking at it.

use std::time::Duration;

use scion::prelude::*;
use scion::scion_core::{Appearance, Bloc, Effect, ImageSource, MutationOp, TaskHandle, WebViewConfig, WebViewPolicy};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    BarsPhoto,
    BarsWhite,
    BarsBlack,
    ScrolledUnderBars,
    CardInList,
    DarkApp,
    SheetHalf,
    SheetDarkApp,
    Fields,
    Web,
    RemotePicture,
    SlowTask,
    /// The controls that are shown in place.
    Controls,
    Calendar,
    /// Progress, and fields without a box on a page with a colour.
    Bare,
    Alert,
    ActionSheet,
    Menus,
    /// A title that collapses, and a tab bar with a badge and a search tab.
    LargeTitle,
    /// Buttons in two groups.
    Toolbar,
    /// Two sheets, one after the other.
    SheetsInARow,
    /// Cards that are narrower than the window, one page each, and buttons whose titles need two lines.
    Cards,
    /// As many tabs as a phone has room for.
    FiveTabs,
    /// Labels of scripts that are written without spaces, and a text with a limit to its growth.
    Scripts,
    /// A sheet that Scion draws, called beside the screen as `docs/MIGRATION.md` shows it.
    DrawnSheet,
    /// A menu that Scion draws, called in the middle of a column.
    DrawnMenu,
}

impl Page {
    const ALL: [Self; 26] = [
        Self::BarsPhoto,
        Self::BarsWhite,
        Self::BarsBlack,
        Self::ScrolledUnderBars,
        Self::CardInList,
        Self::DarkApp,
        Self::SheetHalf,
        Self::SheetDarkApp,
        Self::Fields,
        Self::Web,
        Self::RemotePicture,
        Self::SlowTask,
        Self::Controls,
        Self::Calendar,
        Self::Bare,
        Self::Alert,
        Self::ActionSheet,
        Self::Menus,
        Self::LargeTitle,
        Self::Toolbar,
        Self::SheetsInARow,
        Self::Cards,
        Self::FiveTabs,
        Self::Scripts,
        Self::DrawnSheet,
        Self::DrawnMenu,
    ];
}

impl Route for Page {
    fn route_id(&self) -> String {
        format!("{self:?}")
    }

    fn from_route_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|page| page.route_id() == id)
    }

    fn every_route() -> Vec<RouteFixture<Self>> {
        Self::ALL
            .into_iter()
            .map(|page| match page {
                Self::DarkApp => RouteFixture::new(page).prepare(|rt| rt.set_appearance(Appearance::Dark)),
                Self::SheetHalf => RouteFixture::new(page).prepare(open_sheet),
                Self::SheetDarkApp => RouteFixture::new(page).prepare(|rt| {
                    rt.set_appearance(Appearance::Dark);
                    open_sheet(rt);
                }),
                page => page.into(),
            })
            .collect()
    }
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        // Opened by hand, it starts on the page that is asked for.
        let asked = std::env::args().nth(1).and_then(|id| Page::from_route_id(&id));
        let router = Router::create_with_tabs(cx, vec![asked.unwrap_or(Page::BarsPhoto)]);
        RouterHost::new(router).mount(cx, screen);
    });
}

/// The settings for notifications and privacy, in Japanese, Chinese and Thai. Each is wider than the button it is in.
const WITHOUT_SPACES: [&str; 3] = ["通知とプライバシーの設定を変更する", "更改通知和隐私设置以及提醒时间安排", "การตั้งค่าการแจ้งเตือนและความเป็นส่วนตัว"];

const BARS: [(&str, &str); 4] = [("house", "Home"), ("magnifyingglass", "Search"), ("heart", "Saved"), ("person", "You")];

/// `content` behind a navigation bar and a tab bar of UIKit's.
fn between_bars(cx: &mut UiContext<'_>, title: &'static str, theme: Theme, content: impl FnOnce(&mut UiContext<'_>)) {
    cx.zstack(move |cx| {
        content(cx);
        cx.vstack(move |cx| {
            cx.view(|_| {}).tag("scion:safe-top");
            NativeAppBar::new(title, theme)
                .back("Trips", || {})
                .actions(vec![MenuItem::new("Share").icon("square.and.arrow.up")], |_| {})
                .mount(cx);
        })
        .width(Dimension::Percent(100.0))
        .align_self(Align::Start);
        native_tab_bar(cx, &BARS, theme, |i| i == 0, |_| {}).align_self(Align::End);
    })
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
}

/// Loud stripes: what shows through a material, and how it bends, can be seen on them.
fn stripes(cx: &mut UiContext<'_>) {
    const COLOURS: [u32; 6] = [0xE4572EFF, 0xF3A712FF, 0x2E86ABFF, 0x5B2A86FF, 0x29BF12FF, 0xF7F7F2FF];
    cx.vstack(|cx| {
        for i in 0..36 {
            cx.view(|_| {}).height(Dimension::Px(26.0)).width(Dimension::Percent(100.0)).background(COLOURS[i % 6]);
        }
    })
    .width(Dimension::Percent(100.0));
}

fn rows(cx: &mut UiContext<'_>, theme: Theme) {
    for i in 1..=30 {
        cx.text(format!("Row {i} of the content that scrolls under the bars"))
            .font_size(17.0)
            .text_color(theme.ink)
            .padding(Theme::inset(12.0));
    }
}

fn plain(cx: &mut UiContext<'_>, colour: u32) {
    cx.view(|_| {}).background(colour).width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0));
}

/// Asks UIKit for its sheet at half height.
fn open_sheet(rt: &mut Runtime) {
    rt.push_mutation_op(MutationOp::PresentSheet { sheet_id: "row".into(), detents: vec![0.5], animated: false });
}

/// What is in the sheet. It has no colour of its own.
fn sheet(cx: &mut UiContext<'_>, theme: Theme) {
    // At the largest type it is higher than the sheet.
    cx.vstack(move |cx| {
        cx.scroll_view(ScrollAxis::Vertical, move |cx| sheet_text(cx, theme))
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
    })
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0))
    .sheet_content();
}

fn sheet_text(cx: &mut UiContext<'_>, theme: Theme) {
    cx.vstack(move |cx| {
        cx.text("A sheet at half height").font_size(22.0).font_weight(700).text_color(theme.ink);
        cx.text("Nothing here has a background: what is behind this text is the material of the sheet.")
            .font_size(17.0)
            .text_color(theme.ink);
        let on = cx.create_signal(true);
        cx.switch(on).a11y_label("A switch");
    })
    .gap(16.0)
    .padding(Theme::inset(24.0))
    .width(Dimension::Percent(100.0));
}

fn paper(cx: &mut UiContext<'_>, theme: Theme, content: impl FnOnce(&mut UiContext<'_>)) {
    cx.screen(move |cx| {
        cx.scroll_view(ScrollAxis::Vertical, move |cx| {
            cx.vstack(content).gap(16.0).padding(Theme::inset(20.0)).width(Dimension::Percent(100.0));
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .background(theme.surface);
}

fn day(day: u8) -> CalendarDate {
    CalendarDate { year: 2026, month: 12, day }
}

fn controls(cx: &mut UiContext<'_>, theme: Theme) {
    paper(cx, theme, move |cx| {
        let class = cx.create_signal(1usize);
        native_select_picker(cx, "Class", &["Economy", "Premium economy", "Business"], class, theme);
        let out = cx.create_signal(day(28));
        native_date_picker(cx, "Outbound", out, day(1)..=day(31), theme);
        let at = cx.create_signal(TimeOfDay::new(9, 30));
        native_time_picker(cx, "Reminder", at, theme);
        let guests = cx.create_signal(2u8);
        native_stepper(cx, "Guests", guests, 1, 6, theme);
        let span = cx.create_signal(1usize);
        SegmentedControl::new(&["Day", "Week", "Month"], theme).mount_native(cx, "Span", span);
        let find = cx.create_signal(String::new());
        SearchBar::new("Search trips", theme).mount_native(cx, find, || {});
        let found = cx.create_signal("Kyoto".to_string());
        SearchBar::new("Search trips", theme).mount_native(cx, found, || {});
    });
}

fn bare(cx: &mut UiContext<'_>, theme: Theme) {
    paper(cx, theme, move |cx| {
        ProgressBar::determinate(0.65, theme).label("Packed").mount(cx);
        cx.progress_bar(ProgressValue::Determinate(0.3)).a11y_label("No colour of its own").width(Dimension::Percent(100.0)).height(20.0);
        cx.progress_bar(ProgressValue::Indeterminate)
            .a11y_label("Loading")
            .width(Dimension::Percent(100.0))
            .height(8.0)
            .background(theme.chip_bg)
            .text_color(theme.accent)
            .corner_radius(4.0);
        cx.vstack(move |cx| {
            let name = cx.create_signal(String::new());
            cx.text_input(name).placeholder("No box of its own").a11y_label("Name").text_color(0xFFFFFFFF).height(44.0);
            let city = cx.create_signal("Kyoto".to_string());
            cx.text_input(city).a11y_label("City").text_color(0xFFFFFFFF).height(44.0);
        })
        .background(0x5B2A86FF)
        .corner_radius(16.0)
        .padding(Theme::inset(8.0))
        .width(Dimension::Percent(100.0));
    });
}

fn trip_menu() -> [MenuItem; 4] {
    [
        MenuItem::new("Edit").icon("pencil"),
        MenuItem::new("Share").icon("square.and.arrow.up"),
        MenuItem::new("Duplicate"),
        MenuItem::new("Delete").icon("trash").destructive().separated(),
    ]
}

/// What was picked is written on the page, so that a touch can be followed from outside.
fn menus(cx: &mut UiContext<'_>, theme: Theme) {
    paper(cx, theme, move |cx| {
        let said = cx.create_signal("Nothing yet".to_string());
        cx.reactive_text(move || said.get()).font_size(17.0).text_color(theme.ink);
        let say = move |what: &'static str| move |i: usize| said.set(format!("{what} {i}"));
        let (tapped, pressed) = (cx.create_signal(false), cx.create_signal(false));
        let (menu, context) = (say("menu"), say("context"));
        let more = cx
            .button("More")
            .min_height(44.0)
            .text_color(theme.accent)
            .background(theme.chip_bg)
            .corner_radius(12.0)
            .on_tap(move || tapped.set(true))
            .id();
        native_dropdown_menu(cx, "Actions", tapped, more, &trip_menu(), theme, menu);
        let card = cx
            .vstack(move |cx| {
                cx.text("Press this card").font_size(17.0).font_weight(600).text_color(theme.ink);
                cx.text("Four days in Kyoto").font_size(15.0).text_color(theme.ink_secondary);
            })
            .padding(Theme::inset(20.0))
            .background(theme.surface_elevated)
            .corner_radius(20.0)
            .a11y_label("Four days in Kyoto")
            .on_long_press(move || pressed.set(true))
            .id();
        native_context_menu(cx, "Trip", pressed, card, &trip_menu(), theme, context);
        let (asks, lists) = (cx.create_signal(false), cx.create_signal(false));
        cx.button("Delete the trip").min_height(44.0).text_color(theme.danger).on_tap(move || asks.set(true));
        alert(cx, asks, theme, move || said.set("alert".to_string()));
        let sheet = cx.button("Share the trip").min_height(44.0).text_color(theme.accent).on_tap(move || lists.set(true)).id();
        share(cx, lists, Some(sheet), theme, move |i| said.set(format!("sheet {i}")));
    });
}

fn alert(cx: &mut UiContext<'_>, open: Signal<bool>, theme: Theme, on: impl Fn() + 'static) {
    AlertDialog::new("Delete this trip?", "Its days and its tickets go with it.", theme)
        .confirm_label("Delete")
        .cancel_label("Keep it")
        .destructive(true)
        .mount_native(cx, open, on);
}

fn share(cx: &mut UiContext<'_>, open: Signal<bool>, from: Option<NodeId>, theme: Theme, on: impl Fn(usize) + 'static) {
    let on = std::rc::Rc::new(on);
    let actions = ["Send a link", "Save as a picture", "Stop sharing"]
        .into_iter()
        .enumerate()
        .map(|(i, label)| {
            let on = on.clone();
            let action = SheetAction::new(label, move || on(i));
            if i == 2 { action.destructive() } else { action }
        })
        .collect();
    match from {
        Some(from) => native_action_sheet_from(cx, open, from, "Share the trip", actions, "Cancel", theme),
        None => native_action_sheet(cx, open, "Share the trip", actions, "Cancel", theme),
    };
}

fn large_title(cx: &mut UiContext<'_>, theme: Theme) {
    cx.zstack(move |cx| {
        cx.vstack(move |cx| {
            NativeAppBar::new("Trips", theme)
                .subtitle("4 planned")
                .actions(vec![MenuItem::new("Add").icon("plus"), MenuItem::new("More").icon("ellipsis")], |_| {})
                .page(cx, move |cx| rows(cx, theme));
        })
        .tag("scion:under-bar=49")
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
        let at = cx.create_signal(0usize);
        NativeTabs::new(&BARS, theme)
            .badges(|i| (i == 2).then(|| "3".to_string()))
            .search(1)
            .mount(cx, move |i| at.get() == i, move |i| at.set(i))
            .align_self(Align::End);
    })
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
}

/// It has no stops, so it is as high as what is in it, and its button is at its foot.
fn drawn_sheet(cx: &mut UiContext<'_>, theme: Theme) {
    cx.screen(move |cx| {
        cx.vstack(move |cx| {
            cx.text("The page under it").font_size(22.0).font_weight(700).text_color(theme.ink);
            button(cx, "On the page", ButtonVariant::Secondary, theme);
        })
        .gap(16.0)
        .padding(Theme::inset(20.0));
    })
    .background(theme.surface);
    let open = cx.create_signal(true);
    BottomSheet::new(theme).title("Filters").mount(cx, open, move |cx| {
        cx.text("Price, size, color").text_style(TextStyle::body(theme));
        button(cx, "Show results", ButtonVariant::Primary, theme);
    });
}

fn drawn_menu(cx: &mut UiContext<'_>, theme: Theme) {
    cx.screen(move |cx| {
        cx.vstack(move |cx| {
            let open = cx.create_signal(true);
            let from = button(cx, "Options", ButtonVariant::Secondary, theme).id();
            dropdown_menu(cx, open, from, &[MenuItem::new("Edit"), MenuItem::new("Share")], theme, |_| {});
            button(cx, "After it", ButtonVariant::Secondary, theme);
        })
        .gap(16.0)
        .padding(Theme::inset(20.0));
    })
    .background(theme.surface);
}

fn two_sheets(cx: &mut UiContext<'_>, theme: Theme) {
    paper(cx, theme, move |cx| {
        let (first, second) = (cx.create_signal(true), cx.create_signal(true));
        for (open, title) in [(first, "The first"), (second, "The second")] {
            BottomSheet::new(theme).title(title).detents(vec![0.4, 0.9]).mount_native(cx, open, move |cx| {
                cx.text("Close it, and the other one comes.").font_size(17.0).text_color(theme.ink);
            });
        }
    });
}

fn cards(cx: &mut UiContext<'_>, theme: Theme) {
    paper(cx, theme, move |cx| {
        cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
            for (i, colour) in [0x2E86ABFF, 0xE4572EFF, 0x5B2A86FF, 0x29BF12FF].into_iter().enumerate() {
                cx.vstack(move |cx| {
                    cx.text(format!("Card {}", i + 1)).font_size(22.0).font_weight(700).text_color(0xFFFFFFFF);
                })
                .padding(Theme::inset(20.0))
                .background(colour)
                .corner_radius(20.0)
                .width(290.0)
                .height(180.0)
                .flex_shrink(0.0);
            }
        })
        .tag("scion:paged")
        .gap(12.0)
        .height(180.0)
        .width(Dimension::Percent(100.0));
        cx.hstack(move |cx| {
            for title in ["Add to calendar", "Share with friends"] {
                button(cx, title, ButtonVariant::Secondary, theme)
                    .width(Dimension::Auto)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .max_width(Dimension::Px(120.0));
            }
        })
        .gap(12.0)
        .width(Dimension::Percent(100.0));
    });
}

struct Slow;

impl Bloc for Slow {
    type State = String;
    type Event = Option<String>;

    fn reduce(state: &mut String, event: Option<String>) -> Effect<Option<String>> {
        match event {
            None => Effect::task(|handle: TaskHandle<Option<String>>| {
                std::thread::sleep(Duration::from_millis(1200));
                handle.dispatch(Some("The task is done, and nobody touched anything".to_string()));
            }),
            Some(done) => {
                *state = done;
                Effect::none()
            }
        }
    }
}

fn screen(cx: &mut UiContext<'_>, page: &Page) {
    let theme = if cx.viewport().dark_mode { Theme::dark() } else { Theme::light() };
    match page {
        Page::BarsPhoto => between_bars(cx, "Over a photo", theme, stripes),
        Page::BarsWhite => between_bars(cx, "Over white", theme, |cx| plain(cx, 0xFFFFFFFF)),
        Page::BarsBlack => between_bars(cx, "Over black", theme, |cx| plain(cx, 0x000000FF)),
        Page::ScrolledUnderBars => between_bars(cx, "Scrolled", theme, move |cx| {
            let list = cx
                .scroll_view(ScrollAxis::Vertical, move |cx| rows(cx, theme))
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0))
                .background(theme.surface)
                .id();
            scroll_to(list, 260.0, false);
        }),
        Page::CardInList => {
            cx.scroll_view(ScrollAxis::Vertical, move |cx| {
                cx.zstack(move |cx| {
                    stripes(cx);
                    cx.vstack(move |cx| {
                        cx.view(|_| {}).height(Dimension::Px(90.0));
                        cx.vstack(move |cx| {
                            cx.text("Glass on a card in a list").font_size(20.0).font_weight(700).text_color(theme.ink);
                            cx.text("It is content, so it has a standard material.").font_size(15.0).text_color(theme.ink);
                        })
                        .padding(Theme::inset(20.0))
                        .corner_radius(20.0)
                        .glass();
                    })
                    .padding(Theme::inset(20.0));
                });
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        }
        Page::DarkApp => between_bars(cx, "Dark app", theme, move |cx| {
            cx.vstack(move |cx| {
                cx.view(|_| {}).height(Dimension::Px(140.0));
                let (on, off) = (cx.create_signal(true), cx.create_signal(false));
                cx.switch(on).a11y_label("On");
                cx.switch(off).a11y_label("Off");
                let level = cx.create_signal(0.4_f32);
                cx.slider(level, 0.0..=1.0).a11y_label("Level").width(240.0);
                let name = cx.create_signal(String::new());
                cx.text_input(name).placeholder("A field").a11y_label("A field").text_color(theme.ink).width(240.0).height(44.0);
            })
            .gap(20.0)
            .padding(Theme::inset(24.0))
            .background(theme.surface)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        }),
        Page::SheetHalf | Page::SheetDarkApp => {
            stripes(cx);
            sheet(cx, theme);
        }
        Page::Fields => {
            cx.screen(move |cx| {
                cx.vstack(move |cx| {
                    let field = |cx: &mut UiContext<'_>, label: &'static str, content: Option<TextContent>, keyboard: Option<Keyboard>| {
                        let value = cx.create_signal(String::new());
                        let field = cx
                            .text_input(value)
                            .placeholder(label)
                            .a11y_label(label)
                            .text_color(theme.ink)
                            .width(Dimension::Percent(100.0))
                            .height(44.0);
                        let field = match content {
                            Some(content) => field.content_type(content),
                            None => field,
                        };
                        if let Some(keyboard) = keyboard {
                            field.keyboard(keyboard);
                        }
                    };
                    field(cx, "User name", Some(TextContent::Username), Some(Keyboard::Email));
                    field(cx, "Password", Some(TextContent::Password), None);
                    field(cx, "New password", Some(TextContent::NewPassword), None);
                    field(cx, "Message code", Some(TextContent::OneTimeCode), None);
                    field(cx, "Phone", None, Some(Keyboard::Phone));
                    field(cx, "Amount", None, Some(Keyboard::Decimal));
                    field(cx, "Address of a page", None, Some(Keyboard::Url));
                })
                .gap(12.0)
                .padding(Theme::inset(20.0));
            })
            .background(theme.surface);
        }
        Page::Web => {
            cx.screen(|cx| {
                let policy = WebViewPolicy::new(["example.com"]).expect("a host");
                let page = WebViewConfig::new("https://example.com/", policy).expect("an address");
                cx.web_view(page).a11y_label("The terms").width(Dimension::Percent(100.0)).height(400.0);
            });
        }
        Page::RemotePicture => {
            cx.screen(move |cx| {
                cx.vstack(move |cx| {
                    cx.text("A picture from the network").font_size(17.0).text_color(theme.ink);
                    // Served on this machine by whoever runs the rows; see docs/evidence/framework-10/mac-host.md.
                    cx.image(ImageSource::Url("http://127.0.0.1:8099/picture.png".into())).a11y_label("Stripes").width(300.0).height(200.0);
                })
                .gap(12.0)
                .padding(Theme::inset(20.0));
            })
            .background(theme.surface);
        }
        Page::Controls => controls(cx, theme),
        Page::Calendar => paper(cx, theme, move |cx| {
            let on = cx.create_signal(day(28));
            native_calendar_picker(cx, "Outbound", on, day(5)..=day(31), theme);
        }),
        Page::Bare => bare(cx, theme),
        Page::Menus => menus(cx, theme),
        Page::LargeTitle => large_title(cx, theme),
        Page::Toolbar => {
            cx.vstack(move |cx| {
                cx.view(|_| {}).flex_grow(1.0);
                let items = [
                    MenuItem::new("Undo").icon("arrow.uturn.backward"),
                    MenuItem::new("Redo").icon("arrow.uturn.forward"),
                    MenuItem::new("Share").icon("square.and.arrow.up").separated(),
                    MenuItem::new("Delete").icon("trash").destructive(),
                ];
                native_toolbar(cx, &items, theme, |_| {});
            })
            .background(theme.surface)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        }
        Page::SheetsInARow => two_sheets(cx, theme),
        Page::Cards => cards(cx, theme),
        Page::DrawnSheet => drawn_sheet(cx, theme),
        Page::DrawnMenu => drawn_menu(cx, theme),
        Page::FiveTabs => {
            cx.zstack(move |cx| {
                plain(cx, 0xFFFFFFFF);
                let tabs = [("safari", "Discover"), ("bookmark", "Saved"), ("airplane", "Journeys"), ("person", "You"), ("magnifyingglass", "Search")];
                native_tab_bar(cx, &tabs, theme, |i| i == 0, |_| {}).align_self(Align::End);
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        }
        Page::Scripts => paper(cx, theme, move |cx| {
            for title in WITHOUT_SPACES {
                cx.button(title).width(200.0).font_size(17.0).background(theme.surface_elevated).tag("title").on_tap(|| {});
                list_row(cx, "bell", title, theme);
            }
            styled_text(cx, "No larger than this", TextStyle::body(theme).max_scale(1.35));
        }),
        Page::Alert => paper(cx, theme, move |cx| {
            let open = cx.create_signal(true);
            alert(cx, open, theme, || {});
        }),
        Page::ActionSheet => paper(cx, theme, move |cx| {
            let open = cx.create_signal(true);
            share(cx, open, None, theme, |_| {});
        }),
        Page::SlowTask => {
            cx.screen(move |cx| {
                let store = cx.create_store::<Slow>("The task runs".to_string());
                store.dispatch(None);
                let says = store.select(Clone::clone);
                cx.reactive_text(move || says.get()).font_size(20.0).text_color(theme.ink).padding(Theme::inset(24.0));
            })
            .background(theme.surface);
        }
    }
}
