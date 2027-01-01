//! What a view shows at rest is what the motion engine says, whichever way the motion ended. Read from UIKit's own views.
//!
//! A row that a list gave to another item during a drag stood 400 points beside its place from then on: the host had put it back to
//! where it was, for a glide that was then called off. No test could see it, because every one of them asked the engine.

use std::cell::{Cell, RefCell};
use std::time::Instant;

use objc2::rc::Retained;
use objc2_ui_kit::{NSObjectUIAccessibilityAction, UIControl, UIControlEvents, UIImageView, UIView, UIViewContentMode};
use scion_core::{
    ContainerKind, ContentMode, Dimension, ImageSource, Insets, LayoutStyle, MotionRequest, NodeId, Signal, SpringConfig, Transform,
    Preset, UiContext, ZoomMotionConfig, request_motion,
};

use super::pressed::later;

#[path = "../../../../benchmarks/perf/app/src/png.rs"]
mod png;

/// The value of the variable for the copy that runs this.
pub const NAME: &str = "poses";

thread_local! {
    static MOVED: Cell<Option<Signal<bool>>> = const { Cell::new(None) };
    /// How often the picture was looked at while its card was closing.
    static CLOSING: Cell<u32> = const { Cell::new(0) };
    /// How often the card that leaves was seen half gone.
    static FADING: Cell<u32> = const { Cell::new(0) };
    /// What the clock of the app said when the button was pressed last, and when that was.
    static PRESSED: Cell<Option<(u64, Instant)>> = const { Cell::new(None) };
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

/// A card whose key leaves the list, and that fades on its way out.
fn leaving(cx: &mut UiContext<'_>) {
    let moved = MOVED.get().expect("the app was built");
    cx.keyed(ContainerKind::VStack, move || if moved.get() { vec![] } else { vec![0u8] }, |cx, _| {
        let card = cx.view(|_| {}).width(40.0).height(40.0).background(0x00FF_00FF).with_native_view(|view| {
            if let Some(view) = view.downcast_mut::<Retained<UIView>>() {
                VIEWS.with_borrow_mut(|views| views.push(("leaves", view.clone())));
            }
        });
        request_motion(MotionRequest::Exit { node: card.id(), preset: Preset::FadeOut });
        card
    });
}

/// A card that closes from nearly a square to a strip, with a photograph over all of it.
fn closing(cx: &mut UiContext<'_>) {
    let moved = MOVED.get().expect("the app was built");
    let card = cx
        .view(|cx| {
            cx.image(ImageSource::Bytes(png::photo(3, 64)))
                .content_mode(ContentMode::Cover)
                .a11y_label("A photograph")
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0))
                .with_native_view(|view| {
                    if let Some(view) = view.downcast_mut::<Retained<UIView>>() {
                        VIEWS.with_borrow_mut(|views| views.push(("photograph", view.clone())));
                    }
                });
        })
        .reactive(move |patch| {
            let moved = moved.get();
            patch.set_layout(LayoutStyle {
                width: Dimension::Px(if moved { 80.0 } else { 120.0 }),
                height: Dimension::Px(if moved { 20.0 } else { 100.0 }),
                margin: Insets { top: 300.0, left: 20.0, ..Insets::ZERO },
                ..LayoutStyle::default()
            });
        })
        .id();
    request_motion(MotionRequest::LayoutTransition { node: card, spring: SpringConfig::gentle() });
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
                    closing(cx);
                    leaving(cx);
                    cx.button("What time is it")
                        .width(50.0)
                        .height(50.0)
                        .on_tap(|| PRESSED.set(Some((scion_core::now_ms(), Instant::now()))))
                        .with_native_view(|view| {
                            if let Some(view) = view.downcast_mut::<Retained<UIView>>() {
                                VIEWS.with_borrow_mut(|views| views.push(("asks", view.clone())));
                            }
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

/// Presses the button, and answers with the time of the app and of the world.
fn ask() -> (u64, Instant) {
    let button = VIEWS.with_borrow(|views| views.iter().find(|(name, _)| *name == "asks").expect("it was mounted").1.clone());
    PRESSED.set(None);
    button.downcast_ref::<UIControl>().expect("a button").sendActionsForControlEvents(UIControlEvents::TouchUpInside);
    PRESSED.get().expect("the app heard of it")
}

/// Nothing moves for most of these three seconds, so no frame is asked for. The clock of the app goes on all the same.
fn the_time_went_on(before: (u64, Instant)) {
    let (now, at) = ask();
    let (told, passed) = (u128::from(now - before.0), at.duration_since(before.1).as_millis());
    assert!(told.abs_diff(passed) < 200, "the app was told of {told} ms, and {passed} passed");
}

fn move_them() {
    later(20, || {
        let before = ask();
        later(2900, move || the_time_went_on(before));
    });
    MOVED.get().expect("the app was built").set(true);
    // As a list does with a row that turns up somewhere else.
    let called_off = NODES.with_borrow(|nodes| nodes[0]);
    request_motion(MotionRequest::NoLayoutTransition { node: called_off });
    request_motion(MotionRequest::LayoutTransition { node: called_off, spring: SpringConfig::snappy() });
    for ms in [40, 90, 150, 220, 300] {
        later(ms, on_its_way);
    }
    later(3000, look);
}

/// The photograph is square, so in a place that is wider than high all of its width is to be seen, and never a closer part.
fn on_its_way() {
    VIEWS.with_borrow(|views| {
        let (_, card) = views.iter().find(|(name, _)| *name == "leaves").expect("it was mounted");
        if card.superview().is_some() && (0.05..0.95).contains(&card.alpha()) {
            FADING.set(FADING.get() + 1);
        }
        let (_, view) = views.iter().find(|(name, _)| *name == "photograph").expect("it was mounted");
        let view = view.downcast_ref::<UIImageView>().expect("a picture");
        assert!(view.image().is_some(), "the photograph was decoded");
        let place = view.convertRect_toView(view.bounds(), None).size;
        if !(22.0..98.0).contains(&place.height) {
            return;
        }
        CLOSING.set(CLOSING.get() + 1);
        let part = view.layer().contentsRect();
        let high = place.height / place.width;
        assert!((part.size.width - 1.0).abs() < 0.01 && (part.size.height - high).abs() < 0.03, "{part:?} is seen in {place:?}");
        assert!((part.origin.y - (1.0 - part.size.height) / 2.0).abs() < 0.01, "from its middle: {part:?}");
        assert_eq!(view.contentMode(), UIViewContentMode::ScaleToFill, "that part fills the view");
    });
}

fn look() {
    VIEWS.with_borrow(|views| {
        assert_eq!(views.len(), 9, "every view was mounted");
        assert!(CLOSING.get() > 0, "nobody saw the card close");
        assert!(FADING.get() > 0, "nobody saw the card leave");
        for (name, view) in views {
            if *name == "leaves" {
                assert!(view.superview().is_none(), "it is gone");
                continue;
            }
            let (shown, layer) = (view.transform(), view.layer().affineTransform());
            let rests = if *name == "declared" { [0.5, 0.5, 30.0, 0.0] } else { [1.0, 1.0, 0.0, 0.0] };
            for transform in [shown, layer] {
                let is = [transform.a, transform.d, transform.tx, transform.ty];
                assert!(is.iter().zip(rests).all(|(is, rests)| (is - rests).abs() < 0.01), "`{name}` is at {is:?} and rests at {rests:?}");
            }
            if *name == "photograph" {
                let part = view.layer().contentsRect();
                assert!(part.origin.y == 0.0 && part.size.width == 1.0 && part.size.height == 1.0, "all of it again: {part:?}");
                assert_eq!(view.contentMode(), UIViewContentMode::ScaleAspectFill);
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
