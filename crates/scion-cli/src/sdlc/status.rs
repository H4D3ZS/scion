//! The records as other commands show them: `docs/sdlc/STATUS.md` for people who read the repository, and a few lines for
//! whoever goes on with the work.

use std::path::Path;

use super::{Record, Records, Settings, judge};
use crate::receipts::ReceiptStore;

/// Where [`page`] is written.
pub const STATUS_FILE: &str = "docs/sdlc/STATUS.md";

/// The most lines [`brief`] has.
const MOST: usize = 5;

/// Every record in one table, below the line `generated`. None without records.
///
/// It has what is in the files and nothing that depends on the source or the computer, or it would be out of date after
/// every change.
pub(crate) fn page(root: &Path, generated: &str) -> Option<String> {
    let settings = Settings::read(root).ok().flatten()?;
    let records = Records::read(root);
    let row = |record: &Record| {
        let title = record.text("title").or(record.text("version")).unwrap_or_default().replace('|', "\\|");
        let state = record.text("state").map_or_else(String::new, |state| format!(", {state}"));
        format!("- **{}**{state}: {title}\n", record.id)
    };
    let rows: String = records.all.iter().rev().map(row).collect();
    (!rows.is_empty()).then(|| {
        format!(
            "# Where the work stands\n\n{generated}\n\nThis project works as `{}`. Here is what the records say. What passed on the source as it is \
             now, and what somebody has approved, `scion check` says.\n\n{rows}",
            settings.methodology.name()
        )
    })
}

/// What is in progress in the project at `root` and what comes next, in a few lines. Empty for a project without
/// `[sdlc]`.
#[must_use]
pub fn brief(root: &Path) -> Vec<String> {
    let Some(judged) = judge(root, &ReceiptStore::default()) else { return Vec::new() };
    let more = judged.working.len().saturating_sub(MOST - 1);
    let mut lines: Vec<String> = judged.working.into_iter().take(MOST - 1).collect();
    if more > 0 {
        lines.pop();
        lines.push(format!("and {} more in progress", more + 1));
    }
    match (judged.next, judged.findings.first()) {
        (Some(next), _) => lines.push(format!("Next: {next}")),
        (None, Some(wrong)) => lines.push(format!("First: {}: {}", wrong.file, wrong.message)),
        (None, None) => {}
    }
    lines
}
