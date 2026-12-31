use scion::prelude::*;

/// Navigation destinations: `(symbol, label)`.
const TABS: [(&str, &str); 4] = [
    ("house.fill", "Feed"),
    ("magnifyingglass", "Explore"),
    ("bubble.left.and.bubble.right.fill", "Inbox"),
    ("person.fill", "Profile"),
];

/// Constructs `__SCION_APP_NAME__`: a social feed on Scion's first-party social and chat
/// blocks, with adaptive navigation (bottom glass dock on phones, side rail on tablets).
///
/// **`scion verify` looks at the first tab and at no other.** A signal chooses the tab here, and only the routes of a router can be
/// opened one by one. To have every screen looked at, make them routes and list them in `Route::every_route`, as an app from
/// `scion new` without `--template` does.
pub fn build_app(rt: &mut Runtime) {
    let theme = Theme::preset(Preset::Social, rt.viewport().dark_mode);
    let tab = rt.create_signal(0usize);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            adaptive_nav(
                cx,
                "__SCION_APP_NAME__",
                &TABS,
                theme,
                move |i| tab.get() == i,
                move |i| tab.set(i),
                move |cx| {
                    page(cx, 0, tab, theme, move |cx| feed(cx, theme));
                    page(cx, 1, tab, theme, move |cx| explore(cx, theme));
                    page(cx, 2, tab, theme, move |cx| inbox(cx, theme));
                    page(cx, 3, tab, theme, move |cx| profile(cx, theme));
                },
            );
        })
        .background(theme.surface)
        .avoid_keyboard(KeyboardBehavior::PadBottom);
    });
}

/// A tab page: a responsive `PageScaffold` shown while its tab is active.
fn page(
    cx: &mut UiContext<'_>,
    index: usize,
    tab: Signal<usize>,
    theme: Theme,
    body: impl FnOnce(&mut UiContext<'_>),
) {
    PageScaffold::new(theme)
        .gap(theme.l)
        .mount(cx, body)
        .ignore_safe_area()
        .reactive(move |patch| patch.set_hidden(tab.get() != index));
}

fn feed(cx: &mut UiContext<'_>, theme: Theme) {
    composer_bar(cx, "ME", theme, || {});
    story_rail(
        cx,
        &[
            StoryItem::own("ME"),
            StoryItem::new("Ava", "AV"),
            StoryItem::new("Noah", "NO"),
            StoryItem::new("Lena", "LE").seen(),
        ],
        theme,
        |_| {},
    );
    for (i, (author, initials, body)) in [
        ("Ava Reed", "AV", "First light on the ridge this morning."),
        ("Noah Kim", "NO", "Shipped our first Scion app today. 100% Rust, native views."),
    ]
    .into_iter()
    .enumerate()
    {
        let post = Post {
            author: author.into(),
            handle: author.to_lowercase().replace(' ', ""),
            initials: initials.into(),
            time: format!("{}h", i + 1),
            body: body.into(),
            media: vec![MediaTile::new(0x1E3A_8AFF, "mountain.2.fill", "Ridge at sunrise")],
            likes: 128,
            comments: 14,
            shares: 3,
        };
        let liked = cx.create_signal(false);
        let saved = cx.create_signal(false);
        post_card(cx, &post, liked, saved, theme);
    }
}

fn explore(cx: &mut UiContext<'_>, theme: Theme) {
    styled_text(cx, "Explore", TextStyle::display(theme));
    let query = cx.create_signal(String::new());
    search_field(cx, "Search people and posts", query, theme);
    media_collage(
        cx,
        &[
            MediaTile::new(0x0F76_6EFF, "leaf.fill", "Forest"),
            MediaTile::new(0x9A34_12FF, "sun.max.fill", "Desert"),
            MediaTile::new(0x6D28_D9FF, "sparkles", "Night sky"),
            MediaTile::new(0x1E3A_8AFF, "beach.umbrella.fill", "Coast"),
            MediaTile::new(0xBE18_5DFF, "camera.fill", "Street"),
        ],
        theme,
    );
}

fn inbox(cx: &mut UiContext<'_>, theme: Theme) {
    styled_text(cx, "Inbox", TextStyle::display(theme));
    card(cx, theme, |cx| {
        conversation_row(
            cx,
            &Conversation {
                name: "Ava Reed".into(),
                initials: "AV".into(),
                last_message: "See you at the trailhead!".into(),
                time: "9:41".into(),
                unread: 2,
                online: true,
            },
            theme,
        )
        .on_tap(|| {});
    });
    message_bubble(cx, "Running late?", MessageDirection::Incoming, GroupPosition::Single, Some("9:40"), None, theme);
    message_bubble(cx, "Five minutes out", MessageDirection::Outgoing, GroupPosition::Single, Some("9:41"), Some(Receipt::Read), theme);
    let draft = cx.create_signal(String::new());
    chat_input_dock(cx, draft, theme, || {}, |_| {});
}

fn profile(cx: &mut UiContext<'_>, theme: Theme) {
    let following = cx.create_signal(false);
    profile_header(
        cx,
        &Profile {
            name: "You".into(),
            handle: "you".into(),
            initials: "ME".into(),
            bio: "Building on Scion.".into(),
            cover: 0x1E3A_8AFF,
            stats: vec![("Posts".into(), 12), ("Followers".into(), 340), ("Following".into(), 180)],
        },
        following,
        true,
        theme,
    );
}
