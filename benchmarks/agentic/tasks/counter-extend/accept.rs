fn increment(app: &mut App, step: u32) {
    app.tap_label(&format!("Increment (+{step})"));
}

#[test]
fn what_was_there_still_works() {
    let mut app = App::phone();
    assert!(app.shows("Taps: 0") && app.shows("Running on authentic OS primitives via scion-ui."));
    increment(&mut app, 1);
    increment(&mut app, 1);
    assert!(app.shows("Taps: 2"));
    app.tap_label("Reset");
    assert!(app.shows("Taps: 0"));
    app.tap_label("Explore");
    assert!(app.shows("Starter Kit") && app.shows("Pro Pack") && app.shows("Featured") && !app.shows("Taps: 0"));
    app.tap_label("Profile");
    assert!(app.shows("Scion Developer") && app.shows("Push notifications") && app.shows("Documentation"));
    assert!(!app.shows("Starter Kit"));
    app.tap_label("Home");
    assert!(app.shows("Taps: 0") && !app.shows("Scion Developer"));
}

#[test]
fn the_step_is_added() {
    let mut app = App::phone();
    app.tap_label("+5");
    assert!(app.shows("Taps: 0") && app.shows("Increment (+5)") && !app.shows("Increment (+1)"));
    increment(&mut app, 5);
    app.tap_label("+10");
    increment(&mut app, 10);
    app.tap_label("+1");
    increment(&mut app, 1);
    assert!(app.shows("Taps: 16"));
}

#[test]
fn history_keeps_the_last_five_values() {
    let mut app = App::phone();
    assert_eq!(app.text_of("history"), "No history yet");
    app.tap_label("Reset");
    assert_eq!(app.text_of("history"), "No history yet");
    increment(&mut app, 1);
    app.tap_label("+5");
    assert_eq!(app.text_of("history"), "History: 1");
    increment(&mut app, 5);
    app.tap_label("+10");
    increment(&mut app, 10);
    assert_eq!(app.text_of("history"), "History: 1, 6, 16");
    app.tap_label("Reset");
    app.tap_label("Reset");
    assert_eq!(app.text_of("history"), "History: 1, 6, 16, 0");
    increment(&mut app, 10);
    increment(&mut app, 10);
    assert_eq!(app.text_of("history"), "History: 6, 16, 0, 10, 20");
}

#[test]
fn lifetime_counts_taps_and_survives_a_reset() {
    let mut app = App::phone();
    app.tap_label("Profile");
    assert_eq!(app.text_of("lifetime"), "Lifetime taps: 0");
    app.tap_label("Home");
    increment(&mut app, 1);
    app.tap_label("+10");
    increment(&mut app, 10);
    app.tap_label("Reset");
    increment(&mut app, 10);
    app.tap_label("Profile");
    assert_eq!(app.text_of("lifetime"), "Lifetime taps: 3");
    app.tap_label("Home");
    assert!(app.shows("Taps: 10"), "the counter is kept while another tab is open");
}
