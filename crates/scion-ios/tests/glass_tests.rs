//! What the iOS host promises about `scion:glass`, and the rules its mounter follows. UIKit itself
//! needs a device: these cover every decision made before it is called.

use scion_core::{ContainerKind, Corners, MutationOp, NodeId, Runtime, native};
use scion_ios::glass::{GlassLook, GlassMaterial, GlassShape, moves_taps, takes_taps};

/// An app that asks `supports(GLASS)` first used to be told no on the host with the real material.
#[test]
fn ios_declares_every_tag_its_mounter_acts_on() {
    let mounter = include_str!("../src/mounter.rs");
    let honoured: Vec<&str> =
        mounter.lines().filter_map(|line| line.strip_prefix("pub const TAG_")?.split('"').nth(1)).collect();
    assert!(honoured.contains(&native::GLASS), "{honoured:?}");
    native::declare(&scion_ios::native::DECLARED);
    for tag in honoured {
        assert!(native::supports(tag), "{tag}");
    }
    for material in ["scion:glass:clear", "scion:glass:thin", "scion:glass:thick"] {
        assert!(native::supports(material), "{material}");
    }
    assert!(!native::supports("scion:native:popover"), "nothing mounts it");
    native::declare(&[]);
}

/// What is declared belongs to the thread. `IosMounter::new` and the boot both hold a
/// `MainThreadMarker`, so whoever has a mounter has the declaration, if the app is built after it.
/// The blur of the versions before Liquid Glass is a system material too: no version is asked about.
#[test]
fn a_mounter_declares_and_the_app_is_built_after_it() {
    let mounter = include_str!("../src/mounter.rs");
    let (_, new) = mounter.split_once("pub fn new(root_container: Retained<UIView>, mtm: MainThreadMarker) -> Self {").unwrap();
    let before_it_exists = new.split_once("\n        Self {").unwrap().0;
    assert!(before_it_exists.contains("\n        scion_core::native::declare(&crate::native::DECLARED);"));
    let app = include_str!("../src/app.rs");
    let made = app.find("IosMounter::new(root_view.clone(), mtm)").expect("the boot makes the mounter");
    assert!(made < app.find("builder(&mut runtime);").expect("the boot builds the app"));
}

/// The benchmark's row is 64 points high with a radius of 18, and mounted as a capsule.
#[test]
fn rounded_glass_keeps_its_radius_and_only_a_full_one_is_a_capsule() {
    let all = Corners::ALL;
    assert_eq!(GlassShape::of(18.0, all, 390.0, 64.0), GlassShape::Fixed([18.0; 4]));
    assert_eq!(GlassShape::of(32.0, all, 390.0, 64.0), GlassShape::Capsule);
    assert_eq!(GlassShape::of(999.0, all, 390.0, 64.0), GlassShape::Capsule);
    assert_eq!(GlassShape::of(0.0, all, 390.0, 64.0), GlassShape::Fixed([0.0; 4]));
    // The same radius, after the node grew.
    assert_eq!(GlassShape::of(32.0, all, 390.0, 200.0), GlassShape::Fixed([32.0; 4]));
    // Taller than wide: a radius past half the width would pinch the corners.
    assert_eq!(GlassShape::of(40.0, all, 40.0, 200.0), GlassShape::Fixed([20.0; 4]));
}

#[test]
fn glass_rounds_only_the_corners_it_was_given() {
    assert_eq!(GlassShape::of(18.0, Corners::TOP, 390.0, 64.0), GlassShape::Fixed([18.0, 18.0, 0.0, 0.0]));
    assert_eq!(
        GlassShape::of(12.0, Corners::ALL.without(Corners::BOTTOM_RIGHT), 390.0, 64.0),
        GlassShape::Fixed([12.0, 12.0, 12.0, 0.0])
    );
    // A capsule would round the bottom as well.
    assert_eq!(GlassShape::of(40.0, Corners::TOP, 390.0, 64.0), GlassShape::Fixed([32.0, 32.0, 0.0, 0.0]));
}

/// iOS 26 has two styles, so the thickness is how much of the fill is left.
#[test]
fn each_material_lets_a_different_part_of_the_fill_through() {
    let tint = |tag: &str, fill| GlassMaterial::parse(tag).expect(tag).tint(fill);
    assert_eq!(tint("scion:glass:clear", 0x1020_30FF), Some(0x1020_303F));
    assert_eq!(tint("scion:glass:thin", 0x1020_30FF), Some(0x1020_3059));
    assert_eq!(tint("scion:glass", 0x1020_30FF), Some(0x1020_30A5));
    assert_eq!(tint("scion:glass:thick", 0x1020_30FF), Some(0x1020_30D8));
    assert_eq!(tint("scion:glass", 0x1020_3080), Some(0x1020_3053), "of the alpha it was given");
    assert_eq!(tint("scion:glass:thick", 0x1020_3000), None);
}

/// The contract's syntax: an option a host does not know is ignored, and the request still mounts.
#[test]
fn an_unknown_option_is_still_glass() {
    assert_eq!(GlassMaterial::parse("scion:glass:tinted"), Some(GlassMaterial::Regular));
    assert_eq!(GlassMaterial::parse("scion:glass:thin:tinted"), Some(GlassMaterial::Thin));
    assert_eq!(GlassMaterial::parse("scion:glassy"), None);
    assert_eq!(GlassMaterial::parse("scion:clip"), None);
}

#[test]
fn glass_answers_a_touch_only_when_something_in_it_can_be_tapped() {
    let mut rt = Runtime::new();
    let mut ids: Vec<NodeId> = Vec::new();
    rt.build(|cx| {
        cx.screen(|cx| {
            ids.push(cx.view(|cx| { cx.text("A plain header"); }).tag(native::GLASS).id());
            ids.push(cx.view(|_| {}).tag(native::GLASS).on_tap(|| {}).id());
            ids.push(cx.view(|cx| { cx.view(|cx| { cx.button("Home").on_tap(|| {}); }); }).tag(native::GLASS).id());
        });
    });
    assert_eq!(ids.iter().map(|&id| takes_taps(&rt, id)).collect::<Vec<_>>(), [false, true, true]);
    assert!(!takes_taps(&rt, NodeId::default()), "a node that is gone");
}

/// The arena is not complete when a view is created: rows of a keyed list come and go afterwards.
#[test]
fn a_tap_that_arrives_after_the_glass_is_noticed() {
    let mut rt = Runtime::new();
    let mut dock = NodeId::default();
    let items = rt.build(|cx| {
        let items = cx.create_signal(Vec::<u32>::new());
        cx.screen(|cx| {
            dock = cx
                .view(|cx| {
                    cx.keyed(ContainerKind::VStack, move || items.get(), |cx, _| cx.button("Tab").on_tap(|| {}));
                })
                .tag(native::GLASS)
                .id();
        });
        items
    });
    rt.flush_mutations();
    assert!(!takes_taps(&rt, dock));
    items.set(vec![1]);
    assert!(rt.flush_mutations().iter().any(moves_taps));
    assert!(takes_taps(&rt, dock));
    items.set(Vec::new());
    assert!(rt.flush_mutations().iter().any(moves_taps));
    assert!(!takes_taps(&rt, dock));
    assert!(!moves_taps(&MutationOp::SetText { id: dock, text: "Home".into() }));
}

/// The effect was built again for each `SetBackground`; two looks that compare equal cost nothing.
#[test]
fn the_same_fill_is_the_same_look() {
    let look = |fill, interactive| GlassLook::of(GlassMaterial::Regular, fill, 1.0, interactive, false);
    assert_eq!(look(0x1020_30FF, true), look(0x1020_30FF, true));
    assert_ne!(look(0x1020_30FF, true), look(0x1020_30FF, false));
    assert_eq!(look(0x1020_3000, false), GlassLook::Material { tint: None, interactive: false });
}

#[test]
fn reduce_transparency_leaves_nothing_to_see_through() {
    let look = |fill| GlassLook::of(GlassMaterial::Clear, fill, 1.0, true, true);
    assert_eq!(look(0x1020_3080), GlassLook::Solid(Some(0x1020_30FF)));
    assert_eq!(look(0x1020_3000), GlassLook::Solid(None), "no fill: the system's background");
}

/// UIKit has to be on a device to be asked, so this reads who asks it: every effect, corner and line
/// of glass goes through `mounter/glass.rs`, for each frame, animated or not.
#[test]
fn only_one_place_builds_glass_and_every_frame_reaches_it() {
    let mounter = include_str!("../src/mounter.rs");
    let glass = include_str!("../src/mounter/glass.rs");
    for effect in ["UIGlassEffect::effectWithStyle", "UIBlurEffect::effectWithStyle"] {
        assert_eq!((mounter.matches(effect).count(), glass.matches(effect).count()), (0, 1), "{effect}");
    }
    let body = |source: &'static str, name: &str| {
        let (_, rest) = source.split_once(&format!("fn {name}(")).expect("the function");
        rest.split_once("\n    }\n").expect("its end").0
    };
    assert!(body(mounter, "animate_frame").contains("glass.fit(frame.width, frame.height)"));
    assert!(body(include_str!("../src/mounter/surface.rs"), "fit_corners").contains("glass.fit(frame.width, frame.height)"));
    assert!(body(mounter, "apply_ops_inner").contains("self.settle_glass(ops, runtime)"));
    // Before the effect is built, not after.
    let render = body(glass, "render");
    assert!(render.find("== Some(look)").unwrap() < render.find("effectWithStyle").unwrap());
    // The line is one pixel of the system's own colour, not half a point of ours.
    assert!(glass.contains("UIColor::separatorColor()") && body(glass, "fit_hairline").contains("1.0 / CGFloat::from(self.scale"));
}

/// Android draws the border and the gradient an author puts on glass; iOS dropped them unsaid.
#[test]
fn paint_on_glass_is_drawn_or_refused_out_loud() {
    let surface = include_str!("../src/mounter/surface.rs");
    let (_, set_surface) = surface.split_once("fn set_surface(").unwrap();
    let set_surface = set_surface.split_once("\n    }\n").unwrap().0;
    assert!(!set_surface.contains("takes no paint"));
    // On the content, over the material: a layer under it would be hidden by the effect.
    assert!(set_surface.contains("glass.content.layer()"));
    assert!(set_surface.contains("glass.refuse_shadow()"));
    assert!(include_str!("../src/mounter.rs").contains("glass.set_border(border_width, border_rgba)"));
}

/// UIKit asks for no alpha below 1 on an effect view: glass comes and goes with its effect.
#[test]
fn glass_fades_by_its_effect_and_its_tint() {
    let look = |opacity, solid| GlassLook::of(GlassMaterial::Regular, 0x1020_30FF, opacity, true, solid);
    assert_eq!(look(0.0, false), GlassLook::Gone);
    assert_eq!(look(0.0, true), GlassLook::Gone);
    assert_eq!(look(0.5, false), GlassLook::Material { tint: Some(0x1020_3052), interactive: true });
    assert_eq!(look(1.0, false), GlassLook::Material { tint: Some(0x1020_30A5), interactive: true });
    assert_eq!(look(0.5, true), GlassLook::Solid(Some(0x1020_30FF)), "the content it is painted on fades");
}

/// The engine wrote its colour and radius on the effect view and its layer: over the material, and
/// where Liquid Glass does not take its corners from. The view of a departed node is glass as well.
#[test]
fn motion_reaches_glass_as_a_tint_and_a_shape() {
    let motion = include_str!("../src/mounter/motion.rs");
    let (_, batch) = motion.split_once("fn apply_motion_batch(").unwrap();
    let batch = batch.split_once("\n    }\n").unwrap().0;
    for call in ["glass.set_fill(frame.color_rgba)", "glass.morph(frame.corner_radius)", "ghost_glass.get("] {
        assert!(batch.contains(call), "{call}");
    }
}
