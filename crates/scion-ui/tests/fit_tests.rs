//! Components that have two forms, one for where their words fit in a line and one for where they do not: no word is broken in
//! either, and what a finger, a keyboard and a screen reader find is the same in both.

use scion_ui::prelude::*;

/// Small phones at the usual size and larger ones at large type ask the same question. The last is a tablet.
const SCREENS: [(f32, f32); 7] = [(320.0, 1.0), (320.0, 1.5), (320.0, 2.0), (375.0, 1.0), (393.0, 1.75), (393.0, 3.1), (834.0, 2.0)];

struct Shown {
    rt: Runtime,
    layout: LayoutEngine,
}

impl Shown {
    fn new(width: f32, font_scale: f32, body: impl FnOnce(&mut UiContext<'_>, Theme)) -> Self {
        let mut rt = Runtime::with_viewport(Viewport { width, height: 900.0, font_scale, safe_insets: Insets::ZERO, ..Viewport::default() });
        rt.build(|cx| {
            let theme = Theme::light();
            PageScaffold::new(theme).mount(cx, |cx| {
                card(cx, theme, |cx| body(cx, theme));
            });
        });
        Self::laid_out(rt)
    }

    /// Over the whole window, as a dialog is.
    fn over(width: f32, font_scale: f32, body: impl FnOnce(&mut UiContext<'_>, Theme)) -> Self {
        let mut rt = Runtime::with_viewport(Viewport { width, height: 900.0, font_scale, safe_insets: Insets::ZERO, ..Viewport::default() });
        rt.build(|cx| {
            cx.zstack(|cx| body(cx, Theme::light())).width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0));
        });
        Self::laid_out(rt)
    }

    fn laid_out(rt: Runtime) -> Self {
        let mut shown = Self { rt, layout: LayoutEngine::new() };
        shown.settle();
        shown
    }

    fn settle(&mut self) {
        let _ = self.rt.flush_mutations();
        let _ = self.layout.compute(&mut self.rt, &mut MockTextMeasurer::new());
    }

    /// Every word that is wider than its text's frame, and that a card on this screen would have room for.
    fn broken(&self) -> Vec<String> {
        self.wider_than_their_place(Fit::of(self.rt.viewport()).in_card(Theme::light()).room())
    }

    /// Every broken word, also those that no page is wide enough for.
    fn broken_on_the_page(&self) -> Vec<String> {
        self.wider_than_their_place(f32::INFINITY)
    }

    fn wider_than_their_place(&self, room: f32) -> Vec<String> {
        let vp = self.rt.viewport();
        let mut measurer = MockTextMeasurer::new();
        let mut broken = Vec::new();
        for (id, node) in self.rt.nodes() {
            let (Some(text), Some(frame)) = (node.text.as_deref(), self.layout.frame(id)) else { continue };
            let traits = TextTraits::parse(node.text_style.font_family.as_deref());
            if frame.width <= 0.0 || node.resolved_visibility(&vp).hidden || traits.max_lines == 1 {
                continue;
            }
            let size = node.resolved_font_size(&vp) * traits.effective_font_scale(vp.font_scale);
            for word in text.split_whitespace() {
                let wide = measurer.measure_with_traits(word, size, node.text_style.weight, traits, None).0;
                if wide > frame.width + 0.5 && wide <= room {
                    broken.push(format!("`{word}` of {text:?} needs {wide} and has {}", frame.width));
                }
            }
        }
        broken
    }

    /// `(label, is it selected, where)` of everything with `role`, in the order it is read out.
    fn named(&self, role: A11yRole) -> Vec<(String, bool, Frame)> {
        let mut found = Vec::new();
        let mut open = vec![self.rt.root().expect("a tree")];
        while let Some(id) = open.pop() {
            let node = self.rt.get_node(id).expect("a node");
            if node.a11y_role == role {
                let is_selected = node.a11y_state == A11yState::selected(true);
                found.push((node.a11y_label.clone().unwrap_or_default(), is_selected, self.layout.frame(id).expect("laid out")));
            }
            open.extend(node.children.iter().rev().copied());
        }
        found
    }

    fn tap(&mut self, label: &str) {
        let id = self.rt.nodes().find(|(_, node)| node.a11y_label.as_deref() == Some(label)).expect(label).0;
        assert!(self.rt.tap(id), "{label} takes a tap");
        self.settle();
    }
}

#[test]
fn a_segmented_control_is_the_same_tabs_in_one_line_and_in_several() {
    let labels = ["Checking", "Savings", "Credit", "Investments", "Cash"];
    let mut forms = Vec::new();
    for (width, scale) in SCREENS {
        let mut shown = Shown::new(width, scale, |cx, theme| {
            let picked = cx.create_signal(0usize);
            segmented_control(cx, &labels, picked, theme);
        });
        let what = format!("{width} pt at {scale}x");
        assert_eq!(shown.broken(), [""; 0], "{what}");
        shown.tap("Investments");
        let tabs = shown.named(A11yRole::Tab);
        assert_eq!(tabs.iter().map(|(label, ..)| label.as_str()).collect::<Vec<_>>(), labels, "{what}: same names, same order");
        assert_eq!(tabs.iter().map(|(_, on, _)| *on).collect::<Vec<_>>(), [false, false, false, true, false], "{what}");
        assert!(tabs.iter().all(|(_, _, frame)| frame.height >= 44.0), "{what}: {tabs:?}");
        forms.push(tabs.iter().any(|(_, _, frame)| frame.y > tabs[0].2.y));
    }
    assert!(forms.contains(&true) && forms.last() == Some(&false), "both forms were looked at: {forms:?}");
}

#[test]
fn swipe_actions_drop_their_words_and_not_their_names() {
    for (width, scale) in SCREENS {
        let shown = Shown::new(width, scale, |cx, theme| {
            let actions = vec![
                SwipeAction::new("Pause", "pause.fill", theme.warning, || {}),
                SwipeAction::delete(theme, || {}),
            ];
            swipe_action_row(cx, actions, theme, |cx| {
                cx.text("Row");
            });
        });
        assert_eq!(shown.broken(), [""; 0], "{width} pt at {scale}x");
        let names: Vec<String> = shown.named(A11yRole::Button).into_iter().map(|(name, ..)| name).collect();
        assert_eq!(names, ["Pause", "Delete"]);
        let words = shown.rt.nodes().filter(|(_, n)| matches!(n.text.as_deref(), Some("Pause" | "Delete"))).count();
        assert_eq!(words, if scale < 1.8 { 2 } else { 0 }, "{width} pt at {scale}x: both words or neither");
    }
}

#[test]
fn the_buttons_of_a_dialog_are_equal_beside_each_other_and_fill_the_card_below_each_other() {
    for (width, scale) in SCREENS {
        let shown = Shown::over(width, scale, |cx, theme| {
            let open = cx.create_signal(true);
            alert_dialog(cx, "Start over?", "Nothing can be recovered.", "Start over", open, theme, || {});
        });
        assert_eq!(shown.broken(), [""; 0], "{width} pt at {scale}x");
        let of = |label: &str| {
            let id = shown.rt.nodes().find(|(_, n)| n.text.as_deref() == Some(label)).expect(label).0;
            shown.layout.frame(id).expect("laid out")
        };
        let (cancel, confirm) = (of("Cancel"), of("Start over"));
        assert!((cancel.width - confirm.width).abs() <= 0.5, "{width} pt at {scale}x: {cancel:?} {confirm:?}");
        assert!(confirm.x > cancel.x || confirm.y >= cancel.y + cancel.height, "the order stays: {cancel:?} {confirm:?}");
    }
}

#[test]
fn a_value_goes_below_its_label_and_neither_is_broken() {
    for (width, scale) in SCREENS {
        let shown = Shown::new(width, scale, |cx, theme| {
            let (choice, day) = (cx.create_signal(0usize), cx.create_signal(CalendarDate::new(2026, 12, 9)));
            let on = cx.create_signal(true);
            key_value_row(cx, "Still to find", "$12,880.00", true, theme);
            select_picker(cx, "Account", &["Everyday checking", "Investments"], choice, theme);
            date_picker_row(cx, "Date", day, CalendarDate::new(2026, 1, 1), theme);
            ListRow::new("Transactions", theme).icon("tray").trailing_text("1,204").grouped(true).mount(cx, || {});
            toggle_switch(cx, "Carry what is left into next month", on, theme);
            cx.hstack(|cx| {
                for (name, figure) in [("Countries", "12"), ("Travelling", "2"), ("Kept", "$12.3k")] {
                    stat_tile(cx, name, figure, theme).width(Dimension::Auto).flex_grow(1.0);
                }
            })
            .flex_wrap(true)
            .gap(theme.s);
        });
        assert_eq!(shown.broken(), [""; 0], "{width} pt at {scale}x");
        let edge = width - 16.0;
        for (id, node) in shown.rt.nodes().filter(|(_, n)| n.text.is_some()) {
            let Some(frame) = shown.layout.frame(id) else { continue };
            // The strip of days scrolls, and its own test is the picker's.
            let is_day = node.text.as_deref().is_some_and(|t| t.len() <= 3);
            assert!(is_day || frame.x + frame.width <= edge + 0.5, "{width} pt at {scale}x: {:?} {frame:?}", node.text);
        }
    }
}

/// They bring a card of their own, so they stand on the page itself.
#[test]
fn a_row_gives_up_its_ornaments_before_its_word() {
    let mut forms = Vec::new();
    for (width, scale) in SCREENS {
        let shown = Shown::over(width, scale, |cx, theme| {
            PageScaffold::new(theme).mount(cx, |cx| {
                ListRow::new("Transactions", theme).icon("tray").trailing_text("1,204").mount(cx, || {});
                list_row(cx, "magnifyingglass", "Search everything", theme);
                let day = cx.create_signal(CalendarDate::new(2026, 12, 9));
                calendar_picker(cx, day, CalendarDate::new(2026, 12, 9), theme);
            });
        });
        assert_eq!(shown.broken(), [""; 0], "{width} pt at {scale}x");
        let rows = shown.named(A11yRole::Button);
        let names: Vec<&str> = rows.iter().map(|(name, ..)| name.as_str()).take(4).collect();
        assert_eq!(names, ["Transactions, 1,204", "Search everything", "Previous month", "Next month"]);
        // The chevrons of the calendar are what its buttons show, and stay.
        forms.push(shown.rt.nodes().filter(|(_, node)| node.image.is_some()).count() - 2);
    }
    assert!(forms.contains(&4) && forms.iter().any(|symbols| *symbols < 4), "with its symbol and without: {forms:?}");
}

#[test]
fn an_action_beside_a_heading_stands_in_the_middle_of_what_can_be_tapped() {
    let shown = Shown::new(393.0, 1.0, |cx, theme| {
        cx.hstack(|cx| {
            cx.text("ACCOUNTS").text_style(TextStyle::label(theme)).flex_grow(1.0);
            link_button(cx, "See all", theme).on_tap(|| {});
        })
        .flex_wrap(true)
        .align_items(Align::Center);
    });
    let of = |text: &str| {
        let id = shown.rt.nodes().find(|(_, n)| n.text.as_deref() == Some(text)).expect(text).0;
        shown.layout.frame(id).expect("laid out")
    };
    let (heading, action) = (of("ACCOUNTS"), of("See all"));
    let middle = |frame: Frame| frame.y + frame.height / 2.0;
    assert!((middle(heading) - middle(action)).abs() <= 0.5, "{heading:?} {action:?}");
    let button = &shown.named(A11yRole::Button)[0];
    assert!(button.0 == "See all" && button.2.height >= 44.0 && button.2.width >= 44.0, "{button:?}");
    assert!((button.2.x + button.2.width - action.x - action.width).abs() <= 0.5, "it ends where the row ends");
}

#[test]
fn a_strip_that_scrolls_sideways_goes_from_edge_to_edge_and_begins_in_line_with_the_page() {
    for (width, scale) in SCREENS {
        let mut ids = None;
        let shown = Shown::over(width, scale, |cx, theme| {
            PageScaffold::new(theme).mount(cx, |cx| {
                let heading = cx.text("ACCOUNTS").id();
                let mut first = None;
                let margin = Fit::of(cx.viewport()).margin();
                let strip = cx.scroll_view(ScrollAxis::Horizontal, |cx| {
                    for _ in 0..4 {
                        let card = cx.view(|_| {}).width(Dimension::Px(400.0)).height(Dimension::Px(60.0)).flex_shrink(0.0).id();
                        first.get_or_insert(card);
                    }
                });
                ids = Some((heading, edge_to_edge(strip, margin).id(), first.expect("a card")));
            });
        });
        let (heading, strip, card) = ids.expect("built");
        let of = |id| shown.layout.frame(id).expect("laid out");
        assert_eq!((of(strip).x, of(strip).width), (0.0, width), "{width} pt at {scale}x");
        assert!((of(card).x - of(heading).x).abs() < 0.5, "{width} pt at {scale}x");
    }
}

#[test]
fn a_title_is_whole_at_the_largest_type() {
    for (width, scale) in SCREENS {
        for title in ["New transaction", "Documents", "Insights", "Emergency fund"] {
            let shown = Shown::over(width, scale, |cx, theme| {
                PageScaffold::new(theme).mount_with_large_title(cx, title, |cx| {
                    app_bar_with_back(cx, title, theme, || {});
                    empty_state(cx, "tray", title, "Nothing here yet.", theme, |_| {});
                });
            });
            assert_eq!(shown.broken_on_the_page(), [""; 0], "{title} on {width} pt at {scale}x");
        }
    }
}

/// The pill was moved by an effect that ran before the first layout, when nothing had a width: a form that opened on "Monthly"
/// showed "Weekly" until it was touched.
#[test]
fn the_pill_of_a_segmented_control_is_on_the_choice_from_the_first_frame_on() {
    use scion_layout::motion;
    for direction in [LayoutDirection::Ltr, LayoutDirection::Rtl] {
        for (width, scale) in [(393.0, 1.0), (393.0, 1.75), (834.0, 2.0)] {
            motion::set_played(true);
            let _ = motion::drain();
            let mut picked = None;
            let vp = Viewport { width, height: 900.0, font_scale: scale, direction, safe_insets: Insets::ZERO, ..Viewport::default() };
            let mut rt = Runtime::with_viewport(vp);
            rt.build(|cx| {
                let theme = Theme::light();
                let choice = cx.create_signal(2usize);
                picked = Some(choice);
                PageScaffold::new(theme).mount(cx, |cx| {
                    segmented_control(cx, &["Day", "Week", "Month"], choice, theme);
                });
            });
            let mut shown = Shown::laid_out(rt);
            let choice = picked.expect("built");
            let mut moved = 0.0;
            for index in [2, 0, 1] {
                if choice.get_untracked() != index {
                    shown.tap(["Day", "Week", "Month"][index]);
                }
                let (thumb, _) = shown.rt.nodes().find(|(_, n)| n.tag.as_deref() == Some("segmented-thumb")).expect("a pill");
                for command in motion::drain() {
                    if let (true, motion::MotionKind::Animate { to, .. }) = (command.node == thumb, command.kind) {
                        moved = to.translate_x;
                    }
                }
                let (pill, tab) = (shown.layout.frame(thumb).expect("laid out"), shown.named(A11yRole::Tab)[index].2);
                let what = format!("{direction:?} {width} pt at {scale}x, {index}: {pill:?} moved by {moved}, {tab:?}");
                assert!((pill.x + moved - tab.x).abs() < 1.0 && (pill.width - tab.width).abs() < 1.0, "{what}");
                assert!((pill.height - tab.height).abs() < 1.0, "as high as the label makes it: {what}");
            }
            motion::set_played(false);
        }
    }
}

/// Apple draws a bold "100%" with digits of one width at 3.07 times the font size. The mock takes less, so this asks for the size.
#[test]
fn a_full_ring_has_room_for_its_figure_at_every_type_size() {
    for size in [56.0, 72.0, 132.0] {
        for (width, scale) in SCREENS {
            let shown = Shown::new(width, scale, |cx, theme| {
                let full = cx.create_signal(1.0f32);
                progress_ring(cx, full, size, "", theme);
            });
            let (_, figure) = shown.rt.nodes().find(|(_, n)| n.text.as_deref() == Some("100%")).expect("a figure");
            let traits = TextTraits::parse(figure.text_style.font_family.as_deref());
            let drawn = 3.07 * figure.text_style.font_size * traits.effective_font_scale(scale);
            let inside = size - 2.0 * scion_ui::controls::ring_label_inset(size);
            assert!(drawn <= inside + 0.1, "a ring of {size} at {scale}x: {drawn} in {inside}");
        }
    }
}

/// A full-width button has the page and no more. A word that did not fit was broken, or left out in its middle by UIKit.
#[test]
fn a_button_stops_growing_where_its_longest_word_fills_the_page() {
    for (width, scale) in SCREENS {
        let mut rt = Runtime::with_viewport(Viewport { width, height: 900.0, font_scale: scale, safe_insets: Insets::ZERO, ..Viewport::default() });
        rt.build(|cx| {
            let theme = Theme::light();
            PageScaffold::new(theme).mount(cx, |cx| {
                Button::new("Manage subscription", theme).mount(cx, || {});
                Button::new("Buy", theme).mount(cx, || {});
            });
        });
        let shown = Shown::laid_out(rt);
        assert_eq!(shown.broken_on_the_page(), [""; 0], "{width} pt at {scale}x");
        let limit = |label: &str| {
            let (_, node) = shown.rt.nodes().find(|(_, node)| node.text.as_deref() == Some(label)).expect(label);
            TextTraits::parse(node.text_style.font_family.as_deref()).max_font_scale
        };
        assert_eq!(limit("Buy"), None, "a short word grows as far as any text");
        assert!(scale > 1.0 || limit("Manage subscription").is_none(), "nothing changes at the usual size");
    }
}

/// Labels in scripts without spaces, about as wide as the English one.
const LABELS: [&str; 4] =
    ["Notifications and privacy", "通知とプライバシーの設定を変更する画面へ", "通知与隐私设置以及更多的个人偏好选项", "การแจ้งเตือนและความเป็นส่วนตัวของคุณ"];

/// The whole label was taken for one word, which left no room for the symbol and the chevron at the usual size.
#[test]
fn a_row_keeps_its_symbol_and_its_chevron_in_every_script() {
    for label in LABELS {
        let mut rt = Runtime::with_viewport(Viewport { width: 393.0, height: 900.0, ..Viewport::default() });
        rt.build(|cx| {
            list_row(cx, "bell.fill", label, Theme::light());
        });
        let symbols = rt.nodes().filter(|(_, n)| n.kind == WidgetKind::Image).count();
        assert_eq!(symbols, 2, "{label}");
    }
}

/// And as a title it never grew with the user's type.
#[test]
fn a_title_grows_with_the_type_in_every_script() {
    let viewport = Viewport { width: 393.0, height: 900.0, font_scale: 3.1, ..Viewport::default() };
    for label in LABELS {
        let style = title_that_fits(viewport, TextStyle::title(Theme::light()), label);
        assert!(style.max_scale.is_none_or(|most| most > 1.4), "{label}: {:?}", style.max_scale);
    }
}
