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

/// Storage is per process and tests run in parallel, so they take turns.
static STORAGE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Lets time pass in small steps, as on a device.
fn wait(app: &mut App, ms: u64) {
    for _ in 0..ms / 50 {
        app.0.advance_clock(50);
        app.settle();
    }
}

/// A restarted app whose saved entry is `text`, and the turn at the storage.
fn with_entry(text: &str) -> (App, std::sync::MutexGuard<'static, ()>) {
    let turn = STORAGE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = App::phone();
    fill(&mut app, "entry", text);
    wait(&mut app, 1200);
    drop(app);
    let app = App::phone();
    assert_eq!(value(&app, "entry"), text, "the entry survives a restart");
    assert_eq!(app.text_of("status"), "All changes saved");
    assert_eq!(app.text_of("saves"), "Saves: 0");
    (app, turn)
}

#[test]
fn saves_once_typing_stops() {
    let (mut app, _turn) = with_entry("");
    fill(&mut app, "entry", "A heron");
    assert_eq!(app.text_of("status"), "Unsaved changes");
    wait(&mut app, 600);
    assert_eq!(app.text_of("status"), "Unsaved changes");
    assert_eq!(app.text_of("saves"), "Saves: 0");
    wait(&mut app, 400);
    assert_eq!(app.text_of("status"), "All changes saved");
    assert_eq!(app.text_of("saves"), "Saves: 1");
    wait(&mut app, 3000);
    assert_eq!(app.text_of("saves"), "Saves: 1");
}

#[test]
fn typing_puts_the_save_off() {
    let (mut app, _turn) = with_entry("");
    for text in ["Tw", "Two ", "Two ot", "Two otters"] {
        fill(&mut app, "entry", text);
        wait(&mut app, 500);
        assert_eq!(app.text_of("saves"), "Saves: 0", "after `{text}`");
    }
    wait(&mut app, 500);
    assert_eq!(app.text_of("saves"), "Saves: 1");
    fill(&mut app, "entry", "Two otters, asleep");
    wait(&mut app, 1000);
    assert_eq!(app.text_of("saves"), "Saves: 2");
    drop(app);
    assert_eq!(value(&App::phone(), "entry"), "Two otters, asleep");
}

#[test]
fn text_typed_back_is_not_saved_again() {
    let (mut app, _turn) = with_entry("Rain");
    fill(&mut app, "entry", "Rain?");
    wait(&mut app, 300);
    fill(&mut app, "entry", "Rain");
    assert_eq!(app.text_of("status"), "All changes saved");
    wait(&mut app, 2000);
    assert_eq!(app.text_of("saves"), "Saves: 0");
}

#[test]
fn discard_returns_to_the_saved_text() {
    let (mut app, _turn) = with_entry("Fog over the lake");
    fill(&mut app, "entry", "Fog");
    wait(&mut app, 300);
    app.tap("discard");
    assert_eq!(value(&app, "entry"), "Fog over the lake");
    assert_eq!(app.text_of("status"), "All changes saved");
    assert_eq!(app.text_of("words"), "Words: 4");
    wait(&mut app, 2000);
    assert_eq!(app.text_of("saves"), "Saves: 0");
    assert_eq!(value(&app, "entry"), "Fog over the lake");
    fill(&mut app, "entry", "Sun");
    wait(&mut app, 1000);
    assert_eq!(app.text_of("saves"), "Saves: 1", "typing works after a discard");
}

#[test]
fn words_are_counted_while_typing() {
    let (mut app, _turn) = with_entry("");
    for (text, words) in [("one", 1), ("one  two ", 2), (" one\ntwo\n\nthree", 3), ("   ", 0)] {
        fill(&mut app, "entry", text);
        assert_eq!(app.text_of("words"), format!("Words: {words}"), "{text:?}");
    }
}
