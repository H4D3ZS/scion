//! Data visualization components (`scion_ui::charts`): [`bar_chart`], [`line_chart`], and
//! [`donut_chart`] rendered directly onto native OS views, vector paths, and arc layers.
//!
//! All text uses tabular numerals so changing values stay aligned, and every chart publishes a
//! concise accessibility summary (`A11yRole::Image`) for VoiceOver / TalkBack.

use scion_core::{A11yRole, Align, Dimension, Insets, Justify, NodeBuilder, UiContext};
use scion_layout::motion::{MotionKind, MotionTransform, Spring};

use crate::fit::{Fit, fixed_place};
use crate::motion;
use crate::theme::Theme;
use crate::typography::{TextStyle, Typography};

/// One vertical bar in a [`bar_chart`].
#[derive(Clone, Debug, PartialEq)]
pub struct ChartBar {
    /// Short x-axis category label (e.g. `"Mon"`).
    pub label: String,
    /// Non-negative numeric value.
    pub value: f32,
    /// Optional fill color override; defaults to `theme.accent`.
    pub color: Option<u32>,
}

impl ChartBar {
    /// Creates a bar using the theme's accent color.
    #[must_use]
    pub fn new(label: impl Into<String>, value: f32) -> Self {
        Self {
            label: label.into(),
            value: value.max(0.0),
            color: None,
        }
    }

    /// Overrides the bar's fill color.
    #[must_use]
    pub const fn color(mut self, color: u32) -> Self {
        self.color = Some(color);
        self
    }
}

/// A vertical bar chart with Y-axis reference ticks, rounded animated bars, and X-axis labels.
pub fn bar_chart<'a>(
    cx: &'a mut UiContext<'_>,
    bars: &[ChartBar],
    height: f32,
    theme: Theme,
) -> NodeBuilder<'a> {
    let bars = bars.to_vec();
    let largest = bars.iter().map(|b| b.value.max(0.0)).fold(0.0_f32, f32::max).max(1.0);
    let (_, step) = scale(0.0, largest);
    let max_val = 2.0 * step;
    let plot_h = (height - 28.0).max(60.0);
    let summary = if bars.is_empty() {
        "Empty bar chart".to_string()
    } else {
        let parts: Vec<String> = bars
            .iter()
            .map(|b| format!("{} {:.0}", b.label, b.value))
            .collect();
        format!("Bar chart: {}", parts.join(", "))
    };

    let axis = TextStyle::caption(theme).color(theme.ink_secondary);
    // A label belongs under its bar, so it grows with the type only until it fills the bar's share of the width.
    let share = plot_width(cx, theme) / bars.len().max(1) as f32 - theme.xs;
    let longest = bars.iter().map(|b| b.label.as_str()).max_by_key(|l| l.chars().count()).unwrap_or("");
    let bar_label = fixed_place(axis, longest, share);
    cx.hstack(move |cx| {
        // Y-axis max / mid / 0 labels.
        cx.vstack(move |cx| {
            cx.text(format_axis_value(max_val))
                .text_style(TextStyle::caption(theme).tabular().color(theme.ink_secondary));
            cx.view(|_| {}).flex_grow(1.0);
            cx.text(format_axis_value(max_val * 0.5))
                .text_style(TextStyle::caption(theme).tabular().color(theme.ink_secondary));
            cx.view(|_| {}).flex_grow(1.0);
            cx.text("0")
                .text_style(TextStyle::caption(theme).tabular().color(theme.ink_secondary));
        })
        .height(Dimension::Px(plot_h))
        .align_items(Align::End)
        .flex_shrink(0.0);

        // Plot area + horizontal bars row.
        let bar_labels: Vec<String> = bars.iter().map(|b| b.label.clone()).collect();
        cx.vstack(move |cx| {
            cx.zstack(move |cx| {
                // Subtle horizontal reference hairlines.
                cx.vstack(move |cx| {
                    for _ in 0..3 {
                        cx.view(|_| {})
                            .height(Dimension::Px(theme.hairline_width))
                            .background(theme.border_muted)
                            .width(Dimension::Percent(100.0));
                    }
                })
                .justify_content(Justify::SpaceBetween)
                .width(Dimension::Percent(100.0))
                .height(Dimension::Px(plot_h));

                // Bars aligned to the baseline.
                cx.hstack(move |cx| {
                    for (idx, bar) in bars.iter().enumerate() {
                        let ratio = (bar.value / max_val).clamp(0.0, 1.0);
                        let bar_h = (ratio * plot_h).max(if bar.value > 0.0 { 4.0 } else { 0.0 });
                        let fill = bar.color.unwrap_or(theme.accent);
                        cx.vstack(move |cx| {
                            cx.view(|_| {})
                                .width(Dimension::Percent(100.0))
                                .max_width(Dimension::Px(32.0))
                                .height(Dimension::Px(bar_h))
                                .corner_radius(6.0)
                                .background(fill)
                                .entrance_stagger(idx, 24);
                        })
                        .align_items(Align::Center)
                        .justify_content(Justify::End)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0))
                        .height(Dimension::Px(plot_h));
                    }
                })
                .align_items(Align::End)
                .gap(theme.xs)
                .width(Dimension::Percent(100.0))
                .height(Dimension::Px(plot_h));
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Px(plot_h));

            // X-axis category labels.
            cx.hstack(move |cx| {
                for label in &bar_labels {
                    cx.vstack(move |cx| {
                        cx.text(label.clone()).text_style(bar_label).max_lines(1);
                    })
                    .align_items(Align::Center)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                }
            })
            .gap(theme.xs)
            .width(Dimension::Percent(100.0));
        })
        .gap(theme.xs)
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
    })
    .tag("bar-chart")
    .a11y_group()
    .a11y_label(summary)
    .a11y_role(A11yRole::Image)
    .align_items(Align::Start)
    .gap(theme.s)
    .width(Dimension::Percent(100.0))
}

/// One data series plotted by [`line_chart`].
#[derive(Clone, Debug, PartialEq)]
pub struct LineSeries {
    /// Series legend label.
    pub label: String,
    /// Ordered y-values sampled across the x-axis.
    pub points: Vec<f32>,
    /// Optional stroke color override; defaults to `theme.accent`.
    pub color: Option<u32>,
    /// Whether to tint the area beneath the curve.
    pub fill: bool,
}

impl LineSeries {
    /// Creates a line series with default accent color and area fill enabled.
    #[must_use]
    pub fn new(label: impl Into<String>, points: Vec<f32>) -> Self {
        Self {
            label: label.into(),
            points,
            color: None,
            fill: true,
        }
    }

    /// Overrides the series stroke color.
    #[must_use]
    pub const fn color(mut self, color: u32) -> Self {
        self.color = Some(color);
        self
    }

    /// Enables or disables translucent area fill under the line.
    #[must_use]
    pub const fn fill(mut self, fill: bool) -> Self {
        self.fill = fill;
        self
    }
}

/// A multi-series line chart with Y-axis range labels, horizontal gridlines, X-axis labels, and
/// native vector paths (`MotionKind::VectorPath`).
pub fn line_chart<'a>(
    cx: &'a mut UiContext<'_>,
    x_labels: &[&str],
    series: &[LineSeries],
    height: f32,
    theme: Theme,
) -> NodeBuilder<'a> {
    line_chart_over(cx, x_labels, series, None, height, theme)
}

/// A [`line_chart`] whose axis begins at nothing: for amounts that are held against each other, such as what came in and what
/// went out, where a line near the bottom has to mean next to nothing.
pub fn line_chart_from_zero<'a>(
    cx: &'a mut UiContext<'_>,
    x_labels: &[&str],
    series: &[LineSeries],
    height: f32,
    theme: Theme,
) -> NodeBuilder<'a> {
    line_chart_over(cx, x_labels, series, Some(0.0), height, theme)
}

fn line_chart_over<'a>(
    cx: &'a mut UiContext<'_>,
    x_labels: &[&str],
    series: &[LineSeries],
    ground: Option<f32>,
    height: f32,
    theme: Theme,
) -> NodeBuilder<'a> {
    let x_labels: Vec<String> = x_labels.iter().map(|s| (*s).to_string()).collect();
    let series = series.to_vec();
    let plot_h = (height - 32.0).max(72.0);
    let (mut min_v, mut max_v) = (f32::INFINITY, f32::NEG_INFINITY);
    for s in &series {
        for &v in &s.points {
            if v.is_finite() {
                min_v = min_v.min(v);
                max_v = max_v.max(v);
            }
        }
    }
    if !min_v.is_finite() || !max_v.is_finite() {
        min_v = 0.0;
        max_v = 1.0;
    }
    let summary = format!(
        "Line chart with {} series, range {} to {}",
        series.len(),
        format_axis_value(min_v),
        format_axis_value(max_v)
    );
    let ground = ground.unwrap_or(min_v);
    let (min_v, step) = scale(min_v.min(ground), max_v.max(ground));
    let (max_v, span) = (min_v + 2.0 * step, 2.0 * step);
    let is_rtl = cx.viewport().direction.is_rtl();
    let palette = [theme.accent, theme.info, theme.success, theme.warning];
    let legend_series = series.clone();
    // A label belongs under its tick, so they grow with the type only until they fill the line together.
    let ticks = fixed_place(
        TextStyle::caption(theme).color(theme.ink_secondary),
        &x_labels.concat(),
        plot_width(cx, theme) - theme.s * x_labels.len() as f32,
    );

    cx.vstack(move |cx| {
        cx.hstack(move |cx| {
            // Y-axis ticks.
            cx.vstack(move |cx| {
                cx.text(format_axis_value(max_v))
                    .text_style(TextStyle::caption(theme).tabular().color(theme.ink_secondary));
                cx.view(|_| {}).flex_grow(1.0);
                cx.text(format_axis_value(min_v + span * 0.5))
                    .text_style(TextStyle::caption(theme).tabular().color(theme.ink_secondary));
                cx.view(|_| {}).flex_grow(1.0);
                cx.text(format_axis_value(min_v))
                    .text_style(TextStyle::caption(theme).tabular().color(theme.ink_secondary));
            })
            .height(Dimension::Px(plot_h))
            .align_items(Align::End)
            .flex_shrink(0.0);

            // Grid + overlaid vector series.
            cx.vstack(move |cx| {
                cx.zstack(move |cx| {
                    cx.vstack(move |cx| {
                        for _ in 0..3 {
                            cx.view(|_| {})
                                .height(Dimension::Px(theme.hairline_width))
                                .background(theme.border_muted)
                                .width(Dimension::Percent(100.0));
                        }
                    })
                    .justify_content(Justify::SpaceBetween)
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Px(plot_h));

                    for (idx, s) in series.iter().enumerate() {
                        if s.points.len() < 2 {
                            continue;
                        }
                        let stroke = s.color.unwrap_or(palette[idx % palette.len()]);
                        let fill = s.fill.then_some((stroke & 0xFFFF_FF00) | 0x26);
                        let last = (s.points.len() - 1) as f32;
                        let normalized: Vec<(f32, f32)> = s
                            .points
                            .iter()
                            .enumerate()
                            .map(|(i, &v)| {
                                // Time runs the way one reads, as the labels under it do.
                                let x = if is_rtl { 1.0 - i as f32 / last } else { i as f32 / last };
                                let y = 1.0 - ((v - min_v) / span).clamp(0.0, 1.0);
                                (x, y)
                            })
                            .collect();
                        let layer = cx
                            .view(|_| {})
                            .width(Dimension::Percent(100.0))
                            .height(Dimension::Px(plot_h))
                            .id();
                        motion::play(
                            layer,
                            MotionKind::VectorPath {
                                points: normalized,
                                stroke,
                                width: 2.5,
                                fill,
                            },
                        );
                    }
                })
                .width(Dimension::Percent(100.0))
                .height(Dimension::Px(plot_h));

                if !x_labels.is_empty() {
                    cx.hstack(move |cx| {
                        for lbl in &x_labels {
                            cx.text(lbl.clone()).text_style(ticks).max_lines(1);
                        }
                    })
                    .justify_content(Justify::SpaceBetween)
                    .width(Dimension::Percent(100.0));
                }
            })
            .gap(theme.xs)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
        })
        .align_items(Align::Start)
        .gap(theme.s)
        .width(Dimension::Percent(100.0));

        // Legend row when multiple series are shown.
        if legend_series.len() > 1 {
            cx.hstack(move |cx| {
                for (idx, s) in legend_series.iter().enumerate() {
                    let color = s.color.unwrap_or(palette[idx % palette.len()]);
                    cx.hstack(move |cx| {
                        cx.view(|_| {})
                            .width(Dimension::Px(8.0))
                            .height(Dimension::Px(8.0))
                            .corner_radius(4.0)
                            .background(color);
                        cx.text(s.label.clone())
                            .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                    })
                    .align_items(Align::Center)
                    .gap(theme.xs);
                }
            })
            .flex_wrap(true)
            .gap(theme.m)
            .width(Dimension::Percent(100.0));
        }
    })
    .tag("line-chart")
    .a11y_group()
    .a11y_label(summary)
    .a11y_role(A11yRole::Image)
    .gap(theme.s)
    .width(Dimension::Percent(100.0))
}

/// One slice of a [`donut_chart`].
#[derive(Clone, Debug, PartialEq)]
pub struct DonutSegment {
    /// Category name shown in the legend.
    pub label: String,
    /// Non-negative share value.
    pub value: f32,
    /// Segment stroke and swatch color.
    pub color: u32,
}

impl DonutSegment {
    /// Creates a donut segment.
    #[must_use]
    pub fn new(label: impl Into<String>, value: f32, color: u32) -> Self {
        Self {
            label: label.into(),
            value: value.max(0.0),
            color,
        }
    }
}

/// A segmented circular donut chart composed of layered native vector arcs with a centered metric
/// and a tabular percentage legend.
pub fn donut_chart<'a>(
    cx: &'a mut UiContext<'_>,
    segments: &[DonutSegment],
    size: f32,
    center_title: impl Into<String>,
    center_value: impl Into<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let segments = segments.to_vec();
    let center_title = center_title.into();
    let center_value = center_value.into();
    let total: f32 = segments.iter().map(|s| s.value.max(0.0)).sum();
    let total_safe = total.max(1e-3);
    let stroke = (size * 0.14).clamp(6.0, 18.0);

    let summary_parts: Vec<String> = segments
        .iter()
        .map(|s| {
            let pct = (s.value / total_safe * 100.0).round() as u32;
            format!("{} {pct}%", s.label)
        })
        .collect();
    let summary = format!(
        "Donut chart {center_title} {center_value}: {}",
        summary_parts.join(", ")
    );

    let legend_segments = segments.clone();
    // The ring does not grow with the type, so what stands in it stops where it fills it.
    let inside = size - 2.0 * stroke - theme.s;
    let value_style = fixed_place(TextStyle::title(theme).tabular(), &center_value, inside);
    let title_style = fixed_place(TextStyle::caption(theme).color(theme.ink_secondary), &center_title, inside * 0.9);
    cx.hstack(move |cx| {
        // Layered arcs rotated sequentially around the ring.
        cx.zstack(move |cx| {
            let track_id = cx
                .view(|_| {})
                .width(Dimension::Px(size))
                .height(Dimension::Px(size))
                .id();
            motion::play(
                track_id,
                MotionKind::Arc {
                    progress: 1.0,
                    track: theme.chip_bg,
                    color: theme.chip_bg,
                    width: stroke,
                },
            );

            let mut offset_frac = 0.0_f32;
            for seg in &segments {
                let frac = (seg.value / total_safe).clamp(0.0, 1.0);
                if frac <= 0.0 {
                    continue;
                }
                let layer = cx
                    .view(|_| {})
                    .width(Dimension::Px(size))
                    .height(Dimension::Px(size))
                    .id();
                if offset_frac > 0.0 {
                    motion::play(
                        layer,
                        MotionKind::Animate {
                            to: MotionTransform {
                                rotation_rad: offset_frac * std::f32::consts::TAU,
                                ..MotionTransform::IDENTITY
                            },
                            spring: Spring::INSTANT,
                        },
                    );
                }
                motion::play(
                    layer,
                    MotionKind::Arc {
                        progress: frac,
                        track: theme.transparent,
                        color: seg.color,
                        width: stroke,
                    },
                );
                offset_frac += frac;
            }

            // Center metric readout.
            cx.vstack(move |cx| {
                cx.text(center_value).text_style(value_style).max_lines(1);
                if !center_title.is_empty() {
                    cx.text(center_title).text_style(title_style);
                }
            })
            .align_items(Align::Center)
            .justify_content(Justify::Center)
            .width(Dimension::Px(size))
            .height(Dimension::Px(size));
        })
        .width(Dimension::Px(size))
        .height(Dimension::Px(size))
        .flex_shrink(0.0);

        // Legend with color swatches and percentage shares.
        cx.vstack(move |cx| {
            for seg in &legend_segments {
                let pct = (seg.value / total_safe * 100.0).round() as u32;
                cx.hstack(move |cx| {
                    cx.view(|_| {})
                        .width(Dimension::Px(10.0))
                        .height(Dimension::Px(10.0))
                        .corner_radius(5.0)
                        .background(seg.color)
                        .flex_shrink(0.0);
                    // One line, beside its swatch: a legend label that wraps breaks mid-word in
                    // the narrow column left over by the ring, and pushes its own share away.
                    cx.text(seg.label.clone())
                        .text_style(TextStyle::label(theme))
                        .max_lines(1)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                    cx.text(format!("{pct}%"))
                        .text_style(TextStyle::label(theme).tabular().color(theme.ink_secondary))
                        .max_lines(1)
                        .flex_shrink(0.0);
                })
                .align_items(Align::Center)
                .gap(theme.s)
                .width(Dimension::Percent(100.0));
            }
        })
        .gap(theme.s)
        .padding(Insets::symmetric(0.0, theme.xs))
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
    })
    // Where the ring leaves the longest name too little, the legend stands under it.
    .tag("donut-chart")
    .a11y_group()
    .a11y_label(summary)
    .a11y_role(A11yRole::Image)
    .flex_wrap(true)
    .justify_content(Justify::Center)
    .align_items(Align::Center)
    .gap(theme.l)
    .width(Dimension::Percent(100.0))
}

/// The width of the plot of a chart in a card on a page, beside the figures of its vertical axis.
fn plot_width(cx: &UiContext<'_>, theme: Theme) -> f32 {
    let fit = Fit::of(cx.viewport()).in_card(theme);
    fit.room() - fit.line("999.9k", TextStyle::caption(theme)) - theme.s
}

/// The least value of an axis with three lines and the distance between them, so that `low` and `high` lie on it and each line
/// stands for a round number.
fn scale(low: f32, high: f32) -> (f32, f32) {
    // Values that are all the same still need an axis with a height.
    let half = ((high - low) / 2.0).max(high.abs() * 0.005).max(0.05);
    let mut power = 10.0_f32.powf(half.log10().floor());
    loop {
        for step in [1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0].map(|step| step * power) {
            // An axis that begins at nothing says so.
            let grid = if low == 0.0 { step } else { power / 2.0 };
            let least = (low / grid).floor() * grid;
            if least + 2.0 * step >= high {
                return (least, step);
            }
        }
        power *= 10.0;
    }
}

fn format_axis_value(v: f32) -> String {
    let short = |v: f32, unit: &str| format!("{}{unit}", format!("{v:.2}").trim_end_matches('0').trim_end_matches('.'));
    if v.abs() >= 1_000_000.0 {
        short(v / 1_000_000.0, "M")
    } else if v.abs() >= 1_000.0 {
        short(v / 1_000.0, "k")
    } else if (v - v.round()).abs() < 0.05 {
        format!("{:.0}", v.round())
    } else {
        format!("{v:.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_axis_has_round_numbers_and_room_for_every_value() {
        let labels = |low, high| {
            let (least, step) = scale(low, high);
            assert!(least <= low && least + 2.0 * step >= high, "{low} to {high}: {least} and {step}");
            [least, least + step, least + 2.0 * step].map(format_axis_value)
        };
        assert_eq!(labels(0.0, 474.5), ["0", "250", "500"]);
        assert_eq!(labels(0.0, 710.0), ["0", "400", "800"]);
        assert_eq!(labels(4_283.0, 6_120.0), ["4k", "5.5k", "7k"]);
        assert_eq!(labels(-120.0, 80.0), ["-150", "0", "150"]);
        for (low, high) in [(0.0, 0.0), (47_636.0, 47_636.0), (-3.0, -3.0), (0.0, 1.0), (0.2, 0.3), (0.0, 9_999_999.0)] {
            labels(low, high);
        }
    }
    use scion_core::Runtime;
    use scion_layout::motion as lay_motion;

    #[test]
    fn bar_line_and_donut_charts_mount_and_emit_vector_commands() {
        let _ = lay_motion::drain();
        let mut rt = Runtime::new();
        let theme = Theme::light();
        rt.build(|cx| {
            cx.vstack(|cx| {
                bar_chart(
                    cx,
                    &[
                        ChartBar::new("Mon", 120.0),
                        ChartBar::new("Tue", 240.0).color(theme.success),
                        ChartBar::new("Wed", 180.0),
                    ],
                    160.0,
                    theme,
                );
                line_chart(
                    cx,
                    &["Jan", "Feb", "Mar", "Apr"],
                    &[
                        LineSeries::new("Revenue", vec![12.0, 18.0, 15.0, 26.0]),
                        LineSeries::new("Costs", vec![8.0, 9.0, 10.0, 12.0]).fill(false),
                    ],
                    180.0,
                    theme,
                );
                donut_chart(
                    cx,
                    &[
                        DonutSegment::new("Stocks", 60.0, theme.accent),
                        DonutSegment::new("Bonds", 25.0, theme.info),
                        DonutSegment::new("Cash", 15.0, theme.success),
                    ],
                    120.0,
                    "Total",
                    "$48k",
                    theme,
                );
            });
        });
        rt.flush_mutations();
        let cmds = lay_motion::drain();
        let paths = cmds
            .iter()
            .filter(|c| matches!(c.kind, MotionKind::VectorPath { .. }))
            .count();
        let arcs = cmds
            .iter()
            .filter(|c| matches!(c.kind, MotionKind::Arc { .. }))
            .count();
        assert_eq!(paths, 2, "two line series emitted");
        assert_eq!(arcs, 4, "track + three donut segments emitted");
    }
}
