//! Social & community kit (Facebook / Instagram / Threads grade): [`story_rail`],
//! [`post_card`], [`media_collage`], [`comment_thread`], [`reaction_pill_bar`],
//! [`profile_header`], and [`composer_bar`].

use std::rc::Rc;

use scion_core::{
    A11yRole, Align, Dimension, HapticStyle, Insets, Justify, NodeBuilder, ScrollAxis, Signal,
    SpringSpec, UiContext,
};

use super::{compact_count, grouped, hairline, icon_button, ink_on};
use crate::components::{avatar, button, ButtonVariant};
use crate::icon::Icon;
use crate::theme::Theme;
use crate::typography::{TextStyle, Typography};

/// One story in a [`story_rail`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryItem {
    /// Display name under the avatar.
    pub name: String,
    /// Avatar initials.
    pub initials: String,
    /// Whether the viewer has already seen it (muted hairline ring instead of the accent ring).
    pub seen: bool,
}

impl StoryItem {
    /// An unseen story.
    pub fn new(name: impl Into<String>, initials: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            initials: initials.into(),
            seen: false,
        }
    }

    /// Marks the story as seen.
    #[must_use]
    pub fn seen(mut self) -> Self {
        self.seen = true;
        self
    }
}

/// A horizontal rail of story avatars: unseen stories wear a double accent ring, seen ones a
/// quiet hairline. `on_open(i)` fires on tap.
pub fn story_rail<'a>(
    cx: &'a mut UiContext<'_>,
    stories: &[StoryItem],
    theme: Theme,
    on_open: impl Fn(usize) + Clone + 'static,
) -> NodeBuilder<'a> {
    let stories = stories.to_vec();
    cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
        for (i, story) in stories.into_iter().enumerate() {
            let open = on_open.clone();
            let a11y = if story.seen {
                format!("Story from {}, seen", story.name)
            } else {
                format!("Story from {}", story.name)
            };
            let (ring, ring_w) = if story.seen {
                (theme.hairline, 1.5)
            } else {
                (theme.accent, 2.5)
            };
            cx.vstack(move |cx| {
                cx.vstack(move |cx| {
                    cx.vstack(move |cx| {
                        avatar(cx, story.initials, 56.0, theme);
                    })
                    .justify_content(Justify::Center)
                    .align_items(Align::Center)
                    .width(Dimension::Px(62.0))
                    .height(Dimension::Px(62.0))
                    .corner_radius(31.0)
                    .border(2.0, theme.accent_soft);
                })
                .justify_content(Justify::Center)
                .align_items(Align::Center)
                .width(Dimension::Px(70.0))
                .height(Dimension::Px(70.0))
                .corner_radius(35.0)
                .border(ring_w, ring);
                cx.text(story.name)
                    .text_style(TextStyle::caption(theme).color(if story.seen {
                        theme.ink_secondary
                    } else {
                        theme.ink
                    }))
                    .max_width(72.0);
            })
            .a11y_label(a11y)
            .a11y_role(A11yRole::Button)
            .align_items(Align::Center)
            .gap(theme.xs)
            .width(Dimension::Px(76.0))
            .flex_shrink(0.0)
            .spring(SpringSpec::snappy())
            .haptic(HapticStyle::Light)
            .on_tap(move || open(i));
        }
    })
    .tag("story-rail")
    .gap(theme.s)
    .padding(Insets::symmetric(theme.s, 0.0))
    .width(Dimension::Percent(100.0))
}

/// One tile in a [`media_collage`].
#[derive(Clone, Debug, PartialEq)]
pub struct MediaTile {
    /// Fill shown behind (or instead of) the artwork.
    pub tint: u32,
    /// Optional platform symbol drawn on the tile.
    pub symbol: Option<String>,
    /// VoiceOver description.
    pub description: String,
}

impl MediaTile {
    /// A tinted tile with a centered symbol.
    pub fn new(tint: u32, symbol: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            tint,
            symbol: Some(symbol.into()),
            description: description.into(),
        }
    }
}

fn media_tile(cx: &mut UiContext<'_>, tile: MediaTile, aspect: f32, overflow: usize, theme: Theme) {
    let ink = ink_on(tile.tint);
    cx.zstack(move |cx| {
        cx.vstack(move |cx| {
            if let Some(symbol) = tile.symbol {
                Icon::system(symbol, 40.0, (ink & 0xFFFF_FF00) | 0xB3).mount(cx);
            }
        })
        .justify_content(Justify::Center)
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
        if overflow > 0 {
            cx.vstack(move |cx| {
                cx.text(format!("+{overflow}"))
                    .text_style(TextStyle::headline(theme).color(0xFFFF_FFFF).tabular());
            })
            .justify_content(Justify::Center)
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0))
            .background(0x0000_0080);
        }
    })
    .a11y_label(tile.description)
    .a11y_role(A11yRole::Image)
    .background(tile.tint)
    .corner_radius(theme.radius_card.min(10.0))
    .flex_grow(1.0)
    .min_width(Dimension::Px(0.0))
    .aspect_ratio(aspect);
}

/// A smart media grid: 1 tile full-bleed (4:3), 2 side by side, 3 as one wide over two, and
/// 4+ as a 2x2 grid whose last tile carries a `+N` overflow badge.
pub fn media_collage<'a>(
    cx: &'a mut UiContext<'_>,
    tiles: &[MediaTile],
    theme: Theme,
) -> NodeBuilder<'a> {
    let tiles = tiles.to_vec();
    let gap = 2.0;
    cx.vstack(move |cx| {
        let n = tiles.len();
        let mut it = tiles.into_iter();
        match n {
            0 => {}
            1 => {
                if let Some(t) = it.next() {
                    media_tile(cx, t, 4.0 / 3.0, 0, theme);
                }
            }
            2 => {
                cx.hstack(move |cx| {
                    for t in it {
                        media_tile(cx, t, 1.0, 0, theme);
                    }
                })
                .gap(gap)
                .width(Dimension::Percent(100.0));
            }
            3 => {
                if let Some(t) = it.next() {
                    media_tile(cx, t, 2.0, 0, theme);
                }
                cx.hstack(move |cx| {
                    for t in it {
                        media_tile(cx, t, 1.5, 0, theme);
                    }
                })
                .gap(gap)
                .width(Dimension::Percent(100.0));
            }
            _ => {
                let mut first = Vec::new();
                let mut second = Vec::new();
                for (i, t) in it.enumerate().take(4) {
                    if i < 2 {
                        first.push(t);
                    } else {
                        second.push(t);
                    }
                }
                let extra = n - 4;
                cx.hstack(move |cx| {
                    for t in first {
                        media_tile(cx, t, 1.0, 0, theme);
                    }
                })
                .gap(gap)
                .width(Dimension::Percent(100.0));
                cx.hstack(move |cx| {
                    let last = second.len().saturating_sub(1);
                    for (i, t) in second.into_iter().enumerate() {
                        media_tile(cx, t, 1.0, if i == last { extra } else { 0 }, theme);
                    }
                })
                .gap(gap)
                .width(Dimension::Percent(100.0));
            }
        }
    })
    .tag("media-collage")
    .gap(gap)
    .width(Dimension::Percent(100.0))
}

/// A social post.
#[derive(Clone, Debug, PartialEq)]
pub struct Post {
    /// Author display name.
    pub author: String,
    /// Author handle (without `@`).
    pub handle: String,
    /// Avatar initials.
    pub initials: String,
    /// Relative time ("2h").
    pub time: String,
    /// Body text.
    pub body: String,
    /// Attached media.
    pub media: Vec<MediaTile>,
    /// Like count (excluding the viewer).
    pub likes: u64,
    /// Comment count.
    pub comments: u64,
    /// Share count.
    pub shares: u64,
}

/// Characters shown before a long post body collapses behind "See more".
pub const POST_PREVIEW_CHARS: usize = 140;

fn preview(body: &str) -> String {
    if body.chars().count() <= POST_PREVIEW_CHARS {
        return body.to_string();
    }
    let cut: String = body.chars().take(POST_PREVIEW_CHARS).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head).to_string();
    format!("{cut}\u{2026}")
}

/// A feed post: author header with overflow menu, expandable body ("See more"), optional
/// [`media_collage`], and a reaction bar (like with live count, comment, share, bookmark).
pub fn post_card<'a>(
    cx: &'a mut UiContext<'_>,
    post: &Post,
    liked: Signal<bool>,
    saved: Signal<bool>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let post = post.clone();
    let expanded = cx.create_signal(false);
    let long = post.body.chars().count() > POST_PREVIEW_CHARS;
    cx.vstack(move |cx| {
        cx.hstack(|cx| {
            avatar(cx, post.initials.clone(), 40.0, theme);
            cx.vstack(|cx| {
                cx.text(post.author.clone())
                    .text_style(TextStyle::body(theme).weight(700));
                cx.text(format!("@{} \u{00B7} {}", post.handle, post.time))
                    .text_style(TextStyle::caption(theme));
            })
            .gap(2.0)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
            icon_button(cx, "ellipsis", "More options", theme.ink_secondary, theme).on_tap(|| {});
        })
        .align_items(Align::Center)
        .gap(theme.m)
        .width(Dimension::Percent(100.0));

        let full = post.body.clone();
        let short = preview(&post.body);
        cx.reactive_text(move || {
            if expanded.get() {
                full.clone()
            } else {
                short.clone()
            }
        })
        .text_style(TextStyle::body(theme))
        .width(Dimension::Percent(100.0));
        if long {
            cx.button("See more")
                .a11y_label("Toggle full post")
                .font_size(theme.meta)
                .font_weight(700)
                .text_color(theme.ink_secondary)
                .background(theme.transparent)
                .min_height(theme.min_hit)
                .align_self(Align::Start)
                .padding(Insets::symmetric(0.0, 0.0))
                .reactive(move |patch| {
                    patch.set_text(if expanded.get() { "See less" } else { "See more" });
                })
                .on_tap(move || expanded.update(|e| *e = !*e));
        }

        if !post.media.is_empty() {
            media_collage(cx, &post.media, theme);
        }

        let likes = post.likes;
        cx.hstack(move |cx| {
            cx.hstack(move |cx| {
                Icon::system("heart", 20.0, theme.ink_secondary)
                    .mount(cx)
                    .reactive(move |patch| patch.set_hidden(liked.get()));
                Icon::system("heart.fill", 20.0, theme.danger)
                    .mount(cx)
                    .reactive(move |patch| patch.set_hidden(!liked.get()));
                cx.reactive_text(move || compact_count(likes + u64::from(liked.get())))
                    .text_style(TextStyle::label(theme).tabular());
            })
            .a11y_label("Like")
            .a11y_role(A11yRole::Button)
            .align_items(Align::Center)
            .gap(6.0)
            .min_height(theme.min_hit)
            .min_width(Dimension::Px(theme.min_hit))
            .spring(SpringSpec::snappy())
            .haptic(HapticStyle::Light)
            .on_tap(move || liked.update(|l| *l = !*l));
            for (symbol, label, count) in [
                ("bubble.left", "Comment", post.comments),
                ("arrowshape.turn.up.right", "Share", post.shares),
            ] {
                cx.hstack(move |cx| {
                    Icon::system(symbol, 20.0, theme.ink_secondary).mount(cx);
                    cx.text(compact_count(count))
                        .text_style(TextStyle::label(theme).tabular());
                })
                .a11y_label(label)
                .a11y_role(A11yRole::Button)
                .align_items(Align::Center)
                .gap(6.0)
                .min_height(theme.min_hit)
                .min_width(Dimension::Px(theme.min_hit))
                .haptic(HapticStyle::Light)
                .on_tap(|| {});
            }
            cx.view(|_| {}).flex_grow(1.0);
            cx.vstack(move |cx| {
                Icon::system("bookmark", 20.0, theme.ink_secondary)
                    .mount(cx)
                    .reactive(move |patch| patch.set_hidden(saved.get()));
                Icon::system("bookmark.fill", 20.0, theme.accent)
                    .mount(cx)
                    .reactive(move |patch| patch.set_hidden(!saved.get()));
            })
            .a11y_label("Save post")
            .a11y_role(A11yRole::Button)
            .justify_content(Justify::Center)
            .align_items(Align::Center)
            .width(Dimension::Px(theme.min_hit))
            .height(Dimension::Px(theme.min_hit))
            .haptic(HapticStyle::Light)
            .on_tap(move || saved.update(|s| *s = !*s));
        })
        .align_items(Align::Center)
        .gap(theme.m)
        .width(Dimension::Percent(100.0));
    })
    .tag("post-card")
    .gap(theme.m)
    .padding(Insets {
        top: theme.l,
        bottom: theme.xs,
        left: theme.l,
        right: theme.l,
    })
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .corner_radius(theme.radius_card)
    .width(Dimension::Percent(100.0))
    .min_width(Dimension::Px(0.0))
}

/// A comment (with nested replies) for [`comment_thread`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    /// Author display name.
    pub author: String,
    /// Avatar initials.
    pub initials: String,
    /// Comment text.
    pub text: String,
    /// Relative time ("3m").
    pub time: String,
    /// Like count.
    pub likes: u64,
    /// Nested replies.
    pub replies: Vec<Comment>,
}

impl Comment {
    /// A comment with no replies.
    pub fn new(
        author: impl Into<String>,
        initials: impl Into<String>,
        text: impl Into<String>,
        time: impl Into<String>,
    ) -> Self {
        Self {
            author: author.into(),
            initials: initials.into(),
            text: text.into(),
            time: time.into(),
            likes: 0,
            replies: Vec::new(),
        }
    }

    /// Attaches replies.
    #[must_use]
    pub fn with_replies(mut self, replies: Vec<Comment>) -> Self {
        self.replies = replies;
        self
    }

    /// Sets the like count.
    #[must_use]
    pub fn with_likes(mut self, likes: u64) -> Self {
        self.likes = likes;
        self
    }

    /// Total comments in this branch (including itself).
    #[must_use]
    pub fn branch_len(&self) -> usize {
        1 + self.replies.iter().map(Comment::branch_len).sum::<usize>()
    }
}

/// Maximum visual nesting depth (deeper replies render at this indent).
pub const MAX_THREAD_DEPTH: usize = 3;

fn render_comment(cx: &mut UiContext<'_>, comment: Comment, depth: usize, theme: Theme) {
    let collapsed = cx.create_signal(depth >= 1);
    let reply_count = comment.branch_len() - 1;
    let size = if depth == 0 { 36.0 } else { 28.0 };
    let replies = Rc::new(comment.replies.clone());
    cx.hstack(move |cx| {
        avatar(cx, comment.initials.clone(), size, theme);
        cx.vstack(move |cx| {
            cx.vstack(|cx| {
                cx.text(comment.author.clone())
                    .text_style(TextStyle::label(theme).color(theme.ink).weight(700));
                cx.text(comment.text.clone())
                    .text_style(TextStyle::body(theme).size(theme.body - 1.0));
            })
            .gap(2.0)
            .padding(Insets::symmetric(theme.s, theme.m))
            .background(theme.chip_bg)
            .corner_radius(theme.radius_card.max(12.0))
            .align_self(Align::Start)
            .max_width(Dimension::Percent(100.0));
            cx.hstack(|cx| {
                cx.text(comment.time.clone())
                    .text_style(TextStyle::caption(theme).tabular());
                for label in ["Like", "Reply"] {
                    cx.button(label)
                        .a11y_label(format!("{label} comment by {}", comment.author))
                        .font_size(theme.caption)
                        .font_weight(700)
                        .text_color(theme.ink_secondary)
                        .background(theme.transparent)
                        .min_height(theme.min_hit)
                        .min_width(Dimension::Px(theme.min_hit))
                        .padding(Insets::symmetric(0.0, theme.xs))
                        .on_tap(|| {});
                }
                if comment.likes > 0 {
                    cx.text(format!("{} likes", compact_count(comment.likes)))
                        .text_style(TextStyle::caption(theme).tabular());
                }
            })
            .align_items(Align::Center)
            .gap(theme.s)
            .padding(Insets::symmetric(0.0, theme.xs));
            if reply_count > 0 {
                cx.button(format!("View {reply_count} replies"))
                    .a11y_label("Toggle replies")
                    .font_size(theme.meta)
                    .font_weight(700)
                    .text_color(theme.ink_secondary)
                    .background(theme.transparent)
                    .min_height(theme.min_hit)
                    .align_self(Align::Start)
                    .padding(Insets::symmetric(0.0, theme.xs))
                    .reactive(move |patch| {
                        patch.set_text(if collapsed.get() {
                            format!(
                                "\u{2014}  View {reply_count} {}",
                                if reply_count == 1 { "reply" } else { "replies" }
                            )
                        } else {
                            "\u{2014}  Hide replies".to_string()
                        });
                    })
                    .on_tap(move || collapsed.update(|c| *c = !*c));
                let replies = Rc::clone(&replies);
                cx.vstack(move |cx| {
                    for reply in replies.iter().cloned() {
                        render_comment(cx, reply, (depth + 1).min(MAX_THREAD_DEPTH), theme);
                    }
                })
                .gap(theme.s)
                .width(Dimension::Percent(100.0))
                .reactive(move |patch| patch.set_hidden(collapsed.get()));
            }
        })
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
    })
    .align_items(Align::Start)
    .gap(theme.s)
    .width(Dimension::Percent(100.0));
}

/// A nested comment thread: speech-bubble comments with Like / Reply actions and collapsible
/// reply branches ("View 3 replies").
pub fn comment_thread<'a>(
    cx: &'a mut UiContext<'_>,
    comments: &[Comment],
    theme: Theme,
) -> NodeBuilder<'a> {
    let comments = comments.to_vec();
    cx.vstack(move |cx| {
        for c in comments {
            render_comment(cx, c, 0, theme);
        }
    })
    .tag("comment-thread")
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}

/// A wrap of reaction pills (`(symbol, label, count)`); the selected pill rings in the accent.
pub fn reaction_pill_bar<'a>(
    cx: &'a mut UiContext<'_>,
    reactions: &[(&str, &str, u64)],
    selected: Signal<Option<usize>>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let reactions: Vec<(String, String, u64)> = reactions
        .iter()
        .map(|(s, l, c)| ((*s).to_string(), (*l).to_string(), *c))
        .collect();
    cx.hstack(move |cx| {
        for (i, (symbol, label, count)) in reactions.into_iter().enumerate() {
            cx.hstack(move |cx| {
                Icon::system(symbol, 16.0, theme.ink).mount(cx);
                cx.reactive_text(move || {
                    compact_count(count + u64::from(selected.get() == Some(i)))
                })
                .text_style(TextStyle::label(theme).color(theme.ink).tabular());
            })
            .a11y_label(label)
            .a11y_role(A11yRole::Button)
            .align_items(Align::Center)
            .gap(6.0)
            .min_height(theme.min_hit)
            .padding(Insets::symmetric(0.0, theme.m))
            .corner_radius(theme.radius_pill)
            .reactive(move |patch| {
                let on = selected.get() == Some(i);
                patch.set_background(scion_core::BackgroundStyle {
                    color_rgba: if on { theme.accent_soft } else { theme.chip_bg },
                    corner_radius: theme.radius_pill,
                    border_width: if on { 1.5 } else { 0.0 },
                    border_rgba: if on { theme.accent } else { theme.transparent },
                });
            })
            .spring(SpringSpec::snappy())
            .haptic(HapticStyle::Selection)
            .on_tap(move || {
                selected.update(|s| *s = if *s == Some(i) { None } else { Some(i) });
            });
        }
    })
    .tag("reaction-pill-bar")
    .flex_wrap(true)
    .gap(theme.s)
    .width(Dimension::Percent(100.0))
}

/// A profile for [`profile_header`].
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// Display name.
    pub name: String,
    /// Handle (without `@`).
    pub handle: String,
    /// Avatar initials.
    pub initials: String,
    /// Short bio.
    pub bio: String,
    /// Cover banner fill.
    pub cover: u32,
    /// Stats row (`label`, `value`).
    pub stats: Vec<(String, u64)>,
}

/// A profile header: cover banner with an overlapping ringed avatar, name, handle, bio, a
/// tabular stats row, and a Follow / Following toggle.
pub fn profile_header<'a>(
    cx: &'a mut UiContext<'_>,
    profile: &Profile,
    following: Signal<bool>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let profile = profile.clone();
    cx.vstack(move |cx| {
        cx.zstack(|cx| {
            cx.view(|_| {})
                .a11y_label(format!("{} cover image", profile.name))
                .a11y_role(A11yRole::Image)
                .background(profile.cover)
                .corner_radius(theme.radius_card)
                .width(Dimension::Percent(100.0))
                .height(Dimension::Px(128.0));
            cx.vstack(|cx| {
                cx.vstack(|cx| {
                    avatar(cx, profile.initials.clone(), 88.0, theme);
                })
                .padding(Insets::all(4.0))
                .background(theme.surface)
                .corner_radius(48.0);
            })
            .padding(Insets {
                top: 84.0,
                bottom: 0.0,
                left: theme.l,
                right: 0.0,
            })
            .align_items(Align::Start)
            .width(Dimension::Percent(100.0));
        })
        .width(Dimension::Percent(100.0));
        cx.hstack(|cx| {
            cx.vstack(|cx| {
                cx.text(profile.name.clone())
                    .text_style(TextStyle::headline(theme));
                cx.text(format!("@{}", profile.handle))
                    .text_style(TextStyle::label(theme));
            })
            .gap(2.0)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
            button(cx, "Follow", ButtonVariant::Primary, theme)
                .a11y_label("Follow")
                .width(Dimension::Auto)
                .reactive(move |patch| {
                    let on = following.get();
                    patch.set_text(if on { "Following" } else { "Follow" });
                    patch.set_background(scion_core::BackgroundStyle {
                        color_rgba: if on { theme.surface_elevated } else { theme.accent },
                        corner_radius: theme.radius_pill,
                        border_width: if on { 1.0 } else { 0.0 },
                        border_rgba: theme.hairline,
                    });
                    patch.set_text_color(if on { theme.ink } else { theme.accent_ink });
                })
                .on_tap(move || following.update(|f| *f = !*f));
        })
        .align_items(Align::Center)
        .gap(theme.m)
        .padding(Insets::symmetric(0.0, theme.xs))
        .width(Dimension::Percent(100.0));
        if !profile.bio.is_empty() {
            cx.text(profile.bio.clone())
                .text_style(TextStyle::body(theme))
                .padding(Insets::symmetric(0.0, theme.xs));
        }
        hairline(cx, theme);
        cx.hstack(|cx| {
            for (label, value) in profile.stats.clone() {
                cx.vstack(move |cx| {
                    cx.text(compact_count(value))
                        .text_style(TextStyle::title(theme).tabular());
                    cx.text(label).text_style(TextStyle::caption(theme));
                })
                .a11y_label(grouped(value))
                .align_items(Align::Center)
                .gap(2.0)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
            }
        })
        .width(Dimension::Percent(100.0));
    })
    .tag("profile-header")
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}

/// A post composer: avatar, a pill prompt field, a photo button, and a Post button that only
/// fires (and clears the field) when there is text.
pub fn composer_bar<'a>(
    cx: &'a mut UiContext<'_>,
    binding: Signal<String>,
    initials: impl Into<String>,
    theme: Theme,
    on_post: impl Fn(String) + 'static,
) -> NodeBuilder<'a> {
    let initials = initials.into();
    cx.vstack(move |cx| {
        cx.hstack(|cx| {
            avatar(cx, initials, 40.0, theme);
            cx.text_input(binding)
                .a11y_label("Write a post")
                .placeholder("What\u{2019}s on your mind?")
                .placeholder_color(theme.ink_secondary)
                .font_size(theme.body)
                .text_color(theme.ink)
                .background(theme.chip_bg)
                .corner_radius(theme.radius_pill)
                .min_height(theme.min_hit)
                .padding(Insets::symmetric(0.0, theme.m))
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
        })
        .align_items(Align::Center)
        .gap(theme.m)
        .width(Dimension::Percent(100.0));
        cx.hstack(move |cx| {
            icon_button(cx, "photo.on.rectangle", "Add photo", theme.success, theme).on_tap(|| {});
            icon_button(cx, "face.smiling", "Add feeling", theme.warning, theme).on_tap(|| {});
            cx.view(|_| {}).flex_grow(1.0);
            cx.button("Post")
                .a11y_label("Post")
                .font_size(theme.body)
                .font_weight(700)
                .text_color(theme.accent_ink)
                .background(theme.accent)
                .corner_radius(theme.radius_pill)
                .min_height(theme.min_hit)
                .min_width(Dimension::Px(72.0))
                .padding(Insets::symmetric(theme.s, theme.l))
                .spring(SpringSpec::snappy())
                .haptic(HapticStyle::Medium)
                .reactive(move |patch| {
                    patch.set_opacity(if binding.get().trim().is_empty() { 0.5 } else { 1.0 });
                })
                .on_tap(move || {
                    let text = binding.get_untracked();
                    if !text.trim().is_empty() {
                        on_post(text);
                        binding.set(String::new());
                    }
                });
        })
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0));
    })
    .tag("composer-bar")
    .gap(theme.s)
    .padding(Insets::all(theme.m))
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .corner_radius(theme.radius_card)
    .width(Dimension::Percent(100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_cuts_on_word_boundary() {
        let long = "word ".repeat(60);
        let p = preview(&long);
        assert!(p.chars().count() <= POST_PREVIEW_CHARS + 1);
        assert!(p.ends_with('\u{2026}'));
        assert_eq!(preview("short"), "short");
    }

    #[test]
    fn branch_len_counts_replies() {
        let c = Comment::new("A", "A", "x", "1m").with_replies(vec![
            Comment::new("B", "B", "y", "1m")
                .with_replies(vec![Comment::new("C", "C", "z", "1m")]),
            Comment::new("D", "D", "w", "1m"),
        ]);
        assert_eq!(c.branch_len(), 4);
    }
}
