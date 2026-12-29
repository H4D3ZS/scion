//! What a scenario found, and the JSON line it becomes.

use serde_json::{Map, Value, json};

/// Evidence kind of a scenario that only read native views.
pub const READBACK: &str = "view-readback";
/// Evidence kind of a scenario whose gestures were injected. It proves everything from the sample
/// queue to the view, and nothing about the OS recognizer in front of it.
pub const INJECTED: &str = "view-readback, injected-at-recognizer-boundary";
/// Evidence kind of the reduced-motion scenario: the preference was written, not the OS setting.
pub const SETTER: &str = "view-readback, preference-injected-at-setter";

/// The result of one scenario.
#[derive(Debug)]
pub struct Outcome {
    pub id: u8,
    pub name: &'static str,
    pub evidence: &'static str,
    checks: Vec<(String, bool, Value)>,
    measured: Map<String, Value>,
    not_run: Option<String>,
}

impl Outcome {
    pub fn new(id: u8, name: &'static str, evidence: &'static str) -> Self {
        Self { id, name, evidence, checks: Vec::new(), measured: Map::new(), not_run: None }
    }

    /// Records an assertion and what was seen.
    pub fn check(&mut self, what: impl Into<String>, ok: bool, saw: impl Into<Value>) {
        self.checks.push((what.into(), ok, saw.into()));
    }

    /// Asserts that `saw` is within `tolerance` of `want`. A missing view reads as NaN and fails.
    pub fn near(&mut self, what: impl Into<String>, saw: f32, want: f32, tolerance: f32) {
        self.check(what, (saw - want).abs() <= tolerance, json!({ "saw": round(saw), "want": round(want) }));
    }

    /// Records a value that is reported but not judged.
    pub fn measure(&mut self, name: &str, value: impl Into<Value>) {
        self.measured.insert(name.to_string(), value.into());
    }

    /// Something outside the app did not happen.
    pub fn not_run(&mut self, why: impl Into<String>) {
        self.not_run = Some(why.into());
    }

    /// `fail` wins over everything, and nothing passes without at least one check.
    pub fn status(&self) -> &'static str {
        if self.checks.iter().any(|(_, ok, _)| !ok) {
            "fail"
        } else if self.not_run.is_some() || self.checks.is_empty() {
            "not_run"
        } else {
            "pass"
        }
    }

    pub fn into_json(self, duration_ms: f64, perf: Value) -> Value {
        let status = self.status();
        let checks: Vec<Value> =
            self.checks.into_iter().map(|(what, ok, saw)| json!({ "what": what, "ok": ok, "saw": saw })).collect();
        json!({
            "id": self.id,
            "name": self.name,
            "status": status,
            "evidence": self.evidence,
            "reason": self.not_run,
            "checks": checks,
            "measured": self.measured,
            "duration_ms": duration_ms.round(),
            "perf": perf,
        })
    }
}

/// Three decimals: enough for a point or an opacity, short enough for a log line.
pub fn round(v: f32) -> Value {
    if v.is_finite() { json!((f64::from(v) * 1000.0).round() / 1000.0) } else { Value::Null }
}

/// [`round`] for the `f64` metrics.
pub fn round64(v: f64) -> Value {
    json!((v * 1000.0).round() / 1000.0)
}
