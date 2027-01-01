//! Commerce & marketplace kit: [`listing_card`], [`hero_carousel`], [`filter_chip_rail`],
//! [`price_breakdown_card`], [`order_timeline`], [`review_summary`], [`sticky_checkout_bar`],
//! and [`booking_slot_picker`].

use std::rc::Rc;

use scion_core::{
    A11yRole, Align, Dimension, EventKind, EventPayload, HapticStyle, Insets, Justify,
    LayoutStyle, NodeBuilder, ScrollAxis, Signal, UiContext,
};
use scion_layout::GridColumns;

use super::{Tone, grouped, hairline, ink_on, status_pill};
use crate::fit::Fit;
use crate::components::{button, ButtonVariant};
use crate::controls::{CalendarDate, day_chip};
use crate::hero::{self, Heroic};
use crate::icon::Icon;
use crate::rich::sale_price;
use crate::theme::{Elevated, Elevation, Theme};
use crate::motion::{Kinetic, Spring, scroll_to_x};
use crate::typography::{TextStyle, Typography};

/// Semantic tag for a paged (snap-per-page) horizontal scroller.
pub const PAGED_TAG: &str = "scion:paged";

/// A product / marketplace listing.
#[derive(Clone, Debug, PartialEq)]
pub struct Listing {
    /// Title ("Air Max 90").
    pub title: String,
    /// Brand or seller line.
    pub brand: String,
    /// Formatted current price ("$129.00").
    pub price: String,
    /// Formatted original price when discounted.
    pub compare_at: Option<String>,
    /// Formatted rating ("4.8").
    pub rating: Option<String>,
    /// Badge row (`label`, `tone`).
    pub badges: Vec<(String, Tone)>,
    /// Colorways (`name`, `rgba`); the selected one tints the artwork.
    pub colorways: Vec<(String, u32)>,
    /// Platform symbol drawn on the stage.
    pub symbol: String,
}

impl Listing {
    /// A listing with a title, brand, price, and stage symbol.
    pub fn new(
        title: impl Into<String>,
        brand: impl Into<String>,
        price: impl Into<String>,
        symbol: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            brand: brand.into(),
            price: price.into(),
            compare_at: None,
            rating: None,
            badges: Vec::new(),
            colorways: Vec::new(),
            symbol: symbol.into(),
        }
    }
}

/// A listing card: aspect-locked stage with the artwork tinted by the live colorway and a
/// top-right heart, an interactive colorway swatch strip, a badge row, title and brand, and a
/// tabular price row with a circular add button.
pub fn listing_card<'a>(
    cx: &'a mut UiContext<'_>,
    listing: &Listing,
    favorite: Signal<bool>,
    colorway: Signal<usize>,
    theme: Theme,
    on_open: impl Fn() + Clone + 'static,
    on_add: impl Fn() + 'static,
) -> NodeBuilder<'a> {
    listing_card_impl(cx, listing, favorite, colorway, theme, on_open, on_add, None)
}

/// A [`listing_card`] whose stage opens `detail` page `index` with a hero morph (the stage flies
/// into the detail sheet's stage, and back on close).
#[allow(clippy::too_many_arguments)]
pub fn listing_card_with_detail<'a>(
    cx: &'a mut UiContext<'_>,
    listing: &Listing,
    favorite: Signal<bool>,
    colorway: Signal<usize>,
    detail: ProductDetail,
    index: usize,
    theme: Theme,
    on_add: impl Fn() + 'static,
) -> NodeBuilder<'a> {
    let key = ProductDetail::card_key(index);
    listing_card_impl(cx, listing, favorite, colorway, theme, move || detail.show(index), on_add, Some(key))
}

#[allow(clippy::too_many_arguments)]
fn listing_card_impl<'a>(
    cx: &'a mut UiContext<'_>,
    listing: &Listing,
    favorite: Signal<bool>,
    colorway: Signal<usize>,
    theme: Theme,
    on_open: impl Fn() + Clone + 'static,
    on_add: impl Fn() + 'static,
    hero_key: Option<String>,
) -> NodeBuilder<'a> {
    let listing = listing.clone();
    let tints: Vec<u32> = listing.colorways.iter().map(|(_, c)| *c).collect();
    let lead = tints.first().copied().unwrap_or(theme.ink);
    let title = listing.title.clone();
    cx.vstack(move |cx| {
        let open_stage = on_open.clone();
        let stage_tints = tints.clone();
        let symbol = listing.symbol.clone();
        let stage_label = format!("{}, view details", listing.title);
        let stage = cx.zstack(move |cx| {
            cx.vstack(move |cx| {
                Icon::system(symbol, 72.0, lead)
                    .mount(cx)
                    .reactive(move |patch| {
                        let i = colorway.get();
                        patch.set_text_color(stage_tints.get(i).copied().unwrap_or(lead));
                    });
            })
            .a11y_label(stage_label)
            .a11y_role(A11yRole::Button)
            .justify_content(Justify::Center)
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0))
            .on_tap(open_stage);
            cx.hstack(move |cx| {
                cx.vstack(move |cx| {
                    Icon::system("heart", 20.0, theme.ink_muted)
                        .mount(cx)
                        .reactive(move |patch| patch.set_hidden(favorite.get()));
                    Icon::system("heart.fill", 20.0, theme.danger)
                        .mount(cx)
                        .reactive(move |patch| patch.set_hidden(!favorite.get()));
                })
                .a11y_label("Favorite")
                .a11y_role(A11yRole::Button)
                .justify_content(Justify::Center)
                .align_items(Align::Center)
                .width(Dimension::Px(theme.min_hit))
                .height(Dimension::Px(theme.min_hit))
                .interactive_press()
                .haptic(HapticStyle::Light)
                .on_tap(move || favorite.update(|f| *f = !*f));
            })
            .justify_content(Justify::End)
            .align_self(Align::Start)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Px(theme.min_hit));
        })
        .tag("listing-stage")
        .background(theme.stage)
        .corner_radius(theme.radius_card)
        .width(Dimension::Percent(100.0))
        .aspect_ratio(1.0);
        if let Some(key) = hero_key {
            stage.hero(key);
        }

        if listing.colorways.len() > 1 {
            let colorways = listing.colorways.clone();
            cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
                for (i, (name, rgba)) in colorways.into_iter().enumerate() {
                    cx.vstack(move |cx| {
                        cx.view(|_| {})
                            .width(Dimension::Px(18.0))
                            .height(Dimension::Px(18.0))
                            .corner_radius(9.0)
                            .background(rgba)
                            .border(theme.hairline_width, theme.hairline)
                            .reactive(move |patch| {
                                let on = colorway.get() == i;
                                patch.set_background(scion_core::BackgroundStyle {
                                    color_rgba: rgba,
                                    corner_radius: 9.0,
                                    border_width: if on { 2.0 } else { theme.hairline_width },
                                    border_rgba: if on { theme.ink } else { theme.hairline },
                                });
                            });
                    })
                    .a11y_label(name)
                    .a11y_role(A11yRole::Button)
                    .justify_content(Justify::Center)
                    .align_items(Align::Center)
                    .width(Dimension::Px(theme.min_hit))
                    .height(Dimension::Px(theme.min_hit))
                    .flex_shrink(0.0)
                    .haptic(HapticStyle::Selection)
                    .on_tap(move || colorway.set(i));
                }
            })
            .tag("listing-swatches")
            .width(Dimension::Percent(100.0));
        }

        if !listing.badges.is_empty() {
            let badges = listing.badges.clone();
            cx.hstack(move |cx| {
                for (label, tone) in badges {
                    status_pill(cx, label, tone, theme);
                }
            })
            .flex_wrap(true)
            .gap(theme.xs)
            .width(Dimension::Percent(100.0));
        }

        cx.vstack(|cx| {
            cx.text(listing.brand.clone())
                .text_style(TextStyle::caption(theme).weight(700));
            cx.text(listing.title.clone())
                .text_style(TextStyle::body(theme).weight(700));
            if let Some(r) = listing.rating.clone() {
                cx.hstack(move |cx| {
                    Icon::system("star.fill", 12.0, theme.star).mount(cx);
                    cx.text(r).text_style(TextStyle::caption(theme).tabular());
                })
                .align_items(Align::Center)
                .gap(theme.xs);
            }
        })
        .gap(2.0)
        .width(Dimension::Percent(100.0));

        cx.hstack(move |cx| {
            cx.vstack(|cx| {
                // Current price, struck original and -N% in one native text node (wraps as a
                // unit on narrow cards).
                sale_price(cx, &listing.price, listing.compare_at.as_deref(), TextStyle::title(theme), theme)
                    .width(Dimension::Percent(100.0));
            })
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
            cx.vstack(|cx| {
                cx.vstack(|cx| {
                    Icon::system("plus", 16.0, theme.accent_ink).weight(700).mount(cx);
                })
                .justify_content(Justify::Center)
                .align_items(Align::Center)
                .width(Dimension::Px(36.0))
                .height(Dimension::Px(36.0))
                .corner_radius(18.0)
                .background(theme.accent);
            })
            .a11y_label(format!("Add {title} to bag"))
            .a11y_role(A11yRole::Button)
            .justify_content(Justify::Center)
            .align_items(Align::Center)
            .width(Dimension::Px(theme.min_hit))
            .height(Dimension::Px(theme.min_hit))
            .flex_shrink(0.0)
            .interactive_press()
            .haptic(HapticStyle::Medium)
            .on_tap(on_add);
        })
        .align_items(Align::End)
        .width(Dimension::Percent(100.0));
    })
    .tag("listing-card")
    .gap(theme.s)
    .padding(Insets::all(theme.s))
    .elevated(theme, Elevation::Card)
    .width(Dimension::Percent(100.0))
    .min_width(Dimension::Px(0.0))
}

/// One slide of a [`hero_carousel`].
#[derive(Clone, Debug, PartialEq)]
pub struct HeroSlide {
    /// Small caps eyebrow ("DROP 04").
    pub eyebrow: String,
    /// Headline.
    pub title: String,
    /// Call-to-action label.
    pub cta: String,
    /// Slide fill (ink is derived for legibility).
    pub fill: u32,
    /// Symbol drawn on the slide.
    pub symbol: String,
}

impl HeroSlide {
    /// A slide.
    pub fn new(
        eyebrow: impl Into<String>,
        title: impl Into<String>,
        cta: impl Into<String>,
        fill: u32,
        symbol: impl Into<String>,
    ) -> Self {
        Self {
            eyebrow: eyebrow.into(),
            title: title.into(),
            cta: cta.into(),
            fill,
            symbol: symbol.into(),
        }
    }
}

/// Height of a [`hero_carousel`] slide.
pub const HERO_HEIGHT: f32 = 188.0;

fn indicator_layout(active: bool) -> LayoutStyle {
    LayoutStyle {
        width: Dimension::Px(if active { 22.0 } else { 6.0 }),
        height: Dimension::Px(6.0),
        flex_shrink: 0.0,
        ..LayoutStyle::default()
    }
}

/// A paged hero carousel: full-width slides that snap one page per swipe, with expanding pill
/// indicators that spring to the settled page. `on_cta(i)` fires from a slide's button.
///
/// `page_width` is the scroller's width in points (pass the content width; it maps the native
/// settled offset to a page index).
pub fn hero_carousel<'a>(
    cx: &'a mut UiContext<'_>,
    slides: &[HeroSlide],
    active: Signal<usize>,
    page_width: f32,
    theme: Theme,
    on_cta: impl Fn(usize) + Clone + 'static,
) -> NodeBuilder<'a> {
    let slides = slides.to_vec();
    let count = slides.len();
    let page = page_width.max(1.0);
    cx.vstack(move |cx| {
        let scroller_id = cx
            .scroll_view(ScrollAxis::Horizontal, move |cx| {
                for (i, slide) in slides.into_iter().enumerate() {
                    let ink = ink_on(slide.fill);
                    let cta = on_cta.clone();
                    let cta_label = slide.cta.clone();
                    cx.zstack(move |cx| {
                        cx.vstack(move |cx| {
                            Icon::system(slide.symbol.clone(), 120.0, (ink & 0xFFFF_FF00) | 0x2E)
                                .mount(cx);
                        })
                        .justify_content(Justify::Center)
                        .align_items(Align::End)
                        .padding(Insets::symmetric(0.0, theme.l))
                        .width(Dimension::Percent(100.0))
                        .height(Dimension::Percent(100.0));
                        cx.vstack(move |cx| {
                            cx.text(slide.eyebrow)
                                .text_style(TextStyle::caption(theme).weight(800).color(ink));
                            cx.text(slide.title)
                                .text_style(TextStyle::headline(theme).color(ink))
                                .max_width(Dimension::Percent(70.0));
                            cx.view(|_| {}).flex_grow(1.0);
                            cx.button(cta_label.clone())
                                .a11y_label(cta_label)
                                .font_size(theme.meta)
                                .font_weight(700)
                                .text_color(slide.fill)
                                .background(ink)
                                .corner_radius(theme.radius_pill)
                                .min_height(theme.min_hit)
                                .padding(Insets::symmetric(theme.s, theme.l))
                                .align_self(Align::Start)
                                .haptic(HapticStyle::Medium)
                                .on_tap(move || cta(i));
                        })
                        .gap(theme.xs)
                        .padding(Insets::all(theme.l))
                        .width(Dimension::Percent(100.0))
                        .height(Dimension::Percent(100.0));
                    })
                    .background(slide.fill)
                    .corner_radius(theme.radius_card)
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Px(HERO_HEIGHT))
                    .flex_shrink(0.0);
                }
            })
            .tag(PAGED_TAG)
            .a11y_label(format!("Featured, {count} slides"))
            .width(Dimension::Percent(100.0))
            .height(Dimension::Px(HERO_HEIGHT))
            .on_event(EventKind::Scroll, move |payload| {
                if let EventPayload::Scroll { x, .. } = payload {
                    let i = ((x / page).round().max(0.0) as usize).min(count.saturating_sub(1));
                    active.set_if_changed(i);
                }
            })
            .id();
        cx.hstack(move |cx| {
            for i in 0..count {
                cx.vstack(move |cx| {
                    cx.view(|_| {})
                        .layout(indicator_layout(i == 0))
                        .corner_radius(3.0)
                        .background(theme.hairline)
                        .transition(Spring::tactile().transition())
                        .reactive(move |patch| {
                            let on = active.get() == i;
                            patch.set_layout(indicator_layout(on));
                            patch.set_background_color(if on { theme.ink } else { theme.hairline });
                        });
                })
                .a11y_label(format!("Slide {} of {}", i + 1, count))
                .a11y_role(A11yRole::Button)
                .min_width(Dimension::Px(theme.min_hit))
                .min_height(theme.min_hit)
                .align_items(Align::Center)
                .justify_content(Justify::Center)
                .haptic(HapticStyle::Light)
                .on_tap(move || {
                    active.set(i);
                    scroll_to_x(scroller_id, i as f32 * page, true);
                });
            }
        })
        .tag("hero-indicators")
        .justify_content(Justify::Center)
        .align_items(Align::Center)
        .gap(2.0)
        .width(Dimension::Percent(100.0));
    })
    .tag("hero-carousel")
    .gap(theme.s)
    .width(Dimension::Percent(100.0))
}

/// `(fill, ink)` for a filter chip: selected chips invert to an ink fill with surface-colored
/// text (always >= 7:1 in every preset), unselected chips sit on the elevated surface.
#[must_use]
pub const fn filter_chip_colors(theme: Theme, selected: bool) -> (u32, u32) {
    if selected {
        (theme.ink, theme.surface_elevated)
    } else {
        (theme.surface_elevated, theme.chip_ink)
    }
}

/// A horizontally scrolling rail of filter chips bound to `selected`.
pub fn filter_chip_rail<'a>(
    cx: &'a mut UiContext<'_>,
    labels: &[&str],
    selected: Signal<usize>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let labels: Vec<String> = labels.iter().map(|s| (*s).to_string()).collect();
    cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
        for (i, label) in labels.into_iter().enumerate() {
            let (bg, ink) = filter_chip_colors(theme, i == 0);
            cx.button(label.clone())
                .a11y_label(label)
                .font_size(theme.meta)
                .font_weight(700)
                .text_color(ink)
                .background(bg)
                .border(theme.hairline_width, theme.hairline)
                .corner_radius(theme.radius_pill)
                .min_height(theme.min_hit)
                .padding(Insets::symmetric(theme.s, theme.l))
                .flex_shrink(0.0)
                .haptic(HapticStyle::Selection)
                .reactive(move |patch| {
                    let (bg, ink) = filter_chip_colors(theme, selected.get() == i);
                    patch.set_background(scion_core::BackgroundStyle {
                        color_rgba: bg,
                        corner_radius: theme.radius_pill,
                        border_width: theme.hairline_width,
                        border_rgba: theme.hairline,
                    });
                    patch.set_text_color(ink);
                })
                .on_tap(move || selected.set(i));
        }
    })
    .tag("filter-chip-rail")
    .gap(theme.s)
    .width(Dimension::Percent(100.0))
}

/// One line of a [`price_breakdown_card`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriceLine {
    /// Label ("Subtotal").
    pub label: String,
    /// Formatted amount ("$240.00", "-$20.00").
    pub amount: String,
    /// Tone of the amount (e.g. `Success` for discounts).
    pub tone: Tone,
}

impl PriceLine {
    /// A neutral line.
    pub fn new(label: impl Into<String>, amount: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            amount: amount.into(),
            tone: Tone::Neutral,
        }
    }

    /// Sets the amount tone.
    #[must_use]
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
}

/// An order summary card: tabular line items, a hairline, and a bold total.
pub fn price_breakdown_card<'a>(
    cx: &'a mut UiContext<'_>,
    lines: &[PriceLine],
    total_label: impl Into<String>,
    total: impl Into<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let lines = lines.to_vec();
    let total_label = total_label.into();
    let total = total.into();
    cx.vstack(move |cx| {
        cx.text("Order summary").text_style(TextStyle::title(theme));
        for line in lines {
            let color = match line.tone {
                Tone::Neutral => theme.ink,
                t => t.solid(theme),
            };
            cx.hstack(move |cx| {
                cx.text(line.label)
                    .text_style(TextStyle::body(theme).color(theme.ink_secondary))
                    .flex_grow(1.0);
                cx.text(line.amount)
                    .text_style(TextStyle::body(theme).color(color).weight(600).tabular());
            })
            .flex_wrap(true)
            .align_items(Align::Center)
            .gap(theme.m)
            .width(Dimension::Percent(100.0));
        }
        hairline(cx, theme);
        cx.hstack(move |cx| {
            cx.text(total_label)
                .text_style(TextStyle::title(theme))
                .flex_grow(1.0);
            cx.text(total)
                .text_style(TextStyle::title(theme).weight(800).tabular());
        })
        .flex_wrap(true)
        .align_items(Align::Center)
        .gap(theme.m)
        .width(Dimension::Percent(100.0));
    })
    .tag("price-breakdown")
    .gap(theme.m)
    .padding(Insets::all(theme.l))
    .elevated(theme, Elevation::Card)
    .width(Dimension::Percent(100.0))
}

/// One step of an [`order_timeline`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineStep {
    /// Step title ("Shipped").
    pub title: String,
    /// Supporting detail ("UPS 1Z999...").
    pub detail: String,
    /// Timestamp ("Dec 9, 10:42").
    pub time: String,
}

impl TimelineStep {
    /// A step.
    pub fn new(title: impl Into<String>, detail: impl Into<String>, time: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            detail: detail.into(),
            time: time.into(),
        }
    }
}

/// A vertical step tracker: completed steps (`< current`) are checked in the accent color, the
/// current step pulses with a ring, and pending steps are hairline outlines.
pub fn order_timeline<'a>(
    cx: &'a mut UiContext<'_>,
    steps: &[TimelineStep],
    current: usize,
    theme: Theme,
) -> NodeBuilder<'a> {
    let steps = steps.to_vec();
    let last = steps.len().saturating_sub(1);
    cx.vstack(move |cx| {
        for (i, step) in steps.into_iter().enumerate() {
            let done = i < current;
            let now = i == current;
            let state = if done {
                "complete"
            } else if now {
                "in progress"
            } else {
                "pending"
            };
            cx.hstack(move |cx| {
                cx.vstack(move |cx| {
                    cx.vstack(move |cx| {
                        if done {
                            Icon::system("checkmark", 12.0, theme.accent_ink).weight(800).mount(cx);
                        } else if now {
                            // The live step breathes so the eye finds it immediately.
                            let dot = cx
                                .view(|_| {})
                                .width(Dimension::Px(8.0))
                                .height(Dimension::Px(8.0))
                                .corner_radius(4.0)
                                .background(theme.accent)
                                .id();
                            crate::motion::pulse(dot, 1400, 0);
                        }
                    })
                    .justify_content(Justify::Center)
                    .align_items(Align::Center)
                    .width(Dimension::Px(22.0))
                    .height(Dimension::Px(22.0))
                    .corner_radius(11.0)
                    .background(if done { theme.accent } else { theme.surface_elevated })
                    .border(
                        if done { 0.0 } else { 2.0 },
                        if now { theme.accent } else { theme.hairline },
                    );
                    if i != last {
                        cx.view(|_| {})
                            .width(Dimension::Px(2.0))
                            .flex_grow(1.0)
                            .min_height(Dimension::Px(16.0))
                            .background(if done { theme.accent } else { theme.hairline });
                    }
                })
                .align_items(Align::Center)
                .gap(theme.xs)
                .width(Dimension::Px(22.0))
                .flex_shrink(0.0);
                cx.vstack(move |cx| {
                    cx.text(step.title)
                        .text_style(TextStyle::body(theme).weight(700).color(if done || now {
                            theme.ink
                        } else {
                            theme.ink_secondary
                        }));
                    if !step.detail.is_empty() {
                        cx.text(step.detail).text_style(TextStyle::label(theme).weight(400));
                    }
                    if !step.time.is_empty() {
                        cx.text(step.time).text_style(TextStyle::caption(theme).tabular());
                    }
                })
                .gap(2.0)
                .padding(Insets {
                    top: 0.0,
                    bottom: if i == last { 0.0 } else { theme.l },
                    left: 0.0,
                    right: 0.0,
                })
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
            })
            .a11y_label(format!("Step {}: {}", i + 1, state))
            .gap(theme.m)
            .width(Dimension::Percent(100.0));
        }
    })
    .tag("order-timeline")
    .width(Dimension::Percent(100.0))
}

/// Aggregate review statistics for [`review_summary`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewStats {
    /// Average rating in tenths of a star (`46` = 4.6).
    pub average_tenths: u16,
    /// Counts for 5, 4, 3, 2, 1 stars.
    pub histogram: [u32; 5],
    /// Percentage of reviews from verified buyers.
    pub verified_pct: u8,
}

impl ReviewStats {
    /// Total number of reviews.
    #[must_use]
    pub fn total(&self) -> u32 {
        self.histogram.iter().sum()
    }
}

fn star_symbol(position: u16, average_tenths: u16) -> &'static str {
    let filled_tenths = average_tenths.saturating_sub(position * 10);
    if filled_tenths >= 8 {
        "star.fill"
    } else if filled_tenths >= 3 {
        "star.leadinghalf.filled"
    } else {
        "star"
    }
}

/// A review summary: large tabular average, star row, total, verified-buyer tag, and a 5..1
/// star histogram with proportional bars.
pub fn review_summary<'a>(cx: &'a mut UiContext<'_>, stats: ReviewStats, theme: Theme) -> NodeBuilder<'a> {
    let total = stats.total();
    let max = stats.histogram.iter().copied().max().unwrap_or(0).max(1);
    // The columns beside the bars are as wide as their widest figure, so that the bars begin and end together.
    let fit = Fit::of(cx.viewport());
    let figure = TextStyle::caption(theme).tabular();
    let star_room = fit.line("5", figure).max(10.0);
    let bars_room = star_room + 72.0 + 2.0 * theme.s + fit.line(&grouped(u64::from(max)), figure).max(32.0);
    let count_room = fit.line(&grouped(u64::from(max)), figure).max(32.0);
    cx.hstack(move |cx| {
        cx.vstack(move |cx| {
            cx.text(format!("{}.{}", stats.average_tenths / 10, stats.average_tenths % 10))
                .text_style(TextStyle::display(theme).tabular());
            cx.hstack(move |cx| {
                for p in 0..5u16 {
                    Icon::system(star_symbol(p, stats.average_tenths), 14.0, theme.star).mount(cx);
                }
            })
            .gap(2.0);
            cx.text(format!("{} reviews", grouped(u64::from(total))))
                .text_style(TextStyle::caption(theme).tabular());
            cx.hstack(move |cx| {
                Icon::system("checkmark.seal.fill", 12.0, theme.success).mount(cx);
                cx.text(format!("{}% verified", stats.verified_pct))
                    .text_style(TextStyle::caption(theme).color(theme.success).weight(700).tabular());
            })
            .align_items(Align::Center)
            .gap(theme.xs);
        })
        .a11y_label(format!(
            "Rated {}.{} out of 5 from {} reviews",
            stats.average_tenths / 10,
            stats.average_tenths % 10,
            total
        ))
        .gap(theme.xs)
        .flex_shrink(0.0);
        cx.vstack(move |cx| {
            for (row, count) in stats.histogram.into_iter().enumerate() {
                let stars = 5 - row;
                let pct = count as f32 / max as f32 * 100.0;
                cx.hstack(move |cx| {
                    cx.text(stars.to_string())
                        .text_style(figure)
                        .flex_shrink(0.0)
                        .width(Dimension::Px(star_room));
                    cx.hstack(move |cx| {
                        cx.view(|_| {})
                            .width(Dimension::Percent(pct))
                            .height(Dimension::Percent(100.0))
                            .corner_radius(3.0)
                            .background(theme.star);
                    })
                    .height(Dimension::Px(6.0))
                    .corner_radius(3.0)
                    .background(theme.chip_bg)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                    cx.text(grouped(u64::from(count)))
                        .text_style(figure)
                        .flex_shrink(0.0)
                        .width(Dimension::Px(count_room));
                })
                .align_items(Align::Center)
                .gap(theme.s)
                .width(Dimension::Percent(100.0));
            }
        })
        .justify_content(Justify::Center)
        .gap(6.0)
        .width(Dimension::Px(bars_room))
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
    })
    .tag("review-summary")
    // The bars go below the average where large type leaves them too little to be compared.
    .flex_wrap(true)
    .align_items(Align::Center)
    .gap(theme.l)
    .padding(Insets::all(theme.l))
    .elevated(theme, Elevation::Card)
    .width(Dimension::Percent(100.0))
}

/// A sticky bottom checkout bar: a caption over a live tabular total, and a primary CTA.
/// Place it after a `flex_grow` scroll area; it docks above the home indicator.
pub fn sticky_checkout_bar<'a>(
    cx: &'a mut UiContext<'_>,
    caption: impl Into<String>,
    total: impl Fn() -> String + 'static,
    cta: impl Into<String>,
    theme: Theme,
    on_checkout: impl Fn() + 'static,
) -> NodeBuilder<'a> {
    let caption = caption.into();
    let cta = cta.into();
    cx.hstack(move |cx| {
        cx.vstack(move |cx| {
            cx.text(caption).text_style(TextStyle::caption(theme));
            cx.reactive_text(total)
                .text_style(TextStyle::title(theme).weight(800).tabular());
        })
        .gap(2.0);
        button(cx, cta, ButtonVariant::Primary, theme)
            .width(Dimension::Auto)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0))
            .on_tap(on_checkout);
    })
    .tag("sticky-checkout-bar")
    // The button goes below the total where its word has no room beside it.
    .flex_wrap(true)
    .align_items(Align::Center)
    .gap(theme.l)
    .padding(Insets {
        top: theme.m,
        bottom: theme.m,
        left: theme.l,
        right: theme.l,
    })
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .width(Dimension::Percent(100.0))
}

/// A bookable time slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    /// Display label ("9:30 AM").
    pub label: String,
    /// Whether it can be booked.
    pub available: bool,
}

impl Slot {
    /// An available slot.
    pub fn open(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            available: true,
        }
    }

    /// A booked-out slot.
    pub fn taken(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            available: false,
        }
    }
}

/// A booking picker: a two-week day strip, then an equal-column slot grid (3 / 4 / 6 columns
/// by size class). Booked-out slots are struck from interaction and announced as unavailable.
pub fn booking_slot_picker<'a>(
    cx: &'a mut UiContext<'_>,
    from: CalendarDate,
    date: Signal<CalendarDate>,
    slots: &[Slot],
    selected: Signal<Option<usize>>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let slots = Rc::new(slots.to_vec());
    cx.vstack(move |cx| {
        cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
            for n in 0..14 {
                let d = from.add_days(n);
                day_chip(cx, d, move || date.get() == d, theme).on_tap(move || {
                    date.set(d);
                    selected.set(None);
                });
            }
        })
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
        let slots = Rc::clone(&slots);
        cx.vstack(move |cx| {
            for (i, slot) in slots.iter().cloned().enumerate() {
                if slot.available {
                    cx.button(slot.label.clone())
                        .a11y_label(slot.label)
                        .font_size(theme.meta)
                        .font_weight(700)
                        .min_height(theme.min_hit)
                        .padding(Insets::symmetric(theme.s, theme.xs))
                        .corner_radius(theme.radius_pill.min(12.0))
                        .haptic(HapticStyle::Selection)
                        .reactive(move |patch| {
                            let on = selected.get() == Some(i);
                            patch.set_background(scion_core::BackgroundStyle {
                                color_rgba: if on { theme.accent } else { theme.surface_elevated },
                                corner_radius: theme.radius_pill.min(12.0),
                                border_width: if on { 0.0 } else { 1.0 },
                                border_rgba: theme.hairline,
                            });
                            patch.set_text_color(if on { theme.accent_ink } else { theme.ink });
                        })
                        .on_tap(move || selected.set(Some(i)));
                } else {
                    let a11y = format!("{}, unavailable", slot.label);
                    cx.vstack(move |cx| {
                        cx.text(slot.label.clone())
                            .text_style(TextStyle::label(theme).color(theme.ink_secondary).tabular());
                    })
                    .a11y_label(a11y)
                    .justify_content(Justify::Center)
                    .align_items(Align::Center)
                    .min_height(theme.min_hit)
                    .corner_radius(theme.radius_pill.min(12.0))
                    .background(theme.chip_bg)
                    .opacity(0.7);
                }
            }
        })
        .tag(GridColumns::new(3, 4, 6).tag())
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
    })
    .gap(theme.l)
    .width(Dimension::Percent(100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn star_symbols_round_halves() {
        let syms: Vec<&str> = (0..5).map(|p| star_symbol(p, 46)).collect();
        assert_eq!(
            syms,
            ["star.fill", "star.fill", "star.fill", "star.fill", "star.leadinghalf.filled"]
        );
        assert_eq!(star_symbol(4, 41), "star");
        assert_eq!(star_symbol(4, 49), "star.fill");
    }

    #[test]
    fn review_total_sums() {
        let s = ReviewStats {
            average_tenths: 46,
            histogram: [800, 300, 100, 50, 34],
            verified_pct: 92,
        };
        assert_eq!(s.total(), 1_284);
    }
}

/// Live state of a [`product_detail`] sheet over a known listing set: whether it is open and
/// which listing it shows. `Copy`, so tap handlers capture it freely.
#[derive(Clone, Copy, Debug)]
pub struct ProductDetail {
    open: Signal<bool>,
    index: Signal<usize>,
    count: usize,
}

impl ProductDetail {
    /// Creates closed detail state for `count` listings.
    #[track_caller]
    pub fn new(cx: &mut UiContext<'_>, count: usize) -> Self {
        Self::from_signals(cx.component_state(false), cx.component_state(0), count)
    }

    /// Builds the state from caller-owned `open` / `index` signals (e.g. created on a `Runtime`
    /// before the tree is built, so tests and deep links can drive it).
    #[must_use]
    pub const fn from_signals(open: Signal<bool>, index: Signal<usize>, count: usize) -> Self {
        Self { open, index, count }
    }

    /// Hero key of listing card `index`'s stage.
    #[must_use]
    pub fn card_key(index: usize) -> String {
        format!("scion:listing:{index}")
    }

    /// Hero key of detail page `index`'s stage.
    #[must_use]
    pub fn stage_key(index: usize) -> String {
        format!("scion:detail:{index}")
    }

    /// Opens listing `index`, flying its card stage into the sheet.
    pub fn show(self, index: usize) {
        let index = index.min(self.count.saturating_sub(1));
        self.index.set(index);
        self.open.set(true);
        hero::morph(&Self::card_key(index), &Self::stage_key(index));
    }

    /// Closes the sheet, flying the stage back into its card.
    pub fn close(self) {
        let index = self.index.get();
        self.open.set(false);
        hero::morph(&Self::stage_key(index), &Self::card_key(index));
    }

    /// Whether the sheet is showing.
    #[must_use]
    pub fn is_open(self) -> bool {
        self.open.get()
    }

    /// Index of the listing shown.
    #[must_use]
    pub fn index(self) -> usize {
        self.index.get()
    }
}

/// A bottom product-detail sheet over `listings` (mount it at the root, next to other overlays):
/// hero stage, brand and title, price row, description and an Add to Bag action. Opened from a
/// [`listing_card_with_detail`] stage with a shared-element morph; the close button and a tap
/// on the backdrop (never on the sheet itself) morph it back.
pub fn product_detail<'a>(
    cx: &'a mut UiContext<'_>,
    detail: ProductDetail,
    listings: &[Listing],
    theme: Theme,
    on_add: impl Fn(usize) + Clone + 'static,
) -> NodeBuilder<'a> {
    let listings = listings.to_vec();
    // Its own `.on_tap(..)` below closes it, so that the picture flies back.
    cx.overlay(detail.open, true, move |cx| {
        // Overlays are grid stacks; a full-size column docks the sheet to the bottom center.
        cx.vstack(move |cx| {
            cx.vstack(move |cx| {
                for (i, listing) in listings.into_iter().enumerate() {
                    let on_add = on_add.clone();
                    let lead = listing.colorways.first().map_or(theme.ink, |(_, c)| *c);
                    cx.vstack(move |cx| {
                        cx.hstack(move |cx| {
                            cx.text(listing.brand.clone())
                                .text_style(TextStyle::caption(theme).weight(800))
                                .flex_grow(1.0);
                            super::icon_button(cx, "xmark", "Close details", theme.ink, theme)
                                .on_tap(move || detail.close());
                        })
                        .align_items(Align::Center)
                        .width(Dimension::Percent(100.0));
                        let symbol = listing.symbol.clone();
                        cx.vstack(move |cx| {
                            Icon::system(symbol, 120.0, lead).mount(cx);
                        })
                        .hero(ProductDetail::stage_key(i))
                        .a11y_label(format!("{} product image", listing.title))
                        .a11y_role(A11yRole::Image)
                        .justify_content(Justify::Center)
                        .align_items(Align::Center)
                        .background(theme.stage)
                        .corner_radius(theme.radius_card)
                        .width(Dimension::Percent(100.0))
                        .aspect_ratio(4.0 / 3.0);
                        cx.text(listing.title.clone())
                            .a11y_role(A11yRole::Header)
                            .text_style(TextStyle::headline(theme));
                        sale_price(
                            cx,
                            &listing.price,
                            listing.compare_at.as_deref(),
                            TextStyle::headline(theme),
                            theme,
                        );
                        button(cx, "Add to Bag", ButtonVariant::Primary, theme)
                            .haptic(HapticStyle::Success)
                            .on_tap(move || on_add(i));
                    })
                    .gap(theme.m)
                    .width(Dimension::Percent(100.0))
                    .reactive(move |patch| patch.set_hidden(detail.index.get() != i));
                }
            })
            .padding(Insets { top: theme.m, bottom: theme.xl, left: theme.l, right: theme.l })
            .background(theme.surface_elevated)
            .corner_radius(theme.radius_card * 1.5)
            .width(Dimension::Percent(100.0))
            .max_width(Dimension::Px(640.0));
        })
        .justify_content(Justify::End)
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .a11y_label("Close details")
    .background(theme.scrim)
    .width(Dimension::Percent(100.0))
    .min_width(Dimension::Px(0.0))
    .on_tap(move || detail.close())
}
