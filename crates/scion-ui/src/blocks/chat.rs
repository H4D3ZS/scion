//! Chat & real-time messaging kit: [`message_bubble`], [`chat_input_dock`],
//! [`conversation_row`], and [`typing_indicator`].

use std::cell::Cell;
use std::rc::Rc;

use scion_core::{
    A11yRole, Align, Dimension, HapticStyle, Insets, Justify, NodeBuilder, NodeId, Signal,
    Transform, UiContext,
};
use scion_layout::TextTraits;

use super::icon_button;
use super::social::{MediaTile, TileFit, media_tile};
use crate::fit::card_inset;
use crate::components::avatar;
use crate::icon::Icon;
use crate::motion::{self, Kinetic, SwipeAction, swipe_action_row};
use crate::theme::Theme;
use crate::typography::{TextStyle, Typography};

/// Who sent a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MessageDirection {
    /// From the other party (leading edge, neutral bubble).
    Incoming,
    /// From the viewer (trailing edge, accent bubble).
    Outgoing,
}

/// Position of a bubble within a run of consecutive messages from one sender.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GroupPosition {
    /// A lone message (tail + meta row).
    #[default]
    Single,
    /// First of a run (no tail).
    First,
    /// Middle of a run (no tail, tight spacing).
    Middle,
    /// Last of a run (tail + meta row).
    Last,
}

impl GroupPosition {
    const fn has_tail(self) -> bool {
        matches!(self, Self::Single | Self::Last)
    }

    const fn starts_group(self) -> bool {
        matches!(self, Self::Single | Self::First)
    }
}

/// Delivery state for outgoing messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Receipt {
    /// Sent to the server.
    Sent,
    /// Delivered to the recipient's device.
    Delivered,
    /// Read by the recipient.
    Read,
}

impl Receipt {
    const fn symbol(self) -> &'static str {
        match self {
            Self::Sent => "checkmark",
            Self::Delivered => "checkmark.circle",
            Self::Read => "checkmark.circle.fill",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Sent => "Sent",
            Self::Delivered => "Delivered",
            Self::Read => "Read",
        }
    }
}

/// A chat bubble. Runs of messages group tightly; the last bubble in a run gets a tail and a
/// meta row (timestamp, and a read receipt on outgoing messages).
pub fn message_bubble<'a>(
    cx: &'a mut UiContext<'_>,
    text: impl Into<String>,
    direction: MessageDirection,
    position: GroupPosition,
    time: Option<&str>,
    receipt: Option<Receipt>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let text = text.into();
    let time = time.map(str::to_string);
    let outgoing = direction == MessageDirection::Outgoing;
    let (fill, ink) = if outgoing {
        (theme.accent, theme.accent_ink)
    } else {
        (theme.chip_bg, theme.ink)
    };
    let edge = if outgoing { Align::End } else { Align::Start };
    let radius = theme.radius_card.clamp(14.0, 20.0);
    cx.vstack(move |cx| {
        cx.zstack(move |cx| {
            if position.has_tail() {
                cx.vstack(move |cx| {
                    cx.view(|_| {})
                        .width(Dimension::Px(12.0))
                        .height(Dimension::Px(12.0))
                        .corner_radius(2.0)
                        .background(fill)
                        .transform(Transform {
                            rotation_rad: std::f32::consts::FRAC_PI_4,
                            translate_x: if outgoing { 3.0 } else { -3.0 },
                            ..Transform::IDENTITY
                        });
                })
                .justify_content(Justify::End)
                .align_items(edge)
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0));
            }
            cx.text(text)
                .text_style(TextStyle::body(theme).color(ink))
                .background(fill)
                .corner_radius(radius)
                .padding(Insets::symmetric(9.0, 14.0));
        })
        .align_self(edge)
        .max_width(Dimension::Percent(78.0));
        if position.has_tail() && (time.is_some() || receipt.is_some()) {
            cx.hstack(move |cx| {
                if let Some(t) = time {
                    cx.text(t).text_style(TextStyle::caption(theme).tabular());
                }
                if let (true, Some(r)) = (outgoing, receipt) {
                    let tint = if r == Receipt::Read { theme.accent } else { theme.ink_secondary };
                    Icon::system(r.symbol(), 12.0, tint)
                        .mount(cx)
                        .a11y_label(r.label());
                }
            })
            .align_items(Align::Center)
            .gap(theme.xs)
            .align_self(edge)
            .padding(Insets::symmetric(0.0, theme.xs));
        }
    })
    .tag(if outgoing { "bubble-out" } else { "bubble-in" })
    .gap(2.0)
    .padding(Insets {
        top: if position.starts_group() { theme.s } else { 0.0 },
        bottom: 0.0,
        left: 0.0,
        right: 0.0,
    })
    .width(Dimension::Percent(100.0))
}

/// A media message: a rounded photo tile (with an optional caption bubble under it) on the
/// sender's side, plus the same meta row as [`message_bubble`].
#[allow(clippy::too_many_arguments)]
pub fn message_media_bubble<'a>(
    cx: &'a mut UiContext<'_>,
    tile: MediaTile,
    caption: Option<&str>,
    direction: MessageDirection,
    position: GroupPosition,
    time: Option<&str>,
    receipt: Option<Receipt>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let caption = caption.map(str::to_string);
    let time = time.map(str::to_string);
    let outgoing = direction == MessageDirection::Outgoing;
    let edge = if outgoing { Align::End } else { Align::Start };
    cx.vstack(move |cx| {
        cx.vstack(move |cx| {
            media_tile(cx, tile, TileFit::Aspect(4.0 / 3.0), 0, None, theme);
            if let Some(c) = caption {
                let (fill, ink) = if outgoing {
                    (theme.accent, theme.accent_ink)
                } else {
                    (theme.chip_bg, theme.ink)
                };
                cx.text(c)
                    .text_style(TextStyle::body(theme).color(ink))
                    .background(fill)
                    .corner_radius(theme.radius_card.clamp(14.0, 20.0))
                    .padding(Insets::symmetric(9.0, 14.0))
                    .align_self(edge);
            }
        })
        .gap(4.0)
        .align_self(edge)
        .width(Dimension::Percent(66.0));
        if position.has_tail() && (time.is_some() || receipt.is_some()) {
            cx.hstack(move |cx| {
                if let Some(t) = time {
                    cx.text(t).text_style(TextStyle::caption(theme).tabular());
                }
                if let (true, Some(r)) = (outgoing, receipt) {
                    let tint = if r == Receipt::Read { theme.accent } else { theme.ink_secondary };
                    Icon::system(r.symbol(), 12.0, tint).mount(cx).a11y_label(r.label());
                }
            })
            .align_items(Align::Center)
            .gap(theme.xs)
            .align_self(edge)
            .padding(Insets::symmetric(0.0, theme.xs));
        }
    })
    .tag(if outgoing { "bubble-out" } else { "bubble-in" })
    .gap(2.0)
    .padding(Insets {
        top: if position.starts_group() { theme.s } else { 0.0 },
        bottom: 0.0,
        left: 0.0,
        right: 0.0,
    })
    .width(Dimension::Percent(100.0))
}

/// A chat composer for the bottom of a screen: attach button, pill message field, and a send button
/// that lights up when there is text. `on_send` receives the trimmed text; the field clears.
///
/// It stays above the keyboard on a screen that makes room for one, which takes
/// `.avoid_keyboard(KeyboardBehavior::PadBottom)` on the screen.
pub fn chat_input_dock<'a>(
    cx: &'a mut UiContext<'_>,
    binding: Signal<String>,
    theme: Theme,
    on_attach: impl Fn() + 'static,
    on_send: impl Fn(String) + 'static,
) -> NodeBuilder<'a> {
    cx.hstack(move |cx| {
        icon_button(cx, "plus.circle.fill", "Attach", theme.ink_secondary, theme).on_tap(on_attach);
        let multiline = TextTraits {
            multiline: true,
            ..TextTraits::default()
        };
        cx.text_input(binding)
            .a11y_label("Message")
            .font_family(multiline.encode().unwrap_or_default())
            .max_height(Dimension::Px(132.0))
            .placeholder("Message")
            .placeholder_color(theme.ink_secondary)
            .font_size(theme.body)
            .text_color(theme.ink)
            .background(theme.chip_bg)
            .corner_radius(theme.radius_pill.max(18.0))
            .min_height(theme.min_hit)
            .padding(Insets::symmetric(0.0, theme.m))
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
        let was_empty = Rc::new(Cell::new(true));
        cx.vstack(move |cx| {
            Icon::system("arrow.up.circle.fill", 30.0, theme.ink_secondary)
                .mount(cx)
                .reactive(move |patch| {
                    let empty = binding.get().trim().is_empty();
                    // The send pill springs to life the moment there is something to send.
                    if was_empty.get() && !empty {
                        motion::pop(patch.id(), 1.22);
                    }
                    was_empty.set(empty);
                    patch.set_text_color(if empty { theme.ink_secondary } else { theme.accent });
                });
        })
        .a11y_label("Send")
        .a11y_role(A11yRole::Button)
        .justify_content(Justify::Center)
        .align_items(Align::Center)
        .width(Dimension::Px(theme.min_hit))
        .height(Dimension::Px(theme.min_hit))
        .flex_shrink(0.0)
        .interactive_press()
        .haptic(HapticStyle::Medium)
        .on_tap(move || {
            let text = binding.get_untracked().trim().to_string();
            if !text.is_empty() {
                on_send(text);
                binding.set(String::new());
            }
        });
    })
    .tag("chat-input-dock")
    .align_items(Align::End)
    .gap(theme.xs)
    .padding(Insets::symmetric(theme.s, theme.s))
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .width(Dimension::Percent(100.0))
}

/// A conversation summary for [`conversation_row`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversation {
    /// Contact or group name.
    pub name: String,
    /// Avatar initials.
    pub initials: String,
    /// Last message preview.
    pub last_message: String,
    /// Relative time of the last message.
    pub time: String,
    /// Unread count.
    pub unread: u32,
    /// Whether the contact is online.
    pub online: bool,
}

/// An inbox row: avatar with an online dot, name and time, last-message preview (bold when
/// unread), and an unread count badge.
pub fn conversation_row<'a>(
    cx: &'a mut UiContext<'_>,
    convo: &Conversation,
    theme: Theme,
) -> NodeBuilder<'a> {
    let c = convo.clone();
    let unread = c.unread > 0;
    let a11y = if unread {
        format!("{}, {} unread, {}", c.name, c.unread, c.last_message)
    } else {
        format!("{}, {}", c.name, c.last_message)
    };
    let side = card_inset(cx.viewport(), theme);
    cx.hstack(move |cx| {
        cx.zstack(|cx| {
            avatar(cx, c.initials.clone(), 52.0, theme);
            if c.online {
                cx.vstack(|cx| {
                    cx.view(|_| {})
                        .width(Dimension::Px(14.0))
                        .height(Dimension::Px(14.0))
                        .corner_radius(7.0)
                        .background(theme.success)
                        .border(2.5, theme.surface_elevated);
                })
                .justify_content(Justify::End)
                .align_items(Align::End)
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0));
            }
        })
        .width(Dimension::Px(52.0))
        .height(Dimension::Px(52.0))
        .flex_shrink(0.0);
        cx.vstack(move |cx| {
            cx.hstack(|cx| {
                cx.text(c.name.clone())
                    .text_style(TextStyle::body(theme).weight(700))
                    .flex_grow(1.0);
                cx.text(c.time.clone()).text_style(
                    TextStyle::caption(theme)
                        .tabular()
                        .color(if unread { theme.accent } else { theme.ink_secondary }),
                );
            })
            .flex_wrap(true)
            .align_items(Align::Center)
            .gap(theme.s)
            .width(Dimension::Percent(100.0));
            cx.hstack(|cx| {
                cx.text(c.last_message.clone())
                    .text_style(if unread {
                        TextStyle::label(theme).color(theme.ink)
                    } else {
                        TextStyle::label(theme).weight(400)
                    })
                    .flex_grow(1.0);
                if unread {
                    cx.vstack(|cx| {
                        cx.text(c.unread.min(99).to_string())
                            .text_style(TextStyle::caption(theme).weight(800).color(theme.accent_ink).tabular());
                    })
                    .justify_content(Justify::Center)
                    .align_items(Align::Center)
                    .min_width(Dimension::Px(22.0))
                    .height(Dimension::Px(22.0))
                    .padding(Insets::symmetric(0.0, 6.0))
                    .corner_radius(11.0)
                    .background(theme.accent)
                    .flex_shrink(0.0);
                }
            })
            .flex_wrap(true)
            .align_items(Align::Center)
            .gap(theme.s)
            .width(Dimension::Percent(100.0));
        })
        .gap(2.0)
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
    })
    .tag("conversation-row")
    // The picture goes above the words where one of them needs the whole line.
    .flex_wrap(true)
    .a11y_label(a11y)
    .a11y_role(A11yRole::Button)
    .align_items(Align::Center)
    .gap(theme.m)
    .min_height(72.0)
    .padding(Insets::symmetric(theme.s, side))
    .width(Dimension::Percent(100.0))
    .haptic(HapticStyle::Light)
}

/// A [`conversation_row`] inside a [`swipe_action_row`]: swipe left to reveal Archive and
/// Delete.
pub fn swipeable_conversation_row<'a>(
    cx: &'a mut UiContext<'_>,
    convo: &Conversation,
    theme: Theme,
    on_open: impl Fn() + 'static,
    on_archive: impl Fn() + 'static,
    on_delete: impl Fn() + 'static,
) -> NodeBuilder<'a> {
    let convo = convo.clone();
    swipe_action_row(
        cx,
        vec![SwipeAction::archive(theme, on_archive), SwipeAction::delete(theme, on_delete)],
        theme,
        move |cx| {
            conversation_row(cx, &convo, theme).on_tap(on_open);
        },
    )
}

/// An incoming "typing" bubble with three dots pulsing in a wave.
pub fn typing_indicator<'a>(
    cx: &'a mut UiContext<'_>,
    name: Option<&str>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let a11y = name.map_or_else(|| "Typing".to_string(), |n| format!("{n} is typing"));
    cx.hstack(move |cx| {
        for i in 0..3u32 {
            let dot: NodeId = cx
                .view(|_| {})
                .width(Dimension::Px(8.0))
                .height(Dimension::Px(8.0))
                .corner_radius(4.0)
                .background(theme.ink_secondary)
                .id();
            motion::pulse(dot, 900, i * 150);
        }
    })
    .tag("typing-indicator")
    .a11y_label(a11y)
    .a11y_role(A11yRole::Text)
    .align_items(Align::Center)
    .gap(5.0)
    .padding(Insets::symmetric(12.0, 14.0))
    .background(theme.chip_bg)
    .corner_radius(theme.radius_card.clamp(14.0, 20.0))
    .align_self(Align::Start)
}
