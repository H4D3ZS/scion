# State management: design

Everything here extends `Signal<T>`. There is one reactive runtime, no macro and no new language. Line numbers
of the state before are in [audit.md](audit.md); S1 to S14 are the defects listed there.

**Status: compiled for the host, `aarch64-apple-ios-sim` and `aarch64-linux-android`; host tests executed.** Nothing was run on a
phone, a simulator or an emulator, and what UIKit does with the status bar was not seen.

## Which type holds which state

| State | Use | It ends |
|---|---|---|
| Of one widget or screen | `cx.use_state` | with the screen |
| Of one feature | `cx.create_store` in the feature's screen | with the screen |
| Of the app | `cx.create_store` at the root, `cx.use_store` anywhere | with the app |
| Computed from other state | `cx.use_derived`, `store.select` | with who asked |
| From a server | `cx.use_query` | with the screen or the app, wherever it was made |
| Of a form | `Field`, `Form` | with the screen |
| Who is signed in | a store; the token in `SecureStorage`, wrapped in `Redacted` in memory | when the app says so |
| Where the user is | `Router`, which is a store | with the app |
| Kept across launches | `SaveFile`, `kv()` | when deleted |
| Kept across process death | `persist_store`, `nav_state` | when restored |

MVVM is a struct of signals made in the screen's builder; the scaffold's `HomeState` is one. Unidirectional
flow is `Bloc`. Neither needs anything added.

## Following light and dark

**Decision: every app follows the system and keeps its state. `Theme::watch`, `Preset::watch`,
`cx.dark_mode()` and `Runtime::dark_mode_signal` are deleted.**

An app takes its colors once, while it is built, and that stays. When the appearance switches, the host builds
the tree again over the state of the old one:

```rust
let mut next = self.runtime.successor();  // was: Runtime::with_viewport(..)
builder(&mut next);
next.adopt_mounted_from(&self.runtime);
```

A builder that runs twice calls the same hooks in the same order. The first `use_state::<bool>` of a screen is
therefore the same signal both times, and `successor` hands it back with its value and its id. This holds for
stores, for the children of a keyed container by their key, and for a tab that is only opened later. What is
derived or selected is worked out again. What the new tree does not ask for is disposed, so nothing piles up.

| Question | Answer |
|---|---|
| Why not copy the values into a new arena? | A value can hold a `Signal` or a `Store`. In another arena its id would name something else, or nothing, and reading it panics. The same arena keeps every handle good |
| Why not make themes reactive? | Every component takes `Theme` by value. One reactive reader switched the rebuild off for the rest of the app (S10) |
| What ends? | Tasks, repeating timers, frame loops, store observers and what `cx.own` keeps, because the builder starts them again and a second copy would never stop. They end before the builder runs: a subscription that writes "over" when it is dropped would otherwise write it over the new one. A delayed store event and a one-shot timer still arrive |
| What does the new runtime know? | The lifecycle state and the launch reason, also when it is empty. This replaces `continue_lifecycle`. As first written it did not: it carried no launch reason, and nothing on the `request_rebuild` path. Both paths carry both now |
| And a saved snapshot? | `restore_state` in the builder does nothing at a switch: the state is there, and newer. `Router::restore_nav_state` has no such check yet; `Runtime::is_restyling` answers it (A17) |
| What of a running request? | It is cancelled, and its query says so (below). A load the builder starts is sent again. One started by a tap is not, and shows as inconclusive |
| `request_rebuild()`? | As before: the app asks to start over, so the runtime is empty |

**The rule it puts on apps:** a builder must not append to its own state. `items.update(|i| i.push(..))` while
building adds again at every switch. Setting a value is harmless, and so are the initial values of hooks.

`Runtime::set_appearance(Appearance)` is for an app where the user picks light or dark. It replaces the three
hand-written copies behind S9. The host's reports no longer count as a switch. `Runtime::host_viewport` is what the
host said last. Hosts compare with that one and change that one: iOS reports the keyboard and the text size on their
own, and through `viewport()` it would have written the app's choice back as the system's.

**The status bar goes with the app.** Android was told already (`push_bar_appearance`). iOS let UIKit answer, which goes with the
phone: a dark app on a light phone had dark text on its dark top edge. Both controllers now answer from `viewport().dark_mode`, unless the
app chose a style with `scion::system_ui`. `StatusBarContent::Default` means legible on the app, on both.

**Not fixed here: the largest text sizes.** The table is in `scion-ios/src/common.rs` (`content_size_category_to_font_scale`), not in the
type scale of `scion-ui`. It agrees with Apple's body sizes up to XXXL and then falls behind: 1.5, 1.7, 1.9, 2.15, 2.35, where 28, 33, 40, 47
and 53 points over 17 are 1.65, 1.94, 2.35, 2.76 and 3.12. A2-build has it. `scion verify` stops at 2.0, so no screen has been
looked at in such a size.

## Reading the viewport

`cx.viewport()` is read once. `patch.viewport()` in a `.reactive(..)` closure is tracked: the closure runs again
when the viewport changes, and stops being called when it stops reading it. `patch.set_padding` was missing
for the commonest use. No component of the framework needs it after the composer fix, so its only users today
are its tests and the apps that ask for it.

## Async state

An operation ends in one of six ways. `Result<T, Failure>` is all six, and `Ok` cannot be written without a
value to show for it:

| Outcome | In code | Example |
|---|---|---|
| passed | `Ok(value)` | the list came |
| failed | `Failure::Failed` | the server said no |
| unsupported | `Failure::Unsupported` | no camera on this device |
| not executed | `Failure::NotExecuted` | cancelled before it was sent |
| blocked | `Failure::Blocked` | sign in first |
| inconclusive | `Failure::Inconclusive` | no answer in time; it may have taken effect |

**An inconclusive outcome is never retried by the framework on its own, anywhere.** The operation may have happened. This is a policy and not a
detail of `load_with_retry`: whatever retries asks `Failure::may_retry`, which says yes to `Failed` and to nothing else.

Any printable error becomes `Failed`, so existing fetchers need no change, and one that knows better says so. An
error that means "no answer" is printable too, and `?` would call it failed: `.map_err(Failure::inconclusive)?` keeps it
apart. A type that is not `Display`, such as the plugin bridge's `NativeFailure`, can have its own `From`.

Every request of a `Query` has a number, a deadline and an owner:

- **Stale answers.** A new request takes the next number and wakes the old task, which sees it is over and drops
  its future. That also closes the connection. An answer with an old number is ignored.
- **Waiting for ever.** Each attempt has 60 s (`load_within` sets another). A dropped task reports itself. Even a
  bare `begin_load()` ends. A state that fetches therefore always has a timer or a task behind it.
- **Failure is kept.** `query.failure()` has the reason, also when `Ready` shows an older value.
- **From a handler.** `reload` and `cancel` work without `cx`.
- **Retry.** Only `Failed` is tried again. An inconclusive request may have taken effect, and the owner's ruling is
  that such a transaction is never sent again by itself.

`QueryState` is unchanged, so every `match` in apps and templates still compiles.

**Optimistic updates.** `query.change(apply, send)` shows the change, sends it, and takes it back unless the
server confirms. There is one change at a time, because rolling back the first of two would also undo the
second. A load cannot drop a change that is out.

The same shape fits an AI stream: a number per turn, a deadline that restarts with each token, and a guard that
reports when it is dropped. `Failure` is in `scion-core` for that reason.

## Added, and why

| Addition | Without it |
|---|---|
| `Runtime::successor`, `needs_restyle` | S7, S8 |
| `Runtime::set_appearance`, `Appearance` | S9, in three apps |
| `NodePatch::viewport`, `set_padding` | S12 |
| `Runtime::is_restyling` | `Router::restore_nav_state` in a builder undoes the route at a switch |
| `UiNode::{is_secret, shown_text}` | A shown password in every dump |
| `Failure` | An inconclusive payment reads as a failed one |
| `Query::{failure, reload, cancel, load_within}`, `QUERY_DEADLINE_MS` | S1 to S5 |
| `Query::change` | The directive asks for it, and each app would write its own rollback. **No app uses it yet** |
| `TextStyle::max_scale` | S13. It was called `capped`, which did not say what the number is |

`max_scale` refuses anything outside 1 to 4. That range has every multiplier the two systems use and no font
size. It panics in a debug build. In a release build it leaves the style's own limit in place.

## Declined, and why

| Asked for | Why not |
|---|---|
| Transactions over several signals | A signal's value need not be `Clone`, so there is nothing to roll back to. One flush already hides half-done writes. State that changes together belongs in one store, whose reducer is the transaction |
| A dependency container | A service is an argument of the builder. Both labs do this and test with their own store. A container moves a compile error to run time |
| Query keys and a shared cache | A query made at the root and passed down is shared. Keys would add global strings and an eviction policy, and no app here has the need |
| Pagination | An app-level pattern over `Query<Vec<T>>` and the list's end-reached callback |
| Cleanup in `use_effect` | `cx.own`, in the lifecycle work, ends a subscription with its screen |
| Signal values in DevTools | The text a user types into a password field is a plain `Signal<String>`. A node can be marked now, a signal cannot. Showing values comes after that, or it leaks what S6 closed |
| Keeping running requests across a rebuild | The task, its timers and its scope would all have to move. An honest "inconclusive" is enough, and before this the whole state was lost |

## DevTools

Stores made with `create_debug_store` show state and history. A node lists the ids of the signals it read.

**What is secret is hidden where a snapshot is made,** so each outlet gets it hidden: DevTools, `scion mcp`, the web bridge, the wasm guest. The
rules are in `scion_core::secrets`.

| Hidden | How it is known |
|---|---|
| A value in a store's state or event | Its name (`password`, `access_token`, `pin`, `Cookie`), the variant or struct it is in (`PasswordChanged(..)`, `TokenArrived { raw }`), or its shape (a bearer token, a private key). Header values, the query of an address and a body in bytes too. These are A18's rules for `scion mcp`, with two holes closed: the character `'"'` made the scan lose its place, and a struct variant was not looked into |
| The text of a password field | `UiNode::is_secret`, set the first time the field masks its text and **not cleared by the eye button**. `UiNode::shown_text` is what a tool may print |
| The same text in the op stream and in the record of a dropped frame | From the ops themselves, since a guest's nodes are in another arena. Each keystroke was in there, also while the field showed dots |

A name can mislead the first row. `Redacted` cannot be misled, and stays the way to hold a secret. A field that has never masked its
text is not a password to anyone.

## Tests, and what each one fails on

| Test | Fails without |
|---|---|
| `restyle_tests.rs`: `a_switch_keeps_the_route_the_drafts_and_the_stores` | S8; also counts signals over five switches |
| … `a_screen_that_was_not_open_…`, `what_the_new_tree_does_not_ask_for_…`, `what_the_builder_starts_…`, `a_store_still_hears_…` | the four promises of `successor` |
| … `an_app_with_its_own_appearance_…` | S9 |
| … `what_a_screen_owns_after_a_switch_…` | the new container of a kept scope: `cx.own` compares with it |
| … `a_subscription_ends_before_…`, `an_observer_the_builder_adds_…`, `a_switch_does_not_bring_an_old_snapshot_back` | the answers in the table above |
| … `a_kept_screen_still_takes_its_timers_…` | A7's registrations in a kept scope |
| … `a_tab_that_waits_ends_…` | a waiting tab whose own screens nobody ended |
| … `a_closure_that_reads_the_viewport_…` | S12 |
| `query_tests.rs`: `the_answer_to_an_older_request_…`, `the_same_holds_for_loads_from_a_build` | S1 |
| … `a_query_does_not_wait_…`, `a_task_dropped_under_another_runtime_…` | S2 |
| … `a_request_nobody_answers_…`, `a_load_that_is_only_announced_…` | S3 |
| … `a_failed_refresh_…` | S4 |
| … `an_answer_leaves_no_timer_behind` | S14 |
| … `an_outcome_nobody_knows_…`, `only_a_clear_no_is_asked_again` | `Failure::inconclusive`, and a retry that sent an unanswered request twice |
| `inspect.rs`: `a_password_is_in_no_dump` | S6 |
| … `a_password_the_user_looks_at_…`; `p2_components.rs`: `a_stock_password_field_…` | the mark that outlives the mask |
| `frame.rs`: `a_dropped_frame_does_not_repeat_…` | passwords in the ops |
| `store_tests.rs`: `a_snapshot_and_the_history_…` | masking where the snapshot is made |
| `ios_common_tests.rs`: `the_status_bar_goes_…` | the status bar. It reads the source |
| `abi_tests.rs`: `a_page_turns_dark_when_the_browser_does_…` | S7 and S8 |
| `p2_components.rs`: `the_open_screen_and_what_is_typed_in_it_…` | S8, through `RouterHost` |
| `composer.rs`: `composer_dock_stays_right_above_a_keyboard_…` | the stale padding, and the double one |
| `typography.rs`: `a_size_in_points_is_refused_…` | S13 |

Seen failing first, on the code before the fix: the tests of the password mark, the ops, the store snapshot and the status bar, and
`what_a_screen_owns_after_a_switch_…` with `put_in` left out for a kept scope (`[1, 1, 1]` for `[1, 1, 0]`).

## Patches for files this work did not own

Both are applied in the commit that brings this file. They are kept as what was reviewed, made against `9046d75`.

- [`patches/hosts.patch`](patches/hosts.patch): the two phone hosts call `successor()`, `needs_restyle()` and
  `host_viewport()`. `continue_lifecycle` and `watches_dark_mode` go.
- [`patches/apps.patch`](patches/apps.patch): Finance, Travel and the gallery call `set_appearance`, and Finance calls
  `max_scale`. With its last caller gone, so is `capped`.
