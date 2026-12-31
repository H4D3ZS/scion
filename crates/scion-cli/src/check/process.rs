//! SCION032 and SCION033: the records of a project's process, and the signatures on them. A project without either has
//! no line in the receipt.

use std::path::Path;

use super::{CheckDiagnostic, GateCheck, Severity, Skip};
use crate::receipts::ReceiptStore;
use crate::sdlc::{Finding, Line, judge};

/// The lines `sdlc_records` and `sdlc_approvals`.
pub(super) fn check_process(root: &Path, store: &ReceiptStore, diagnostics: &mut Vec<CheckDiagnostic>) -> Vec<GateCheck> {
    let Some(judged) = judge(root, store) else { return Vec::new() };
    let lines = [("sdlc_records", "SCION032", false, judged.records), ("sdlc_approvals", "SCION033", true, judged.approvals)];
    let mut checks = Vec::new();
    for (name, code, is_approval, line) in lines {
        let wrong: Vec<&Finding> = judged.findings.iter().filter(|found| found.is_approval == is_approval).collect();
        diagnostics.extend(wrong.iter().map(|found| CheckDiagnostic {
            severity: Severity::Error,
            code: code.to_string(),
            file: found.file.clone(),
            message: found.message.clone(),
        }));
        let (Line::Ran(said) | Line::NotRun(said) | Line::Nothing(said) | Line::Open(said)) = &line;
        checks.push(match &line {
            // What was found stands, whatever else could not be asked.
            _ if !wrong.is_empty() => GateCheck::ran(name, false, format!("{} thing(s) wrong ({code}); {said}", wrong.len())),
            Line::Ran(said) => GateCheck::ran(name, true, said),
            Line::NotRun(why) => GateCheck::skipped(name, Skip::NotRun, why),
            Line::Nothing(why) => GateCheck::skipped(name, Skip::NothingToCheck, why),
            Line::Open(what) => GateCheck::skipped(name, Skip::NotExecuted, what),
        });
    }
    checks
}
