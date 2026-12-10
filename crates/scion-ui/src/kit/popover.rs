//! `Popover` and `DropdownMenu`: floating surfaces anchored to a trigger.
//!
//! The surface is sized by layout and positioned natively against the trigger's live window
//! rect ([`Tactile::anchored_to`]): it hangs below the trigger, flips above when it would cross
//! the bottom edge, and slides horizontally to stay on screen, even inside scrolled content.
//! It springs in, dismisses on a backdrop tap, and is styled per design system: a `1px` hairline
//! on the popover color (shadcn / editorial) or tonal elevation with no border (Material 3).
//! Built only from the public `scion_ui` API (`scion ui eject popover`).

use std::rc::Rc;

use scion_ui::prelude::*;

/// Whether `theme` elevates floating surfaces by tone (Material 3) rather than by a border.
#[must_use]
pub fn tonal_surfaces(theme: &Theme) -> bool {
    theme.feedback == FeedbackStyle::Ripple
}

/// A floating surface `width` points wide next to `anchor`, shown while `open`.
pub fn popover<'a>(
    cx: &'a mut UiContext<'_>,
    open: Signal<bool>,
    anchor: NodeId,
    width: f32,
    theme: Theme,
    content: impl FnOnce(&mut UiContext<'_>) + 'static,
) -> NodeBuilder<'a> {
    let (fill, border) = if tonal_surfaces(&theme) {
        (theme.surface_container_high(), 0.0)
    } else {
        (theme.popover, theme.hairline_width)
    };
    cx.overlay(open, true, move |cx| {
        cx.vstack(content)
            .tag("popover-surface")
            .padding(Theme::inset(theme.xs))
            .background(fill)
            .border(border, theme.hairline)
            .corner_radius(theme.radius_card)
            .width(Dimension::Px(width))
            .max_width(Dimension::Percent(100.0))
            .align_self(Align::Start)
            .anchored_to(anchor, 6.0)
            .entrance(0, 0);
    })
    .transition(Spring::landing().transition())
    .a11y_label("Dismiss menu")
    .background(theme.transparent)
    .width(Dimension::Percent(100.0))
}

/// One row of a [`dropdown_menu`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuItem {
    /// Visible label.
    pub label: String,
    /// Optional leading symbol.
    pub icon: Option<String>,
    /// Optional trailing shortcut text.
    pub shortcut: Option<String>,
    /// Draws the row in the danger color.
    pub destructive: bool,
    /// Draws a divider above the row.
    pub separated: bool,
}

impl MenuItem {
    /// A row labeled `label`.
    pub fn new(label: impl Into<String>) -> Self {
        Self { label: label.into(), ..Self::default() }
    }

    /// Adds a leading icon.
    #[must_use]
    pub fn icon(mut self, symbol: impl Into<String>) -> Self {
        self.icon = Some(symbol.into());
        self
    }

    /// Adds a trailing shortcut.
    #[must_use]
    pub fn shortcut(mut self, text: impl Into<String>) -> Self {
        self.shortcut = Some(text.into());
        self
    }

    /// Marks the row destructive.
    #[must_use]
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// Draws a divider above the row.
    #[must_use]
    pub fn separated(mut self) -> Self {
        self.separated = true;
        self
    }
}

/// A dropdown menu of `items` anchored to `anchor`. `on_select(index)` runs on a tap, then the
/// menu closes.
pub fn dropdown_menu<'a>(
    cx: &'a mut UiContext<'_>,
    open: Signal<bool>,
    anchor: NodeId,
    items: &[MenuItem],
    theme: Theme,
    on_select: impl Fn(usize) + 'static,
) -> NodeBuilder<'a> {
    let items = items.to_vec();
    let on_select: Rc<dyn Fn(usize)> = Rc::new(on_select);
    popover(cx, open, anchor, 224.0, theme, move |cx| {
        for (i, item) in items.into_iter().enumerate() {
            if item.separated {
                cx.view(|_| {})
                    .height(Dimension::Px(theme.hairline_width))
                    .background(theme.hairline)
                    .margin(Insets::symmetric(theme.xs, 0.0))
                    .width(Dimension::Percent(100.0));
            }
            let ink = if item.destructive { theme.danger } else { theme.ink };
            let on_select = on_select.clone();
            let label = item.label.clone();
            cx.hstack(move |cx| {
                if let Some(symbol) = item.icon.clone() {
                    Icon::system(symbol, 16.0, ink).mount(cx);
                }
                cx.text(item.label.clone())
                    .text_style(TextStyle::body(theme).color(ink))
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                if let Some(shortcut) = item.shortcut.clone() {
                    cx.text(shortcut).text_style(TextStyle::caption(theme).tabular()).flex_shrink(0.0);
                }
            })
            .a11y_label(label)
            .a11y_role(A11yRole::Button)
            .align_items(Align::Center)
            .gap(theme.s)
            .padding(Insets::symmetric(0.0, theme.s))
            .min_height(theme.min_hit)
            .corner_radius(theme.radius_card.min(6.0))
            .width(Dimension::Percent(100.0))
            .touch_feedback(theme)
            .haptic(HapticStyle::Selection)
            .on_tap(move || {
                open.set(false);
                on_select(i);
            });
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_anchors_to_its_trigger_and_closes_on_select() {
        let _ = scion_layout::motion::drain();
        let mut rt = Runtime::new();
        let open = rt.create_signal(true);
        let chosen = rt.create_signal(usize::MAX);
        let trigger = rt.build(|cx| {
            let trigger = cx.button("Options").id();
            dropdown_menu(
                cx,
                open,
                trigger,
                &[MenuItem::new("Edit"), MenuItem::new("Delete").destructive().separated()],
                Theme::shadcn(),
                move |i| chosen.set(i),
            );
            trigger
        });
        let anchored = scion_layout::motion::drain().into_iter().any(|c| {
            matches!(c.kind, scion_layout::motion::MotionKind::Anchor { anchor, .. } if anchor == trigger)
        });
        assert!(anchored, "surface is anchored natively to the trigger");
        let delete = rt
            .nodes()
            .find(|(_, n)| n.a11y_label.as_deref() == Some("Delete"))
            .and_then(|(_, n)| n.event_handlers.get(&EventKind::Tap).copied())
            .expect("row");
        rt.dispatch_event(delete, EventPayload::Click);
        assert_eq!(chosen.get_untracked(), 1);
        assert!(!open.get_untracked());
    }

    #[test]
    fn material3_menus_use_tonal_elevation() {
        assert!(tonal_surfaces(&Theme::material3(0x6750_A4FF)));
        assert!(!tonal_surfaces(&Theme::shadcn()));
    }
}
