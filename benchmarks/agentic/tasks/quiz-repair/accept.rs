fn has(app: &App, test_id: &str) -> bool {
    app.0.nodes().any(|(id, n)| n.test_id.as_deref() == Some(test_id) && app.visible(id))
}

const RIGHT: [&str; 3] = ["option-2", "option-1", "option-3"];

/// Answers all questions, the first `right` of them correctly.
fn play(app: &mut App, right: usize) {
    for (i, option) in RIGHT.into_iter().enumerate() {
        let wrong = if option == "option-1" { "option-2" } else { "option-1" };
        app.tap(if i < right { option } else { wrong });
    }
}

#[test]
fn asks_one_question_after_the_other() {
    let mut app = App::phone();
    assert_eq!(app.text_of("progress"), "Question 1 of 3");
    assert!(app.shows("Which planet is closest to the sun?") && app.shows("Mercury"));
    assert!(!has(&app, "result") && !has(&app, "restart"));
    app.tap("option-1");
    assert_eq!(app.text_of("progress"), "Question 2 of 3");
    assert!(app.shows("How many strings does a violin have?") && app.shows("Four") && !app.shows("Mercury"));
    app.tap("option-1");
    assert_eq!(app.text_of("progress"), "Question 3 of 3");
    assert!(app.shows("Which sea has no coast?") && app.shows("Sargasso Sea"));
    let y = |id: &str| app.rect(id).1;
    assert!(y("option-1") < y("option-2") && y("option-2") < y("option-3"));
}

#[test]
fn the_result_replaces_the_questions() {
    let mut app = App::phone();
    play(&mut app, 3);
    assert_eq!(app.text_of("result"), "You got 3 of 3 right (100%)");
    assert!(has(&app, "restart") && !has(&app, "progress") && !has(&app, "option-1") && !has(&app, "option-3"));
    assert!(!app.shows("Which sea has no coast?") && !app.shows("Sargasso Sea"));
}

#[test]
fn percentages_are_rounded_down() {
    for (right, percent) in [(0, 0), (1, 33), (2, 66)] {
        let mut app = App::phone();
        play(&mut app, right);
        assert_eq!(app.text_of("result"), format!("You got {right} of 3 right ({percent}%)"));
        assert_eq!(app.text_of("best"), format!("Best: {percent}%"));
    }
}

#[test]
fn the_best_result_survives_a_worse_round() {
    let mut app = App::phone();
    assert_eq!(app.text_of("best"), "Best: 0%");
    play(&mut app, 2);
    app.tap("restart");
    assert_eq!(app.text_of("best"), "Best: 66%");
    assert_eq!(app.text_of("progress"), "Question 1 of 3");
    assert!(!has(&app, "result") && !has(&app, "restart"));
    app.tap("option-2");
    assert_eq!(app.text_of("best"), "Best: 66%");
    app.tap("option-3");
    app.tap("option-1");
    assert_eq!(app.text_of("result"), "You got 1 of 3 right (33%)");
    assert_eq!(app.text_of("best"), "Best: 66%");
    app.tap("restart");
    play(&mut app, 3);
    assert_eq!(app.text_of("best"), "Best: 100%");
}
