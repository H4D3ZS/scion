//! Social & community kit (Instagram / Threads / Facebook grade): [`story_rail`],
//! [`post_card`], [`media_collage`], [`comment_thread`], [`reaction_pill_bar`],
//! [`profile_header`], and [`composer_bar`].
//!
//! Motion is built in: unviewed stories wear a native gradient ring, likes burst with a haptic
//! and a rolling count, bookmarks pop, and counts roll like an odometer.

use std::cell::Cell;
use std::rc::Rc;

use scion_core::{
    A11yRole, Align, Dimension, Gradient, HapticStyle, Insets, Justify, NodeBuilder, NodeId, ScrollAxis,
    Signal, UiContext,
};

use super::{compact_count, grouped, hairline, icon_button, ink_on};
use crate::components::{ButtonVariant, avatar, button};
use crate::hero::{self, Heroic};
use crate::rich;
use crate::fit::{Fit, card_inset};
use crate::icon::{Icon, chevron_back, chevron_forward};
use crate::motion::{self, Kinetic, animated_counter, like_burst};
use crate::theme::{Elevated, Elevation, Theme};
use crate::typography::{TextStyle, Typography};

/// One story in a [`story_rail`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryItem {
    /// Display name under the avatar.
    pub name: String,
    /// Avatar initials.
    pub initials: String,
    /// Whether the viewer has already seen it (quiet hairline ring instead of the gradient).
    pub seen: bool,
    /// Whether this is the viewer's own "Your story" slot (shows a `+` add badge).
    pub own: bool,
}

impl StoryItem {
    /// An unseen story.
    pub fn new(name: impl Into<String>, initials: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            initials: initials.into(),
            seen: false,
            own: false,
        }
    }

    /// The viewer's own "Your story" slot with a `+` badge.
    pub fn own(initials: impl Into<String>) -> Self {
        Self {
            name: "Your story".into(),
            initials: initials.into(),
            seen: true,
            own: true,
        }
    }

    /// Marks the story as seen.
    #[must_use]
    pub fn seen(mut self) -> Self {
        self.seen = true;
        self
    }
}

/// Diameter of a story ring.
pub const STORY_RING: f32 = 72.0;

/// A horizontal rail of story avatars. Unviewed stories wear a vivid native gradient ring
/// (`accent` → `accent_alt`), seen ones a quiet hairline, and the viewer's own slot carries a
/// `+` badge. Items cascade in on mount. `on_open(i)` fires on tap.
pub fn story_rail<'a>(
    cx: &'a mut UiContext<'_>,
    stories: &[StoryItem],
    theme: Theme,
    on_open: impl Fn(usize) + Clone + 'static,
) -> NodeBuilder<'a> {
    let stories = stories.to_vec();
    // The rail scrolls, so a story is as wide as its name needs, up to twice the ring.
    let fit = Fit::of(cx.viewport());
    let longest = stories.iter().map(|s| fit.word(&s.name, TextStyle::caption(theme))).fold(0.0, f32::max);
    let name_room = longest.clamp(STORY_RING + 6.0, 2.0 * STORY_RING);
    cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
        for (i, story) in stories.into_iter().enumerate() {
            let open = on_open.clone();
            let a11y = match (story.own, story.seen) {
                (true, _) => "Add to your story".to_string(),
                (false, true) => format!("Story from {}, seen", story.name),
                (false, false) => format!("Story from {}", story.name),
            };
            let gradient = !story.seen;
            let own = story.own;
            cx.vstack(move |cx| {
                cx.zstack(move |cx| {
                    let ring = cx
                        .vstack(move |cx| {
                            cx.vstack(move |cx| {
                                avatar(cx, story.initials, STORY_RING - 14.0, theme);
                            })
                            .justify_content(Justify::Center)
                            .align_items(Align::Center)
                            .width(Dimension::Px(STORY_RING - 6.0))
                            .height(Dimension::Px(STORY_RING - 6.0))
                            .corner_radius((STORY_RING - 6.0) / 2.0)
                            .background(theme.surface);
                        })
                        .justify_content(Justify::Center)
                        .align_items(Align::Center)
                        .width(Dimension::Px(STORY_RING))
                        .height(Dimension::Px(STORY_RING))
                        .corner_radius(STORY_RING / 2.0)
                        .background(if gradient { theme.accent } else { theme.hairline });
                    if gradient {
                        ring.gradient(Gradient::linear(45.0, [theme.accent, theme.accent_alt]));
                    }
                    if own {
                        cx.vstack(move |cx| {
                            cx.vstack(move |cx| {
                                Icon::system("plus", 12.0, theme.accent_ink).weight(800).mount(cx);
                            })
                            .justify_content(Justify::Center)
                            .align_items(Align::Center)
                            .width(Dimension::Px(24.0))
                            .height(Dimension::Px(24.0))
                            .corner_radius(12.0)
                            .background(theme.accent)
                            .border(2.5, theme.surface);
                        })
                        .justify_content(Justify::End)
                        .align_items(Align::End)
                        .width(Dimension::Percent(100.0))
                        .height(Dimension::Percent(100.0));
                    }
                })
                .width(Dimension::Px(STORY_RING))
                .height(Dimension::Px(STORY_RING));
                cx.text(story.name)
                    .text_style(TextStyle::caption(theme).color(if story.seen && !own {
                        theme.ink_secondary
                    } else {
                        theme.ink
                    }))
                    .max_width(name_room);
            })
            .a11y_label(a11y)
            .a11y_role(A11yRole::Button)
            .align_items(Align::Center)
            .gap(theme.xs)
            .width(Dimension::Px(name_room + 2.0))
            .flex_shrink(0.0)
            .interactive_press()
            .entrance(i, motion::DEFAULT_STAGGER_MS)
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

/// How a collage tile sizes itself.
#[derive(Clone, Copy)]
pub(crate) enum TileFit {
    /// Fixed aspect ratio (`width / height`), width from the row.
    Aspect(f32),
    /// Fills the remaining space of its parent (asymmetric layouts).
    Fill,
}

pub(crate) fn media_tile(
    cx: &mut UiContext<'_>,
    tile: MediaTile,
    fit: TileFit,
    overflow: usize,
    open: Option<(Lightbox, usize)>,
    theme: Theme,
) {
    let ink = ink_on(tile.tint);
    let label = match open {
        Some(_) => format!("{}, open photo", tile.description),
        None => tile.description.clone(),
    };
    let node = cx
        .zstack(move |cx| {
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
        .a11y_label(label)
        .a11y_role(if open.is_some() { A11yRole::Button } else { A11yRole::Image })
        .background(tile.tint)
        .corner_radius(theme.radius_card.min(10.0))
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
    let node = match open {
        Some((lightbox, index)) => node
            .hero(Lightbox::tile_key(index))
            .on_tap(move || lightbox.show(index)),
        None => node,
    };
    match fit {
        TileFit::Aspect(a) => {
            node.aspect_ratio(a);
        }
        TileFit::Fill => {
            node.min_height(Dimension::Px(0.0)).height(Dimension::Percent(100.0));
        }
    }
}

/// A smart media grid: 1 tile as a 4:3 hero, 2 side by side, 3 as an asymmetric tall-left /
/// stacked-right split, and 4+ as a 2x2 grid whose last tile carries a `+N` overflow badge.
pub fn media_collage<'a>(
    cx: &'a mut UiContext<'_>,
    tiles: &[MediaTile],
    theme: Theme,
) -> NodeBuilder<'a> {
    collage(cx, tiles, None, theme)
}

/// A [`media_collage`] whose tiles open `lightbox` with a hero morph. `first_index` is the index
/// of `tiles[0]` within the media set the lightbox was mounted with.
pub fn media_collage_with_lightbox<'a>(
    cx: &'a mut UiContext<'_>,
    tiles: &[MediaTile],
    lightbox: Lightbox,
    first_index: usize,
    theme: Theme,
) -> NodeBuilder<'a> {
    collage(cx, tiles, Some((lightbox, first_index)), theme)
}

fn collage<'a>(
    cx: &'a mut UiContext<'_>,
    tiles: &[MediaTile],
    open: Option<(Lightbox, usize)>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let tiles = tiles.to_vec();
    let gap = 2.0;
    let at = move |i: usize| open.map(|(lb, first)| (lb, first + i));
    cx.vstack(move |cx| {
        let n = tiles.len();
        let mut it = tiles.into_iter();
        match n {
            0 => {}
            1 => {
                if let Some(t) = it.next() {
                    media_tile(cx, t, TileFit::Aspect(4.0 / 3.0), 0, at(0), theme);
                }
            }
            2 => {
                // The row carries the aspect (two squares): an aspect on a flex-grown tile does not
                // drive its height, which collapsed tiles to their icon height.
                cx.hstack(move |cx| {
                    for (i, t) in it.enumerate() {
                        media_tile(cx, t, TileFit::Fill, 0, at(i), theme);
                    }
                })
                .gap(gap)
                .width(Dimension::Percent(100.0))
                .aspect_ratio(2.0);
            }
            3 => {
                let first = it.next();
                let rest: Vec<MediaTile> = it.collect();
                cx.hstack(move |cx| {
                    if let Some(t) = first {
                        cx.vstack(move |cx| media_tile(cx, t, TileFit::Fill, 0, at(0), theme))
                            .flex_grow(1.6)
                            .min_width(Dimension::Px(0.0))
                            .height(Dimension::Percent(100.0));
                    }
                    cx.vstack(move |cx| {
                        for (i, t) in rest.into_iter().enumerate() {
                            media_tile(cx, t, TileFit::Fill, 0, at(i + 1), theme);
                        }
                    })
                    .gap(gap)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .height(Dimension::Percent(100.0));
                })
                .gap(gap)
                .width(Dimension::Percent(100.0))
                .aspect_ratio(4.0 / 3.0);
            }
            _ => {
                let shown: Vec<MediaTile> = it.take(4).collect();
                let extra = n - 4;
                for row in 0..2 {
                    let pair: Vec<(usize, MediaTile)> =
                        shown.iter().cloned().enumerate().skip(row * 2).take(2).collect();
                    cx.hstack(move |cx| {
                        for (i, t) in pair {
                            let overflow = if i == 3 { extra } else { 0 };
                            media_tile(cx, t, TileFit::Fill, overflow, at(i), theme);
                        }
                    })
                    .gap(gap)
                    .width(Dimension::Percent(100.0))
                    .aspect_ratio(2.0);
                }
            }
        }
    })
    .tag("media-collage")
    .gap(gap)
    .width(Dimension::Percent(100.0))
}

/// Live state of a [`media_lightbox`]: whether it is open and which photo it shows. `Copy`, so
/// tap handlers capture it freely.
#[derive(Clone, Copy, Debug)]
pub struct Lightbox {
    open: Signal<bool>,
    index: Signal<usize>,
    count: usize,
}

impl Lightbox {
    /// Creates closed lightbox state for a media set of `count` photos.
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

    /// Hero key of collage tile `index`.
    #[must_use]
    pub fn tile_key(index: usize) -> String {
        format!("scion:media:{index}")
    }

    /// Hero key of lightbox page `index`.
    #[must_use]
    pub fn page_key(index: usize) -> String {
        format!("scion:lightbox:{index}")
    }

    /// Opens photo `index`, flying it in from its collage tile.
    pub fn show(self, index: usize) {
        let index = index.min(self.count.saturating_sub(1));
        self.index.set(index);
        self.open.set(true);
        hero::morph(&Self::tile_key(index), &Self::page_key(index));
    }

    /// Closes the lightbox, flying the current photo back into its tile.
    pub fn close(self) {
        let index = self.index.get();
        self.open.set(false);
        hero::morph(&Self::page_key(index), &Self::tile_key(index));
    }

    /// Steps to the previous / next photo (no hero; the pages cross-fade).
    pub fn step(self, delta: isize) {
        let n = self.count as isize;
        if n > 0 {
            self.index.update(|i| *i = (*i as isize + delta).rem_euclid(n) as usize);
        }
    }

    /// Whether the lightbox is showing.
    #[must_use]
    pub fn is_open(self) -> bool {
        self.open.get()
    }

    /// Index of the photo shown.
    #[must_use]
    pub fn index(self) -> usize {
        self.index.get()
    }
}

/// A full-screen photo lightbox over `tiles` (mount it at the root, next to other overlays).
/// Opening from a [`media_collage_with_lightbox`] tile morphs the tile into the photo; closing
/// (close button or backdrop tap) morphs it back.
pub fn media_lightbox<'a>(
    cx: &'a mut UiContext<'_>,
    lightbox: Lightbox,
    tiles: &[MediaTile],
    theme: Theme,
) -> NodeBuilder<'a> {
    let tiles = tiles.to_vec();
    let count = tiles.len();
    // Its own `.on_tap(..)` below closes it, so that the picture flies back.
    cx.overlay(lightbox.open, true, move |cx| {
        // Overlays are grid stacks; a full-size column centers the max-width viewer.
        cx.vstack(move |cx| {
            cx.vstack(move |cx| {
                cx.hstack(move |cx| {
                    cx.reactive_text(move || format!("{} of {count}", lightbox.index.get() + 1))
                        .text_style(TextStyle::label(theme).color(0xFFFF_FFFF).tabular())
                        .flex_grow(1.0);
                    icon_button(cx, "xmark", "Close photo", 0xFFFF_FFFF, theme)
                        .on_tap(move || lightbox.close());
                })
                .align_items(Align::Center)
                .width(Dimension::Percent(100.0));
                for (i, tile) in tiles.into_iter().enumerate() {
                    let ink = ink_on(tile.tint);
                    cx.vstack(move |cx| {
                        if let Some(symbol) = tile.symbol {
                            Icon::system(symbol, 96.0, (ink & 0xFFFF_FF00) | 0xB3).mount(cx);
                        }
                    })
                    .hero(Lightbox::page_key(i))
                    .a11y_label(tile.description)
                    .a11y_role(A11yRole::Image)
                    .justify_content(Justify::Center)
                    .align_items(Align::Center)
                    .background(tile.tint)
                    .corner_radius(theme.radius_card)
                    .width(Dimension::Percent(100.0))
                    .aspect_ratio(4.0 / 3.0)
                    .reactive(move |patch| patch.set_hidden(lightbox.index.get() != i));
                }
                if count > 1 {
                    cx.hstack(move |cx| {
                        icon_button(cx, chevron_back(cx.viewport()), "Previous photo", 0xFFFF_FFFF, theme)
                            .on_tap(move || lightbox.step(-1));
                        icon_button(cx, chevron_forward(cx.viewport()), "Next photo", 0xFFFF_FFFF, theme)
                            .on_tap(move || lightbox.step(1));
                    })
                    .justify_content(Justify::SpaceBetween)
                    .width(Dimension::Percent(100.0));
                }
            })
            .justify_content(Justify::Center)
            .gap(theme.m)
            .padding(Insets::all(theme.l))
            .width(Dimension::Percent(100.0))
            .max_width(Dimension::Px(720.0))
            .height(Dimension::Percent(100.0));
        })
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .a11y_label("Close photo")
    .background(0x0000_00EB)
    .width(Dimension::Percent(100.0))
    .min_width(Dimension::Px(0.0))
    .on_tap(move || lightbox.close())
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

/// A toggle icon (outline / filled pair) inside a 44pt target that pops when switched on.
fn pop_toggle(
    cx: &mut UiContext<'_>,
    off: &'static str,
    on: &'static str,
    on_tint: u32,
    state: Signal<bool>,
    a11y: &str,
    theme: Theme,
) {
    let icon_slot: Rc<Cell<Option<NodeId>>> = Rc::new(Cell::new(None));
    let slot = Rc::clone(&icon_slot);
    cx.vstack(move |cx| {
        let id = cx
            .zstack(move |cx| {
                Icon::system(off, 20.0, theme.ink_secondary)
                    .mount(cx)
                    .reactive(move |patch| patch.set_hidden(state.get()));
                Icon::system(on, 20.0, on_tint)
                    .mount(cx)
                    .reactive(move |patch| patch.set_hidden(!state.get()));
            })
            .id();
        slot.set(Some(id));
    })
    .a11y_label(a11y.to_string())
    .a11y_role(A11yRole::Button)
    .justify_content(Justify::Center)
    .align_items(Align::Center)
    .width(Dimension::Px(theme.min_hit))
    .height(Dimension::Px(theme.min_hit))
    .flex_shrink(0.0)
    .haptic(HapticStyle::Light)
    .on_tap(move || {
        let now = !state.get_untracked();
        state.set(now);
        if let (true, Some(id)) = (now, icon_slot.get()) {
            motion::pop(id, motion::LIKE_PEAK);
        }
    });
}

/// A feed post: author header with overflow menu, expandable body ("See more"), optional
/// [`media_collage`], a reaction summary ("Liked by … and N others · 48 comments"), and an
/// action bar with a [`like_burst`], comment, share, and a popping bookmark.
pub fn post_card<'a>(
    cx: &'a mut UiContext<'_>,
    post: &Post,
    liked: Signal<bool>,
    saved: Signal<bool>,
    theme: Theme,
) -> NodeBuilder<'a> {
    post_card_impl(cx, post, liked, saved, None, theme)
}

/// A [`post_card`] whose photos open `lightbox` with a hero morph; `first_index` is the index of
/// the post's first photo within the lightbox's media set.
pub fn post_card_with_lightbox<'a>(
    cx: &'a mut UiContext<'_>,
    post: &Post,
    liked: Signal<bool>,
    saved: Signal<bool>,
    lightbox: Lightbox,
    first_index: usize,
    theme: Theme,
) -> NodeBuilder<'a> {
    post_card_impl(cx, post, liked, saved, Some((lightbox, first_index)), theme)
}

fn post_card_impl<'a>(
    cx: &'a mut UiContext<'_>,
    post: &Post,
    liked: Signal<bool>,
    saved: Signal<bool>,
    lightbox: Option<(Lightbox, usize)>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let post = post.clone();
    let expanded = cx.component_state(false);
    let long = post.body.chars().count() > POST_PREVIEW_CHARS;
    let side = card_inset(cx.viewport(), theme);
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
        // #hashtags and @mentions are emphasized inline (one native text node). They are not
        // links here: a post card has no navigation handler to send them to.
        let accent = theme.info;
        rich::reactive_rich_text(
            cx,
            move || {
                let body = if expanded.get() { &full } else { &short };
                rich::linkify(body, accent)
                    .into_iter()
                    .map(|span| {
                        let raw = span.into_raw();
                        let emphasized = raw.link.is_some();
                        let span = rich::Span::new(raw.text);
                        if emphasized { span.color(accent).weight(600) } else { span }
                    })
                    .collect()
            },
            TextStyle::body(theme),
        )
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
                // Explicit (non-zero) insets opt out of the default 16pt button padding so the
                // link aligns flush with the post body.
                .padding(Insets::symmetric(2.0, 0.5))
                .reactive(move |patch| {
                    patch.set_text(if expanded.get() { "See less" } else { "See more" });
                })
                .on_tap(move || expanded.update(|e| *e = !*e));
        }

        if !post.media.is_empty() {
            collage(cx, &post.media, lightbox, theme);
        }

        // Reaction summary row.
        let likes = post.likes;
        let comments = post.comments;
        cx.hstack(move |cx| {
            cx.zstack(move |cx| {
                for (i, (symbol, fill)) in [("heart.fill", theme.danger), ("hand.thumbsup.fill", theme.info)]
                    .into_iter()
                    .enumerate()
                {
                    cx.hstack(move |cx| {
                        cx.vstack(move |cx| {
                            Icon::system(symbol, 10.0, ink_on(fill)).mount(cx);
                        })
                        .justify_content(Justify::Center)
                        .align_items(Align::Center)
                        .width(Dimension::Px(20.0))
                        .height(Dimension::Px(20.0))
                        .corner_radius(10.0)
                        .background(fill)
                        .border(1.5, theme.surface_elevated);
                    })
                    .padding(Insets { top: 0.0, bottom: 0.0, left: 14.0 * i as f32, right: 0.0 });
                }
            })
            .flex_shrink(0.0);
            animated_counter(
                cx,
                move || (likes + u64::from(liked.get())) as f64,
                |v| format!("{} likes", grouped(v as u64)),
                TextStyle::caption(theme).weight(600).color(theme.ink_muted),
            )
            .flex_grow(1.0);
            cx.text(format!("{} comments", compact_count(comments)))
                .text_style(TextStyle::caption(theme).tabular());
        })
        .flex_wrap(true)
        .tag("reaction-summary")
        .align_items(Align::Center)
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
        hairline(cx, theme);

        cx.hstack(move |cx| {
            like_burst(cx, liked, post.likes, theme);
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
                .interactive_press()
                .haptic(HapticStyle::Light)
                .on_tap(|| {});
            }
            cx.view(|_| {}).flex_grow(1.0);
            pop_toggle(cx, "bookmark", "bookmark.fill", theme.accent, saved, "Save post", theme);
        })
        .flex_wrap(true)
        .align_items(Align::Center)
        .gap(theme.m)
        .width(Dimension::Percent(100.0));
    })
    .tag("post-card")
    .gap(theme.m)
    .padding(Insets {
        top: theme.l,
        bottom: theme.xs,
        left: side,
        right: side,
    })
    .elevated(theme, Elevation::Card)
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
    let collapsed = cx.component_state(depth >= 1);
    let hearted = cx.component_state(false);
    let reply_count = comment.branch_len() - 1;
    let size = if depth == 0 { 36.0 } else { 28.0 };
    let replies = Rc::new(comment.replies.clone());
    let likes = comment.likes;
    cx.hstack(move |cx| {
        avatar(cx, comment.initials.clone(), size, theme);
        cx.vstack(move |cx| {
            let heart_label = format!("Like comment by {}", comment.author);
            cx.hstack(|cx| {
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
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
                cx.vstack(move |cx| {
                    pop_toggle(
                        cx,
                        "heart",
                        "heart.fill",
                        theme.danger,
                        hearted,
                        &heart_label,
                        theme,
                    );
                    if likes > 0 {
                        animated_counter(
                            cx,
                            move || (likes + u64::from(hearted.get())) as f64,
                            |v| compact_count(v as u64),
                            TextStyle::caption(theme),
                        );
                    }
                })
                .align_items(Align::Center)
                .flex_shrink(0.0);
            })
            .align_items(Align::Start)
            .gap(theme.xs)
            .width(Dimension::Percent(100.0));
            cx.hstack(|cx| {
                cx.text(comment.time.clone())
                    .text_style(TextStyle::caption(theme).tabular());
                cx.button("Reply")
                    .a11y_label(format!("Reply to {}", comment.author))
                    .font_size(theme.caption)
                    .font_weight(700)
                    .text_color(theme.ink_secondary)
                    .background(theme.transparent)
                    .min_height(theme.min_hit)
                    .min_width(Dimension::Px(theme.min_hit))
                    .padding(Insets::symmetric(0.0, theme.xs))
                    .on_tap(|| {});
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

/// A nested comment thread: speech-bubble comments with popping heart toggles and rolling like
/// counts, Reply actions, timestamps, and collapsible reply branches ("View 3 replies").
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

/// A wrap of reaction pills (`(symbol, label, count)`); the selected pill rings in the accent
/// and its count rolls.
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
                animated_counter(
                    cx,
                    move || (count + u64::from(selected.get() == Some(i))) as f64,
                    |v| compact_count(v as u64),
                    TextStyle::label(theme).color(theme.ink),
                );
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
            .interactive_press()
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

/// Height of a [`profile_cover`] banner.
pub const PROFILE_COVER_HEIGHT: f32 = 168.0;

/// A profile cover banner (cover color washing into the theme's `accent_alt`). Pass it as the
/// `header` of [`crate::motion::parallax_scroll_header`] for a stretchy parallax cover.
pub fn profile_cover<'a>(cx: &'a mut UiContext<'_>, profile: &Profile, theme: Theme) -> NodeBuilder<'a> {
    cx.view(|_| {})
        .a11y_label(format!("{} cover image", profile.name))
        .a11y_role(A11yRole::Image)
        .background(profile.cover)
        .gradient(Gradient::linear(35.0, [profile.cover, theme.accent_alt]))
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0))
}

/// A profile header: an overlapping bordered avatar, name, handle, bio, a strip of compact
/// metric cards with rolling counts, and Follow / Message actions. Set `with_cover` to draw the
/// cover banner inline; leave it off when the cover is the header of a parallax scroll.
pub fn profile_header<'a>(
    cx: &'a mut UiContext<'_>,
    profile: &Profile,
    following: Signal<bool>,
    with_cover: bool,
    theme: Theme,
) -> NodeBuilder<'a> {
    let profile = profile.clone();
    cx.vstack(move |cx| {
        cx.zstack(|cx| {
            if with_cover {
                cx.vstack(|cx| {
                    profile_cover(cx, &profile, theme);
                })
                .corner_radius(theme.radius_card)
                .width(Dimension::Percent(100.0))
                .height(Dimension::Px(128.0));
            }
            cx.vstack(|cx| {
                cx.vstack(|cx| {
                    avatar(cx, profile.initials.clone(), 88.0, theme);
                })
                .padding(Insets::all(4.0))
                .background(theme.surface)
                .corner_radius(48.0);
            })
            .padding(Insets {
                top: if with_cover { 84.0 } else { 0.0 },
                bottom: 0.0,
                left: theme.l,
                right: 0.0,
            })
            .align_items(Align::Start)
            .width(Dimension::Percent(100.0));
        })
        .width(Dimension::Percent(100.0));
        cx.vstack(|cx| {
            cx.text(profile.name.clone()).text_style(TextStyle::headline(theme));
            cx.text(format!("@{}", profile.handle)).text_style(TextStyle::label(theme));
        })
        .gap(2.0)
        .padding(Insets::symmetric(0.0, theme.xs))
        .width(Dimension::Percent(100.0));
        if !profile.bio.is_empty() {
            cx.text(profile.bio.clone())
                .text_style(TextStyle::body(theme))
                .padding(Insets::symmetric(0.0, theme.xs));
        }
        cx.hstack(|cx| {
            for (label, value) in profile.stats.clone() {
                let a11y = format!("{} {label}", grouped(value));
                cx.vstack(move |cx| {
                    animated_counter(
                        cx,
                        move || value as f64,
                        |v| compact_count(v as u64),
                        TextStyle::title(theme),
                    );
                    cx.text(label).text_style(TextStyle::caption(theme));
                })
                .a11y_label(a11y)
                .align_items(Align::Center)
                .gap(2.0)
                .padding(Insets::symmetric(theme.s, theme.xs))
                .background(theme.surface_elevated)
                .border(theme.hairline_width, theme.hairline)
                .corner_radius(theme.radius_card.min(14.0))
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
            }
        })
        .tag("profile-stats")
        .flex_wrap(true)
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
        cx.hstack(move |cx| {
            button(cx, "Follow", ButtonVariant::Primary, theme)
                .a11y_label("Follow")
                .width(Dimension::Auto)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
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
            button(cx, "Message", ButtonVariant::Secondary, theme)
                .width(Dimension::Auto)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
                .on_tap(|| {});
        })
        .flex_wrap(true)
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
    })
    .tag("profile-header")
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}

/// A composer trigger: avatar, a "What's on your mind?" pill that opens the full composer
/// (`on_open`), and photo / video / feeling shortcuts.
pub fn composer_bar<'a>(
    cx: &'a mut UiContext<'_>,
    initials: impl Into<String>,
    theme: Theme,
    on_open: impl Fn() + Clone + 'static,
) -> NodeBuilder<'a> {
    let initials = initials.into();
    cx.vstack(move |cx| {
        let open = on_open.clone();
        cx.hstack(move |cx| {
            avatar(cx, initials, 40.0, theme);
            cx.hstack(|cx| {
                cx.text("What\u{2019}s on your mind?")
                    .text_style(TextStyle::body(theme).color(theme.ink_secondary));
            })
            .a11y_label("Create a post")
            .a11y_role(A11yRole::Button)
            .align_items(Align::Center)
            .min_height(theme.min_hit)
            .padding(Insets::symmetric(0.0, theme.l))
            .background(theme.chip_bg)
            .corner_radius(theme.radius_pill)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0))
            .interactive_press()
            .haptic(HapticStyle::Light)
            .on_tap(open);
        })
        .align_items(Align::Center)
        .gap(theme.m)
        .width(Dimension::Percent(100.0));
        hairline(cx, theme);
        cx.hstack(move |cx| {
            for (symbol, label, tint) in [
                ("photo.on.rectangle", "Photo", theme.success),
                ("video.fill", "Video", theme.danger),
                ("face.smiling", "Feeling", theme.warning),
            ] {
                let open = on_open.clone();
                cx.hstack(move |cx| {
                    Icon::system(symbol, 18.0, tint).mount(cx);
                    cx.text(label).text_style(TextStyle::label(theme));
                })
                .a11y_label(format!("Add {}", label.to_lowercase()))
                .a11y_role(A11yRole::Button)
                .justify_content(Justify::Center)
                .align_items(Align::Center)
                .gap(6.0)
                .min_height(theme.min_hit)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
                .interactive_press()
                .haptic(HapticStyle::Light)
                .on_tap(open);
            }
        })
        .flex_wrap(true)
        .gap(theme.xs)
        .width(Dimension::Percent(100.0));
    })
    .tag("composer-bar")
    .gap(theme.s)
    .padding(Insets::all(theme.m))
    .elevated(theme, Elevation::Card)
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
