const FRUIT: [&str; 8] = ["Mango", "Banana", "Calamansi", "Durian", "Guava", "Papaya", "Pomelo", "Rambutan"];

#[test]
fn the_list_follows_the_query() {
    let mut app = App::phone();
    for (query, expected) in [
        ("", &FRUIT[..]),
        ("MAN", &["Mango", "Calamansi"]),
        (" pa ", &["Papaya"]),
        ("an", &["Mango", "Banana", "Calamansi", "Durian", "Rambutan"]),
        ("kiwi", &[]),
        ("", &FRUIT[..]),
    ] {
        app.type_into("query", query);
        let shown: Vec<_> = FRUIT.into_iter().filter(|name| app.shows(name)).collect();
        assert_eq!(shown, expected.to_vec(), "query {query:?}");
        assert_eq!(app.text_of("count"), format!("{} results", expected.len()));
        assert_eq!(app.shows("No matches"), expected.is_empty(), "query {query:?}");
    }
}
