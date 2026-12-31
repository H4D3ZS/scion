//! What a view shows at rest is what the motion engine says, whichever way the motion ended. Read from UIKit's own views.
//!
//! A row that a list gave to another item during a drag stood 400 points beside its place from then on: the host had put it back to
//! where it was, for a glide that was then called off. No test could see it, because every one of them asked the engine.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2_ui_kit::{NSObjectUIAccessibilityAction, UIView};
use scion_core::{
    ContentMode, Dimension, ImageSource, Insets, LayoutStyle, MotionRequest, NodeId, Signal, SpringConfig, Transform,
    UiContext, ZoomMotionConfig, request_motion,
};

use super::pressed::later;

/// The value of the variable for the copy that runs this.
pub const NAME: &str = "poses";

thread_local! {
    static MOVED: Cell<Option<Signal<bool>>> = const { Cell::new(None) };
    static NODES: RefCell<Vec<NodeId>> = const { RefCell::new(Vec::new()) };
    static VIEWS: RefCell<Vec<(&'static str, Retained<UIView>)>> = const { RefCell::new(Vec::new()) };
}

/// A box that lies 400 points further down, and is half as large again, once [`MOVED`] says so.
fn piece(cx: &mut UiContext<'_>, name: &'static str, column: f32, inside: impl FnOnce(&mut UiContext<'_>)) {
    let moved = MOVED.get().expect("the app was built");
    let id = cx
        .view(inside)
        .background(0xFF00_00FF)
        .with_native_view(move |view| {
            if let Some(view) = view.downcast_mut::<Retained<UIView>>() {
                VIEWS.with_borrow_mut(|views| views.push((name, view.clone())));
            }
        })
        .reactive(move |patch| {
            let moved = moved.get();
            let length = Dimension::Px(if moved && name == "box" { 75.0 } else { 50.0 });
            patch.set_layout(LayoutStyle {
                width: length,
                height: length,
                margin: Insets { top: if moved { 500.0 } else { 100.0 }, left: column, ..Insets::ZERO },
                ..LayoutStyle::default()
            });
        })
        .id();
    request_motion(MotionRequest::LayoutTransition { node: id, spring: SpringConfig::snappy() });
    NODES.with_borrow_mut(|nodes| nodes.push(id));
}

pub fn run() -> ! {
    scion_ios::run_ios_app(|rt| {
        rt.build(|cx| {
            MOVED.set(Some(cx.create_signal(false)));
            // In the app's own clock, so that a flush follows as after any handler.
            scion_core::after_ms(1500, move_them);
            scion_core::after_ms(1560, || {
                let landed = NODES.with_borrow(|nodes| nodes[2]);
                request_motion(MotionRequest::NoLayoutTransition { node: landed });
            });
            cx.screen(|cx| {
                cx.zstack(|cx| {
                    piece(cx, "called off", 0.0, |_| {});
                    piece(cx, "glides", 60.0, |_| {});
                    piece(cx, "landed on its way", 120.0, |_| {});
                    piece(cx, "box", 180.0, |cx| {
                        cx.view(|_| {})
                            .width(20.0)
                            .height(20.0)
                            .background(0x00FF_00FF)
                            .transform(Transform { translate_x: 30.0, scale_x: 0.5, scale_y: 0.5, ..Transform::default() })
                            .with_native_view(|view| {
                                if let Some(view) = view.downcast_mut::<Retained<UIView>>() {
                                    VIEWS.with_borrow_mut(|views| views.push(("declared", view.clone())));
                                }
                            });
                    });
                    let picture = cx
                        .image(ImageSource::Asset("none".into()))
                        .content_mode(ContentMode::Contain)
                        .a11y_label("A picture")
                        .width(50.0)
                        .height(50.0)
                        .with_native_view(|view| {
                            if let Some(view) = view.downcast_mut::<Retained<UIView>>() {
                                VIEWS.with_borrow_mut(|views| views.push(("zooms", view.clone())));
                            }
                        })
                        .id();
                    let config = ZoomMotionConfig::new().actions("Näher", "Zurück");
                    request_motion(MotionRequest::ZoomMotion { node: picture, config });
                })
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0));
            })
            .ignore_safe_area();
        });
    })
}

fn move_them() {
    MOVED.get().expect("the app was built").set(true);
    // As a list does with a row that turns up somewhere else.
    let called_off = NODES.with_borrow(|nodes| nodes[0]);
    request_motion(MotionRequest::NoLayoutTransition { node: called_off });
    request_motion(MotionRequest::LayoutTransition { node: called_off, spring: SpringConfig::snappy() });
    later(3000, look);
}

fn look() {
    VIEWS.with_borrow(|views| {
        assert_eq!(views.len(), 6, "every view was mounted");
        for (name, view) in views {
            let (shown, layer) = (view.transform(), view.layer().affineTransform());
            let rests = if *name == "declared" { [0.5, 0.5, 30.0, 0.0] } else { [1.0, 1.0, 0.0, 0.0] };
            for transform in [shown, layer] {
                let is = [transform.a, transform.d, transform.tx, transform.ty];
                assert!(is.iter().zip(rests).all(|(is, rests)| (is - rests).abs() < 0.01), "`{name}` is at {is:?} and rests at {rests:?}");
            }
            if *name == "zooms" {
                let actions = view.accessibilityCustomActions(objc2::MainThreadMarker::new().unwrap()).expect("for VoiceOver");
                let names: Vec<String> = actions.iter().map(|action| action.name().to_string()).collect();
                assert_eq!(names, ["Näher", "Zurück"]);
            }
        }
    });
    std::process::exit(0);
}
