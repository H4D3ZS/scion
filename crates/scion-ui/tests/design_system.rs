//! Multi-viewport automated design-system gate for `scion-ui`.
//!
//! Mounts every premade component and responsive layout primitive at **`320pt` (SE)**,
//! **`375pt` (XR)**, **`430pt` (Pro Max)**, **`768pt` (iPad)** (plus `1024pt` Expanded) and
//! asserts:
//! - Zero horizontal overflow (`[0, viewport.width]` within `0.75pt`; horizontal scroller
//!   descendants such as carousel slides and chip strips are exempt by design).
//! - Every interactive tap target is at least `44pt x 44pt`.
//! - Every interactive control exposes a non-empty VoiceOver accessibility name.
//! - Every light/dark theme token pair, branded accent derivation, and `StatusBanner` tone
//!   satisfies WCAG contrast guarantees.
//! - Responsive primitives (`Breakpoint`, `cx.responsive`, `ResponsiveGrid`, `PageScaffold`,
//!   `MasterDetail`) adapt accurately across breakpoints.

use std::collections::{HashMap, HashSet};

use scion_ui::prelude::*;

#[derive(Clone, Copy)]
struct TestViewport {
    name: &'static str,
    width: f32,
    height: f32,
    scale: f32,
}

const VIEWPORTS: &[TestViewport] = &[
    TestViewport { name: "SE 320", width: 320.0, height: 568.0, scale: 2.0 },
    TestViewport { name: "XR 375", width: 375.0, height: 812.0, scale: 3.0 },
    TestViewport { name: "ProMax 430", width: 430.0, height: 932.0, scale: 3.0 },
    TestViewport { name: "iPad 768", width: 768.0, height: 1024.0, scale: 2.0 },
];

fn make_viewport(vp: TestViewport) -> Viewport {
    Viewport {
        width: vp.width,
        height: vp.height,
        scale_factor: vp.scale,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets {
            top: 47.0,
            bottom: 34.0,
            left: 0.0,
            right: 0.0,
        },
        keyboard_height: 0.0,
        ..Viewport::default()
    }
}

fn build_showcase(rt: &mut Runtime, show_sheet: bool, show_dialog: bool) {
    let theme = Theme::light().with_accent(0xEA58_0CFF);
    let query = rt.create_signal(String::new());
    let email = rt.create_signal(String::new());
    let password = rt.create_signal(String::new());
    let bio = rt.create_signal(String::new());
    let email_err = rt.create_signal(Some("Enter a valid email address.".to_string()));
    let qty = rt.create_signal(1u8);
    let active_tab = rt.create_signal(0usize);
    let segment = rt.create_signal(0usize);
    let slide = rt.create_signal(0usize);
    let notifications = rt.create_signal(true);
    let terms = rt.create_signal(false);
    let toast_open = rt.create_signal(true);
    let sheet_open = rt.create_signal(show_sheet);
    let dialog_open = rt.create_signal(show_dialog);
    let upload_progress = rt.create_signal(0.68f32);

    let products = [
        ("Air Velocity Pro", "$165.00", Some("$210.00"), "4.9"),
        ("Court Classic Low", "$115.00", None, "4.7"),
        ("Aero Glide Runner", "$140.00", Some("$175.00"), "4.8"),
        ("Street Pulse High", "$189.00", None, "4.6"),
    ];

    let vp = rt.viewport();
    rt.build(move |cx| {
        cx.zstack(move |cx| {
            PageScaffold::new(theme).mount_with_footer(
                cx,
                move |cx| {
                    app_bar_with_back(cx, "Showcase", theme, || {});
                    search_field(cx, "Search for sneakers, brands...", query, theme);
                    text_field(cx, "Email", "you@example.com", email, theme);
                    password_field(cx, "Password", "Enter password", password, theme);
                    text_area(cx, "Bio", "Tell us about your rotation...", bio, theme);
                    form_field(cx, "Account Email", email_err, theme, |cx| {
                        cx.text_input(email)
                            .placeholder("you@example.com")
                            .placeholder_color(theme.ink_secondary)
                            .font_size(theme.body)
                            .text_color(theme.ink)
                            .background(theme.surface_elevated)
                            .border(theme.hairline_width, theme.hairline)
                            .corner_radius(theme.radius_card)
                            .min_height(theme.min_hit)
                            .padding(Theme::inset(theme.m))
                            .width(Dimension::Percent(100.0));
                    });

                    // Navigation & controls.
                    segmented_control(cx, &["Drops", "Popular", "Saved"], segment, theme);
                    carousel(cx, 3, 140.0, slide, theme, |cx| {
                        for label in ["DROP 04", "DROP 05", "DROP 06"] {
                            cx.vstack(|cx| {
                                badge(cx, label, theme.overlay_strong, theme.accent_ink, theme);
                                cx.text("Limited Edition")
                                    .font_size(theme.body)
                                    .font_weight(700)
                                    .text_color(theme.accent_ink);
                            })
                            .width(Dimension::Percent(100.0))
                            .min_width(Dimension::Percent(100.0))
                            .flex_shrink(0.0)
                            .height(Dimension::Px(140.0))
                            .padding(Theme::inset(theme.l))
                            .gap(theme.s)
                            .background(theme.accent)
                            .corner_radius(theme.radius_card);
                        }
                    });
                    toggle_switch(cx, "Drop alerts & notifications", notifications, theme);
                    checkbox(cx, "I agree to the terms of service", terms, theme);

                    // Feedback banners & toast.
                    StatusBanner::info("New drop opens at 10:00 AM.", theme)
                        .title("Heads up")
                        .mount_dismissible(cx, || {});
                    status_banner(cx, StatusKind::Success, "Added to bag.", theme);
                    status_banner(cx, StatusKind::Warning, "Only 2 pairs left in your size.", theme);
                    status_banner(cx, StatusKind::Danger, "Payment authorization failed.", theme);
                    toast(cx, StatusKind::Success, "Saved to wishlist", toast_open, theme);

                    // Buttons & chips.
                    button(cx, "Primary", ButtonVariant::Primary, theme).on_tap(|| {});
                    button(cx, "Secondary", ButtonVariant::Secondary, theme).on_tap(|| {});
                    button(cx, "Ghost", ButtonVariant::Ghost, theme).on_tap(|| {});
                    button(cx, "Sign Out", ButtonVariant::Destructive, theme).on_tap(|| {});
                    cx.scroll_view(ScrollAxis::Horizontal, |cx| {
                        chip(cx, "All", true, theme).on_tap(|| {});
                        chip(cx, "Running", false, theme).on_tap(|| {});
                        chip(cx, "Basketball", false, theme).on_tap(|| {});
                    })
                    .gap(theme.s)
                    .width(Dimension::Percent(100.0));

                    // Commerce & content cards inside ResponsiveGrid.
                    ResponsiveGrid::new().gap(theme.m).mount_items(
                        cx,
                        &products,
                        |cx, idx, (title, price, orig, rating)| {
                            let mut pc = ProductCard::new(*title, *price, theme)
                                .rating(*rating)
                                .monogram("SCION")
                                .artwork_symbol("shoe.fill", theme.ink)
                                .badge(format!("DROP {:02}", idx + 1), theme.ink, theme.accent_ink)
                                .badge("VERIFIED", theme.chip_bg, theme.chip_ink)
                                .swatches([0x1118_27FF, 0xEA58_0CFF, 0xFFFF_FFFF]);
                            if let Some(o) = orig {
                                pc = pc.original_price(*o);
                            }
                            pc.mount(
                                cx,
                                || {},
                                |cx| {
                                    cx.vstack(|cx| {
                                        Icon::system("heart", 20.0, theme.ink_muted).mount(cx);
                                    })
                                    .a11y_label("Save product")
                                    .a11y_role(A11yRole::Button)
                                    .width(Dimension::Px(theme.min_hit))
                                    .height(Dimension::Px(theme.min_hit))
                                    .align_items(Align::Center)
                                    .justify_content(Justify::Center)
                                    .on_tap(|| {});
                                },
                                |cx| {
                                    cx.vstack(|cx| {
                                        Icon::system("plus", 16.0, theme.accent_ink).mount(cx);
                                    })
                                    .a11y_label("Quick add")
                                    .a11y_role(A11yRole::Button)
                                    .width(Dimension::Px(theme.min_hit))
                                    .height(Dimension::Px(theme.min_hit))
                                    .align_items(Align::Center)
                                    .justify_content(Justify::Center)
                                    .background(theme.accent)
                                    .corner_radius(theme.radius_pill)
                                    .on_tap(|| {});
                                },
                            );
                        },
                    );

                    // MediaCard, StatTile, ProgressBar, MasterDetail.
                    media_card(
                        cx,
                        theme,
                        |cx| {
                            cx.vstack(|cx| {
                                Icon::system("photo", 36.0, theme.ink_secondary).mount(cx);
                            })
                            .width(Dimension::Percent(100.0))
                            .height(Dimension::Percent(100.0))
                            .align_items(Align::Center)
                            .justify_content(Justify::Center);
                        },
                        |cx| {
                            cx.vstack(|cx| {
                                Icon::system("bookmark", 18.0, theme.ink).mount(cx);
                            })
                            .a11y_label("Bookmark story")
                            .a11y_role(A11yRole::Button)
                            .width(Dimension::Px(theme.min_hit))
                            .height(Dimension::Px(theme.min_hit))
                            .align_items(Align::Center)
                            .justify_content(Justify::Center)
                            .on_tap(|| {});
                        },
                        |cx| {
                            cx.text("Editorial Lookbook")
                                .font_size(theme.body)
                                .font_weight(700)
                                .text_color(theme.ink);
                        },
                    );

                    ResponsiveGrid::columns(1, 2, 3).gap(theme.m).mount_items(
                        cx,
                        &[("Revenue", "$48.2K", "+12.4%"), ("Conversion", "4.8%", "+0.6%")],
                        |cx, _, (label, val, delta)| {
                            StatTile::new(*label, *val, theme)
                                .icon("chart.bar.fill")
                                .delta_positive(*delta)
                                .mount(cx);
                        },
                    );

                    ProgressBar::determinate(0.72, theme)
                        .label("Order fulfillment")
                        .show_percent(true)
                        .mount(cx);
                    ProgressBar::mount_reactive(cx, "Syncing catalog", upload_progress, theme);

                    MasterDetail::new(theme).mount(
                        cx,
                        |cx| {
                            list_row(cx, "shippingbox", "Order #1042", theme).on_tap(|| {});
                        },
                        |cx| {
                            card(cx, theme, |cx| {
                                cx.text("Order #1042 Details")
                                    .font_size(theme.body)
                                    .font_weight(700)
                                    .text_color(theme.ink);
                            });
                        },
                    );

                    // Original core set.
                    card(cx, theme, |cx| {
                        cx.text("Card body").font_size(theme.body).text_color(theme.ink);
                        badge(cx, "DROP 04", theme.ink, theme.accent_ink, theme);
                    });
                    cx.hstack(|cx| {
                        swatch(cx, "White", 0xFFFF_FFFF, true, theme).on_tap(|| {});
                        swatch(cx, "Black", 0x1118_27FF, false, theme).on_tap(|| {});
                    })
                    .gap(theme.s);
                    stepper(cx, qty, 1, 99, theme);
                    avatar(cx, "G", 56.0, theme);
                    list_row(cx, "shippingbox", "My Orders", theme).on_tap(|| {});
                    divider(cx, theme);
                    divider_labeled(cx, "or", theme);
                    skeleton(cx, Dimension::Percent(100.0), 80.0, theme);
                    empty_state(cx, "bag", "Your bag is empty", "Browse the drops.", theme, |cx| {
                        button(cx, "Browse", ButtonVariant::Primary, theme).on_tap(|| {});
                    });
                    sticky_bar(cx, theme, |cx| {
                        cx.text("$115.00")
                            .font_size(theme.title)
                            .font_weight(700)
                            .text_color(theme.ink)
                            .flex_grow(1.0);
                        button(cx, "Add to Bag", ButtonVariant::Primary, theme)
                            .width(Dimension::Auto)
                            .on_tap(|| {});
                    });
                },
                move |cx| {
                    TabDock::new(
                        &[
                            ("house.fill", "Home"),
                            ("magnifyingglass", "Search"),
                            ("bag.fill", "Cart"),
                        ],
                        theme,
                    )
                    .mount(cx, move |i| active_tab.get() == i, move |i| active_tab.set(i));
                },
            );

            // Modal overlays (BottomSheet + AlertDialog).
            bottom_sheet(cx, "Filter & Sort", sheet_open, theme, |cx| {
                button(cx, "Apply Filters", ButtonVariant::Primary, theme).on_tap(|| {});
            });
            alert_dialog(
                cx,
                "Remove item?",
                "This pair will be removed from your shopping bag.",
                "Remove",
                dialog_open,
                theme,
                || {},
            );
        })
        .width(Dimension::Px(vp.width))
        .height(Dimension::Px(vp.height));
    });
}

fn laid_out(vp: TestViewport, show_sheet: bool, show_dialog: bool) -> (Runtime, LayoutEngine) {
    let mut rt = Runtime::with_viewport(make_viewport(vp));
    build_showcase(&mut rt, show_sheet, show_dialog);
    let _ = rt.flush_mutations();
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let _ = layout.compute(&mut rt, &mut measurer);
    (rt, layout)
}

fn visible_set(rt: &Runtime) -> HashSet<NodeId> {
    let parent: HashMap<NodeId, Option<NodeId>> =
        rt.nodes().map(|(id, n)| (id, n.parent)).collect();
    let hidden: HashMap<NodeId, bool> =
        rt.nodes().map(|(id, n)| (id, n.visibility.hidden)).collect();
    let mut out = HashSet::new();
    for (id, _) in rt.nodes() {
        let mut cur = Some(id);
        let mut vis = true;
        while let Some(c) = cur {
            if *hidden.get(&c).unwrap_or(&false) {
                vis = false;
                break;
            }
            cur = parent.get(&c).copied().flatten();
        }
        if vis {
            out.insert(id);
        }
    }
    out
}

fn horizontal_scroller_descendants(rt: &Runtime) -> HashSet<NodeId> {
    let children: HashMap<NodeId, Vec<NodeId>> =
        rt.nodes().map(|(id, n)| (id, n.children.clone())).collect();
    let mut out = HashSet::new();
    let mut stack = Vec::new();
    for (id, n) in rt.nodes() {
        if matches!(n.kind, WidgetKind::ScrollView | WidgetKind::LazyList)
            && n.layout.scroll_axis == ScrollAxis::Horizontal
        {
            stack.extend(children.get(&id).into_iter().flatten().copied());
        }
    }
    while let Some(id) = stack.pop() {
        if out.insert(id) {
            stack.extend(children.get(&id).into_iter().flatten().copied());
        }
    }
    out
}

fn has_accessible_name(rt: &Runtime, id: NodeId) -> bool {
    let Some(n) = rt.get_node(id) else {
        return false;
    };
    if n.a11y_label.as_deref().is_some_and(|s| !s.is_empty())
        || n.text.as_deref().is_some_and(|s| !s.is_empty())
    {
        return true;
    }
    n.children.iter().any(|&c| has_accessible_name(rt, c))
}

/// At large type the back button and the title pressed each other until both broke inside a word: "Bac", and "k" below it.
#[test]
fn an_app_bar_breaks_neither_its_button_nor_a_word_of_its_title() {
    use scion_layout::TextMeasurer;
    for (width, font_scale, is_beside) in
        [(320.0, 1.0, true), (393.0, 1.0, true), (1024.0, 3.1, true), (320.0, 1.5, false), (393.0, 1.75, false), (393.0, 3.1, false)]
    {
        let mut rt = Runtime::with_viewport(Viewport { width, height: 852.0, font_scale, ..Viewport::default() });
        rt.build(|cx| {
            let theme = Theme::light();
            cx.screen(|cx| {
                app_bar_with_back(cx, "New transaction", theme, || {});
            })
            .padding(Theme::inset(16.0));
        });
        let _ = rt.flush_mutations();
        let mut layout = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();
        let _ = layout.compute(&mut rt, &mut measurer);
        let text = |wanted: &str| {
            let (id, node) = rt.nodes().find(|(_, n)| n.text.as_deref() == Some(wanted)).unwrap();
            (layout.frame(id).unwrap(), node.text_style.font_size * font_scale, node.text_style.weight)
        };
        let what = format!("{width} pt at {font_scale}x");
        let (back, size, weight) = text("Back");
        let whole = measurer.measure("Back", size, weight, None);
        assert!(back.width + 0.5 >= whole.0 && back.height <= whole.1 + 0.5, "{what}: the button is {back:?} and wants {whole:?}");
        let (title, size, weight) = text("New transaction");
        let word = measurer.measure("transaction", size, weight, None).0;
        assert!(title.width + 0.5 >= word.min(width - 32.0), "{what}: {title:?} has no room for a word of {word}");
        assert!(title.x + title.width <= width - 15.5, "{what}: {title:?} leaves the screen");
        assert_eq!(title.x > back.x + back.width, is_beside, "{what}: {back:?} {title:?}");
    }
}

#[test]
fn every_component_fits_all_four_viewports_with_zero_overflow() {
    for &vp in VIEWPORTS {
        for (mode, sheet, dialog) in [
            ("base", false, false),
            ("bottom_sheet", true, false),
            ("alert_dialog", false, true),
        ] {
            let (rt, layout) = laid_out(vp, sheet, dialog);
            let visible = visible_set(&rt);
            let h_scroll_items = horizontal_scroller_descendants(&rt);
            let mut overflow = Vec::new();
            for (id, n) in rt.nodes() {
                if !visible.contains(&id) || h_scroll_items.contains(&id) {
                    continue;
                }
                if let Some(f) = layout
                    .frame(id)
                    .or(n.frame)
                    .filter(|f| f.width > 0.0 || f.height > 0.0)
                    .filter(|f| f.x < -0.75 || f.x + f.width > vp.width + 0.75)
                {
                    overflow.push(format!(
                        "[{}|{mode}] {:?} tag={:?} text={:?} frame=({:.1},{:.1},{:.1},{:.1}) right={:.1} > {}",
                        vp.name, n.kind, n.tag, n.text, f.x, f.y, f.width, f.height, f.x + f.width, vp.width
                    ));
                }
            }
            assert!(overflow.is_empty(), "overflow: {overflow:?}");
            assert!(rt.node_count() > 100, "showcase should mount the full component set");
        }
    }
}

#[test]
fn every_control_is_44pt_and_voiceover_named_across_all_four_viewports() {
    for &vp in VIEWPORTS {
        for (mode, sheet, dialog) in [
            ("base", false, false),
            ("bottom_sheet", true, false),
            ("alert_dialog", false, true),
        ] {
            let (rt, layout) = laid_out(vp, sheet, dialog);
            let visible = visible_set(&rt);
            let mut small = Vec::new();
            let mut silent = Vec::new();
            for (id, n) in rt.nodes() {
                if !visible.contains(&id)
                    || !n.event_handlers.contains_key(&EventKind::Tap)
                    || n.kind == WidgetKind::Text
                {
                    continue;
                }
                if let Some(f) = layout
                    .frame(id)
                    .or(n.frame)
                    .filter(|f| f.width < 43.5 || f.height < 43.5)
                {
                    small.push(format!(
                        "[{}|{mode}] {:?} tag={:?} a11y={:?} {:.1}x{:.1}",
                        vp.name, n.kind, n.tag, n.a11y_label, f.width, f.height
                    ));
                }
                if !has_accessible_name(&rt, id) {
                    silent.push(format!(
                        "[{}|{mode}] {:?} tag={:?}",
                        vp.name, n.kind, n.tag
                    ));
                }
            }
            assert!(small.is_empty(), "sub-44pt controls: {small:?}");
            assert!(silent.is_empty(), "controls with no VoiceOver name: {silent:?}");
        }
    }
}

#[test]
fn theme_and_status_banner_wcag_contrast_guarantees() {
    for theme in [Theme::light(), Theme::dark()] {
        assert!(contrast_ratio(theme.ink, theme.surface) >= 7.0);
        assert!(contrast_ratio(theme.ink_secondary, theme.surface) >= 4.5);
        assert!(contrast_ratio(theme.info, theme.surface) >= 4.5);
        assert!(contrast_ratio(theme.success, theme.surface) >= 4.5);
        assert!(contrast_ratio(theme.warning, theme.surface) >= 4.5);
        assert!(contrast_ratio(theme.danger, theme.surface) >= 4.5);
        assert!(contrast_ratio(theme.accent_ink, theme.accent) >= 7.0);

        for kind in [
            StatusKind::Info,
            StatusKind::Success,
            StatusKind::Warning,
            StatusKind::Danger,
        ] {
            let (bg, accent, ink) = kind.colors(theme);
            assert!(
                contrast_ratio(ink, bg) >= 7.0,
                "{kind:?} body ink contrast {} < 7.0",
                contrast_ratio(ink, bg)
            );
            assert!(
                contrast_ratio(accent, bg) >= 4.5,
                "{kind:?} accent contrast {} < 4.5",
                contrast_ratio(accent, bg)
            );
        }
    }

    // Branding derives a legible on-accent ink for both dark and light accents.
    let orange = Theme::light().with_accent(0xEA58_0CFF);
    assert_eq!(orange.accent_ink, 0xFFFF_FFFF);
    assert!(contrast_ratio(orange.accent_ink, orange.accent) >= 3.0);
    let pale = Theme::light().with_accent(0xFDE0_47FF);
    assert_eq!(pale.accent_ink, 0x1118_27FF);
    assert!(contrast_ratio(pale.accent_ink, pale.accent) >= 4.5);
}

#[test]
fn responsive_primitives_adapt_across_compact_medium_and_expanded() {
    assert_eq!(Breakpoint::from_width(320.0), Breakpoint::Compact);
    assert_eq!(Breakpoint::from_width(599.0), Breakpoint::Compact);
    assert_eq!(Breakpoint::from_width(600.0), Breakpoint::Medium);
    assert_eq!(Breakpoint::from_width(839.0), Breakpoint::Medium);
    assert_eq!(Breakpoint::from_width(840.0), Breakpoint::Expanded);
    assert_eq!(Breakpoint::Compact.gutter(), 16.0);
    assert_eq!(Breakpoint::Medium.gutter(), 20.0);
    assert_eq!(Breakpoint::Expanded.gutter(), 32.0);

    // cx.responsive selects by active breakpoint.
    let mut rt_compact = Runtime::with_viewport(make_viewport(VIEWPORTS[0]));
    let mut picked_compact = 0;
    rt_compact.build(|cx| {
        picked_compact = cx.responsive(1, 2, 3);
    });
    assert_eq!(picked_compact, 1);

    let mut rt_medium = Runtime::with_viewport(make_viewport(VIEWPORTS[3]));
    let mut picked_medium = 0;
    rt_medium.build(|cx| {
        picked_medium = cx.responsive(1, 2, 3);
    });
    assert_eq!(picked_medium, 2);

    // MasterDetail stacks on Compact (375pt) and splits side-by-side on Expanded (1024pt).
    let theme = Theme::light();
    let mut rt = Runtime::with_viewport(make_viewport(VIEWPORTS[1]));
    let mut master_id = NodeId::default();
    let mut detail_id = NodeId::default();
    let mut content_id = NodeId::default();
    rt.build(|cx| {
        PageScaffold::new(theme).max_content_width(840.0).mount(cx, |cx| {
            content_id = cx
                .vstack(|cx| {
                    MasterDetail::new(theme).master_width(300.0).mount(
                        cx,
                        |cx| {
                            master_id = cx
                                .text("Master pane")
                                .font_size(theme.body)
                                .id();
                        },
                        |cx| {
                            detail_id = cx
                                .text("Detail pane")
                                .font_size(theme.body)
                                .id();
                        },
                    );
                })
                .width(Dimension::Percent(100.0))
                .id();
        });
    });

    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let _ = engine.compute(&mut rt, &mut measurer);

    // Compact (375pt): 16pt gutters -> content starts at x=16, master sits ABOVE detail.
    let c_compact = engine.frame(content_id).expect("compact content");
    let m_compact = engine.frame(master_id).expect("compact master");
    let d_compact = engine.frame(detail_id).expect("compact detail");
    assert!((c_compact.x - 16.0).abs() <= 0.5, "compact gutter: {c_compact:?}");
    assert!(d_compact.y > m_compact.y, "Compact MasterDetail should stack vertically");

    // Expanded (1024pt): max_width 840 centered -> content width <= 840 - 64, master LEFT of detail.
    rt.set_viewport(Viewport {
        width: 1024.0,
        height: 768.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets::ZERO,
        keyboard_height: 0.0,
        ..Viewport::default()
    });
    let _ = engine.compute(&mut rt, &mut measurer);
    let c_exp = engine.frame(content_id).expect("expanded content");
    let m_exp = engine.frame(master_id).expect("expanded master");
    let d_exp = engine.frame(detail_id).expect("expanded detail");
    // 1024 wide, max_width=840 -> left outer margin = (1024 - 840) / 2 = 92; + 32pt gutter = 124.
    assert!((c_exp.x - 124.0).abs() <= 1.0, "expanded centered gutter: {c_exp:?}");
    assert!(d_exp.x > m_exp.x + 250.0, "Expanded MasterDetail should split side-by-side: m={m_exp:?} d={d_exp:?}");
    assert!((d_exp.y - m_exp.y).abs() <= 1.0, "Expanded split panes should align vertically");
}

/// The error `Text` is a `reactive_text` with a second `.reactive(..)` that hides it while empty.
#[test]
fn form_field_shows_its_error_and_hides_it_when_cleared() {
    let mut rt = Runtime::with_viewport(make_viewport(VIEWPORTS[1]));
    let error: Signal<Option<String>> = rt.create_signal(None);
    let theme = Theme::light();
    rt.build(|cx| {
        form_field(cx, "Email", error, theme, |_| {});
    });
    let shown = |rt: &mut Runtime| {
        rt.flush_mutations();
        rt.nodes().any(|(_, n)| n.text.as_deref() == Some("Enter an email") && !n.visibility.hidden)
    };
    assert!(!shown(&mut rt));
    error.set(Some("Enter an email".into()));
    assert!(shown(&mut rt));
    error.set(None);
    assert!(!shown(&mut rt));
}

#[test]
fn an_input_beside_a_button_keeps_usable_width() {
    let mut rt = Runtime::with_viewport(Viewport {
        width: 375.0,
        height: 812.0,
        ..Viewport::default()
    });
    let draft = rt.create_signal(String::new());
    let input = rt.build(|cx| {
        let mut id = NodeId::default();
        cx.screen(|cx| {
            cx.hstack(|cx| {
                id = cx
                    .text_input(draft)
                    .placeholder("New task")
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .id();
                button(cx, "Add", ButtonVariant::Primary, Theme::shadcn());
            })
            .gap(8.0)
            .width(Dimension::Percent(100.0));
        })
        .padding_all(16.0);
        id
    });
    let mut layout = LayoutEngine::new();
    let _ = rt.flush_mutations();
    let _ = layout.compute(&mut rt, &mut MockTextMeasurer::new());
    let frame = layout.frame(input).expect("laid out");
    assert!(frame.width >= 100.0, "{frame:?}");
    assert!(frame.height < 60.0, "{frame:?}");
}

/// Lays `row` out in a 343pt wide row at 375pt and returns the frames of the ids it gives back.
fn row_frames(
    row: impl FnOnce(&mut UiContext<'_>, Signal<String>, &mut Vec<NodeId>),
) -> Vec<Frame> {
    let mut rt = Runtime::with_viewport(Viewport {
        width: 375.0,
        height: 812.0,
        ..Viewport::default()
    });
    let draft = rt.create_signal(String::new());
    let mut ids = Vec::new();
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.hstack(|cx| row(cx, draft, &mut ids))
                .gap(8.0)
                .width(Dimension::Percent(100.0));
        })
        .padding_all(16.0);
    });
    let mut layout = LayoutEngine::new();
    let _ = rt.flush_mutations();
    let _ = layout.compute(&mut rt, &mut MockTextMeasurer::new());
    ids.iter()
        .map(|&id| layout.frame(id).expect("laid out"))
        .collect()
}

#[test]
fn a_button_beside_other_inputs_leaves_them_usable() {
    // Growing input without `min_width(0)`.
    let growing = row_frames(|cx, draft, ids| {
        ids.push(
            cx.text_input(draft)
                .placeholder("New task")
                .flex_grow(1.0)
                .id(),
        );
        ids.push(button(cx, "Add", ButtonVariant::Primary, Theme::shadcn()).id());
    });
    assert!(growing[0].width > growing[1].width, "{growing:?}");
    // However long the text beside it is, the button keeps its label.
    for text in ["Buy milk", &"a long task ".repeat(12)] {
        let long = row_frames(|cx, _, ids| {
            ids.push(cx.text(text).flex_grow(1.0).id());
            ids.push(button(cx, "Add", ButtonVariant::Primary, Theme::shadcn()).id());
        });
        assert_eq!(long[1].width, growing[1].width, "{long:?}");
        assert!(long[1].x + long[1].width <= 375.0, "{long:?}");
    }
    // Full-width input: both shrink from the whole row.
    let full = row_frames(|cx, draft, ids| {
        ids.push(
            cx.text_input(draft)
                .placeholder("New task")
                .width(Dimension::Percent(100.0))
                .id(),
        );
        ids.push(button(cx, "Add", ButtonVariant::Primary, Theme::shadcn()).id());
    });
    assert!(full[0].width >= 100.0, "{full:?}");
}

#[test]
fn a_button_stays_full_width_without_a_growing_sibling() {
    let theme = Theme::shadcn();
    let pair = row_frames(|cx, _, ids| {
        ids.push(button(cx, "Cancel", ButtonVariant::Secondary, theme).id());
        ids.push(button(cx, "Save", ButtonVariant::Primary, theme).id());
    });
    assert!(
        (pair[0].width - pair[1].width).abs() <= 1.0,
        "two buttons share the row: {pair:?}"
    );
    assert!(pair[0].width > 150.0, "{pair:?}");
    // Nor does a growing stack of buttons take the row from one.
    let nested = row_frames(|cx, _, ids| {
        ids.push(button(cx, "Cancel", ButtonVariant::Secondary, theme).id());
        cx.vstack(|cx| {
            button(cx, "Save", ButtonVariant::Primary, theme);
        })
        .flex_grow(1.0);
    });
    assert!(nested[0].width > 150.0, "{nested:?}");
    // An empty spacer is not content, so the button keeps the row.
    let spaced = row_frames(|cx, _, ids| {
        cx.view(|_| {}).flex_grow(1.0);
        ids.push(button(cx, "Save", ButtonVariant::Primary, theme).id());
    });
    assert!(spaced[0].width > 300.0, "{spaced:?}");
    // In a column, even beside a growing input.
    let column = row_frames(|cx, draft, ids| {
        cx.vstack(|cx| {
            cx.text_input(draft).flex_grow(1.0);
            ids.push(button(cx, "Save", ButtonVariant::Primary, theme).id());
        })
        .width(Dimension::Percent(100.0));
    });
    assert!((column[0].width - 343.0).abs() <= 1.0, "{column:?}");
}

#[test]
fn text_area_is_multiline() {
    let mut rt = Runtime::new();
    let text = rt.create_signal(String::new());
    rt.build(|cx| {
        cx.screen(|cx| {
            TextArea::new("Notes", Theme::shadcn()).mount(cx, text);
        });
    });
    let (_, input) = rt
        .nodes()
        .find(|(_, n)| n.kind == WidgetKind::TextInput)
        .expect("a text input");
    assert!(TextTraits::parse(input.text_style.font_family.as_deref()).multiline);
}

#[test]
fn carousel_dots_follow_the_settled_scroll_offset() {
    let mut rt = Runtime::with_viewport(make_viewport(VIEWPORTS[1]));
    let active = rt.create_signal(0usize);
    let theme = Theme::light();
    rt.build(|cx| {
        cx.screen(|cx| {
            carousel(cx, 3, 140.0, active, theme, |cx| {
                for _ in 0..3 {
                    cx.view(|_| {})
                        .width(Dimension::Percent(100.0))
                        .height(Dimension::Px(140.0));
                }
            });
        });
    });
    let _ = rt.flush_mutations();
    let _ = LayoutEngine::new().compute(&mut rt, &mut MockTextMeasurer::new());
    let (width, handler) = rt
        .nodes()
        .find(|(_, n)| n.kind == WidgetKind::ScrollView)
        .map(|(_, n)| {
            (
                n.frame.expect("laid out").width,
                n.event_handlers[&EventKind::Scroll],
            )
        })
        .expect("slide track");
    for (slide, expected) in [(1.0, 1), (2.0, 2), (9.0, 2), (0.0, 0)] {
        assert!(rt.dispatch_event(
            handler,
            EventPayload::Scroll {
                x: slide * (width + theme.m),
                y: 0.0
            }
        ));
        let _ = rt.flush_mutations();
        assert_eq!(rt.get_signal(active), expected, "scrolled {slide} slides");
    }
    // A dot tap is not undone by the next flush.
    active.set(1);
    let _ = rt.flush_mutations();
    assert_eq!(rt.get_signal(active), 1);
}

/// `scion verify` found forty-six of these in the screens that `scion new` writes, once they were declared as routes.
#[test]
fn everything_a_product_card_takes_taps_with_is_as_high_as_a_finger() {
    let mut rt = Runtime::with_viewport(Viewport { width: 375.0, height: 812.0, ..Viewport::default() });
    let theme = Theme::for_mode(false);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            ProductCard::new("Starter Kit", "$0.00", theme).artwork_symbol("sparkles", theme.accent).mount(cx, || {}, |_| {}, |_| {});
        });
    });
    rt.flush_mutations();
    LayoutEngine::new().compute(&mut rt, &mut MockTextMeasurer::new());
    let taps: Vec<_> = rt.nodes().filter(|(_, node)| node.event_handlers.contains_key(&EventKind::Tap)).collect();
    assert_eq!(taps.len(), 2, "the stage and the title");
    for (_, node) in taps {
        assert!(node.frame.is_some_and(|frame| frame.height >= theme.min_hit), "{:?} {:?}", node.a11y_label, node.frame);
        assert!(node.a11y_label.is_some());
    }
}
