fn add(app: &mut App, product: &str, times: usize) {
    for _ in 0..times {
        app.tap(&format!("add-{product}"));
    }
}

fn has(app: &App, test_id: &str) -> bool {
    app.0.nodes().any(|(id, n)| n.test_id.as_deref() == Some(test_id) && app.visible(id))
}

/// The task leaves open whether a name and its price share a label.
fn mentions(app: &App, text: &str) -> bool {
    app.0.nodes().any(|(id, n)| n.text.as_deref().is_some_and(|t| t.contains(text)) && app.visible(id))
}

#[test]
fn the_menu_opens_an_empty_basket_and_returns() {
    let mut app = App::phone();
    for name in ["Flat white", "Cinnamon bun", "Toastie"] {
        assert!(mentions(&app, name), "{name}");
    }
    assert_eq!(app.text_of("open-basket"), "Basket (0)");
    assert!(!app.shows("Your basket is empty") && !has(&app, "total"), "the basket is closed at first");
    app.tap("open-basket");
    assert!(app.shows("Your basket is empty"));
    assert!(!has(&app, "add-toastie") && !has(&app, "open-basket"), "the menu is not visible");
    assert_eq!(app.text_of("total"), "Total $0.00");
    app.tap("back");
    assert!(has(&app, "add-toastie") && !app.shows("Your basket is empty"));
}

#[test]
fn lines_count_and_go_away() {
    let mut app = App::phone();
    add(&mut app, "flat-white", 2);
    add(&mut app, "toastie", 1);
    assert_eq!(app.text_of("open-basket"), "Basket (3)");
    app.tap("open-basket");
    assert_eq!(app.text_of("line-flat-white"), "2 x Flat white");
    assert_eq!(app.text_of("line-toastie"), "1 x Toastie");
    assert!(!has(&app, "line-cinnamon-bun") && !app.shows("Your basket is empty"));
    assert_eq!(app.text_of("subtotal"), "Subtotal $12.95");
    app.tap("remove-flat-white");
    assert_eq!(app.text_of("line-flat-white"), "1 x Flat white");
    app.tap("remove-toastie");
    assert!(!has(&app, "line-toastie"));
    assert_eq!(app.text_of("total"), "Total $3.20");
    app.tap("remove-flat-white");
    assert!(app.shows("Your basket is empty"));
    app.tap("back");
    assert_eq!(app.text_of("open-basket"), "Basket (0)");
}

#[test]
fn the_discount_starts_at_twenty_dollars() {
    let mut app = App::phone();
    add(&mut app, "cinnamon-bun", 6);
    add(&mut app, "flat-white", 1);
    app.tap("open-basket");
    assert_eq!(app.text_of("subtotal"), "Subtotal $20.00");
    assert_eq!(app.text_of("discount"), "Discount -$2.00");
    assert_eq!(app.text_of("total"), "Total $18.00");
    app.tap("remove-flat-white");
    assert_eq!(app.text_of("subtotal"), "Subtotal $16.80");
    assert!(!has(&app, "discount"));
    assert_eq!(app.text_of("total"), "Total $16.80");
}

#[test]
fn the_discount_is_rounded_down() {
    let mut app = App::phone();
    add(&mut app, "toastie", 3);
    add(&mut app, "flat-white", 1);
    app.tap("open-basket");
    assert_eq!(app.text_of("subtotal"), "Subtotal $22.85");
    assert_eq!(app.text_of("discount"), "Discount -$2.28");
    assert_eq!(app.text_of("total"), "Total $20.57");
}

#[test]
fn an_order_is_placed_once() {
    let mut app = App::phone();
    add(&mut app, "toastie", 1);
    app.tap("open-basket");
    app.tap("place-order");
    assert!(app.shows("Thank you! You paid $6.55"));
    assert_eq!(app.text_of("total"), "Total $0.00");
    app.tap("back");
    assert_eq!(app.text_of("open-basket"), "Basket (0)");
    app.tap("add-flat-white");
    app.tap("open-basket");
    assert!(!app.shows("Thank you! You paid $6.55"), "a new order has begun");
    assert_eq!(app.text_of("line-flat-white"), "1 x Flat white");
}

/// The button may be disabled or absent; if it can be tapped, nothing is sold.
#[test]
fn an_empty_order_is_not_placed() {
    let mut app = App::phone();
    app.tap("open-basket");
    let button = app.0.nodes().find(|(id, n)| n.test_id.as_deref() == Some("place-order") && app.visible(*id)).map(|(id, _)| id);
    if let Some(id) = button.filter(|id| app.chain(*id).iter().any(|n| n.event_handlers.contains_key(&EventKind::Tap))) {
        app.send(id, EventKind::Tap, EventPayload::Click);
    }
    assert!(!app.shows("Thank you! You paid $0.00") && app.shows("Your basket is empty"));
}
