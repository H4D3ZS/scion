/// Lets time pass in small steps, as on a device. The checks look between two whole seconds, so it
/// does not matter if a timer is a fraction of a second early or late.
fn wait(app: &mut App, ms: u64) {
    for _ in 0..ms / 50 {
        app.0.advance_clock(50);
        app.settle();
    }
}

fn expect(app: &App, phase: &str, remaining: &str, round: &str) {
    let now = (app.text_of("phase"), app.text_of("remaining"), app.text_of("round"));
    assert_eq!(now, (phase.to_string(), remaining.to_string(), round.to_string()));
}

/// Taps a button that may be hidden or disabled because it has nothing to do.
fn tap_if_possible(app: &mut App, test_id: &str) {
    let node = app.0.nodes().find(|(id, n)| n.test_id.as_deref() == Some(test_id) && app.visible(*id)).map(|(id, _)| id);
    if let Some(id) = node.filter(|id| app.chain(*id).iter().any(|n| n.event_handlers.contains_key(&EventKind::Tap))) {
        app.send(id, EventKind::Tap, EventPayload::Click);
    }
}

#[test]
fn nothing_moves_before_the_start() {
    let mut app = App::phone();
    expect(&app, "Ready", "0:20", "Round 1 of 3");
    wait(&mut app, 3000);
    tap_if_possible(&mut app, "pause");
    expect(&app, "Ready", "0:20", "Round 1 of 3");
}

#[test]
fn runs_through_all_rounds_and_stops() {
    let mut app = App::phone();
    app.tap("start");
    expect(&app, "Work", "0:20", "Round 1 of 3");
    let steps = [
        (4500, "Work", "0:16", 1),
        (15_000, "Work", "0:01", 1),
        (1000, "Rest", "0:10", 1),
        (9000, "Rest", "0:01", 1),
        (1000, "Work", "0:20", 2),
        (20_000, "Rest", "0:10", 2),
        (10_000, "Work", "0:20", 3),
        (19_000, "Work", "0:01", 3),
        (1000, "Done", "0:00", 3),
    ];
    for (ms, phase, remaining, round) in steps {
        wait(&mut app, ms);
        expect(&app, phase, remaining, &format!("Round {round} of 3"));
    }
    tap_if_possible(&mut app, "start");
    wait(&mut app, 15_000);
    expect(&app, "Done", "0:00", "Round 3 of 3");
}

#[test]
fn paused_time_does_not_count() {
    let mut app = App::phone();
    app.tap("start");
    wait(&mut app, 21_500);
    app.tap("pause");
    expect(&app, "Rest", "0:09", "Round 1 of 3");
    wait(&mut app, 30_000);
    expect(&app, "Rest", "0:09", "Round 1 of 3");
    app.tap("start");
    wait(&mut app, 4200);
    expect(&app, "Rest", "0:05", "Round 1 of 3");
}

#[test]
fn starting_twice_or_pausing_often_does_not_change_the_speed() {
    let mut app = App::phone();
    app.tap("start");
    tap_if_possible(&mut app, "start");
    for _ in 0..4 {
        app.tap("pause");
        app.tap("start");
    }
    wait(&mut app, 5500);
    expect(&app, "Work", "0:15", "Round 1 of 3");
    tap_if_possible(&mut app, "start");
    wait(&mut app, 5000);
    expect(&app, "Work", "0:10", "Round 1 of 3");
}

#[test]
fn reset_returns_to_the_beginning() {
    let mut app = App::phone();
    app.tap("start");
    wait(&mut app, 33_500);
    expect(&app, "Work", "0:17", "Round 2 of 3");
    app.tap("reset");
    expect(&app, "Ready", "0:20", "Round 1 of 3");
    wait(&mut app, 5000);
    expect(&app, "Ready", "0:20", "Round 1 of 3");
    app.tap("start");
    wait(&mut app, 2500);
    expect(&app, "Work", "0:18", "Round 1 of 3");
}

#[test]
fn can_start_over_when_done() {
    let mut app = App::phone();
    app.tap("start");
    wait(&mut app, 81_000);
    expect(&app, "Done", "0:00", "Round 3 of 3");
    app.tap("reset");
    app.tap("start");
    wait(&mut app, 1500);
    expect(&app, "Work", "0:19", "Round 1 of 3");
}
