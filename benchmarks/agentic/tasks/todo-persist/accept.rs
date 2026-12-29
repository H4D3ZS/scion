// One test: storage is per process, so parallel tests would share it.
#[test]
fn items_are_added_saved_and_cleared() {
    let mut app = App::phone();
    assert_eq!(app.text_of("count"), "0 items");
    app.type_into("new-item", "   ");
    app.tap("add");
    assert_eq!(app.text_of("count"), "0 items");
    for item in ["  Water the ferns", "Call Imelda"] {
        app.type_into("new-item", item);
        app.tap("add");
        assert_eq!(app.text_of("new-item"), "", "the input empties");
    }
    let check = |app: &App| {
        assert_eq!(app.text_of("count"), "2 items");
        assert!(app.shows("Water the ferns") && app.shows("Call Imelda"));
    };
    check(&app);
    drop(app);

    let mut restarted = App::phone();
    check(&restarted);
    restarted.tap("clear");
    assert_eq!(restarted.text_of("count"), "0 items");
    assert!(!restarted.shows("Call Imelda"));
    drop(restarted);
    assert_eq!(App::phone().text_of("count"), "0 items");
}
