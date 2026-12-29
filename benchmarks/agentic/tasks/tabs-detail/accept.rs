#[test]
fn a_city_opens_its_detail_and_back_returns() {
    let mut app = App::phone();
    for (city, detail) in [("Oslo", "Capital of Norway"), ("Lima", "Capital of Peru"), ("Manila", "Capital of the Philippines")] {
        assert!(app.shows("Manila") && !app.shows(detail));
        app.tap_label(city);
        assert!(app.shows(detail), "{city}");
        let others = ["Manila", "Oslo", "Lima"].iter().filter(|c| **c != city && app.shows(c)).count();
        assert_eq!(others, 0, "the list is still visible behind {city}");
        app.tap("back");
    }
}

#[test]
fn favourites_keep_their_order_without_repeats() {
    let mut app = App::phone();
    app.tap_label("Favourites");
    assert!(app.shows("Nothing saved") && !app.shows("Oslo"));
    app.tap_label("Cities");
    for city in ["Lima", "Oslo", "Lima"] {
        app.tap_label(city);
        app.tap("favourite");
        app.tap("back");
    }
    app.tap_label("Favourites");
    assert!(app.shows("Lima, Oslo") && !app.shows("Nothing saved"));
}
