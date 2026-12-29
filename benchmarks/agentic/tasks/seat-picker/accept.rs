/// Taps a control that may also be hidden or disabled because it has nothing to do.
fn tap_if_possible(app: &mut App, test_id: &str) {
    let node = app.0.nodes().find(|(id, n)| n.test_id.as_deref() == Some(test_id) && app.visible(*id)).map(|(id, _)| id);
    if let Some(id) = node.filter(|id| app.chain(*id).iter().any(|n| n.event_handlers.contains_key(&EventKind::Tap))) {
        app.send(id, EventKind::Tap, EventPayload::Click);
    }
}

fn choose(app: &mut App, seats: &[&str]) {
    for seat in seats {
        app.tap(&format!("seat-{seat}"));
    }
}

const LIMIT: &str = "You can choose up to 4 seats";

#[test]
fn seats_are_chosen_and_released() {
    let mut app = App::phone();
    assert_eq!(app.text_of("chosen"), "No seats chosen");
    assert_eq!(app.text_of("total"), "Total $0");
    choose(&mut app, &["C1", "A2", "A1"]);
    assert_eq!(app.text_of("chosen"), "A1, A2, C1");
    assert_eq!(app.text_of("total"), "Total $39");
    app.tap("seat-A2");
    assert_eq!(app.text_of("chosen"), "A1, C1");
    assert_eq!(app.text_of("total"), "Total $27");
}

#[test]
fn taken_seats_cannot_be_chosen() {
    let mut app = App::phone();
    app.by_id("seat-B2");
    tap_if_possible(&mut app, "seat-B2");
    tap_if_possible(&mut app, "seat-B3");
    assert_eq!(app.text_of("chosen"), "No seats chosen");
    app.tap("seat-B4");
    tap_if_possible(&mut app, "seat-B3");
    app.tap("undo");
    assert_eq!(app.text_of("chosen"), "No seats chosen", "a taken seat is not a change to undo");
}

#[test]
fn a_fifth_seat_is_refused() {
    let mut app = App::phone();
    choose(&mut app, &["A1", "A2", "A3", "A4"]);
    assert!(!app.shows(LIMIT));
    app.tap("seat-C1");
    assert!(app.shows(LIMIT));
    assert_eq!(app.text_of("chosen"), "A1, A2, A3, A4");
    app.tap("seat-A1");
    assert!(!app.shows(LIMIT));
    assert_eq!(app.text_of("chosen"), "A2, A3, A4");
    app.tap("seat-C1");
    assert_eq!(app.text_of("chosen"), "A2, A3, A4, C1");
}

#[test]
fn the_refused_seat_is_not_in_the_history() {
    let mut app = App::phone();
    choose(&mut app, &["A1", "A2", "A3", "A4", "C1"]);
    app.tap("undo");
    assert_eq!(app.text_of("chosen"), "A1, A2, A3");
    assert!(!app.shows(LIMIT));
}

#[test]
fn undo_and_redo_go_all_the_way() {
    let mut app = App::phone();
    choose(&mut app, &["B1", "C2", "B1"]);
    let states = ["No seats chosen", "B1", "B1, C2", "C2"];
    for state in states[..3].iter().rev() {
        app.tap("undo");
        assert_eq!(app.text_of("chosen"), *state);
    }
    tap_if_possible(&mut app, "undo");
    assert_eq!(app.text_of("chosen"), "No seats chosen");
    for state in &states[1..] {
        app.tap("redo");
        assert_eq!(app.text_of("chosen"), *state);
    }
    tap_if_possible(&mut app, "redo");
    assert_eq!(app.text_of("chosen"), "C2");
    assert_eq!(app.text_of("total"), "Total $15");
}

#[test]
fn a_new_change_clears_redo() {
    let mut app = App::phone();
    choose(&mut app, &["A1", "A2"]);
    app.tap("undo");
    app.tap("seat-C4");
    tap_if_possible(&mut app, "redo");
    assert_eq!(app.text_of("chosen"), "A1, C4");
    app.tap("undo");
    assert_eq!(app.text_of("chosen"), "A1");
}
