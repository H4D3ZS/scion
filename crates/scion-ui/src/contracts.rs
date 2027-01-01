//! One row for each component: an example that runs, and the names people try that are not there.
//!
//! The row is the one source. The tools print the example beside the signature, answer a wrong name with the right one, and **measure**
//! the rest from the example itself: what it announces, how high what takes taps is, and which platforms draw it. So nobody writes those
//! down, and nobody can write them down wrong.
//!
//! An example is a function `shows_<component>` that uses the prelude and nothing else, as an app would. It is as short as a person
//! would write it, with a label that says something. Only the tools have this module: no app contains it (the feature `contracts`).
//!
//! A new component without a row fails `every_component_has_a_row_or_is_known_to_lack_one`, in the tools.

use crate::prelude::*;

/// One component.
#[derive(Clone, Copy, Debug)]
pub struct Contract {
    /// The function or the builder, as the prelude has it.
    pub name: &'static str,
    /// Its example.
    pub shows: fn(&mut UiContext<'_>, Theme),
    /// Names and calls that are not there, and what to write.
    pub not: &'static [(&'static str, &'static str)],
}

macro_rules! rows {
    ($($name:ident = $shows:ident $([$($wrong:literal => $right:literal),+ $(,)?])?),+ $(,)?) => {
        /// Every row.
        pub const ALL: &[Contract] = &[$(Contract { name: stringify!($name), shows: $shows, not: &[$($(($wrong, $right)),+)?] }),+];
    };
}

rows![
    accordion = shows_accordion,
    action_sheet = shows_action_sheet ["ActionSheet" => "action_sheet(cx, visible, title, vec![SheetAction::new(..)], theme)"],
    AlertDialog = shows_alert_dialog ["ConfirmDialog" => "AlertDialog::new(title, message, theme)", "confirm_dialog" => "AlertDialog::new(title, message, theme)"],
    app_bar_with_back = shows_app_bar_with_back,
    avatar = shows_avatar ["Avatar::new" => "avatar(cx, \"AL\", 48.0, theme)"],
    badge = shows_badge,
    bar_chart = shows_bar_chart ["BarChart" => "bar_chart(cx, &bars, height, theme)"],
    BottomSheet = shows_bottom_sheet,
    Carousel = shows_carousel,
    checkbox = shows_checkbox,
    chip = shows_chip,
    data_table = shows_data_table ["TableColumn::new" => "TableColumn::text(\"Name\") or TableColumn::numeric(\"Total\")"],
    divider = shows_divider,
    donut_chart = shows_donut_chart ["pie_chart" => "donut_chart(cx, &segments, size, title, value, theme)", "PieChart" => "donut_chart(cx, &segments, size, title, value, theme)"],
    empty_state = shows_empty_state ["ErrorState" => "empty_state(cx, icon, title, subtitle, theme, |cx| ..) with a button that tries again", "error_state" => "empty_state(cx, icon, title, subtitle, theme, |cx| ..) with a button that tries again", "EmptyState" => "empty_state(cx, icon, title, subtitle, theme, |cx| ..)"],
    filter_chip_rail = shows_filter_chip_rail,
    form_field = shows_form_field,
    icon_button = shows_icon_button ["IconButton" => "icon_button(cx, symbol, label, tint, theme)"],
    key_value_row = shows_key_value_row,
    line_chart = shows_line_chart ["LineChart" => "line_chart(cx, &labels, &series, height, theme)"],
    line_chart_from_zero = shows_line_chart_from_zero,
    link_button = shows_link_button,
    ListRow = shows_list_row ["ListTile" => "ListRow::new(label, theme)", "list_tile" => "ListRow::new(label, theme)"],
    MasterDetail = shows_master_detail ["SplitView" => "MasterDetail::new(theme)", "split_view" => "MasterDetail::new(theme)"],
    native_context_menu = shows_native_context_menu ["ContextMenu" => "native_context_menu(cx, label, open, anchor, &items, theme, |i| ..)"],
    native_date_picker = shows_native_date_picker ["date_picker" => "native_date_picker(cx, label, day, first..=last, theme)", "DatePicker" => "native_date_picker(cx, label, day, first..=last, theme)"],
    native_dropdown_menu = shows_native_dropdown_menu,
    native_select_picker = shows_native_select_picker,
    native_stepper = shows_native_stepper ["quantity_picker" => "native_stepper(cx, label, value, min, max, theme)"],
    native_time_picker = shows_native_time_picker ["TimePicker" => "native_time_picker(cx, label, time, theme)"],
    otp_pin_input = shows_otp_pin_input ["otp_input" => "otp_pin_input(cx, code, 6, theme)", "OtpInput" => "otp_pin_input(cx, code, 6, theme)", "PinInput" => "otp_pin_input(cx, code, 6, theme)"],
    password_field = shows_password_field,
    ProgressBar = shows_progress_bar,
    progress_ring = shows_progress_ring,
    pull_to_refresh = shows_pull_to_refresh ["PullToRefresh" => "pull_to_refresh(cx, refreshing, || .., |cx| ..)", "RefreshControl" => "pull_to_refresh(cx, refreshing, || .., |cx| ..)"],
    radio_group = shows_radio_group,
    review_summary = shows_review_summary ["star_rating" => "review_summary(cx, stats, theme)", "RatingBar" => "review_summary(cx, stats, theme)"],
    SearchBar = shows_search_bar,
    SegmentedControl = shows_segmented_control ["native_segmented_control" => "SegmentedControl::new(&segments, theme).mount_native(cx, label, selected)"],
    skeleton = shows_skeleton ["skeleton_list" => "skeleton(cx, width, height, theme) once for each row", "Skeleton" => "skeleton(cx, width, height, theme)"],
    StatTile = shows_stat_tile,
    status_pill = shows_status_pill,
    StatusBanner = shows_status_banner ["error_banner" => "StatusBanner::danger(message, theme).mount(cx)"],
    swipe_action_row = shows_swipe_action_row ["swipeable_row" => "swipe_action_row(cx, vec![SwipeAction::delete(..)], theme, |cx| ..)", "SwipeableRow" => "swipe_action_row(cx, vec![SwipeAction::delete(..)], theme, |cx| ..)", "Dismissible" => "swipe_action_row(cx, vec![SwipeAction::delete(..)], theme, |cx| ..)"],
    text_area = shows_text_area,
    text_field = shows_text_field ["TextField" => "text_field(cx, label, placeholder, text, theme)"],
    toast_host = shows_toast_host ["ToastQueue::new" => "ToastQueue::create(cx)", "ToastQueue::mount" => "toast_host(cx, queue, theme)", "toast_queue" => "toast_host(cx, queue, theme)", "snackbar" => "ToastQueue::create(cx) and toast_host(cx, queue, theme)"],
    toggle_switch = shows_toggle_switch,
    VirtualList = shows_virtual_list ["FlatList" => "VirtualList::builder(count, height).build(cx, |cx, index| ..)", "ListView" => "VirtualList::builder(count, height).build(cx, |cx, index| ..)"],
];

/// The row of `name`, or of the builder whose member it is.
#[must_use]
pub fn of(name: &str) -> Option<&'static Contract> {
    ALL.iter().find(|row| row.name == name)
}

/// What to write for a name that is not there.
#[must_use]
pub fn instead_of(wrong: &str) -> Option<&'static str> {
    let wrong = wrong.trim_start_matches("scion::prelude::").trim_end_matches("()");
    ALL.iter().flat_map(|row| row.not).find(|(name, _)| *name == wrong).map(|(_, right)| *right)
}

fn shows_accordion(cx: &mut UiContext<'_>, theme: Theme) {
    let open = cx.use_state(0u64); // a bit for each section
    accordion(cx, &["Delivery", "Returns"], open, true, theme, move |cx, section| {
        let text = if section == 0 { "Two to four days." } else { "Free for thirty days." };
        cx.text(text).text_style(TextStyle::body(theme));
    });
}

fn shows_action_sheet(cx: &mut UiContext<'_>, theme: Theme) {
    let open = cx.use_state(false);
    button(cx, "More", ButtonVariant::Secondary, theme).on_tap(move || open.set(true));
    let actions = vec![SheetAction::new("Share", || {}), SheetAction::new("Delete", || {}).destructive()];
    action_sheet(cx, open, "Order 42", actions, theme);
}

fn shows_alert_dialog(cx: &mut UiContext<'_>, theme: Theme) {
    let asking = cx.use_state(false);
    button(cx, "Delete", ButtonVariant::Destructive, theme).on_tap(move || asking.set(true));
    AlertDialog::new("Delete this order?", "You cannot undo this.", theme)
        .confirm_label("Delete")
        .cancel_label("Keep")
        .destructive(true)
        .mount(cx, asking, || { /* delete it */ });
}

fn shows_app_bar_with_back(cx: &mut UiContext<'_>, theme: Theme) {
    app_bar_with_back(cx, "Order 42", theme, || { /* router.pop() */ });
}

fn shows_avatar(cx: &mut UiContext<'_>, theme: Theme) {
    avatar(cx, "AL", 48.0, theme).a11y_label("Ada Lovelace");
}

fn shows_badge(cx: &mut UiContext<'_>, theme: Theme) {
    badge(cx, "New", theme.accent, theme.accent_ink, theme);
}

fn shows_bar_chart(cx: &mut UiContext<'_>, theme: Theme) {
    let bars = [ChartBar::new("Nov", 2_100.0), ChartBar::new("Dec", 2_600.0)];
    bar_chart(cx, &bars, 220.0, theme).a11y_label("Sales of November and December");
}

fn shows_bottom_sheet(cx: &mut UiContext<'_>, theme: Theme) {
    let open = cx.use_state(false);
    button(cx, "Filter", ButtonVariant::Secondary, theme).on_tap(move || open.set(true));
    BottomSheet::new(theme).title("Filter").mount(cx, open, move |cx| {
        cx.text("What is in the sheet").text_style(TextStyle::body(theme));
    });
}

fn shows_carousel(cx: &mut UiContext<'_>, theme: Theme) {
    let active = cx.use_state(0usize);
    Carousel::new(2, 180.0, theme).mount(cx, active, move |cx| {
        for title in ["Spring", "Summer"] {
            cx.vstack(move |cx| {
                cx.text(title).text_style(TextStyle::title(theme));
            })
            .width(Dimension::Percent(100.0))
            .flex_shrink(0.0);
        }
    });
}

fn shows_checkbox(cx: &mut UiContext<'_>, theme: Theme) {
    let agreed = cx.use_state(false);
    checkbox(cx, "I agree to the terms", agreed, theme);
}

fn shows_chip(cx: &mut UiContext<'_>, theme: Theme) {
    chip(cx, "Size 42", true, theme).on_tap(|| {});
}

fn shows_data_table(cx: &mut UiContext<'_>, theme: Theme) {
    let columns = [TableColumn::text("Month"), TableColumn::numeric("Orders")];
    let rows = [vec!["November".to_string(), "210".to_string()], vec!["December".to_string(), "260".to_string()]];
    data_table(cx, &columns, &rows, theme);
}

fn shows_divider(cx: &mut UiContext<'_>, theme: Theme) {
    divider(cx, theme);
}

fn shows_donut_chart(cx: &mut UiContext<'_>, theme: Theme) {
    let segments = [DonutSegment::new("Shoes", 60.0, theme.accent), DonutSegment::new("Books", 40.0, theme.success)];
    donut_chart(cx, &segments, 160.0, "Orders", "100", theme).a11y_label("60 shoes and 40 books");
}

fn shows_empty_state(cx: &mut UiContext<'_>, theme: Theme) {
    empty_state(cx, "wifi.slash", "Orders did not load", "Check the connection and try again.", theme, move |cx| {
        button(cx, "Try again", ButtonVariant::Primary, theme).on_tap(|| { /* query.reload(..) */ });
    });
}

fn shows_filter_chip_rail(cx: &mut UiContext<'_>, theme: Theme) {
    let selected = cx.use_state(0usize);
    filter_chip_rail(cx, &["All", "Shoes", "Books"], selected, theme);
}

fn shows_form_field(cx: &mut UiContext<'_>, theme: Theme) {
    let code = cx.use_state(String::new());
    let error = cx.use_derived(move || code.with(String::is_empty).then(|| "Enter the code".to_string()));
    form_field(cx, "Voucher", error, theme, move |cx| {
        cx.text_input(code).placeholder("WELCOME10").a11y_label("Voucher").min_height(theme.min_hit);
    });
}

fn shows_icon_button(cx: &mut UiContext<'_>, theme: Theme) {
    icon_button(cx, "heart", "Save", theme.accent, theme).on_tap(|| {});
}

fn shows_key_value_row(cx: &mut UiContext<'_>, theme: Theme) {
    key_value_row(cx, "Total", money(12_990, "$"), true, theme);
}

fn shows_line_chart(cx: &mut UiContext<'_>, theme: Theme) {
    let series = [LineSeries::new("Temperature", vec![12.0, 15.0, 11.0])];
    line_chart(cx, &["Mon", "Tue", "Wed"], &series, 200.0, theme).a11y_label("12, 15 and 11 degrees");
}

fn shows_line_chart_from_zero(cx: &mut UiContext<'_>, theme: Theme) {
    let series = [LineSeries::new("Orders", vec![210.0, 240.0, 260.0])];
    line_chart_from_zero(cx, &["Oct", "Nov", "Dec"], &series, 200.0, theme).a11y_label("210, 240 and 260 orders");
}

fn shows_link_button(cx: &mut UiContext<'_>, theme: Theme) {
    link_button(cx, "See all", theme).on_tap(|| {});
}

fn shows_list_row(cx: &mut UiContext<'_>, theme: Theme) {
    ListRow::new("Sneakers", theme).icon("bag").subtitle("Arrives on Friday").trailing_text("$129.90").mount(cx, || { /* open it */ });
}

fn shows_master_detail(cx: &mut UiContext<'_>, theme: Theme) {
    let chosen = cx.use_state("Nothing chosen");
    MasterDetail::new(theme).mount(
        cx,
        move |cx| {
            list_row(cx, "bag", "Sneakers", theme).on_tap(move || chosen.set("Sneakers"));
        },
        move |cx| {
            cx.reactive_text(move || chosen.get().to_string()).text_style(TextStyle::title(theme));
        },
    );
}

fn shows_native_context_menu(cx: &mut UiContext<'_>, theme: Theme) {
    let open = cx.use_state(false);
    let row = list_row(cx, "doc", "Invoice", theme).on_long_press(move || open.set(true)).id();
    let items = [MenuItem::new("Rename").icon("pencil"), MenuItem::new("Delete").icon("trash").destructive()];
    native_context_menu(cx, "Invoice", open, row, &items, theme, |_item| { /* 0 is Rename */ });
}

fn shows_native_date_picker(cx: &mut UiContext<'_>, theme: Theme) {
    let today = CalendarDate::new(2027, 1, 1);
    let day = cx.use_state(today.add_days(1));
    native_date_picker(cx, "Delivery", day, today..=today.add_days(60), theme);
}

fn shows_native_dropdown_menu(cx: &mut UiContext<'_>, theme: Theme) {
    let open = cx.use_state(false);
    let sort = button(cx, "Sort", ButtonVariant::Secondary, theme).on_tap(move || open.set(true)).id();
    native_dropdown_menu(cx, "Sort", open, sort, &[MenuItem::new("Newest"), MenuItem::new("Cheapest")], theme, |_item| {});
}

fn shows_native_select_picker(cx: &mut UiContext<'_>, theme: Theme) {
    let size = cx.use_state(0usize);
    native_select_picker(cx, "Size", &["41", "42", "43"], size, theme);
}

fn shows_native_stepper(cx: &mut UiContext<'_>, theme: Theme) {
    let quantity = cx.use_state(1u8);
    native_stepper(cx, "Quantity", quantity, 1, 99, theme);
}

fn shows_native_time_picker(cx: &mut UiContext<'_>, theme: Theme) {
    let time = cx.use_state(TimeOfDay::new(18, 30));
    native_time_picker(cx, "Reminder", time, theme);
}

fn shows_otp_pin_input(cx: &mut UiContext<'_>, theme: Theme) {
    let code = cx.use_state(String::new());
    otp_pin_input(cx, code, 6, theme);
}

fn shows_password_field(cx: &mut UiContext<'_>, theme: Theme) {
    let password = cx.use_state(String::new());
    password_field(cx, "Password", "At least 8 characters", password, theme);
}

fn shows_progress_bar(cx: &mut UiContext<'_>, theme: Theme) {
    let done = cx.use_state(0.4f32); // from 0 to 1
    ProgressBar::mount_reactive(cx, "Uploading", done, theme);
}

fn shows_progress_ring(cx: &mut UiContext<'_>, theme: Theme) {
    let done = cx.use_state(0.4f32);
    progress_ring(cx, done, 96.0, "Steps", theme);
}

fn shows_pull_to_refresh(cx: &mut UiContext<'_>, theme: Theme) {
    let refreshing = cx.use_state(false);
    pull_to_refresh(cx, refreshing, || { /* query.reload(..), then refreshing.set(false) */ }, move |cx| {
        cx.text("The newest first").text_style(TextStyle::body(theme));
    });
}

fn shows_radio_group(cx: &mut UiContext<'_>, theme: Theme) {
    let chosen = cx.use_state(0usize);
    radio_group(cx, &["Standard", "Express"], chosen, theme);
}

fn shows_review_summary(cx: &mut UiContext<'_>, theme: Theme) {
    // 4.6 of 5; how many gave 5, 4, 3, 2 and 1 stars; 90 % bought it.
    review_summary(cx, ReviewStats { average_tenths: 46, histogram: [80, 12, 5, 2, 1], verified_pct: 90 }, theme);
}

fn shows_search_bar(cx: &mut UiContext<'_>, theme: Theme) {
    let query = cx.use_state(String::new());
    SearchBar::new("Search products", theme).show_cancel(false).mount_native(cx, query, || {});
}

fn shows_segmented_control(cx: &mut UiContext<'_>, theme: Theme) {
    let selected = cx.use_state(0usize);
    SegmentedControl::new(&["System", "Light", "Dark"], theme).mount_native(cx, "Appearance", selected);
}

fn shows_skeleton(cx: &mut UiContext<'_>, theme: Theme) {
    for _ in 0..3 {
        skeleton(cx, Dimension::Percent(100.0), 56.0, theme);
    }
}

fn shows_stat_tile(cx: &mut UiContext<'_>, theme: Theme) {
    StatTile::new("Orders", "260", theme).caption("This month").mount(cx);
}

fn shows_status_pill(cx: &mut UiContext<'_>, theme: Theme) {
    status_pill(cx, "Paid", Tone::Success, theme);
}

fn shows_status_banner(cx: &mut UiContext<'_>, theme: Theme) {
    StatusBanner::danger("The card was declined.", theme).title("Not paid").mount(cx);
}

fn shows_swipe_action_row(cx: &mut UiContext<'_>, theme: Theme) {
    let delete = SwipeAction::delete(theme, || { /* ask, then delete */ });
    swipe_action_row(cx, vec![delete], theme, move |cx| {
        ListRow::new("Sneakers", theme).chevron(false).mount(cx, || {});
    });
}

fn shows_text_area(cx: &mut UiContext<'_>, theme: Theme) {
    let note = cx.use_state(String::new());
    text_area(cx, "Note", "Leave it at the door", note, theme);
}

fn shows_text_field(cx: &mut UiContext<'_>, theme: Theme) {
    let city = cx.use_state(String::new());
    text_field(cx, "City", "Manila", city, theme);
}

fn shows_toast_host(cx: &mut UiContext<'_>, theme: Theme) {
    let toasts = ToastQueue::create(cx);
    button(cx, "Archive", ButtonVariant::Secondary, theme).on_tap(move || {
        toasts.show_with_action(StatusKind::Info, "Order archived", 5_000, "Undo", || { /* bring it back */ });
    });
    toast_host(cx, toasts, theme);
}

fn shows_toggle_switch(cx: &mut UiContext<'_>, theme: Theme) {
    let on = cx.use_state(true);
    toggle_switch(cx, "Notifications", on, theme);
}

fn shows_virtual_list(cx: &mut UiContext<'_>, theme: Theme) {
    let names = cx.use_state(vec!["Sneakers".to_string(), "Mug".to_string()]);
    VirtualList::builder(move || names.with(Vec::len), 56.0).build(cx, move |cx, index| {
        cx.reactive_text(move || names.with(|all| all.get(index.get()).cloned().unwrap_or_default())).text_style(TextStyle::body(theme));
    });
}
