//! `Accordion`: collapsible sections whose bodies animate their height.
//!
//! Each body sits in a clipping container whose frame springs (`Spring::spatial`) between zero
//! and its content height, revealing rather than popping; sections below glide with it, and the
//! chevron rotates on the same spring. `single` keeps at most one section open. Collapsed bodies
//! are removed from the accessibility tree. Built only from the public `scion_ui` API
//! (`scion ui eject accordion`).

use std::rc::Rc;

use scion_ui::motion::animate_to;
use scion_ui::prelude::*;

/// Tag that makes a container clip its children (honored natively).
pub const CLIP_TAG: &str = "scion:clip";

/// Toggles section `index` in the open-set bitmask `open`, closing the others when `single`.
#[must_use]
pub fn toggle(open: u64, index: usize, single: bool) -> u64 {
    let bit = 1u64 << index.min(63);
    if open & bit != 0 {
        open & !bit
    } else if single {
        bit
    } else {
        open | bit
    }
}

fn chevron_turn(expanded: bool) -> MotionTransform {
    MotionTransform { rotation_rad: if expanded { std::f32::consts::PI } else { 0.0 }, ..MotionTransform::IDENTITY }
}

/// An accordion of `titles`; `open` is a bitmask of expanded sections; `body(cx, i)` builds
/// section `i`'s content once.
pub fn accordion<'a>(
    cx: &'a mut UiContext<'_>,
    titles: &[&str],
    open: Signal<u64>,
    single: bool,
    theme: Theme,
    body: impl Fn(&mut UiContext<'_>, usize) + 'static,
) -> NodeBuilder<'a> {
    let titles: Vec<String> = titles.iter().map(|t| (*t).to_string()).collect();
    let body = Rc::new(body);
    let spring = Spring::spatial();
    let initial = open.get_untracked();
    cx.vstack(move |cx| {
        let chevrons: Rc<std::cell::RefCell<Vec<NodeId>>> = Rc::new(std::cell::RefCell::new(Vec::new()));
        for (i, title) in titles.into_iter().enumerate() {
            let body = body.clone();
            let chevrons = chevrons.clone();
            cx.vstack(move |cx| {
                let expanded = initial & (1 << i) != 0;
                let header_chevrons = chevrons.clone();
                let spoken = title.clone();
                cx.hstack(move |cx| {
                    cx.text(title.clone())
                        .text_style(TextStyle::body(theme).weight(600))
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                    let chevron = Icon::system("chevron.down", 16.0, theme.ink_secondary)
                        .mount(cx)
                        .transform(Transform { rotation_rad: chevron_turn(expanded).rotation_rad, ..Transform::default() })
                        .id();
                    header_chevrons.borrow_mut().push(chevron);
                })
                .a11y_role(A11yRole::Button)
                .align_items(Align::Center)
                .gap(theme.s)
                .min_height(theme.min_hit)
                .padding(Insets::symmetric(theme.s, 0.0))
                .width(Dimension::Percent(100.0))
                .touch_feedback(theme)
                .haptic(HapticStyle::Selection)
                .on_tap(move || {
                    let before = open.get_untracked();
                    let after = toggle(before, i, single);
                    open.set(after);
                    for (j, &chevron) in chevrons.borrow().iter().enumerate() {
                        let (was, now) = (before & (1 << j) != 0, after & (1 << j) != 0);
                        if was != now {
                            animate_to(chevron, chevron_turn(now), spring);
                        }
                    }
                })
                .reactive(move |patch| {
                    let state = if open.get() & (1 << i) != 0 { "expanded" } else { "collapsed" };
                    patch.set_a11y_label(format!("{spoken}, {state}"));
                });
                cx.vstack(move |cx| {
                    cx.vstack(move |cx| body(cx, i))
                        .padding(Insets { top: 0.0, bottom: theme.m, left: 0.0, right: 0.0 })
                        .width(Dimension::Percent(100.0))
                        .reactive(move |patch| patch.set_hidden(open.get() & (1 << i) == 0));
                })
                .tag(CLIP_TAG)
                .width(Dimension::Percent(100.0))
                .transition(spring.transition());
            })
            .width(Dimension::Percent(100.0))
            .transition(spring.transition());
            cx.view(|_| {})
                .height(Dimension::Px(theme.hairline_width))
                .background(theme.border_muted)
                .width(Dimension::Percent(100.0));
        }
    })
    .tag("accordion")
    .width(Dimension::Percent(100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_single_and_multiple() {
        assert_eq!(toggle(0, 2, true), 0b100);
        assert_eq!(toggle(0b100, 1, true), 0b010, "single closes the other");
        assert_eq!(toggle(0b100, 1, false), 0b110, "multiple keeps both");
        assert_eq!(toggle(0b110, 1, false), 0b100, "tapping open closes it");
    }
}
