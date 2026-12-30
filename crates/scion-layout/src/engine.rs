//! 1:1 `TaffyTree<NodeId>` synchronization, layout computation, DPI snapping, and hit-testing.

use std::collections::{BTreeSet, HashMap};

use scion_core::component::Extent;
use scion_core::{Frame, Insets, MutationOp, NodeId, Runtime, ScrollAxis, Size, UiNode, Viewport, WidgetKind};
use taffy::prelude::{AvailableSpace, Layout, Size as TaffySize, TaffyTree};
use taffy::{LayoutInput, LayoutOutput, RunMode};

use crate::hit::hit_test_frame;
use crate::measure::TextMeasurer;
use crate::snap::{snap_frame, snap_size};
use crate::style::{button_yields_width, to_taffy_style};

/// Inset of a [`WidgetKind::RichTextInput`]'s text from its frame, matching `UITextView`'s default
/// and applied as padding on Android.
const TEXT_AREA_INSET: f32 = 8.0;

/// Engine-internal maps keyed by arena / taffy ids, hashed with [`KeyHasher`]: the keys are
/// generational indices, so SipHash buys nothing, and it is a large share of an OTA guest's
/// first-frame fuel.
type FastMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<KeyHasher>>;

/// Single geometry authority wrapping `taffy 0.16.1` synchronized 1:1 with `scion-core`'s
/// flat `SlotMap<NodeId, UiNode>` arena.
///
/// Computes exact DPI-snapped screen-space `(x, y, width, height)` frames, scroll container
/// content sizes, and deterministic hit-testing results.
pub struct LayoutEngine {
    taffy: TaffyTree<NodeId>,
    scion_to_taffy: FastMap<NodeId, taffy::NodeId>,
    taffy_to_scion: FastMap<taffy::NodeId, NodeId>,
    last_frames: FastMap<NodeId, Frame>,
    last_relative_frames: FastMap<NodeId, Frame>,
    last_content_sizes: FastMap<NodeId, Size>,
    /// Insets last sent for each text node that has any.
    last_text_insets: FastMap<NodeId, Insets>,
    /// `Viewport::scale_factor` of the last pass; `None` before the first.
    last_scale_factor: Option<f32>,
    /// Hash of each text leaf's measurement inputs (text, size, weight, family, font scale; never
    /// color): a leaf is re-measured only when one of them changes.
    last_measure_keys: FastMap<NodeId, u64>,
}

impl Default for LayoutEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutEngine {
    /// Creates a new [`LayoutEngine`] with taffy's default integer rounding disabled so
    /// physical DPI pixel snapping (`2.0x`, `3.0x`, etc.) is performed with full precision.
    pub fn new() -> Self {
        let mut taffy = TaffyTree::new();
        taffy.disable_rounding();
        Self {
            taffy,
            scion_to_taffy: FastMap::default(),
            taffy_to_scion: FastMap::default(),
            last_frames: FastMap::default(),
            last_relative_frames: FastMap::default(),
            last_content_sizes: FastMap::default(),
            last_text_insets: FastMap::default(),
            last_scale_factor: None,
            last_measure_keys: FastMap::default(),
        }
    }

    /// Returns the number of nodes currently mirrored inside `TaffyTree`.
    #[inline]
    pub fn taffy_node_count(&self) -> usize {
        self.scion_to_taffy.len()
    }

    /// Returns the mirrored `taffy::NodeId` corresponding to a `scion-core` [`NodeId`].
    #[inline]
    pub fn taffy_node_for(&self, id: NodeId) -> Option<taffy::NodeId> {
        self.scion_to_taffy.get(&id).copied()
    }

    /// Returns the `scion-core` [`NodeId`] corresponding to a mirrored `taffy::NodeId`.
    #[inline]
    pub fn scion_node_for(&self, id: taffy::NodeId) -> Option<NodeId> {
        self.taffy_to_scion.get(&id).copied()
    }

    /// Returns the latest DPI-snapped absolute screen-space [`Frame`] for `id`.
    #[inline]
    pub fn frame(&self, id: NodeId) -> Option<Frame> {
        self.last_frames.get(&id).copied()
    }

    /// Returns the latest DPI-snapped parent-relative [`Frame`] for `id`.
    #[inline]
    pub fn relative_frame(&self, id: NodeId) -> Option<Frame> {
        self.last_relative_frames.get(&id).copied()
    }

    /// Returns the latest DPI-snapped scrollable content [`Size`] for a `ScrollView` or `LazyList`.
    #[inline]
    pub fn content_size(&self, id: NodeId) -> Option<Size> {
        self.last_content_sizes.get(&id).copied()
    }

    /// Synchronizes `TaffyTree<NodeId>` 1:1 with `runtime`'s `SlotMap<NodeId, UiNode>`:
    /// removes deleted nodes, inserts new nodes, updates styles, and syncs child order.
    pub fn sync(&mut self, runtime: &Runtime) {
        let viewport = runtime.viewport();

        // 1. Remove any mirrored nodes that no longer exist in `scion-core`'s SlotMap.
        let stale_ids: Vec<NodeId> = self
            .scion_to_taffy
            .keys()
            .copied()
            .filter(|&id| runtime.get_node(id).is_none())
            .collect();

        for scion_id in stale_ids {
            if let Some(taffy_id) = self.scion_to_taffy.remove(&scion_id) {
                self.taffy_to_scion.remove(&taffy_id);
                let _ = self.taffy.remove(taffy_id);
            }
            self.last_frames.remove(&scion_id);
            self.last_relative_frames.remove(&scion_id);
            self.last_content_sizes.remove(&scion_id);
            self.last_text_insets.remove(&scion_id);
            self.last_measure_keys.remove(&scion_id);
        }

        // Collect live node IDs in deterministic order.
        let live_ids: Vec<NodeId> = runtime
            .nodes()
            .map(|(id, _)| id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        // 2. Insert new nodes and update styles on all live nodes.
        for &scion_id in &live_ids {
            let Some(node) = runtime.get_node(scion_id) else {
                continue;
            };
            let parent_node = node.parent.and_then(|pid| runtime.get_node(pid));
            let parent_layout = parent_node.map(|p| p.resolved_layout(&viewport));
            let mut style = to_taffy_style(
                node,
                &crate::style::edges(runtime, node, &viewport),
                parent_node.map(|p| p.kind),
                parent_layout.as_ref(),
                parent_node.and_then(|p| p.tag.as_deref()),
            );

            if button_yields_width(runtime, node, &viewport) {
                style.size.width = taffy::prelude::auto();
                // Shrinking is by share of the text's full width: a long draft would crush the label.
                style.flex_shrink = 0.0;
                style.max_size.width = taffy::prelude::percent(1.0);
            }

            let measure_key = measure_key(node, &viewport, runtime.font_generation());
            if let Some(&taffy_id) = self.scion_to_taffy.get(&scion_id) {
                // An unchanged style is not re-set, so taffy's caches keep every untouched subtree
                // (a theme switch or one changed label lays out only what moved).
                if self.taffy.style(taffy_id).ok() != Some(&style) {
                    let _ = self.taffy.set_style(taffy_id, style);
                }
                if self.last_measure_keys.insert(scion_id, measure_key) != Some(measure_key) {
                    let _ = self.taffy.mark_dirty(taffy_id);
                }
            } else if let Ok(taffy_id) = self.taffy.new_leaf_with_context(style, scion_id) {
                self.scion_to_taffy.insert(scion_id, taffy_id);
                self.taffy_to_scion.insert(taffy_id, scion_id);
                self.last_measure_keys.insert(scion_id, measure_key);
            }
        }

        // 3. Synchronize child order on every container node.
        for &scion_id in &live_ids {
            let Some(node) = runtime.get_node(scion_id) else {
                continue;
            };
            let Some(&parent_taffy_id) = self.scion_to_taffy.get(&scion_id) else {
                continue;
            };
            let desired_children: Vec<taffy::NodeId> = node
                .children
                .iter()
                .filter_map(|child_id| self.scion_to_taffy.get(child_id).copied())
                .collect();

            let needs_update = self
                .taffy
                .children(parent_taffy_id)
                .map(|existing| existing != desired_children)
                .unwrap_or(true);

            if needs_update {
                let _ = self.taffy.set_children(parent_taffy_id, &desired_children);
            }
        }
    }

    /// Synchronizes with `runtime`, runs `taffy` layout using `measurer` against
    /// `runtime.viewport()`, snaps every frame to physical pixels, updates `runtime`'s stored
    /// frames/content sizes, and returns the minimal `Vec<MutationOp>` containing only changed
    /// `SetFrame`, `SetContentSize` and `SetTextInsets` operations.
    pub fn compute(
        &mut self,
        runtime: &mut Runtime,
        measurer: &mut impl TextMeasurer,
    ) -> Vec<MutationOp> {
        let viewport = runtime.viewport();
        let available = TaffySize {
            width: AvailableSpace::Definite(viewport.width),
            height: AvailableSpace::Definite(viewport.height),
        };
        self.compute_with_available_space(runtime, measurer, available)
    }

    /// Runs a layout pass with explicit root `available_space` constraints (e.g., `MaxContent`
    /// or `Definite` bounds for conformance fixtures and embedded component measurement).
    pub fn compute_with_available_space(
        &mut self,
        runtime: &mut Runtime,
        measurer: &mut impl TextMeasurer,
        available_space: TaffySize<AvailableSpace>,
    ) -> Vec<MutationOp> {
        let ops = self.run(runtime, measurer, available_space);
        // A screen that came back is scrolled to where it was, now that its content has a height.
        for (node, x, y) in runtime.take_scroll_backs() {
            use crate::motion::{MotionCommand, MotionKind, enqueue};
            if y > 0.0 {
                enqueue(MotionCommand { node, kind: MotionKind::ScrollTo { y, animated: false }, haptic: None });
            }
            if x > 0.0 {
                enqueue(MotionCommand { node, kind: MotionKind::ScrollToX { x, animated: false }, haptic: None });
            }
        }
        ops
    }

    /// The layout pass behind both public methods. Takes `dyn` because taffy compiles all its
    /// algorithms again for each closure type, and a generic measurer would give every program
    /// that computes a layout its own copy of them.
    fn run(
        &mut self,
        runtime: &mut Runtime,
        measurer: &mut dyn TextMeasurer,
        available_space: TaffySize<AvailableSpace>,
    ) -> Vec<MutationOp> {
        self.sync(runtime);

        let Some(root_scion_id) = runtime.root() else {
            runtime.clear_layout_dirty();
            return Vec::new();
        };
        let Some(&root_taffy_id) = self.scion_to_taffy.get(&root_scion_id) else {
            runtime.clear_layout_dirty();
            return Vec::new();
        };

        let viewport = runtime.viewport();

        let _ = self.taffy.compute_layout_with_measure(
            root_taffy_id,
            available_space,
            |layout_input: LayoutInput,
             _taffy_id: taffy::NodeId,
             node_context: Option<&mut NodeId>,
             _style: &taffy::Style|
             -> LayoutOutput {
                if layout_input.run_mode == RunMode::PerformHiddenLayout {
                    return LayoutOutput::HIDDEN;
                }
                let Some(&scion_id) = node_context.as_deref() else {
                    return LayoutOutput::from_outer_size(TaffySize::ZERO);
                };
                let Some(node) = runtime.get_node(scion_id) else {
                    return LayoutOutput::from_outer_size(TaffySize::ZERO);
                };

                // Leaf padding is laid out *around* the measured text: wrap within the content
                // box, then report the padded outer size. taffy's measure contract treats the
                // returned size as the final border box, so padding must be added here or it
                // silently vanishes from every pill, chip, and label.
                let pad = crate::style::leaf_padding(
                    node.kind,
                    &node.resolved_layout(&viewport),
                    &viewport,
                );
                let pad_h = pad.left + pad.right;
                let pad_v = pad.top + pad.bottom;
                let mut word = 0.0;
                let mut max_width = resolve_max_width(layout_input).map(|w| (w - pad_h).max(0.0));

                let traits = crate::TextTraits::parse(node.text_style.font_family.as_deref());
                let font_scale = traits.effective_font_scale(viewport.font_scale);
                if matches!(node.kind, WidgetKind::Text | WidgetKind::Button)
                    && layout_input.known_dimensions.width.is_none()
                    && layout_input.available_space.width == AvailableSpace::MinContent
                    && crate::style::keeps_words(runtime, node, &viewport)
                {
                    let size = node.resolved_font_size(&viewport) * font_scale;
                    let text = node.text.as_deref().unwrap_or("");
                    word = longest_word(measurer, text, size, node.text_style.weight, traits);
                    max_width = Some(word);
                }
                let measured = match node.kind {
                    WidgetKind::Text if traits.rich => {
                        let spans = crate::rich::decode(node.text.as_deref().unwrap_or(""));
                        let scaled_font = node.resolved_font_size(&viewport) * font_scale;
                        measurer.measure_rich(
                            &spans,
                            scaled_font,
                            node.text_style.weight,
                            traits,
                            max_width,
                        )
                    }
                    WidgetKind::Text | WidgetKind::Button => {
                        let text = node.text.as_deref().unwrap_or("");
                        let scaled_font = node.resolved_font_size(&viewport) * font_scale;
                        measurer.measure_with_traits(
                            text,
                            scaled_font,
                            node.text_style.weight,
                            traits,
                            max_width,
                        )
                    }
                    WidgetKind::TextInput => {
                        let traits = traits.for_input();
                        let sample = node
                            .text
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .or(node.placeholder.as_deref())
                            .unwrap_or(" ");
                        let scaled_font = node.resolved_font_size(&viewport) * font_scale;
                        measurer.measure_with_traits(
                            sample,
                            scaled_font,
                            node.text_style.weight,
                            traits,
                            max_width,
                        )
                    }
                    WidgetKind::RichTextInput => {
                        let traits = traits.for_input();
                        let text = node
                            .text
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .unwrap_or(" ");
                        let font = node.resolved_font_size(&viewport) * font_scale;
                        let weight = node.text_style.weight;
                        let wrap = max_width.map(|w| (w - 2.0 * TEXT_AREA_INSET).max(0.0));
                        let (width, height) = measurer.measure_with_traits(text, font, weight, traits, wrap);
                        let (_, line) = measurer.measure_with_traits(" ", font, weight, traits, None);
                        (
                            width + 2.0 * TEXT_AREA_INSET,
                            height.max(line * f32::from(node.min_lines)) + 2.0 * TEXT_AREA_INSET,
                        )
                    }
                    WidgetKind::Image => {
                        let aspect = node.resolved_layout(&viewport).aspect_ratio;
                        match (
                            layout_input.known_dimensions.width,
                            layout_input.known_dimensions.height,
                            aspect,
                        ) {
                            (Some(w), Some(h), _) => (w, h),
                            (Some(w), None, Some(r)) if r > 0.0 => (w, w / r),
                            (None, Some(h), Some(r)) if r > 0.0 => (h * r, h),
                            (Some(w), None, None) => (w, w),
                            (None, Some(h), None) => (h, h),
                            (None, None, Some(r)) if r > 0.0 => {
                                let w = max_width.unwrap_or(100.0);
                                (w, w / r)
                            }
                            _ => (0.0, 0.0),
                        }
                    }
                    kind if matches!(kind.component().extent, Extent::Wide(..)) => {
                        let (width, height) = measurer.control_size(node.kind);
                        match layout_input.available_space.width {
                            AvailableSpace::Definite(place) => (place, height),
                            AvailableSpace::MinContent => (width / 2.0, height),
                            AvailableSpace::MaxContent => (width, height),
                        }
                    }
                    // Its own size, or nothing where the app gives none.
                    _ => measurer.control_size(node.kind),
                };

                let is_text_leaf = matches!(
                    node.kind,
                    WidgetKind::Text | WidgetKind::Button | WidgetKind::TextInput
                );
                let (outer_w, outer_h) = if is_text_leaf {
                    // Not the width that was drawn, which a rounding error would make too narrow for the word.
                    (measured.0.max(word) + pad_h, measured.1 + pad_v)
                } else {
                    measured
                };
                let width = layout_input.known_dimensions.width.unwrap_or(outer_w);
                let height = layout_input.known_dimensions.height.unwrap_or(outer_h);
                LayoutOutput::from_outer_size(TaffySize { width, height })
            },
        );

        // The platform turns points into pixels when it applies an op, so at a new density even an
        // unchanged frame has to be sent again.
        let redensified = self.last_scale_factor.replace(viewport.scale_factor).is_some_and(|last| last != viewport.scale_factor);
        if redensified {
            self.last_frames.clear();
            self.last_content_sizes.clear();
        }

        let mut ops = Vec::new();
        let mut frame_updates = Vec::new();
        let mut content_updates = Vec::new();

        self.collect_layout_results(
            runtime,
            &viewport,
            redensified,
            root_scion_id,
            0.0,
            0.0,
            &mut frame_updates,
            &mut content_updates,
            &mut ops,
        );

        for (id, frame) in frame_updates {
            runtime.sync_layout_frame(id, frame);
        }
        for (id, size) in content_updates {
            runtime.sync_layout_content_size(id, size);
        }

        runtime.clear_layout_dirty();
        ops
    }

    /// Deterministic screen-space hit-testing over the snapped layout tree.
    ///
    /// Traverses in reverse paint order (frontmost / deepest visible child wins over parent)
    /// and skips hidden subtrees. Used by `scion mcp` (`tap_node`) and layout parity checks.
    pub fn hit_test(&self, runtime: &Runtime, x: f32, y: f32) -> Option<NodeId> {
        let root = runtime.root()?;
        self.hit_test_subtree(runtime, root, x, y)
    }

    fn hit_test_subtree(
        &self,
        runtime: &Runtime,
        id: NodeId,
        x: f32,
        y: f32,
    ) -> Option<NodeId> {
        let node = runtime.get_node(id)?;
        if node.resolved_visibility(&runtime.viewport()).hidden {
            return None;
        }

        let self_frame = self.last_frames.get(&id).copied();
        let inside_self = self_frame.is_some_and(|frame| hit_test_frame(frame, x, y));

        // Scroll containers clip their children to their visible viewport frame.
        if matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList) && !inside_self {
            return None;
        }

        // Test children in reverse paint order so frontmost descendants win.
        for &child_id in node.children.iter().rev() {
            if let Some(hit) = self.hit_test_subtree(runtime, child_id, x, y) {
                return Some(hit);
            }
        }

        if inside_self { Some(id) } else { None }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_layout_results(
        &mut self,
        runtime: &Runtime,
        viewport: &Viewport,
        redensified: bool,
        scion_id: NodeId,
        parent_abs_x: f32,
        parent_abs_y: f32,
        frame_updates: &mut Vec<(NodeId, Frame)>,
        content_updates: &mut Vec<(NodeId, Size)>,
        ops: &mut Vec<MutationOp>,
    ) {
        let Some(&taffy_id) = self.scion_to_taffy.get(&scion_id) else {
            return;
        };
        let Ok(layout) = self.taffy.layout(taffy_id).copied() else {
            return;
        };
        let Some(node) = runtime.get_node(scion_id) else {
            return;
        };
        // `taffy` lays a hidden subtree out at no size. Nobody sees it, so it keeps the frames it
        // had: a scroll view told that it is empty would lose its position, and showing the subtree
        // again would send every frame a second time.
        if node.resolved_visibility(viewport).hidden {
            return;
        }

        let abs_x = parent_abs_x + layout.location.x;
        let abs_y = parent_abs_y + layout.location.y;

        let snapped_abs = snap_frame(
            Frame {
                x: abs_x,
                y: abs_y,
                width: layout.size.width,
                height: layout.size.height,
            },
            viewport,
        );
        let snapped_rel = snap_frame(
            Frame {
                x: layout.location.x,
                y: layout.location.y,
                width: layout.size.width,
                height: layout.size.height,
            },
            viewport,
        );

        self.last_relative_frames.insert(scion_id, snapped_rel);

        if self.last_frames.get(&scion_id) != Some(&snapped_abs) {
            self.last_frames.insert(scion_id, snapped_abs);
            frame_updates.push((scion_id, snapped_abs));
            ops.push(MutationOp::SetFrame {
                id: scion_id,
                x: snapped_abs.x,
                y: snapped_abs.y,
                width: snapped_abs.width,
                height: snapped_abs.height,
                transition: node.transition,
            });
        }

        // The frame includes the padding; only the mounter can keep the text out of it.
        if node.kind == WidgetKind::Text {
            let insets = node.resolved_layout(viewport).padding;
            let sent = self.last_text_insets.get(&scion_id).copied().unwrap_or_default();
            if sent != insets || (redensified && insets != Insets::default()) {
                self.last_text_insets.insert(scion_id, insets);
                ops.push(MutationOp::SetTextInsets { id: scion_id, insets });
            }
        }

        // `taffy` overflows a right-to-left row past its left edge, where native scroll views cannot
        // reach. Shift the content so it starts at zero.
        let rtl_shift = self.rtl_scroll_shift(node, &layout, viewport);

        if matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList) {
            let mut content = self.compute_scroll_content_size(taffy_id, &layout, &node.children);
            content.width += rtl_shift;
            let snapped_content = snap_size(content, viewport);
            if self.last_content_sizes.get(&scion_id) != Some(&snapped_content) {
                self.last_content_sizes.insert(scion_id, snapped_content);
                content_updates.push((scion_id, snapped_content));
                ops.push(MutationOp::SetContentSize {
                    id: scion_id,
                    width: snapped_content.width,
                    height: snapped_content.height,
                });
            }
        }

        let children = node.children.clone();
        for child_id in children {
            self.collect_layout_results(
                runtime,
                viewport,
                redensified,
                child_id,
                abs_x + rtl_shift,
                abs_y,
                frame_updates,
                content_updates,
                ops,
            );
        }
    }

    /// How far a horizontal scroll container's children extend past its left edge in RTL.
    fn rtl_scroll_shift(&self, node: &UiNode, layout: &Layout, viewport: &Viewport) -> f32 {
        if !viewport.direction.is_rtl()
            || !matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList)
            || node.layout.scroll_axis == ScrollAxis::Vertical
        {
            return 0.0;
        }
        node.children
            .iter()
            .filter_map(|child| self.scion_to_taffy.get(child))
            .filter_map(|&child| self.taffy.layout(child).ok())
            .map(|child| layout.padding.left - child.location.x)
            // Covers margins and overflow deeper down.
            .fold(-layout.scrollable_overflow_rect.left(), f32::max)
            .max(0.0)
    }

    fn compute_scroll_content_size(
        &self,
        _taffy_id: taffy::NodeId,
        layout: &Layout,
        children: &[NodeId],
    ) -> Size {
        let mut width = layout.size.width.max(layout.scrollable_overflow_rect.right());
        let mut height = layout
            .size
            .height
            .max(layout.scrollable_overflow_rect.bottom());

        for &child_id in children {
            if let Some(&child_tid) = self.scion_to_taffy.get(&child_id)
                && let Ok(child_layout) = self.taffy.layout(child_tid) {
                    let child_right =
                        child_layout.location.x + child_layout.size.width + layout.padding.right;
                    let child_bottom =
                        child_layout.location.y + child_layout.size.height + layout.padding.bottom;
                    width = width.max(child_right);
                    height = height.max(child_bottom);
                }
        }

        Size { width, height }
    }
}

/// Whether a line may end at `c`. Not at a space that was written to keep two parts together, as in "1h 30m".
#[must_use]
pub fn ends_a_line(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\u{A0}' | '\u{202F}' | '\u{2007}')
}

/// The width of the longest word of `text`, rounded up so that the word fits in it.
fn longest_word(measurer: &mut dyn TextMeasurer, text: &str, size: f32, weight: u16, traits: crate::TextTraits) -> f32 {
    let one_line = crate::TextTraits { max_lines: 1, rich: false, ..traits };
    let mut widest = |text: &str, size: f32, weight: u16| {
        let words = text.split(ends_a_line).map(|word| {
            // Scripts without spaces, from Thai on, break anywhere. A few letters keep them from standing in a column.
            let end = word.char_indices().filter(|(_, c)| *c >= '\u{0E00}').nth(4).map_or(word.len(), |(at, _)| at);
            measurer.measure_with_traits(&word[..end], size, weight, one_line, None).0
        });
        words.fold(0.0, f32::max).ceil()
    };
    if !traits.rich {
        return widest(text, size, weight);
    }
    let spans = crate::rich::decode(text);
    spans.iter().map(|span| widest(&span.text, size * span.effective_scale(), span.weight.unwrap_or(weight))).fold(0.0, f32::max)
}

fn resolve_max_width(layout_input: LayoutInput) -> Option<f32> {
    if let Some(known_w) = layout_input.known_dimensions.width {
        return Some(known_w);
    }
    match layout_input.available_space.width {
        AvailableSpace::Definite(w) => Some(w),
        AvailableSpace::MinContent => Some(0.0),
        AvailableSpace::MaxContent => None,
    }
}

/// Fx-style multiply-rotate hasher for [`measure_key`] and [`FastMap`]: change-detection keys
/// and arena ids need no DoS resistance.
#[derive(Default)]
struct KeyHasher(u64);

impl std::hash::Hasher for KeyHasher {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.write_u64(u64::from_le_bytes(word));
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn write_u8(&mut self, n: u8) {
        self.write_u64(u64::from(n));
    }
    fn write_u16(&mut self, n: u16) {
        self.write_u64(u64::from(n));
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

/// Hash of everything a node's intrinsic size depends on besides its taffy style.
fn measure_key(node: &scion_core::UiNode, viewport: &scion_core::Viewport, font_generation: u32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = KeyHasher::default();
    node.kind.hash(&mut h);
    node.text.hash(&mut h);
    node.placeholder.hash(&mut h);
    node.tag.hash(&mut h);
    node.min_lines.hash(&mut h);
    node.resolved_font_size(viewport).to_bits().hash(&mut h);
    node.text_style.weight.hash(&mut h);
    node.text_style.font_family.hash(&mut h);
    // Text naming a family measures differently once that family is registered.
    font_generation.hash(&mut h);
    viewport.font_scale.to_bits().hash(&mut h);
    // Platforms measure in whole pixels, so the size in points depends on the density.
    viewport.scale_factor.to_bits().hash(&mut h);
    if let Some((src, _)) = &node.image {
        // An image node has no size of its own: only having one matters, not its (large) bytes.
        std::mem::discriminant(src).hash(&mut h);
    }
    h.finish()
}
