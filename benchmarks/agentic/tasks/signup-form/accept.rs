#[test]
fn the_email_error_follows_the_input() {
    let mut app = App::phone();
    assert!(!app.shows("Enter a valid email"));
    app.type_into("email", "grace");
    assert!(app.shows("Enter a valid email"));
    app.type_into("email", "grace@navy.mil");
    assert!(!app.shows("Enter a valid email"));
}

#[test]
fn a_valid_form_welcomes_the_trimmed_name() {
    let mut app = App::phone();
    app.type_into("name", "  Grace ");
    app.type_into("email", "grace@navy.mil");
    assert!(!app.shows("Welcome, Grace!"));
    app.tap("submit");
    assert!(app.shows("Welcome, Grace!"));
}

#[test]
fn an_invalid_form_does_nothing() {
    for (name, email) in [("Ada", "ada"), ("Ada", ""), ("   ", "ada@x.org")] {
        let mut app = App::phone();
        app.type_into("name", name);
        app.type_into("email", email);
        app.tap("submit");
        // Only what the user sees counts: an app may keep its welcome line in the tree, hidden until it is needed.
        let welcomed = |(id, n): (NodeId, &UiNode)| n.text.as_deref().is_some_and(|t| t.starts_with("Welcome")) && app.visible(id);
        let welcomed = app.0.nodes().any(welcomed);
        assert!(!welcomed, "accepted {name:?} / {email:?}");
    }
}
