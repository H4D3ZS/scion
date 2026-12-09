//! Copy-paste recipes for the most-used widgets and domain blocks.
//!
//! Every example compiles and runs headlessly as a doctest, so they stay correct as Scion moves.
//! In an app, the body goes inside `rt.build(|cx| { ... })` in your `build_app`.
//!
//! ## 1. State, derived values and effects (`useState` / `useMemo` / `useEffect`)
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Editorial.resolve(cx);
//! let qty = cx.use_state(1u8);
//! let total = cx.use_derived(move || format!("${}.00", u32::from(qty.get()) * 24));
//! cx.use_effect(move || println!("quantity is now {}", qty.get()));
//! Row::new(cx, move |cx| {
//!     stepper(cx, qty, 1, 9, theme);
//!     Spacer::new(cx);
//!     cx.reactive_text(move || total.get()).text_style(TextStyle::title(theme));
//! });
//! # });
//! ```
//!
//! ## 2. Buttons and `Pressable`
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Shadcn.resolve(cx);
//! Row::new(cx, move |cx| {
//!     button(cx, "Save", ButtonVariant::Primary, theme).on_tap(|| {});
//!     button(cx, "Cancel", ButtonVariant::Ghost, theme).on_tap(|| {});
//!     Pressable::new(cx, |cx| { Icon::system("ellipsis", 20.0, theme.ink).mount(cx); })
//!         .a11y_label("More")
//!         .touch_feedback(theme)
//!         .on_tap(|| {});
//! })
//! .gap(theme.s);
//! # });
//! ```
//!
//! ## 3. Forms: `text_field` with live validation
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Fintech.resolve(cx);
//! let email = cx.use_state(String::new());
//! let valid = cx.use_derived(move || email.with(|e| e.contains('@')));
//! Column::new(cx, move |cx| {
//!     text_field(cx, "Email", "you@example.com", email, theme);
//!     button(cx, "Continue", ButtonVariant::Primary, theme)
//!         .reactive(move |patch| patch.set_opacity(if valid.get() { 1.0 } else { 0.5 }));
//! })
//! .gap(theme.m);
//! # });
//! ```
//!
//! ## 4. Page layout: `PageScaffold`, `app_bar` and `card`
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Warm.resolve(cx);
//! PageScaffold::new(theme).mount(cx, move |cx| {
//!     app_bar(cx, "Settings", theme, None::<fn()>);
//!     card(cx, theme, |cx| {
//!         cx.text("Account").text_style(TextStyle::title(theme));
//!         cx.text("Signed in as Ada").text_style(TextStyle::body(theme));
//!     });
//! });
//! # });
//! ```
//!
//! ## 5. Bottom navigation: `tab_dock`
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Social.resolve(cx);
//! let tab = cx.use_state(0usize);
//! tab_dock(
//!     cx,
//!     &[("house", "Home"), ("magnifyingglass", "Search"), ("person", "Profile")],
//!     theme,
//!     move |i| tab.get() == i,
//!     move |i| tab.set(i),
//! );
//! # });
//! ```
//!
//! ## 6. Settings rows: `list_row` and `toggle_switch`
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Midnight.resolve(cx);
//! let alerts = cx.use_state(true);
//! card(cx, theme, move |cx| {
//!     list_row(cx, "bell", "Notifications", theme).on_tap(|| {});
//!     toggle_switch(cx, "Price alerts", alerts, theme);
//! });
//! # });
//! ```
//!
//! ## 7. Sheets and modals: `BottomSheet` and `Modal`
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Material3.resolve(cx);
//! let (sheet, dialog) = (cx.use_state(false), cx.use_state(false));
//! button(cx, "Filters", ButtonVariant::Secondary, theme).on_tap(move || sheet.set(true));
//! BottomSheet::new(theme).title("Filters").mount(cx, sheet, |cx| {
//!     cx.text("Price, size, color…");
//! });
//! Modal::new(theme).mount(cx, dialog, move |cx| {
//!     cx.text("Delete this draft?").text_style(TextStyle::title(theme));
//!     button(cx, "Delete", ButtonVariant::Destructive, theme).on_tap(move || dialog.set(false));
//! });
//! # });
//! ```
//!
//! ## 8. Long lists: `VirtualList` (`FlatList` / `ListView.builder`)
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Editorial.resolve(cx);
//! let rows: Vec<String> = (1..=5_000).map(|i| format!("Order #{i}")).collect();
//! let count = rows.len();
//! VirtualList::builder(move || count, 52.0).gap(1.0).build(cx, move |cx, index| {
//!     let rows = rows.clone();
//!     cx.reactive_text(move || rows[index.get()].clone())
//!         .text_style(TextStyle::body(theme));
//! });
//! # });
//! ```
//!
//! ## 9. Social: `story_rail` and `post_card`
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Social.resolve(cx);
//! story_rail(cx, &[StoryItem::new("Jules", "JL"), StoryItem::new("Mika", "MK")], theme, |_| {});
//! let post = Post {
//!     author: "Jules Laurent".into(), handle: "jules".into(), initials: "JL".into(),
//!     time: "1h".into(), body: "Fog finally lifted at mile six.".into(),
//!     media: Vec::new(), likes: 12, comments: 3, shares: 1,
//! };
//! let (liked, saved) = (cx.use_state(false), cx.use_state(false));
//! post_card(cx, &post, liked, saved, theme);
//! # });
//! ```
//!
//! ## 10. Commerce: `listing_card`
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Editorial.resolve(cx);
//! let shoe = Listing::new("Pegasus 41", "Nike", "$139.00", "shoe");
//! let (favorite, colorway) = (cx.use_state(false), cx.use_state(0usize));
//! let bag = cx.use_state(0u32);
//! listing_card(cx, &shoe, favorite, colorway, theme, || {}, move || bag.update(|n| *n += 1));
//! # });
//! ```
//!
//! ## 11. Chat: `message_bubble` and `chat_input_dock`
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Social.resolve(cx);
//! let draft = cx.use_state(String::new());
//! Column::new(cx, move |cx| {
//!     message_bubble(cx, "See you at 6?", MessageDirection::Incoming, GroupPosition::Single,
//!         Some("5:58"), None, theme);
//!     message_bubble(cx, "On my way", MessageDirection::Outgoing, GroupPosition::Single,
//!         Some("5:59"), Some(Receipt::Read), theme);
//!     chat_input_dock(cx, draft, theme, || {}, move |_text| draft.set(String::new()));
//! });
//! # });
//! ```
//!
//! ## 12. Dashboard: `metric_card`
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Fintech.resolve(cx);
//! let revenue = Metric::new("Revenue", "$48,210", "+12.4%", Trend::Up, &[3.0, 4.0, 3.5, 5.0, 6.2]);
//! ResponsiveGrid::with_min_width(160.0).mount(cx, move |cx| {
//!     metric_card(cx, &revenue, theme);
//! });
//! # });
//! ```
//!
//! ## 13. Command palette (⌘K)
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Shadcn.resolve(cx);
//! let open = cx.use_state(false);
//! let commands = [
//!     Command::new("new", "New invoice", "Create").shortcut("⌘N"),
//!     Command::new("dark", "Toggle dark mode", "Appearance").keywords(&["theme", "night"]),
//! ];
//! command_palette(cx, open, &commands, theme, |id| println!("run {id}"));
//! # });
//! ```
//!
//! ## 14. Animation: springs and touch physics
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Material3.resolve(cx);
//! let dot = cx.view(|_| {}).width(Dimension::Px(44.0)).height(Dimension::Px(44.0))
//!     .corner_radius(22.0).background(theme.accent).id();
//! let open = cx.use_state(false);
//! button(cx, "Move", ButtonVariant::Primary, theme).interactive_press().on_tap(move || {
//!     open.update(|o| *o = !*o);
//!     let x = if open.get_untracked() { 120.0 } else { 0.0 };
//!     animate_to(dot, MotionTransform { translate_x: x, ..MotionTransform::IDENTITY }, Spring::spatial());
//! });
//! # });
//! ```
//!
//! ## 15. Shaders and glass
//! ```
//! use scion::prelude::*;
//! # Runtime::new().build(|cx| {
//! let theme = Preset::Midnight.resolve(cx);
//! cx.vstack(move |cx| {
//!     cx.text("Aurora").text_style(TextStyle::display(theme));
//!     cx.hstack(|cx| { cx.text("Frosted"); })
//!         .padding(Theme::inset(theme.m))
//!         .corner_radius(20.0)
//!         .glass_blur(GlassBlur::Clear);
//! })
//! .padding(Theme::inset(theme.xl))
//! .corner_radius(28.0)
//! .shader(Shader::aurora_from(&theme));
//! # });
//! ```
