use scion_core::{
    Align, ContentMode, Dimension, Frame, ImageSource, Insets, Justify, KeyboardBehavior, LayoutDirection,
    MutationOp, NodeId, Runtime, ScrollAxis, Size, SizeClass, TransitionSpec, Viewport,
};
use scion_layout::{LayoutEngine, MockTextMeasurer};

#[test]
fn taffy_tree_stays_in_one_to_one_sync_across_create_update_and_remove() {
    let mut rt = Runtime::new();
    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();

    let mut card_id = NodeId::default();
    let mut text_id = NodeId::default();

    rt.build(|cx| {
        cx.screen(|cx| {
            card_id = cx
                .vstack(|cx| {
                    text_id = cx.text("Synced node").id();
                })
                .id();
        });
    });

    let ops = engine.compute(&mut rt, &mut measurer);
    assert_eq!(engine.taffy_node_count(), rt.node_count());
    assert_eq!(engine.taffy_node_count(), 3);
    assert!(engine.taffy_node_for(card_id).is_some());
    assert!(engine.taffy_node_for(text_id).is_some());
    assert_eq!(ops.len(), 3);

    // Second compute with no changes emits zero MutationOps.
    assert!(engine.compute(&mut rt, &mut measurer).is_empty());

    // Remove the subtree and re-compute: TaffyTree shrinks 1:1 with SlotMap.
    assert!(rt.remove_node(card_id));
    let _ = engine.compute(&mut rt, &mut measurer);
    assert_eq!(engine.taffy_node_count(), rt.node_count());
    assert_eq!(engine.taffy_node_count(), 1);
    assert!(engine.taffy_node_for(card_id).is_none());
    assert!(engine.taffy_node_for(text_id).is_none());
    assert!(engine.frame(card_id).is_none());
}

#[test]
fn auto_grid_reflows_columns_from_375pt_phone_to_834pt_tablet() {
    let phone_vp = Viewport {
        width: 375.0,
        height: 812.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets::ZERO,
        keyboard_height: 0.0,
        ..Viewport::default()
    };
    assert_eq!(phone_vp.size_class(), SizeClass::Compact);

    let mut rt = Runtime::with_viewport(phone_vp);
    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();

    let mut cards = Vec::new();
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.auto_grid(180.0, |cx| {
                for i in 0..4 {
                    let card = cx
                        .view(|cx| {
                            cx.text(format!("Card {i}"));
                        })
                        .height(Dimension::Px(100.0))
                        .id();
                    cards.push(card);
                }
            })
            .gap(12.0)
            .width(Dimension::Percent(100.0));
        })
        .padding_all(16.0);
    });

    // Phone (375pt): inner width = 343pt -> 1 column (since 2 * 180 + 12 = 372 > 343).
    let _ = engine.compute(&mut rt, &mut measurer);
    let phone_frames: Vec<Frame> = cards.iter().map(|&id| engine.frame(id).unwrap()).collect();

    for (idx, frame) in phone_frames.iter().enumerate() {
        assert_eq!(frame.x, 16.0, "phone card {idx} should be in column 0");
        assert_eq!(frame.width, 343.0, "phone card {idx} should span full column");
        assert_eq!(frame.height, 100.0);
    }
    assert_eq!(phone_frames[0].y, 16.0);
    assert_eq!(phone_frames[1].y, 128.0); // 16 + 100 + 12
    assert_eq!(phone_frames[2].y, 240.0);
    assert_eq!(phone_frames[3].y, 352.0);

    // Tablet (834pt): inner width = 802pt -> 4 columns (4 * 180 + 3 * 12 = 756 <= 802).
    let tablet_vp = Viewport {
        width: 834.0,
        height: 1194.0,
        ..phone_vp
    };
    rt.set_viewport(tablet_vp);
    let tablet_ops = engine.compute(&mut rt, &mut measurer);
    assert!(!tablet_ops.is_empty());

    let tablet_frames: Vec<Frame> = cards.iter().map(|&id| engine.frame(id).unwrap()).collect();
    // All 4 cards should now sit on row 0 side-by-side!
    for (idx, frame) in tablet_frames.iter().enumerate() {
        assert_eq!(frame.y, 16.0, "tablet card {idx} should be on row 0");
        assert!(
            frame.width >= 180.0 && frame.width <= 200.0,
            "tablet card {idx} width {} should be ~191.5pt",
            frame.width
        );
    }
    assert!(tablet_frames[0].x < tablet_frames[1].x);
    assert!(tablet_frames[1].x < tablet_frames[2].x);
    assert!(tablet_frames[2].x < tablet_frames[3].x);
}

#[test]
fn screen_injects_safe_area_and_ime_keyboard_pad_bottom() {
    let vp = Viewport {
        width: 390.0,
        height: 844.0,
        scale_factor: 3.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets {
            top: 47.0,
            bottom: 34.0,
            left: 10.0,
            right: 10.0,
        },
        keyboard_height: 0.0,
        ..Viewport::default()
    };

    let mut rt = Runtime::with_viewport(vp);
    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();

    let mut body_id = NodeId::default();
    rt.build(|cx| {
        cx.screen(|cx| {
            body_id = cx.view(|_| {}).flex_grow(1.0).id();
        })
        .avoid_keyboard(KeyboardBehavior::PadBottom);
    });

    let _ = engine.compute(&mut rt, &mut measurer);
    let f_closed = engine.frame(body_id).unwrap();
    assert_eq!(f_closed.x, 10.0);
    assert_eq!(f_closed.y, 47.0);
    assert_eq!(f_closed.width, 370.0); // 390 - 10 - 10
    assert_eq!(f_closed.height, 763.0); // 844 - 47 - 34

    // Raise IME keyboard (302pt > 34pt safe_insets.bottom): bottom padding becomes 302pt.
    rt.set_viewport(Viewport {
        keyboard_height: 302.0,
        ..vp
    });
    let _ = engine.compute(&mut rt, &mut measurer);
    let f_open = engine.frame(body_id).unwrap();
    assert_eq!(f_open.y, 47.0);
    assert_eq!(f_open.height, 495.0); // 844 - 47 - 302

    // Verify `.ignore_safe_area()` disables safe_insets injection.
    let mut rt_raw = Runtime::with_viewport(vp);
    let mut engine_raw = LayoutEngine::new();
    let mut full_id = NodeId::default();
    rt_raw.build(|cx| {
        cx.screen(|cx| {
            full_id = cx.view(|_| {}).flex_grow(1.0).id();
        })
        .ignore_safe_area();
    });
    let _ = engine_raw.compute(&mut rt_raw, &mut measurer);
    let f_full = engine_raw.frame(full_id).unwrap();
    assert_eq!(
        f_full,
        Frame {
            x: 0.0,
            y: 0.0,
            width: 390.0,
            height: 844.0,
        }
    );
}

#[test]
fn font_scale_1_5_expands_text_and_buttons_without_overlap_or_clipping() {
    let base_vp = Viewport {
        width: 375.0,
        height: 812.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets::ZERO,
        keyboard_height: 0.0,
        ..Viewport::default()
    };

    let mut rt = Runtime::with_viewport(base_vp);
    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();

    let mut heading_id = NodeId::default();
    let mut body_id = NodeId::default();
    let mut button_id = NodeId::default();

    rt.build(|cx| {
        cx.screen(|cx| {
            heading_id = cx.text("Project Scion Native UI").font_size(24.0).id();
            body_id = cx
                .text("Dynamic Type automatically expands native text without clipping or sibling overlap.")
                .font_size(16.0)
                .id();
            button_id = cx.button("Continue").font_size(16.0).id();
        })
        .gap(8.0)
        .padding_all(16.0);
    });

    let _ = engine.compute(&mut rt, &mut measurer);
    let h1_1x = engine.frame(heading_id).unwrap();
    let body_1x = engine.frame(body_id).unwrap();
    let btn_1x = engine.frame(button_id).unwrap();

    // Increase OS Dynamic Type scale to 1.5x.
    rt.set_viewport(Viewport {
        font_scale: 1.5,
        ..base_vp
    });
    let _ = engine.compute(&mut rt, &mut measurer);
    let h1_15x = engine.frame(heading_id).unwrap();
    let body_15x = engine.frame(body_id).unwrap();
    let btn_15x = engine.frame(button_id).unwrap();

    // Heights must expand cleanly at 1.5x (never clipped to 1.0x height).
    assert!(h1_15x.height >= h1_1x.height * 1.49);
    assert!(body_15x.height >= body_1x.height * 1.49);
    assert!(btn_15x.height >= btn_1x.height * 1.49);

    // Zero vertical overlap between consecutive siblings.
    assert!(body_15x.y >= h1_15x.y + h1_15x.height + 7.5);
    assert!(btn_15x.y >= body_15x.y + body_15x.height + 7.5);

    // Every leaf stays within horizontal screen bounds.
    assert!(h1_15x.x + h1_15x.width <= base_vp.width);
    assert!(body_15x.x + body_15x.width <= base_vp.width);
    assert!(btn_15x.x + btn_15x.width <= base_vp.width);
}

#[test]
fn pixel_snapping_is_exact_at_2x_and_3x_scale_factors() {
    for scale in [2.0f32, 3.0f32] {
        let vp = Viewport {
            width: 100.0,
            height: 100.0,
            scale_factor: scale,
            font_scale: 1.0,
            dark_mode: false,
            safe_insets: Insets::ZERO,
            keyboard_height: 0.0,
            ..Viewport::default()
        };
        let mut rt = Runtime::with_viewport(vp);
        let mut engine = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();

        let mut cols = Vec::new();
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.hstack(|cx| {
                    for _ in 0..3 {
                        let id = cx
                            .view(|_| {})
                            .flex_grow(1.0)
                            .height(Dimension::Px(40.0))
                            .id();
                        cols.push(id);
                    }
                })
                .width(Dimension::Percent(100.0));
            });
        });

        let ops = engine.compute(&mut rt, &mut measurer);
        for op in &ops {
            if let MutationOp::SetFrame {
                x,
                y,
                width,
                height,
                ..
            } = *op
            {
                for v in [x, y, width, height] {
                    let scaled = v * scale;
                    assert!(
                        (scaled - scaled.round()).abs() < 1e-4,
                        "value {v} is not aligned to {scale}x physical pixels"
                    );
                }
            }
        }

        let f0 = engine.frame(cols[0]).unwrap();
        let f1 = engine.frame(cols[1]).unwrap();
        if (scale - 2.0).abs() < f32::EPSILON {
            // 100 / 3 = 33.3333 -> snapped at 2.0x = 33.5
            assert_eq!(f0.width, 33.5);
            assert_eq!(f1.x, 33.5);
        } else {
            // 100 / 3 = 33.3333 -> snapped at 3.0x = 100/3 (exact 100 physical pixels!)
            assert!((f0.width - (100.0 / 3.0)).abs() < 1e-5);
            assert!((f1.x - (100.0 / 3.0)).abs() < 1e-5);
        }
    }
}

#[test]
fn snapping_goes_to_the_nearest_pixel_in_both_places_that_do_it() {
    for (value, scale, snapped) in [
        (0.7f32, 1.0f32, 1.0f32),
        (0.2, 1.0, 0.0),
        (10.3, 2.0, 10.5),
        (10.2, 2.0, 10.0),
        (-0.7, 1.0, -1.0),
        (5.0, 0.0, 5.0),
    ] {
        let viewport = Viewport {
            scale_factor: scale,
            ..Viewport::default()
        };
        assert_eq!(scion_layout::snap_pixel(value, scale), snapped, "{value}");
        assert_eq!(viewport.snap(value), snapped, "{value}");
    }
}

#[test]
fn scroll_view_emits_content_size_and_no_duplicate_frame_ops_with_runtime() {
    let vp = Viewport {
        width: 375.0,
        height: 400.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets::ZERO,
        keyboard_height: 0.0,
        ..Viewport::default()
    };
    let mut rt = Runtime::with_viewport(vp);
    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();

    let mut scroll_id = NodeId::default();
    rt.build(|cx| {
        cx.screen(|cx| {
            scroll_id = cx
                .scroll_view(ScrollAxis::Vertical, |cx| {
                    for _ in 0..5 {
                        cx.view(|_| {})
                            .width(Dimension::Percent(100.0))
                            .height(Dimension::Px(80.0));
                    }
                })
                .gap(10.0)
                .width(Dimension::Percent(100.0))
                .height(Dimension::Px(200.0))
                .id();
        });
    });

    // Mount initial views first, then run layout.
    let _mount_ops = rt.flush_mutations();
    let layout_ops = engine.compute(&mut rt, &mut measurer);

    // 5 * 80 + 4 * 10 = 440pt tall scrollable content inside a 200pt viewport.
    assert!(layout_ops.contains(&MutationOp::SetContentSize {
        id: scroll_id,
        width: 375.0,
        height: 440.0,
    }));
    assert_eq!(
        engine.content_size(scroll_id),
        Some(Size {
            width: 375.0,
            height: 440.0,
        })
    );
    assert_eq!(
        rt.get_node(scroll_id).unwrap().content_size,
        Some(Size {
            width: 375.0,
            height: 440.0,
        })
    );

    // Runtime must NOT re-emit duplicate SetFrame/SetContentSize ops on the next flush.
    assert!(rt.flush_mutations().is_empty());
    assert!(engine.compute(&mut rt, &mut measurer).is_empty());
}

#[test]
fn zstack_overlap_and_deterministic_hit_testing() {
    let vp = Viewport {
        width: 300.0,
        height: 300.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets::ZERO,
        keyboard_height: 0.0,
        ..Viewport::default()
    };
    let mut rt = Runtime::with_viewport(vp);
    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();

    let mut screen_id = NodeId::default();
    let mut back_id = NodeId::default();
    let mut front_id = NodeId::default();
    let mut hidden_id = NodeId::default();

    rt.build(|cx| {
        screen_id = cx
            .screen(|cx| {
                cx.zstack(|cx| {
                    back_id = cx
                        .view(|_| {})
                        .width(Dimension::Px(200.0))
                        .height(Dimension::Px(200.0))
                        .id();
                    front_id = cx
                        .button("Tap me")
                        .width(Dimension::Px(100.0))
                        .height(Dimension::Px(50.0))
                        .id();
                    hidden_id = cx
                        .view(|_| {})
                        .width(Dimension::Px(200.0))
                        .height(Dimension::Px(200.0))
                        .hidden(true)
                        .id();
                })
                .align_items(Align::Start);
            })
            .id();
    });

    let _ = engine.compute(&mut rt, &mut measurer);
    let back_f = engine.frame(back_id).unwrap();
    let front_f = engine.frame(front_id).unwrap();
    assert_eq!(back_f.x, 0.0);
    assert_eq!(back_f.y, 0.0);
    assert_eq!(front_f.x, 0.0);
    assert_eq!(front_f.y, 0.0);

    // Point (50, 25) hits frontmost visible node (`front_id`), skipping `hidden_id`.
    assert_eq!(engine.hit_test(&rt, 50.0, 25.0), Some(front_id));
    // Point (150, 150) misses `front_id`, hits `back_id`.
    assert_eq!(engine.hit_test(&rt, 150.0, 150.0), Some(back_id));
    // Point (250, 250) misses the ZStack, hits the Screen background.
    assert_eq!(engine.hit_test(&rt, 250.0, 250.0), Some(screen_id));
    // Point outside viewport returns None.
    assert_eq!(engine.hit_test(&rt, 350.0, 10.0), None);
    assert_ne!(engine.hit_test(&rt, 10.0, 10.0), Some(hidden_id));
}

/// `justify_content` moves the columns of a grid, and the only column of a ZStack fills it: an icon that was asked into the
/// middle of its circle stood at the left edge, on every screen of both reference apps that has one.
#[test]
fn a_zstack_places_its_children_across_it() {
    use LayoutDirection::{Ltr, Rtl};
    for (justify, direction, x) in [
        (Justify::Start, Ltr, 0.0),
        (Justify::Center, Ltr, 11.0),
        (Justify::End, Ltr, 22.0),
        (Justify::Start, Rtl, 22.0),
        (Justify::Center, Rtl, 11.0),
        (Justify::End, Rtl, 0.0),
    ] {
        let mut rt = Runtime::with_viewport(Viewport { width: 300.0, height: 300.0, scale_factor: 1.0, direction, ..Viewport::default() });
        let (mut icon, mut behind, mut count) = (NodeId::default(), NodeId::default(), NodeId::default());
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.zstack(|cx| {
                    behind = cx.view(|_| {}).width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0)).id();
                    icon = cx.view(|_| {}).width(18.0).height(18.0).id();
                    count = cx.text("9").id();
                })
                .width(40.0)
                .height(40.0)
                .align_items(Align::Center)
                .justify_content(justify);
            });
        });
        let mut engine = LayoutEngine::new();
        let _ = engine.compute(&mut rt, &mut MockTextMeasurer::new());
        let at = |id| engine.relative_frame(id).map(|f| (f.x, f.y, f.width, f.height)).unwrap();
        assert_eq!(at(icon), (x, 11.0, 18.0, 18.0), "{justify:?} {direction:?}");
        assert_eq!(at(behind), (0.0, 0.0, 40.0, 40.0), "what fills the stack still does");
        let count = at(count);
        if justify == Justify::Center {
            assert!(count.2 < 40.0 && (count.0 + count.2 / 2.0 - 20.0).abs() <= 1.0, "a text is in the middle, too: {count:?}");
        } else if justify == Justify::Start {
            assert_eq!(count.2, 40.0, "stretched, as before");
        }
    }
}

#[test]
fn adaptive_stack_flips_across_320_375_834_and_readable_container_centers() {
    let base = Viewport {
        width: 320.0,
        height: 568.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets::ZERO,
        keyboard_height: 0.0,
        ..Viewport::default()
    };

    let mut rt = Runtime::with_viewport(base);
    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();

    let mut container_id = NodeId::default();
    let mut btn_a = NodeId::default();
    let mut btn_b = NodeId::default();
    let mut aspect_box = NodeId::default();

    rt.build(|cx| {
        cx.screen(|cx| {
            container_id = cx
                .readable_container(600.0, |cx| {
                    cx.adaptive_stack(360.0, |cx| {
                        btn_a = cx
                            .button("Primary Action")
                            .min_height(48.0)
                            .flex_grow(1.0)
                            .id();
                        btn_b = cx.button("Cancel").min_height(48.0).min_width(96.0).id();
                    })
                    .gap(12.0)
                    .width_pct(100.0);

                    aspect_box = cx.view(|_| {}).width(200.0).aspect_ratio(16.0 / 9.0).id();
                })
                .padding_all(16.0)
                .gap(12.0)
                .id();
        });
    });

    // 320pt (< 360pt): adaptive_stack stacks vertically.
    let _ = engine.compute(&mut rt, &mut measurer);
    let a_320 = engine.frame(btn_a).unwrap();
    let b_320 = engine.frame(btn_b).unwrap();
    assert_eq!(a_320.x, b_320.x);
    assert!(b_320.y >= a_320.y + a_320.height + 11.5);
    let box_f = engine.frame(aspect_box).unwrap();
    assert_eq!(box_f.width, 200.0);
    assert!((box_f.height - 112.5).abs() <= 0.5);

    // 375pt (>= 360pt): adaptive_stack switches to horizontal row.
    rt.set_viewport(Viewport {
        width: 375.0,
        height: 812.0,
        ..base
    });
    let _ = engine.compute(&mut rt, &mut measurer);
    let a_375 = engine.frame(btn_a).unwrap();
    let b_375 = engine.frame(btn_b).unwrap();
    assert_eq!(a_375.y, b_375.y);
    assert!(b_375.x >= a_375.x + a_375.width + 11.5);

    // 834pt tablet: readable_container caps width at 600pt and centers at x = (834 - 600)/2 = 117pt.
    rt.set_viewport(Viewport {
        width: 834.0,
        height: 1194.0,
        ..base
    });
    let _ = engine.compute(&mut rt, &mut measurer);
    let c_834 = engine.frame(container_id).unwrap();
    assert_eq!(c_834.width, 600.0);
    assert_eq!(c_834.x, 117.0);
    let a_834 = engine.frame(btn_a).unwrap();
    let b_834 = engine.frame(btn_b).unwrap();
    assert_eq!(a_834.y, b_834.y);
    assert!(b_834.x > a_834.x);
}

#[test]
fn landscape_side_notch_insets_and_hstack_min_width_zero_prevent_overflow() {
    // 1. Landscape 852x393 with 59pt Dynamic Island / cutout insets on both left & right.
    let landscape = Viewport {
        width: 852.0,
        height: 393.0,
        scale_factor: 3.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets {
            top: 0.0,
            bottom: 21.0,
            left: 59.0,
            right: 59.0,
        },
        keyboard_height: 0.0,
        ..Viewport::default()
    };
    let mut rt = Runtime::with_viewport(landscape);
    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();

    let mut content_id = NodeId::default();
    rt.build(|cx| {
        cx.screen(|cx| {
            content_id = cx.view(|_| {}).width_pct(100.0).height(100.0).id();
        });
    });
    let _ = engine.compute(&mut rt, &mut measurer);
    let cf = engine.frame(content_id).unwrap();
    assert_eq!(cf.x, 59.0);
    assert_eq!(cf.width, 734.0); // 852 - 59 - 59
    assert!(cf.x + cf.width <= 852.0 - 59.0 + 0.01);

    // 2. Narrow 320pt HStack with long Text + sibling Button: min_width=0 prevents overflow!
    let narrow = Viewport {
        width: 320.0,
        height: 568.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets::ZERO,
        keyboard_height: 0.0,
        ..Viewport::default()
    };
    let mut rt_narrow = Runtime::with_viewport(narrow);
    let mut engine_narrow = LayoutEngine::new();
    let mut text_id = NodeId::default();
    let mut button_id = NodeId::default();
    rt_narrow.build(|cx| {
        cx.screen(|cx| {
            cx.hstack(|cx| {
                text_id = cx
                    .text("This very long notification banner title must wrap instead of pushing the action button off-screen")
                    .font_size(16.0)
                    .flex_grow(1.0)
                    .id();
                button_id = cx
                    .button("Open")
                    .min_width(72.0)
                    .min_height(44.0)
                    .flex_shrink(0.0)
                    .id();
            })
            .gap(12.0)
            .width_pct(100.0);
        })
        .padding_all(16.0);
    });
    let _ = engine_narrow.compute(&mut rt_narrow, &mut measurer);
    let tf = engine_narrow.frame(text_id).unwrap();
    let bf = engine_narrow.frame(button_id).unwrap();
    assert!(
        bf.x + bf.width <= 320.0 - 16.0 + 0.5,
        "button overflowed narrow 320pt HStack: {bf:?}"
    );
    assert!(
        tf.x + tf.width <= bf.x + 0.5,
        "text overlapped sibling button: text={tf:?} button={bf:?}"
    );
    assert!(
        tf.height > 20.0,
        "text should wrap onto multiple lines inside constrained HStack: {tf:?}"
    );
}

#[test]
fn image_aspect_ratio_and_transition_spec_propagate_on_set_frame() {
    let vp = Viewport {
        width: 375.0,
        height: 812.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets::ZERO,
        keyboard_height: 0.0,
        ..Viewport::default()
    };
    let mut rt = Runtime::with_viewport(vp);
    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let spring = TransitionSpec::spring(300, 0.8, 0.35);

    let mut img_id = NodeId::default();
    rt.build(|cx| {
        cx.screen(|cx| {
            img_id = cx
                .image(ImageSource::Asset("hero.png".into()))
                .content_mode(ContentMode::Cover)
                .width(Dimension::Px(200.0))
                .aspect_ratio(16.0 / 9.0)
                .transition(spring)
                .id();
        });
    });

    let _ = rt.flush_mutations();
    let ops = engine.compute(&mut rt, &mut measurer);
    let frame = engine.frame(img_id).expect("image frame");
    assert_eq!(frame.width, 200.0);
    assert!((frame.height - 112.5).abs() <= 0.5, "got {frame:?}");
    assert!(ops.iter().any(|op| matches!(
        op,
        MutationOp::SetFrame { id, transition, .. } if *id == img_id && *transition == Some(spring)
    )));
}

#[test]
fn equal_column_row_uses_zero_flex_basis_regardless_of_text_length() {
    let vp = Viewport {
        width: 320.0,
        height: 568.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets::ZERO,
        keyboard_height: 0.0,
        ..Viewport::default()
    };
    let mut rt = Runtime::with_viewport(vp);
    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();

    let mut left_id = NodeId::default();
    let mut right_id = NodeId::default();
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.hstack(|cx| {
                left_id = cx
                    .vstack(|cx| {
                        cx.text("A").font_size(16.0);
                    })
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .id();
                right_id = cx
                    .vstack(|cx| {
                        // Every word of it fits half of the row: one that did not would get more (give_way_tests.rs).
                        cx.text("An unusually long product title that would otherwise dominate flex-basis: auto")
                            .font_size(16.0);
                    })
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .id();
            })
            .gap(12.0)
            .width(Dimension::Percent(100.0));
        })
        .padding_all(16.0);
    });

    let _ = engine.compute(&mut rt, &mut measurer);
    let left = engine.frame(left_id).expect("left column");
    let right = engine.frame(right_id).expect("right column");
    // Inner width = 320 - 32 = 288; two equal columns with 12pt gap = 138pt each.
    assert!((left.width - 138.0).abs() <= 0.5, "left={left:?}");
    assert!((right.width - 138.0).abs() <= 0.5, "right={right:?}");
    assert!(right.x + right.width <= 320.0 + 0.5, "right overflow: {right:?}");
}

#[test]
fn auto_grid_children_never_overflow_narrow_320pt_viewport() {
    let vp = Viewport {
        width: 320.0,
        height: 568.0,
        scale_factor: 2.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets::ZERO,
        keyboard_height: 0.0,
        ..Viewport::default()
    };
    let mut rt = Runtime::with_viewport(vp);
    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();

    let mut cards = Vec::new();
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.auto_grid(130.0, |cx| {
                for _ in 0..4 {
                    let id = cx
                        .vstack(|cx| {
                            cx.text("SuperLongUnbrokenProductIdentifierWithoutSpaces1234567890")
                                .font_size(16.0);
                        })
                        .width(Dimension::Percent(100.0))
                        .id();
                    cards.push(id);
                }
            })
            .gap(12.0)
            .width(Dimension::Percent(100.0));
        })
        .padding_all(16.0);
    });

    let _ = engine.compute(&mut rt, &mut measurer);
    for id in cards {
        let f = engine.frame(id).expect("card frame");
        assert!(
            f.x >= -0.5 && f.x + f.width <= 320.0 + 0.5,
            "card overflowed 320pt viewport: {f:?}"
        );
    }
}

#[test]
fn safe_area_ownership_tags() {
    use scion_layout::{SAFE_BOTTOM_TAG, SAFE_NO_BOTTOM_TAG, SAFE_TOP_TAG};
    let vp = Viewport {
        width: 375.0,
        height: 812.0,
        safe_insets: Insets { top: 47.0, bottom: 34.0, left: 0.0, right: 0.0 },
        ..Viewport::default()
    };
    let mut rt = Runtime::with_viewport(vp);
    let (top, bottom, dock) = rt.build(|cx| {
        let mut ids = (None, None, None);
        cx.screen(|cx| {
            ids.0 = Some(cx.view(|_| {}).tag(SAFE_TOP_TAG).width(Dimension::Percent(100.0)).id());
            cx.view(|_| {}).flex_grow(1.0);
            ids.2 = Some(
                cx.vstack(|cx| {
                    ids.1 = Some(cx.view(|_| {}).tag(SAFE_BOTTOM_TAG).width(Dimension::Percent(100.0)).id());
                })
                .width(Dimension::Percent(100.0))
                .id(),
            );
        })
        .tag(SAFE_NO_BOTTOM_TAG)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
        (ids.0.unwrap(), ids.1.unwrap(), ids.2.unwrap())
    });
    let mut layout = LayoutEngine::new();
    let _ = rt.flush_mutations();
    let _ = layout.compute(&mut rt, &mut MockTextMeasurer::new());
    let f = |id| layout.frame(id).expect("frame");
    assert_eq!(f(top).height, 47.0, "top spacer = live inset");
    assert_eq!(f(top).y, 47.0, "screen still owns top with safe-no-bottom");
    assert_eq!(f(bottom).height, 34.0);
    // The bottom bar reaches the physical bottom edge: the screen did not pad the bottom.
    assert!((f(dock).y + f(dock).height - 812.0).abs() < 0.5, "{:?}", f(dock));
}

#[test]
fn the_conditional_top_strip_fills_only_where_the_screen_left_it_to_the_page() {
    use scion_layout::{SAFE_SIDES_TAG, SAFE_TOP_IF_IMMERSIVE_TAG};
    // A component that pins a bar to the top edge — a parallax title bar, a floating toolbar —
    // has to keep the status bar clear on an immersive screen and must not do it twice anywhere
    // else. The strip is the same tag either way; the screen above it decides what it is worth.
    let vp = Viewport {
        width: 375.0,
        height: 812.0,
        safe_insets: Insets { top: 47.0, bottom: 34.0, left: 0.0, right: 0.0 },
        ..Viewport::default()
    };
    for (tag, strip, bar_y) in [(Some(SAFE_SIDES_TAG), 47.0, 0.0), (None, 0.0, 47.0)] {
        let mut rt = Runtime::with_viewport(vp);
        let (strip_id, bar_id) = rt.build(|cx| {
            let mut ids = (None, None);
            let screen = cx.screen(|cx| {
                ids.1 = Some(
                    cx.vstack(|cx| {
                        ids.0 = Some(
                            cx.view(|_| {})
                                .tag(SAFE_TOP_IF_IMMERSIVE_TAG)
                                .width(Dimension::Percent(100.0))
                                .id(),
                        );
                        cx.view(|_| {}).height(44.0).width(Dimension::Percent(100.0));
                    })
                    .align_self(Align::Start)
                    .width(Dimension::Percent(100.0))
                    .id(),
                );
            });
            let screen = match tag {
                Some(tag) => screen.tag(tag),
                None => screen,
            };
            screen.width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0));
            (ids.0.unwrap(), ids.1.unwrap())
        });
        let mut layout = LayoutEngine::new();
        let _ = rt.flush_mutations();
        let _ = layout.compute(&mut rt, &mut MockTextMeasurer::new());
        let f = |id| layout.frame(id).expect("frame");
        assert_eq!(f(strip_id).height, strip, "screen tagged {tag:?}");
        assert_eq!(f(bar_id).y, bar_y, "the bar itself, under a screen tagged {tag:?}");
        // Either way the title ends up below the status bar, which is the whole point.
        assert!(f(bar_id).y + f(strip_id).height >= vp.safe_insets.top - 0.5);
    }
}

#[test]
fn a_slider_fills_its_place_and_a_switch_or_spinner_keeps_its_size() {
    let viewport = Viewport {
        width: 375.0,
        height: 812.0,
        scale_factor: 2.0,
        safe_insets: Insets::ZERO,
        ..Viewport::default()
    };
    let mut rt = Runtime::with_viewport(viewport);
    let level = rt.create_signal(0.5);
    let on = rt.create_signal(true);
    let mut ids = Vec::new();
    rt.build(|cx| {
        cx.screen(|cx| {
            ids.push(cx.slider(level, 0.0..=1.0).id());
            ids.push(cx.switch(on).id());
            ids.push(cx.spinner().id());
            cx.hstack(|cx| {
                cx.view(|_| {}).width(60.0).height(80.0);
                ids.push(cx.slider(level, 0.0..=1.0).id());
                ids.push(cx.switch(on).id());
            })
            .gap(8.0);
            cx.vstack(|cx| {
                ids.push(cx.slider(level, 0.0..=1.0).id());
                ids.push(cx.switch(on).id());
            })
            .align_items(Align::Center);
            cx.zstack(|cx| {
                ids.push(cx.spinner().id());
            })
            .align_items(Align::Center)
            .height(100.0);
            // No room: the slider gives way before it is pushed off, and stays usable.
            cx.hstack(|cx| {
                cx.view(|_| {}).width(250.0).height(10.0).flex_shrink(0.0);
                ids.push(cx.slider(level, 0.0..=1.0).id());
            });
        })
        .padding_all(10.0);
    });
    let mut engine = LayoutEngine::new();
    let _ = engine.compute(&mut rt, &mut MockTextMeasurer::new());
    let at: Vec<_> = ids
        .iter()
        .map(|&id| engine.relative_frame(id).map(|f| (f.x, f.y, f.width, f.height)).unwrap())
        .collect();
    assert_eq!(at[0], (10.0, 10.0, 355.0, 48.0), "a slider in a column is as wide as it");
    assert_eq!(at[1], (10.0, 58.0, 52.0, 32.0), "a switch is not stretched");
    assert_eq!(at[2], (10.0, 90.0, 24.0, 24.0));
    // 355 less the box, the switch and two gaps.
    assert_eq!((at[3].0, at[3].2), (68.0, 227.0), "a slider in a row takes what is left");
    assert_eq!(at[4], (303.0, 24.0, 52.0, 32.0), "a switch in a stretched row is centred in it");
    assert_eq!((at[5].0, at[5].2), (0.0, 355.0));
    assert_eq!(at[6].0, 151.5);
    assert_eq!((at[7].0, at[7].1), (165.5, 38.0), "a spinner over something is centred on it");
    assert_eq!((at[8].0, at[8].2), (250.0, 105.0));

    // Moving a slider changes no size, so it lays out nothing.
    rt.enter(|| level.set(0.9));
    let _ = rt.flush_mutations();
    assert_eq!(engine.compute(&mut rt, &mut MockTextMeasurer::new()), Vec::new());
}

/// The mock takes 0.6 em for a letter, so at 20 points a letter is 12 points wide.
fn wrapping_row(width: f32, name: &str, amount: &str) -> (Frame, Frame) {
    let mut rt = Runtime::with_viewport(Viewport { width, height: 800.0, safe_insets: Insets::ZERO, ..Viewport::default() });
    let (mut left, mut right) = (NodeId::default(), NodeId::default());
    rt.build(|cx| {
        cx.hstack(|cx| {
            left = cx
                .vstack(|cx| {
                    cx.text(name).font_size(20.0);
                })
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
                .id();
            right = cx.text(amount).font_size(20.0).id();
        })
        .flex_wrap(true)
        .gap(8.0)
        .width(Dimension::Percent(100.0));
    });
    let mut engine = LayoutEngine::new();
    let _ = engine.compute(&mut rt, &mut MockTextMeasurer::new());
    (engine.frame(left).expect("laid out"), engine.frame(right).expect("laid out"))
}

#[test]
fn a_row_that_wraps_gives_way_before_a_word_breaks() {
    // "Entertainment" is 156 points and "$12.00" is 72: with the gap, 236.
    let (name, amount) = wrapping_row(236.0, "Entertainment and more", "$12.00");
    assert_eq!((name.width, amount.y), (156.0, 0.0), "the longest word fits beside the amount");
    let (name, amount) = wrapping_row(230.0, "Entertainment and more", "$12.00");
    assert_eq!(name.width, 230.0, "a line of its own, and all of it");
    assert!(amount.y > name.y && amount.x == 0.0 && amount.width == 72.0, "{amount:?}");
    // A word wider than the screen has to break, and must not push the row over the edge.
    let (name, _) = wrapping_row(120.0, "Entertainment", "$12.00");
    assert_eq!(name.width, 120.0);
}

#[test]
fn growing_children_of_a_row_that_wraps_are_equal_until_a_word_needs_more() {
    let widths = |width: f32| {
        let mut rt = Runtime::with_viewport(Viewport { width, height: 800.0, safe_insets: Insets::ZERO, ..Viewport::default() });
        let mut ids = Vec::new();
        rt.build(|cx| {
            cx.hstack(|cx| {
                for label in ["Cash", "Checking", "Investments"] {
                    let button = cx.button(label).font_size(20.0).padding(Insets::ZERO).padding(Insets::symmetric(1.0, 4.0));
                    ids.push(button.flex_grow(1.0).min_width(Dimension::Px(0.0)).id());
                }
            })
            .flex_wrap(true)
            .width(Dimension::Percent(100.0));
        });
        let mut engine = LayoutEngine::new();
        let _ = engine.compute(&mut rt, &mut MockTextMeasurer::new());
        ids.iter().map(|id| engine.frame(*id).expect("laid out")).map(|f| (f.width, f.y > 0.0)).collect::<Vec<_>>()
    };
    assert_eq!(widths(600.0), [(200.0, false); 3], "a third each");
    // 56, 104 and 140 points at least: 300 in one line, and the last two below each other at 200.
    let tight = widths(310.0);
    assert!(tight.iter().all(|(_, below)| !below) && tight[2].0 >= 140.0, "{tight:?}");
    let narrow = widths(200.0);
    assert_eq!([narrow[0].1, narrow[1].1, narrow[2].1], [false, false, true], "{narrow:?}");
    assert_eq!(narrow[2].0, 200.0);
}

#[test]
fn a_child_that_must_not_be_pressed_says_so_only_where_a_row_can_wrap() {
    let mut rt = Runtime::with_viewport(Viewport { width: 100.0, height: 800.0, safe_insets: Insets::ZERO, ..Viewport::default() });
    let mut name = NodeId::default();
    rt.build(|cx| {
        cx.hstack(|cx| {
            name = cx.text("Entertainment").font_size(20.0).flex_grow(1.0).min_width(Dimension::Px(0.0)).id();
            cx.view(|_| {}).width(Dimension::Px(60.0)).height(Dimension::Px(10.0)).flex_shrink(0.0);
        })
        .width(Dimension::Percent(100.0));
    });
    let mut engine = LayoutEngine::new();
    let _ = engine.compute(&mut rt, &mut MockTextMeasurer::new());
    assert_eq!(engine.frame(name).expect("laid out").width, 40.0, "as before: the other child stays on the screen");
}

/// Four tiles with padding: the longest word of each stays whole in every line they make.
#[test]
fn padded_tiles_of_a_row_that_wraps_keep_their_words() {
    for width in (260..=420).step_by(4) {
        let mut rt = Runtime::with_viewport(Viewport { width: width as f32, height: 900.0, font_scale: 2.0, safe_insets: Insets::ZERO, ..Viewport::default() });
        let mut texts = Vec::new();
        rt.build(|cx| {
            cx.hstack(|cx| {
                for label in ["Continental", "Collector", "Organised", "Planner"] {
                    cx.vstack(|cx| texts.push((label, cx.text(label).font_size(11.0).font_weight(700).id())))
                        .align_items(Align::Center)
                        .padding(Insets::all(12.0))
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                }
            })
            .flex_wrap(true)
            .gap(8.0)
            .width(Dimension::Percent(100.0));
        });
        let mut engine = LayoutEngine::new();
        let _ = engine.compute(&mut rt, &mut MockTextMeasurer::new());
        for (label, id) in texts {
            let frame = engine.frame(id).expect("laid out");
            let whole = label.len() as f32 * 22.0 * 0.63;
            assert!(frame.width + 0.5 >= whole, "{label} at {width}: {} of {whole}", frame.width);
        }
    }
}
