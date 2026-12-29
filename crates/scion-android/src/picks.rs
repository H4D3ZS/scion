//! How the runner's `ScionPicks` answers for a document or photo picker: a line for each thing chosen, its
//! fields separated by tabs. No line at all is a cancel. A line that begins with a tab stands for a choice
//! that could not be had, or for a picker that failed, and says why: such an answer is never a cancel.

/// What came of the things that were chosen.
#[derive(Debug, PartialEq, Eq)]
pub struct Picked<'a> {
    /// The fields of each one that can be used. Empty only after a cancel.
    pub items: Vec<Vec<&'a str>>,
    /// Why each of the others cannot.
    pub lost: Vec<&'a str>,
}

/// Reads an answer whose records have at least `fields` fields.
///
/// # Errors
/// Why nothing is left, when it was not a cancel.
pub fn read(records: &str, fields: usize) -> Result<Picked<'_>, String> {
    let mut picked = Picked { items: Vec::new(), lost: Vec::new() };
    for line in records.lines() {
        let record: Vec<&str> = line.split('\t').collect();
        if let Some(why) = line.strip_prefix('\t') {
            picked.lost.push(why);
        } else if record.len() < fields {
            picked.lost.push("the runner's answer is cut short");
        } else {
            picked.items.push(record);
        }
    }
    if picked.items.is_empty() && !picked.lost.is_empty() {
        return Err(picked.lost.join("; "));
    }
    Ok(picked)
}
