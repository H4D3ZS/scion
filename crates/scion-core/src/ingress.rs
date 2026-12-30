//! What a native callback brings while the host's app state is busy.
//!
//! A host keeps its runtime, layout engine and mounter in one cell, and the callback that flushes
//! holds that cell until every native mutation of the frame is applied. UIKit and Android call back
//! from inside that work: `setContentOffset:` runs `scrollViewDidScroll:` before it returns,
//! `View.scrollTo` tells its scroll listener, a trait or layout pass reaches the view controller. Such
//! a call cannot borrow the cell again. What it brings waits in an [`Ingress`], and [`HostCell::with`]
//! delivers it as soon as the flush that was running lets go of the state: in order, and again for
//! what the delivery itself brings, up to [`HostCell::MAX_ROUNDS`] times in one go. Whatever is left
//! after that stays pending; the host keeps its frame pump awake while [`HostCell::pending`] is true
//! and delivers it on the next frame.
//!
//! Kinds of input, and what waiting does to them:
//!
//! - **Ordered**: handler events and lifecycle changes are delivered in the order they came.
//! - **Latest wins**: a keyboard height, a font scale, the reduced-motion switch and a request to
//!   read the viewport again replace the one before them. A viewport request carries at most the
//!   size a rotation announced; the latest request decides, since the later a callback, the newer
//!   what it reads.
//! - **Flags**: a trait or display change is noted once however many times it came.
//! - **Samples**: scroll-linked motion offsets are kept in order; the engine takes the last one of a
//!   node for its frame.
//!
//! Overflow: the ordered event queue keeps the newest [`Ingress::CAP_EVENTS`]; what it dropped is
//! counted in [`Ingress::dropped_events`] for the host to report. Samples and the other queues are
//! bounded by what one frame can produce.
//!
//! The invariant every host upholds with this: no native callback borrows the app state while a
//! flush holds it, no required state transition is lost because of that, and no delivery runs a
//! flush from inside a flush.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use crate::{EventPayload, HandlerId, LifecycleEvent, NodeId, PanSample, Viewport, ZoomInput};

thread_local! {
    /// The native mutation a host is applying now, for the diagnostics of what comes back in.
    static APPLYING: Cell<&'static str> = const { Cell::new("") };
}

/// Names the native mutation being applied (`""` when none); hosts set it around their apply loops.
pub fn set_applying(what: &'static str) {
    APPLYING.with(|cell| cell.set(what));
}

/// The native mutation being applied now, or `""`.
#[must_use]
pub fn applying() -> &'static str {
    APPLYING.with(Cell::get)
}

/// A scroll-linked motion offset of one node, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollSample {
    /// The scroll container.
    pub node: NodeId,
    /// Its horizontal offset.
    pub x: f32,
    /// Its vertical offset.
    pub y: f32,
}

/// The host should read the viewport again, with the size a rotation announced if one did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewportRequest {
    /// The size the next layout will have, when the callback knew it before the view did.
    pub override_size: Option<(f32, f32)>,
}

/// Input that waits for the end of a flush. See the module documentation for what each kind keeps.
#[derive(Debug, Default)]
pub struct Ingress {
    events: VecDeque<(HandlerId, EventPayload)>,
    lifecycle: Vec<LifecycleEvent>,
    scroll_samples: Vec<ScrollSample>,
    pan_samples: Vec<PanSample>,
    zoom_inputs: Vec<ZoomInput>,
    keyboard_height: Option<f32>,
    font_scale: Option<f32>,
    reduce_motion: Option<bool>,
    viewport: Option<ViewportRequest>,
    viewport_value: Option<Viewport>,
    traits: bool,
    display: bool,
    dropped_events: u32,
}

impl Ingress {
    /// How many handler events wait at most; beyond that the oldest are dropped and counted.
    pub const CAP_EVENTS: usize = 1024;

    /// An empty ingress.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            events: VecDeque::new(),
            lifecycle: Vec::new(),
            scroll_samples: Vec::new(),
            pan_samples: Vec::new(),
            zoom_inputs: Vec::new(),
            keyboard_height: None,
            font_scale: None,
            reduce_motion: None,
            viewport: None,
            viewport_value: None,
            traits: false,
            display: false,
            dropped_events: 0,
        }
    }

    /// A handler event, after every event before it.
    pub fn push_event(&mut self, handler: HandlerId, payload: EventPayload) {
        if self.events.len() >= Self::CAP_EVENTS {
            self.events.pop_front();
            self.dropped_events = self.dropped_events.saturating_add(1);
        }
        self.events.push_back((handler, payload));
    }

    /// A lifecycle change, after every one before it.
    pub fn push_lifecycle(&mut self, event: LifecycleEvent) {
        self.lifecycle.push(event);
    }

    /// A scroll-linked offset, after every sample before it.
    pub fn push_scroll_sample(&mut self, sample: ScrollSample) {
        self.scroll_samples.push(sample);
    }

    /// A pan recognizer sample, after every sample before it.
    pub fn push_pan_sample(&mut self, sample: PanSample) {
        self.pan_samples.push(sample);
    }

    /// What fingers did to a view that zooms, after everything before it.
    pub fn push_zoom_input(&mut self, input: ZoomInput) {
        self.zoom_inputs.push(input);
    }

    /// The whole viewport, as a host that reads it in one callback has it; the latest wins.
    pub fn set_viewport(&mut self, viewport: Viewport) {
        self.viewport_value = Some(viewport);
    }

    /// The keyboard's height; the latest wins.
    pub fn set_keyboard_height(&mut self, height: f32) {
        self.keyboard_height = Some(height);
    }

    /// The system font scale; the latest wins.
    pub fn set_font_scale(&mut self, scale: f32) {
        self.font_scale = Some(scale);
    }

    /// The reduced-motion switch; the latest wins.
    pub fn set_reduce_motion(&mut self, reduced: bool) {
        self.reduce_motion = Some(reduced);
    }

    /// Read the viewport again; the latest request wins.
    pub fn request_viewport(&mut self, override_size: Option<(f32, f32)>) {
        self.viewport = Some(ViewportRequest { override_size });
    }

    /// The trait environment changed (appearance, size class, screen).
    pub fn note_traits(&mut self) {
        self.traits = true;
    }

    /// The display or power state changed.
    pub fn note_display(&mut self) {
        self.display = true;
    }

    /// Whether nothing waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
            && self.lifecycle.is_empty()
            && self.scroll_samples.is_empty()
            && self.pan_samples.is_empty()
            && self.zoom_inputs.is_empty()
            && self.keyboard_height.is_none()
            && self.font_scale.is_none()
            && self.reduce_motion.is_none()
            && self.viewport.is_none()
            && self.viewport_value.is_none()
            && !self.traits
            && !self.display
    }

    /// Forgets what named the tree a rebuild replaced: handler events, whose ids the new tree
    /// reissues, and scroll samples of nodes that are gone. Settings and lifecycle stay.
    pub fn forget_tree_input(&mut self) {
        self.events.clear();
        self.scroll_samples.clear();
        self.pan_samples.clear();
        self.zoom_inputs.clear();
    }

    /// Forgets everything and keeps the buffers for the next frame.
    pub fn clear(&mut self) {
        self.events.clear();
        self.lifecycle.clear();
        self.scroll_samples.clear();
        self.pan_samples.clear();
        self.zoom_inputs.clear();
        self.keyboard_height = None;
        self.font_scale = None;
        self.reduce_motion = None;
        self.viewport = None;
        self.viewport_value = None;
        self.traits = false;
        self.display = false;
    }

    /// The handler events, oldest first.
    pub fn drain_events(&mut self) -> impl Iterator<Item = (HandlerId, EventPayload)> + '_ {
        self.events.drain(..)
    }

    /// The lifecycle changes, oldest first.
    pub fn drain_lifecycle(&mut self) -> impl Iterator<Item = LifecycleEvent> + '_ {
        self.lifecycle.drain(..)
    }

    /// The scroll samples, oldest first.
    pub fn drain_scroll_samples(&mut self) -> impl Iterator<Item = ScrollSample> + '_ {
        self.scroll_samples.drain(..)
    }

    /// What fingers did to views that zoom, oldest first.
    pub fn drain_zoom_inputs(&mut self) -> impl Iterator<Item = ZoomInput> + '_ {
        self.zoom_inputs.drain(..)
    }

    /// The pan samples, oldest first.
    pub fn drain_pan_samples(&mut self) -> impl Iterator<Item = PanSample> + '_ {
        self.pan_samples.drain(..)
    }

    /// The latest whole viewport, once.
    pub fn take_viewport_value(&mut self) -> Option<Viewport> {
        self.viewport_value.take()
    }

    /// The latest keyboard height, once.
    pub fn take_keyboard_height(&mut self) -> Option<f32> {
        self.keyboard_height.take()
    }

    /// The latest font scale, once.
    pub fn take_font_scale(&mut self) -> Option<f32> {
        self.font_scale.take()
    }

    /// The latest reduced-motion switch, once.
    pub fn take_reduce_motion(&mut self) -> Option<bool> {
        self.reduce_motion.take()
    }

    /// The latest viewport request, once.
    pub fn take_viewport(&mut self) -> Option<ViewportRequest> {
        self.viewport.take()
    }

    /// Whether traits changed, once.
    pub fn take_traits(&mut self) -> bool {
        std::mem::take(&mut self.traits)
    }

    /// Whether the display changed, once.
    pub fn take_display(&mut self) -> bool {
        std::mem::take(&mut self.display)
    }

    /// How many handler events overflowed since the last [`Self::take_dropped_events`].
    pub fn take_dropped_events(&mut self) -> u32 {
        std::mem::take(&mut self.dropped_events)
    }

    /// How many handler events wait.
    #[must_use]
    pub fn event_count(&self) -> usize {
        self.events.len()
    }
}

/// The app state takes what waited and flushes, with whatever context its platform needs (a JNI
/// environment, a main-thread marker, nothing).
pub trait IngressSink<C> {
    /// What a delivery can fail with.
    type Error;

    /// Delivers `pending` into the state and flushes once. Called with the state borrowed, so a
    /// callback it causes finds [`HostCell::with`] busy and leaves its input for the next round.
    fn absorb(&mut self, ctx: &mut C, pending: &mut Ingress) -> Result<(), Self::Error>;
}

/// [`HostCell::with`] was called while the state was borrowed: from inside a flush.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Busy;

/// Why [`HostCell::with`] did not run or did not finish.
#[derive(Debug, PartialEq, Eq)]
pub enum WithError<E> {
    /// A flush holds the state; leave the input in [`HostCell::ingress`].
    Busy,
    /// A delivery after the closure failed.
    Sink(E),
}

/// One host's app state, and the input that waits while it is borrowed.
///
/// The state can only be reached through [`Self::with`], which delivers the ingress once the
/// closure returns and the borrow ends, so a native callback has two outcomes and no third: it
/// borrows the state, or it leaves its input in the ingress.
pub struct HostCell<S> {
    state: RefCell<Option<S>>,
    ingress: RefCell<Ingress>,
    scratch: RefCell<Ingress>,
    draining: Cell<bool>,
}

impl<S> Default for HostCell<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S> HostCell<S> {
    /// How many times one [`Self::with`] delivers what its own deliveries brought.
    pub const MAX_ROUNDS: usize = 4;

    /// An empty cell.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: RefCell::new(None),
            ingress: RefCell::new(Ingress::new()),
            scratch: RefCell::new(Ingress::new()),
            draining: Cell::new(false),
        }
    }

    /// Puts `state` in; the one before comes out. Pending input stays for the new state.
    pub fn install(&self, state: S) -> Result<Option<S>, Busy> {
        let mut slot = self.state.try_borrow_mut().map_err(|_| Busy)?;
        Ok(slot.replace(state))
    }

    /// Takes the state out and forgets the pending input, which was for it.
    pub fn uninstall(&self) -> Result<Option<S>, Busy> {
        let mut slot = self.state.try_borrow_mut().map_err(|_| Busy)?;
        self.ingress.borrow_mut().clear();
        Ok(slot.take())
    }

    /// Whether a state is installed (true while one is borrowed).
    #[must_use]
    pub fn is_installed(&self) -> bool {
        self.state.try_borrow().map_or(true, |slot| slot.is_some())
    }

    /// Whether a flush holds the state now.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.state.try_borrow_mut().is_err()
    }

    /// Whether input waits for the next [`Self::with`] or frame.
    #[must_use]
    pub fn pending(&self) -> bool {
        self.ingress.try_borrow().is_ok_and(|ingress| !ingress.is_empty())
    }

    /// Leaves input for the state; always possible, also from inside a flush.
    pub fn ingress<R>(&self, f: impl FnOnce(&mut Ingress) -> R) -> R {
        f(&mut self.ingress.borrow_mut())
    }

    /// Reads the state without delivering anything; busy while a flush holds it.
    pub fn read<R>(&self, f: impl FnOnce(&S) -> R) -> Result<Option<R>, Busy> {
        let slot = self.state.try_borrow().map_err(|_| Busy)?;
        Ok(slot.as_ref().map(f))
    }

    /// Runs `f` on the state, then delivers what waited, round by round, until nothing waits or
    /// [`Self::MAX_ROUNDS`] is reached. `Ok(None)` when no state is installed.
    pub fn with<C, R>(&self, ctx: &mut C, f: impl FnOnce(&mut S, &mut C) -> R) -> Result<Option<R>, WithError<S::Error>>
    where
        S: IngressSink<C>,
    {
        let result = {
            let mut slot = self.state.try_borrow_mut().map_err(|_| WithError::Busy)?;
            let Some(state) = slot.as_mut() else {
                return Ok(None);
            };
            f(state, ctx)
        };
        self.drain(ctx).map_err(WithError::Sink)?;
        Ok(Some(result))
    }

    /// Delivers what waits, without running anything first: for a frame pump that found
    /// [`Self::pending`] true.
    pub fn deliver<C>(&self, ctx: &mut C) -> Result<(), WithError<S::Error>>
    where
        S: IngressSink<C>,
    {
        if self.is_busy() {
            return Err(WithError::Busy);
        }
        self.drain(ctx).map_err(WithError::Sink)
    }

    fn drain<C>(&self, ctx: &mut C) -> Result<(), S::Error>
    where
        S: IngressSink<C>,
    {
        // A delivery that calls `with` again (a flush from inside a flush) must not drain again.
        if self.draining.replace(true) {
            return Ok(());
        }
        let outcome = self.drain_rounds(ctx);
        self.draining.set(false);
        outcome
    }

    fn drain_rounds<C>(&self, ctx: &mut C) -> Result<(), S::Error>
    where
        S: IngressSink<C>,
    {
        for _ in 0..Self::MAX_ROUNDS {
            {
                let mut ingress = self.ingress.borrow_mut();
                if ingress.is_empty() {
                    return Ok(());
                }
                // The buffers change places: the ingress keeps taking while the scratch is delivered.
                std::mem::swap(&mut *ingress, &mut *self.scratch.borrow_mut());
            }
            let outcome = {
                let mut slot = self.state.borrow_mut();
                let mut scratch = self.scratch.borrow_mut();
                match slot.as_mut() {
                    Some(state) => state.absorb(ctx, &mut scratch),
                    None => Ok(()),
                }
            };
            self.scratch.borrow_mut().clear();
            outcome?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::convert::Infallible;

    /// A state that logs what it absorbed, and does what its script says from inside a delivery.
    #[derive(Default)]
    struct Fake {
        log: Vec<String>,
        flushes: usize,
        /// What each flush pushes again, as a native callback inside the flush would.
        storm: usize,
        keyboard: Option<f32>,
        viewport: Option<ViewportRequest>,
    }

    thread_local! {
        static CELL: HostCell<Fake> = const { HostCell::new() };
    }

    impl IngressSink<()> for Fake {
        type Error = Infallible;

        fn absorb(&mut self, _: &mut (), pending: &mut Ingress) -> Result<(), Infallible> {
            if let Some(height) = pending.take_keyboard_height() {
                self.keyboard = Some(height);
                self.log.push(format!("keyboard {height}"));
            }
            if let Some(request) = pending.take_viewport() {
                self.viewport = Some(request);
                self.log.push(format!("viewport {:?}", request.override_size));
            }
            if pending.take_traits() {
                self.log.push("traits".into());
            }
            for event in pending.drain_lifecycle() {
                self.log.push(format!("lifecycle {event:?}"));
            }
            for (handler, _) in pending.drain_events() {
                self.log.push(format!("event {handler}"));
            }
            for sample in pending.drain_scroll_samples() {
                self.log.push(format!("sample {}", sample.y));
            }
            self.flushes += 1;
            // Inside the flush: the state is borrowed, so a callback finds the cell busy and leaves
            // its input in the ingress.
            CELL.with(|cell| {
                assert_eq!(cell.with(&mut (), |_, _| ()).err(), Some(WithError::Busy));
                for n in 0..self.storm {
                    cell.ingress(|i| i.push_event(1000 + n as u64, EventPayload::Empty));
                }
            });
            Ok(())
        }
    }

    fn fresh(storm: usize) {
        CELL.with(|cell| {
            let _ = cell.uninstall();
            cell.install(Fake { storm, ..Fake::default() }).unwrap();
        });
    }

    fn log() -> Vec<String> {
        CELL.with(|cell| cell.read(|s| s.log.clone()).unwrap().unwrap())
    }

    #[test]
    fn what_a_callback_brings_during_a_flush_is_delivered_right_after_it_in_order() {
        fresh(0);
        CELL.with(|cell| {
            cell.with(&mut (), |state, _| {
                state.log.push("flush".into());
                // Native callbacks from inside the flush.
                CELL.with(|c| {
                    assert_eq!(c.with(&mut (), |_, _| ()).err(), Some(WithError::Busy));
                    c.ingress(|i| {
                        i.push_event(1, EventPayload::Empty);
                        i.push_lifecycle(LifecycleEvent::Background);
                        i.push_event(2, EventPayload::Empty);
                        i.push_scroll_sample(ScrollSample { node: NodeId::default(), x: 0.0, y: 7.0 });
                    });
                });
            })
            .unwrap();
            assert!(!cell.pending());
        });
        assert_eq!(log(), ["flush", "lifecycle Background", "event 1", "event 2", "sample 7"]);
    }

    #[test]
    fn replaceable_state_keeps_the_latest_and_a_flag_is_noted_once() {
        fresh(0);
        CELL.with(|cell| {
            cell.ingress(|i| {
                i.set_keyboard_height(300.0);
                i.set_keyboard_height(0.0);
                i.request_viewport(Some((800.0, 400.0)));
                i.request_viewport(None);
                i.note_traits();
                i.note_traits();
            });
            cell.deliver(&mut ()).unwrap();
        });
        assert_eq!(log(), ["keyboard 0", "viewport None", "traits"]);
    }

    #[test]
    fn a_rotation_announced_after_a_plain_request_is_the_size_delivered() {
        fresh(0);
        CELL.with(|cell| {
            cell.ingress(|i| {
                i.request_viewport(None);
                i.request_viewport(Some((800.0, 400.0)));
            });
            cell.deliver(&mut ()).unwrap();
            assert_eq!(cell.read(|s| s.viewport).unwrap().unwrap(), Some(ViewportRequest { override_size: Some((800.0, 400.0)) }));
        });
    }

    #[test]
    fn what_a_delivery_brings_is_delivered_too_and_a_storm_stops_at_the_bound() {
        fresh(1);
        CELL.with(|cell| {
            cell.ingress(|i| i.push_event(1, EventPayload::Empty));
            cell.deliver(&mut ()).unwrap();
            // Round 1 delivered event 1 and brought one more; every round brings one more.
            assert_eq!(cell.read(|s| s.flushes).unwrap().unwrap(), HostCell::<Fake>::MAX_ROUNDS);
            assert!(cell.pending(), "the last round's input waits for the next frame");
            // The next frame delivers it, and the storm goes on, bounded again.
            cell.deliver(&mut ()).unwrap();
            assert_eq!(cell.read(|s| s.flushes).unwrap().unwrap(), 2 * HostCell::<Fake>::MAX_ROUNDS);
        });
        assert_eq!(log()[..3], ["event 1", "event 1000", "event 1000"]);
    }

    #[test]
    fn a_whole_viewport_keeps_the_latest() {
        let mut ingress = Ingress::new();
        ingress.set_viewport(Viewport { width: 300.0, ..Viewport::default() });
        ingress.set_viewport(Viewport { width: 400.0, ..Viewport::default() });
        assert!(!ingress.is_empty());
        assert_eq!(ingress.take_viewport_value().map(|v| v.width), Some(400.0));
        assert!(ingress.is_empty());
    }

    #[test]
    fn the_mutation_being_applied_is_named_for_diagnostics() {
        assert_eq!(applying(), "");
        set_applying("SetFrame");
        assert_eq!(applying(), "SetFrame");
        set_applying("");
        assert_eq!(applying(), "");
    }

    #[test]
    fn the_event_queue_keeps_the_newest_and_counts_the_rest() {
        let mut ingress = Ingress::new();
        for n in 0..(Ingress::CAP_EVENTS as u64 + 10) {
            ingress.push_event(n, EventPayload::Empty);
        }
        assert_eq!(ingress.event_count(), Ingress::CAP_EVENTS);
        assert_eq!(ingress.take_dropped_events(), 10);
        assert_eq!(ingress.take_dropped_events(), 0);
        assert_eq!(ingress.drain_events().next().map(|(h, _)| h), Some(10));
    }

    #[test]
    fn without_a_state_nothing_runs_and_the_input_waits_for_one() {
        CELL.with(|cell| {
            let _ = cell.uninstall();
            cell.ingress(|i| i.push_event(5, EventPayload::Empty));
            assert_eq!(cell.with(&mut (), |_, _| 1).unwrap(), None);
            assert!(cell.pending());
            cell.install(Fake::default()).unwrap();
            cell.with(&mut (), |_, _| ()).unwrap();
            assert!(!cell.pending());
        });
        assert_eq!(log(), ["event 5"]);
    }

    #[test]
    fn uninstalling_forgets_what_waited_for_the_old_state() {
        fresh(0);
        CELL.with(|cell| {
            cell.ingress(|i| i.push_event(9, EventPayload::Empty));
            cell.uninstall().unwrap();
            assert!(!cell.pending());
        });
    }

    #[test]
    fn a_flush_that_brings_nothing_delivers_nothing_and_allocates_nothing() {
        fresh(0);
        CELL.with(|cell| {
            cell.with(&mut (), |_, _| ()).unwrap();
            assert_eq!(cell.read(|s| s.flushes).unwrap().unwrap(), 0);
            assert!(!cell.pending());
        });
    }
}

#[cfg(test)]
mod cost {
    //! What the ingress costs, printed by `cargo test -p scion-core ingress::cost -- --nocapture
    //! --ignored`: not a gate, a measurement for the report.
    use super::*;
    use std::convert::Infallible;
    use std::time::Instant;

    struct Sink(u64);

    impl IngressSink<()> for Sink {
        type Error = Infallible;
        fn absorb(&mut self, (): &mut (), pending: &mut Ingress) -> Result<(), Infallible> {
            self.0 += pending.drain_events().count() as u64;
            self.0 += u64::from(pending.take_keyboard_height().is_some());
            Ok(())
        }
    }

    thread_local! {
        static CELL: HostCell<Sink> = const { HostCell::new() };
    }

    #[test]
    #[ignore = "a measurement, not a check"]
    fn what_a_with_and_a_delivery_cost() {
        CELL.with(|cell| {
            cell.install(Sink(0)).unwrap();
            const N: u32 = 200_000;
            // `with` on an empty ingress: the fast path of every vsync and every handler.
            let t = Instant::now();
            for _ in 0..N {
                cell.with(&mut (), |s, ()| s.0 += 0).unwrap();
            }
            let empty = t.elapsed().as_nanos() / u128::from(N);
            // One event left during a flush and delivered after it.
            let t = Instant::now();
            for _ in 0..N {
                cell.with(&mut (), |_, ()| CELL.with(|c| c.ingress(|i| i.push_event(1, EventPayload::Empty)))).unwrap();
            }
            let one = t.elapsed().as_nanos() / u128::from(N);
            // Latest-wins state left during a flush.
            let t = Instant::now();
            for _ in 0..N {
                cell.with(&mut (), |_, ()| CELL.with(|c| c.ingress(|i| i.set_keyboard_height(1.0)))).unwrap();
            }
            let keyboard = t.elapsed().as_nanos() / u128::from(N);
            // A frame's worth of events (32) left at once: the per-event cost at the queue's steady state.
            let t = Instant::now();
            for _ in 0..N / 32 {
                cell.with(&mut (), |_, ()| CELL.with(|c| c.ingress(|i| for n in 0..32 { i.push_event(n, EventPayload::Empty) }))).unwrap();
            }
            let batch = t.elapsed().as_nanos() / u128::from(N);
            let delivered = cell.read(|s| s.0).unwrap().unwrap();
            println!("ingress cost: with on an empty ingress {empty} ns; one event left and delivered {one} ns; a keyboard height {keyboard} ns; 32 events per flush {batch} ns per event; delivered {delivered}");
            assert!(delivered >= u64::from(N) * 2 + u64::from(N / 32) * 32);
        });
    }
}
