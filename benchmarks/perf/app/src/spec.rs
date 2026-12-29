//! Which run this is: `perf:<workload>:<arm>` in `SCION_BENCH`, which both platforms' launchers pass on.

use crate::workloads::Workload;

/// Which of two implementations of a component a run mounts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arm {
    /// The one Scion draws.
    Custom,
    /// The one the platform draws, where the host has it.
    Native,
}

impl Arm {
    /// The name in reports.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Custom => "custom",
            Self::Native => "native",
        }
    }
}

/// One run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    /// What it does.
    pub workload: Workload,
    /// With which implementation. Workloads without two of them run as `custom`.
    pub arm: Arm,
    /// Measured seconds, after the warm-up.
    pub seconds: f64,
}

impl Spec {
    /// Reads `perf:<workload>[:<arm>]`. `None` for anything it does not know, never a default: a run that
    /// quietly measured something else would be worse than none.
    #[must_use]
    pub fn parse(text: &str, seconds: f64) -> Option<Self> {
        let mut parts = text.trim().strip_prefix("perf:")?.split(':');
        let workload = Workload::parse(parts.next()?)?;
        let arm = match parts.next() {
            None | Some("custom") => Arm::Custom,
            Some("native") if workload.has_arms() => Arm::Native,
            Some(_) => return None,
        };
        (parts.next().is_none() && seconds > 0.0).then_some(Self { workload, arm, seconds })
    }

    /// The run the launcher asked for.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        let seconds = std::env::var("SCION_BENCH_REPORT_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(10.0);
        Self::parse(&std::env::var("SCION_BENCH").ok()?, seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_is_named_exactly_or_not_at_all() {
        let spec = Spec::parse("perf:pair_switch:native", 5.0).expect("a pair");
        assert_eq!((spec.workload, spec.arm), (Workload::PairSwitch, Arm::Native));
        assert_eq!(Spec::parse("perf:list_scroll", 5.0).map(|s| s.arm), Some(Arm::Custom));
        for wrong in ["perf:nope", "list_scroll", "perf:list_scroll:native", "perf:pair_switch:fast", "perf:pair_switch:native:x"] {
            assert_eq!(Spec::parse(wrong, 5.0), None, "{wrong}");
        }
        assert_eq!(Spec::parse("perf:list_scroll", 0.0), None);
    }
}
