use scion::prelude::*;

const TICK_MS: u64 = 1000;
const WORK_MS: u64 = 20_000;
const REST_MS: u64 = 10_000;
const ROUNDS: u8 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ready,
    Work,
    Rest,
    Done,
}

struct Workout {
    phase: Phase,
    round: u8,
    left_ms: u64,
    running: bool,
    /// Changes with every start and pause, so that ticks of an earlier run are ignored.
    run: u64,
}

impl Workout {
    const fn new(run: u64) -> Self {
        Self { phase: Phase::Ready, round: 1, left_ms: WORK_MS, running: false, run }
    }

    const fn finish_phase(&mut self) {
        (self.phase, self.left_ms) = match self.phase {
            Phase::Work if self.round == ROUNDS => (Phase::Done, 0),
            Phase::Work => (Phase::Rest, REST_MS),
            _ => {
                self.round += 1;
                (Phase::Work, WORK_MS)
            }
        };
    }
}

enum Input {
    Start,
    Pause,
    Reset,
    Tick(u64),
}

struct Timer;

impl Bloc for Timer {
    type State = Workout;
    type Event = Input;

    fn reduce(state: &mut Workout, input: Input) -> Effect<Input> {
        match input {
            Input::Start if !state.running && state.phase != Phase::Done => {
                state.running = true;
                state.run += 1;
                if state.phase == Phase::Ready {
                    state.phase = Phase::Work;
                }
                Effect::delay(TICK_MS, Input::Tick(state.run))
            }
            Input::Tick(run) if state.running && run == state.run => {
                state.left_ms = state.left_ms.saturating_sub(TICK_MS);
                if state.left_ms == 0 {
                    state.finish_phase();
                }
                state.running = state.phase != Phase::Done;
                if state.running { Effect::delay(TICK_MS, Input::Tick(run)) } else { Effect::none() }
            }
            Input::Pause => {
                state.running = false;
                Effect::none()
            }
            Input::Reset => {
                *state = Workout::new(state.run);
                Effect::none()
            }
            Input::Start | Input::Tick(_) => Effect::none(),
        }
    }
}

/// Interval timer.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let timer = cx.create_store::<Timer>(Workout::new(0));
    let phase = timer.select(|s| s.phase);
    let round = timer.select(|s| s.round);
    let seconds = timer.select(|s| s.left_ms.div_ceil(1000));
    cx.vstack(move |cx| {
        app_bar(cx, "Intervals", theme);
        cx.reactive_text(move || {
            match phase.get() {
                Phase::Ready => "Ready",
                Phase::Work => "Work",
                Phase::Rest => "Rest",
                Phase::Done => "Done",
            }
            .to_string()
        })
        .test_id("phase")
        .text_style(TextStyle::title(theme));
        cx.reactive_text(move || format!("{}:{:02}", seconds.get() / 60, seconds.get() % 60))
            .test_id("remaining")
            .text_style(TextStyle::title(theme).tabular());
        cx.reactive_text(move || format!("Round {} of {ROUNDS}", round.get()))
            .test_id("round")
            .text_style(TextStyle::body(theme));
        button(cx, "Start", ButtonVariant::Primary, theme).test_id("start").on_tap(move || timer.dispatch(Input::Start));
        button(cx, "Pause", ButtonVariant::Secondary, theme).test_id("pause").on_tap(move || timer.dispatch(Input::Pause));
        button(cx, "Reset", ButtonVariant::Secondary, theme).test_id("reset").on_tap(move || timer.dispatch(Input::Reset));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
