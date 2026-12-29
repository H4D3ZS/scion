# State management: what exists

Read at **`502a1a0`**; `file:line` means that commit. Nothing was built or run for this audit. Where a row
names a test, the test was read, not executed. "This change" is the work described in [design.md](design.md).

Classes: verified · partial · defective · missing · delegated · unsupported.

## Capabilities

| Capability | Class at `502a1a0` | Evidence | After this change |
|---|---|---|---|
| Local state | verified | `cx.use_state` `runtime.rs:2684`; disposed with its screen, `keyed_tests.rs:156` | same |
| Feature-scoped state | verified | A store made in a `keyed` child ends with it, `store.rs:706`, and `use_store` finds the newest of its type, `:768` | same |
| Global state | verified | `create_store` / `use_store` at the root, `runtime.rs:237,260` | same |
| Derived state | verified | `use_derived` `runtime.rs:2716`; equal values stop there, `hooks_tests.rs:16` | same |
| Selective subscriptions | verified | A signal marks its readers only, `signal.rs:466`; a selector compares its slice, `store.rs:934` | same |
| Batched updates | verified | Writes mark nodes dirty and one flush reads them, `runtime.rs:1504` | same |
| Transactions | partial | `Bloc::reduce` is one step for one store. Nothing rolls several signals back | declined, see design |
| Unidirectional flow, predictable transitions | verified | `Bloc`, `Effect`, transition history of the last 100 events, `store.rs:33,44` | same |
| Async state | **defective** | S1 to S5 below | fixed |
| Server state | partial | `Query`, stale-while-revalidate. No shared keys, no pagination | one owner per query; keys declined |
| Cancellation | partial | A task ends with its container or screen, `exec.rs:80,85`. A handler could not cancel, because it has no `Runtime` | `Query::cancel`, `reload` |
| Optimistic updates | missing | no match | `Query::change` |
| Lifecycle-aware effects | partial | `on_lifecycle` reaches stores only, `runtime.rs:289`; `use_effect` has no cleanup | left to the lifecycle work (`cx.own`) |
| Form state | verified | `scion-ui/src/validate.rs`, tests at `:360` | survives an appearance switch |
| Session state | delegated | A store, with the secret in `SecureStorage` | same |
| Navigation state | verified headless | `Router` is a store, `scion-router/src/lib.rs:977`; encode and restore `:1188,1202` | survives an appearance switch |
| Persisted state | partial | `SaveFile`, `kv()`. `SaveFile` has no wasm backend, so a page keeps nothing | same |
| Restorable state | partial | `persist_store` and `set_snapshot_sink`. The app supplies the encoder, the decoder and the writer, `runtime.rs:340,389`. No host installs a sink | same |
| Dependency injection | verified by use | Both labs pass a `Copy` handle and take their store as an argument, `scion-travel/src/lib.rs:174,185` | declined, see design |
| State inspection | partial | Stores made with `create_debug_store` show state and history. A signal shows as an id only, `devtools/inspect.rs:60` | declined for now, see design |
| Sensitive state | **defective** | S6 below. `Redacted` works where it is used | dump fixed |
| Following the system appearance | **defective** | S7 to S9 below | fixed in core and web; the two phone hosts need a patch |

## Defects

The first column says who found it: B for the brief, N for new.

| # | | Defect | Evidence |
|---|---|---|---|
| S1 | N | **An old answer overwrites a newer one.** Two loads run side by side and the last to *finish* wins. Type "shoes", then "socks", and a slow first answer shows shoes | `query.rs:77-90`: no request has an identity |
| S2 | N | **A cancelled load is loading for ever.** The state changes only when the future finishes, and a dropped future never does. It happens when the query outlives the container that loaded it | `query.rs:84`, `exec.rs:75-85` |
| S3 | N | **A load nobody answers has no end**, and the documentation teaches one: `QueryState::Idle => { q.begin_load(); }` asks nobody for anything | `query.rs:147`; `scion-cli/src/docs.rs:284,443`; `skills/scion-ui-craft/SKILL.md:41` |
| S4 | N | **A failed refresh reports success.** With a value on screen, `fail(..)` goes back to `Ready` and drops the message | `query.rs:164-172` |
| S5 | N | **A retry button cannot retry.** `load` needs `cx`, and a tap handler has none. The framework's own error screens tell apps to offer a retry | `query.rs:77` |
| S6 | N | **A password is in the DevTools tree.** The dump prints the text of a masked field | `devtools/inspect.rs:89,112` |
| S7 | B | **The web host ignores an appearance switch.** It never asks for the rebuild that both phone hosts ask for | `scion-wasm-abi/src/guest.rs:146-154` |
| S8 | N | **The rebuild itself loses everything.** All three hosts answer a switch with an empty runtime: route, tab, half-filled form, loaded data, running requests. Fixing S7 alone would have brought this to the web | `scion-ios/src/app.rs:129`; `scion-android/src/jni_bridge.rs:824`; `guest.rs:273` |
| S9 | N | **An app with its own appearance is rebuilt for every viewport report.** Three examples write `dark_mode` into the viewport. The host then compares it with the system's on each rotation, inset change or keyboard frame, finds a "switch", and rebuilds | `scion-finance/src/lib.rs:139-144`, `scion-travel/src/lib.rs:128-133`, `scion-gallery/src/lib.rs:134-141`; compared at `app.rs:604` and `jni_bridge.rs:670` |
| S10 | B | **`Theme::watch`, `Preset::watch` and `cx.dark_mode()` have no caller**, and they are a trap: one call anywhere turns the rebuild off for the whole app, so every color taken at build time stays wrong | `runtime.rs:855`, `app.rs:605` |
| S11 | N | **The dark-mode signal dies with the screen that asked first.** It belongs to the open scope. After that screen closes, the next reader panics on a disposed signal, and the host still believes the app restyles itself | `runtime.rs:842-849`, `signal.rs:296` |
| S12 | B | **A size computed from `cx.viewport()` never follows the viewport** | `node.rs:815-821`, `runtime.rs:862-882` |
| S13 | B | **`TextStyle::capped` took points without a word** and removed the limit the role had | `typography.rs:197` |
| S14 | N | **A wait that is given up leaves its timer.** The display stays awake until it is due | `runtime.rs:2478`, `scion-ios/src/app.rs:365` |

S8 may be far more frequent than an evening. UIKit is documented to switch the trait collection to the other
appearance and back when it takes the pictures for the app switcher. If those callbacks reach
`traitCollectionDidChange:` (`app.rs:1084`), an iOS app loses its state each time it goes to the background.
**This is inference from the code and from UIKit's documentation. It was not observed**, and this machine
cannot observe it.

## Where the brief was wrong or incomplete

- **Two of the brief's fixes would each have caused a new defect.** Asking for the rebuild on the web (S7)
  without S8 turns a switch that does nothing into one that clears the form.
- **The composer must not follow the keyboard.** Its padding was stale, as reported (`composer.rs:43-44`). But
  the one screen that uses it already makes room (`scion-agent-cockpit/src/lib.rs:185`). A composer that
  followed the keyboard would float a keyboard's height above it. It also counted the home indicator twice,
  since every `Screen` pads for it. The screen owns that edge now, as it does for `chat_input_dock`.
- **Making `watch` the default path is not possible with today's components.** Every themed component takes a
  `Theme` by value and paints with it once.

## Found and not fixed here

| Finding | Evidence | Belongs to |
|---|---|---|
| `VirtualList` without `viewport_height` keeps the height the window had when it was built. A closure that follows the viewport is not the fix: apps set `.height(..)` after `.build(..)`, and it would overwrite that | `ergonomics.rs:216,256` | `scion-ui` lists |
| `BottomSheet` computes its detents from the height at build | `components.rs:1851` | `scion-ui` components |
| `scion mcp` prints the text of a masked field, as S6 did | `scion-cli/src/mcp.rs:464` | `scion-cli` |
| The documentation of S3, in three places | S3 | `scion-cli` docs, skills |
| The composer recipe has no `.avoid_keyboard(..)`, so the keyboard covers it | `ai/SKILL.md:1123`, `skills/scion/references/markdown-and-composer.md:17` | skills |
| `AiEffect` drops the error of a stream, so its store waits for ever | `scion-ai/src/effect.rs:38` | `scion-ai`; the shape to use is in design.md |
