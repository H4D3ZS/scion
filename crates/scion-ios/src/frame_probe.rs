//! The presented-frame probe of the framework comparison (`benchmarks/compare`), ported line for
//! line from `benchmarks/compare/ios_probe/ScionFrameProbe.swift`, which the Flutter and React
//! Native twins run. All three apps are measured by the same instrument: a main-run-loop
//! `CADisplayLink` started at `didFinishLaunching`, recording the interval between consecutive
//! vsync callbacks after a 2 s warm-up, a frame dropped when its interval exceeds 1.15x the
//! (median) frame budget. A main thread busy mounting or drawing delays the callback, so UIKit /
//! Core Animation work is counted the same way for every framework.
//!
//! Runs only when `SCION_BENCH` is set; prints one `SCION_FRAMES {json}` line to stderr after
//! `SCION_BENCH_REPORT_SECONDS` (default 10). Compiled into debug and `devtools` builds only.

#[cfg(target_os = "ios")]
pub(crate) use ios::start;

/// Warm-up before recording, as in the Swift probe.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
const WARMUP_S: f64 = 2.0;

#[derive(Default)]
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
struct ProbeState {
    scenario: String,
    seconds: f64,
    /// Timestamp of the first callback; recording and the report are timed from it.
    started: Option<f64>,
    last: f64,
    intervals: Vec<f64>,
    budgets: Vec<f64>,
    done: bool,
}

#[cfg(target_os = "ios")]
mod ios {
    use std::cell::RefCell;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes, NSString};
    use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};

    use super::{ProbeState, WARMUP_S, report};

    /// Mirrors `SCION_FRAMES` to Apple's unified log (`os_trace_relay`) so pure-Rust
    /// `scion deploy --ios --logs` captures it alongside `stderr`.
    fn log_nslog(message: &str) {
        unsafe extern "C" {
            fn NSLog(format: &NSString, ...);
        }
        let fmt = NSString::from_str("%@");
        let body = NSString::from_str(message);
        // SAFETY: `NSLog` accepts valid `NSString` pointers matching `%@`.
        unsafe {
            NSLog(&fmt, &*body);
        }
    }

    #[derive(Default)]
    pub(crate) struct ProbeIvars {
        state: RefCell<ProbeState>,
    }

    define_class!(
        /// `CADisplayLink` target of the comparison probe.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "ScionFrameProbe"]
        #[ivars = ProbeIvars]
        pub(crate) struct ScionFrameProbe;
    
        unsafe impl NSObjectProtocol for ScionFrameProbe {}
    
        impl ScionFrameProbe {
            #[unsafe(method(tick:))]
            fn tick(&self, link: &CADisplayLink) {
                let (timestamp, target) = (link.timestamp(), link.targetTimestamp());
                let finished = {
                    let mut s = self.ivars().state.borrow_mut();
                    if s.done {
                        return;
                    }
                    let started = *s.started.get_or_insert(timestamp);
                    let elapsed = timestamp - started;
                    if elapsed >= WARMUP_S && s.last > 0.0 {
                        let interval = (timestamp - s.last) * 1000.0;
                        s.intervals.push(interval);
                        s.budgets.push((target - timestamp) * 1000.0);
                    }
                    s.last = timestamp;
                    elapsed >= WARMUP_S + s.seconds
                };
                if finished {
                    link.invalidate();
                    let mut s = self.ivars().state.borrow_mut();
                    s.done = true;
                    let line = format!("SCION_FRAMES {}", report(&s));
                    eprintln!("{line}");
                    log_nslog(&line);
                }
            }
        }
    );
    
    /// Starts the probe when the process runs a comparison scenario (`SCION_BENCH`).
    pub(crate) fn start(mtm: MainThreadMarker) {
        let Ok(scenario) = std::env::var("SCION_BENCH") else {
            return;
        };
        let seconds = std::env::var("SCION_BENCH_REPORT_SECONDS")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(10.0);
        let probe = mtm.alloc::<ScionFrameProbe>().set_ivars(ProbeIvars {
            state: RefCell::new(ProbeState { scenario, seconds, ..ProbeState::default() }),
        });
        // SAFETY: `NSObject::init` on a freshly allocated object with initialized ivars.
        let probe: Retained<ScionFrameProbe> = unsafe { msg_send![super(probe), init] };
        // SAFETY: every Objective-C object is a valid `AnyObject`; the display link retains `probe`
        // (its target) until `invalidate`, and `probe` implements `tick:`.
        let link = unsafe {
            let target: &AnyObject = &*(Retained::as_ptr(&probe).cast::<AnyObject>());
            CADisplayLink::displayLinkWithTarget_selector(target, sel!(tick:))
        };
        // Same request as the Swift probe: up to 120 Hz where the display allows it.
        link.setPreferredFrameRateRange(CAFrameRateRange { minimum: 60.0, maximum: 120.0, preferred: 120.0 });
        // SAFETY: attaching to the main run loop on the main thread with a static mode constant. The
        // run loop retains the link until the probe invalidates it.
        unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
    }
}

/// Nearest-rank percentile, as `ScionFrameProbe.percentiles`.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
fn at(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (p * sorted.len() as f64).ceil() as usize;
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
fn report(s: &ProbeState) -> String {
    let mut budgets = s.budgets.clone();
    budgets.sort_by(f64::total_cmp);
    // Swift: `budgets.sorted().dropFirst(budgets.count / 2).first ?? 16.667`.
    let budget = budgets.get(budgets.len() / 2).copied().unwrap_or(16.667);
    let mut sorted = s.intervals.clone();
    sorted.sort_by(f64::total_cmp);
    let dropped = s.intervals.iter().filter(|i| **i > budget * 1.15).count();
    format!(
        "{{\"framework\":\"scion\",\"scenario\":\"{}\",\"probe\":\"CADisplayLink\",\"hz\":{},\"frames\":{},\
         \"interval_ms\":{{\"p50\":{},\"p95\":{},\"p99\":{},\"p999\":{}}},\"dropped\":{}}}",
        s.scenario.replace(['"', '\\'], ""),
        (1000.0 / budget).round() as i64,
        s.intervals.len(),
        at(&sorted, 0.5),
        at(&sorted, 0.95),
        at(&sorted, 0.99),
        at(&sorted, 0.999),
        dropped
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_matches_the_swift_probe() {
        let mut intervals = vec![16.667; 98];
        intervals.extend([33.3, 50.0]);
        let state = ProbeState {
            scenario: "theme_rebuild".into(),
            intervals,
            budgets: vec![16.667; 100],
            ..ProbeState::default()
        };
        assert_eq!(
            report(&state),
            "{\"framework\":\"scion\",\"scenario\":\"theme_rebuild\",\"probe\":\"CADisplayLink\",\
             \"hz\":60,\"frames\":100,\"interval_ms\":{\"p50\":16.667,\"p95\":16.667,\"p99\":33.3,\
             \"p999\":50},\"dropped\":2}"
        );
    }
}
