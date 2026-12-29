fn columns(width: f32, height: f32) -> usize {
    let app = App::at(width, height);
    for title in ["Free", "Solo", "Team", "Studio", "Company", "Campus"] {
        assert!(app.shows(title), "{title} at {width}");
    }
    let cards: Vec<_> = (1..=6).map(|i| app.rect(&format!("card-{i}"))).collect();
    for (x, _, w) in &cards {
        assert!(*w > 100.0 && *x >= 0.0 && x + w <= width, "card at x={x} w={w} on a {width} pt screen");
        assert!((w - cards[0].2).abs() <= 1.0, "unequal widths");
    }
    let per_row = cards.iter().filter(|c| (c.1 - cards[0].1).abs() < 1.0).count();
    for (i, card) in cards.iter().enumerate() {
        assert!((card.0 - cards[i % per_row].0).abs() <= 1.0, "card {} is not in column {}", i + 1, i % per_row);
        assert!(i < per_row || card.1 > cards[i - per_row].1, "card {} is not below the row above", i + 1);
    }
    per_row
}

#[test]
fn one_column_on_a_phone_and_more_on_a_tablet() {
    assert_eq!(columns(375.0, 812.0), 1);
    assert!(columns(834.0, 1194.0) >= 2);
}
