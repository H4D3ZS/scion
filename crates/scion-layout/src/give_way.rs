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
//! What a row became depends on the tree and the window and on nothing that was shown before. So whenever something changed that
//! could move a width, every row starts again as it was written ([`LayoutEngine::start_again`]), and what to do is read off the
//! finished layout, never off what happened to be measured on the way: that hangs on what was in a cache.

use std::collections::BTreeSet;
use std::collections::hash_map::Entry;
use std::iter::successors;

use scion_core::{ContainerKind, Dimension, LayoutStyle, NodeId, Runtime, ScrollAxis, UiNode, Viewport, WidgetKind};

use crate::engine::{FastMap, LayoutEngine, longest_word};
use crate::measure::TextMeasurer;
use crate::style::{KeepsWords, above, is_row, keeps_words};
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
}

/// What a text answered its narrowest width from. When any of it is another, the answer is out of date.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Asked {
    pub keeps: KeepsWords,
    /// [`most_room`] of it.
    pub most: f32,
}

/// The size of a text in a line of so many points, by their bits, or of any length.
#[derive(Clone, Copy, Debug)]
struct SizeAt {
    width: Option<u32>,
    size: (f32, f32),
}

/// What was measured of a text. All of it hangs on the text and its type alone, so it holds until one of them changes.
#[derive(Debug, Default)]
pub(crate) struct Measured {
    /// A width in which every word is known to be whole.
    pub whole_in: Option<f32>,
    /// The width of [`longest_word`].
    pub longest: Option<f32>,
    /// The widths of its words, by their place in the text. `NAN` is not measured yet.
    words: Vec<f32>,
    /// Its size at the widths it was last asked for.
    sizes: [Option<SizeAt>; 6],
    next: usize,
}

impl Measured {
    /// The size at `width`, asked of `measure` only if it is not known. Rows in rows ask for the same few widths again and again.
    pub fn size(&mut self, width: Option<f32>, measure: impl FnOnce() -> (f32, f32)) -> (f32, f32) {
        let key = width.map(f32::to_bits);
        if let Some(known) = self.sizes.iter().flatten().find(|known| known.width == key) {
            return known.size;
        }
        let size = measure();
        self.sizes[self.next] = Some(SizeAt { width: key, size });
        self.next = (self.next + 1) % self.sizes.len();
        size
    }
}

/// A text as it stands in the finished layout.
struct Placed {
    id: NodeId,
    /// The width it got, without its padding.
    room: f32,
    padding: f32,
}

/// The widest place `node` could get if it stood alone in every row above it. What is wider than that has to break.
///
/// `available` is the width the root was given. Computed from the styles alone, because it is asked while the layout is under way.
pub(crate) fn most_room(runtime: &Runtime, node: &UiNode, viewport: &Viewport, available: Option<f32>) -> f32 {
    let Some(above) = above(runtime, node) else { return available.unwrap_or(f32::INFINITY) };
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
    // It lies over the edges of what it is shown in as well.
    if node.is_overlay {
        return room.max(0.0);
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
#[allow(clippy::too_many_arguments, reason = "the text, its type and its place, and two questions that are asked only if needed")]
fn breaks_a_word(
    measurer: &mut dyn TextMeasurer,
    known: &mut Measured,
    node: &UiNode,
    size: f32,
    traits: crate::TextTraits,
    room: f32,
    may_give_way: impl FnOnce() -> bool,
    most: impl FnOnce() -> f32,
) -> bool {
    let text = node.text.as_deref().unwrap_or("");
    // A name with one line says itself that it may be cut, and is still that name. An amount without its end is another one.
    if traits.max_lines == 1 && !is_value(text) {
        return false;
    }
    let one_line = crate::TextTraits { max_lines: 1, rich: false, ..traits };
    let widest = WIDEST_CHARACTER + traits.letter_spacing.max(0.0);
    let is_long = |word: &str, size: f32| word.len() as f32 * widest * size > room && word.chars().count() as f32 * widest * size > room;
    let mut may_give_way = Some((may_give_way, most));
    // How wide its place could be, once that was asked. Nothing: no row can help it.
    let mut most = None;
    let (mut place, mut whole) = (0, true);
    let mut breaks = |text: &str, size: f32, weight: u16| {
        for word in text.split(ends_a_line) {
            place += 1;
            if !is_long(word, size) || !breaks_nowhere(word) {
                continue;
            }
            if let Some((may_give_way, widest)) = may_give_way.take() {
                most = may_give_way().then(widest);
            }
            let Some(most) = most else {
                whole = false;
                return false;
            };
            if known.words.len() < place {
                known.words.resize(place, f32::NAN);
            }
            let width = &mut known.words[place - 1];
            if width.is_nan() {
                *width = measurer.measure_with_traits(word, size, weight, one_line, None).0;
            }
            if *width > room + SLACK {
                whole = false;
                if *width <= most + SLACK {
                    return true;
                }
            }
        }
        false
    };
    let weight = node.text_style.weight;
    let broken = if traits.rich {
        crate::rich::decode(text).iter().any(|span| breaks(&span.text, size * span.effective_scale(), span.weight.unwrap_or(weight)))
    } else {
        breaks(text, size, weight)
    };
    // Not of one that is wider than any place here: in a wider window it could be whole.
    if whole {
        known.whole_in = Some(room);
    }
    broken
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
    above(runtime, runtime.get_node(id)?)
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

/// Whether two windows differ in nothing that a width comes from. The keyboard makes a window lower, and no narrower.
pub(crate) fn is_as_wide(was: &Viewport, now: &Viewport) -> bool {
    let mut was = *was;
    (was.height, was.keyboard_height, was.dark_mode) = (now.height, now.keyboard_height, now.dark_mode);
    (was.safe_insets.top, was.safe_insets.bottom) = (now.safe_insets.top, now.safe_insets.bottom);
    was == *now
}

/// Whether nothing but columns, and stacks with a width of their own, is around `text`: then it takes no room from a row. A
/// counter that ticks at the top of a page is one of these.
pub(crate) fn stands_apart(runtime: &Runtime, text: &UiNode, viewport: &Viewport) -> bool {
    successors(parent_of(runtime, text.id), |node| parent_of(runtime, node.id)).all(|node| {
        let layout = node.resolved_layout(viewport);
        let is_column = match layout.container {
            ContainerKind::VStack | ContainerKind::Box => true,
            ContainerKind::ZStack => layout.width != Dimension::Auto,
            _ => false,
        };
        let scrolls_across = matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList) && layout.scroll_axis != ScrollAxis::Vertical;
        let has_columns = crate::traits::GridColumns::parse(node.tag.as_deref()).is_some();
        is_column && !scrolls_across && !has_columns
    })
}

/// Whether two styles differ only in what lies above and below.
pub(crate) fn is_as_wide_a_style(was: &taffy::Style, now: &taffy::Style) -> bool {
    let mut was = was.clone();
    (was.padding.top, was.padding.bottom) = (now.padding.top, now.padding.bottom);
    (was.margin.top, was.margin.bottom) = (now.margin.top, now.margin.bottom);
    was == *now
}

impl LayoutEngine {
    /// Whether any row is not as it was written.
    pub(crate) fn has_given_way(&self) -> bool {
        !self.rows.is_empty() || !self.let_break.is_empty()
    }

    /// Puts every row back as it was written.
    pub(crate) fn start_again(&mut self, runtime: &Runtime, viewport: &Viewport) {
        for text in std::mem::take(&mut self.let_break).into_keys() {
            self.ask_again(text);
        }
        for row in std::mem::take(&mut self.rows).into_keys() {
            self.restyle_row(runtime, viewport, row);
        }
    }

    /// Asks the texts again whose narrowest width was for another place than the one they have now: it hangs on every box
    /// around them, and `taffy` keeps an answer until the text itself changes.
    pub(crate) fn ask_the_moved(&mut self, runtime: &Runtime, viewport: &Viewport, available: Option<f32>) {
        let mut moved = std::mem::take(&mut self.moved);
        moved.extend(self.asked.iter().filter_map(|(&text, was)| {
            let Some(node) = runtime.get_node(text) else { return Some(text) };
            let now = Asked { keeps: keeps_words(runtime, node, viewport, &self.rows), most: most_room(runtime, node, viewport, available) };
            (now != *was).then_some(text)
        }));
        for text in moved.drain(..) {
            self.asked.remove(&text);
            self.ask_again(text);
        }
        self.moved = moved;
    }

    /// The widths of the texts, to see whether a change that should not move them did. Those in a column that changed
    /// themselves are not asked.
    pub(crate) fn widths_of_texts(&self) -> Vec<(NodeId, f32)> {
        self.texts.iter().filter(|text| !self.apart.contains(text)).filter_map(|&text| Some((text, self.width_of(text)?))).collect()
    }

    /// Lets rows give way by one step after a pass, and says whether any did.
    pub(crate) fn give_way(
        &mut self,
        runtime: &Runtime,
        measurer: &mut dyn TextMeasurer,
        viewport: &Viewport,
        available: Option<f32>,
    ) -> bool {
        let mut stepped: BTreeSet<NodeId> = self.rows.iter().filter(|(_, given)| !given.lines).map(|(&row, _)| row).collect();
        stepped.retain(|&row| self.is_too_narrow(runtime, row));
        for row in &stepped {
            if let Some(given) = self.rows.get_mut(row) {
                given.lines = true;
            }
        }
        let let_break = self.make_room_for_neighbours(runtime, measurer, viewport, available, &mut stepped);
        for at in 0..self.texts.len() {
            let Some(text) = self.placed(runtime, self.texts[at]) else { continue };
            if !self.is_pressed(runtime, measurer, viewport, available, &text) {
                continue;
            }
            for row in rows_over(runtime, text.id, viewport) {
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

    /// `text` as the last pass left it, or `None` where nobody sees it.
    fn placed(&self, runtime: &Runtime, text: NodeId) -> Option<Placed> {
        let layout = self.taffy_layout(text)?;
        // `taffy` gives what is hidden no size, but so may a crowded row.
        if layout.size.width == 0.0 && successors(Some(text), |&id| runtime.get_node(id)?.parent).any(|id| self.is_out_of_flow(id)) {
            return None;
        }
        let padding = layout.padding.left + layout.padding.right;
        Some(Placed { id: text, room: layout.size.width - padding, padding })
    }

    /// Whether a word of `text` breaks that would be whole if a row gave way.
    fn is_pressed(
        &mut self,
        runtime: &Runtime,
        measurer: &mut dyn TextMeasurer,
        viewport: &Viewport,
        available: Option<f32>,
        text: &Placed,
    ) -> bool {
        if self.measured.get(&text.id).and_then(|known| known.whole_in).is_some_and(|enough| text.room + SLACK >= enough) {
            return false;
        }
        let Some(node) = runtime.get_node(text.id) else { return false };
        let traits = crate::TextTraits::parse(node.text_style.font_family.as_deref());
        let size = node.resolved_font_size(viewport) * traits.effective_font_scale(viewport.font_scale);
        // A text of a width of its own has that width in every row.
        let own_width = matches!(node.resolved_layout(viewport).width, Dimension::Px(_));
        let may_give_way = || !own_width && !rows_over(runtime, text.id, viewport).is_empty();
        let most = || most_room(runtime, node, viewport, available) - text.padding;
        let known = self.measured.entry(text.id).or_default();
        breaks_a_word(measurer, known, node, size, traits, text.room, may_give_way, most)
    }

    /// The words that a wrapping row keeps can push out what stands beside that row, in a row around it. That one wraps then. A
    /// word that has to break anyway does not push its neighbour out for it: it is let break, and that is what is returned.
    fn make_room_for_neighbours(
        &mut self,
        runtime: &Runtime,
        measurer: &mut dyn TextMeasurer,
        viewport: &Viewport,
        available: Option<f32>,
        stepped: &mut BTreeSet<NodeId>,
    ) -> bool {
        if self.rows.is_empty() && !self.some_row_wraps {
            return false;
        }
        let mut wrapped = Vec::new();
        let mut let_break = Vec::new();
        for at in 0..self.texts.len() {
            let Some(text) = self.placed(runtime, self.texts[at]) else { continue };
            let Some(node) = runtime.get_node(text.id) else { continue };
            if self.let_break.contains_key(&text.id) || keeps_words(runtime, node, viewport, &self.rows) == KeepsWords::No {
                continue;
            }
            let Some(narrow) = rows_over(runtime, text.id, viewport).into_iter().find(|&row| self.is_too_narrow(runtime, row)) else {
                continue;
            };
            let longest = word_of(&mut self.measured, measurer, node, viewport);
            if longest > most_room(runtime, node, viewport, available) - text.padding {
                let_break.push(text.id);
            } else if !self.rows.get(&narrow).is_some_and(|given| given.lines) {
                wrapped.push(narrow);
            }
        }
        for row in wrapped {
            self.rows.insert(row, Given { lines: true });
            stepped.insert(row);
        }
        for &text in &let_break {
            self.let_break.insert(text, ());
            self.ask_again(text);
        }
        !let_break.is_empty()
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
                .take_while(|node| !node.is_overlay)
                .any(|node| node.parent.is_some_and(|parent| reaches_out(node.id, parent)))
    }
}

/// The width of the longest word of `node`, measured once.
pub(crate) fn word_of(
    measured: &mut FastMap<NodeId, Measured>,
    measurer: &mut dyn TextMeasurer,
    node: &UiNode,
    viewport: &Viewport,
) -> f32 {
    *measured.entry(node.id).or_default().longest.get_or_insert_with(|| {
        let traits = crate::TextTraits::parse(node.text_style.font_family.as_deref());
        let size = node.resolved_font_size(viewport) * traits.effective_font_scale(viewport.font_scale);
        longest_word(measurer, node.text.as_deref().unwrap_or(""), size, node.text_style.weight, traits)
    })
}
