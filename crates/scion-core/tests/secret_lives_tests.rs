//! Random lives of an app with secret fields. Whatever happens in between, no secret that was typed is ever in what a
//! host writes down: not after the phone went dark, not from a tab that waits, not from a step that is over.

use std::cell::RefCell;
use std::rc::Rc;

use scion_core::{
    ContainerKind, LayoutDirection, NodeBuilder, ResolvedTextStyle, Runtime, Signal, StateSnapshot, TextContent, UiContext,
    Viewport,
};

/// The fields of one screen. The first is plain, the others take secrets.
#[derive(Clone, Copy)]
struct Fields {
    plain: Signal<String>,
    secrets: [Signal<String>; 5],
    /// Whether the last secret is still being asked for, as in a step of a sign-up.
    asks: Signal<bool>,
}

type Made = Rc<RefCell<Vec<(u32, Fields)>>>;

struct App {
    tab: Signal<u32>,
    /// Which tabs were opened in this tree. A screen that nobody opened since is not built.
    visited: Rc<RefCell<Vec<u32>>>,
    made: Made,
    /// A passcode that no screen owns.
    shared: Signal<String>,
}

fn screen<'a>(cx: &'a mut UiContext<'_>, tab: u32, made: &Made) -> NodeBuilder<'a> {
    let plain = cx.use_state(String::new());
    // Each on a line of its own. Made by one line they would be rows of a loop, which are never written down, and this
    // test would pass whatever became of the secrets.
    let secrets = [
        cx.use_state(String::new()),
        cx.use_state(String::new()),
        cx.use_state(String::new()),
        cx.use_state(String::new()),
        cx.use_state(String::new()),
    ];
    let asks = cx.use_state(true);
    cx.restores(asks);
    made.borrow_mut().push((tab, Fields { plain, secrets, asks }));
    cx.vstack(move |cx| {
        cx.text_input(plain);
        cx.text_input(secrets[0]).font_family("scion:secure");
        cx.text_input(secrets[1]).content_type(TextContent::OneTimeCode);
        cx.text_input(secrets[2]).private();
        // Masked by a closure, after it was made as an ordinary one.
        cx.text_input(secrets[3]).reactive(move |patch| {
            patch.set_text_style(ResolvedTextStyle { font_family: Some("scion:secure".into()), ..Default::default() });
            patch.set_text(secrets[3].get());
        });
        cx.dynamic(ContainerKind::VStack, move || asks.get(), move |cx, asks| {
            if *asks { cx.text_input(secrets[4]).content_type(TextContent::NewPassword) } else { cx.text("Thank you") }
        });
    })
}

/// As `RouterHost` does it: the open tab is built, and another one when it is opened.
fn build(rt: &mut Runtime, open: u32) -> App {
    let (visited, made) = (Rc::new(RefCell::new(vec![open])), Made::default());
    let (keys, out) = (Rc::clone(&visited), Rc::clone(&made));
    let (tab, shared) = rt.build(|cx| {
        let (tab, shared) = (cx.use_state(open), cx.use_state(String::new()));
        cx.vstack(move |cx| {
            cx.text_input(shared).content_type(TextContent::OneTimeCode);
            cx.keyed(ContainerKind::ZStack, move || { tab.get(); keys.borrow().clone() }, move |cx, id: &u32| {
                screen(cx, *id, &out)
            });
        });
        (tab, shared)
    });
    rt.flush_mutations();
    App { tab, visited, made, shared }
}

/// The same sequence on every machine.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }
}

/// One life, step by step. Answers how often something plain was in what was written down.
fn live(seed: u64) -> u32 {
    let mut dice = Dice(seed);
    let mut rt = Runtime::new();
    let mut app = build(&mut rt, 1);
    let (mut secrets, mut plain) = (Vec::<String>::new(), 0);
    let mut lived = Vec::new();
    for step in 0..25 {
        let open = app.tab.get_untracked();
        let fields = app.made.borrow().iter().rev().find(|(tab, _)| *tab == open).map(|(_, fields)| *fields);
        let what = dice.roll(12);
        lived.push(what);
        match what {
            0..=3 => {
                let secret = format!("s3cret-{seed}-{step};");
                let which = dice.roll(6) as usize;
                let signal = fields.map_or(app.shared, |fields| fields.secrets.get(which).copied().unwrap_or(app.shared));
                signal.set(secret.clone());
                secrets.push(secret);
            }
            4 => fields.into_iter().for_each(|fields| fields.plain.set(format!("plain-{step};"))),
            5 => fields.into_iter().for_each(|fields| fields.asks.set(false)),
            6 | 7 => {
                let tab = 1 + dice.roll(3) as u32;
                if !app.visited.borrow().contains(&tab) {
                    app.visited.borrow_mut().push(tab);
                }
                app.tab.set(tab);
            }
            8..=10 => {
                let now = rt.viewport();
                rt.set_viewport(match dice.roll(3) {
                    0 => Viewport { dark_mode: !now.dark_mode, ..now },
                    1 => Viewport { font_scale: if now.font_scale > 1.0 { 1.0 } else { 2.0 }, ..now },
                    _ => Viewport { direction: if now.direction.is_rtl() { LayoutDirection::Ltr } else { LayoutDirection::Rtl }, ..now },
                });
                // What a host does then. Without a switch it is the app that asked to start over.
                if rt.needs_restyle() || dice.roll(6) == 0 {
                    let open = app.tab.get_untracked();
                    let mut next = rt.successor();
                    app = build(&mut next, open);
                    next.adopt_mounted_from(&rt);
                    rt = next;
                }
            }
            _ => {
                let left = rt.snapshot_state(|_| None).to_bytes();
                rt = Runtime::new();
                rt.restore_state(&StateSnapshot::from_bytes(&left).unwrap());
                app = build(&mut rt, 1 + dice.roll(3) as u32);
            }
        }
        rt.flush_mutations();
        let left = String::from_utf8_lossy(&rt.snapshot_state(|_| None).to_bytes()).into_owned();
        for secret in &secrets {
            assert!(!left.contains(secret), "life {seed}, step {step}: {secret} is written down after {lived:?}");
        }
        plain += u32::from(left.contains("plain-"));
    }
    plain
}

#[test]
fn no_life_of_an_app_writes_a_secret_down() {
    let plain: u32 = (1..=1500).map(live).sum();
    assert!(plain > 5_000, "only {plain} of the states had something in them, so this shows little");
}

/// The screen above is kept with its secrets left out. Were it not kept at all, the lives would show nothing.
#[test]
fn a_secret_costs_the_field_beside_it_nothing() {
    let mut rt = Runtime::new();
    let app = build(&mut rt, 1);
    let fields = app.made.borrow()[0].1;
    fields.plain.set("plain;".into());
    let left = |rt: &Runtime| String::from_utf8_lossy(&rt.snapshot_state(|_| None).to_bytes()).into_owned();
    assert!(left(&rt).contains("plain;"));
    fields.secrets.iter().for_each(|secret| secret.set("s3cret".into()));
    rt.flush_mutations();
    assert!(left(&rt).contains("plain;") && !left(&rt).contains("s3cret"));
}
