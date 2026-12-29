/// Lets time pass in small steps, as on a device.
fn wait(app: &mut App, ms: u64) {
    for _ in 0..ms / 50 {
        app.0.advance_clock(50);
        app.settle();
    }
}

fn sending(app: &App, song: &str) -> bool {
    let test_id = format!("sending-{song}");
    app.0.nodes().any(|(id, n)| n.test_id.as_deref() == Some(&*test_id) && n.text.as_deref() == Some("Sending") && app.visible(id))
}

/// The button may be disabled while a request is under way.
fn tap_if_possible(app: &mut App, test_id: &str) {
    let node = app.0.nodes().find(|(id, n)| n.test_id.as_deref() == Some(test_id) && app.visible(*id)).map(|(id, _)| id);
    if let Some(id) = node.filter(|id| app.chain(*id).iter().any(|n| n.event_handlers.contains_key(&EventKind::Tap))) {
        app.send(id, EventKind::Tap, EventPayload::Click);
    }
}

const FAILED: &str = "Your vote for Slow Tide was not saved";

#[test]
fn starts_with_the_given_votes() {
    let app = App::phone();
    for (song, votes) in [("paper-lanterns", "12 votes"), ("slow-tide", "7 votes"), ("night-bus", "20 votes")] {
        assert_eq!(app.text_of(&format!("votes-{song}")), votes);
        assert_eq!(app.text_of(&format!("vote-{song}")), "Vote");
        assert!(!sending(&app, song));
    }
    assert!(app.shows("Paper Lanterns") && app.shows("Slow Tide") && app.shows("Night Bus"));
    assert_eq!(app.text_of("total"), "39 votes in total");
    assert!(!app.shows(FAILED));
}

#[test]
fn an_accepted_vote_shows_at_once_and_stays() {
    let mut app = App::phone();
    app.tap("vote-night-bus");
    let check = |app: &App| {
        assert_eq!(app.text_of("votes-night-bus"), "21 votes");
        assert_eq!(app.text_of("vote-night-bus"), "Take back");
        assert_eq!(app.text_of("total"), "40 votes in total");
    };
    check(&app);
    assert!(sending(&app, "night-bus") && !sending(&app, "slow-tide"));
    wait(&mut app, 850);
    assert!(sending(&app, "night-bus"), "the answer takes a second");
    wait(&mut app, 300);
    assert!(!sending(&app, "night-bus"));
    check(&app);

    app.tap("vote-night-bus");
    assert_eq!(app.text_of("votes-night-bus"), "20 votes");
    assert_eq!(app.text_of("vote-night-bus"), "Vote");
    wait(&mut app, 1500);
    assert_eq!(app.text_of("votes-night-bus"), "20 votes");
    assert_eq!(app.text_of("total"), "39 votes in total");
}

#[test]
fn a_refused_vote_is_rolled_back() {
    let mut app = App::phone();
    app.tap("vote-slow-tide");
    assert_eq!(app.text_of("votes-slow-tide"), "8 votes");
    assert!(!app.shows(FAILED));
    wait(&mut app, 1200);
    assert_eq!(app.text_of("votes-slow-tide"), "7 votes");
    assert_eq!(app.text_of("vote-slow-tide"), "Vote");
    assert_eq!(app.text_of("total"), "39 votes in total");
    assert!(app.shows(FAILED) && !sending(&app, "slow-tide"));
    app.tap("vote-paper-lanterns");
    assert!(!app.shows(FAILED), "the message goes with the next vote");
}

#[test]
fn a_rollback_leaves_the_other_songs_alone() {
    let mut app = App::phone();
    app.tap("vote-slow-tide");
    wait(&mut app, 400);
    app.tap("vote-paper-lanterns");
    assert_eq!(app.text_of("total"), "41 votes in total");
    wait(&mut app, 800);
    assert_eq!(app.text_of("votes-slow-tide"), "7 votes");
    assert_eq!(app.text_of("votes-paper-lanterns"), "13 votes");
    assert!(sending(&app, "paper-lanterns"), "each request is answered on its own");
    assert_eq!(app.text_of("total"), "40 votes in total");
    wait(&mut app, 400);
    assert!(!sending(&app, "paper-lanterns") && app.shows(FAILED));
    assert_eq!(app.text_of("votes-paper-lanterns"), "13 votes");
}

#[test]
fn a_second_tap_while_sending_does_nothing() {
    let mut app = App::phone();
    app.tap("vote-paper-lanterns");
    wait(&mut app, 500);
    tap_if_possible(&mut app, "vote-paper-lanterns");
    assert_eq!(app.text_of("votes-paper-lanterns"), "13 votes");
    wait(&mut app, 700);
    assert!(!sending(&app, "paper-lanterns"), "the second tap does not restart the wait");
    wait(&mut app, 1500);
    assert_eq!(app.text_of("votes-paper-lanterns"), "13 votes");
}
