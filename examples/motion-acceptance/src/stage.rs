//! The view tree the scenarios act on.

use std::cell::{Cell, RefCell};

use scion_core::NodeId;
use scion_core::motion::{
    Channel, PanMotionAxis, PanMotionConfig, Preset, ReleasePhysics, ScrollMotionBinding, ScrollStop, SpringConfig,
};
use scion_core::motion_probe;
use scion_ui::prelude::{
    Dimension, Insets, LifecycleEvent, MotionModifiers, NodeBuilder, Runtime, ScrollAxis, Signal, UiContext, request_rebuild,
};

/// A view a scenario looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Header driven by the scroller.
    Header,
    /// The scroll container.
    Scroller,
    /// Card whose height a signal toggles, with a layout transition.
    Flip,
    /// Card below [`Role::Flip`], moved by it, with a layout transition.
    Mover,
    /// `FadeIn` entrance.
    FadeIn,
    /// `FadeInUp` entrance.
    FadeInUp,
    /// `SlideInRight` entrance.
    SlideIn,
    /// `ZoomIn` entrance.
    ZoomIn,
    /// Horizontal drag card with bounds and detents.
    Pan,
    /// Two-axis drag card whose axes snap to different detents.
    PanXy,
    /// The responsive grid.
    Grid,
    /// One of the grid's four cells.
    Cell(usize),
    /// One row of the add/remove list.
    Item(usize),
}

/// The four entrance cards.
pub const ENTRANCES: [Role; 4] = [Role::FadeIn, Role::FadeInUp, Role::SlideIn, Role::ZoomIn];
/// Travel of [`Role::FadeInUp`] (points).
pub const RISE: f32 = 24.0;
/// Travel of [`Role::SlideIn`] (points).
pub const SLIDE: f32 = 48.0;
/// Starting scale of [`Role::ZoomIn`].
pub const ZOOM: f32 = 0.85;
/// Heights of [`Role::Flip`].
pub const FLIP_HEIGHTS: (f32, f32) = (56.0, 140.0);
/// Drag range of [`Role::Pan`].
pub const PAN_BOUND: f32 = 150.0;
/// Detents of [`Role::Pan`].
pub const PAN_DETENTS: [f32; 3] = [-120.0, 0.0, 120.0];
/// Detents of [`Role::PanXy`].
pub const XY_DETENTS: ([f32; 2], [f32; 2]) = ([0.0, 90.0], [0.0, 30.0]);
/// Scroll offset at which the header mapping saturates.
pub const SCROLL_END: f32 = 160.0;
/// What the header shows at [`SCROLL_END`]: scale Y, opacity, translation Y.
pub const HEADER_END: (f32, f32, f32) = (0.75, 0.3, -24.0);
/// Narrowest grid cell: two columns on a phone, four on a tablet.
pub const CELL_MIN: f32 = 150.0;
/// Rows the list has unless a scenario changes it.
pub const DEFAULT_ITEMS: usize = 2;

thread_local! {
    // A rebuild makes a fresh runtime, so what must survive one lives here.
    static EPOCH: Cell<usize> = const { Cell::new(0) };
    static BUILDS: Cell<usize> = const { Cell::new(0) };
    static ITEMS: Cell<usize> = const { Cell::new(DEFAULT_ITEMS) };
    static ROLES: RefCell<Vec<(Role, NodeId)>> = const { RefCell::new(Vec::new()) };
    static HANDLES: Cell<Option<Handles>> = const { Cell::new(None) };
    static LIFECYCLE: RefCell<Vec<LifecycleEvent>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Copy)]
struct Handles {
    expanded: Signal<bool>,
    status: Signal<String>,
}

/// The node currently playing `role`.
pub fn node(role: Role) -> Option<NodeId> {
    ROLES.with(|r| r.borrow().iter().find(|(have, _)| *have == role).map(|(_, id)| *id))
}

/// Asks for a rebuild that replaces the content below the header, so every entrance there plays.
/// (Content a rebuild finds again is kept, and does not enter a second time.)
pub fn remount(items: usize) {
    EPOCH.with(|e| e.set(e.get() + 1));
    ITEMS.with(|n| n.set(items));
    request_rebuild();
}

/// Asks for a rebuild that only changes how many rows the list has.
pub fn set_items(items: usize) {
    ITEMS.with(|n| n.set(items));
    request_rebuild();
}

/// How many times the stage was built since launch.
pub fn builds() -> usize {
    BUILDS.with(Cell::get)
}

/// Grows or shrinks the flip card through a signal, which is a layout change without a rebuild.
pub fn set_expanded(expanded: bool) {
    if let Some(handles) = HANDLES.with(Cell::get) {
        handles.expanded.set(expanded);
    }
}

/// Shows `status` at the top of the screen.
pub fn set_status(status: String) {
    if let Some(handles) = HANDLES.with(Cell::get) {
        handles.status.set(status);
    }
}

/// Takes the lifecycle transitions the app received since the last call.
pub fn take_lifecycle() -> Vec<LifecycleEvent> {
    LIFECYCLE.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

/// Records lifecycle transitions; the store has no other state.
struct LifecycleLog;

impl scion_core::Bloc for LifecycleLog {
    type State = ();
    type Event = LifecycleEvent;

    fn reduce(_state: &mut (), event: LifecycleEvent) -> scion_core::Effect<LifecycleEvent> {
        LIFECYCLE.with(|l| l.borrow_mut().push(event));
        scion_core::Effect::none()
    }
}

/// Builds the stage and tells the host which views to read back.
pub fn build(rt: &mut Runtime) {
    BUILDS.with(|b| b.set(b.get() + 1));
    let handles = Handles {
        expanded: rt.create_signal(false),
        status: rt.create_signal("starting".to_string()),
    };
    HANDLES.with(|h| h.set(Some(handles)));
    let store = rt.create_store::<LifecycleLog>(());
    rt.on_lifecycle(store, Some);

    let mut roles: Vec<(Role, NodeId)> = Vec::new();
    rt.build(|cx| {
        cx.screen(|cx| tree(cx, handles, &mut roles));
    });
    motion_probe::watch(roles.iter().map(|(_, id)| *id).collect());
    ROLES.with(|r| *r.borrow_mut() = roles);
}

fn tree(cx: &mut UiContext<'_>, handles: Handles, roles: &mut Vec<(Role, NodeId)>) {
    let header = cx
        .vstack(|cx| {
            cx.text("Motion acceptance").font_size(17.0).font_weight(700).text_color(0xFFFFFFFF);
            cx.reactive_text(move || handles.status.get()).font_size(12.0).text_color(0xFFFFFFFF);
        })
        .gap(2.0)
        .padding(Insets::all(10.0))
        .background(0x3355FFFF)
        .width(Dimension::Percent(100.0))
        .id();
    roles.push((Role::Header, header));

    let scroller = cx.scroll_view(ScrollAxis::Vertical, |cx| {
        cx.vstack(|cx| {
            // Every second remount moves what is below by nine points, which shows on screen.
            if EPOCH.with(Cell::get) % 2 == 1 {
                cx.view(|_| {}).height(Dimension::Px(1.0));
            }
            let expanded = handles.expanded;
            let flip = card(cx, "flip", 0xDDE3F0FF)
                .layout_transition(SpringConfig::snappy())
                .reactive(move |patch| {
                    patch.set_min_height(if expanded.get() { FLIP_HEIGHTS.1 } else { FLIP_HEIGHTS.0 });
                })
                .id();
            roles.push((Role::Flip, flip));
            roles.push((Role::Mover, card(cx, "mover", 0xDDE3F0FF).layout_transition(SpringConfig::snappy()).id()));

            for (role, label, preset) in [
                (Role::FadeIn, "FadeIn", Preset::FadeIn),
                (Role::FadeInUp, "FadeInUp", Preset::FadeInUp(RISE)),
                (Role::SlideIn, "SlideInRight", Preset::SlideInRight(SLIDE)),
                (Role::ZoomIn, "ZoomIn", Preset::ZoomIn(ZOOM)),
            ] {
                roles.push((role, card(cx, label, 0xF1E9D8FF).entering(preset).id()));
            }

            let spring = ReleasePhysics::Spring(SpringConfig::snappy());
            let pan = PanMotionConfig::new(PanMotionAxis::X)
                .bounds_x(-PAN_BOUND, PAN_BOUND)
                .snap_x(PAN_DETENTS.to_vec())
                .release(spring);
            roles.push((Role::Pan, card(cx, "drag x", 0xE3D7F5FF).min_height(48.0).on_pan_motion(pan).id()));
            let xy = PanMotionConfig::new(PanMotionAxis::Both)
                .bounds_x(-PAN_BOUND, PAN_BOUND)
                .bounds_y(-60.0, 60.0)
                .snap_x(XY_DETENTS.0.to_vec())
                .snap_y(XY_DETENTS.1.to_vec())
                .release(spring);
            roles.push((Role::PanXy, card(cx, "drag x and y", 0xE3D7F5FF).min_height(48.0).on_pan_motion(xy).id()));

            let grid = cx
                .auto_grid(CELL_MIN, |cx| {
                    for i in 0..4 {
                        let cell = card(cx, "cell", 0xD5EBDDFF).id();
                        roles.push((Role::Cell(i), cell));
                    }
                })
                .gap(8.0)
                .width(Dimension::Percent(100.0))
                .id();
            roles.push((Role::Grid, grid));

            for i in 0..ITEMS.with(Cell::get) {
                let row = card(cx, "item", 0xE5E7EBFF)
                    .entering(Preset::FadeInUp(RISE))
                    .exiting(Preset::FadeOutDown(RISE))
                    .id();
                roles.push((Role::Item(i), row));
            }
            cx.view(|_| {}).height(Dimension::Px(320.0));
        })
        // A tag is what tells new content from content that stayed.
        .tag(format!("stage {}", EPOCH.with(Cell::get)))
        .gap(8.0)
        .padding(Insets::all(12.0))
        .width(Dimension::Percent(100.0));
    });
    let scroller = scroller
        .on_scroll_motion(ScrollMotionBinding::new(
            header,
            ScrollAxis::Vertical,
            vec![
                ScrollStop::new(Channel::ScaleY, vec![0.0, SCROLL_END], vec![1.0, HEADER_END.0]),
                ScrollStop::new(Channel::Opacity, vec![0.0, SCROLL_END], vec![1.0, HEADER_END.1]),
                ScrollStop::new(Channel::TranslateY, vec![0.0, SCROLL_END], vec![0.0, HEADER_END.2]),
            ],
        ))
        .id();
    roles.push((Role::Scroller, scroller));
}

fn card<'a>(cx: &'a mut UiContext<'_>, label: &str, color: u32) -> NodeBuilder<'a> {
    cx.vstack(|cx| {
        cx.text(label).font_size(12.0).text_color(0x111827FF);
    })
    .padding(Insets::all(8.0))
    .background(color)
    .corner_radius(8.0)
    .width(Dimension::Percent(100.0))
}
