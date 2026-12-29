# Developer tooling: five correctness fixes

2026-12-29. **Written, not built.** No `cargo` ran. What did run is listed at the end.

## What changed

| Defect | Now | Where |
|---|---|---|
| `scion phonycode build --app X.ipa --p12 …` exited 0 and signed nothing | *unsupported*, exit 1, with the way to do it: unpack, pass the `.app`. A path that does not exist is *not executed*. After any build the command also checks that it signed and that the `.ipa` is there | `phonycode_cli.rs`, `require_bundle`, `require_built` |
| `scion phonycode doctor` always exited 0 | Exit 1 and *blocked* when something is missing, with the fix. `--json` has a new `state` | `doctor_verdict` |
| Off a Mac, a build tried to link | *blocked*, before any tool is looked for. The reason names the licence, and no text suggests an SDK | `require_apple_host` |
| A module's `<queries>` entries went into `<application>` | Own field, `[android] queries` in `scion-plugin.toml`, merged into one `<queries>` | `plugin.rs`, `merge_android_manifest`; `sdk_modules.rs`, `manifests_for` |
| The `browser` module declared an entry it does not need | Deleted | `sdk_modules.rs` |
| `ScionActivity.aar` held the reference app's manifest | A second file, `library-manifest.xml`, is the library's | `templates/android-runner/`, the two runner scripts, `sdk.rs` |
| `scion skills install` replaced a team's `AGENTS.md` | Left alone. Scion's text goes to `AGENTS.scion.md`, and stderr says so. Exit 0: the skills are installed | `skills.rs`, `write_agents_md` |
| The browser drew a white box around an unstyled `TextInput` | Clear, without a border, until the app gives it either | `scion-web`: `shell.rs`, `dom.rs` |

**The browser entry.** Google: "Because the `startActivity()` method doesn't require package visibility to start another application's
activity, you don't need to add a `<queries>` element" ([use cases](https://developer.android.com/training/package-visibility/use-cases),
read today). The entry is needed only to *ask* whether a browser exists. `scionOpenUrl` does not ask; it catches the failure
(`ScionHost.java:1340`).

**Two manifests, not one changed.** The template `AndroidManifest.xml` is also the reference app's: `scripts/package-android-apk.sh` and two
scripts in `benchmarks/` rewrite it with `sed` and package it. Made into a library manifest, it would give them an app without a launcher
entry. Both files are in the digest of the runner's sources, so an edit to either asks for a rebuild.

**A host has to know:** the library no longer asks for `INTERNET`. A host whose Scion screen uses the network declares it. One that opens
`ScionActivity` itself, and not `ScionFragment`, declares that activity with its own `scion.native_lib`.

## Tests

| Test | On the old code |
|---|---|
| `phonycode_tests`: a ready-made `.ipa` is refused; a doctor without a toolchain fails | fail: exit 0 |
| `sdk_modules`: every Android fragment belongs where it is merged; `aapt2` links the manifest of every module, alone and together | fail, for `browser` |
| `plugin`: queries and components land in their own parents; an app's table without queries keeps the plugin's | do not compile: the field is new |
| `runner_library_manifest`: the packaged library asks nothing of its host | fails, **and still does until the runner is rebuilt** |
| `runner_library_manifest`: the script and the command line digest the same files | guards the new file |
| `skills_tests`: an `AGENTS.md` the team wrote is never overwritten | fails |
| `web_tests`, in the placeholder test: a field is clear, and keeps a fill and border it is given | fails |

The column is read from the code, not observed. Without an Android SDK the `aapt2` test prints *not executed* and returns; cargo then counts it as passed.

## Not fixed: other owners

1. **Other commands still link off a Mac**, against the ruling: `scion run --ios`, `scion deploy --ios`, the MCP tool `scion_ios_deploy`, and
   `scion build --release --platform ios`. One check at the top of `prepare_phonycode_env` (`ios_deploy.rs:987`) stops all four. `ship_ios` builds
   without it (`ship.rs`) and needs its own.
2. **`scion deploy --ios --sign-only --app X.ipa --p12 …` still exits 0 unsigned.** Same cause, `artifact.is_dir()` in `run_deploy_ios`.
3. **`scion sdk import-ios` still imports an SDK on a PC**, and `scion sdk ios-status` still exits 0 when not ready (`main.rs`).
4. **`scripts/build-android-runner.sh` does not name `ScionInsets.java` or `ScionLaunch.java`**, which `ScionHost.java` and `ScionActivity.java` use.
   The next rebuild should stop in `javac`.
5. `docs/IOS_DEPLOY.md`, from "Bring your own SDK", and `skills/scion/references/ios-deploy.md` still tell a PC user to import an SDK and build.
6. The hint `rustup component add llvm-tools` (`scion-ios-deploy/src/phonycode.rs`) names a component without a linker (the audit's D2). `doctor` prints it.
7. `RichTextInput` in the browser has the same white box. Left alone: `UITextView` has a background of its own on iOS.

Signing on a PC, without linking, is *blocked* too. The ruling does not name it; the licence matrix (§6, question 4) says to sign on the Mac until that is answered.

## What was run

- `aapt2 link` (build-tools 37.0.0) accepts `library-manifest.xml`; `aapt2 dump badging` of the result shows no permission and no launcher activity.
  It also accepts a hand-written manifest of the shape the merge produces.
- The digest script still gives the value `ship_tests` pins for a runner without the new file, and another one with it.
- `rustfmt` parses every changed file. That is syntax, not types.

**Not executed:** every test above, the rebuild of the runner, a host app that merges the `.aar`, a browser, any host that is not this Mac.
