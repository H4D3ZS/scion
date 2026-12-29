#[test]
fn best_keeps_the_highest_score() {
    let mut app = App::phone();
    let expect = |app: &App, score: &str, best: &str| {
        assert_eq!((app.text_of("score").as_str(), app.text_of("best").as_str()), (score, best));
    };
    expect(&app, "Score 0", "Best 0");
    app.tap("win");
    app.tap("win");
    expect(&app, "Score 20", "Best 20");
    app.tap("lose");
    expect(&app, "Score 0", "Best 20");
    app.tap("win");
    expect(&app, "Score 10", "Best 20");
}
