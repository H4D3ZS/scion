//! Root-confined project workspace behind the `scion mcp` editing tools: symlink-safe path
//! resolution, whitelisted read-only search, and atomic unified-diff application.
//!
//! Every path a client sends is relative to the workspace root, must not contain `..` and
//! must stay inside the root after following symlinks on disk, so a hostile diff or query can
//! neither read nor write outside the project. Writes go through `write-temp + rename` and a
//! multi-file patch is checked in full before the first file is touched.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use scion_core::Redacted;
use serde::Serialize;

use crate::redact;

/// File extensions `search` reads; anything else (binaries, caches, archives) is skipped.
pub const SEARCHABLE_EXTENSIONS: &[&str] = &[
    "rs", "toml", "md", "txt", "json", "yaml", "yml", "java", "kt", "swift", "m", "h", "html",
    "css", "js", "ts", "xml", "plist", "sh", "lock",
];

/// Directories `search` never descends into.
pub const SKIPPED_DIRS: &[&str] = &[".git", "target", "node_modules", ".scion", "dist"];

/// Largest file `search` opens (bytes); bigger ones are reported as skipped.
pub const MAX_SEARCH_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Hard cap on hits a single `search` returns.
pub const MAX_SEARCH_RESULTS: usize = 200;

/// Largest unified diff `patch_apply` accepts (bytes).
pub const MAX_PATCH_BYTES: usize = 4 * 1024 * 1024;

/// A project directory the MCP tools may read and, unless read-only, patch.
#[derive(Clone, Debug)]
pub struct Workspace {
    root: PathBuf,
    read_only: bool,
    /// The passwords and tokens in this process's environment, which no line may show or be found by.
    secrets: Redacted<Vec<String>>,
}

/// One `search` hit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SearchHit {
    /// Root-relative path with `/` separators.
    pub path: String,
    /// 1-based line number.
    pub line: usize,
    /// The matching line with its credentials masked, without its newline (truncated to 400 chars).
    pub text: String,
}

/// Result of a `search`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SearchReport {
    /// The substring that was searched for.
    pub query: String,
    /// Matching lines, in path then line order.
    pub hits: Vec<SearchHit>,
    /// Whitelisted files that were opened.
    pub files_scanned: usize,
    /// `true` when [`MAX_SEARCH_RESULTS`] (or the caller's `max_results`) cut the list short.
    pub truncated: bool,
    /// Files skipped for being too large.
    pub skipped_large: usize,
}

/// What `patch_apply` did to one file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PatchedFile {
    /// Root-relative path.
    pub path: String,
    /// `created`, `modified` or `deleted`.
    pub action: &'static str,
    /// Hunks applied to this file.
    pub hunks: usize,
}

/// Result of a successful `patch_apply`: every file listed was written atomically.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PatchReport {
    /// Files written, in diff order.
    pub files: Vec<PatchedFile>,
}

impl Workspace {
    /// Opens `root` (which must be an existing directory) as a workspace.
    ///
    /// # Errors
    /// When `root` does not exist or cannot be canonicalized.
    pub fn open(root: &Path, read_only: bool) -> Result<Self, String> {
        let root = root
            .canonicalize()
            .map_err(|e| format!("workspace root {}: {e}", root.display()))?;
        if !root.is_dir() {
            return Err(format!("workspace root {} is not a directory", root.display()));
        }
        Ok(Self { root, read_only, secrets: Redacted::new(redact::environment_secrets()) })
    }

    /// Canonical root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether `patch_apply` is refused.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Resolves a client-supplied root-relative path to an absolute one inside the root.
    ///
    /// Rejects absolute paths, `..`, empty paths, and any path whose existing prefix resolves
    /// (through symlinks) outside the root. The final component may not exist yet so new files
    /// can be created, but if it exists and is a symlink it must point inside the root too.
    ///
    /// # Errors
    /// With a message naming the rejected path and why.
    pub fn resolve(&self, rel: &str) -> Result<PathBuf, String> {
        let rel = rel.trim();
        if rel.is_empty() {
            return Err("empty path".to_string());
        }
        let candidate = Path::new(rel);
        if candidate.is_absolute() || rel.starts_with('/') || rel.starts_with('\\') {
            return Err(format!("absolute paths are not allowed: {rel}"));
        }
        let mut clean = PathBuf::new();
        for component in candidate.components() {
            match component {
                Component::Normal(part) => clean.push(part),
                Component::CurDir => {}
                Component::ParentDir => {
                    return Err(format!("`..` is not allowed in paths: {rel}"));
                }
                Component::RootDir | Component::Prefix(_) => {
                    return Err(format!("absolute paths are not allowed: {rel}"));
                }
            }
        }
        if clean.as_os_str().is_empty() {
            return Err(format!("path resolves to the root itself: {rel}"));
        }
        let full = self.root.join(&clean);

        // Walk the longest existing prefix through symlinks and make sure it stays inside.
        let mut existing = full.clone();
        while existing.symlink_metadata().is_err() {
            match existing.parent() {
                Some(parent) => existing = parent.to_path_buf(),
                None => break,
            }
        }
        let real = existing
            .canonicalize()
            .map_err(|e| format!("cannot resolve {rel}: {e}"))?;
        if !real.starts_with(&self.root) {
            return Err(format!("path escapes the workspace root: {rel}"));
        }
        Ok(full)
    }

    /// Refuses a [resolved](Self::resolve) path in a `.git` or `.cargo` directory, by its own name
    /// or through a symlink: Git and Cargo run the commands named there. Disks may ignore case.
    /// And what a person has approved, with the list of who may: no tool has a say there.
    fn refuse_tool_config(&self, rel: &str, path: &Path) -> Result<(), String> {
        let real = path
            .ancestors()
            .find_map(|existing| existing.canonicalize().ok())
            .unwrap_or_default();
        let guarded = |path: &Path| {
            path.strip_prefix(&self.root)
                .unwrap_or(path)
                .components()
                .any(|part| {
                    let part = part.as_os_str();
                    part.eq_ignore_ascii_case(".git") || part.eq_ignore_ascii_case(".cargo")
                })
        };
        let approval = |path: &Path| {
            let parts: Vec<String> = path
                .strip_prefix(&self.root)
                .unwrap_or(path)
                .components()
                .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
                .collect();
            parts.windows(3).any(|at| at[0] == "docs" && at[1] == "sdlc" && ["approvals", "approvers"].contains(&at[2].as_str()))
        };
        if approval(path) || approval(&real) {
            return Err(format!("{rel} says what a person has approved; a person writes it"));
        }
        if guarded(path) || guarded(&real) {
            return Err(format!(
                "{rel} is Git or Cargo configuration, which can run commands; edit it yourself"
            ));
        }
        Ok(())
    }

    /// The name of the file at a [resolved](Self::resolve) `path` below the root, as the disk has it. A disk can open
    /// `a.plist` under other names too: in another case, and on a Mac with a `ſ` for the `s`.
    fn name_on_disk(&self, path: &Path) -> String {
        let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        real.strip_prefix(&self.root).unwrap_or(&real).to_string_lossy().into_owned()
    }

    /// Reads a text file inside the root.
    ///
    /// # Errors
    /// When the path is rejected by [`Self::resolve`] or is not readable UTF-8.
    pub fn read_text(&self, rel: &str) -> Result<String, String> {
        let path = self.resolve(rel)?;
        fs::read_to_string(&path).map_err(|e| format!("read {rel}: {e}"))
    }

    /// The `text` of the file `rel` as an agent may see it: the same lines, with the credentials masked.
    pub fn masked(&self, rel: &str, text: &str) -> String {
        let name = self.resolve(rel).map_or_else(|_| rel.to_string(), |path| self.name_on_disk(&path));
        redact::mask_file(&name, text, &self.secrets)
    }

    /// Takes credentials out of every string in `value`, which was read from a file of the project.
    pub(crate) fn mask_value(&self, value: &mut serde_json::Value) {
        redact::mask_value(value, &self.secrets);
    }

    /// Case-sensitive substring search over whitelisted text files under `subdir` (root when
    /// `None`). It searches what it shows, the lines with their credentials [masked](Self::masked), so
    /// that whether there is a hit says nothing about a value that is not shown. Symlinked files and directories are skipped so a planted link cannot pull
    /// content from outside the root into the results.
    ///
    /// # Errors
    /// When `query` is empty or `subdir` is rejected by [`Self::resolve`].
    pub fn search(
        &self,
        query: &str,
        subdir: Option<&str>,
        extensions: Option<&[String]>,
        max_results: Option<usize>,
    ) -> Result<SearchReport, String> {
        if query.is_empty() {
            return Err("search requires a non-empty `query`".to_string());
        }
        let start = match subdir {
            Some(sub) => self.resolve(sub)?,
            None => self.root.clone(),
        };
        let limit = max_results
            .unwrap_or(MAX_SEARCH_RESULTS)
            .clamp(1, MAX_SEARCH_RESULTS);
        let mut report = SearchReport {
            query: query.to_string(),
            ..SearchReport::default()
        };
        let mut stack = vec![start];
        'walk: while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<_> = entries.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                let path = entry.path();
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                // `DirEntry::metadata` does not follow symlinks on Unix: links are skipped.
                if meta.file_type().is_symlink() {
                    continue;
                }
                if meta.is_dir() {
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    if !SKIPPED_DIRS.contains(&name.as_ref()) {
                        stack.push(path);
                    }
                    continue;
                }
                if !meta.is_file() {
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or_default();
                let allowed = match extensions {
                    Some(list) if !list.is_empty() => list.iter().any(|x| x == ext),
                    _ => SEARCHABLE_EXTENSIONS.contains(&ext),
                };
                if !allowed {
                    continue;
                }
                if meta.len() > MAX_SEARCH_FILE_BYTES {
                    report.skipped_large += 1;
                    continue;
                }
                let Ok(text) = fs::read_to_string(&path) else {
                    continue;
                };
                report.files_scanned += 1;
                let rel = path
                    .strip_prefix(&self.root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                for (idx, line) in redact::find_in_file(&rel, &text, &self.secrets, query) {
                    if report.hits.len() >= limit {
                        report.truncated = true;
                        break 'walk;
                    }
                    report.hits.push(SearchHit {
                        path: rel.clone(),
                        line: idx + 1,
                        text: line.chars().take(400).collect(),
                    });
                }
            }
        }
        Ok(report)
    }

    /// Applies a unified diff (one or more files) atomically.
    ///
    /// Every file's new content is computed and every path validated before anything is
    /// written; each write goes to a temp file in the same directory and is renamed into
    /// place. A failure part-way through writing restores the files already replaced.
    ///
    /// # Errors
    /// In read-only mode, for malformed diffs, for paths rejected by [`Self::resolve`] or inside
    /// `.git` or `.cargo`, when a hunk's context does not match the file on disk, and when `search` would show
    /// something of the patched file that it [masks](Self::masked) now (nothing is written then).
    pub fn patch_apply(&self, diff: &str) -> Result<PatchReport, String> {
        if self.read_only {
            return Err("workspace is read-only: patch_apply is disabled".to_string());
        }
        if diff.len() > MAX_PATCH_BYTES {
            return Err(format!("diff exceeds {MAX_PATCH_BYTES} bytes"));
        }
        let files = parse_unified_diff(diff)?;
        if files.is_empty() {
            return Err("diff contains no file sections (`--- a/..` / `+++ b/..`)".to_string());
        }

        // Plan: path -> (absolute path, new content or None for delete, action, hunk count).
        let mut plan: Vec<(String, PathBuf, Option<String>, &'static str, usize)> = Vec::new();
        for file in &files {
            let (rel, path) = match (&file.old, &file.new) {
                (None, None) => return Err("diff section with neither old nor new path".into()),
                (Some(old), None) => (old.clone(), self.resolve(old)?),
                (_, Some(new)) => (new.clone(), self.resolve(new)?),
            };
            self.refuse_tool_config(&rel, &path)?;
            if let Some(old) = &file.old
                && let Some(new) = &file.new
                && old != new
            {
                return Err(format!("renames are not supported ({old} -> {new})"));
            }
            // `./a.rs` is `a.rs`, and so is `A.rs` where the disk ignores case. The second would undo the first.
            let on_disk = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            if plan.iter().any(|(_, planned, ..)| on_disk(planned) == on_disk(&path)) {
                return Err(format!("{rel} appears twice in the diff"));
            }
            let is_create = file.old.is_none();
            let is_delete = file.new.is_none();
            let current = if is_create {
                if path.symlink_metadata().is_ok() {
                    return Err(format!("{rel} already exists; the diff creates it"));
                }
                String::new()
            } else {
                if path.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
                    return Err(format!("{rel} is a symlink; refusing to patch through it"));
                }
                fs::read_to_string(&path).map_err(|e| format!("{rel}: {e}"))?
            };
            let patched = apply_hunks(&current, &file.hunks, &rel)?;
            if redact::uncovers(&self.name_on_disk(&path), &current, &patched, &self.secrets) {
                return Err(format!("{rel}: with this patch a line could be read that is masked as a secret now; edit the file yourself"));
            }
            if is_delete {
                if !patched.is_empty() {
                    return Err(format!(
                        "{rel}: diff deletes the file but hunks leave content behind"
                    ));
                }
                plan.push((rel, path, None, "deleted", file.hunks.len()));
            } else if is_create {
                plan.push((rel, path, Some(patched), "created", file.hunks.len()));
            } else {
                plan.push((rel, path, Some(patched), "modified", file.hunks.len()));
            }
        }

        // Execute with rollback.
        let mut written: Vec<(PathBuf, Option<String>)> = Vec::new();
        let mut report = PatchReport::default();
        for (rel, path, content, action, hunks) in plan {
            let previous = fs::read_to_string(&path).ok();
            let result = match &content {
                // Two new names can be one file, too, and that shows when the first is there.
                Some(_) if action == "created" && path.symlink_metadata().is_ok() => Err("it exists by now".to_string()),
                Some(text) => atomic_write(&path, text),
                None => fs::remove_file(&path).map_err(|e| e.to_string()),
            };
            if let Err(err) = result {
                for (p, prev) in written.iter().rev() {
                    match prev {
                        Some(text) => {
                            let _ = atomic_write(p, text);
                        }
                        None => {
                            let _ = fs::remove_file(p);
                        }
                    }
                }
                return Err(format!("{rel}: write failed ({err}); earlier files restored"));
            }
            written.push((path, previous));
            report.files.push(PatchedFile {
                path: rel,
                action,
                hunks,
            });
        }
        Ok(report)
    }
}

/// Writes `text` to a sibling temp file and renames it over `path` (creating parents).
fn atomic_write(path: &Path, text: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "path has no parent".to_string())?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let tmp = parent.join(format!(".{name}.scion-patch-{}.tmp", std::process::id()));
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}

/// One `--- / +++` section of a unified diff.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileDiff {
    /// Old path (`None` for `/dev/null`, i.e. a new file).
    pub old: Option<String>,
    /// New path (`None` for `/dev/null`, i.e. a deleted file).
    pub new: Option<String>,
    /// Hunks in file order.
    pub hunks: Vec<Hunk>,
}

/// One `@@ -a,b +c,d @@` hunk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hunk {
    /// 1-based first line in the old file.
    pub old_start: usize,
    /// Old-file lines covered (context + removed).
    pub old_count: usize,
    /// 1-based first line in the new file.
    pub new_start: usize,
    /// New-file lines covered (context + added).
    pub new_count: usize,
    /// Body lines in order.
    pub lines: Vec<HunkLine>,
}

/// A hunk body line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HunkLine {
    /// Unchanged line (` ` prefix).
    Context(String),
    /// Removed line (`-` prefix).
    Remove(String),
    /// Added line (`+` prefix).
    Add(String),
}

fn strip_diff_path(raw: &str) -> Option<String> {
    let raw = raw.split('\t').next().unwrap_or(raw).trim();
    if raw == "/dev/null" {
        return None;
    }
    let raw = raw
        .strip_prefix("a/")
        .or_else(|| raw.strip_prefix("b/"))
        .unwrap_or(raw);
    Some(raw.to_string())
}

fn parse_range(spec: &str) -> Option<(usize, usize)> {
    let spec = spec.strip_prefix('-').or_else(|| spec.strip_prefix('+'))?;
    match spec.split_once(',') {
        Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
        None => Some((spec.parse().ok()?, 1)),
    }
}

/// Parses a unified diff into per-file hunks, rejecting malformed input with a line-numbered
/// message.
///
/// # Errors
/// On missing `+++` after `---`, hunk lines outside a hunk, bad `@@` headers, unknown line
/// prefixes and hunk bodies whose line counts disagree with their header.
pub fn parse_unified_diff(diff: &str) -> Result<Vec<FileDiff>, String> {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut lines = diff.lines().enumerate().peekable();
    while let Some((idx, line)) = lines.next() {
        let n = idx + 1;
        if let Some(old) = line.strip_prefix("--- ") {
            let Some((_, next)) = lines.next() else {
                return Err(format!("line {n}: `---` without a following `+++`"));
            };
            let Some(new) = next.strip_prefix("+++ ") else {
                return Err(format!("line {}: expected `+++` after `---`", n + 1));
            };
            files.push(FileDiff {
                old: strip_diff_path(old),
                new: strip_diff_path(new),
                hunks: Vec::new(),
            });
            continue;
        }
        if let Some(header) = line.strip_prefix("@@ ") {
            let Some(file) = files.last_mut() else {
                return Err(format!("line {n}: hunk before any `---`/`+++` header"));
            };
            let body = header
                .split(" @@")
                .next()
                .ok_or_else(|| format!("line {n}: malformed hunk header"))?;
            let mut parts = body.split_whitespace();
            let (old_start, old_count) = parts
                .next()
                .and_then(parse_range)
                .ok_or_else(|| format!("line {n}: malformed hunk header `{line}`"))?;
            let (new_start, new_count) = parts
                .next()
                .and_then(parse_range)
                .ok_or_else(|| format!("line {n}: malformed hunk header `{line}`"))?;
            let mut hunk = Hunk {
                old_start,
                old_count,
                new_start,
                new_count,
                lines: Vec::new(),
            };
            let (mut seen_old, mut seen_new) = (0usize, 0usize);
            while seen_old < old_count || seen_new < new_count {
                let Some((bidx, body_line)) = lines.next() else {
                    return Err(format!(
                        "line {n}: hunk ends early (expected -{old_count} +{new_count} lines)"
                    ));
                };
                let bn = bidx + 1;
                match body_line.chars().next() {
                    Some(' ') => {
                        hunk.lines.push(HunkLine::Context(body_line[1..].to_string()));
                        seen_old += 1;
                        seen_new += 1;
                    }
                    None => {
                        // Some tools emit a bare empty line for an empty context line.
                        hunk.lines.push(HunkLine::Context(String::new()));
                        seen_old += 1;
                        seen_new += 1;
                    }
                    Some('-') => {
                        hunk.lines.push(HunkLine::Remove(body_line[1..].to_string()));
                        seen_old += 1;
                    }
                    Some('+') => {
                        hunk.lines.push(HunkLine::Add(body_line[1..].to_string()));
                        seen_new += 1;
                    }
                    Some('\\') => {} // "\ No newline at end of file"
                    _ => {
                        return Err(format!(
                            "line {bn}: unexpected line in hunk body: `{body_line}`"
                        ));
                    }
                }
                if seen_old > old_count || seen_new > new_count {
                    return Err(format!("line {bn}: hunk body longer than its header declares"));
                }
            }
            // Swallow a trailing "\ No newline at end of file".
            if lines.peek().is_some_and(|(_, l)| l.starts_with('\\')) {
                lines.next();
            }
            file.hunks.push(hunk);
            continue;
        }
        // `diff --git`, `index`, `new file mode`, blank lines and other metadata are ignored.
        if line.is_empty()
            || line.starts_with("diff ")
            || line.starts_with("index ")
            || line.starts_with("new file mode")
            || line.starts_with("deleted file mode")
            || line.starts_with("similarity index")
            || line.starts_with("old mode")
            || line.starts_with("new mode")
        {
            continue;
        }
        if files.is_empty() {
            return Err(format!("line {n}: expected a `--- a/<path>` header, found `{line}`"));
        }
        return Err(format!("line {n}: unexpected line outside a hunk: `{line}`"));
    }
    for file in &files {
        if file.hunks.is_empty() {
            return Err(format!(
                "{}: file section has no hunks",
                file.new.as_deref().or(file.old.as_deref()).unwrap_or("?")
            ));
        }
    }
    Ok(files)
}

/// Applies `hunks` to `original`, requiring exact context matches (searched first at the
/// declared line, then anywhere in the file when the position drifted). A line that stays is the same to the byte,
/// with the end it had, and a new one ends as most lines of the file do.
fn apply_hunks(original: &str, hunks: &[Hunk], rel: &str) -> Result<String, String> {
    let had_trailing_newline = original.ends_with('\n') || original.is_empty();
    let (mut lines, mut ends): (Vec<String>, Vec<&'static str>) = original.split_inclusive('\n').map(line_and_end).unzip();
    let usual = if ends.iter().filter(|end| **end == "\r\n").count() * 2 > ends.len() { "\r\n" } else { "\n" };
    let mut offset: isize = 0;
    for (hi, hunk) in hunks.iter().enumerate() {
        let old_lines: Vec<&str> = hunk
            .lines
            .iter()
            .filter_map(|l| match l {
                HunkLine::Context(s) | HunkLine::Remove(s) => Some(s.as_str()),
                HunkLine::Add(_) => None,
            })
            .collect();
        let declared = if hunk.old_count == 0 {
            // Insertion into an empty region: `-0,0` means "before line 1".
            hunk.old_start
        } else {
            hunk.old_start.saturating_sub(1)
        };
        let guess = (declared as isize + offset).max(0) as usize;
        let position = if old_lines.is_empty() {
            Some(guess.min(lines.len()))
        } else {
            find_block(&lines, &old_lines, guess)
        };
        let Some(at) = position else {
            return Err(format!(
                "{rel}: hunk {} (@@ -{},{} @@) does not match the file; refusing to apply",
                hi + 1,
                hunk.old_start,
                hunk.old_count
            ));
        };
        let (mut new_lines, mut new_ends) = (Vec::new(), Vec::new());
        let mut old = at;
        for line in &hunk.lines {
            match line {
                HunkLine::Context(text) => {
                    new_lines.push(text.clone());
                    new_ends.push(ends[old]);
                    old += 1;
                }
                HunkLine::Remove(_) => old += 1,
                HunkLine::Add(text) => {
                    new_lines.push(text.clone());
                    new_ends.push(usual);
                }
            }
        }
        offset += new_lines.len() as isize - old_lines.len() as isize;
        lines.splice(at..old, new_lines);
        ends.splice(at..old, new_ends);
    }
    let last = lines.len().saturating_sub(1);
    let pieces = lines.iter().zip(&ends).enumerate().flat_map(|(nth, (line, end))| {
        let end = match (*end, nth == last) {
            (_, true) if !had_trailing_newline => "",
            // It was the last line, without an end, and is not any more.
            ("", _) => usual,
            (end, _) => end,
        };
        [line.as_str(), end]
    });
    Ok(pieces.collect())
}

/// A line of a file without its end, and the end, as [`str::lines`] tells them apart.
fn line_and_end(line: &str) -> (String, &'static str) {
    let (text, end) = match (line.strip_suffix("\r\n"), line.strip_suffix('\n')) {
        (Some(text), _) => (text, "\r\n"),
        (_, Some(text)) => (text, "\n"),
        _ => (line, ""),
    };
    (text.to_string(), end)
}

/// Finds `needle` in `haystack`, preferring the occurrence nearest `guess`.
fn find_block(haystack: &[String], needle: &[&str], guess: usize) -> Option<usize> {
    if needle.len() > haystack.len() {
        return None;
    }
    let matches_at = |at: usize| {
        haystack[at..at + needle.len()]
            .iter()
            .zip(needle)
            .all(|(a, b)| a == b)
    };
    let last = haystack.len() - needle.len();
    let guess = guess.min(last);
    if matches_at(guess) {
        return Some(guess);
    }
    for delta in 1..=last.max(guess) {
        if guess >= delta && matches_at(guess - delta) {
            return Some(guess - delta);
        }
        if guess + delta <= last && matches_at(guess + delta) {
            return Some(guess + delta);
        }
    }
    None
}

/// Builds a compact map `{ "<rel path>": "<action>" }` for a report, for log lines.
pub fn summarize(report: &PatchReport) -> BTreeMap<String, &'static str> {
    report
        .files
        .iter()
        .map(|f| (f.path.clone(), f.action))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "scion_workspace_{tag}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {\n    println!(\"hi\");\n}\n").unwrap();
        fs::write(dir.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
        dir
    }

    #[test]
    fn resolve_rejects_parent_traversal_and_absolute_paths() {
        let root = temp_root("resolve");
        let ws = Workspace::open(&root, false).unwrap();
        assert!(ws.resolve("../etc/passwd").unwrap_err().contains("`..`"));
        assert!(ws.resolve("src/../../x").unwrap_err().contains("`..`"));
        assert!(ws.resolve("/etc/passwd").unwrap_err().contains("absolute"));
        assert!(ws.resolve("").is_err());
        assert!(ws.resolve(".").is_err());
        assert!(ws.resolve("src/main.rs").is_ok());
        assert!(ws.resolve("src/new_file.rs").is_ok(), "new files may be created");
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn resolve_rejects_symlinks_that_escape_the_root() {
        let root = temp_root("symlink");
        let outside = std::env::temp_dir().join(format!("scion_ws_outside_{}", std::process::id()));
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "top secret").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), root.join("link.txt")).unwrap();

        let ws = Workspace::open(&root, false).unwrap();
        assert!(ws.resolve("escape/secret.txt").unwrap_err().contains("escapes"));
        assert!(ws.resolve("escape/new.txt").unwrap_err().contains("escapes"));
        assert!(ws.resolve("link.txt").unwrap_err().contains("escapes"));
        assert!(ws.read_text("link.txt").is_err());
        // Search never follows the links either.
        let report = ws.search("top secret", None, None, None).unwrap();
        assert!(report.hits.is_empty());
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn search_is_whitelisted_and_skips_build_dirs() {
        let root = temp_root("search");
        fs::create_dir_all(root.join("target")).unwrap();
        fs::write(root.join("target/junk.rs"), "println!").unwrap();
        fs::write(root.join("blob.bin"), "println!").unwrap();
        let ws = Workspace::open(&root, true).unwrap();
        let report = ws.search("println!", None, None, None).unwrap();
        assert_eq!(report.hits.len(), 1);
        assert_eq!(report.hits[0].path, "src/main.rs");
        assert_eq!(report.hits[0].line, 2);
        let scoped = ws.search("name", Some("src"), None, None).unwrap();
        assert!(scoped.hits.is_empty());
        let capped = ws.search("n", None, None, Some(1)).unwrap();
        assert_eq!(capped.hits.len(), 1);
        assert!(capped.truncated);
        assert!(ws.search("", None, None, None).is_err());
        assert!(ws.search("x", Some("../"), None, None).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn patch_apply_modifies_creates_and_deletes_atomically() {
        let root = temp_root("patch");
        let ws = Workspace::open(&root, false).unwrap();
        let diff = "\
--- a/src/main.rs
+++ b/src/main.rs
@@ -1,3 +1,4 @@
 fn main() {
-    println!(\"hi\");
+    println!(\"hello\");
+    println!(\"world\");
 }
--- /dev/null
+++ b/src/lib.rs
@@ -0,0 +1,2 @@
+pub fn two() -> u8 {
+    2
--- a/Cargo.toml
+++ /dev/null
@@ -1,2 +0,0 @@
-[package]
-name = \"demo\"
";
        let report = ws.patch_apply(diff).unwrap();
        let actions = summarize(&report);
        assert_eq!(actions["src/main.rs"], "modified");
        assert_eq!(actions["src/lib.rs"], "created");
        assert_eq!(actions["Cargo.toml"], "deleted");
        assert_eq!(
            fs::read_to_string(root.join("src/main.rs")).unwrap(),
            "fn main() {\n    println!(\"hello\");\n    println!(\"world\");\n}\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("src/lib.rs")).unwrap(),
            "pub fn two() -> u8 {\n    2\n"
        );
        assert!(!root.join("Cargo.toml").exists());
        assert!(
            fs::read_dir(root.join("src"))
                .unwrap()
                .flatten()
                .all(|e| !e.file_name().to_string_lossy().contains(".tmp")),
            "no temp files left behind"
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// What hides a line can be the line above it, which says nothing secret and can be changed.
    #[test]
    fn a_patch_does_not_uncover_what_search_masks() {
        let root = temp_root("uncover");
        let key = "# ours\n-----BEGIN PRIVATE KEY-----\nMIIhunter2\nhunter2==\n-----END PRIVATE KEY-----\nuser = 1\n";
        let yaml = "a:\n  password: |\n    hunter2\n  user: ada\n";
        fs::write(root.join("k.txt"), key).unwrap();
        fs::write(root.join("a.yaml"), yaml).unwrap();
        fs::write(root.join("two.txt"), key).unwrap();
        let ws = Workspace::open(&root, false).unwrap();
        let seen = || ws.search("hunter2", None, None, None).unwrap().hits.len();
        assert_eq!(seen(), 0);
        let patch = |file: &str, body: &str| ws.patch_apply(&format!("--- a/{file}\n+++ b/{file}\n{body}"));
        for (file, body) in [
            ("k.txt", "@@ -2,1 +2,1 @@\n------BEGIN PRIVATE KEY-----\n+x\n"),
            ("k.txt", "@@ -2,1 +2,2 @@\n -----BEGIN PRIVATE KEY-----\n+-----END PRIVATE KEY-----\n"),
            ("a.yaml", "@@ -2,1 +2,1 @@\n-  password: |\n+  note: |\n"),
            ("a.yaml", "@@ -2,1 +2,2 @@\n   password: |\n+  note: |\n"),
        ] {
            let err = patch(file, body).unwrap_err();
            assert!(err.contains("masked as a secret") && !err.contains("hunter2"), "{body}: {err}");
        }
        // Under another name for the same file. Where the disk has no such file, there is nothing to patch.
        for name in ["a.YAML", "A.yaml", "a.yaml/.", "./a.yaml"] {
            let err = patch(name, "@@ -2,1 +2,1 @@\n-  password: |\n+  note: |\n").unwrap_err();
            assert!(err.contains("masked as a secret") || !root.join(name).exists(), "{name}: {err}");
            assert!(ws.read_text(name).is_err() || !ws.masked(name, yaml).contains("hunter2"), "{name}");
        }
        // A carriage return belongs to the line or to its end, as what stands behind it changes.
        for (file, text, body) in [
            ("r.txt", "-----BEGIN PRIVATE KEY-----\nhunter2\r\r\n-----END PRIVATE KEY-----\n", "@@ -1,1 +0,0 @@\n------BEGIN PRIVATE KEY-----\n"),
            ("r.yaml", "password:\n  hunter2\r", "@@ -1,1 +1,1 @@\n-password:\n+note:\n@@ -2,0 +3,1 @@\n+x: 1\n"),
        ] {
            fs::write(root.join(file), text).unwrap();
            assert!(patch(file, body).unwrap_err().contains("masked as a secret"), "{file}");
        }
        assert_eq!(fs::read_to_string(root.join("k.txt")).unwrap(), key);
        assert_eq!(fs::read_to_string(root.join("a.yaml")).unwrap(), yaml);
        // A line that is put into the key hides nothing less, and the rest of the file is free.
        patch("k.txt", "@@ -2,1 +2,2 @@\n -----BEGIN PRIVATE KEY-----\n+# a note\n").unwrap();
        patch("k.txt", "@@ -1,1 +1,1 @@\n-# ours\n+# theirs\n").unwrap();
        patch("a.yaml", "@@ -4,1 +4,1 @@\n-  user: ada\n+  user: bob\n").unwrap();
        // In two steps: the first alone uncovers nothing.
        patch("two.txt", "@@ -2,1 +2,1 @@\n------BEGIN PRIVATE KEY-----\n+-----BEGIN PRIVATE KEY----- x y\n").unwrap();
        let second = patch("two.txt", "@@ -2,1 +2,2 @@\n -----BEGIN PRIVATE KEY----- x y\n+# a note\n");
        assert!(second.unwrap_err().contains("masked as a secret"));
        assert_eq!(seen(), 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn patch_apply_rejects_malformed_diffs_without_writing() {
        let root = temp_root("malformed");
        let ws = Workspace::open(&root, false).unwrap();
        let before = fs::read_to_string(root.join("src/main.rs")).unwrap();

        let cases = [
            ("", "no file sections"),
            ("hello world\n", "expected a `--- a/<path>` header"),
            ("--- a/src/main.rs\n", "without a following"),
            ("--- a/src/main.rs\n+++ b/src/main.rs\n", "no hunks"),
            (
                "--- a/src/main.rs\n+++ b/src/main.rs\n@@ bogus @@\n fn main() {\n",
                "malformed hunk header",
            ),
            (
                "--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1,3 +1,3 @@\n fn main() {\n",
                "ends early",
            ),
            (
                "--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1,1 +1,1 @@\n?weird\n",
                "unexpected line in hunk body",
            ),
            (
                "--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1,1 +1,1 @@\n-not in file\n+x\n",
                "does not match",
            ),
            (
                "--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1,1 +1,1 @@\n fn main() {\n@@ -1,1 +1,1 @@\n fn main() {\n--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1,1 +1,1 @@\n fn main() {\n",
                "appears twice",
            ),
        ];
        for (diff, expected) in cases {
            let err = ws.patch_apply(diff).unwrap_err();
            assert!(err.contains(expected), "diff {diff:?} gave {err:?}, wanted {expected:?}");
        }
        assert_eq!(fs::read_to_string(root.join("src/main.rs")).unwrap(), before);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn patch_apply_is_all_or_nothing_across_files() {
        let root = temp_root("allornothing");
        let ws = Workspace::open(&root, false).unwrap();
        // First file valid, second file's hunk does not match: nothing may change.
        let diff = "\
--- a/src/main.rs
+++ b/src/main.rs
@@ -1,1 +1,1 @@
-fn main() {
+fn main() { // edited
--- a/Cargo.toml
+++ b/Cargo.toml
@@ -1,1 +1,1 @@
-[workspace]
+[package]
";
        assert!(ws.patch_apply(diff).unwrap_err().contains("does not match"));
        assert!(fs::read_to_string(root.join("src/main.rs"))
            .unwrap()
            .starts_with("fn main() {\n"));
        let _ = fs::remove_dir_all(&root);
    }

    /// The names were compared as they were written, so the second part was applied to the file as it was before the first.
    #[test]
    fn patch_apply_knows_one_file_by_each_of_its_names() {
        let root = temp_root("twonames");
        let ws = Workspace::open(&root, false).unwrap();
        let ignores_case = root.join("CARGO.TOML").exists();
        let edit = |name: &str| format!("--- a/{name}\n+++ b/{name}\n@@ -1,1 +1,1 @@\n-[package]\n+[package] # {name}\n");
        let create = |name: &str| format!("--- /dev/null\n+++ b/{name}\n@@ -0,0 +1,1 @@\n+{name}\n");
        let before = fs::read_to_string(root.join("Cargo.toml")).unwrap();
        for (first, second, is_one_file) in [("Cargo.toml", "./Cargo.toml", true), ("Cargo.toml", "CARGO.TOML", ignores_case)] {
            if is_one_file {
                let err = ws.patch_apply(&(edit(first) + &edit(second))).unwrap_err();
                assert!(err.contains("appears twice"), "{second}: {err}");
                assert_eq!(fs::read_to_string(root.join("Cargo.toml")).unwrap(), before);
            }
        }
        assert!(ws.patch_apply(&(create("new.txt") + &create("./new.txt"))).unwrap_err().contains("appears twice"));
        let both = ws.patch_apply(&(create("new.txt") + &create("NEW.txt")));
        assert_eq!(both.is_err(), ignores_case, "{both:?}");
        assert_eq!(root.join("new.txt").exists(), !ignores_case, "the first is taken back");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn patch_apply_refuses_escapes_and_read_only_mode() {
        let root = temp_root("confine");
        let escaping = "--- a/../outside.txt\n+++ b/../outside.txt\n@@ -0,0 +1,1 @@\n+pwned\n";
        let ws = Workspace::open(&root, false).unwrap();
        assert!(ws.patch_apply(escaping).unwrap_err().contains("`..`"));
        let absolute = "--- /dev/null\n+++ /tmp/evil.txt\n@@ -0,0 +1,1 @@\n+pwned\n";
        assert!(ws.patch_apply(absolute).unwrap_err().contains("absolute"));
        assert!(!root.parent().unwrap().join("outside.txt").exists());

        let ro = Workspace::open(&root, true).unwrap();
        let fine = "--- a/Cargo.toml\n+++ b/Cargo.toml\n@@ -1,1 +1,1 @@\n-[package]\n+[package] # x\n";
        assert!(ro.patch_apply(fine).unwrap_err().contains("read-only"));
        assert_eq!(
            fs::read_to_string(root.join("Cargo.toml")).unwrap(),
            "[package]\nname = \"demo\"\n"
        );
        // Read-only still searches.
        assert_eq!(ro.search("demo", None, None, None).unwrap().hits.len(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn patch_apply_refuses_git_and_cargo_configuration() {
        let root = temp_root("toolconfig");
        for dir in [".git", ".cargo"] {
            fs::create_dir_all(root.join(dir)).unwrap();
            fs::write(root.join(dir).join("config"), "a\n").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join(".cargo"), root.join("link")).unwrap();
        let ws = Workspace::open(&root, false).unwrap();
        let create = |path: &str| format!("--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,1 @@\n+x\n");
        let mut diffs =
            vec!["--- a/.git/config\n+++ b/.git/config\n@@ -1,1 +1,1 @@\n-a\n+b\n".to_string()];
        diffs.push("--- a/.cargo/config\n+++ /dev/null\n@@ -1,1 +0,0 @@\n-a\n".to_string());
        diffs.extend(
            [
                ".GIT/hooks/pre-commit",
                ".Cargo/config.toml",
                "sub/.cargo/config.toml",
                "./.git/x",
            ]
            .map(create),
        );
        #[cfg(unix)]
        diffs.push(create("link/deep/config.toml"));
        for diff in diffs {
            let err = ws.patch_apply(&diff).unwrap_err();
            assert!(err.contains("Git or Cargo configuration"), "{diff}: {err}");
        }
        // Names that only look alike are ordinary files.
        ws.patch_apply(&create(".github/x.txt")).unwrap();
        ws.patch_apply(&create(".gitignore")).unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn patch_apply_refuses_to_write_through_a_symlink() {
        let root = temp_root("patchlink");
        let outside = std::env::temp_dir().join(format!("scion_ws_target_{}", std::process::id()));
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("victim.txt"), "safe\n").unwrap();
        std::os::unix::fs::symlink(outside.join("victim.txt"), root.join("victim.txt")).unwrap();
        let ws = Workspace::open(&root, false).unwrap();
        let diff = "--- a/victim.txt\n+++ b/victim.txt\n@@ -1,1 +1,1 @@\n-safe\n+pwned\n";
        assert!(ws.patch_apply(diff).is_err());
        assert_eq!(fs::read_to_string(outside.join("victim.txt")).unwrap(), "safe\n");
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    /// A patch of one line used to rewrite the ends of all the others.
    #[test]
    fn a_patch_leaves_the_ends_of_the_other_lines_alone() {
        let apply = |original: &str, body: &str| {
            let diff = parse_unified_diff(&format!("--- a/f\n+++ b/f\n{body}")).unwrap();
            apply_hunks(original, &diff[0].hunks, "f").unwrap()
        };
        let change = "@@ -2,1 +2,2 @@\n-b\n+B\n+b2\n";
        for (original, wanted) in [
            ("a\nb\nc\n", "a\nB\nb2\nc\n"),
            ("a\r\nb\r\nc\r\n", "a\r\nB\r\nb2\r\nc\r\n"),
            ("a\r\nb\nc\nd", "a\r\nB\nb2\nc\nd"),
            ("a\r\nb", "a\r\nB\nb2"),
        ] {
            assert_eq!(apply(original, change), wanted, "{original:?}");
        }
        assert_eq!(apply("a\r\nb\r\nc", "@@ -3,1 +3,2 @@\n c\n+d\n"), "a\r\nb\r\nc\r\nd");
        assert_eq!(apply("a\nb\n", "@@ -1,2 +0,0 @@\n-a\n-b\n"), "");
    }

    #[test]
    fn hunks_apply_with_drifted_line_numbers() {
        let original = "a\nb\nc\nd\ne\n";
        let hunks = parse_unified_diff(
            "--- a/f\n+++ b/f\n@@ -1,1 +1,1 @@\n-d\n+D\n",
        )
        .unwrap();
        assert_eq!(apply_hunks(original, &hunks[0].hunks, "f").unwrap(), "a\nb\nc\nD\ne\n");
    }
}
