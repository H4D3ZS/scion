//! Prints what the native views show, twice a second.

use scion_core::motion_probe::{self, Command, Details, ScrollDetail, ShownRect, TextDetail};
use scion_core::responsive::WidthClass;
use serde_json::{Map, Value, json};

use crate::LINE_PREFIX;
use crate::pages;

/// Seconds between two reports.
const EVERY: f64 = 0.5;

/// Starts the report. A rebuild finds it running.
pub fn start() {
    if motion_probe::installed() {
        return;
    }
    let mut next = 0.0;
    let mut seq = 0_u64;
    motion_probe::install(move |snapshot| {
        let mut commands = Vec::new();
        if let Some(details) = motion_probe::take_details() {
            seq += 1;
            commands.push(Command::Line(format!("{LINE_PREFIX}{}", state(seq, &details))));
        }
        if snapshot.now_s >= next {
            next = snapshot.now_s + EVERY;
            motion_probe::want_details();
        }
        commands
    });
}

/// Two decimals: enough to see a pixel at any density.
fn round(value: f32) -> Value {
    json!((f64::from(value) * 100.0).round() / 100.0)
}

fn rect(r: ShownRect) -> Value {
    [r.x, r.y, r.width, r.height].map(round).to_vec().into()
}

/// One report.
pub fn state(seq: u64, details: &Details) -> Value {
    let viewport = details.viewport;
    let safe = viewport.safe_insets;
    let safe = [safe.left, safe.top, safe.right, safe.bottom].map(round);
    let environment = motion_probe::environment();
    let counts = pages::counts();
    let roles = pages::roles();
    let mut views = Map::new();
    for (node, detail) in &details.views {
        let Some((name, _)) = roles.iter().find(|(_, id)| id == node) else { continue };
        let scroll = detail.scroll.map(|ScrollDetail { x, y, content_width, content_height }| {
            [x, y, content_width, content_height].map(round)
        });
        let text = detail.text.map(|TextDetail { font_size, needed_width, needed_height }| {
            [font_size, needed_width, needed_height].map(round)
        });
        views.insert(
            (*name).to_string(),
            json!({ "window": rect(detail.window), "seen": detail.seen.map(rect), "scroll": scroll, "text": text }),
        );
    }
    json!({
        "kind": "state",
        "seq": seq,
        "platform": environment.platform,
        "device": environment.device,
        "page": pages::page(),
        "width_class": format!("{:?}", WidthClass::from_width(viewport.width)),
        "viewport": {
            "width": round(viewport.width),
            "height": round(viewport.height),
            "scale": round(viewport.scale_factor),
            "font_scale": round(viewport.font_scale),
            "dark": viewport.dark_mode,
            "safe": safe,
            "keyboard": round(viewport.keyboard_height),
        },
        "os_scale": round(details.scale),
        "taps": { "button": counts.button, "card": counts.card, "inner": counts.inner, "jump": counts.jump },
        "scrolls": counts.scrolls,
        "lifecycle": counts.lifecycle.iter().map(|e| format!("{e:?}")).collect::<Vec<_>>(),
        "views": views,
    })
}
