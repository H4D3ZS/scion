//! What is measured. Each workload drives itself from the frame clock, so every run does the same work;
//! the two that need a finger say so ([`Workload::needs_input`]).
//!
//! Five are the scenarios `scion bench` already has, mounted as they are. The `Pair*` ones mount the same
//! screen twice, once with the component Scion draws and once with the platform's.

use std::cell::Cell;
use std::rc::Rc;

use scion_core::native;
use scion_core::{ContentMode, Dimension, ImageSource, NodeId, ProgressValue, Runtime, Signal, UiContext, Viewport};
use scion_ui::bench::Scenario;
use scion_ui::charts::{ChartBar, LineSeries, bar_chart, line_chart};
use scion_ui::controls::{CalendarDate, SheetAction, TimeOfDay, action_sheet, calendar_picker, select_picker, time_picker};
use scion_ui::kit::popover::{MenuItem, dropdown_menu};
use scion_ui::motion::scroll_to;
use scion_ui::motion_compose::animate;
use scion_ui::native::{
    NativeAppBar, native_action_sheet, native_calendar_picker, native_dropdown_menu, native_select_picker,
    native_tab_bar, native_time_picker,
};
use scion_ui::prelude::*;

use crate::spec::{Arm, Spec};

/// Points per second of every programmatic scroll, as in `scion_ui::bench`.
const SPEED: f32 = 2_000.0;
/// Controls on the screen of an in-place pair.
const CONTROLS: usize = 8;

macro_rules! workloads {
    ($($(#[$doc:meta])* $name:ident = $text:literal,)*) => {
        /// A workload.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Workload { $($(#[$doc])* $name,)* }

        impl Workload {
            /// Every workload.
            pub const ALL: &'static [Self] = &[$(Self::$name,)*];

            /// The name in reports and on the command line.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $(Self::$name => $text,)* }
            }
        }
    };
}

workloads! {
    /// Nothing at all, with the frame clock kept running: what the harness itself costs.
    Idle = "idle",
    /// 1,000 recycled rows, scrolled every frame.
    ListScroll = "list_scroll",
    /// Screens pushed and popped over a list that is scrolling.
    Navigation = "navigation",
    /// Glass cards with a live shader, scrolled.
    GlassShader = "glass_shader",
    /// Glass bars that stay still over a list that scrolls, which is what chrome does.
    GlassChrome = "glass_chrome",
    /// Three columns of photographs, scrolled, with every cell changing its picture as it is reused.
    ImageGrid = "image_grid",
    /// A bottom sheet over a list, opened and closed.
    Sheet = "sheet",
    /// 48 springs at once.
    MotionSwarm = "motion_swarm",
    /// Springs given a new target every 90 ms, long before they settle.
    MotionRetarget = "motion_retarget",
    /// A bar chart and a two-line chart that get new data every 500 ms.
    Charts = "charts",
    /// 240 bound labels of which a tenth change every frame, over one total that changes with them.
    StateFanout = "state_fanout",
    /// A list, animated chips and a value that changes every frame, together.
    ScrollMotionState = "scroll_motion_state",
    /// A list that waits for a finger: swipes that interrupt one another.
    TouchScroll = "touch_scroll",
    /// Text fields that wait for a finger: the keyboard coming and going.
    Keyboard = "keyboard",
    /// Switches that flip every 250 ms.
    PairSwitch = "pair_switch",
    /// Progress bars that advance every frame.
    PairProgress = "pair_progress",
    /// Pickers of one option in six.
    PairSelect = "pair_select",
    /// Pickers of a time of day.
    PairTime = "pair_time",
    /// A month whose day changes.
    PairCalendar = "pair_calendar",
    /// An alert, opened and closed.
    PairAlert = "pair_alert",
    /// A sheet of actions, opened and closed.
    PairActionSheet = "pair_action_sheet",
    /// A menu at a button, opened and closed.
    PairMenu = "pair_menu",
    /// A bottom sheet with content of the app's, opened and closed.
    PairSheet = "pair_sheet",
    /// A tab bar whose tab changes.
    PairTabBar = "pair_tab_bar",
    /// A bar with a title and two actions, over a list that scrolls.
    PairAppBar = "pair_app_bar",
}

impl Workload {
    /// Parses a name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|w| w.name() == name)
    }

    /// Whether it exists in a drawn and a native version.
    #[must_use]
    pub fn has_arms(self) -> bool {
        self.name().starts_with("pair_")
    }

    /// Whether nothing happens in it until someone touches the screen.
    #[must_use]
    pub const fn needs_input(self) -> bool {
        matches!(self, Self::TouchScroll | Self::Keyboard)
    }

    /// The tag a host has to mount for the native arm to be native. The switch and the progress bar are
    /// widget kinds of their own, which every host mounts.
    fn request(self) -> Option<&'static str> {
        Some(match self {
            Self::PairSelect => native::SELECT,
            Self::PairTime => native::TIME,
            Self::PairCalendar => native::CALENDAR,
            Self::PairAlert => native::ALERT,
            Self::PairActionSheet => native::ACTION_SHEET,
            Self::PairMenu => native::MENU,
            Self::PairSheet => native::SHEET,
            Self::PairTabBar => native::TAB_BAR,
            Self::PairAppBar => native::NAV_BAR,
            _ => return None,
        })
    }

    /// Builds the workload into `rt` and starts its driver.
    pub fn mount(self, rt: &mut Runtime, arm: Arm) {
        let theme = Theme::preset(Preset::Midnight, false);
        let scene = Scene { theme, native: arm == Arm::Native, viewport: rt.viewport() };
        match self {
            Self::Idle => idle(rt, scene),
            Self::ListScroll => drop(Scenario::VirtualList1000.mount(rt)),
            Self::Navigation => drop(Scenario::NavigationChurn.mount(rt)),
            Self::GlassShader => drop(Scenario::GlassShaderScroll.mount(rt)),
            Self::MotionSwarm => drop(Scenario::MotionSwarm.mount(rt)),
            Self::ScrollMotionState => drop(Scenario::ScrollMotionState.mount(rt)),
            Self::GlassChrome => glass_chrome(rt, scene),
            Self::ImageGrid => image_grid(rt, scene),
            Self::Sheet | Self::PairSheet => sheet(rt, scene),
            Self::MotionRetarget => retarget(rt, scene),
            Self::Charts => charts(rt, scene),
            Self::StateFanout => fanout(rt, scene),
            Self::TouchScroll => touch_scroll(rt, scene),
            Self::Keyboard => keyboard(rt, scene),
            Self::PairSwitch => switches(rt, scene),
            Self::PairProgress => progress(rt, scene),
            Self::PairSelect => selects(rt, scene),
            Self::PairTime => times(rt, scene),
            Self::PairCalendar => calendar(rt, scene),
            Self::PairAlert => alert(rt, scene),
            Self::PairActionSheet => actions(rt, scene),
            Self::PairMenu => menu(rt, scene),
            Self::PairTabBar => tab_bar(rt, scene),
            Self::PairAppBar => app_bar_pair(rt, scene),
        }
    }
}

/// Whether this run measures what its name says: false for a native arm on a host that would quietly
/// build the drawn component instead.
#[must_use]
pub fn supported(spec: &Spec) -> bool {
    spec.arm == Arm::Custom || spec.workload.request().is_none_or(native::supports)
}

#[derive(Clone, Copy)]
struct Scene {
    theme: Theme,
    native: bool,
    viewport: Viewport,
}

/// Rows of text that nothing changes, so that a component is measured on a screen and not alone.
fn backdrop(cx: &mut UiContext<'_>, theme: Theme) {
    for i in 0..6 {
        cx.text(format!("Line {i} behind the component")).text_style(TextStyle::body(theme));
    }
}

/// A page with `body` on it, in the middle of the usual padding, and what `body` returned.
fn page<T>(rt: &mut Runtime, scene: Scene, title: &str, body: impl FnOnce(&mut UiContext<'_>) -> T) -> Option<T> {
    let theme = scene.theme;
    let title = title.to_owned();
    rt.build(move |cx| {
        let mut out = None;
        cx.screen(|cx| {
            cx.vstack(|cx| {
                cx.text(title).text_style(TextStyle::title(theme));
                out = Some(body(cx));
            })
            .gap(theme.m)
            .padding(Theme::inset(theme.l))
            .width(Dimension::Percent(100.0));
        })
        .background(theme.surface);
        out
    })
}

/// Rows that recycle, in a list as tall as the screen.
fn rows(cx: &mut UiContext<'_>, scene: Scene, count: usize) -> NodeId {
    let theme = scene.theme;
    VirtualList::builder(move || count, 64.0)
        .gap(1.0)
        .viewport_height(scene.viewport.height)
        .build(cx, move |cx, index| {
            cx.reactive_text(move || format!("Row {}", index.get() + 1))
                .text_style(TextStyle::body(theme))
                .padding(Theme::inset(theme.s))
                .height(Dimension::Px(64.0))
                .width(Dimension::Percent(100.0));
        })
        .id()
}

/// Scrolls `list` down and up its own `length`, at a position that is a function of the frame's time.
fn drive(rt: &mut Runtime, list: Option<NodeId>, length: f32) {
    let Some(list) = list else { return };
    let length = length.max(1.0);
    let start = Cell::new(None::<u64>);
    rt.schedule_frame(move |now| {
        let from = start.get().unwrap_or(now);
        start.set(Some(from));
        let lap = SPEED * (now - from) as f32 / 1_000.0 % (2.0 * length);
        scroll_to(list, if lap <= length { lap } else { 2.0 * length - lap }, false);
    });
}

/// The whole screen, with what `children` builds lying on top of each other: a scrim drawn in here covers the
/// page, as it does in an app and as the platform's own does.
fn stage(cx: &mut UiContext<'_>, children: impl FnOnce(&mut UiContext<'_>)) {
    cx.zstack(children).width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0));
}

/// Opens and closes `open` every 700 ms.
fn toggle(rt: &mut Runtime, open: Signal<bool>) {
    rt.schedule_interval(700, move || open.update(|on| *on = !*on));
}

fn idle(rt: &mut Runtime, scene: Scene) {
    page(rt, scene, "Nothing", |cx| backdrop(cx, scene.theme));
    rt.schedule_frame(|_| {});
}

fn glass_chrome(rt: &mut Runtime, scene: Scene) {
    let theme = scene.theme;
    let list = rt.build(|cx| {
        let mut list = None;
        cx.screen(|cx| {
            cx.zstack(|cx| {
                list = Some(rows(cx, scene, 600));
                cx.vstack(|cx| {
                    for label in ["Glass title", "", "Glass dock"] {
                        if label.is_empty() {
                            cx.view(|_| {}).flex_grow(1.0);
                            continue;
                        }
                        cx.hstack(|cx| {
                            cx.text(label).text_style(TextStyle::body(theme));
                        })
                        .glass()
                        .corner_radius(24.0)
                        .padding(Theme::inset(theme.l))
                        .width(Dimension::Percent(100.0));
                    }
                })
                .padding(Theme::inset(theme.l))
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0));
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        })
        .background(theme.surface);
        list
    });
    drive(rt, list, 600.0 * 65.0 - scene.viewport.height);
}

const PHOTOS: usize = 24;

/// The photographs of [`Workload::ImageGrid`]. Making them is this app's work and not the framework's, so
/// call it before timing a mount. `startup_ms` on a device still has it.
pub fn photos() -> &'static [Vec<u8>] {
    static MADE: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    MADE.get_or_init(|| (0..PHOTOS as u32).map(|seed| crate::png::photo(seed, 160)).collect())
}

fn image_grid(rt: &mut Runtime, scene: Scene) {
    let photos: Rc<Vec<ImageSource>> = Rc::new(photos().iter().cloned().map(ImageSource::Bytes).collect());
    let theme = scene.theme;
    let grid = rt.build(|cx| {
        let mut grid = None;
        cx.screen(|cx| {
            grid = Some(
                VirtualGrid::builder(|| 900, 3, 128.0)
                    .gap(4.0)
                    .viewport_height(scene.viewport.height)
                    .build(cx, move |cx, index| {
                        let photos = Rc::clone(&photos);
                        cx.image(photos[0].clone())
                            .corner_radius(12.0)
                            .width(Dimension::Percent(100.0))
                            .height(Dimension::Px(128.0))
                            .reactive(move |patch| {
                                patch.set_image(photos[index.get() * 7 % PHOTOS].clone(), ContentMode::Cover);
                            });
                    })
                    .id(),
            );
        })
        .background(theme.surface);
        grid
    });
    drive(rt, grid, 300.0 * 132.0 - scene.viewport.height);
}

fn sheet(rt: &mut Runtime, scene: Scene) {
    let theme = scene.theme;
    let open = rt.build(|cx| {
        let open = cx.create_signal(false);
        cx.screen(|cx| {
            stage(cx, |cx| {
                cx.vstack(|cx| backdrop(cx, theme)).width(Dimension::Percent(100.0));
                let sheet = BottomSheet::new(theme).title("Filters").detents(vec![0.5, 0.9]);
                let content = move |cx: &mut UiContext<'_>| {
                    for i in 0..10 {
                        cx.text(format!("Filter {i}")).text_style(TextStyle::body(theme));
                    }
                };
                if scene.native {
                    sheet.mount_native(cx, open, content);
                } else {
                    sheet.mount(cx, open, content);
                }
            });
        })
        .background(theme.surface);
        open
    });
    toggle(rt, open);
}

fn retarget(rt: &mut Runtime, scene: Scene) {
    let theme = scene.theme;
    let Some(cards) = page(rt, scene, "Interrupted springs", |cx| {
        let mut cards = Vec::new();
        cx.hstack(|cx| {
            for _ in 0..12 {
                cards.push(
                    cx.view(|_| {})
                        .width(Dimension::Px(24.0))
                        .height(Dimension::Px(80.0))
                        .corner_radius(8.0)
                        .background(theme.accent)
                        .id(),
                );
            }
        })
        .gap(4.0);
        cards
    }) else { return };
    let step = Cell::new(0u32);
    rt.schedule_interval(90, move || {
        step.set(step.get() + 1);
        for (i, &card) in cards.iter().enumerate() {
            let far = (step.get() + i as u32).is_multiple_of(2);
            animate(card).translate_y(if far { 320.0 } else { 0.0 }).duration_bounce(0.6, 0.3).play();
        }
    });
    rt.schedule_frame(|_| {});
}

fn charts(rt: &mut Runtime, scene: Scene) {
    thread_local! {
        static STEP: Cell<usize> = const { Cell::new(0) };
    }
    let step = STEP.get();
    let value = move |i: usize| 20.0 + ((i * 37 + step * 53) % 80) as f32;
    page(rt, scene, "Charts", |cx| {
        let days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let bars: Vec<ChartBar> = days.iter().enumerate().map(|(i, day)| ChartBar::new(*day, value(i))).collect();
        bar_chart(cx, &bars, 220.0, scene.theme);
        let series = [
            LineSeries::new("This week", (0..60).map(value).collect()),
            LineSeries::new("Last week", (100..160).map(value).collect()).color(0x34C7_59FF),
        ];
        line_chart(cx, &days, &series, 260.0, scene.theme);
    });
    // Charts take their data when they are built, so new data is a rebuild, as an app would do it.
    rt.schedule_after(500, move || {
        STEP.set(step + 1);
        scion_layout::lifecycle::request_rebuild();
    });
    rt.schedule_frame(|_| {});
}

fn fanout(rt: &mut Runtime, scene: Scene) {
    const CELLS: usize = 240;
    let theme = scene.theme;
    let Some((cells, total)) = page(rt, scene, "State", |cx| {
        let total = cx.create_signal(0u64);
        let cells: Vec<Signal<u64>> = (0..CELLS).map(|_| cx.create_signal(0u64)).collect();
        cx.reactive_text(move || format!("Total {}", total.get())).text_style(TextStyle::body(theme));
        for line in cells.chunks(12) {
            let line = line.to_vec();
            cx.hstack(move |cx| {
                for cell in line {
                    cx.reactive_text(move || format!("{:02}", cell.get() % 100))
                        .text_style(TextStyle::caption(theme).tabular())
                        .width(Dimension::Px(24.0));
                }
            })
            .gap(4.0);
        }
        (cells, total)
    }) else { return };
    let step = Cell::new(0usize);
    rt.schedule_frame(move |_| {
        let from = step.get();
        step.set(from + 1);
        for i in 0..CELLS / 10 {
            cells[(from * 7 + i * 10) % CELLS].update(|v| *v += 1);
        }
        total.update(|v| *v += (CELLS / 10) as u64);
    });
}

fn touch_scroll(rt: &mut Runtime, scene: Scene) {
    rt.build(|cx| {
        cx.screen(|cx| {
            rows(cx, scene, 5_000);
        })
        .background(scene.theme.surface);
    });
    rt.schedule_frame(|_| {});
}

fn keyboard(rt: &mut Runtime, scene: Scene) {
    let theme = scene.theme;
    page(rt, scene, "Keyboard", |cx| {
        for name in ["Name", "Street", "City"] {
            let text = cx.create_signal(String::new());
            cx.text_input(text).placeholder(name).a11y_label(name).min_height(theme.min_hit).width(Dimension::Percent(100.0));
        }
        backdrop(cx, theme);
    });
    rt.schedule_frame(|_| {});
}

fn switches(rt: &mut Runtime, scene: Scene) {
    let theme = scene.theme;
    let Some(on) = page(rt, scene, "Switches", |cx| {
        let on = cx.create_signal(false);
        for i in 0..CONTROLS {
            let label = format!("Setting {i}");
            if scene.native {
                cx.hstack(|cx| {
                    cx.text(label.clone()).text_style(TextStyle::body(theme)).a11y_hidden(true).flex_grow(1.0);
                    cx.switch(on).a11y_label(label).control_colors(theme.accent, 0, 0);
                })
                .min_height(theme.min_hit)
                .width(Dimension::Percent(100.0));
            } else {
                toggle_switch(cx, label, on, theme);
            }
        }
        on
    }) else { return };
    rt.schedule_interval(250, move || on.update(|v| *v = !*v));
    rt.schedule_frame(|_| {});
}

fn progress(rt: &mut Runtime, scene: Scene) {
    let theme = scene.theme;
    let Some(done) = page(rt, scene, "Progress", |cx| {
        let done = cx.create_signal(0.0f32);
        for i in 0..CONTROLS {
            let label = format!("Download {i}");
            if scene.native {
                // The drawn one shows its name and its share, so this one does too.
                cx.vstack(|cx| {
                    cx.hstack(|cx| {
                        cx.text(label).text_style(TextStyle::label(theme)).flex_grow(1.0);
                        cx.reactive_text(move || format!("{:.0}%", done.get() * 100.0))
                            .text_style(TextStyle::label(theme).tabular());
                    });
                    cx.progress_bar(ProgressValue::Determinate(0.0))
                        .width(Dimension::Percent(100.0))
                        .height(Dimension::Px(8.0))
                        .reactive(move |patch| patch.set_progress(ProgressValue::Determinate(done.get())));
                })
                .gap(theme.xs)
                .width(Dimension::Percent(100.0));
            } else {
                ProgressBar::mount_reactive(cx, label, done, theme);
            }
        }
        done
    }) else { return };
    rt.schedule_frame(move |now| done.set((now % 4_000) as f32 / 4_000.0));
}

fn selects(rt: &mut Runtime, scene: Scene) {
    let options = ["Newest", "Oldest", "Price up", "Price down", "Rating", "Distance"];
    let Some(selected) = page(rt, scene, "Pickers", |cx| {
        let selected = cx.create_signal(0usize);
        for i in 0..CONTROLS {
            let label = format!("Sort {i}");
            if scene.native {
                native_select_picker(cx, label, &options, selected, scene.theme);
            } else {
                select_picker(cx, label, &options, selected, scene.theme);
            }
        }
        selected
    }) else { return };
    rt.schedule_interval(250, move || selected.update(|v| *v = (*v + 1) % 6));
    rt.schedule_frame(|_| {});
}

fn times(rt: &mut Runtime, scene: Scene) {
    let Some(time) = page(rt, scene, "Times", |cx| {
        let time = cx.create_signal(TimeOfDay::new(9, 0));
        for i in 0..3 {
            let label = format!("Alarm {i}");
            if scene.native {
                native_time_picker(cx, label, time, scene.theme);
            } else {
                time_picker(cx, label, time, scene.theme);
            }
        }
        time
    }) else { return };
    rt.schedule_interval(250, move || time.update(|v| *v = v.add_minutes(15)));
    rt.schedule_frame(|_| {});
}

fn calendar(rt: &mut Runtime, scene: Scene) {
    let first = CalendarDate::new(2026, 3, 1);
    let Some(day) = page(rt, scene, "Calendar", |cx| {
        let day = cx.create_signal(first);
        if scene.native {
            let range = CalendarDate::new(2026, 1, 1)..=CalendarDate::new(2026, 12, 31);
            native_calendar_picker(cx, "Day", day, range, scene.theme);
        } else {
            calendar_picker(cx, day, first, scene.theme);
        }
        day
    }) else { return };
    let step = Cell::new(0i64);
    rt.schedule_interval(250, move || {
        step.set((step.get() + 1) % 28);
        day.set(first.add_days(step.get()));
    });
    rt.schedule_frame(|_| {});
}

/// A screen with something that opens over it, and its driver. `build` gets the button of the page.
fn presented(
    rt: &mut Runtime,
    scene: Scene,
    build: impl FnOnce(&mut UiContext<'_>, Signal<bool>, NodeId),
) {
    let theme = scene.theme;
    let open = rt.build(|cx| {
        let open = cx.create_signal(false);
        cx.screen(|cx| {
            stage(cx, |cx| {
                let mut anchor = NodeId::default();
                cx.vstack(|cx| {
                    backdrop(cx, theme);
                    anchor = button(cx, "Open", ButtonVariant::Primary, theme).id();
                })
                .width(Dimension::Percent(100.0));
                build(cx, open, anchor);
            });
        })
        .background(theme.surface);
        open
    });
    toggle(rt, open);
    rt.schedule_frame(|_| {});
}

fn alert(rt: &mut Runtime, scene: Scene) {
    presented(rt, scene, |cx, open, _| {
        let alert = AlertDialog::new("Remove the item?", "It moves to your saved list.", scene.theme)
            .confirm_label("Remove")
            .cancel_label("Cancel");
        if scene.native {
            alert.mount_native(cx, open, || {});
        } else {
            alert.mount(cx, open, || {});
        }
    });
}

fn actions(rt: &mut Runtime, scene: Scene) {
    presented(rt, scene, |cx, open, _| {
        let actions = ["Copy link", "Share", "Report"].map(|label| SheetAction::new(label, || {})).to_vec();
        if scene.native {
            native_action_sheet(cx, open, "Share this", actions, "Cancel", scene.theme);
        } else {
            action_sheet(cx, open, "Share this", actions, scene.theme);
        }
    });
}

fn menu(rt: &mut Runtime, scene: Scene) {
    presented(rt, scene, |cx, open, anchor| {
        let items = ["Rename", "Duplicate", "Move", "Delete"].map(MenuItem::new);
        if scene.native {
            native_dropdown_menu(cx, "File", open, anchor, &items, scene.theme, |_| {});
        } else {
            dropdown_menu(cx, open, anchor, &items, scene.theme, |_| {});
        }
    });
}

fn tab_bar(rt: &mut Runtime, scene: Scene) {
    let theme = scene.theme;
    let tabs = [("house", "Home"), ("bag", "Shop"), ("chart.bar", "Money"), ("person.2", "People")];
    let tab = rt.build(|cx| {
        let tab = cx.create_signal(0usize);
        cx.screen(|cx| {
            cx.vstack(|cx| backdrop(cx, theme)).flex_grow(1.0);
            if scene.native {
                native_tab_bar(cx, &tabs, theme, move |i| tab.get() == i, move |i| tab.set(i));
            } else {
                tab_dock(cx, &tabs, theme, move |i| tab.get() == i, move |i| tab.set(i));
            }
        })
        .background(theme.surface);
        tab
    });
    rt.schedule_interval(400, move || tab.update(|v| *v = (*v + 1) % 4));
    rt.schedule_frame(|_| {});
}

fn app_bar_pair(rt: &mut Runtime, scene: Scene) {
    let theme = scene.theme;
    let list = rt.build(|cx| {
        let mut list = None;
        cx.screen(|cx| {
            if scene.native {
                NativeAppBar::new("Trip", theme).back("Trips", || {}).mount(cx);
            } else {
                app_bar_with_back(cx, "Trip", theme, || {});
            }
            list = Some(rows(cx, scene, 600));
        })
        .background(theme.surface);
        list
    });
    drive(rt, list, 600.0 * 65.0 - scene.viewport.height);
}
