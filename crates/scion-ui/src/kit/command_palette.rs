//! `CommandPalette`: a searchable modal command launcher (shadcn `<Command>` / ⌘K).
//!
//! Typing filters every command by label and keywords (all query words must match, case
//! insensitive); sections hide when empty; Return runs the first match; tapping a row runs it.
//! Rows show an optional icon and a keyboard-shortcut badge. Built only from the public
//! `scion_ui` API, so `scion ui eject command_palette` copies this file into your app verbatim.

use std::rc::Rc;

use scion_ui::prelude::*;

/// One command in a [`command_palette`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Command {
    /// Stable identifier passed to `on_select`.
    pub id: String,
    /// Visible label.
    pub label: String,
    /// Section heading the command is grouped under.
    pub section: String,
    /// Optional shortcut badge text (e.g. `"⌘K"`).
    pub shortcut: Option<String>,
    /// Optional platform symbol shown before the label.
    pub icon: Option<String>,
    /// Extra search terms that also match this command.
    pub keywords: Vec<String>,
}

impl Command {
    /// A command `id` labeled `label` in `section`.
    pub fn new(id: impl Into<String>, label: impl Into<String>, section: impl Into<String>) -> Self {
        Self { id: id.into(), label: label.into(), section: section.into(), ..Self::default() }
    }

    /// Adds a shortcut badge.
    #[must_use]
    pub fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Adds a leading icon.
    #[must_use]
    pub fn icon(mut self, symbol: impl Into<String>) -> Self {
        self.icon = Some(symbol.into());
        self
    }

    /// Adds search keywords.
    #[must_use]
    pub fn keywords(mut self, words: &[&str]) -> Self {
        self.keywords = words.iter().map(|w| (*w).to_string()).collect();
        self
    }

    /// Whether every word of `query` appears in the label or keywords (case-insensitive).
    #[must_use]
    pub fn matches(&self, query: &str) -> bool {
        let haystack = format!("{} {}", self.label, self.keywords.join(" ")).to_lowercase();
        query.split_whitespace().all(|word| haystack.contains(&word.to_lowercase()))
    }
}

/// Indices of `commands` matching `query`, in order.
#[must_use]
pub fn filter_commands(commands: &[Command], query: &str) -> Vec<usize> {
    commands.iter().enumerate().filter(|(_, c)| c.matches(query)).map(|(i, _)| i).collect()
}

/// A modal command palette over `commands`, shown while `open` is `true`. `on_select(id)` runs
/// when a command is chosen; the palette then closes and clears its query.
pub fn command_palette<'a>(
    cx: &'a mut UiContext<'_>,
    open: Signal<bool>,
    commands: &[Command],
    theme: Theme,
    on_select: impl Fn(&str) + 'static,
) -> NodeBuilder<'a> {
    let commands: Rc<Vec<Command>> = Rc::new(commands.to_vec());
    let query = cx.create_signal(String::new());
    let on_select: Rc<dyn Fn(&str)> = Rc::new(on_select);
    let choose = {
        let on_select = on_select.clone();
        Rc::new(move |id: &str| {
            open.set(false);
            query.set(String::new());
            on_select(id);
        })
    };
    let mut sections: Vec<String> = Vec::new();
    for c in commands.iter() {
        if !sections.contains(&c.section) {
            sections.push(c.section.clone());
        }
    }
    cx.overlay(open, true, move |cx| {
        let commands = commands.clone();
        let choose = choose.clone();
        cx.vstack(move |cx| {
            let commands = commands.clone();
            let choose = choose.clone();
            cx.vstack(move |cx| {
                let first = {
                    let commands = commands.clone();
                    let choose = choose.clone();
                    move || {
                        if let Some(&i) = filter_commands(&commands, &query.get_untracked()).first() {
                            choose(&commands[i].id);
                        }
                    }
                };
                cx.hstack(move |cx| {
                    Icon::system("magnifyingglass", 18.0, theme.ink_secondary).mount(cx);
                    cx.text_input(query)
                        .placeholder("Type a command or search…")
                        .placeholder_color(theme.ink_secondary)
                        .font_size(theme.body)
                        .text_color(theme.ink)
                        .background(theme.transparent)
                        .a11y_label("Search commands")
                        .return_key_type(ReturnKeyType::Search)
                        .on_submit(first)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0))
                        .min_height(theme.min_hit);
                })
                .align_items(Align::Center)
                .gap(theme.s)
                .padding(Insets::symmetric(0.0, theme.m))
                .width(Dimension::Percent(100.0));
                cx.view(|_| {})
                    .height(Dimension::Px(theme.hairline_width))
                    .background(theme.hairline)
                    .width(Dimension::Percent(100.0));
                cx.scroll_view(ScrollAxis::Vertical, move |cx| {
                    cx.vstack(move |cx| {
                        for section in sections {
                            let in_section: Vec<usize> = commands
                                .iter()
                                .enumerate()
                                .filter(|(_, c)| c.section == section)
                                .map(|(i, _)| i)
                                .collect();
                            let header_cmds = commands.clone();
                            let header_rows = in_section.clone();
                            cx.text(section.clone())
                                .text_style(TextStyle::caption(theme).weight(600))
                                .padding(Insets { top: theme.s, bottom: theme.xs, left: theme.s, right: theme.s })
                                .reactive(move |patch| {
                                    let q = query.get();
                                    patch.set_hidden(!header_rows.iter().any(|&i| header_cmds[i].matches(&q)));
                                });
                            for i in in_section {
                                command_row(cx, commands.clone(), i, query, theme, choose.clone());
                            }
                        }
                        let empty_cmds = commands.clone();
                        cx.text("No results found.")
                            .text_style(TextStyle::body(theme).color(theme.ink_secondary))
                            .align_self(Align::Center)
                            .padding(Theme::inset(theme.xl))
                            .reactive(move |patch| {
                                let q = query.get();
                                patch.set_hidden(empty_cmds.iter().any(|c| c.matches(&q)));
                            });
                    })
                    .padding(Theme::inset(theme.xs))
                    .width(Dimension::Percent(100.0));
                })
                .max_height(Dimension::Px(380.0))
                .width(Dimension::Percent(100.0));
            })
            .tag("command-palette")
            .background(theme.popover)
            .border(theme.hairline_width, theme.hairline)
            .corner_radius(theme.radius_card)
            .width(Dimension::Percent(100.0))
            .max_width(Dimension::Px(560.0))
            .entrance(0, 0);
        })
        .align_items(Align::Center)
        .padding(Insets { top: 96.0, bottom: theme.l, left: theme.l, right: theme.l })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .transition(Spring::landing().transition())
    .a11y_label("Close command palette")
    .background(theme.scrim)
    .width(Dimension::Percent(100.0))
}

fn command_row(
    cx: &mut UiContext<'_>,
    commands: Rc<Vec<Command>>,
    index: usize,
    query: Signal<String>,
    theme: Theme,
    choose: Rc<impl Fn(&str) + 'static>,
) {
    let command = commands[index].clone();
    let id = command.id.clone();
    let label = command.label.clone();
    cx.hstack(move |cx| {
        if let Some(symbol) = command.icon.clone() {
            Icon::system(symbol, 18.0, theme.ink_muted).mount(cx);
        }
        cx.text(command.label.clone())
            .text_style(TextStyle::body(theme))
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
        if let Some(shortcut) = command.shortcut.clone() {
            cx.text(shortcut)
                .text_style(TextStyle::caption(theme).tabular())
                .padding(Insets::symmetric(2.0, theme.xs + 2.0))
                .background(theme.chip_bg)
                .border(theme.hairline_width, theme.hairline)
                .corner_radius(4.0)
                .flex_shrink(0.0);
        }
    })
    .a11y_label(label)
    .a11y_role(A11yRole::Button)
    .align_items(Align::Center)
    .gap(theme.m)
    .padding(Insets::symmetric(0.0, theme.s))
    .min_height(theme.min_hit)
    .corner_radius(theme.radius_card.min(8.0))
    .width(Dimension::Percent(100.0))
    .touch_feedback(theme)
    .haptic(HapticStyle::Selection)
    .on_tap(move || choose(&id))
    .reactive(move |patch| {
        let q = query.get();
        patch.set_hidden(!commands[index].matches(&q));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Command> {
        vec![
            Command::new("new-file", "New file", "Files").shortcut("⌘N").keywords(&["create"]),
            Command::new("open-recent", "Open recent", "Files"),
            Command::new("theme-dark", "Switch to dark theme", "Appearance").keywords(&["night", "mode"]),
        ]
    }

    #[test]
    fn filtering_matches_label_and_keywords_word_by_word() {
        let c = sample();
        assert_eq!(filter_commands(&c, ""), vec![0, 1, 2]);
        assert_eq!(filter_commands(&c, "new"), vec![0]);
        assert_eq!(filter_commands(&c, "CREATE"), vec![0]);
        assert_eq!(filter_commands(&c, "night theme"), vec![2]);
        assert_eq!(filter_commands(&c, "zzz"), Vec::<usize>::new());
    }

    #[test]
    fn selecting_closes_and_reports_the_id() {
        let mut rt = Runtime::new();
        let open = rt.create_signal(true);
        let picked = rt.create_signal(String::new());
        rt.build(|cx| {
            command_palette(cx, open, &sample(), Theme::shadcn(), move |id| picked.set(id.to_string()));
        });
        let row = rt
            .nodes()
            .find(|(_, n)| n.a11y_label.as_deref() == Some("Open recent"))
            .and_then(|(_, n)| n.event_handlers.get(&EventKind::Tap).copied())
            .expect("row");
        rt.dispatch_event(row, EventPayload::Click);
        assert_eq!(picked.get_untracked(), "open-recent");
        assert!(!open.get_untracked());
    }
}
