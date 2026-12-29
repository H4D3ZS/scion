fn has(app: &App, test_id: &str) -> bool {
    app.0.nodes().any(|(id, n)| n.test_id.as_deref() == Some(test_id) && app.visible(id))
}

/// Lets time pass in small steps, as on a device.
fn wait(app: &mut App, ms: u64) {
    for _ in 0..ms / 50 {
        app.0.advance_clock(50);
        app.settle();
    }
}

/// The plants from top to bottom.
fn plants(app: &App) -> Vec<&'static str> {
    let names = ["Fern", "Basil", "Aloe"];
    let mut found: Vec<(f32, &str)> = app
        .0
        .nodes()
        .filter(|(id, _)| app.visible(*id))
        .filter_map(|(_, n)| {
            let name = names.into_iter().find(|name| n.text.as_deref() == Some(*name))?;
            Some((n.frame.map_or(0.0, |f| f.y), name))
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, name)| name).collect()
}

fn remove(app: &mut App, name: &str) {
    app.tap_label(&format!("Remove {name}"));
    app.tap("confirm-remove");
    wait(app, 500);
}

#[test]
fn asks_before_removing() {
    let mut app = App::phone();
    assert_eq!(plants(&app), ["Fern", "Basil", "Aloe"]);
    assert!(!app.shows("Remove Basil?") && !has(&app, "keep") && !has(&app, "confirm-remove"));
    app.tap_label("Remove Basil");
    assert!(app.shows("Remove Basil?"));
    app.tap("keep");
    wait(&mut app, 500);
    assert!(!app.shows("Remove Basil?") && !has(&app, "keep") && !has(&app, "undo"));
    assert_eq!(plants(&app), ["Fern", "Basil", "Aloe"]);
    app.tap_label("Remove Aloe");
    assert!(app.shows("Remove Aloe?") && !app.shows("Remove Basil?"));
    app.tap("confirm-remove");
    wait(&mut app, 500);
    assert!(!app.shows("Remove Aloe?") && !has(&app, "confirm-remove"));
    assert_eq!(plants(&app), ["Fern", "Basil"]);
    assert!(app.shows("Aloe removed"));
}

#[test]
fn undo_returns_the_plant_to_its_place() {
    for (name, rest) in [("Fern", ["Basil", "Aloe"]), ("Basil", ["Fern", "Aloe"]), ("Aloe", ["Fern", "Basil"])] {
        let mut app = App::phone();
        remove(&mut app, name);
        assert_eq!(plants(&app), rest);
        app.tap("undo");
        wait(&mut app, 500);
        assert_eq!(plants(&app), ["Fern", "Basil", "Aloe"]);
        assert!(!app.shows(&format!("{name} removed")) && !has(&app, "undo"));
    }
}

#[test]
fn undo_is_offered_for_five_seconds() {
    let mut app = App::phone();
    remove(&mut app, "Fern");
    wait(&mut app, 4000);
    assert!(app.shows("Fern removed") && has(&app, "undo"));
    wait(&mut app, 1500);
    assert!(!app.shows("Fern removed") && !has(&app, "undo"));
    assert_eq!(plants(&app), ["Basil", "Aloe"]);
}

#[test]
fn a_second_removal_starts_its_own_five_seconds() {
    let mut app = App::phone();
    remove(&mut app, "Fern");
    wait(&mut app, 2500);
    remove(&mut app, "Aloe");
    assert!(app.shows("Aloe removed") && !app.shows("Fern removed"));
    wait(&mut app, 3500);
    assert!(app.shows("Aloe removed"), "the time of the first removal does not count");
    app.tap("undo");
    wait(&mut app, 500);
    assert_eq!(plants(&app), ["Basil", "Aloe"]);
}

#[test]
fn an_empty_shelf_says_so() {
    let mut app = App::phone();
    assert!(!app.shows("No plants left"));
    for name in ["Basil", "Fern", "Aloe"] {
        remove(&mut app, name);
    }
    assert!(app.shows("No plants left"));
    app.tap("undo");
    wait(&mut app, 500);
    assert!(!app.shows("No plants left"));
    assert_eq!(plants(&app), ["Aloe"]);
}
