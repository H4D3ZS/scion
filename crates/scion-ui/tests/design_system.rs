//! The first-party design system mounts every component on real primitives and lays out
//! cleanly at phone width: no node overflows `[0, 375]`, every interactive control is at least
//! 44pt, and every control exposes a VoiceOver name. Also pins the theme's contrast guarantees.

use scion_ui::prelude::*;

const W: f32 = 375.0;
const H: f32 = 812.0;

fn build_showcase(rt: &mut Runtime) {
    let theme = Theme::light().with_accent(0xEA58_0CFF);
    let query = rt.create_signal(String::new());
    let email = rt.create_signal(String::new());
    let qty = rt.create_signal(1u8);
    let active = rt.create_signal(0usize);
    rt.build(|cx| {
        cx.screen(|cx| {
        cx.vstack(|cx| {
            app_bar(cx, "Showcase", theme, Some(|| {}));
            search_field(cx, "Search for sneakers, brands...", query, theme);
            text_field(cx, "Email", "you@example.com", email, theme);
            button(cx, "Primary", ButtonVariant::Primary, theme).on_tap(|| {});
            button(cx, "Secondary", ButtonVariant::Secondary, theme).on_tap(|| {});
            button(cx, "Ghost", ButtonVariant::Ghost, theme).on_tap(|| {});
            button(cx, "Sign Out", ButtonVariant::Destructive, theme).on_tap(|| {});
            cx.hstack(|cx| {
                chip(cx, "All", true, theme).on_tap(|| {});
                chip(cx, "Running", false, theme).on_tap(|| {});
            })
            .gap(theme.s);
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
            skeleton(cx, Dimension::Percent(100.0), 120.0, theme);
            empty_state(cx, "bag", "Your bag is empty", "Browse the drops.", theme, |cx| {
                button(cx, "Browse", ButtonVariant::Primary, theme).on_tap(|| {});
            });
            sticky_bar(cx, theme, |cx| {
                cx.text("$115.00")
                    .font_size(theme.title)
                    .font_weight(700)
                    .text_color(theme.ink)
                    .flex_grow(1.0);
                button(cx, "Add to Bag", ButtonVariant::Primary, theme).on_tap(|| {});
            });
            tab_dock(
                cx,
                &[("house.fill", "Home"), ("magnifyingglass", "Search"), ("bag.fill", "Cart")],
                theme,
                move |i| active.get() == i,
                move |i| active.set(i),
            );
        })
        .width(Dimension::Percent(100.0));
        });
    });
}

fn laid_out() -> (Runtime, LayoutEngine) {
    let mut rt = Runtime::with_viewport(Viewport {
        width: W,
        height: H,
        scale_factor: 3.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets { top: 47.0, bottom: 34.0, left: 0.0, right: 0.0 },
        keyboard_height: 0.0,
    });
    build_showcase(&mut rt);
    let _ = rt.flush_mutations();
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let _ = layout.compute(&mut rt, &mut measurer);
    (rt, layout)
}

#[test]
fn every_component_fits_phone_width() {
    let (rt, layout) = laid_out();
    let mut overflow = Vec::new();
    for (id, n) in rt.nodes() {
        if let Some(f) = layout
            .frame(id)
            .or(n.frame)
            .filter(|f| f.x < -0.75 || f.x + f.width > W + 0.75)
        {
            overflow.push(format!("{:?} tag={:?} right={}", n.kind, n.tag, f.x + f.width));
        }
    }
    assert!(overflow.is_empty(), "overflow: {overflow:?}");
    assert!(rt.node_count() > 40, "showcase should mount the full component set");
}

#[test]
fn every_control_is_44pt_and_named() {
    let (rt, layout) = laid_out();
    let mut small = Vec::new();
    let mut silent = Vec::new();
    for (id, n) in rt.nodes() {
        if !n.event_handlers.contains_key(&EventKind::Tap) || n.kind == WidgetKind::Text {
            continue;
        }
        if let Some(f) = layout
            .frame(id)
            .or(n.frame)
            .filter(|f| f.width < 43.5 || f.height < 43.5)
        {
            small.push(format!("{:?} {}x{}", n.kind, f.width, f.height));
        }
        let named = n.a11y_label.as_deref().is_some_and(|s| !s.is_empty())
            || n.text.as_deref().is_some_and(|s| !s.is_empty())
            || n.children.iter().any(|c| {
                rt.get_node(*c)
                    .and_then(|k| k.text.clone())
                    .is_some_and(|t| !t.is_empty())
            });
        if !named {
            silent.push(format!("{:?} tag={:?}", n.kind, n.tag));
        }
    }
    assert!(small.is_empty(), "sub-44pt controls: {small:?}");
    assert!(silent.is_empty(), "controls with no VoiceOver name: {silent:?}");
}

#[test]
fn theme_contrast_guarantees() {
    let light = Theme::light();
    assert!(contrast_ratio(light.ink, light.surface) >= 7.0);
    assert!(contrast_ratio(light.ink_secondary, light.surface) >= 4.5);
    assert!(contrast_ratio(light.success, light.surface) >= 4.5);
    assert!(contrast_ratio(light.danger, light.surface) >= 4.5);
    // Branding derives a legible on-accent ink for both dark and light accents.
    let orange = Theme::light().with_accent(0xEA58_0CFF);
    assert_eq!(orange.accent_ink, 0xFFFF_FFFF);
    assert!(contrast_ratio(orange.accent_ink, orange.accent) >= 3.0);
    let pale = Theme::light().with_accent(0xFDE0_47FF);
    assert_eq!(pale.accent_ink, 0x1118_27FF);
    assert!(contrast_ratio(pale.accent_ink, pale.accent) >= 4.5);
    let dark = Theme::dark();
    assert!(contrast_ratio(dark.ink, dark.surface) >= 7.0);
    assert!(contrast_ratio(dark.accent_ink, dark.accent) >= 7.0);
}
