# Scion agent skills

Open `SKILL.md` skills (frontmatter + markdown, with on-demand `references/`), installable into
any agent:

```sh
npx skills add H4D3ZS/scion-framework          # Claude Code, Cursor, Codex, OpenCode, Gemini CLI
scion skills install [--target claude|codex|agents|all]   # from the scion binary, no Node
```

| Skill | Read when |
| --- | --- |
| `scion` | Writing any Scion app code. 16 recipes compile as doctests of the `scion` crate; `references/themes/` has six theme recipes. `ai/SKILL.md` links here for the dataset tooling. |
| `scion-ui-craft` | Building a screen or component (+ `references/motion-and-gestures.md`). |
| `scion-rust-ddd` | Laying out crates, domain types, stores (+ `references/bloc-and-ports.md`). |
| `scion-ai-patterns` | Any on-device / hybrid AI feature (+ `references/mobile-memory-and-ota.md`). |
| `scion-ship-audit` | Cutting a release. |
| `migrate-from-react-native` / `migrate-from-flutter` | Porting an existing app. |

`.claude-plugin/` carries the Claude Code plugin and marketplace manifests for the same files.
