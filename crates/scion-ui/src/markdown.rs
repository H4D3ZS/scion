//! Pure-Rust streaming Markdown and collapsible unified-diff widgets backed by `pulldown-cmark`.
//!
//! Features:
//! - GitHub Flavored Markdown tables (`ENABLE_TABLES`)
//! - **Strict double-tilde strikethrough only** (`~~deleted~~`): single `~` prose such as
//!   `"~15 MB"` or `"~170 ms"` is escaped outside code spans so technical prose never breaks
//! - Bordered monospace fenced code blocks with a 1-tap `"Copy"` action
//! - Tappable links routing cleanly to [`scion_platform::browser::open_in_app`]
//! - Collapsible unified diff hunks (`+` green / `-` red / context) rendered with authentic native views.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use scion_core::{Align, BackgroundStyle, Dimension, Insets, UiContext};
use scion_platform::browser::{BrowserOptions, open_in_app};

use crate::theme::Theme;

/// Inline styled span parsed from Markdown prose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineSpan {
    /// Plain text.
    Text(String),
    /// Bold (`**text**`).
    Strong(String),
    /// Italic (`*text*`).
    Emphasis(String),
    /// Strict double-tilde strikethrough (`~~text~~`).
    Strikethrough(String),
    /// Inline monospace code (`` `code` ``).
    Code(String),
    /// Tappable hyperlink (`[label](url)`).
    Link {
        /// Visible label text.
        text: String,
        /// Target URL.
        url: String,
    },
}

/// Top-level block node inside a parsed [`MarkdownDoc`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkdownBlock {
    /// Heading (`#`..`######`).
    Heading {
        /// Heading level (`1..=6`).
        level: u8,
        /// Inline spans.
        spans: Vec<InlineSpan>,
    },
    /// Standard prose paragraph.
    Paragraph(Vec<InlineSpan>),
    /// Fenced or indented code block.
    CodeBlock {
        /// Optional language info string (e.g. `"rust"`).
        language: Option<String>,
        /// Raw code content.
        code: String,
    },
    /// GitHub Flavored Markdown table.
    Table {
        /// Column headers.
        headers: Vec<String>,
        /// Data rows.
        rows: Vec<Vec<String>>,
    },
    /// Bulleted or numbered list item.
    ListItem {
        /// `Some(n)` for ordered lists, `None` for bulleted lists.
        ordered_index: Option<u64>,
        /// Inline spans.
        spans: Vec<InlineSpan>,
    },
    /// Block quote.
    BlockQuote(Vec<InlineSpan>),
    /// Horizontal divider rule (`---`).
    Rule,
}

/// Parsed Markdown document ready for native rendering or inspection in unit tests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkdownDoc {
    /// Ordered top-level blocks.
    pub blocks: Vec<MarkdownBlock>,
}

/// Escapes isolated single `~` characters outside inline code spans and fenced code blocks so
/// `pulldown-cmark`'s GFM strikethrough extension matches **strictly** `~~...~~` and never turns
/// `"~15 MB to ~20 MB"` into strikethrough.
#[must_use]
pub fn escape_single_tildes(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    let mut in_fence = false;
    for (line_idx, line) in input.split('\n').enumerate() {
        if line_idx > 0 {
            out.push('\n');
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence {
            out.push_str(line);
            continue;
        }

        let bytes = line.as_bytes();
        let mut i = 0;
        let mut in_inline_code = false;
        while i < bytes.len() {
            if bytes[i] == b'`' {
                in_inline_code = !in_inline_code;
                out.push('`');
                i += 1;
                continue;
            }
            if !in_inline_code && bytes[i] == b'~' {
                let mut run = 0;
                while i + run < bytes.len() && bytes[i + run] == b'~' {
                    run += 1;
                }
                if run == 1 {
                    let prev_is_bs = i > 0 && bytes[i - 1] == b'\\';
                    if !prev_is_bs {
                        out.push('\\');
                    }
                    out.push('~');
                } else {
                    for _ in 0..run {
                        out.push('~');
                    }
                }
                i += run;
                continue;
            }
            let ch = line[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Parses `input` into a [`MarkdownDoc`] with GFM tables and strict double-tilde strikethrough.
#[must_use]
pub fn parse_markdown(input: &str) -> MarkdownDoc {
    let sanitized = escape_single_tildes(input);
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);

    let parser = Parser::new_ext(&sanitized, opts);
    let mut blocks = Vec::new();
    let mut active_spans: Vec<InlineSpan> = Vec::new();
    let mut strong = false;
    let mut emphasis = false;
    let mut strike = false;
    let mut link_url: Option<String> = None;
    let mut link_buf = String::new();

    let mut heading_level: Option<u8> = None;
    let mut in_code_block = false;
    let mut code_lang: Option<String> = None;
    let mut code_buf = String::new();
    let mut in_blockquote = false;
    let mut list_stack: Vec<Option<u64>> = Vec::new();
    let mut current_list_index: Option<u64> = None;
    let mut in_list_item = false;

    let mut in_table = false;
    let mut in_table_head = false;
    let mut table_headers: Vec<String> = Vec::new();
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_cell = String::new();
    let mut in_cell = false;

    for event in parser {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                heading_level = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                });
                active_spans.clear();
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(level) = heading_level.take() {
                    blocks.push(MarkdownBlock::Heading {
                        level,
                        spans: std::mem::take(&mut active_spans),
                    });
                }
            }
            Event::Start(Tag::Paragraph) => {
                if !in_list_item && !in_blockquote {
                    active_spans.clear();
                }
            }
            Event::End(TagEnd::Paragraph) => {
                if !in_list_item && !in_blockquote && !active_spans.is_empty() {
                    blocks.push(MarkdownBlock::Paragraph(std::mem::take(&mut active_spans)));
                }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                in_code_block = true;
                code_buf.clear();
                code_lang = match kind {
                    CodeBlockKind::Fenced(lang) if !lang.trim().is_empty() => {
                        Some(lang.trim().to_string())
                    }
                    _ => None,
                };
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                blocks.push(MarkdownBlock::CodeBlock {
                    language: code_lang.take(),
                    code: std::mem::take(&mut code_buf).trim_end_matches('\n').to_string(),
                });
            }
            Event::Start(Tag::BlockQuote(_)) => {
                in_blockquote = true;
                active_spans.clear();
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                in_blockquote = false;
                if !active_spans.is_empty() {
                    blocks.push(MarkdownBlock::BlockQuote(std::mem::take(&mut active_spans)));
                }
            }
            Event::Start(Tag::List(start)) => {
                list_stack.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                list_stack.pop();
            }
            Event::Start(Tag::Item) => {
                in_list_item = true;
                active_spans.clear();
                current_list_index = match list_stack.last_mut() {
                    Some(Some(n)) => {
                        let cur = *n;
                        *n += 1;
                        Some(cur)
                    }
                    _ => None,
                };
            }
            Event::End(TagEnd::Item) => {
                in_list_item = false;
                blocks.push(MarkdownBlock::ListItem {
                    ordered_index: current_list_index.take(),
                    spans: std::mem::take(&mut active_spans),
                });
            }
            Event::Start(Tag::Table(_)) => {
                in_table = true;
                table_headers.clear();
                table_rows.clear();
            }
            Event::End(TagEnd::Table) => {
                in_table = false;
                blocks.push(MarkdownBlock::Table {
                    headers: std::mem::take(&mut table_headers),
                    rows: std::mem::take(&mut table_rows),
                });
            }
            Event::Start(Tag::TableHead) => {
                in_table_head = true;
                current_row.clear();
            }
            Event::End(TagEnd::TableHead) => {
                in_table_head = false;
                table_headers = std::mem::take(&mut current_row);
            }
            Event::Start(Tag::TableRow) => {
                current_row.clear();
            }
            Event::End(TagEnd::TableRow) => {
                if !in_table_head {
                    table_rows.push(std::mem::take(&mut current_row));
                }
            }
            Event::Start(Tag::TableCell) => {
                in_cell = true;
                current_cell.clear();
            }
            Event::End(TagEnd::TableCell) => {
                in_cell = false;
                current_row.push(std::mem::take(&mut current_cell));
            }
            Event::Start(Tag::Strong) => strong = true,
            Event::End(TagEnd::Strong) => strong = false,
            Event::Start(Tag::Emphasis) => emphasis = true,
            Event::End(TagEnd::Emphasis) => emphasis = false,
            Event::Start(Tag::Strikethrough) => strike = true,
            Event::End(TagEnd::Strikethrough) => strike = false,
            Event::Start(Tag::Link { dest_url, .. }) => {
                link_url = Some(dest_url.to_string());
                link_buf.clear();
            }
            Event::End(TagEnd::Link) => {
                if let Some(url) = link_url.take() {
                    let text = if link_buf.is_empty() {
                        url.clone()
                    } else {
                        std::mem::take(&mut link_buf)
                    };
                    if in_cell {
                        current_cell.push_str(&text);
                    } else {
                        active_spans.push(InlineSpan::Link { text, url });
                    }
                }
            }
            Event::Code(text) => {
                if in_cell {
                    current_cell.push_str(&text);
                } else if link_url.is_some() {
                    link_buf.push_str(&text);
                } else {
                    active_spans.push(InlineSpan::Code(text.to_string()));
                }
            }
            Event::Text(text) => {
                if in_code_block {
                    code_buf.push_str(&text);
                } else if in_table && in_cell {
                    current_cell.push_str(&text);
                } else if link_url.is_some() {
                    link_buf.push_str(&text);
                } else if strike {
                    active_spans.push(InlineSpan::Strikethrough(text.to_string()));
                } else if strong {
                    active_spans.push(InlineSpan::Strong(text.to_string()));
                } else if emphasis {
                    active_spans.push(InlineSpan::Emphasis(text.to_string()));
                } else {
                    active_spans.push(InlineSpan::Text(text.to_string()));
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if in_code_block {
                    code_buf.push('\n');
                } else if in_cell {
                    current_cell.push(' ');
                } else {
                    active_spans.push(InlineSpan::Text(" ".into()));
                }
            }
            Event::Rule => blocks.push(MarkdownBlock::Rule),
            _ => {}
        }
    }

    if !active_spans.is_empty() {
        blocks.push(MarkdownBlock::Paragraph(active_spans));
    }

    MarkdownDoc { blocks }
}

/// Flattens inline spans into readable plain text while preserving link labels and inline code.
fn spans_to_plain(spans: &[InlineSpan]) -> String {
    let mut out = String::new();
    for s in spans {
        match s {
            InlineSpan::Text(t) | InlineSpan::Strong(t) | InlineSpan::Emphasis(t) => {
                out.push_str(t);
            }
            InlineSpan::Strikethrough(t) => {
                out.push_str("~~");
                out.push_str(t);
                out.push_str("~~");
            }
            InlineSpan::Code(c) => {
                out.push('`');
                out.push_str(c);
                out.push('`');
            }
            InlineSpan::Link { text, .. } => out.push_str(text),
        }
    }
    out
}

/// Renders a streaming Markdown string into authentic native Scion views (`VStack`, `Text`,
/// bordered code cards with a `"Copy"` button, GFM tables, and tappable link pills).
pub fn markdown_view(
    cx: &mut UiContext<'_>,
    input: &str,
    theme: Theme,
    on_copy_code: impl Fn(String) + Clone + 'static,
) {
    let doc = parse_markdown(input);
    cx.vstack(move |cx| {
        for block in &doc.blocks {
            match block {
                MarkdownBlock::Heading { level, spans } => {
                    let size = match level {
                        1 => 20.0,
                        2 => 17.0,
                        _ => 15.0,
                    };
                    cx.text(spans_to_plain(spans))
                        .font_size(size)
                        .font_weight(700)
                        .text_color(theme.ink);
                }
                MarkdownBlock::Paragraph(spans) => {
                    cx.text(spans_to_plain(spans))
                        .font_size(14.0)
                        .font_weight(400)
                        .text_color(theme.ink);
                    render_inline_links(cx, spans, theme);
                }
                MarkdownBlock::BlockQuote(spans) => {
                    cx.vstack(|cx| {
                        cx.text(spans_to_plain(spans))
                            .font_size(13.0)
                            .font_weight(400)
                            .text_color(theme.ink_muted);
                    })
                    .width_pct(100.0)
                    .padding(Insets {
                        top: 6.0,
                        bottom: 6.0,
                        left: 10.0,
                        right: 8.0,
                    })
                    .background(theme.chip_bg)
                    .corner_radius(6.0)
                    .border(1.0, theme.hairline);
                }
                MarkdownBlock::ListItem {
                    ordered_index,
                    spans,
                } => {
                    let prefix = match ordered_index {
                        Some(n) => format!("{n}. "),
                        None => "• ".to_string(),
                    };
                    cx.text(format!("{prefix}{}", spans_to_plain(spans)))
                        .font_size(14.0)
                        .font_weight(400)
                        .text_color(theme.ink);
                }
                MarkdownBlock::CodeBlock { language, code } => {
                    let lang_label = language.as_deref().unwrap_or("code").to_string();
                    let code_clone = code.clone();
                    let copied = cx.component_state(false);
                    let copy_cb = on_copy_code.clone();
                    cx.vstack(move |cx| {
                        cx.hstack(move |cx| {
                            cx.text(lang_label)
                                .font_size(11.0)
                                .font_weight(700)
                                .text_color(theme.ink_muted)
                                .flex_grow(1.0);
                            cx.button("Copy")
                                .font_size(11.0)
                                .font_weight(600)
                                .text_color(theme.accent)
                                .background(theme.chip_bg)
                                .corner_radius(6.0)
                                .padding(Insets {
                                    top: 4.0,
                                    bottom: 4.0,
                                    left: 8.0,
                                    right: 8.0,
                                })
                                .reactive(move |patch| {
                                    patch.set_text(if copied.get() { "Copied" } else { "Copy" });
                                })
                                .on_tap(move || {
                                    copy_cb(code_clone.clone());
                                    copied.set(true);
                                });
                        })
                        .width_pct(100.0)
                        .align_items(Align::Center);

                        cx.text(code.clone())
                            .font_size(12.0)
                            .font_weight(400)
                            .font_family("monospace")
                            .text_color(theme.ink);
                    })
                    .width_pct(100.0)
                    .padding(Insets::all(10.0))
                    .gap(6.0)
                    .background(theme.surface)
                    .corner_radius(8.0)
                    .border(1.0, theme.hairline);
                }
                MarkdownBlock::Table { headers, rows } => {
                    cx.vstack(|cx| {
                        if !headers.is_empty() {
                            cx.hstack(|cx| {
                                for h in headers {
                                    cx.text(h.clone())
                                        .font_size(12.0)
                                        .font_weight(700)
                                        .text_color(theme.ink)
                                        .flex_grow(1.0);
                                }
                            })
                            .width_pct(100.0)
                            .padding(Insets::all(6.0))
                            .gap(6.0)
                            .background(theme.chip_bg);
                        }
                        for row in rows {
                            cx.hstack(|cx| {
                                for cell in row {
                                    cx.text(cell.clone())
                                        .font_size(12.0)
                                        .font_weight(400)
                                        .text_color(theme.ink_muted)
                                        .flex_grow(1.0);
                                }
                            })
                            .width_pct(100.0)
                            .padding(Insets::all(6.0))
                            .gap(6.0);
                        }
                    })
                    .width_pct(100.0)
                    .corner_radius(8.0)
                    .border(1.0, theme.hairline);
                }
                MarkdownBlock::Rule => {
                    cx.view(|_| {})
                        .width_pct(100.0)
                        .height(Dimension::Px(1.0))
                        .background(theme.hairline);
                }
            }
        }
    })
    .width_pct(100.0)
    .gap(8.0);
}

fn render_inline_links(cx: &mut UiContext<'_>, spans: &[InlineSpan], theme: Theme) {
    let links: Vec<(String, String)> = spans
        .iter()
        .filter_map(|s| match s {
            InlineSpan::Link { text, url } => Some((text.clone(), url.clone())),
            _ => None,
        })
        .collect();
    if links.is_empty() {
        return;
    }
    cx.hstack(move |cx| {
        for (label, url) in links {
            cx.button(format!("{label} ↗"))
                .font_size(12.0)
                .font_weight(600)
                .text_color(theme.accent)
                .background(theme.accent_soft)
                .corner_radius(6.0)
                .padding(Insets {
                    top: 4.0,
                    bottom: 4.0,
                    left: 8.0,
                    right: 8.0,
                })
                .on_tap(move || {
                    let _ = open_in_app(&url, BrowserOptions::default());
                });
        }
    })
    .gap(6.0);
}

/// Line classification inside a unified diff hunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnifiedDiffLineKind {
    /// Unchanged context line.
    Context,
    /// Added line (`+`).
    Added,
    /// Removed line (`-`).
    Removed,
}

/// Single line inside a [`UnifiedDiffHunk`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnifiedDiffLine {
    /// Classification (`Context`, `Added`, `Removed`).
    pub kind: UnifiedDiffLineKind,
    /// Line text without the leading marker.
    pub text: String,
}

/// Collapsible hunk rendered by [`diff_view`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnifiedDiffHunk {
    /// Raw hunk header (`@@ -12,4 +12,6 @@`).
    pub header: String,
    /// Ordered lines in this hunk.
    pub lines: Vec<UnifiedDiffLine>,
}

/// Parses a single-file or multi-hunk unified diff string into [`UnifiedDiffHunk`]s.
#[must_use]
pub fn parse_diff_hunks(unified: &str) -> Vec<UnifiedDiffHunk> {
    let mut hunks = Vec::new();
    let mut current: Option<UnifiedDiffHunk> = None;
    for line in unified.lines() {
        if line.starts_with("@@ ") {
            if let Some(h) = current.take() {
                hunks.push(h);
            }
            current = Some(UnifiedDiffHunk {
                header: line.to_string(),
                lines: Vec::new(),
            });
            continue;
        }
        if let Some(h) = current.as_mut() {
            if let Some(rest) = line.strip_prefix('+') {
                h.lines.push(UnifiedDiffLine {
                    kind: UnifiedDiffLineKind::Added,
                    text: rest.to_string(),
                });
            } else if let Some(rest) = line.strip_prefix('-') {
                h.lines.push(UnifiedDiffLine {
                    kind: UnifiedDiffLineKind::Removed,
                    text: rest.to_string(),
                });
            } else if let Some(rest) = line.strip_prefix(' ') {
                h.lines.push(UnifiedDiffLine {
                    kind: UnifiedDiffLineKind::Context,
                    text: rest.to_string(),
                });
            }
        }
    }
    if let Some(h) = current {
        hunks.push(h);
    }
    hunks
}

/// Mounts a collapsible unified diff widget with tinted `+` / `-` native rows.
pub fn diff_view(
    cx: &mut UiContext<'_>,
    file_path: &str,
    hunks: &[UnifiedDiffHunk],
    theme: Theme,
) {
    let added: usize = hunks
        .iter()
        .flat_map(|h| h.lines.iter())
        .filter(|l| l.kind == UnifiedDiffLineKind::Added)
        .count();
    let removed: usize = hunks
        .iter()
        .flat_map(|h| h.lines.iter())
        .filter(|l| l.kind == UnifiedDiffLineKind::Removed)
        .count();

    let path_str = file_path.to_string();
    let hunks_owned = hunks.to_vec();

    cx.vstack(move |cx| {
        cx.hstack(move |cx| {
            cx.text(path_str)
                .font_size(12.0)
                .font_weight(700)
                .font_family("monospace")
                .text_color(theme.ink)
                .flex_grow(1.0);
            cx.text(format!("+{added} -{removed}"))
                .font_size(11.0)
                .font_weight(700)
                .text_color(theme.success);
        })
        .width_pct(100.0)
        .padding(Insets::all(8.0))
        .background(theme.chip_bg);

        for hunk in hunks_owned {
            let expanded = cx.component_state(true);
            let header = hunk.header.clone();
            let lines = hunk.lines;

            cx.button(header.clone())
                .font_size(11.0)
                .font_weight(600)
                .font_family("monospace")
                .text_color(theme.ink_muted)
                .background(theme.surface)
                .width_pct(100.0)
                .padding(Insets {
                    top: 5.0,
                    bottom: 5.0,
                    left: 8.0,
                    right: 8.0,
                })
                .reactive(move |patch| {
                    let prefix = if expanded.get() { "▾ " } else { "▸ " };
                    patch.set_text(format!("{prefix}{header}"));
                    patch.set_background(BackgroundStyle {
                        color_rgba: theme.surface,
                        corner_radius: 0.0,
                        border_width: 0.0,
                        border_rgba: 0,
                    });
                })
                .on_tap(move || expanded.update(|v| *v = !*v));

            cx.vstack(move |cx| {
                for line in lines {
                    let (marker, bg, fg) = match line.kind {
                        UnifiedDiffLineKind::Added => ("+", 0x10B9_8128, theme.success),
                        UnifiedDiffLineKind::Removed => ("-", 0xF43F_5E28, theme.danger),
                        UnifiedDiffLineKind::Context => (" ", theme.surface, theme.ink_muted),
                    };
                    cx.text(format!("{marker} {}", line.text))
                        .font_size(11.5)
                        .font_weight(400)
                        .font_family("monospace")
                        .text_color(fg)
                        .background(bg)
                        .width_pct(100.0)
                        .padding(Insets {
                            top: 2.0,
                            bottom: 2.0,
                            left: 8.0,
                            right: 8.0,
                        });
                }
            })
            .width_pct(100.0)
            .reactive(move |patch| patch.set_hidden(!expanded.get()));
        }
    })
    .width_pct(100.0)
    .corner_radius(8.0)
    .border(1.0, theme.hairline);
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_core::Runtime;
    use scion_layout::{LayoutEngine, MockTextMeasurer};

    #[test]
    fn strict_double_tilde_preserves_single_tilde_prose() {
        let doc = parse_markdown("Uses ~15 MB RAM vs ~~95 MB~~ on ~170 ms reload");
        assert_eq!(doc.blocks.len(), 1);
        let MarkdownBlock::Paragraph(spans) = &doc.blocks[0] else {
            panic!("expected paragraph");
        };
        assert!(
            spans
                .iter()
                .any(|s| matches!(s, InlineSpan::Strikethrough(t) if t == "95 MB"))
        );
        let non_strike_text: String = spans
            .iter()
            .filter_map(|s| match s {
                InlineSpan::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert!(non_strike_text.contains("~15 MB"));
        assert!(non_strike_text.contains("~170 ms"));
    }

    #[test]
    fn parses_gfm_tables_code_blocks_and_collapsible_diff() {
        let md = "# Bench\n\n| App | RAM |\n| --- | --- |\n| Scion | ~15 MB |\n\n```rust\nlet x = ~0;\n```\n\n[Docs](https://h4d3zs.github.io/scion/)";
        let doc = parse_markdown(md);
        assert!(doc.blocks.iter().any(|b| matches!(b, MarkdownBlock::Table { headers, rows } if headers == &["App", "RAM"] && rows.len() == 1)));
        assert!(doc.blocks.iter().any(|b| matches!(b, MarkdownBlock::CodeBlock { language: Some(l), code } if l == "rust" && code.contains("~0"))));

        let hunks = parse_diff_hunks("@@ -1,2 +1,2 @@\n-old\n+new\n ctx\n");
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].lines.len(), 3);

        let mut rt = Runtime::new();
        let theme = Theme::dark();
        rt.build(|cx| {
            cx.screen(|cx| {
                markdown_view(cx, md, theme, |_| {});
                diff_view(cx, "src/lib.rs", &hunks, theme);
            });
        });
        let ops = rt.flush_mutations();
        let mut layout = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();
        let frames = layout.compute(&mut rt, &mut measurer);
        assert!(!ops.is_empty());
        assert!(!frames.is_empty());
    }
}
