//! Rows that give way by themselves.
//!
//! A row stays as it was written as long as every word in it has room for itself, which is nearly always. Where a word would
//! be broken, the row changes in two steps, and takes the second only if the first is not enough:
//!
//! 1. Nothing in it is pressed narrower than its longest word. It is still one line: a long text beside a button takes two
//!    lines, and the button keeps its title.
//! 2. It wraps, as with `.flex_wrap(true)`.
//!
//! The innermost row that puts words beside words goes first, because what is around it then stays where it is. A symbol
//! beside its label is parted from it only when no row further out can help.
//!
//! What a row became depends on the tree and the window and not on what was shown before: [`LayoutEngine::release`] forgets it
//! as soon as something in the row changes.

use std::collections::BTreeSet;
use std::collections::hash_map::Entry;
use std::iter::successors;

use scion_core::{Dimension, LayoutStyle, NodeId, Runtime, ScrollAxis, UiNode, Viewport, WidgetKind};

use crate::engine::LayoutEngine;
use crate::measure::TextMeasurer;
use crate::style::is_row;
use crate::words::{breaks_nowhere, ends_a_line, is_value};

/// What rounding may take from a width without a word noticing.
const SLACK: f32 = 0.1;

/// No typeface of a phone has a character wider than this many font sizes, on average over a word.
const WIDEST_CHARACTER: f32 = 1.25;

/// How far a row has given way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Given {
    /// It wraps. Before that, its children only keep their words.
    pub lines: bool,
    /// Its width after the pass that decided.
    width: Option<f32>,
}

/// A text that has less room than its longest word: the text, and the room.
pub(crate) type Pressed = (NodeId, f32);

/// The widest place `node` could get if it stood alone in every row above it. What is wider than that has to break.
///
/// `available` is the width the root was given. Computed from the styles alone, because it is asked while the layout is under way.
pub(crate) fn most_room(runtime: &Runtime, node: &UiNode, viewport: &Viewport, available: Option<f32>) -> f32 {
    let Some(above) = node.parent.and_then(|id| runtime.get_node(id)) else { return available.unwrap_or(f32::INFINITY) };
    let layout = above.resolved_layout(viewport);
    if matches!(above.kind, WidgetKind::ScrollView | WidgetKind::LazyList) && layout.scroll_axis != ScrollAxis::Vertical {
        return f32::INFINITY;
    }
    let mut room = most_room(runtime, above, viewport, available) - layout.margin.left - layout.margin.right;
    for limit in [layout.width, layout.max_width] {
        room = match limit {
            Dimension::Auto => room,
            Dimension::Px(width) => room.min(width),
            Dimension::Percent(part) => room.min(room * part / 100.0),
        };
    }
    room -= layout.padding.left + layout.padding.right;
    if above.kind == WidgetKind::Screen && !layout.ignore_safe_area {
        room -= viewport.safe_insets.left + viewport.safe_insets.right;
    }
    room.max(0.0)
}

/// Whether a word of `node`, a text or a button, breaks in a line of `room` points, and would not in one of `most()`, which is the
/// longest it could get. A word that is short enough for any typeface is not measured, so at the usual size of the type next to
/// nothing is.
pub(crate) fn breaks_a_word(
    measurer: &mut dyn TextMeasurer,
    node: &UiNode,
    size: f32,
    traits: crate::TextTraits,
    room: f32,
    may_give_way: impl FnOnce() -> bool,
    most: impl FnOnce() -> f32,
) -> Fits {
    let text = node.text.as_deref().unwrap_or("");
    // A name with one line says itself that it may be cut, and is still that name. An amount without its end is another one.
    if traits.max_lines == 1 && !is_value(text) {
        return Fits::NotAsked;
    }
    let one_line = crate::TextTraits { max_lines: 1, rich: false, ..traits };
    let widest = WIDEST_CHARACTER + traits.letter_spacing.max(0.0);
    let is_long = |word: &str, size: f32| word.len() as f32 * widest * size > room && word.chars().count() as f32 * widest * size > room;
    let mut may_give_way = Some((may_give_way, most));
    let mut asked = None;
    let mut breaks = |text: &str, size: f32, weight: u16| {
        text.split(ends_a_line).filter(|word| is_long(word, size) && breaks_nowhere(word)).any(|word| {
            if let Some((may_give_way, most)) = may_give_way.take() {
                asked = Some(may_give_way().then(most));
            }
            let Some(Some(most)) = asked else { return false };
            let (width, _) = measurer.measure_with_traits(word, size, weight, one_line, None);
            width > room + SLACK && width <= most + SLACK
        })
    };
    let weight = node.text_style.weight;
    let broken = if traits.rich {
        crate::rich::decode(text).iter().any(|span| breaks(&span.text, size * span.effective_scale(), span.weight.unwrap_or(weight)))
    } else {
        breaks(text, size, weight)
    };
    match (asked, broken) {
        (Some(None), _) => Fits::NotAsked,
        (_, true) => Fits::No,
        (_, false) => Fits::Yes,
    }
}

/// What [`breaks_a_word`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fits {
    Yes,
    No,
    /// Nothing could be done about it.
    NotAsked,
}

/// The rows that could give `text` more room, the one to try first in front.
pub(crate) fn rows_over(runtime: &Runtime, text: NodeId, viewport: &Viewport) -> Vec<NodeId> {
    let (mut beside_words, mut beside_others) = (Vec::new(), Vec::new());
    let mut child = text;
    while let Some(node) = parent_of(runtime, child) {
        // What scrolls, and a screen, has the room it has. Panes beside each other are not a row of words.
        if matches!(node.kind, WidgetKind::Screen | WidgetKind::ScrollView | WidgetKind::LazyList) {
            break;
        }
        let layout = node.resolved_layout(viewport);
        let is_row = is_row(Some(layout.container), viewport);
        if has_fixed_height(&layout, is_row) {
            // A second line would lie on what is below.
            beside_words.clear();
            beside_others.clear();
        } else if is_row && !layout.flex_wrap && !layout.never_wraps {
            let mut others = node.children.iter().filter(|&&id| id != child).filter_map(|&id| runtime.get_node(id)).peekable();
            if others.peek().is_some() {
                let words = others.any(|other| holds_words(runtime, other, viewport));
                if words { &mut beside_words } else { &mut beside_others }.push(node.id);
            }
        }
        child = node.id;
    }
    beside_words.append(&mut beside_others);
    beside_words
}

fn parent_of(runtime: &Runtime, id: NodeId) -> Option<&UiNode> {
    runtime.get_node(runtime.get_node(id)?.parent?)
}

/// Whether the app gave this a height. A percentage is one for a row, and for a column it is the page.
fn has_fixed_height(layout: &LayoutStyle, is_row: bool) -> bool {
    let fixed = |height: Dimension| match height {
        Dimension::Auto => false,
        Dimension::Px(_) => true,
        Dimension::Percent(_) => is_row,
    };
    fixed(layout.height) || fixed(layout.max_height) || layout.aspect_ratio.is_some()
}

fn holds_words(runtime: &Runtime, node: &UiNode, viewport: &Viewport) -> bool {
    if node.is_overlay || node.resolved_visibility(viewport).hidden {
        return false;
    }
    let is_words = matches!(node.kind, WidgetKind::Text | WidgetKind::Button | WidgetKind::TextInput | WidgetKind::RichTextInput);
    is_words || node.children.iter().filter_map(|&id| runtime.get_node(id)).any(|child| holds_words(runtime, child, viewport))
}

impl LayoutEngine {
    /// Forgets how far the rows gave way in which something `changed`, and every row if the `window` did.
    ///
    /// Rows in each other decide together, so they are forgotten together. A row that only got another width because of what
    /// happened around it is found after the pass, by [`Self::other_room`].
    pub(crate) fn release(&mut self, runtime: &Runtime, viewport: &Viewport, changed: &[NodeId], window: bool) {
        if window || !changed.is_empty() {
            for text in std::mem::take(&mut self.let_break).into_keys() {
                self.ask_again(text);
            }
        }
        if self.rows.is_empty() {
            return;
        }
        let outermost = |id: NodeId| {
            let up = successors(Some(id), |&id| runtime.get_node(id).and_then(|node| node.parent));
            up.filter(|id| self.rows.contains_key(id)).last()
        };
        let stale: BTreeSet<NodeId> = if window { BTreeSet::new() } else { changed.iter().filter_map(|&id| outermost(id)).collect() };
        let is_stale = |&row: &NodeId| window || outermost(row).is_some_and(|row| stale.contains(&row));
        let freed: Vec<NodeId> = self.rows.keys().copied().filter(is_stale).collect();
        for row in &freed {
            self.rows.remove(row);
        }
        for row in freed {
            self.restyle_row(runtime, viewport, row);
        }
    }

    /// Lets the rows over `pressed` texts give way by one step, and says whether any did.
    pub(crate) fn give_way(&mut self, runtime: &Runtime, viewport: &Viewport, pressed: &[Pressed]) -> bool {
        let mut stepped: BTreeSet<NodeId> = self.rows.iter().filter(|(_, given)| !given.lines).map(|(&row, _)| row).collect();
        stepped.retain(|&row| self.is_too_narrow(runtime, row));
        for row in &stepped {
            if let Some(given) = self.rows.get_mut(row) {
                given.lines = true;
            }
        }
        stepped.extend(self.make_room_for_neighbours(runtime, viewport));
        let mut let_break = false;
        for (text, breaks) in self.nested.clone() {
            // A word that has to break anyway does not push its neighbour out for it.
            if breaks && !self.let_break.contains_key(&text) && rows_over(runtime, text, viewport).iter().any(|&row| self.is_too_narrow(runtime, row)) {
                self.let_break.insert(text, ());
                self.ask_again(text);
                let_break = true;
            }
        }
        for &(text, room) in pressed {
            // It was laid out more than once, and the last time it had room.
            if self.width_of(text).is_none_or(|width| width > room + SLACK) {
                continue;
            }
            for row in rows_over(runtime, text, viewport) {
                if stepped.contains(&row) {
                    break;
                }
                if let Entry::Vacant(untouched) = self.rows.entry(row) {
                    untouched.insert(Given::default());
                    stepped.insert(row);
                    break;
                }
            }
        }
        for &row in &stepped {
            self.restyle_row(runtime, viewport, row);
        }
        let_break || !stepped.is_empty()
    }

    /// Words that a wrapping row keeps can push out what stands beside that row, in a row around it. That one wraps then.
    fn make_room_for_neighbours(&mut self, runtime: &Runtime, viewport: &Viewport) -> Vec<NodeId> {
        let kept: Vec<NodeId> = self.nested.iter().filter(|(_, breaks)| !**breaks).map(|(&text, _)| text).collect();
        let mut wrapped = Vec::new();
        for text in kept {
            let narrow = rows_over(runtime, text, viewport).into_iter().find(|&row| self.is_too_narrow(runtime, row));
            if let Some(row) = narrow
                && !self.rows.get(&row).is_some_and(|given| given.lines)
            {
                self.rows.insert(row, Given { lines: true, width: None });
                wrapped.push(row);
            }
        }
        wrapped
    }

    /// Whether a row that was decided in an earlier pass has another width now. Remembers the widths of all.
    pub(crate) fn other_room(&mut self) -> bool {
        let widths: Vec<(NodeId, f32)> = self.rows.keys().filter_map(|&row| Some((row, self.width_of(row)?))).collect();
        let mut other = false;
        for (row, width) in widths {
            if let Some(given) = self.rows.get_mut(&row) {
                other |= given.width.replace(width).is_some_and(|last| (last - width).abs() > SLACK);
            }
        }
        other
    }

    fn width_of(&self, id: NodeId) -> Option<f32> {
        Some(self.taffy_layout(id)?.size.width)
    }

    /// Whether the words of `row` need more than the row has: a child reaches out of it, or it out of what it is in. With one
    /// child that has a width there is nothing to put below the other.
    fn is_too_narrow(&self, runtime: &Runtime, row: NodeId) -> bool {
        let Some(node) = runtime.get_node(row) else { return false };
        if node.children.iter().filter(|&&child| self.width_of(child).is_some_and(|width| width > SLACK)).nth(1).is_none() {
            return false;
        }
        let reaches_out = |child: NodeId, parent: NodeId| {
            let (Some(child), Some(parent)) = (self.taffy_layout(child), self.taffy_layout(parent)) else { return false };
            child.location.x < parent.padding.left - SLACK
                || child.location.x + child.size.width > parent.size.width - parent.padding.right + SLACK
        };
        node.children.iter().any(|&child| reaches_out(child, row))
            || successors(Some(node), |node| parent_of(runtime, node.id))
                .take_while(|node| !matches!(node.kind, WidgetKind::Screen | WidgetKind::ScrollView | WidgetKind::LazyList))
                .any(|node| node.parent.is_some_and(|parent| reaches_out(node.id, parent)))
    }
}
