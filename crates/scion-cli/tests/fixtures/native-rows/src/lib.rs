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
}

impl Page {
    const ALL: [Self; 12] = [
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
        let router = Router::create_with_tabs(cx, vec![Page::BarsPhoto]);
        RouterHost::new(router).mount(cx, screen);
    });
}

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
            cx.view(|_| {}).flex_grow(1.0);
            native_tab_bar(cx, &BARS, theme, |i| i == 0, |_| {});
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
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
    .width(Dimension::Percent(100.0))
    .sheet_content();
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
