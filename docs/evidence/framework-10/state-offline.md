# State that survives, data that arrives

31 December 2026, workstream state-offline. The guide is [STATE.md](../../STATE.md). The audits of
[state](../framework-09/state/audit.md), [lifecycle](../framework-09/lifecycle/audit.md) and
[infrastructure](../framework-09/infrastructure/audit.md) stand; this record says what was still missing.

## What an app could not do

| Missing | In | Now |
|---|---|---|
| Come back after the system ended it: route, form, sheet, scroll. The parts were there and nothing called them | both apps | by default |
| Change the shape of a saved document. Every older save was set aside | every app with a second version | `SaveFile::upgrade` |
| Migrate SQLite so that a killed process does no harm: a step and its number were two writes, and `sdk::sqlite` had no steps | every app with a database | `migrate` |
| Know that no order of faults loses a change | the queue | every order of five events |

Found to be there and good, and left alone: queries with six outcomes, stale values that stay, cancel with the screen, optimistic change; a
request without an answer is never sent again, also through `?`; the queue itself; `Client`.

## How a screen comes back

- The host asks for the state as the app leaves the screen and gives it back before the app is built. **iOS** keeps it with the scene's
  session, **Android** in the activity's bundle. Both drop it when the user closes the app, so there is no rule of ours for how old is too old.
- **What is saved is what the user put into a control**, never what the app computed. The other rule was tried on paper, every `use_state` of a
  simple type: it would have written down the passcode of Finance, whose keypad is not a password field, and brought back old figures over new ones.
- A value is found by the hook that made it, and by which hooks ran before it. It is given back when its control is made. The first version did it
  after the screen was built; a calendar computes its month from the day that is chosen, and stood at the wrong one.
- It is not given back to another build of the app, nor where the screen starts from another value now.
- A screen in another tab or behind the lock finds its state when it is built, also after the app was ended once more before that.
- On iOS the scene has no state while the app is built from it, so that a state it cannot be built from is not tried again.

**Secrets.** Left out are masked fields, those that ask for a password or a code, and those marked `.private()`, also after the field is closed.
On the way a leak was found: the boxes for a passcode mask nothing, so DevTools and `scion mcp` showed the digits. They do not any more.

## The API

Gone: `Runtime::set_snapshot_sink`, `KvStore::{save_snapshot, load_snapshot}`, `StorageError::Snapshot`, `Router::{nav_state, restore_nav_state}`.
New: `UiContext::{restores, restores_as, persist_store}`, `NodeBuilder::private`, `Restore`, `SaveFile::upgrade`, `sdk::sqlite::Database::migrate`.
`Runtime::snapshot_state` takes a function for the scroll offsets.

## What ran

| Tier | What | State |
|---|---|---|
| headless | Finance ended after each of 24 steps, Travel after each of 9, each step in the app that was brought back after the one before. Every visible text, switch and choice compared | passed |
| headless | Behind the lock: a half-filled form waits over two ends of the process, and no digit of the passcode is in what was saved | passed |
| headless | The queue in every order of up to five events: an edit, an answer, a lost answer, killed before saving, offline, killed, another writer, a refresh asked for and answered late | passed |
| headless | Documents and databases of every earlier version; a process that ended after the first write | passed |
| simulator, iPhone 17 Pro, iOS 26.3 | Finance: home, `simctl terminate`, open again, at 20 points of a workflow: tabs, a scrolled list, the filter form with chips, a period and texts, the filtered list, a form with a wrong amount, a switch and a note, the saved transaction, an open sheet, goals, a goal in one tab with a sheet left open in another. A new process each time; the controls and texts of the accessibility tree compared, without passing messages, focus and keyboard | passed |
| simulator | Closed by the user in the app switcher: it opens on its first screen, with its data | passed |
| simulator | The sign-up of a first launch, typed over the gate | failed, corrected in the router, then passed |
| simulator | A passcode typed and the app left: what iOS keeps has the route and the address from the step before, and no digit | passed |
| compiled, JVM | Android: the bundle, the bridge, the runner | passed |
| emulator | Android: twenty points, with `scripts/restoration-point-android.sh` | not executed: no emulator is installed |
| phone | Anything | not executed |

**Planted faults.** Each was put into the source, and a test failed: a secret field saved; a secret that is one only while its field is open; a code in
boxes taken for text; a value given to a place with another start; screens given to another build; state dropped that nobody had asked for yet; a
sign-up over any gate; an old refresh taken; a later change sent before an earlier one; a document and its version in two writes. The old refresh
was not found at first: the test looked at the end, when the next refresh had repaired it. It looks after each step now.

**What only the Simulator showed.** A first launch signs up over a closed gate, and those screens are on the gate's own stack, which nobody saved.
The headless walk began behind it. They are saved now, and come back only over a gate with the same first screen.

**Seen, and older than this work.** Finance's "Move to" sheet is in the page that scrolls, so only its title is on the screen. A fresh one is the same picture to the byte.

## Left, in order of value

1. The twenty points on Android. The script is there; an emulator is not.
2. A state that crashes the app while it is built: the scene has none meanwhile, so the next start is a fresh one. *Not executed.*
3. An app window on a Mac (Catalyst): not looked at. The same code runs there.
4. A cache of server answers on the disk with a limit for age and size, and lists by page. Neither reference app has a server, so nothing would prove it.
5. Lifecycle: audio interruption, thermal state and a changed permission as events.
6. Transfers: progress, multipart, a download to a file, resume; certificate pinning as a declaration. Reconnecting streams wait without a random part.
7. DevTools: signals by name, and who wrote last. The place of a hook is known now and could be the name.

**Declined.** A driver for the queue: the loop is five lines, and what an answer means is the app's. The ledger of purchases was read and not moved
down: "given once, written down, then finished" is about money. What is general in it, one document in one write, the queue does already.
