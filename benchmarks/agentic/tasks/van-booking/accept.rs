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

fn to_step_2(app: &mut App, name: &str, age: &str) {
    fill(app, "name", name);
    fill(app, "age", age);
    app.tap("next");
}

fn to_step_3(app: &mut App, pickup: &str, back: &str) {
    fill(app, "pickup", pickup);
    fill(app, "return", back);
    app.tap("next");
}

const NAME: &str = "Enter the driver's name";
const AGE: &str = "Drivers must be 21 to 80 years old";
const PICKUP: &str = "Pick-up must be a day from 1 to 30";
const RETURN: &str = "Return must be a later day, up to 31";

#[test]
fn only_the_current_step_is_visible() {
    let mut app = App::phone();
    assert_eq!(app.text_of("step"), "Step 1 of 3");
    assert!(has(&app, "name") && !has(&app, "pickup") && !has(&app, "cost"));
    to_step_2(&mut app, "Ana Cruz", "34");
    assert_eq!(app.text_of("step"), "Step 2 of 3");
    assert!(!has(&app, "name") && has(&app, "pickup") && !has(&app, "confirm"));
    to_step_3(&mut app, "3", "5");
    assert_eq!(app.text_of("step"), "Step 3 of 3");
    assert!(!has(&app, "pickup") && has(&app, "confirm"));
}

#[test]
fn the_driver_is_checked() {
    let mut app = App::phone();
    assert!(!app.shows(NAME) && !app.shows(AGE));
    fill(&mut app, "name", "   ");
    app.tap("next");
    assert!(app.shows(NAME) && app.shows(AGE));
    fill(&mut app, "name", "Ana");
    for age in ["20", "81", "thirty", "30.5"] {
        fill(&mut app, "age", age);
        app.tap("next");
        assert_eq!(app.text_of("step"), "Step 1 of 3", "age {age}");
        assert!(app.shows(AGE) && !app.shows(NAME), "age {age}");
    }
    fill(&mut app, "age", "21");
    app.tap("next");
    assert_eq!(app.text_of("step"), "Step 2 of 3");
    app.tap("back");
    assert!(!app.shows(AGE) && !app.shows(NAME));
}

#[test]
fn the_days_are_checked() {
    let mut app = App::phone();
    to_step_2(&mut app, "Ana", "80");
    assert!(!app.shows(PICKUP) && !app.shows(RETURN));
    for pickup in ["0", "31", ""] {
        to_step_3(&mut app, pickup, "31");
        assert!(app.shows(PICKUP), "pick-up `{pickup}`");
    }
    for back in ["10", "9", "32", "soon"] {
        to_step_3(&mut app, "10", back);
        assert_eq!(app.text_of("step"), "Step 2 of 3", "return `{back}`");
        assert!(app.shows(RETURN) && !app.shows(PICKUP), "return `{back}`");
    }
    to_step_3(&mut app, "10", "11");
    assert_eq!(app.text_of("summary-days"), "Day 10 to 11, 1 day");
    assert_eq!(app.text_of("cost"), "Cost $45");
}

#[test]
fn going_back_keeps_everything_and_the_summary_follows() {
    let mut app = App::phone();
    to_step_2(&mut app, "  Ana Cruz ", "34");
    app.tap("insurance");
    to_step_3(&mut app, "3", "5");
    assert_eq!(app.text_of("summary-driver"), "Ana Cruz, 34 years old");
    assert_eq!(app.text_of("summary-days"), "Day 3 to 5, 2 days");
    assert_eq!(app.text_of("cost"), "Cost $106");
    app.tap("back");
    assert_eq!((value(&app, "pickup"), value(&app, "return")), ("3".to_string(), "5".to_string()));
    app.tap("back");
    assert_eq!(value(&app, "age"), "34");
    to_step_2(&mut app, "Ben Ito", "50");
    app.tap("insurance");
    fill(&mut app, "return", "6");
    app.tap("next");
    assert_eq!(app.text_of("summary-driver"), "Ben Ito, 50 years old");
    assert_eq!(app.text_of("cost"), "Cost $135");
}

#[test]
fn every_seventh_day_is_free() {
    for (back, plain, insured) in [("7", "Cost $270", "Cost $318"), ("8", "Cost $270", "Cost $326"), ("15", "Cost $540", "Cost $652")] {
        let mut app = App::phone();
        to_step_2(&mut app, "Ana", "34");
        to_step_3(&mut app, "1", back);
        assert_eq!(app.text_of("cost"), plain, "until day {back}");
        app.tap("back");
        app.tap("insurance");
        app.tap("next");
        assert_eq!(app.text_of("cost"), insured, "until day {back}");
    }
}

#[test]
fn a_new_booking_starts_empty() {
    let mut app = App::phone();
    to_step_2(&mut app, " Ana Cruz", "34");
    app.tap("insurance");
    to_step_3(&mut app, "3", "5");
    app.tap("confirm");
    assert!(app.shows("Booked for Ana Cruz") && !has(&app, "step") && !has(&app, "confirm") && !has(&app, "back"));
    app.tap("new-booking");
    assert!(!app.shows("Booked for Ana Cruz"));
    assert_eq!(app.text_of("step"), "Step 1 of 3");
    assert!(value(&app, "name").is_empty() && value(&app, "age").is_empty());
    assert!(!app.shows(NAME));
    to_step_2(&mut app, "Ben", "40");
    assert!(value(&app, "pickup").is_empty() && value(&app, "return").is_empty());
    to_step_3(&mut app, "1", "2");
    assert_eq!(app.text_of("cost"), "Cost $45", "the insurance is off again");
}
