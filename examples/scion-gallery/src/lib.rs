//! `scion-gallery` — the living catalog of Scion's first-party design system.
//!
//! One adaptive app (bottom glass dock on phones, side rail on wide tablets) with six tabs:
//!
//! 1. **Catalog** — every control, field, feedback, overlay, and media primitive, plus the
//!    **theme lab**: all five presets rendered side by side in light and dark.
//! 2. **Social** — the flagship `SocialFeed` screen (composer, stories, posts, comments, profile).
//! 3. **Store** — the flagship `Storefront` (hero carousel, filters, listing grid, reviews,
//!    order summary, tracking timeline, booking, sticky checkout).
//! 4. **Chat** — the flagship `ChatRoom` (inbox + thread in a master/detail split).
//! 5. **Stats** — the flagship fintech / SaaS `Dashboard` (KPIs, ledger, accounts).
//!
//! Every screen is plain Safe Rust over native views. [`build_gallery`] is the testable entry
//! point used by the multi-viewport audit in `tests/`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use scion_ui::prelude::*;

/// Gallery tabs in navigation order: `(symbol, label)`. Five, per the platform tab-bar
/// guideline; the theme lab lives under Components behind a segmented control.
pub const TABS: [(&str, &str); 5] = [
    ("square.grid.2x2", "Catalog"),
    ("person.2", "Social"),
    ("bag", "Store"),
    ("bubble.left.and.bubble.right", "Chat"),
    ("chart.bar", "Stats"),
];

/// Maximum centered content width on expanded viewports.
pub const MAX_CONTENT_WIDTH: f32 = 1040.0;

/// Live handles a test (or a debug hook) can drive after [`build_gallery`].
#[derive(Clone, Copy, Debug)]
pub struct GalleryHandles {
    /// Active tab index into [`TABS`].
    pub tab: Signal<usize>,
    /// Bottom sheet visibility.
    pub sheet: Signal<bool>,
    /// Alert dialog visibility.
    pub alert: Signal<bool>,
    /// Action sheet visibility.
    pub actions: Signal<bool>,
    /// Toast visibility.
    pub toast: Signal<bool>,
    /// Catalog sub-page: `0` = components, `1` = theme lab.
    pub catalog: Signal<usize>,
}

/// `run_app` builder: the Editorial preset following the system light/dark appearance.
/// Debug builds honor `SCION_GALLERY_PRESET=<editorial|social|fintech|warm|midnight>` and
/// `SCION_GALLERY_TAB=<0..4>` / `SCION_GALLERY_THEMES=1` for screenshot automation.
pub fn build_app(rt: &mut Runtime) {
    #[cfg(debug_assertions)]
    let preset = std::env::var("SCION_GALLERY_PRESET")
        .ok()
        .and_then(|name| {
            Preset::ALL
                .into_iter()
                .find(|p| p.name().eq_ignore_ascii_case(&name))
        })
        .unwrap_or(Preset::Editorial);
    #[cfg(not(debug_assertions))]
    let preset = Preset::Editorial;
    let handles = build_gallery(rt, preset);
    #[cfg(debug_assertions)]
    if let Some(tab) = std::env::var("SCION_GALLERY_TAB")
        .ok()
        .and_then(|t| t.parse::<usize>().ok())
    {
        handles.tab.set(tab.min(TABS.len() - 1));
    }
    #[cfg(debug_assertions)]
    if std::env::var("SCION_GALLERY_THEMES").is_ok() {
        handles.catalog.set(1);
    }
    let _ = handles;
}

/// Builds the full gallery with `preset` (resolved for the viewport's dark mode) into `rt`.
pub fn build_gallery(rt: &mut Runtime, preset: Preset) -> GalleryHandles {
    let vp = rt.viewport();
    let theme = preset.theme(vp.dark_mode);
    let handles = GalleryHandles {
        tab: rt.create_signal(0usize),
        sheet: rt.create_signal(false),
        alert: rt.create_signal(false),
        actions: rt.create_signal(false),
        toast: rt.create_signal(false),
        catalog: rt.create_signal(0usize),
    };
    let tab = handles.tab;
    rt.build(move |cx| {
        cx.zstack(move |cx| {
            cx.screen(move |cx| {
                adaptive_nav(
                    cx,
                    "Scion",
                    &TABS,
                    theme,
                    move |i| tab.get() == i,
                    move |i| tab.set(i),
                    move |cx| {
                        page(cx, 0, tab, theme, move |cx| catalog_page(cx, theme, handles));
                        page(cx, 1, tab, theme, |cx| social_page(cx, theme));
                        storefront(cx, tab, theme);
                        page(cx, 3, tab, theme, |cx| chat_page(cx, theme));
                        page(cx, 4, tab, theme, |cx| dashboard_page(cx, theme));
                    },
                );
            })
            .background(theme.surface)
            .avoid_keyboard(KeyboardBehavior::PadBottom)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
            overlays(cx, theme, handles);
        })
        .width(Dimension::Px(vp.width))
        .height(Dimension::Px(vp.height))
        .on_compact(move |s| s.width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0)))
        .on_medium(move |s| s.width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0)))
        .on_expanded(move |s| s.width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0)));
    });
    handles
}

/// Horizontal page gutter: 16pt below 390pt, 20pt from 390pt, 32pt on expanded viewports.
#[must_use]
pub fn gutter(width: f32) -> f32 {
    if width >= 840.0 {
        32.0
    } else if width >= 390.0 {
        20.0
    } else {
        16.0
    }
}

/// A tab page: a vertical scroller (reset to the top on every tab switch) holding a centered,
/// max-width content column with fluid gutters.
fn page(
    cx: &mut UiContext<'_>,
    index: usize,
    tab: Signal<usize>,
    theme: Theme,
    body: impl FnOnce(&mut UiContext<'_>),
) {
    let vp = cx.viewport();
    let g = gutter(vp.width);
    let scroll = cx
        .scroll_view(ScrollAxis::Vertical, move |cx| {
            column(cx, g, theme, body);
        })
        .width(Dimension::Percent(100.0))
        .flex_grow(1.0)
        .min_height(Dimension::Px(0.0));
    reset_scroll_on(scroll, move || tab.get() as u64)
        .reactive(move |patch| patch.set_hidden(tab.get() != index));
}

/// The centered max-width content column with responsive gutters.
fn column(cx: &mut UiContext<'_>, g: f32, theme: Theme, body: impl FnOnce(&mut UiContext<'_>)) {
    cx.vstack(body)
        .gap(theme.xl)
        .padding(Insets {
            top: theme.l,
            bottom: theme.xxl,
            left: g,
            right: g,
        })
        .width(Dimension::Percent(100.0))
        .max_width(MAX_CONTENT_WIDTH)
        .align_self(Align::Center)
        .on_medium(|s| s.padding(Insets { top: theme.l, bottom: theme.xxl, left: 20.0, right: 20.0 }))
        .on_expanded(|s| s.padding(Insets { top: theme.xl, bottom: theme.xxl, left: 32.0, right: 32.0 }));
}

fn section(cx: &mut UiContext<'_>, title: &str, theme: Theme, body: impl FnOnce(&mut UiContext<'_>)) {
    let title = title.to_string();
    cx.vstack(move |cx| {
        styled_text(cx, title, TextStyle::title(theme));
        body(cx);
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0));
}

fn header(cx: &mut UiContext<'_>, eyebrow: &str, title: &str, theme: Theme) {
    let eyebrow = eyebrow.to_uppercase();
    let title = title.to_string();
    cx.vstack(move |cx| {
        styled_text(cx, eyebrow, TextStyle::caption(theme).weight(800));
        styled_text(cx, title, TextStyle::display(theme));
    })
    .gap(theme.xs)
    .width(Dimension::Percent(100.0));
}

// ---------------------------------------------------------------------------------------------
// 1. Components
// ---------------------------------------------------------------------------------------------

fn catalog_page(cx: &mut UiContext<'_>, theme: Theme, h: GalleryHandles) {
    segmented_control(cx, &["Components", "Themes"], h.catalog, theme);
    cx.vstack(move |cx| components_page(cx, theme, h))
        .gap(theme.xl)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(h.catalog.get() != 0));
    cx.vstack(move |cx| themes_page(cx, theme))
        .gap(theme.xl)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(h.catalog.get() != 1));
}

fn components_page(cx: &mut UiContext<'_>, theme: Theme, h: GalleryHandles) {
    header(cx, "Design system", "Components", theme);

    section(cx, "Typography", theme, |cx| {
        for role in TextRole::ALL {
            let name = format!("{role:?}");
            let sample = if role == TextRole::Display { "$12,480.00".to_string() } else { name };
            let style = TextStyle::new(role, theme);
            styled_text(cx, sample, if role == TextRole::Display { style.tabular() } else { style });
        }
    });

    section(cx, "Buttons", theme, |cx| {
        button(cx, "Primary action", ButtonVariant::Primary, theme).on_tap(|| {});
        button(cx, "Secondary", ButtonVariant::Secondary, theme).on_tap(|| {});
        button(cx, "Ghost", ButtonVariant::Ghost, theme).on_tap(|| {});
        button(cx, "Delete account", ButtonVariant::Destructive, theme).on_tap(|| {});
    });

    let segment = cx.create_signal(0usize);
    let chip_sel = cx.create_signal(0usize);
    section(cx, "Selection", theme, move |cx| {
        segmented_control(cx, &["Daily", "Weekly", "Monthly"], segment, theme);
        filter_chip_rail(cx, &["All", "Running", "Lifestyle", "Basketball", "Trail"], chip_sel, theme);
        let notify = cx.create_signal(true);
        let agree = cx.create_signal(false);
        toggle_switch(cx, "Push notifications", notify, theme);
        checkbox(cx, "I agree to the terms", agree, theme);
        let plan = cx.create_signal(1usize);
        radio_group(cx, &["Starter", "Pro", "Enterprise"], plan, theme);
        let size = cx.create_signal(2usize);
        select_picker(cx, "Size", &["US 7", "US 8", "US 9", "US 10", "US 11"], size, theme);
        let qty = cx.create_signal(1u8);
        cx.hstack(move |cx| {
            stepper(cx, qty, 1, 9, theme);
            swatch(cx, "Sail", 0xF5F0_E6FF, true, theme).on_tap(|| {});
            swatch(cx, "Black", 0x1111_11FF, false, theme).on_tap(|| {});
        })
        .align_items(Align::Center)
        .gap(theme.s)
        .flex_wrap(true);
    });

    section(cx, "Forms", theme, |cx| {
        let email = cx.create_signal(String::new());
        let password = cx.create_signal(String::new());
        let bio = cx.create_signal(String::new());
        let query = cx.create_signal(String::new());
        let handle = cx.create_signal("ab".to_string());
        let handle_err = cx.create_signal(Some("Handles need at least 3 characters".to_string()));
        let code = cx.create_signal("42".to_string());
        let date = cx.create_signal(CalendarDate::new(2026, 12, 12));
        search_field(cx, "Search products, people, orders", query, theme);
        text_field(cx, "Email", "you@example.com", email, theme);
        password_field(cx, "Password", "At least 8 characters", password, theme);
        form_field(cx, "Username", handle_err, theme, move |cx| {
            cx.text_input(handle)
                .a11y_label("Username")
                .placeholder("username")
                .font_size(theme.body)
                .text_color(theme.ink)
                .background(theme.surface_elevated)
                .corner_radius(theme.radius_card)
                .min_height(theme.min_hit)
                .padding(Insets::all(theme.m))
                .width(Dimension::Percent(100.0));
        });
        text_area(cx, "Bio", "Tell people about yourself", bio, theme);
        styled_text(cx, "Verification code", TextStyle::label(theme));
        otp_pin_input(cx, code, 6, theme);
        date_picker_row(cx, "Delivery date", date, CalendarDate::new(2026, 12, 10), theme);
    });

    section(cx, "Feedback", theme, |cx| {
        status_banner(cx, StatusKind::Info, "Your order ships in 2 days.", theme);
        status_banner(cx, StatusKind::Success, "Payment received.", theme);
        status_banner(cx, StatusKind::Warning, "Only 2 pairs left in your size.", theme);
        status_banner(cx, StatusKind::Danger, "Card declined. Try another method.", theme);
        progress_bar(cx, 0.62, theme);
        let ring = cx.create_signal(0.72f32);
        cx.hstack(move |cx| {
            progress_ring(cx, ring, 88.0, "Goal", theme);
            cx.vstack(|cx| {
                stat_tile(cx, "Steps today", "8,412", theme);
            })
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
        })
        .align_items(Align::Center)
        .gap(theme.l)
        .width(Dimension::Percent(100.0));
        skeleton(cx, Dimension::Percent(100.0), 64.0, theme);
    });

    section(cx, "Overlays", theme, move |cx| {
        button(cx, "Show bottom sheet", ButtonVariant::Secondary, theme).on_tap(move || h.sheet.set(true));
        button(cx, "Show action sheet", ButtonVariant::Secondary, theme).on_tap(move || h.actions.set(true));
        button(cx, "Show alert", ButtonVariant::Secondary, theme).on_tap(move || h.alert.set(true));
        button(cx, "Show toast", ButtonVariant::Secondary, theme).on_tap(move || h.toast.set(true));
    });

    section(cx, "People & media", theme, |cx| {
        cx.hstack(|cx| {
            avatar(cx, "AR", 48.0, theme);
            avatar_stack(cx, &["JL", "MK", "SO", "PT", "RV", "DN"], 4, 36.0, theme);
            badge(cx, "NEW", theme.accent, theme.accent_ink, theme);
            status_pill(cx, "Verified", Tone::Success, theme);
        })
        .align_items(Align::Center)
        .gap(theme.m)
        .flex_wrap(true);
        list_row(cx, "shippingbox", "Orders & returns", theme).on_tap(|| {});
        list_row(cx, "creditcard", "Payment methods", theme).on_tap(|| {});
        divider_labeled(cx, "or", theme);
        empty_state(cx, "tray", "Nothing here yet", "New activity will show up here.", theme, |cx| {
            button(cx, "Refresh", ButtonVariant::Primary, theme).on_tap(|| {});
        });
    });

    section(cx, "Responsive layout", theme, |cx| {
        MasterDetail::new(theme).mount(
            cx,
            |cx| {
                card(cx, theme, |cx| {
                    styled_text(cx, "Master", TextStyle::title(theme));
                    styled_text(cx, "Stacks on phones; 360pt column beside the detail on wide screens.", TextStyle::body(theme));
                });
            },
            |cx| {
                card(cx, theme, |cx| {
                    styled_text(cx, "Detail", TextStyle::title(theme));
                    styled_text(cx, "Fills the remaining width.", TextStyle::body(theme));
                });
            },
        );
        cx.vstack(|cx| {
            for (label, value) in [("Revenue", "$48.2K"), ("Orders", "1,284"), ("Refunds", "12"), ("NPS", "71")] {
                stat_tile(cx, label, value, theme);
            }
        })
        .tag(GridColumns::new(2, 4, 4).tag())
        .gap(theme.m)
        .width(Dimension::Percent(100.0));
    });
}

// ---------------------------------------------------------------------------------------------
// 2. SocialFeed
// ---------------------------------------------------------------------------------------------

fn tiles(n: usize, theme: Theme) -> Vec<MediaTile> {
    let fills = [0x1E3A_8AFF, 0x9A34_12FF, 0x0F76_6EFF, 0x6D28_D9FF, 0xBE18_5DFF, theme.stage];
    let symbols = ["mountain.2.fill", "sun.max.fill", "leaf.fill", "sparkles", "camera.fill", "photo"];
    (0..n)
        .map(|i| MediaTile::new(fills[i % fills.len()], symbols[i % symbols.len()], format!("Photo {}", i + 1)))
        .collect()
}

fn social_page(cx: &mut UiContext<'_>, theme: Theme) {
    header(cx, "SocialFeed", "For you", theme);
    let draft = cx.create_signal(String::new());
    composer_bar(cx, draft, "ME", theme, |_| {});
    story_rail(
        cx,
        &[
            StoryItem::new("Your story", "ME"),
            StoryItem::new("Jules", "JL"),
            StoryItem::new("Mika", "MK"),
            StoryItem::new("Sol", "SO").seen(),
            StoryItem::new("Priya", "PT").seen(),
            StoryItem::new("Rafa", "RV"),
        ],
        theme,
        |_| {},
    );
    let long_body = "Ran the coastal trail at sunrise and the fog finally lifted at mile six. \
        Shoutout to everyone who joined the 6am crew, the coffee after was earned. Next week we \
        go for the full loop, bring layers and a headlamp.";
    for (i, (author, handle, initials, body, media)) in [
        ("Jules Laurent", "jules", "JL", long_body, 1usize),
        ("Mika Kato", "mika.k", "MK", "Studio day. Two of these made the final cut.", 2),
        ("Sol Ortega", "solo", "SO", "Weekend market haul.", 3),
        ("Priya Tan", "priyat", "PT", "Photo dump from the trip, part one.", 6),
    ]
    .into_iter()
    .enumerate()
    {
        let post = Post {
            author: author.into(),
            handle: handle.into(),
            initials: initials.into(),
            time: format!("{}h", i + 1),
            body: body.into(),
            media: tiles(media, theme),
            likes: 1_240 / (i as u64 + 1),
            comments: 48 / (i as u64 + 1),
            shares: 12,
        };
        let liked = cx.create_signal(i == 1);
        let saved = cx.create_signal(false);
        post_card(cx, &post, liked, saved, theme);
    }
    let reaction = cx.create_signal(Some(0usize));
    section(cx, "Reactions", theme, move |cx| {
        reaction_pill_bar(
            cx,
            &[
                ("hand.thumbsup.fill", "Like", 1_204),
                ("heart.fill", "Love", 386),
                ("face.smiling", "Haha", 92),
                ("flame.fill", "Fire", 41),
            ],
            reaction,
            theme,
        );
    });
    section(cx, "Comments", theme, |cx| {
        comment_thread(
            cx,
            &[
                Comment::new("Mika Kato", "MK", "That light at the end, unreal.", "12m")
                    .with_likes(24)
                    .with_replies(vec![
                        Comment::new("Jules Laurent", "JL", "Right? Five minutes earlier and it was soup.", "9m")
                            .with_replies(vec![Comment::new("Sol Ortega", "SO", "Count me in next week.", "4m")]),
                        Comment::new("Priya Tan", "PT", "Saving this route.", "8m"),
                    ]),
                Comment::new("Rafa Vidal", "RV", "Which shoes were you in?", "3m"),
            ],
            theme,
        );
    });
    let following = cx.create_signal(false);
    section(cx, "Profile", theme, move |cx| {
        profile_header(
            cx,
            &Profile {
                name: "Jules Laurent".into(),
                handle: "jules".into(),
                initials: "JL".into(),
                bio: "Trail runner, film photographer, coffee person. Lisbon.".into(),
                cover: 0x1E3A_8AFF,
                stats: vec![("Posts".into(), 412), ("Followers".into(), 18_400), ("Following".into(), 311)],
            },
            following,
            theme,
        );
    });
}

// ---------------------------------------------------------------------------------------------
// 3. Storefront
// ---------------------------------------------------------------------------------------------

fn listings() -> Vec<Listing> {
    let mut out = Vec::new();
    for (title, brand, price, was, rating, symbol, colors) in [
        ("Air Zoom Pegasus 41", "Nike Running", "$139.99", Some("$159.99"), "4.8", "shoe.fill",
            vec![("Volt", 0x84CC_16FF), ("Black", 0x1111_11FF), ("Sail", 0xD6D0_C4FF)]),
        ("Gel-Kayano 31", "ASICS", "$164.95", None, "4.7", "shoe.2.fill",
            vec![("Blue", 0x1D4E_D8FF), ("White", 0xE5E7_EBFF)]),
        ("Trail Shell Jacket", "Arc'teryx", "$299.00", None, "4.9", "tshirt.fill",
            vec![("Forest", 0x166534FF), ("Graphite", 0x3741_51FF)]),
        ("Daypack 22L", "Patagonia", "$89.00", Some("$109.00"), "4.6", "backpack.fill",
            vec![("Sand", 0xA8A2_9EFF)]),
    ] {
        let mut l = Listing::new(title, brand, price, symbol);
        l.compare_at = was.map(str::to_string);
        l.rating = Some(rating.into());
        l.colorways = colors.into_iter().map(|(n, c)| (n.to_string(), c)).collect();
        l.badges = if was.is_some() {
            vec![("SALE".into(), Tone::Danger), ("FREE SHIP".into(), Tone::Neutral)]
        } else {
            vec![("NEW".into(), Tone::Accent)]
        };
        out.push(l);
    }
    out
}

fn storefront(cx: &mut UiContext<'_>, tab: Signal<usize>, theme: Theme) {
    let vp = cx.viewport();
    let g = gutter(vp.width);
    let page_width = (vp.width - 2.0 * g).min(MAX_CONTENT_WIDTH - 64.0);
    let bag = cx.create_signal(0u32);
    cx.vstack(move |cx| {
        let scroll = cx
            .scroll_view(ScrollAxis::Vertical, move |cx| {
                column(cx, g, theme, move |cx| store_body(cx, theme, page_width, bag));
            })
            .width(Dimension::Percent(100.0))
            .flex_grow(1.0)
            .min_height(Dimension::Px(0.0));
        reset_scroll_on(scroll, move || tab.get() as u64);
        sticky_checkout_bar(
            cx,
            "Bag total",
            move || format!("${}.00", 139 * bag.get()),
            "Checkout",
            theme,
            || {},
        );
    })
    .width(Dimension::Percent(100.0))
    .flex_grow(1.0)
    .min_height(Dimension::Px(0.0))
    .reactive(move |patch| patch.set_hidden(tab.get() != 2));
}

fn store_body(cx: &mut UiContext<'_>, theme: Theme, page_width: f32, bag: Signal<u32>) {
    header(cx, "Storefront", "This week's drops", theme);
    let slide = cx.create_signal(0usize);
    hero_carousel(
        cx,
        &[
            HeroSlide::new("DROP 04 // LIMITED", "Pegasus 41 Volt", "Shop now", 0x0F17_2AFF, "shoe.fill"),
            HeroSlide::new("MEMBERS WEEK", "Up to 40% off trail", "Explore", 0xC241_0CFF, "mountain.2.fill"),
            HeroSlide::new("NEW SEASON", "Layers for the cold", "Browse", 0x0F76_6EFF, "snowflake"),
        ],
        slide,
        page_width,
        theme,
        |_| {},
    );
    let filter = cx.create_signal(0usize);
    filter_chip_rail(cx, &["All", "Running", "Trail", "Outerwear", "Bags", "Sale"], filter, theme);
    cx.vstack(move |cx| {
        for l in listings() {
            let fav = cx.create_signal(false);
            let color = cx.create_signal(0usize);
            listing_card(cx, &l, fav, color, theme, || {}, move || bag.update(|b| *b += 1));
        }
    })
    .tag(GridColumns::new(2, 3, 4).tag())
    .gap(theme.m)
    .width(Dimension::Percent(100.0));
    section(cx, "Reviews", theme, |cx| {
        review_summary(
            cx,
            ReviewStats { average_tenths: 46, histogram: [812, 296, 104, 41, 31], verified_pct: 92 },
            theme,
        );
    });
    section(cx, "Order summary", theme, |cx| {
        price_breakdown_card(
            cx,
            &[
                PriceLine::new("Subtotal", "$304.94"),
                PriceLine::new("Members discount", "-$30.49").tone(Tone::Success),
                PriceLine::new("Shipping", "Free"),
                PriceLine::new("Estimated tax", "$24.70"),
            ],
            "Total",
            "$299.15",
            theme,
        );
    });
    section(cx, "Tracking", theme, |cx| {
        order_timeline(
            cx,
            &[
                TimelineStep::new("Order placed", "Confirmation #SC-48211", "Dec 9, 09:12"),
                TimelineStep::new("Packed", "Ready at the Oakland hub", "Dec 9, 16:40"),
                TimelineStep::new("Shipped", "UPS 1Z 999 AA1 01 2345 6784", "Dec 10, 08:05"),
                TimelineStep::new("Delivered", "", ""),
            ],
            2,
            theme,
        );
    });
    let day = cx.create_signal(CalendarDate::new(2026, 12, 11));
    let slot = cx.create_signal(None::<usize>);
    section(cx, "Book a fitting", theme, move |cx| {
        booking_slot_picker(
            cx,
            CalendarDate::new(2026, 12, 10),
            day,
            &[
                Slot::open("9:00 AM"),
                Slot::taken("9:30 AM"),
                Slot::open("10:00 AM"),
                Slot::open("11:30 AM"),
                Slot::taken("1:00 PM"),
                Slot::open("2:30 PM"),
                Slot::open("4:00 PM"),
                Slot::open("5:30 PM"),
                Slot::taken("6:00 PM"),
            ],
            slot,
            theme,
        );
    });
}

// ---------------------------------------------------------------------------------------------
// 4. ChatRoom
// ---------------------------------------------------------------------------------------------

fn chat_page(cx: &mut UiContext<'_>, theme: Theme) {
    header(cx, "ChatRoom", "Messages", theme);
    let draft = cx.create_signal(String::new());
    MasterDetail::new(theme).mount(
        cx,
        |cx| {
            card(cx, theme, |cx| {
                for c in [
                    Conversation { name: "Jules Laurent".into(), initials: "JL".into(), last_message: "See you at 6 by the pier?".into(), time: "9:41".into(), unread: 2, online: true },
                    Conversation { name: "Design crit".into(), initials: "DC".into(), last_message: "Mika: shipped the new tokens".into(), time: "9:12".into(), unread: 14, online: false },
                    Conversation { name: "Sol Ortega".into(), initials: "SO".into(), last_message: "haha yes".into(), time: "Tue".into(), unread: 0, online: true },
                    Conversation { name: "Priya Tan".into(), initials: "PT".into(), last_message: "Sent the invoice".into(), time: "Mon".into(), unread: 0, online: false },
                ] {
                    conversation_row(cx, &c, theme).on_tap(|| {});
                }
            })
            .padding(Insets::symmetric(theme.xs, 0.0));
        },
        move |cx| {
            cx.vstack(move |cx| {
                cx.vstack(|cx| {
                    use GroupPosition::{First, Last, Middle, Single};
                    use MessageDirection::{Incoming, Outgoing};
                    message_bubble(cx, "Morning! Still on for the trail run?", Incoming, First, None, None, theme);
                    message_bubble(cx, "Weather looks perfect.", Incoming, Last, Some("6:02"), None, theme);
                    message_bubble(cx, "Absolutely. Bringing the new shoes.", Outgoing, First, None, None, theme);
                    message_bubble(cx, "Coffee after?", Outgoing, Middle, None, None, theme);
                    message_bubble(cx, "My treat this time.", Outgoing, Last, Some("6:04"), Some(Receipt::Read), theme);
                    message_bubble(cx, "Deal. See you at 6 by the pier?", Incoming, Single, Some("9:41"), None, theme);
                    message_bubble(cx, "On my way", Outgoing, Single, Some("9:42"), Some(Receipt::Delivered), theme);
                    typing_indicator(cx, Some("Jules"), theme);
                })
                .gap(2.0)
                .padding(Insets::all(theme.m))
                .width(Dimension::Percent(100.0));
                chat_input_dock(cx, draft, theme, || {}, |_| {});
            })
            .background(theme.surface_elevated)
            .border(theme.hairline_width, theme.hairline)
            .corner_radius(theme.radius_card)
            .width(Dimension::Percent(100.0));
        },
    );
}

// ---------------------------------------------------------------------------------------------
// 5. Dashboard
// ---------------------------------------------------------------------------------------------

fn dashboard_page(cx: &mut UiContext<'_>, theme: Theme) {
    header(cx, "Dashboard", "Good morning", theme);
    cx.vstack(|cx| {
        for m in [
            Metric::new("Revenue", "$48,210", "+12.4%", Trend::Up, &[22.0, 25.0, 24.0, 28.0, 31.0, 30.0, 36.0, 41.0]),
            Metric::new("Active users", "8,942", "+3.1%", Trend::Up, &[80.0, 82.0, 85.0, 84.0, 88.0, 90.0, 89.0, 92.0]),
            Metric::new("Churn", "2.3%", "-0.4%", Trend::Down, &[3.1, 3.0, 2.9, 2.8, 2.6, 2.5, 2.4, 2.3]).lower_is_better(),
            Metric::new("p95 latency", "182 ms", "+9 ms", Trend::Up, &[150.0, 160.0, 158.0, 170.0, 165.0, 175.0, 180.0, 182.0]).lower_is_better(),
        ] {
            metric_card(cx, &m, theme);
        }
    })
    .tag(GridColumns::new(2, 2, 4).tag())
    .gap(theme.m)
    .width(Dimension::Percent(100.0));
    data_list_card(cx, "Recent activity", Some("See all"), theme, || {}, |cx| {
        for item in [
            LedgerItem { symbol: "cup.and.saucer.fill".into(), title: "Blue Bottle Coffee".into(), subtitle: "Food & drink \u{00B7} 9:41".into(), status: ("Pending".into(), Tone::Warning), amount: "-$6.50".into(), incoming: false },
            LedgerItem { symbol: "building.columns.fill".into(), title: "Payroll".into(), subtitle: "Income \u{00B7} Yesterday".into(), status: ("Cleared".into(), Tone::Success), amount: "+$4,820.00".into(), incoming: true },
            LedgerItem { symbol: "cart.fill".into(), title: "Market Hall".into(), subtitle: "Groceries \u{00B7} Mon".into(), status: ("Cleared".into(), Tone::Success), amount: "-$84.12".into(), incoming: false },
            LedgerItem { symbol: "arrow.uturn.left".into(), title: "Refund: Daypack".into(), subtitle: "Returns \u{00B7} Sun".into(), status: ("Failed".into(), Tone::Danger), amount: "+$89.00".into(), incoming: true },
        ] {
            activity_ledger_row(cx, &item, theme).on_tap(|| {});
        }
    });
    let goal = cx.create_signal(0.64f32);
    cx.hstack(move |cx| {
        card(cx, theme, move |cx| {
            styled_text(cx, "Savings goal", TextStyle::title(theme));
            cx.hstack(move |cx| {
                progress_ring(cx, goal, 96.0, "of $10K", theme);
                cx.vstack(|cx| {
                    key_value_row(cx, "Saved", "$6,400", true, theme);
                    key_value_row(cx, "Monthly", "$800", true, theme);
                    key_value_row(cx, "ETA", "May 2027", false, theme);
                })
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
            })
            .align_items(Align::Center)
            .gap(theme.l)
            .width(Dimension::Percent(100.0));
        });
    })
    .width(Dimension::Percent(100.0));
    card(cx, theme, |cx| {
        styled_text(cx, "Account", TextStyle::title(theme));
        key_value_row(cx, "Plan", "Pro (annual)", false, theme);
        key_value_row(cx, "Card", "\u{2022}\u{2022}\u{2022}\u{2022} 4821", true, theme);
        key_value_row(cx, "Next invoice", "Jan 1, 2027", false, theme);
    });
}

// ---------------------------------------------------------------------------------------------
// 6. Themes
// ---------------------------------------------------------------------------------------------

fn theme_preview(cx: &mut UiContext<'_>, preset: Preset, dark: bool) {
    let t = preset.theme(dark);
    let name = format!("{} \u{00B7} {}", preset.name(), if dark { "Dark" } else { "Light" });
    cx.vstack(move |cx| {
        styled_text(cx, name, TextStyle::title(t));
        styled_text(cx, "$1,284.00", TextStyle::headline(t).tabular());
        styled_text(cx, "Body copy stays legible on every surface.", TextStyle::body(t));
        cx.hstack(move |cx| {
            status_pill(cx, "Paid", Tone::Success, t);
            status_pill(cx, "Due", Tone::Warning, t);
            status_pill(cx, "Failed", Tone::Danger, t);
        })
        .gap(t.xs)
        .flex_wrap(true);
        button(cx, "Continue", ButtonVariant::Primary, t).on_tap(|| {});
    })
    .tag(format!("theme-{}-{}", preset.name().to_lowercase(), if dark { "dark" } else { "light" }))
    .gap(t.s)
    .padding(Insets::all(t.l))
    .background(t.surface)
    .border(t.hairline_width, t.hairline)
    .corner_radius(t.radius_card)
    .min_width(Dimension::Px(0.0));
}

fn themes_page(cx: &mut UiContext<'_>, theme: Theme) {
    header(cx, "Presets", "Themes", theme);
    styled_text(
        cx,
        "Five curated presets, each WCAG-checked in light and dark. Brand any of them with Theme::with_accent.",
        TextStyle::body(theme).color(theme.ink_secondary),
    );
    cx.vstack(|cx| {
        for preset in Preset::ALL {
            theme_preview(cx, preset, false);
            theme_preview(cx, preset, true);
        }
    })
    .tag(GridColumns::new(1, 2, 2).tag())
    .gap(theme.m)
    .width(Dimension::Percent(100.0));
}

// ---------------------------------------------------------------------------------------------
// Overlays
// ---------------------------------------------------------------------------------------------

fn overlays(cx: &mut UiContext<'_>, theme: Theme, h: GalleryHandles) {
    bottom_sheet(cx, "Filters", h.sheet, theme, move |cx| {
        let sort = cx.create_signal(0usize);
        radio_group(cx, &["Featured", "Newest", "Price: low to high", "Price: high to low"], sort, theme);
        button(cx, "Apply", ButtonVariant::Primary, theme).on_tap(move || h.sheet.set(false));
    });
    action_sheet(
        cx,
        h.actions,
        "Share this listing",
        vec![
            SheetAction::new("Copy link", || {}),
            SheetAction::new("Share to Messages", || {}),
            SheetAction::new("Report", || {}).destructive(),
        ],
        theme,
    );
    alert_dialog(cx, "Remove item?", "It will be moved to your saved list.", "Remove", h.alert, theme, || {});
    toast(cx, StatusKind::Success, "Added to bag", h.toast, theme);
}
