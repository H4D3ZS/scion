//! `DataTable`: a sortable, filterable table that adapts to the viewport.
//!
//! On `Medium` / `Expanded` viewports it renders a classic header + multi-column rows; on
//! `Compact` phones (320-430pt) each row becomes a stacked key/value card, so nothing ever
//! scrolls sideways. Tapping a header sorts by that column (numeric-aware: `$1,284.50`, `12%`),
//! tapping again reverses; the filter field matches any cell. Rows are a fixed set of slots
//! rebound to the sorted order, so re-sorting restyles in place. Built only from the public
//! `scion_ui` API (`scion ui eject data_table`).

use std::cmp::Ordering;
use std::rc::Rc;

use scion_ui::prelude::*;

/// One column of a [`data_table`].
#[derive(Clone, Debug, PartialEq)]
pub struct TableColumn {
    /// Header title (also the key label in compact cards).
    pub title: String,
    /// Right-aligned, tabular, sorted numerically.
    pub numeric: bool,
    /// Relative width (flex weight) in the wide layout.
    pub weight: f32,
}

impl TableColumn {
    /// A text column.
    pub fn text(title: impl Into<String>) -> Self {
        Self { title: title.into(), numeric: false, weight: 2.0 }
    }

    /// A numeric column.
    pub fn numeric(title: impl Into<String>) -> Self {
        Self { title: title.into(), numeric: true, weight: 1.0 }
    }
}

fn number(cell: &str) -> Option<f64> {
    let cleaned: String = cell.chars().filter(|c| c.is_ascii_digit() || matches!(c, '.' | '-')).collect();
    cleaned.parse().ok()
}

/// Row order for `rows` filtered by `filter` (any cell, case-insensitive) and sorted by
/// `sort = Some((column, ascending))`. Stable; numeric columns compare as numbers.
#[must_use]
pub fn row_order(columns: &[TableColumn], rows: &[Vec<String>], sort: Option<(usize, bool)>, filter: &str) -> Vec<usize> {
    let needle = filter.trim().to_lowercase();
    let mut order: Vec<usize> = (0..rows.len())
        .filter(|&r| needle.is_empty() || rows[r].iter().any(|c| c.to_lowercase().contains(&needle)))
        .collect();
    if let Some((col, ascending)) = sort {
        let numeric = columns.get(col).is_some_and(|c| c.numeric);
        order.sort_by(|&a, &b| {
            let (x, y) = (rows[a].get(col).map_or("", String::as_str), rows[b].get(col).map_or("", String::as_str));
            let ord = match (numeric, number(x), number(y)) {
                (true, Some(p), Some(q)) => p.partial_cmp(&q).unwrap_or(Ordering::Equal),
                _ => x.to_lowercase().cmp(&y.to_lowercase()),
            };
            if ascending { ord } else { ord.reverse() }
        });
    }
    order
}

/// A responsive data table over `columns` / `rows` (`rows[r][c]` is a cell).
#[track_caller]
pub fn data_table<'a>(cx: &'a mut UiContext<'_>, columns: &[TableColumn], rows: &[Vec<String>], theme: Theme) -> NodeBuilder<'a> {
    let columns = Rc::new(columns.to_vec());
    let rows = Rc::new(rows.to_vec());
    let sort = cx.component_state(None::<(usize, bool)>);
    let filter = cx.create_signal(String::new());
    let order = cx.component_state(row_order(&columns, &rows, None, ""));
    let resort = {
        let (columns, rows) = (columns.clone(), rows.clone());
        Rc::new(move || order.set(row_order(&columns, &rows, sort.get_untracked(), &filter.get_untracked())))
    };
    cx.vstack(move |cx| {
        let on_filter = resort.clone();
        cx.text_input(filter)
            .placeholder("Filter rows…")
            .placeholder_color(theme.ink_secondary)
            .a11y_label("Filter rows")
            .font_size(theme.body)
            .text_color(theme.ink)
            .background(theme.surface_elevated)
            .border(theme.hairline_width, theme.hairline)
            .corner_radius(theme.radius_pill.min(theme.radius_card))
            .min_height(theme.min_hit)
            .padding(Theme::inset(theme.m))
            .width(Dimension::Percent(100.0))
            .on_text_changed(move |_| on_filter());

        // Wide layout: header + rows (Medium / Expanded).
        let (wc, wr, ws) = (columns.clone(), rows.clone(), resort.clone());
        cx.vstack(move |cx| {
            let header_cols = wc.clone();
            cx.hstack(move |cx| {
                for (c, column) in header_cols.iter().enumerate() {
                    let ws = ws.clone();
                    let title = column.title.clone();
                    cx.reactive_text(move || {
                        let arrow = match sort.get() {
                            Some((s, true)) if s == c => " ↑",
                            Some((s, false)) if s == c => " ↓",
                            _ => "",
                        };
                        format!("{title}{arrow}")
                    })
                    .text_style(TextStyle::caption(theme).weight(700))
                    // The colour of a caption is too light for the band behind the header: 4.39:1, and a text needs 4.5:1.
                    .text_color(theme.ink_muted)
                    .a11y_role(A11yRole::Button)
                    .flex_grow(column.weight)
                    .min_width(Dimension::Px(0.0))
                    .min_height(theme.min_hit)
                    .on_tap(move || {
                        sort.update(|s| *s = Some(match *s {
                            Some((col, asc)) if col == c => (c, !asc),
                            _ => (c, true),
                        }));
                        ws();
                    });
                }
            })
            // The columns stand below each other.
            .flex_wrap(false)
            .align_items(Align::Center)
            .gap(theme.m)
            .padding(Insets::symmetric(0.0, theme.m))
            .background(theme.surface_container())
            .width(Dimension::Percent(100.0));
            for slot in 0..wr.len() {
                let (cols, rows) = (wc.clone(), wr.clone());
                cx.hstack(move |cx| {
                    for (c, column) in cols.iter().enumerate() {
                        let rows = rows.clone();
                        cx.reactive_text(move || order.get().get(slot).map(|&r| rows[r][c].clone()).unwrap_or_default())
                            .text_style(if column.numeric { TextStyle::body(theme).tabular() } else { TextStyle::body(theme) })
                            .flex_grow(column.weight)
                            .min_width(Dimension::Px(0.0));
                    }
                })
                .flex_wrap(false)
                .align_items(Align::Center)
                .gap(theme.m)
                .padding(Insets::symmetric(theme.s, theme.m))
                .min_height(theme.min_hit)
                .border(0.0, theme.border_muted)
                .width(Dimension::Percent(100.0))
                .reactive(move |patch| patch.set_hidden(slot >= order.get().len()));
            }
        })
        .tag("data-table-wide")
        .border(theme.hairline_width, theme.hairline)
        .corner_radius(theme.radius_card)
        .width(Dimension::Percent(100.0))
        .on_compact(|s| s.hidden(true));

        // Compact layout: one key/value card per row (phones).
        let (cc, cr) = (columns.clone(), rows.clone());
        cx.vstack(move |cx| {
            for slot in 0..cr.len() {
                let (cols, rows) = (cc.clone(), cr.clone());
                cx.vstack(move |cx| {
                    for (c, column) in cols.iter().enumerate() {
                        let rows = rows.clone();
                        let title = column.title.clone();
                        cx.hstack(move |cx| {
                            cx.text(title.clone()).text_style(TextStyle::caption(theme)).flex_shrink(0.0);
                            cx.reactive_text(move || order.get().get(slot).map(|&r| rows[r][c].clone()).unwrap_or_default())
                                .text_style(TextStyle::body(theme).weight(if c == 0 { 700 } else { 400 }))
                                .flex_shrink(1.0)
                                .min_width(Dimension::Px(0.0));
                        })
                        .justify_content(Justify::SpaceBetween)
                        .align_items(Align::Center)
                        .gap(theme.m)
                        .width(Dimension::Percent(100.0));
                    }
                })
                .gap(theme.xs)
                .padding(Theme::inset(theme.m))
                .background(theme.surface_elevated)
                .border(theme.hairline_width, theme.hairline)
                .corner_radius(theme.radius_card)
                .width(Dimension::Percent(100.0))
                .reactive(move |patch| patch.set_hidden(slot >= order.get().len()));
            }
        })
        .tag("data-table-cards")
        .gap(theme.s)
        .width(Dimension::Percent(100.0))
        .hidden(true)
        .on_compact(|s| s.hidden(false));

        cx.text("No matching rows.")
            .text_style(TextStyle::body(theme).color(theme.ink_secondary))
            .align_self(Align::Center)
            .reactive(move |patch| patch.set_hidden(!order.get().is_empty()));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> (Vec<TableColumn>, Vec<Vec<String>>) {
        let cols = vec![TableColumn::text("Customer"), TableColumn::numeric("Amount"), TableColumn::text("Status")];
        let rows = [["Ava", "$1,284.50", "Paid"], ["Noah", "$99.00", "Pending"], ["Mia", "$12,000.00", "Paid"]]
            .iter()
            .map(|r| r.iter().map(|c| (*c).to_string()).collect())
            .collect();
        (cols, rows)
    }

    #[test]
    fn header_and_rows_share_column_edges() {
        let (c, r) = data();
        let mut rt = Runtime::with_viewport(Viewport { width: 834.0, height: 1194.0, ..Viewport::default() });
        rt.build(|cx| {
            cx.screen(|cx| {
                data_table(cx, &c, &r, Theme::shadcn());
            });
        });
        let mut layout = LayoutEngine::new();
        let _ = rt.flush_mutations();
        let _ = layout.compute(&mut rt, &mut MockTextMeasurer::new());
        let x_of = |text: &str| {
            rt.nodes()
                .find(|(_, n)| n.text.as_deref() == Some(text))
                .and_then(|(id, _)| layout.frame(id))
                .map(|f| (f.x, f.width))
                .expect(text)
        };
        assert_eq!(x_of("Amount"), x_of("$1,284.50"), "numeric column aligns with its header");
        assert_eq!(x_of("Customer"), x_of("Ava"));
    }

    #[test]
    fn sorts_numerically_and_filters_any_cell() {
        let (c, r) = data();
        assert_eq!(row_order(&c, &r, Some((1, true)), ""), vec![1, 0, 2], "numeric, not lexical");
        assert_eq!(row_order(&c, &r, Some((1, false)), ""), vec![2, 0, 1]);
        assert_eq!(row_order(&c, &r, Some((0, true)), ""), vec![0, 2, 1]);
        assert_eq!(row_order(&c, &r, None, "paid"), vec![0, 2]);
        assert_eq!(row_order(&c, &r, Some((1, true)), "pending"), vec![1]);
        assert!(row_order(&c, &r, None, "zzz").is_empty());
    }

    #[test]
    fn typing_in_the_filter_filters_rows() {
        use scion_core::{EventKind, EventPayload, MutationOp};
        let (c, r) = data();
        let mut rt = Runtime::new();
        rt.build(|cx| {
            cx.screen(|cx| {
                data_table(cx, &c, &r, Theme::shadcn());
            });
        });
        let handler = rt
            .flush_mutations()
            .iter()
            .find_map(|op| match op {
                MutationOp::BindEvent {
                    event: EventKind::TextChanged,
                    handler_id,
                    ..
                } => Some(*handler_id),
                _ => None,
            })
            .expect("filter handler");
        assert!(rt.dispatch_event(handler, EventPayload::Text("noah".to_string())));
        let _ = rt.flush_mutations();
        assert!(
            !rt.nodes().any(|(_, n)| n.text.as_deref() == Some("Ava")),
            "Ava is filtered out"
        );
    }
}
