use scion_core::{
    A11yRole, A11yState, A11yTree, ControlStyle, Dimension, EventKind, EventPayload, Frame, Insets,
    MutationOp, NodeId, Runtime, SpringConfig, Viewport, WidgetKind,
    node_id_from_u64,
};
use scion_ios::common::{FlipTracker, IosA11yContainer, IosA11yNode, Pose, SpokenState, nudged};
use scion_ios::{
    EventQueue, FrameResolver, content_size_category_to_font_scale, css_weight_to_uikit_weight,
    flush_frame_cycle, normalize_viewport, rgba_u32_to_components,
};
use scion_layout::{LayoutEngine, MockTextMeasurer};

#[test]
fn rgba_color_conversion_is_exact() {
    let white = rgba_u32_to_components(0xFFFF_FFFF);
    assert_eq!(white.r, 1.0);
    assert_eq!(white.g, 1.0);
    assert_eq!(white.b, 1.0);
    assert_eq!(white.a, 1.0);

    let accent = rgba_u32_to_components(0x3366_CC80);
    assert!((accent.r - (0x33 as f64 / 255.0)).abs() < 1e-9);
    assert!((accent.g - (0x66 as f64 / 255.0)).abs() < 1e-9);
    assert!((accent.b - (0xCC as f64 / 255.0)).abs() < 1e-9);
    assert!((accent.a - (0x80 as f64 / 255.0)).abs() < 1e-9);
}

#[test]
fn font_weights_and_content_size_categories_map_monotonically() {
    let w100 = css_weight_to_uikit_weight(100);
    let w400 = css_weight_to_uikit_weight(400);
    let w600 = css_weight_to_uikit_weight(600);
    let w700 = css_weight_to_uikit_weight(700);
    let w900 = css_weight_to_uikit_weight(900);
    assert!(w100 < w400 && w400 == 0.0 && w400 < w600 && w600 < w700 && w700 < w900);

    // The points of body text, from Apple's Human Interface Guidelines (Typography, Dynamic Type sizes).
    // The table ended at 2.35 once, and the five largest settings were all short of what the user asked for.
    let body = [
        ("XS", 14.0),
        ("S", 15.0),
        ("M", 16.0),
        ("L", 17.0),
        ("XL", 19.0),
        ("XXL", 21.0),
        ("XXXL", 23.0),
        ("AccessibilityM", 28.0),
        ("AccessibilityL", 33.0),
        ("AccessibilityXL", 40.0),
        ("AccessibilityXXL", 47.0),
        ("AccessibilityXXXL", 53.0),
    ];
    for (setting, points) in body {
        let scale = content_size_category_to_font_scale(&format!("UICTContentSizeCategory{setting}"));
        assert!((scale * 17.0 - points).abs() < 0.001, "{setting}: {scale}");
    }
    for unknown in ["_UICTContentSizeCategoryUnspecified", "UICTContentSizeCategoryNew", ""] {
        assert_eq!(content_size_category_to_font_scale(unknown), 1.0);
    }
}

#[test]
fn normalize_viewport_clamps_invalid_metrics() {
    let vp = normalize_viewport(
        f32::NAN,
        -100.0,
        0.0,
        -1.0,
        true,
        Insets {
            top: -5.0,
            bottom: 34.0,
            left: f32::INFINITY,
            right: 0.0,
        },
        -20.0,
    );
    assert_eq!(vp.width, 375.0);
    assert_eq!(vp.height, 812.0);
    assert_eq!(vp.scale_factor, 2.0);
    assert_eq!(vp.font_scale, 1.0);
    assert!(vp.dark_mode);
    assert_eq!(vp.safe_insets.top, 0.0);
    assert_eq!(vp.safe_insets.bottom, 34.0);
    assert_eq!(vp.safe_insets.left, 0.0);
    assert_eq!(vp.keyboard_height, 0.0);
}

#[test]
fn frame_resolver_converts_screen_space_to_parent_relative_uikit_frames() {
    let mut rt = Runtime::new();
    let mut parent = NodeId::default();
    let mut child = NodeId::default();
    rt.build(|cx| {
        parent = cx
            .vstack(|cx| {
                child = cx.text("Item").id();
            })
            .id();
    });

    let mut resolver = FrameResolver::new();
    assert!(resolver.attach(parent, child).is_none());

    let (parent_local, _) = resolver.set_abs_frame(
        parent,
        Frame {
            x: 16.0,
            y: 47.0,
            width: 343.0,
            height: 200.0,
        },
    );
    assert_eq!(parent_local.x, 16.0);
    assert_eq!(parent_local.y, 47.0);

    let (child_local, _) = resolver.set_abs_frame(
        child,
        Frame {
            x: 24.0,
            y: 67.0,
            width: 100.0,
            height: 20.0,
        },
    );
    assert_eq!(
        child_local,
        Frame {
            x: 8.0,
            y: 20.0,
            width: 100.0,
            height: 20.0,
        }
    );

    // Moving the parent emits a recalculated parent-relative child update.
    let (_, updates) = resolver.set_abs_frame(
        parent,
        Frame {
            x: 20.0,
            y: 50.0,
            width: 343.0,
            height: 200.0,
        },
    );
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].0, child);
    assert_eq!(updates[0].1.x, 4.0);
    assert_eq!(updates[0].1.y, 17.0);
}

#[test]
fn event_queue_and_frame_cycle_drive_reactive_tap_and_text_input() {
    let mut rt = Runtime::with_viewport(Viewport {
        width: 375.0,
        height: 812.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets::ZERO,
        keyboard_height: 0.0,
        ..Viewport::default()
    });
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let mut queue = EventQueue::new();

    let count = rt.create_signal(0i32);
    let name = rt.create_signal(String::from("Lippie"));

    let mut label_id = NodeId::default();
    let mut button_id = NodeId::default();
    let mut input_id = NodeId::default();

    rt.build(|cx| {
        cx.screen(|cx| {
            label_id = cx
                .reactive_text(move || format!("{} tapped {}x", name.get(), count.get()))
                .id();
            button_id = cx
                .button("Tap")
                .height(Dimension::Px(48.0))
                .on_tap(move || count.update(|n| *n += 1))
                .id();
            input_id = cx.text_input(name).height(Dimension::Px(44.0)).id();
        });
    });

    let init_ops = flush_frame_cycle(&mut rt, &mut layout, &mut measurer, &mut queue);
    let tap_handler = init_ops
        .iter()
        .find_map(|op| match op {
            MutationOp::BindEvent {
                id,
                event: EventKind::Tap,
                handler_id,
            } if *id == button_id => Some(*handler_id),
            _ => None,
        })
        .expect("Tap handler bound");
    let text_handler = init_ops
        .iter()
        .find_map(|op| match op {
            MutationOp::BindEvent {
                id,
                event: EventKind::TextChanged,
                handler_id,
            } if *id == input_id => Some(*handler_id),
            _ => None,
        })
        .expect("TextChanged handler bound");

    // Simulate a UIKit TouchUpInside (`EventPayload::Click`) + UITextField EditingChanged.
    queue.push(tap_handler, EventPayload::Click);
    queue.push(text_handler, EventPayload::Text("Scion".to_string()));
    assert_eq!(queue.len(), 2);

    let diff_ops = flush_frame_cycle(&mut rt, &mut layout, &mut measurer, &mut queue);
    assert!(queue.is_empty());
    assert!(diff_ops.contains(&MutationOp::SetText {
        id: label_id,
        text: "Scion tapped 1x".to_string(),
    }));
}

/// The order of a real mount: the frame is applied, then the transition is registered.
#[test]
fn the_first_layout_change_after_a_mount_animates() {
    let (mut parent, mut card) = (NodeId::default(), NodeId::default());
    Runtime::new().build(|cx| {
        parent = cx.vstack(|cx| card = cx.text("Card").id()).id();
    });
    let frame = |x, y, height| Frame { x, y, width: 100.0, height };
    let mut resolver = FrameResolver::new();
    let mut flips = FlipTracker::default();
    resolver.attach(parent, card);
    resolver.set_abs_frame(parent, frame(10.0, 40.0, 400.0));
    let (mounted, _) = resolver.set_abs_frame(card, frame(10.0, 60.0, 56.0));
    assert!(flips.moved(card, mounted).is_none(), "not registered yet");
    flips.register(card, SpringConfig::default(), resolver.local_frame(card));

    let (grown, _) = resolver.set_abs_frame(card, frame(10.0, 60.0, 140.0));
    let (from, _) = flips.moved(card, grown).expect("the first change animates");
    assert_eq!((from.y, from.height), (20.0, 56.0));

    assert!(flips.moved(card, Frame { height: 140.4, ..grown }).is_none(), "under half a point is not a move");
    flips.remove(card);
    assert!(flips.moved(card, mounted).is_none(), "a destroyed node is forgotten");
}

#[test]
fn a_press_returns_to_the_resting_pose() {
    let rest = Pose {
        matrix: [0.0, 1.0, -1.0, 0.0, 24.0, -8.0],
        alpha: 0.6,
    };
    let pressed = rest.pressed();
    assert!((pressed.matrix[1] - 0.96).abs() < 1e-9 && (pressed.alpha - 0.51).abs() < 1e-9);
    assert_eq!(
        pressed.matrix[4..],
        [24.0, -8.0],
        "the press does not move the view"
    );

    // Opacity reads back in single precision.
    let shown = Pose {
        alpha: f64::from(pressed.alpha as f32),
        ..pressed
    };
    assert_eq!(rest.release(shown), (Some(rest.matrix), Some(0.6)));
}

#[test]
fn a_change_made_during_a_press_survives_the_release() {
    let rest = Pose {
        matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        alpha: 1.0,
    };
    let moved = Pose {
        matrix: [1.0, 0.0, 0.0, 1.0, 40.0, 0.0],
        ..rest.pressed()
    };
    assert_eq!(rest.release(moved), (None, Some(1.0)));
    let faded = Pose {
        alpha: 0.3,
        ..rest.pressed()
    };
    assert_eq!(rest.release(faded), (Some(rest.matrix), None));
}

#[test]
fn a_view_dragged_while_pressed_loses_the_press_and_keeps_its_offset() {
    let rest = Pose {
        matrix: [0.0, 1.0, -1.0, 0.0, 24.0, -8.0],
        alpha: 1.0,
    };
    let mut shown = rest.pressed();
    shown.matrix[4] = 60.0;
    assert_eq!(
        rest.release(shown),
        (Some([0.0, 1.0, -1.0, 0.0, 60.0, -8.0]), Some(1.0))
    );
}

#[test]
fn a_scale_comes_off_only_the_view_that_still_shows_it() {
    let rest = Pose {
        matrix: [2.0, 0.0, 0.0, 2.0, 5.0, 0.0],
        alpha: 0.4,
    };
    let scaled = rest.scaled(0.97);
    assert_eq!(scaled.alpha, 0.4, "scaling leaves the opacity alone");
    assert_eq!(rest.unscaled(0.97, scaled), Some(rest.matrix));
    assert_eq!(rest.unscaled(0.97, rest), None);
}

/// Mounting a host-first view once switched off touch cancelling on the page's scroll view, which
/// stopped the page from scrolling anywhere. The decision belongs to each touch. This reads the
/// source: that a real drag scrolls is a manual check.
#[test]
fn a_host_first_view_leaves_the_scroll_view_around_it_alone() {
    let embed = include_str!("../src/embed.rs");
    let mounter = include_str!("../src/mounter.rs");
    for setting in ["setCanCancelContentTouches(false)", "setDelaysContentTouches(true)"] {
        assert!(!embed.contains(setting) && !mounter.contains(setting), "{setting}");
    }
    let decision = embed.split_once("fn touches_should_cancel").and_then(|(_, rest)| rest.split_once("\n        }")).unwrap().0;
    for part in ["isExclusiveTouch", "!host_first", "UIButton", "UITextField", "msg_send![super(self)"] {
        assert!(decision.contains(part), "{part} is not considered");
    }
    assert!(mounter.contains("ScionScrollView::new(") && !mounter.contains(" UIScrollView::"));
}

/// The rebuild used to replace the event queue first, and the tap that waited in it was lost.
#[test]
fn taps_are_delivered_before_a_rebuild_replaces_their_tree() {
    let app = include_str!("../src/app.rs");
    let take = app.find("lifecycle::take_rebuild_request()").expect("the rebuild is taken");
    let deliver = app.find("self.events.flush_into(&mut self.runtime)").expect("events are delivered");
    assert!(deliver < take);
    assert_eq!(app.matches("lifecycle::rebuild_requested()").count(), 2);
}

#[test]
fn a_voiceover_swipe_always_moves_a_slider_to_another_step() {
    let fine = ControlStyle::slider(0.0..=200.0);
    assert_eq!(nudged(&fine, 100.0, true), 120.0);
    assert_eq!(nudged(&fine, 5.0, false), 0.0);

    // A tenth of this range is a third of a step.
    let coarse = ControlStyle { step: 3.0, ..ControlStyle::slider(0.0..=10.0) };
    let mut value = 0.0;
    let mut seen = Vec::new();
    for _ in 0..4 {
        value = nudged(&coarse, value, true);
        seen.push(value);
    }
    assert_eq!(seen, [3.0, 6.0, 9.0, 9.0]);
    assert_eq!(nudged(&coarse, 9.0, false), 6.0);
}

#[test]
fn voiceover_reads_the_state_of_a_drawn_control() {
    let on = A11yState::checked(true);
    let off = A11yState::checked(false);
    for role in [A11yRole::Switch, A11yRole::Checkbox, A11yRole::Button, A11yRole::None] {
        let read = SpokenState::new(role, &on);
        assert_eq!((read.toggle, read.selected, read.value), (true, false, Some("1")), "{role:?}");
        assert_eq!(SpokenState::new(role, &off).value, Some("0"), "{role:?}");
    }
    let chosen = SpokenState::new(A11yRole::Radio, &on);
    assert_eq!((chosen.toggle, chosen.selected, chosen.value), (false, true, None));
    assert!(!SpokenState::new(A11yRole::Radio, &off).selected);

    let tab = A11yState::selected(true);
    assert!(SpokenState::new(A11yRole::Tab, &tab).selected);
    assert!(!SpokenState::new(A11yRole::Tab, &A11yState::selected(false)).selected);
    assert_eq!(SpokenState::new(A11yRole::Button, &A11yState::value("3 of 5")).value, Some("3 of 5"));
    assert_eq!(SpokenState::new(A11yRole::Button, &A11yState::default()), SpokenState::default());
}

#[test]
fn voiceover_keeps_sheets_dialogs_and_banners_navigable_and_groups_single_item_rows() {
    // BottomSheet / AlertDialog / Modal backdrop overlay: NEVER a leaf, always modal container.
    let overlay = IosA11yNode::resolve(WidgetKind::View, A11yRole::None, A11yTree::Modal, true, true);
    assert!(!overlay.is_element, "overlay must not hide sheet/dialog children from VoiceOver");
    assert!(overlay.is_modal);
    assert_eq!(overlay.container, IosA11yContainer::SemanticGroup);

    // Even before SetA11yTree arrives, an overlay stays navigable and modal.
    let overlay_auto = IosA11yNode::resolve(WidgetKind::View, A11yRole::None, A11yTree::Auto, true, true);
    assert!(!overlay_auto.is_element);
    assert!(overlay_auto.is_modal);

    // AlertDialog card, StatusBanner and Toast with dismiss button stay navigable containers.
    let alert_box = IosA11yNode::resolve(WidgetKind::View, A11yRole::Alert, A11yTree::Auto, false, true);
    assert!(!alert_box.is_element);
    assert_eq!(alert_box.container, IosA11yContainer::SemanticGroup);

    // A list container exposes List container type without swallowing rows.
    let list = IosA11yNode::resolve(WidgetKind::ScrollView, A11yRole::List, A11yTree::Auto, false, false);
    assert!(!list.is_element);
    assert_eq!(list.container, IosA11yContainer::List);

    // Single-item row (`a11y_group`) and atomic controls (`Button`, `Tab`, `Checkbox`) are single elements.
    let row = IosA11yNode::resolve(WidgetKind::View, A11yRole::None, A11yTree::Group, false, true);
    assert!(row.is_element && !row.elements_hidden && !row.is_modal);
    for role in [A11yRole::Button, A11yRole::Tab, A11yRole::Checkbox, A11yRole::Radio, A11yRole::Switch] {
        let ctrl = IosA11yNode::resolve(WidgetKind::View, role, A11yTree::Auto, false, true);
        assert!(ctrl.is_element, "{role:?} container should stay a single VoiceOver element");
    }

    // Silent decoration hides itself and all descendants.
    let decor = IosA11yNode::resolve(WidgetKind::View, A11yRole::Button, A11yTree::Hidden, false, true);
    assert!(!decor.is_element && decor.elements_hidden && !decor.is_modal);

    // Unlabeled icon image is silent; labeled image is an element.
    assert!(!IosA11yNode::resolve(WidgetKind::Image, A11yRole::None, A11yTree::Auto, false, false).is_element);
    assert!(IosA11yNode::resolve(WidgetKind::Image, A11yRole::None, A11yTree::Auto, false, true).is_element);
}

#[test]
fn an_embedded_screen_boots_when_no_other_one_is_on_screen() {
    use scion_ios::common::{EmbedSlot, embed_slot};

    assert_eq!(embed_slot(2, None), EmbedSlot::Free);
    assert_eq!(embed_slot(2, Some((Some(2), true))), EmbedSlot::Mine);
    assert_eq!(embed_slot(2, Some((Some(2), false))), EmbedSlot::Mine, "covered for a moment, not gone");
    // The one before it was popped, or is under it in the navigation stack. This used to be an empty view.
    assert_eq!(embed_slot(2, Some((Some(1), false))), EmbedSlot::Free);
    assert_eq!(embed_slot(2, Some((Some(1), true))), EmbedSlot::Taken);
    // The app's own UI is never taken down for an embedded screen, also not in the background.
    assert_eq!(embed_slot(2, Some((None, true))), EmbedSlot::Taken);
    assert_eq!(embed_slot(2, Some((None, false))), EmbedSlot::Taken);
}

/// A dark app on a light phone got dark text on its dark top edge: UIKit answered with the phone's
/// appearance. This reads the source, since both controllers need a device.
#[test]
fn the_status_bar_goes_with_the_app_and_not_with_the_phone() {
    let app = include_str!("../src/app.rs");
    let embedded = include_str!("../src/brownfield.rs");
    for controller in [app, embedded] {
        let answer = controller.split_once("fn preferred_status_bar_style").and_then(|(_, rest)| rest.split_once("\n        }\n")).unwrap().0;
        assert!(answer.contains("status_bar_style()"), "{answer}");
    }
    let flush = app.split_once("fn flush_all_inner").unwrap().1;
    let rebuilt = flush.find("self.rebuild();").unwrap();
    assert!(rebuilt < flush.find("follow_appearance(self.runtime.viewport().dark_mode)").expect("the flush reports it"));
}

/// With Bold Text on nothing gets lighter, what was heavier stays heavier, and there is always a weight for it.
#[test]
fn bold_text_makes_every_weight_heavier() {
    use scion_ios::common::bolder;
    assert_eq!([400, 500, 600, 700, 900].map(bolder), [600, 600, 700, 800, 900]);
    for weight in (100..=900).step_by(50) {
        assert!((weight..=900).contains(&bolder(weight)) && bolder(weight) <= bolder(weight + 50));
    }
}

/// A view that is attached, moved and attached again is once among the children of its parent, whatever came before.
#[test]
fn a_child_is_once_among_the_children_of_its_parent() {
    let [one, two, child, other] = [1, 2, 3, 4].map(|index| node_id_from_u64(1 << 32 | index));
    let mut resolver = FrameResolver::new();
    let at = |x: f32| Frame { x, y: 0.0, width: 10.0, height: 10.0 };
    for view in [child, other] {
        resolver.set_abs_frame(view, at(5.0));
    }
    let moves = |resolver: &mut FrameResolver, parent| -> Vec<NodeId> {
        resolver.set_abs_frame(parent, at(1.0)).1.into_iter().map(|(view, _)| view).collect()
    };
    resolver.attach(one, child);
    resolver.attach(one, other);
    resolver.attach(one, child);
    assert_eq!(moves(&mut resolver, one), [other, child], "attached twice");
    resolver.attach(two, child);
    assert_eq!((moves(&mut resolver, one), moves(&mut resolver, two)), (vec![other], vec![child]), "moved");
    // The one it was in says late that it is gone.
    resolver.detach(one, child);
    resolver.attach(two, child);
    assert_eq!(moves(&mut resolver, two), [child]);
    // A parent goes, and its child is put elsewhere, and back into one of the same name.
    resolver.remove(two);
    resolver.attach(one, child);
    resolver.attach(two, child);
    assert_eq!((moves(&mut resolver, one), moves(&mut resolver, two)), (vec![other], vec![child]));
    resolver.remove(child);
    resolver.attach(two, child);
    resolver.set_abs_frame(child, at(5.0));
    assert_eq!(moves(&mut resolver, two), [child], "destroyed and made again");
}
