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
  (`touch_target_too_small`, `word_broken`, `placeholder_copy`, `duplicated_boilerplate`), **finish** never
  blocks (`redundant_a11y_hint`, and `empty_by_design` for a text that says it is blank). `--summary` prints passing scenarios by name only.
- From an agent, the same gates are MCP tools: `scion mcp --root <project>` exposes
  `scion_check`, `scion_verify`, `scion_imports`, a read-only `search` and an atomic
  `patch_apply` (unified diff) confined to the project root. `--read-only` disables what writes and what runs the app; the
  transport is stdio or `127.0.0.1` HTTP.
- **The UI tools drive your app**, compiled and run headless in a process of its own. `open_app` builds it and opens a `route` (an id, or a
  link); after an edit it builds again and keeps the screen and what was entered. `inspect_tree` is what can be seen. `tap_node` and
  `type_text` take a `tag`: a tag, `test_id`, label or text. `advance_clock` moves time, `set_viewport` the size, the text size and the
  appearance, `audit_screen` says what `scion verify` would say of the screen as it is now and where in the source it is written, and
  `native_picture` shows a route in UIKit on a Mac. A compile error comes with file and line. `log` in an answer is what the app printed.
  Its saved data is its own and not what you have saved by hand. In a checkout of Scion they drive the hello-lippie demo.
- **It is the real app: a tap on "Pay" pays, if the request gets out.** So on a Mac it is held: it reaches a server on this computer and no
  other, and looks up no name, whatever library asks. What it has another program do, such as a page in the browser, is not held. `network` in the first answer says `held` or `OPEN`. Only the developer opens it, with
  `scion mcp --allow-network`, and then points the app at a test server first. On Linux and Windows nothing holds it: `network` says `OPEN`.
  `native_picture` and `scion verify` are not held either. They tap nothing, but what a screen requests as it opens goes out.
- Picking a look: `references/themes/` has six material recipes (liquid glass, material crisp,
  editorial paper, dark forge, high-contrast utility, warm commerce) built from real tokens.
- Before using a name no recipe shows, run `scion api search <words>` and `scion api show <name>`
  (MCP: `scion_api`): signature, example, iOS / Android / Web support.
