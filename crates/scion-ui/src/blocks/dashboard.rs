//! Dashboards, fintech & SaaS kit: [`metric_card`] (KPI + trend pill + sparkline),
//! [`activity_ledger_row`], [`data_list_card`], and [`key_value_row`].

use scion_core::{
    A11yRole, Align, Dimension, HapticStyle, Insets, Justify, NodeBuilder, Signal, UiContext,
};

use super::{Tone, status_pill};
use crate::fit::{Fit, fixed_place};
use crate::motion::{self, Kinetic, MotionKind, animated_counter};
use crate::icon::Icon;
use crate::theme::{Elevated, Elevation, Theme};
use crate::typography::{TextStyle, Typography};

/// Direction of a metric's change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Trend {
    /// Increased (good unless `inverted`).
    Up,
    /// Decreased.
    Down,
    /// Unchanged.
    Flat,
}

impl Trend {
    const fn symbol(self) -> &'static str {
        match self {
            Self::Up => "arrow.up.right",
            Self::Down => "arrow.down.right",
            Self::Flat => "arrow.right",
        }
    }
}

/// Height of a [`metric_card`] sparkline.
pub const SPARKLINE_HEIGHT: f32 = 36.0;

/// Normalizes sparkline samples to `(x, y)` points in `0.0..=1.0` (`y` down, so the highest
/// sample sits at the top with a little headroom).
#[must_use]
pub fn sparkline_points(values: &[f32]) -> Vec<(f32, f32)> {
    let heights = sparkline_heights(values);
    let n = heights.len();
    heights
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let x = if n > 1 { i as f32 / (n - 1) as f32 } else { 0.5 };
            (x, 1.0 - h / 100.0 * 0.92)
        })
        .collect()
}

/// Normalizes sparkline values to bar heights in percent (`8..=100`).
#[must_use]
pub fn sparkline_heights(values: &[f32]) -> Vec<f32> {
    let finite: Vec<f32> = values.iter().copied().filter(|v| v.is_finite()).collect();
    let (lo, hi) = finite
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let span = (hi - lo).max(f32::EPSILON);
    finite
        .iter()
        .map(|v| 8.0 + (v - lo) / span * 92.0)
        .collect()
}

/// A live metric source: the signal and how to format it.
pub type LiveValue = (Signal<f64>, fn(f64) -> String);

/// A key metric for [`metric_card`].
#[derive(Clone, Debug, PartialEq)]
pub struct Metric {
    /// Label ("Revenue").
    pub label: String,
    /// Formatted value ("$48,210").
    pub value: String,
    /// Formatted change ("+12.4%").
    pub delta: String,
    /// Direction of the change.
    pub trend: Trend,
    /// Whether an increase is good (revenue) or bad (churn, latency).
    pub positive_is_good: bool,
    /// Sparkline samples, oldest first.
    pub spark: Vec<f32>,
    /// Optional live value: when set, the headline rolls like an odometer through `format`
    /// whenever the signal changes (`value` is then only the VoiceOver fallback).
    pub live: Option<LiveValue>,
}

impl Metric {
    /// A metric where an increase is good.
    pub fn new(
        label: impl Into<String>,
        value: impl Into<String>,
        delta: impl Into<String>,
        trend: Trend,
        spark: &[f32],
    ) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            delta: delta.into(),
            trend,
            positive_is_good: true,
            spark: spark.to_vec(),
            live: None,
        }
    }

    /// Drives the headline from a live signal with an odometer roll on every change.
    #[must_use]
    pub fn live(mut self, value: Signal<f64>, format: fn(f64) -> String) -> Self {
        self.live = Some((value, format));
        self
    }

    /// Marks an increase as bad (churn, cost, latency).
    #[must_use]
    pub fn lower_is_better(mut self) -> Self {
        self.positive_is_good = false;
        self
    }
}

/// A KPI card: label, large tabular value, trend pill (success / danger by whether the move is
/// good), and a micro bar sparkline whose latest bar is accented.
pub fn metric_card<'a>(cx: &'a mut UiContext<'_>, metric: &Metric, theme: Theme) -> NodeBuilder<'a> {
    let Metric {
        label,
        value,
        delta,
        trend,
        positive_is_good,
        spark,
        live,
    } = metric.clone();
    let points = sparkline_points(&spark);
    let tone = match (trend, positive_is_good) {
        (Trend::Flat, _) => Tone::Neutral,
        (Trend::Up, true) | (Trend::Down, false) => Tone::Success,
        _ => Tone::Danger,
    };
    let a11y = format!("{label}: {value}, {delta}");
    cx.vstack(move |cx| {
        cx.text(label).text_style(TextStyle::label(theme));
        let headline = TextStyle::headline(theme).weight(800).tabular();
        match live {
            Some((signal, format)) => {
                animated_counter(cx, move || signal.get(), format, headline);
            }
            None => {
                cx.text(value).text_style(headline);
            }
        }
        cx.hstack(move |cx| {
            let (bg, ink) = tone.colors(theme);
            cx.hstack(move |cx| {
                Icon::system(trend.symbol(), 11.0, ink).weight(700).mount(cx);
                cx.text(delta)
                    .text_style(TextStyle::caption(theme).weight(700).color(ink).tabular());
            })
            .align_items(Align::Center)
            .gap(3.0)
            .padding(Insets::symmetric(3.0, theme.s))
            .background(bg)
            .corner_radius(theme.radius_pill.min(10.0))
            .flex_shrink(0.0);
            // Smooth vector sparkline with a soft area wash, drawn natively (CAShapeLayer on
            // iOS, a Path drawable on Android) and refitted on every resize.
            let line_tint = tone.solid(theme);
            let spark_id = cx
                .view(|_| {})
                .tag("sparkline")
                .a11y_role(A11yRole::Image)
                .height(Dimension::Px(SPARKLINE_HEIGHT))
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
                .id();
            motion::play(
                spark_id,
                MotionKind::VectorPath {
                    points,
                    stroke: line_tint,
                    width: 2.0,
                    fill: Some((line_tint & 0xFFFF_FF00) | 0x24),
                },
            );
        })
        .align_items(Align::End)
        .gap(theme.m)
        .width(Dimension::Percent(100.0));
    })
    .tag("metric-card")
    .a11y_label(a11y)
    .gap(theme.xs)
    .padding(Insets::all(theme.l))
    .elevated(theme, Elevation::Card)
    .width(Dimension::Percent(100.0))
    .min_width(Dimension::Px(0.0))
}

/// A ledger entry for [`activity_ledger_row`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerItem {
    /// Leading platform symbol.
    pub symbol: String,
    /// Title ("Blue Bottle Coffee").
    pub title: String,
    /// Subtitle ("Food & drink · Today 9:41").
    pub subtitle: String,
    /// Status pill (`label`, `tone`).
    pub status: (String, Tone),
    /// Formatted signed amount ("-$6.50", "+$2,400.00").
    pub amount: String,
    /// Whether the amount is incoming (tinted success).
    pub incoming: bool,
}

/// A transaction / activity row: tinted icon tile, title and subtitle, and a trailing tabular
/// amount over a status pill.
pub fn activity_ledger_row<'a>(
    cx: &'a mut UiContext<'_>,
    item: &LedgerItem,
    theme: Theme,
) -> NodeBuilder<'a> {
    let item = item.clone();
    let a11y = format!("{}, {}, {}", item.title, item.amount, item.status.0);
    cx.hstack(move |cx| {
        cx.vstack(|cx| {
            Icon::system(item.symbol.clone(), 18.0, theme.accent).mount(cx);
        })
        .justify_content(Justify::Center)
        .align_items(Align::Center)
        .width(Dimension::Px(40.0))
        .height(Dimension::Px(40.0))
        .corner_radius(theme.radius_card.min(12.0))
        .background(theme.tint_on_surface(theme.accent, 0x1F))
        .flex_shrink(0.0);
        cx.vstack(|cx| {
            cx.text(item.title.clone())
                .text_style(TextStyle::body(theme).weight(600));
            cx.text(item.subtitle.clone())
                .text_style(TextStyle::caption(theme));
        })
        .gap(2.0)
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
        cx.vstack(move |cx| {
            cx.text(item.amount.clone()).text_style(
                TextStyle::body(theme)
                    .weight(700)
                    .tabular()
                    .color(if item.incoming { theme.success } else { theme.ink }),
            );
            status_pill(cx, item.status.0, item.status.1, theme);
        })
        .align_items(Align::End)
        .gap(theme.xs);
    })
    .flex_wrap(true)
    .tag("ledger-row")
    .a11y_label(a11y)
    .a11y_role(A11yRole::Button)
    .interactive_press()
    .align_items(Align::Center)
    .gap(theme.m)
    .min_height(64.0)
    .padding(Insets::symmetric(theme.s, 0.0))
    .width(Dimension::Percent(100.0))
    .haptic(HapticStyle::Light)
}

/// A titled card wrapping a list: header (title + optional ghost action) over `rows`.
pub fn data_list_card<'a>(
    cx: &'a mut UiContext<'_>,
    title: impl Into<String>,
    action: Option<&str>,
    theme: Theme,
    on_action: impl Fn() + 'static,
    rows: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    let title = title.into();
    let action = action.map(str::to_string);
    cx.vstack(move |cx| {
        cx.hstack(move |cx| {
            cx.text(title)
                .text_style(TextStyle::title(theme))
                .flex_grow(1.0);
            if let Some(a) = action {
                cx.button(a.clone())
                    .a11y_label(a)
                    .font_size(theme.meta)
                    .font_weight(700)
                    .text_color(theme.ink)
                    .background(theme.transparent)
                    .min_height(theme.min_hit)
                    .min_width(Dimension::Px(theme.min_hit))
                    .padding(Insets::symmetric(0.0, theme.xs))
                    .on_tap(on_action);
            }
        })
        .flex_wrap(true)
        .align_items(Align::Center)
        .min_height(theme.min_hit)
        .width(Dimension::Percent(100.0));
        cx.vstack(rows).width(Dimension::Percent(100.0));
    })
    .tag("data-list-card")
    .gap(theme.xs)
    .padding(Insets {
        top: theme.s,
        bottom: theme.m,
        left: theme.l,
        right: theme.l,
    })
    .elevated(theme, Elevation::Card)
    .width(Dimension::Percent(100.0))
}

/// A key / value row (`Account` ... `•••• 4821`); values may use tabular numerals.
pub fn key_value_row<'a>(
    cx: &'a mut UiContext<'_>,
    key: impl Into<String>,
    value: impl Into<String>,
    tabular: bool,
    theme: Theme,
) -> NodeBuilder<'a> {
    let key = key.into();
    let value = value.into();
    // Such a row stands in a card, and a word of its key stays whole there.
    let word = key.split(' ').max_by_key(|word| word.chars().count()).unwrap_or("");
    let key_style = fixed_place(TextStyle::body(theme).color(theme.ink_secondary), word, Fit::of(cx.viewport()).in_card(theme).room() - 2.0);
    cx.hstack(move |cx| {
        cx.text(key)
            .text_style(key_style)
            .flex_grow(1.0);
        let style = TextStyle::body(theme).weight(600);
        cx.text(value).text_style(if tabular { style.tabular() } else { style });
    })
    .tag("key-value-row")
    // The value goes below its key where the two do not fit in one line.
    .flex_wrap(true)
    .align_items(Align::Center)
    .gap(theme.m)
    .min_height(36.0)
    .width(Dimension::Percent(100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparkline_normalizes() {
        let h = sparkline_heights(&[1.0, 2.0, 3.0]);
        assert!((h[0] - 8.0).abs() < 1e-4 && (h[2] - 100.0).abs() < 1e-4);
        assert_eq!(sparkline_heights(&[5.0, 5.0]).len(), 2);
        assert!(sparkline_heights(&[]).is_empty());
        let pts = sparkline_points(&[1.0, 3.0]);
        assert_eq!(pts.len(), 2);
        assert!((pts[0].0).abs() < 1e-6 && (pts[1].0 - 1.0).abs() < 1e-6);
        assert!(pts[1].1 < pts[0].1, "higher sample is drawn higher");
    }
}
