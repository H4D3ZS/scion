/// The input with this `test_id`, which may sit on a field around the input.
fn input(app: &App, test_id: &str) -> NodeId {
    let field = app.by_id(test_id);
    let mut open = vec![field];
    while let Some(id) = open.pop() {
        let Some(node) = app.0.get_node(id) else { continue };
        if node.event_handlers.contains_key(&EventKind::TextChanged) {
            return id;
        }
        open.extend(node.children.iter().copied());
    }
    panic!("`{test_id}` is not an input");
}

fn fill(app: &mut App, test_id: &str, text: &str) {
    app.send(input(app, test_id), EventKind::TextChanged, EventPayload::Text(text.to_string()));
}

fn value(app: &App, test_id: &str) -> String {
    app.0.get_node(input(app, test_id)).and_then(|n| n.text.clone()).unwrap_or_default()
}

fn has(app: &App, test_id: &str) -> bool {
    app.0.nodes().any(|(id, n)| n.test_id.as_deref() == Some(test_id) && app.visible(id))
}

/// Types the score of a match.
fn score(app: &mut App, number: usize, home: &str, away: &str) {
    fill(app, &format!("f{number}-home"), home);
    fill(app, &format!("f{number}-away"), away);
}

/// The table after a look at its tab.
fn table(app: &mut App) -> [String; 3] {
    app.tap_label("Table");
    let rows = ["row-1", "row-2", "row-3"].map(|id| app.text_of(id));
    app.tap_label("Results");
    rows
}

#[test]
fn has_two_tabs() {
    let mut app = App::phone();
    assert!(app.shows("Harbour v Mill") && app.shows("Mill v Quarry") && app.shows("Quarry v Harbour"));
    assert!(!has(&app, "row-1"));
    assert!(!app.shows("Home") && !app.shows("Explore") && !app.shows("Profile"));
    app.tap_label("Table");
    assert!(has(&app, "row-3") && !has(&app, "f1-home") && !app.shows("Harbour v Mill"));
    app.tap_label("Results");
    assert!(!has(&app, "row-1") && has(&app, "f1-home"));
}

#[test]
fn starts_with_an_empty_table_by_name() {
    let mut app = App::phone();
    assert_eq!(table(&mut app), ["1. Harbour, 0 pts, 0", "2. Mill, 0 pts, 0", "3. Quarry, 0 pts, 0"]);
}

#[test]
fn points_come_first() {
    let mut app = App::phone();
    score(&mut app, 1, "1", "0");
    score(&mut app, 2, "9", "0");
    score(&mut app, 3, "0", "2");
    assert_eq!(table(&mut app), ["1. Harbour, 6 pts, +3", "2. Mill, 3 pts, +8", "3. Quarry, 0 pts, -11"]);
}

#[test]
fn ties_are_broken_by_difference_then_goals() {
    let mut app = App::phone();
    score(&mut app, 1, "1", "0");
    score(&mut app, 2, "3", "2");
    score(&mut app, 3, "4", "1");
    assert_eq!(table(&mut app), ["1. Quarry, 3 pts, +2", "2. Mill, 3 pts, 0", "3. Harbour, 3 pts, -2"]);
    score(&mut app, 1, "0", "0");
    score(&mut app, 2, "1", "1");
    score(&mut app, 3, "3", "3");
    assert_eq!(table(&mut app), ["1. Quarry, 2 pts, 0", "2. Harbour, 2 pts, 0", "3. Mill, 2 pts, 0"]);
}

#[test]
fn only_complete_scores_count() {
    let mut app = App::phone();
    fill(&mut app, "f2-home", "2");
    assert!(!has(&app, "error-2"));
    assert_eq!(table(&mut app)[0], "1. Harbour, 0 pts, 0");
    fill(&mut app, "f2-away", "1");
    assert_eq!(table(&mut app), ["1. Mill, 3 pts, +1", "2. Harbour, 0 pts, 0", "3. Quarry, 0 pts, -1"]);
    for wrong in ["1.5", "two", "-1"] {
        fill(&mut app, "f2-away", wrong);
        assert_eq!(app.text_of("error-2"), "Use whole numbers", "{wrong}");
        assert!(!has(&app, "error-1") && !has(&app, "error-3"));
        assert_eq!(table(&mut app)[0], "1. Harbour, 0 pts, 0", "{wrong}");
    }
    fill(&mut app, "f2-away", "");
    assert!(!has(&app, "error-2"));
    assert_eq!(table(&mut app)[0], "1. Harbour, 0 pts, 0");
}

#[test]
fn a_correction_changes_the_table() {
    let mut app = App::phone();
    score(&mut app, 1, "2", "1");
    assert_eq!(table(&mut app)[0], "1. Harbour, 3 pts, +1");
    fill(&mut app, "f1-away", "4");
    assert_eq!(table(&mut app), ["1. Mill, 3 pts, +2", "2. Quarry, 0 pts, 0", "3. Harbour, 0 pts, -2"]);
    assert_eq!((value(&app, "f1-home"), value(&app, "f1-away")), ("2".to_string(), "4".to_string()));
}
