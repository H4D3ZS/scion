## Checks and MCP tools

- `scion check --strict` runs the static guardrails SCION001-SCION028 plus `cargo check`; it prints a
  gate receipt and `PASS`, `FAIL`, or `DEGRADED` when a check that was asked for could not run because an SDK, a tool
  or a built iOS release binary is missing (`NOT RUN` in the receipt; exits 0 unless `--require-tools`). Fix every diagnostic using
  the table in "Errors and fixes".
- `scion verify` renders every screen the app in the current project lists in `Route::every_route`, on 24
  device/theme/font-scale scenarios each (`run_verify_with_builder` from a harness does the same). `routes`
  says which were requested, observed, verified, failed or unsupported; `--screen <id>` takes one, and
  `--all-screens` fails an app that lists none. Findings have a tier:
  **floor** blocks (`zero_area`, `horizontal_overflow`, `text_truncation`, `value_cut`, `sibling_overlap`,
  `interactive_overlap`, `missing_a11y_label`, `low_contrast`, `release_links_interpreter`,
  `route_not_shown`, `blank_screen`, `deep_link_misroutes`, `deep_link_passes_gate`),
  **reflex** blocks unless the node carries a `.tag("justify:<reason>")`
  (`touch_target_too_small`, `placeholder_copy`, `duplicated_boilerplate`), **finish** never
  blocks (`redundant_a11y_hint`, `word_broken`, and `empty_by_design` for a text that says it is blank). `--summary` prints passing scenarios by name only.
- From an agent, the same gates are MCP tools: `scion mcp --root <project>` exposes
  `scion_check`, `scion_verify`, `scion_imports`, a read-only `search` and an atomic
  `patch_apply` (unified diff) confined to the project root. The live-runtime tools
  (`inspect_tree`, `tap_node`, `type_text`, `advance_clock`, `run_verify`, ...) drive the bundled
  hello-lippie demo, not your app: use recipe 18 for yours. `--read-only` disables
  `patch_apply`; the transport is stdio or `127.0.0.1` HTTP.
- Picking a look: `references/themes/` has six material recipes (liquid glass, material crisp,
  editorial paper, dark forge, high-contrast utility, warm commerce) built from real tokens.
- Before using a name no recipe shows, run `scion api search <words>` and `scion api show <name>`
  (MCP: `scion_api`): signature, example, iOS / Android / Web support.
