# Scion agent skills

Open `SKILL.md` skills (frontmatter + markdown, with on-demand `references/`), installable into
any agent:

```sh
npx skills add H4D3ZS/scion-framework          # Claude Code, Cursor, Codex, OpenCode, Gemini CLI
scion skills install [--target claude|codex|agents|all]   # from the scion binary, no Node
```

| Skill | Read when |
| --- | --- |
| `scion` | Writing any Scion app code. `SKILL.md` is the core; `references/` has one topic per file and six themes. Every recipe compiles as a test of the `scion` crate. `ai/SKILL.md` is the core and the references as one file: regenerate it with `scion docs --guide > ai/SKILL.md` after an edit. |
| `scion-ui-craft` | Building a screen or component (+ `references/motion-and-gestures.md`). |
| `scion-rust-ddd` | Laying out crates, domain types, stores (+ `references/bloc-and-ports.md`). |
| `scion-ai-patterns` | Any AI feature on a hosted or local-network model (+ `references/mobile-memory-and-ota.md`). |
| `scion-ship-audit` | Cutting a release. |
| `migrate-from-react-native` / `migrate-from-flutter` | Porting an existing app. |

`.claude-plugin/` carries the Claude Code plugin and marketplace manifests for the same files.
