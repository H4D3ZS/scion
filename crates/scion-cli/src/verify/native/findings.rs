//! What is wrong in a tree of native views, read from the JSON that the host wrote (`scion-ios/src/app/capture/tree.rs`).

use serde::Serialize;
use serde_json::Value;

use super::super::{AuditViolation, FINGER, ViolationKind, breaks_nowhere, is_value};

/// The frames of Rust are on the pixel grid, and so are those of UIKit, but on another one when the scale differs.
const SAME: f64 = 1.0;
/// Text that is this much taller than its view is cut where a person sees it.
const CUT: f64 = 1.0;

/// Findings in one tree.
#[derive(Default)]
pub struct Read {
    /// What is wrong.
    pub violations: Vec<AuditViolation>,
    /// Controls that no touch could be tried on, because they are not in the window now.
    pub unreached: usize,
    /// Sheets that UIKit showed in a window of their own.
    pub sheets: usize,
    /// Each text as Apple and as the mock measured it.
    pub measured: Vec<Measured>,
    /// Each text that is drawn smaller than the user asked for.
    pub held_back: Vec<HeldBack>,
    /// Texts, other than amounts and titles of buttons, whose own limit of lines leaves out their end.
    pub shortened: usize,
    /// Texts of several styles. Where their words break is not looked at.
    pub rich: usize,
}

/// A text that does not grow as far as the user's text size asks: it has a limit of its own, or no room.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HeldBack {
    /// The route it is on.
    pub route: String,
    /// The picture in which it is held back most.
    pub scenario: String,
    /// The text.
    pub text: String,
    /// Its test id, if it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// How much larger than usual it is drawn there.
    pub shown: f64,
    /// How much larger than usual the user wants text.
    pub asked: f64,
    /// The pictures of this route in which it is held back.
    pub pictures: usize,
}

/// `all` as one entry for each text of a route, those that are held back most first.
pub(super) fn held_back(all: Vec<HeldBack>) -> Vec<HeldBack> {
    let mut kept: Vec<HeldBack> = Vec::new();
    let share = |held: &HeldBack| held.shown / held.asked.max(0.01);
    for held in all {
        let same = |one: &&mut HeldBack| (&one.route, &one.text, &one.tag) == (&held.route, &held.text, &held.tag);
        match kept.iter_mut().find(same) {
            Some(one) => {
                let pictures = one.pictures + held.pictures;
                if share(&held) < share(one) {
                    *one = held;
                }
                one.pictures = pictures;
            }
            None => kept.push(held),
        }
    }
    kept.sort_by(|a, b| share(a).total_cmp(&share(b)));
    kept
}

/// One text, measured twice.
#[derive(Clone, Debug, Serialize)]
pub struct Measured {
    /// Where.
    pub scenario: String,
    /// The text.
    pub text: String,
    /// Its font size, enlargement included.
    pub font: f64,
    /// The width it has.
    pub room: f64,
    /// Apple: width in one line, and height in the room there is.
    pub apple: [f64; 2],
    /// The mock: the same.
    pub mock: [f64; 2],
}

/// How far the mock of the headless audit is from Apple.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Measuring {
    /// Texts compared.
    pub texts: usize,
    /// Texts that need more room than the mock says: the headless audit passes what is cut or broken here.
    pub mock_too_small: usize,
    /// Texts that need less: the headless audit complains about what is fine.
    pub mock_too_large: usize,
    /// Apple's width divided by the mock's, in the middle of all texts, and in the lowest and highest hundredth.
    pub width_ratio: [f64; 3],
    /// The worst of those that need more, by how many lines.
    pub examples: Vec<Measured>,
    #[serde(skip)]
    all: Vec<Measured>,
}

impl Measured {
    /// Lines more than the mock says, less than none when it is fewer.
    fn lines_more(&self) -> f64 {
        (self.apple[1] - self.mock[1]) / (self.font * 1.25).max(1.0)
    }
}

impl Measuring {
    pub(super) fn add(&mut self, mut measured: Vec<Measured>) {
        self.all.append(&mut measured);
    }

    pub(super) fn finish(&mut self) {
        self.texts = self.all.len();
        // Two measurers never agree to the point. A line more or less is what changes a layout.
        self.mock_too_small = self.all.iter().filter(|m| m.lines_more() > 0.6).count();
        self.mock_too_large = self.all.iter().filter(|m| m.lines_more() < -0.6).count();
        let mut ratios: Vec<f64> = self.all.iter().filter(|m| m.mock[0] > 0.0).map(|m| m.apple[0] / m.mock[0]).collect();
        ratios.sort_by(f64::total_cmp);
        if let Some(last) = ratios.len().checked_sub(1) {
            let at = |part: usize| (ratios[last * part / 100] * 100.0).round() / 100.0;
            self.width_ratio = [at(50), at(1), at(99)];
        }
        self.all.sort_by(|a, b| b.lines_more().total_cmp(&a.lines_more()));
        self.all.dedup_by(|a, b| a.text == b.text);
        self.examples = std::mem::take(&mut self.all).into_iter().filter(|m| m.lines_more() > 0.6).take(12).collect();
    }
}

/// A rectangle: left, top, width, height.
type Rect = [f64; 4];

fn rect(value: &Value) -> Option<Rect> {
    let part = |at: usize| value.get(at).and_then(Value::as_f64);
    Some([part(0)?, part(1)?, part(2)?, part(3)?])
}

fn pair(value: &Value) -> Option<[f64; 2]> {
    Some([value.get(0)?.as_f64()?, value.get(1)?.as_f64()?])
}

struct Audit<'a> {
    scenario: &'a str,
    window: [f64; 2],
    read: Read,
    shown: Vec<String>,
}

/// What the views above one say about it.
#[derive(Clone, Copy)]
struct Above {
    /// Whether something above scrolls sideways, and whether up and down.
    scrolls: [bool; 2],
    /// Where a person can get to by scrolling: from left to right, and from top to bottom.
    reach: [[f64; 2]; 2],
    /// Something above takes its touches and its label for it.
    grouped: bool,
}

impl Above {
    /// Nothing scrolls yet: what is in the window.
    fn window([width, height]: [f64; 2]) -> Self {
        Self { scrolls: [false; 2], reach: [[0.0, width], [0.0, height]], grouped: false }
    }

    /// The same inside `view`. A list leads down and not sideways, so each direction is asked for itself.
    fn inside(mut self, view: &Value) -> Self {
        let (Some(content), Some(frame)) = (rect(&view["content"]), rect(&view["frame"])) else { return self };
        for way in 0..2 {
            if content[way + 2] > frame[way + 2] + SAME {
                let begins = frame[way] - content[way];
                self.scrolls[way] = true;
                self.reach[way] = [begins, begins + content[way + 2]];
            }
        }
        self
    }
}

/// Reads the `tree` of `scenario`, which is to show the route `id`.
#[must_use]
pub fn read(scenario: &str, id: Option<&str>, tree: &Value) -> Read {
    let window = pair(&tree["window"]).unwrap_or_default();
    let mut audit = Audit { scenario, window, read: Read::default(), shown: Vec::new() };
    if let Some(asked) = pair(&tree["asked"])
        && ((asked[0] - window[0]).abs() > SAME || (asked[1] - window[1]).abs() > SAME)
    {
        let message = format!("the window was to be {}x{} and is {}x{}", asked[0], asked[1], window[0], window[1]);
        audit.found(ViolationKind::NativeFrameDiffers, None, message);
    }
    audit.view(&tree["tree"], Above::window(window));
    let sheet = &tree["sheet"];
    if let Some(window) = pair(&sheet["window"]) {
        audit.window = window;
        audit.view(&sheet["tree"], Above::window(window));
        audit.read.sheets += 1;
    }
    if let Some(id) = id
        && !audit.shown.iter().any(|shown| shown == id)
    {
        let seen = if audit.shown.is_empty() { "no route".to_string() } else { audit.shown.join(", ") };
        audit.found(ViolationKind::RouteNotShown, None, format!("`{id}` was opened and the app shows {seen}"));
    }
    audit.read
}

/// How a view is called in a finding.
fn name(view: &Value) -> String {
    let class = view["class"].as_str().unwrap_or("a view");
    let node = &view["node"];
    let said = [&node["text"], &view["text"], &view["label"], &node["tag"]].into_iter().find_map(Value::as_str);
    said.map_or_else(|| class.to_string(), |said| format!("{class} '{said}'"))
}

impl Audit<'_> {
    fn found(&mut self, kind: ViolationKind, view: Option<&Value>, message: String) {
        let node = view.map(|view| &view["node"]);
        let id = node.and_then(|node| node["id"].as_u64()).unwrap_or(0);
        let tag = node.and_then(|node| node["tag"].as_str()).map(str::to_string);
        self.read.violations.push(AuditViolation::new(self.scenario, kind, id, tag, message));
    }

    fn view(&mut self, view: &Value, above: Above) {
        // Nobody sees what is hidden, and nothing below it was written down. `"seen": null` says that nothing of a view
        // is in the window; without the key all of it is.
        if view["hidden"] == true {
            return;
        }
        let node = &view["node"];
        if let (Some(route), Some(_)) =
            (node["tag"].as_str().and_then(|tag| tag.strip_prefix(scion_core::ROUTE_TAG)), rect(&view["frame"]))
            && view.get("seen").is_none_or(|seen| !seen.is_null())
        {
            self.shown.push(route.to_string());
        }
        if node.is_object() {
            self.frame(view, node);
            self.place(view, node, above);
            self.text(view, node);
            self.held_back(node);
            if node["interactive"] == true {
                self.control(view, node, above);
            }
        } else {
            self.system_text(view);
            self.icon(view);
        }
        let grouped = above.grouped || node["in_group"] == true || node["a11y_hidden"] == true;
        let below = Above { grouped, ..above.inside(view) };
        for child in view["children"].as_array().into_iter().flatten() {
            self.view(child, below);
        }
    }

    /// Rust decides every frame. UIKit has to have taken it.
    fn frame(&mut self, view: &Value, node: &Value) {
        let (Some(rust), Some(native)) = (rect(&node["rust"]), rect(&node["native"])) else { return };
        // A transform is motion's, which has its own tests.
        if node["moved"] == true || rust.iter().zip(&native).all(|(a, b)| (a - b).abs() <= SAME) {
            return;
        }
        let of = |r: Rect| format!("{:.0},{:.0} {:.0}x{:.0}", r[0], r[1], r[2], r[3]);
        let message = format!("{} is at {} and Rust computed {}", name(view), of(native), of(rust));
        self.found(ViolationKind::NativeFrameDiffers, Some(view), message);
    }

    /// Text and controls have to be in the window, or where scrolling leads to.
    fn place(&mut self, view: &Value, node: &Value, above: Above) {
        let kind = node["kind"].as_str().unwrap_or_default();
        let tells = node["interactive"] == true || (kind == "Text" && node["text"].is_string());
        let Some([left, top, width, height]) = rect(&view["frame"]) else { return };
        if !tells || node["moved"] == true || width <= 0.0 || height <= 0.0 {
            return;
        }
        let [across, down] = above.reach;
        let out_by = [across[0] - left, down[0] - top, left + width - across[1], top + height - down[1]];
        if let Some(most) = out_by.into_iter().max_by(f64::total_cmp).filter(|most| *most > SAME) {
            let out_of = if above.scrolls == [false; 2] { "the window, and nothing there scrolls" } else { "where scrolling leads to" };
            let message = format!("{} reaches {most:.0}pt out of {out_of}", name(view));
            self.found(ViolationKind::OffScreen, Some(view), message);
        }
    }

    fn text(&mut self, view: &Value, node: &Value) {
        let Some(text) = node["text"].as_str() else { return };
        let Some([_, _, width, height]) = rect(&view["frame"]) else { return };
        let font = node["font"].as_f64().unwrap_or(0.0);
        if let (Some(apple), Some(mock)) = (pair(&node["apple"]), pair(&node["mock"])) {
            let scenario = self.scenario.to_string();
            self.read.measured.push(Measured { scenario, text: text.to_string(), font, room: width, apple, mock });
        }
        self.read.rich += usize::from(node["rich"] == true);
        let Some(needs) = pair(&node["needs"]) else { return };
        let (cut, button) = (node["cut"] == true, node["kind"] == "Button");
        if cut && button {
            let message = format!("the title of {} needs {:.0}pt and has {width:.0}pt: its middle is left out", name(view), needs[0]);
            self.found(ViolationKind::TextTruncation, Some(view), message);
        } else if cut && is_value(text) {
            let message = format!("{} is cut: its lines do not fit {width:.0}pt at {font:.0}pt", name(view));
            self.found(ViolationKind::ValueCut, Some(view), message);
        } else if needs[1] > height + CUT {
            let message = format!("{} needs {:.0}pt of height as Apple draws it and has {height:.0}pt", name(view), needs[1]);
            self.found(ViolationKind::TextTruncation, Some(view), message);
        } else if cut {
            self.read.shortened += 1;
        }
        if let Some(word) = node["broken"].as_str().filter(|word| breaks_nowhere(word)) {
            let message = format!("{} breaks inside `{word}` at {font:.0}pt in {width:.0}pt", name(view));
            self.found(ViolationKind::WordBroken, Some(view), message);
        }
    }

    fn held_back(&mut self, node: &Value) {
        let (Some([shown, asked]), Some(text)) = (pair(&node["type"]), node["text"].as_str()) else { return };
        self.read.held_back.push(HeldBack {
            route: String::new(),
            scenario: self.scenario.to_string(),
            text: text.to_string(),
            tag: node["tag"].as_str().map(str::to_string),
            shown,
            asked,
            pictures: 1,
        });
    }

    /// A label inside a control of UIKit, such as the title of a tab.
    fn system_text(&mut self, view: &Value) {
        if view["cut"] == true
            && let (Some(needs), Some(frame)) = (pair(&view["needs"]), rect(&view["frame"]))
        {
            let message = format!("{} of a system control needs {:.0}pt and has {:.0}pt", name(view), needs[0], frame[2]);
            self.found(ViolationKind::TextTruncation, Some(view), message);
        }
    }

    /// The icon and the label of a system control, such as those of a tab, each have a place of their own.
    fn icon(&mut self, view: &Value) {
        let Some(control) = rect(&view["frame"]) else { return };
        let parts = || view["children"].as_array().into_iter().flatten().filter(|part| part["hidden"] != true && part["node"].is_null());
        let icons = parts().filter(|part| part["class"] == "UIImageView").filter_map(|icon| rect(&icon["frame"]));
        // As wide as the control it is its background.
        let icons: Vec<Rect> = icons.filter(|icon| icon[2] < control[2] * 0.8).collect();
        for label in parts().filter(|part| part["text"].is_string()) {
            let Some(at) = rect(&label["frame"]) else { continue };
            let shared = |icon: &Rect| {
                let along = |way: usize| (icon[way] + icon[way + 2]).min(at[way] + at[way + 2]) - icon[way].max(at[way]);
                along(0).max(0.0) * along(1).max(0.0)
            };
            // Letters have air around them, so the frames may touch.
            if icons.iter().any(|icon| shared(icon) > at[2] * at[3] * 0.2) {
                self.found(ViolationKind::IconOnLabel, Some(label), format!("the icon of a system control lies on {}", name(label)));
            }
        }
    }

    fn control(&mut self, view: &Value, node: &Value, above: Above) {
        let silent = above.grouped || node["in_group"] == true || node["a11y_hidden"] == true;
        let says = [&view["label"], &view["placeholder"], &view["text"]].into_iter().any(Value::is_string);
        if !silent && !says {
            self.found(ViolationKind::MissingA11yLabel, Some(view), format!("{} has nothing for VoiceOver to say", name(view)));
        }
        let Some([_, _, width, height]) = rect(&view["frame"]) else { return };
        let outside = view.get("seen").is_some();
        // Whether scrolling brings out the part that is not seen now.
        let comes = rect(&view["seen"]).is_some_and(|seen| {
            (0..2).any(|way| above.scrolls[way] && seen[way + 2] < [width, height][way])
        });
        if let Some(instead) = node["touch_reaches"].as_str() {
            // What a scroller cuts in two is under its edge, and comes out when it is scrolled.
            if node["comes_free"] == true || comes {
                self.read.unreached += 1;
                return;
            }
            let message = format!("a touch in the middle of {} reaches {instead}", name(view));
            self.found(ViolationKind::ControlCovered, Some(view), message);
            return;
        }
        // Cut by the edge of what it scrolls in, it says nothing about how large it is.
        let touch = if outside { None } else { pair(&node["touch"]) };
        self.read.unreached += usize::from(outside);
        let [across, down] = touch.unwrap_or([width, height]);
        let finger = f64::from(FINGER) - 0.6;
        // A switch gets its room from around it, which is only known where a touch was tried.
        let unknown = touch.is_none() && outside && node["kind"] == "Switch";
        if !unknown && (across.max(width) < finger || down.max(height) < finger) {
            let size = format!("{:.0}x{:.0}", across.max(width), down.max(height));
            let message = format!("{} takes a touch on {size}pt, less than 44x44", name(view));
            self.found(ViolationKind::TouchTargetTooSmall, Some(view), message);
        }
    }
}
