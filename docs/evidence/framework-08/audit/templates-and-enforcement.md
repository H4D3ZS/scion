# Audit: templates and enforcement tooling

Tree: `feat/scion-stability-04` at `6bed49e`, read on 2026-12-28. Source reading only: no build, test or
`scion` command was run (there is no `scion` on `PATH`).

Status words: **EXISTS**, **PARTIALLY-EXISTS**, **ABSENT**, **UNVERIFIED**. Paths without a directory are in
`crates/scion-cli/src/`.

## Summary

| Finding | Status |
| --- | --- |
| `scion new` emits a multi-crate workspace (default template) | EXISTS |
| Starter templates (`--template`), which choose content and, as a side effect, one crate or a workspace | EXISTS |
| Architecture profile (`--architecture`, a profile key, enterprise or fullstack starters) | ABSENT |
| `scion check` rule table, 25 rules | EXISTS |
| Dependency-direction rule for apps: SCION012, domain layer only, source text only | PARTIALLY-EXISTS |
| Layer rules for `app-*`, `infra-*`, `ui-*`, features; feature-to-feature isolation | ABSENT |
| Circular-dependency check of our own | ABSENT |
| Repository secret scanning | ABSENT |
| Unused-dependency check (`cargo-machete`, `cargo-udeps`) | ABSENT |
| Crate dependency graph, computed from manifests for `ARCHITECTURE.md` | EXISTS (private function) |

---

# Part A: scaffolding and templates

## A1. What `scion new <name>` generates

Status: **EXISTS**. Entry: `cmd_new` (`main.rs:308`) → `scaffold_project_with_template` (`scaffold.rs:210`) →
`scaffold_workspace` (`scaffold.rs:278`) for the default template, `Template::Blank`.

Usage string (`main.rs:313`): `scion new <name> [--dir <parent>] [--scion-path <framework-dir>] [--template
<blank|commerce|social|dashboard>] [--with-skills]`. The `scion --help` entry (`main.rs:155`) omits `--template`.

### Default template: 16 files (`scaffold.rs:339-393`; count asserted at `tests/cli_tests.rs:57`)

| File | Content |
| --- | --- |
| `Cargo.toml` | Root package and workspace in one. `members = ["crates/app-shell", "crates/design-tokens", "crates/features/home"]`; `[workspace.dependencies]` has `scion`, `app-shell`, `design-tokens`, `feature-home`; `[lib] crate-type = ["cdylib", "rlib"]`; the root depends on `scion` and `app-shell`; dev and release profiles |
| `.cargo/config.toml` | `split-debuginfo = "unpacked"`; also `[build.gc] enabled = false` when the active Cargo is the fork (`scaffold.rs:149`) |
| `src/lib.rs` | `#![deny(unsafe_code)]`, `pub use app_shell::build_app;`, `scion::android_entry!(build_app);` |
| `src/main.rs` | `#![forbid(unsafe_code)]`, `run_app(build_app)` |
| `crates/design-tokens/Cargo.toml` | Depends on `scion` |
| `crates/design-tokens/src/lib.rs` | `pub fn theme(dark_mode: bool) -> Theme` |
| `crates/features/home/Cargo.toml` | Package `feature-home`, depends on `scion` |
| `crates/features/home/src/lib.rs` | `pub mod screens { pub mod home; }` and a re-export |
| `crates/features/home/src/screens/home.rs` | `home_screen(cx, theme)` with a counter |
| `crates/app-shell/Cargo.toml` | Depends on `scion`, `design-tokens`, `feature-home` |
| `crates/app-shell/src/lib.rs` | `TABS`, `AppRoute`, `build_app` (router and tab dock) |
| `tests/app.rs` | Headless test that taps the counter |
| `README.md` | Quick reference |
| `scion.toml` | `[app]` with `name`, `bundle_id`, `version`, `build`; icon and splash keys commented out |
| `.gitignore` | `/target`, `/dist`, `.scion/*`, `!.scion/plugins/` |
| `.mcp.json` | One server: `scion` with args `["mcp"]` |

Dependency edges: root → `app-shell` → {`design-tokens`, `feature-home`}; every crate → `scion`.

- `src/app.rs`: **ABSENT**.
- `AGENTS.md`: **PARTIALLY-EXISTS**, only with `--with-skills` (`main.rs:356-383`). That flag also writes the seven
  bundled skills under `.claude/skills/` and `.agents/skills/`. `write_agents_md` (`skills.rs:405`) overwrites an
  existing `AGENTS.md` without asking.
- CI workflow, `deny.toml`, `clippy.toml`, `[workspace.lints]`, `ARCHITECTURE.md` in a generated project: **ABSENT**.
- The `scion` dependency is a path to a local framework checkout (`scaffold.rs:28`, `main.rs:319-337`).

### Other templates: 8 files each (`scaffold.rs:263-272`)

`commerce`, `social` and `dashboard` give a single crate: `Cargo.toml`, `.cargo/config.toml`, `src/lib.rs`,
`src/main.rs`, `README.md`, `scion.toml`, `.gitignore`, `.mcp.json`. The whole app is in `src/lib.rs`, from
`crates/scion-cli/templates/<name>.rs`.

`templates/blank.rs` is not what `scion new` writes: the default branch returns at `scaffold.rs:221`, before
`Template::lib_rs` is called.

### Growing an app

Status: **EXISTS** (`grow.rs`).

| Command | Effect |
| --- | --- |
| `scion new feature <name>` (`grow.rs:77`) | Creates `crates/features/<name>` with `Cargo.toml`, `src/lib.rs`, a screen and a test; edits the root manifest, the `app-shell` manifest and the shell. Adds a tab while the dock has fewer than 5 |
| `scion new screen <name> [--feature <f>]` (`grow.rs:37`) | Creates a screen and its test, and registers the module |

Both need `crates/app-shell/Cargo.toml` and `crates/features/` (`app_root`, `grow.rs:153`), so they refuse apps made
from the three single-crate templates. The edits match exact text that the template wrote (`with_member` `:259`,
`with_line` `:272`, `with_tab` `:281`). `Plan` (`grow.rs:181`) refuses before writing if a new file already exists.

### The top-level `templates/` directory

It holds platform shells, not project templates: `ios-shell.app/Info.plist` and `android-runner/` (Java sources,
manifest, `classes.dex`, `ScionActivity.aar`). Project templates are in `crates/scion-cli/templates/`. Status: **EXISTS**.

## A2. Architecture profile or structure variant

Status: **ABSENT**. No source, doc or skill contains `--architecture`, an architecture profile, or an `enterprise` or
`fullstack` starter. `profile` in the CLI means Cargo or provisioning profiles.

There are two output shapes, not one: the workspace (`blank`) and the single crate (`commerce`, `social`,
`dashboard`). `Template` (`templates.rs:13`) selects both the content and the shape; nothing selects the shape alone.

`cmd_new` reads only the flags it knows and does not reject others, so `scion new demo --architecture x` would
succeed today and ignore the flag. `cmd_check` and `cmd_verify` behave the same way.

A layered layout is described but not generated. Status: **PARTIALLY-EXISTS**.

- `skills/scion-rust-ddd/SKILL.md:11-32` and the generated `AGENTS.md` (`skills.rs:375`) describe
  `domain-*` ← `app-*` ← `infra-*` ← `ui-*` and `apps/*`.
- The generated workspace uses other names: `app-shell`, `design-tokens`, `features/*`.
- `app-shell` therefore matches the documented `app-*` prefix but plays the outermost role.

## A3. `scion.toml`

Status: **EXISTS**, without a central schema. `ScionToml` (`scion_toml.rs:12`) is a generic reader that maps dotted
paths to raw values, with `get`, `list`, `keys` and `settings`. Each consumer reads its own keys.

| Key | Read at |
| --- | --- |
| `[app]` `name`, `bundle_id`, `version`, `build`, `icon`, `splash_background`, `splash_dark_background` | `app_identity.rs:23-24`, `:60-94`; `bundle_id` also at `ota.rs:105` |
| `[dev]` `package`, `entry`, `guest` | `main.rs:821`, `:838` |
| `[dev]` `perf_overlay` | `dev.rs:325` |
| `[ios]` `team_id`, `signing_identity` | `release.rs:162-167` |
| `[ios]` `xcframeworks`, `frameworks` | `release.rs:169`, `:173` |
| `[ship]` `guest` | `release.rs:176-178`, `ota.rs:277` |
| `[ota]` `min_native_version` | `ota.rs:109` |
| `[ota.channels]` `staging`, `production` | `release.rs:80-92` |
| `[ota.allowed_plugins]` `<slug> = true` | `crates/scion-ota/src/manager.rs:492`; written at `plugin.rs:1480`, `:1612` |
| `[links]` `scheme`, `hosts` | `links.rs:38-71` (its own parser) |
| `[sdk]` `enabled` | `sdk_modules.rs:461`, `check.rs:558`, `ios_deploy.rs:410` |
| `[sdk.usage]` `<Info.plist key>` | `sdk_modules.rs:473`, `check.rs:576` |
| `[dev_host]` `dev_host`, `allow_wasmi_binaries` | `release_audit.rs:469-470`, `ios_deploy.rs:415` |
| `[plugins.<slug>]` `path` | `plugin.rs:755` |
| `[plugins.<slug>.ios.info_plist]`, `[plugins.<slug>.ios.entitlements]` | `plugin.rs:691-703` |
| `[plugins.<slug>.android]` `permissions`, `activities` | `plugin.rs:699-701` |

`scion plugin add` also writes `crate`, `tier` and `secrets` under `[plugins.<slug>]` (`plugin.rs:1821-1827`). The
`scion.toml` reader above does not use them.

Facts that affect a new key:

- Only `[app]` rejects unknown keys (`app_identity.rs:61`). An unknown key or table elsewhere is ignored silently, so
  a profile key would be accepted, and ignored, by the current CLI.
- `[app]` is the wrong place for one unless `KEYS` is extended: an unknown key there is an error on dev, deploy and ship.
- `fingerprint.rs:47` hashes every setting except `app.version` and `app.build` into the native shell cache key. A new
  key would cause a cache miss once, unless it is excluded there.
- There is no command to write a setting in general. `write_enabled_block` (`sdk_modules.rs:490`) rewrites `[sdk]` only.

## A4. Single crate or multi-crate

Status: **EXISTS**. The CLI already emits a workspace by default (A1). What is specific to another layout:

| Place | Current assumption |
| --- | --- |
| `scaffold.rs:278` `scaffold_workspace` | Member list, workspace dependencies and file list are literals in one function |
| `scaffold.rs:221` | The shape is decided by `template == Template::Blank` |
| `scaffold.rs:210` | The signature takes a `Template` only |
| `scaffold.rs:438` `readme` | Layout text branches on `Template::Blank` |
| `scaffold.rs:405` `member_manifest` | Reusable for any member crate; has no `[dev-dependencies]` or lint table |
| `grow.rs:153`, `:77` | Requires `crates/app-shell` and `crates/features` |
| `verify.rs:1787` `run_verify_project` | The root manifest must be a package with a library that exposes `build_app` and depends directly on Scion; a virtual workspace is refused (`:1808`) |
| `ship.rs:712` `resolve_package` | Reads the root `[package]` name, else falls back to `hello-lippie` |
| `check.rs:1163`, `:1177` | UI and domain rules find their files by path: `/screens/`, `/components/`, `crates/ui-*`, `crates/domain-*`, `crates/domain/`, `/domain/` |
| `compose.rs:1703` | Writes only `.rs` files under `crates/` |
| `eject.rs:122` | `scion ui eject` writes to `src/ui/` of the root package |
| `tests/cli_tests.rs:57`, `:146` | Assert 16 files and 7 Rust files |

---

# Part B: checks and diagnostics

## B5. Rule catalogue of `scion check`

Status: **EXISTS**. The table is `LINTS` (`check.rs:140-241`), 25 entries, SCION001 to SCION025 without gaps.
"Emitted" is the line that sets the code. The severity is what the code emits.

| Id | Meaning | Severity | Emitted | Scope |
| --- | --- | --- | --- | --- |
| SCION001 | The project has a `Cargo.toml` | error | `check.rs:298` | always |
| SCION002 | `Cargo.toml` depends on `scion` or `scion-ui`, or is a workspace | warning | `check.rs:306` | always |
| SCION003 | No Xcode projects or workspaces | error | `check.rs:670` | always |
| SCION004 | No Gradle or SwiftPM manifests | error | `check.rs:684` | always |
| SCION005 | No Swift, Kotlin or Objective-C sources | error | `check.rs:696` | always |
| SCION006 | `unsafe` only in the quarantined FFI modules | error; warning for code generated into `OUT_DIR` | `check.rs:885` | always |
| SCION007 | Every referenced asset is packaged | error | `check.rs:930` | always |
| SCION008 | Secrets go in `SecureStorage`, not `storage::kv()` | error | `check.rs:1009` | always |
| SCION009 | UI modules take colours from tokens, not hex literals | error | `check.rs:1420`, `:1445` | app code |
| SCION010 | Money and domain values are integers, not floats | error | `check.rs:1484`, `:1511` | app code |
| SCION011 | `Query` screens handle loading and error; lazy lists name a template | error | `check.rs:1536`, `:1549` | app code |
| SCION012 | `domain-*` crates import no framework crates | error | `check.rs:1594` | app code |
| SCION013 | `ARCHITECTURE.md` and `llms.txt` match the code | error | `check.rs:594` | `--strict` |
| SCION014 | `cargo check` passes | error | `check.rs:430` | not with `--static-only`; skipped if a static rule failed |
| SCION015 | `cargo check` can run | error | `check.rs:405`, `:439` | as SCION014 |
| SCION016 | Release binaries link no interpreter, code loader or DevTools server | error | `check.rs:344`, `:514`; packages: `release_audit.rs:154`, `:214-230` (some warnings) | `--strict`; also finished packages in `scion ship` |
| SCION017 | No `.unwrap()` or `.expect()` in production code | error | `check.rs:1232` | app code, tests exempt |
| SCION018 | `unsafe` has a `// SAFETY:` comment | error | `check.rs:1242` | app code, tests exempt |
| SCION019 | `#[allow(..)]` has a `reason` | warning | `check.rs:1251` | app code, tests exempt |
| SCION020 | No blocking calls in a file with `async` code | warning | `check.rs:1269` | app code, tests exempt |
| SCION021 | `[sdk]` enables known modules; no unused `[sdk.usage]` keys | error for an unknown module, warning for an unused key | `check.rs:566`, `:579` | `--strict` |
| SCION022 | No fixed width above 360 without a responsive helper | warning | `check.rs:1324` | app code, tests exempt |
| SCION023 | No orientation lock or `resizeableActivity="false"` | warning | `check.rs:1341` | app code, tests exempt |
| SCION024 | The packaged Android library exports every runner native | error | `release_audit.rs:262` | `scion ship` only; `scion check` never emits it |
| SCION025 | Named system symbols have a drawing on Android and the web | warning | `check.rs:1366` | app code, tests exempt |

"App code" means outside `crates/scion-*`, `examples/` and `templates/` (`is_framework_tree`, `check.rs:1157`). The
framework's own crates and examples are therefore not held to SCION009-012, 017-020, 022, 023 or 025.

Status and exit code (`main.rs:557-562`): `fail` exits 1. `degraded` (no error, but a missing SDK or stale release
binaries) exits 0, or 1 with `--require-tools`. Warnings never fail the gate, `--strict` included.

Limits of SCION012, the one layering rule:

- It looks for eight fixed strings (`check.rs:1559`): `scion::`, `scion_core`, `scion_ui`, `scion_platform`,
  `scion_ios`, `scion_android`, `scion_web`, `scion_ai`.
- It does not list `scion_net`, `scion_router`, `scion_plugin` or `scion_ota`, or any IO or DTO crate. The `LINTS`
  summary (`check.rs:187`), `docs.rs:453` and `skills.rs:363` say that IO imports are refused; `docs.rs` and
  `skills.rs` say the same of DTOs.
- It searches the raw text, so a mention in a comment also matches.
- It never reads a crate's `Cargo.toml`. `skills/scion-rust-ddd/SKILL.md:59-62` tells the app author to write that
  manifest test.

### `scion diagnose`

Status: **EXISTS** (`diagnose.rs`). It classifies a captured log, or the JSON of `check`, `doctor` or `verify`; it is
not a checker. Output is `DiagnoseReport` with `Diagnosis` entries (`diagnose.rs:121`): stable id, class, evidence,
cause, remediation and knowledge entries. Its ids have the form `build.cargo-race`, `rustc.E0499` or
`scion.SCION012`. `lint_diagnosis` (`diagnose.rs:2291`) maps rule codes to a class.

### Related commands

| Command | Checks | Status |
| --- | --- | --- |
| `scion doctor` (`doctor.rs:57`) | Toolchains, build health and store rules (`store_audit.rs`) | EXISTS |
| `scion identity` (`identity.rs`) | Cross-platform frames and 44×44 targets | EXISTS |
| `scion sdk verify` (`sdk.rs`) | Runner checksums in `scion.lock` | EXISTS |

## B6. `scion verify`

Status: **EXISTS**. It runs an app builder headless on 22 scenarios (21 device rows and one right-to-left row, counted
in `device_matrix`, `verify.rs:238`) with `MockTextMeasurer`. In the framework checkout, or with `--reference`, it
audits hello-lippie (`main.rs:988`). In an app, it builds a harness crate under `~/.scion/cache/verify`
(`verify.rs:1787`).

`--strict`: **ABSENT**. The flags are `--dir`, `--screen`, `--reference` and `--summary`. An unknown flag is ignored.

Tiers (`verify.rs:25`, `:38`):

| Tier | Kinds | Blocks |
| --- | --- | --- |
| `floor` | `zero_area`, `horizontal_overflow`, `missing_a11y_label`, `text_truncation`, `low_contrast`, `sibling_overlap`, `interactive_overlap`, `release_links_interpreter`, and any unlisted kind | yes |
| `reflex` | `touch_target_too_small`, `placeholder_copy`, `duplicated_boilerplate` | yes, unless the node is tagged `justify:<reason>` |
| `finish` | `redundant_a11y_hint` | no |

Report, `VerifyReport` (`verify.rs:207`): `passed`, `app`, `total_scenarios`, `total_violations`, `tiers`,
`scenarios`, `violations`, `parity` (42 conformance cases), `interaction`, `perf` (P99 below 2.0 ms), and optionally
`dual_target_parity` and `requested_screen`. `--summary` replaces `scenarios` with `failed_scenarios` and
`passed_scenarios` (`mcp.rs:952`).

`requested_screen` was `booted_screen` until 2026-12-29 and was renamed because it asserted something the
audit cannot establish: `--screen` reaches the app only as an environment variable the app may ignore, and
an app that ignores it still reports `passed: true` over its launch screen. Both reference apps had no
reader at all, so every `--screen` report before that date named a route nothing had navigated to. **The
audit covers the screen the app boots on — one of 26 in each lab — and no field claims otherwise.**

It has no source, dependency or architecture checks.

What depends on it:

| Gate | Where |
| --- | --- |
| CI, job `lint-and-test` | `.github/workflows/ci.yml:55` |
| `scion ship` preflight | `ship.rs:891`. It audits the bundled hello-lippie, not the app being shipped |
| Agent benchmark | `benchmarks/agentic/bench.py:100` |
| CLI tests | `tests/cli_tests.rs:247`; for a generated app, `:1247` (ignored by default) |
| Maintainer gates | `~/.scion-gate/full-gate.sh:55`, `offline-proof.sh:20`, `:22` |

## B7. `scion docs --write`

Status: **EXISTS** (`project_docs.rs`). It writes two files at the project root.

| File | Content | Source |
| --- | --- | --- |
| `ARCHITECTURE.md` | Mermaid crate graph, crate table with public item count and API digest, rule table, plugin counts | Workspace manifests and `src/**/*.rs`, `LINTS`, plugin catalogue |
| `llms.txt` | Agent index, rule table, public API by crate, plugin list | `generate_llms_index` (`docs.rs:31`), `ai/imports.rs`, and the same sources |

- SCION013 regenerates and compares both under `--strict` (`check.rs:590`).
- An app is only held to it once the files exist and carry the generated marker (`project_docs.rs:72-83`). A generated
  app has neither file.
- In this repository both are required, and `tests/project_docs_tests.rs:58` fails when they are stale.
- It refuses to overwrite a hand-written file (`project_docs.rs:55`).
- `AGENTS.md`, `ai/SKILL.md`, `skills/` and the website are not written by it.
- Whether both files are current at `6bed49e`: **UNVERIFIED** (not run).

A new or changed rule in `LINTS` changes both files. These places name the rule range by hand:

- `docs.rs:62` and `docs.rs:779`
- `skills/scion/SKILL.md:80`, `ai/SKILL.md:80`, `skills/scion/references/checks-and-tools.md:3`
- `check.rs:317`, the receipt text
- `skills/scion-ship-audit/SKILL.md:12`, which still says SCION001-SCION015

## B8. MCP server

Status: **EXISTS** (`mcp.rs:343` dispatch, `mcp.rs:1091` definitions). 29 tools; 26 with `--read-only`, which hides
`patch_apply`, `scion_verify` and `scion_ios_deploy` (`mcp.rs:1077`).

| Group | Tools |
| --- | --- |
| Live runtime | `inspect_tree`, `get_signals`, `get_stores`, `get_viewport`, `set_viewport`, `advance_clock`, `tap_node`, `type_text`, `focus_node`, `submit_input`, `long_press_node`, `swipe_node`, `trigger_refresh`, `run_verify` |
| Workspace | `search`, `patch_apply`, `scion_check`, `scion_verify` |
| Framework knowledge | `scion_api`, `scion_imports`, `scion_context` |
| Diagnosis and composition | `scion_compose`, `scion_diagnose`, `scion_knowledge_search`, `scion_knowledge_show`, `scion_knowledge_record` |
| iOS devices | `scion_ios_devices`, `scion_ios_doctor`, `scion_ios_deploy` |

- The live-runtime tools act on the built-in hello-lippie (`main.rs:919`), not on the app in the workspace.
- To find files in a project, an agent has `search`: a case-sensitive substring search confined to the root
  (`workspace.rs:200`), 50 hits by default and 200 at most.
- `scion_context` answers from the framework guide and API, not from the app's own files.
- A tool that reports the crate graph, layers, features, file list or file ownership: **ABSENT**.
- A tool that reads one whole project file: **ABSENT**. `Workspace::read_text` exists, but only `scion_diagnose` uses it.

## B9. Existing enforcement, by topic

### Dependency direction and layering

| What | Where | Status |
| --- | --- | --- |
| SCION012, domain purity, source text | `check.rs:1586` | PARTIALLY-EXISTS |
| SCION006, `unsafe` quarantine by path | `check.rs:874` | EXISTS |
| Test: no manifest under `crates`, `apps`, `examples` or `templates` depends on `scion-cli` | `tests/intelligence_tests.rs:881` | EXISTS |
| Test: `scion-core` has no workspace dependency; `scion-ui` depends on `scion-core` and `scion-ios` | `tests/project_docs_tests.rs:94-96` | EXISTS |
| Workspace crate graph, for documentation; no rule reads it | `project_docs.rs:106` | EXISTS |
| General layer rules, for the framework or for apps | none | ABSENT |

### Circular dependencies

**ABSENT** as a check of our own. Cargo itself refuses a cycle between packages. Nothing looks at cycles between
modules inside a crate.

### Secrets

| What | Where | Status |
| --- | --- | --- |
| SCION008, sensitive key names in `storage::kv()` calls | `check.rs:988` | EXISTS |
| Passwords refused on the `scion ship` command line | `signing.rs:323` | EXISTS |
| Masking of credentials in logs and incidents | `diagnose.rs:1527`, `redact.rs:141` | EXISTS |
| Detector for credentials left in text (`secret_in`), used on incidents and knowledge entries | `incidents.rs:152` | EXISTS |
| Scan of source or Git history for hard-coded secrets, in `scion check` or CI | none | ABSENT |
| `gitleaks`, `trufflehog`, a pre-commit configuration or an installed Git hook | none | ABSENT |

`~/.scion-gate/a56-credscan.py` looks for one known set of gateway credentials by value. It is outside the repository
and not a general scanner.

### Dead code and unused dependencies

| What | Where | Status |
| --- | --- | --- |
| Compiler dead-code and unused lints as errors, framework workspace | `ci.yml:16`, `:38` (`-D warnings`) | EXISTS |
| The same for a generated app | None: `scion check` fails only when `cargo check` exits non-zero, and warnings do not cause that. The generated `AGENTS.md` recommends clippy | ABSENT |
| `cargo-machete`, `cargo-udeps`, `unused_crate_dependencies` | none | ABSENT |

### Supply chain

| What | Where | Status |
| --- | --- | --- |
| `cargo-deny`: licences, bans, sources, advisories | `deny.toml`; `dependencies.yml:52`, `:55` | EXISTS |
| Bans in `deny.toml` | `deny.toml:26-28`: `multiple-versions` and `wildcards` are `allow`, and no crate is denied | PARTIALLY-EXISTS |
| `cargo-audit` 0.22.2 and `cargo-deny` 0.20.2, pinned in CI | `dependencies.yml:37-38`, `:46-49` | EXISTS |
| Both tools accept the same advisories, with a reason and an expiry | `scripts/check-advisories.py` | EXISTS |
| The signing crate has reviewed its upstream | `scripts/check-codesign-upstream.py` | EXISTS |
| `cargo audit` in `scion ship`: advisory unless `--strict` | `ship.rs:806` | EXISTS |
| `cargo deny` in `scion ship` | none; `CLAUDE.md` says `ship` runs it | ABSENT |
| Plugin archives need https and a SHA-256 digest | `supply_chain.rs:94` | EXISTS |

### Lint configuration

- `[lints]` or `[workspace.lints]` in any manifest: **ABSENT**.
- `clippy.toml` and `rustfmt.toml`: **ABSENT**.
- `#![forbid(unsafe_code)]` and `#![warn(missing_docs)]` are crate-root attributes in most framework crates, not all
  (`scion-net` and `scion-codesign` have neither): **PARTIALLY-EXISTS**.
- `cargo fmt --check` is documented as failing and as not a gate (`docs/TESTING.md`, "Formatting").

### Proposal judge

Status: **EXISTS**. `scion knowledge evaluate` rejects a proposal that edits its own judges. The list is
`JUDGE_SOURCES`, `JUDGE_DIRS` and `JUDGE_FILES` (`proposal.rs:40-52`). It includes `check`, `Cargo.toml` and
`scion.toml`. A check in a new module is not protected until its name is added.

## B10. Diagnostic format

Status: **EXISTS** (`check.rs:15-35`), quoted without doc comments:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity { Error, Warning }

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CheckDiagnostic {
    pub severity: Severity,
    pub code: String,
    pub file: String,
    pub message: String,
}
```

- Text output, on stderr (`main.rs:527`): `Error [SCION012] crates/domain-cart/src/lib.rs: message`.
- JSON (`--json`): `CheckReport` (`check.rs:115`) with `passed`, `status`, `project_root`, `rust_files_scanned`,
  `diagnostics` and `receipt`.
- There is no `line` or `fix` field. SCION017-020, 022, 023 and 025 append `:<line>` to `file`; the other rules give
  the path only. `diagnose.rs:2301` accepts both forms. Messages carry the remedy.
- Each group of checks also adds a `GateCheck { name, outcome, detail }` line to the receipt (`check.rs:77`). The names
  today are `static_rules`, `docs_sync`, `release_binary_audit`, `sdk_consistency`, `cargo_check`, `android_sdk` and
  `xcode`.

There is no dispatch table: `LINTS` is descriptive, and the checks are direct calls (see the extension points). There
is also no per-rule suppression, severity override or configuration for `scion check`: **ABSENT**.

---

# Part C: gates

## C11a. In the repository

Status: **EXISTS**. There is no single local gate script in the repository; CI is the definition.

`.github/workflows/ci.yml`, on push to `main` and on pull requests:

| Job | Commands |
| --- | --- |
| `lint-and-test` | clippy for the workspace; `run-tests.py --min 900 -- --workspace --no-fail-fast`; motion-acceptance (`--min 10`) and native-input (`--min 5`) host tests; five Python test files and `check-codesign-upstream.py`; `scion check --strict`; `scion verify`; `scion sdk verify` |
| `ios` | clippy of `scion-ios` on two targets with five feature sets; signing tests; release build of the gallery; `scion check --strict` |
| `android` | clippy of `scion-android` for `aarch64-linux-android` |
| `wasm` | clippy of seven crates for `wasm32-unknown-unknown` |

`dependencies.yml` runs the supply-chain checks, also weekly. `website.yml` builds and checks the site.

| Script in `scripts/` | Purpose |
| --- | --- |
| `run-tests.py` | `cargo test`, and fails when fewer than `--min` tests ran |
| `check-advisories.py`, `check-codesign-upstream.py` | Supply chain |
| `ota-controls.py` | OTA security controls |
| `build-lock-collision.py` | Build-lock behaviour |
| `build-android-runner.sh`, `android-runner-digest.sh`, `package-android-apk.sh` | Android runner and packaging |
| `publish-crates.sh`, `gen-symbols.py` | Publishing; symbol drawings |
| `test_*.py` | Tests of the scripts above |

## C11b. `~/.scion-gate/`

Status: **EXISTS**; readable, and outside the repository.

| Helper | What it does |
| --- | --- |
| `aenv.sh` | Sets the Android SDK, JDK 21 and NDK linker; unsets `CARGO_TARGET_DIR` and `RUSTC_WRAPPER`; 4 jobs; puts `~/.scion-gate/bin` first in `PATH` |
| `gate <name> <cmd>` | Machine-wide lock (`lockf` on `cargo.lock`), then `scion-guard storage guard -- <cmd>`; log in `logs/<name>.log`; returns the command's exit code |
| `lgate` | `gate` without incremental builds or debug info |
| `bin/cargo` | Cargo wrapper that asks the storage guard before a build; a refusal exits 75 |
| `f7-t.sh <name> <cmd>` | Sources `aenv.sh`, runs `gate`, prints errors, test totals and the exit status |
| `f7-commit.sh` | Commits what is staged, as the owner |
| `full-gate.sh` | The complete gate, below |
| `a4-gate.sh <label>` | Requires a clean checkout, runs `cargo clean`, then `full-gate.sh` with storage measurement |
| `ship-gate.sh` | Ad-hoc APK, AAB and IPA of the gallery, `check --strict`, alignment and signature checks |
| `close-gate.sh` | iOS release builds, `check --strict --require-tools`, audit, deny, then `ship-gate.sh` |
| `integ-check.sh`, `fix-check.sh`, `core-check.sh` | Narrower rounds |

The directory also holds benchmark drivers (`a5*`, `a6*`, `agent-ab*`), platform acceptance runners (`a4-ios.sh`,
`a4-android.sh`, `a4-web.py`), size and performance tools, logs and worktrees.

## C11c. Exact sequence: the framework-07 round

`f7-full.sh`; each line runs through `f7-t.sh`, so through `gate`. `P` is `-p scion-core -p scion-layout -p scion-ui
-p scion-web -p scion-ota -p scion-wasm-abi -p scion-android`.

```sh
cargo clippy $P -p scion-cli --all-targets --no-deps -- -D warnings       # f7-c
cargo test --no-fail-fast $P                                              # f7-test
cargo test --no-fail-fast -p scion-cli                                    # f7-clifull
cargo test --no-fail-fast -p scion-framework --doc --features full        # f7-doc
# then prints passed, failed and ignored totals from the three test logs
```

`f7-targets.sh`:

```sh
cargo clippy -p scion-ios --target aarch64-apple-ios --all-targets --no-deps -- -D warnings
cargo clippy -p scion-ios --target aarch64-apple-ios --all-targets --features hot-reload,ota --no-deps -- -D warnings
cargo clippy -p scion-android --target aarch64-linux-android --all-targets --no-deps -- -D warnings -A clippy::missing_const_for_thread_local
cargo clippy -p scion-android --target aarch64-linux-android --all-targets --features ota --no-deps -- -D warnings -A clippy::missing_const_for_thread_local
cargo clippy -p scion-core -p scion-layout -p scion-wasm-abi -p scion-web -p hello-lippie-wasm --target wasm32-unknown-unknown --no-deps -- -D warnings
```

- `f7-full.sh` does not add up exit codes; it ends with the status of its last loop. Failures show only in its output.
  `f7-targets.sh` ends with the status of its last command.
- Neither runs `scion check` or `scion verify` as a command, the example apps' tests, `cargo audit` or `cargo deny`.
- The latest logs are from 19:30 to 19:58 on 2026-12-28, before `6bed49e` (21:22). They show 740 passed and 0 failed
  (`f7-test`), 564 passed and 1 failed (`f7-clifull`), and 48 passed and 0 failed (`f7-doc`). The failure was
  `committed_docs_match_this_repository`. A full round at `6bed49e`: **UNVERIFIED**.

## C11d. Exact sequence: `full-gate.sh`

Every step's exit code is kept, and any failure makes the script exit 1. `S` is
`cargo run -q -p scion-cli --bin scion --`.

1. `cargo clippy --workspace --all-targets --no-deps -- -D warnings`
2. For `aarch64-apple-ios-sim` and `aarch64-apple-ios`: clippy of `scion-ios` with no features, then `hot-reload`,
   `ota`, `hot-reload,ota` and `devtools`
3. Clippy of `scion-android` for `aarch64-linux-android`
4. Clippy of seven crates for `wasm32-unknown-unknown`
5. `run-tests.py --min 1000 -- --workspace --no-fail-fast`
6. `test_run_tests.py`; then `run-tests.py` for `motion_alloc_tests` and for motion-acceptance
7. `run-tests.py` for `build_lock_tests`, `--lib storage` and `intelligence_tests`
8. The ignored tests: `cli_tests`, `hot_release_audit`, and `motion_alloc_tests` in release
9. Upstream Cargo in its own directory: `--version`, tests of `scion-core` and `scion-layout`, check of `scion-cli`
10. `cargo fmt --all --check`, recorded only
11. Python: agentic benchmark self-test, `test_devenv.py`, `test_collect.py`, `test_checks.py`,
    `test_check_advisories.py`, `check-advisories.py`, `test_check_codesign_upstream.py`,
    `check-codesign-upstream.py --online`
12. `cargo audit`; `cargo deny check`
13. `run-tests.py` for native-input
14. iOS release builds of `scion-gallery` and `scion-remote`
15. `$S check --strict --require-tools`
16. `$S verify --summary`
17. `$S sdk verify`
18. `$S knowledge validate`
19. `$S docs --write`, then `git status --short`, then a test that the checkout is still clean

---

# Extension points

**Scaffold**

1. Structure variant: `scaffold_project_with_template` (`scaffold.rs:210`), its branch at `:221`, and
   `scaffold_workspace` (`:278`).
2. Command-line flag: `cmd_new` (`main.rs:308`), next to `--template` (`:339`), and `help_text` (`main.rs:155`).
3. Template sources: `crates/scion-cli/templates/workspace/`, rendered with `APP_NAME_PLACEHOLDER` (`templates.rs:9`).
4. Growing an app: `app_root` (`grow.rs:153`), `add_feature` (`:77`), `Plan` (`:181`).
5. Generated agent instructions: `generate_agents_md` (`skills.rs:347`); a test keeps it under 100 lines
   (`tests/skills_tests.rs:141`).

**Declaring a profile**

6. `ScionToml::get` or `list` (`scion_toml.rs:66`, `:72`) reads a new key without a parser change. The scaffolded file is
   written by `scion_toml` (`scaffold.rs:181`), and the cache-key exclusion is at `fingerprint.rs:47`.

**A new rule**

7. Catalogue: a `LintDef` in `LINTS` (`check.rs:140`). The next free id is SCION026.
8. A rule on one source file: a `flag_*` function called from `inspect_rust_file` (`check.rs:916-924`).
9. A rule on the whole project, such as crate edges: a `check_*` function called from `check_project`
   (`check.rs:277`), with its own `GateCheck`. `check_sdk_consistency` (`:553`, called at `:359`) is the closest model.
10. Path classification: `is_ui_module`, `is_domain_crate`, `is_theme_module`, `is_framework_tree` (`check.rs:1157-1179`).
11. Crate graph: `load_crates`, `workspace_members` and `dependencies` (`project_docs.rs:106`, `:156`, `:197`), all
    private. They cover `[dependencies]` and `[target.*.dependencies]`, keep workspace edges only, and skip
    dev-dependencies, build-dependencies and the `[dependencies.<name>]` form.
12. Secret detection to reuse: `secret_in` (`incidents.rs:152`), `mask_secrets` (`diagnose.rs:1527`).
13. Class of the rule in `scion diagnose`: `lint_diagnosis` (`diagnose.rs:2291`). The default is `ApplicationSource`.
14. Protection from proposals: `JUDGE_SOURCES` (`proposal.rs:40`), if the rule is in a new module.

**After a rule changes**

15. Run `scion docs --write`, and update the hand-written ranges listed in B7. `docs_cover_every_crate_lint_and_plugin`
    and `committed_docs_match_this_repository` (`tests/project_docs_tests.rs:64`, `:58`) check the generated files.
16. Fixture tests to extend: `tests/cli_tests.rs:1091` (violations) and `:1121` (compliant).

**MCP and gates**

17. A new tool: `dispatch_tool` (`mcp.rs:343`) and `tool_definitions` (`mcp.rs:1091`), or a module with `handles`,
    `call` and `tool_definitions` as in `intelligence.rs`. Tools that write go in `WRITING_TOOLS` (`mcp.rs:1077`).
18. A `scion check` rule reaches CI (`ci.yml:54`, `:93`), `full-gate.sh`, `scion ship` preflight (`ship.rs:889`,
    without `--strict`), MCP `scion_check` and the agent benchmark without further wiring. The f7 scripts do not run
    `scion check`.
