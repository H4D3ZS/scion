use scion::prelude::*;

/// Builds a feed + shop + chat + dashboard screen with springs and a shader hero.
pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Material3.resolve(cx);
        let tab = cx.use_state(0usize);
        let bag = cx.use_state(0u32);
        let bag_label = cx.use_derived(move || format!("Bag ({})", bag.get()));
        let draft = cx.use_state(String::new());
        let (liked, saved) = (cx.use_state(false), cx.use_state(false));
        let (favorite, colorway) = (cx.use_state(false), cx.use_state(0usize));

        PageScaffold::new(theme).dock_clearance(0.0).mount(cx, move |cx| {
            // Shader hero with a glass pill and a spring-animated badge.
            cx.vstack(move |cx| {
                cx.text("Smoke test").text_style(TextStyle::display(theme));
                let badge = Row::new(cx, move |cx| {
                    cx.reactive_text(move || bag_label.get()).text_style(TextStyle::label(theme));
                })
                .padding(Theme::inset(theme.s))
                .corner_radius(16.0)
                .glass_blur(GlassBlur::Regular)
                .id();
                cx.use_effect(move || {
                    if bag.get() > 0 {
                        let up = MotionTransform { scale: 1.08, ..MotionTransform::IDENTITY };
                        animate_to(badge, up, Spring::spatial());
                    }
                });
            })
            .gap(theme.s)
            .padding(Theme::inset(theme.xl))
            .corner_radius(28.0)
            .shader(Shader::aurora_from(&theme));

            // Social.
            story_rail(cx, &[StoryItem::new("Jules", "JL"), StoryItem::new("Mika", "MK")], theme, |_| {});
            let post = Post {
                author: "Jules Laurent".into(),
                handle: "jules".into(),
                initials: "JL".into(),
                time: "1h".into(),
                body: "Fog lifted at mile six.".into(),
                media: Vec::new(),
                likes: 12,
                comments: 3,
                shares: 1,
            };
            post_card(cx, &post, liked, saved, theme);

            // Commerce.
            let shoe = Listing::new("Pegasus 41", "Nike", "$139.00", "shoe");
            listing_card(cx, &shoe, favorite, colorway, theme, || {}, move || bag.update(|n| *n += 1));

            // Chat.
            message_bubble(cx, "See you at 6?", MessageDirection::Incoming, GroupPosition::Single, Some("5:58"), None, theme);
            message_bubble(cx, "On my way", MessageDirection::Outgoing, GroupPosition::Single, Some("5:59"), Some(Receipt::Read), theme);
            chat_input_dock(cx, draft, theme, || {}, move |_| draft.set(String::new()));

            // Dashboard.
            ResponsiveGrid::with_min_width(160.0).mount(cx, move |cx| {
                metric_card(cx, &Metric::new("Revenue", "$48,210", "+12.4%", Trend::Up, &[3.0, 4.0, 3.5, 5.0, 6.2]), theme);
                metric_card(cx, &Metric::new("Orders", "1,284", "+3.1%", Trend::Up, &[2.0, 2.4, 2.2, 2.9, 3.1]), theme);
            });
        });
        tab_dock(
            cx,
            &[("house", "Home"), ("bag", "Shop"), ("bubble.left", "Chat"), ("chart.bar", "Stats")],
            theme,
            move |i| tab.get() == i,
            move |i| tab.set(i),
        );
    });
}

