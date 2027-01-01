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
- On iOS the scene has no state while the app is built from it, so that a state it cannot be built from is not tried again. **This was wrong**, see
  part two: iOS writes it down only when the app is up.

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

# Part two: twenty points of an independent reader

31 December 2026. The reader proved three critical points and eleven major ones against part one, and was right in every one that was looked at.
Each has a test that failed before. What the first part says above about a value's place, about secrets and about iOS "while it is built" was not
true as it stood; this is.

| Point | Now |
|---|---|
| 1. A passcode is written down after a switch to dark | A signal is a secret from the moment its field is, for life: after the field closed, in a tab that waits, in a tree that is built again. 1,500 random lives of an app with secrets in it |
| 2. One account's text is shown to the next | `signed_out()`, for the whole framework: the app starts over, and what the system still holds is nobody's |
| 3. A SQLite step deletes the rows that point to its table | The keys are off outside of the transaction, and a step that leaves a row pointing at nothing is taken back |
| 4. A value moves to another field, or to another row | The place is the line that made the signal. Rows of a loop have no name and do not come back |
| 5. A choice is a number | It is what was chosen |
| 6. Half a form comes back | A screen comes back whole or not at all, and `started_afresh` says so |
| 7. An old value over a stored one | `never_restores`, and both apps use it for their settings |
| 8. A card number cannot be kept out | `Field::private`, `.private()` on any box around a field, content types for the number and the security code |
| 9. Every route is written down | Not one that `from_route_id` refuses, nor one whose `comes_back` says no, nor what was opened from it |
| 10, 11. Too much ends the app, or loses everything | 200 KiB for everything, the largest first. A debug build says what went, and `left_out` tells the app |
| 12. A crash just after the start repeats | A state is used by one start. The framework notes which one, on both platforms, until the app has left the screen again |
| 13. A new tab shows another tab's screen | A tab is found by its first screen |
| 14, 15, 16. The queue loses a correction, asks about one's own change, shows an old value | `settle` takes what was sent; a decision counts for the later changes it covers; a repeated answer changes nothing |
| 17, 18. Two handles, and an upgrade that panics | `StorageFault::ChangedElsewhere`; the example of an upgrade answers `None` |
| 19. A result that nobody waits for | The screen does not come back; its caller does |
| 20. Changes that wait at a sign-out | The guide: a document for each account |

**Found on the way.** The order test of the queue has sixteen events now, five deep, and found one more: a conflict that the app's own rule
settles left the next change to meet its own predecessor. Calendars copied the chosen day into a signal of their own and saved that one. A
start that moves by itself, such as today, refused every form after midnight: `restores_over`. A document with numbers of many digits was read
back one bit off and taken for somebody else's by the new check: Travel's own tests said so.

**What only the Simulator showed**, iPhone 17 Pro, iOS 26.3, with a build of Finance that notes what iOS asks for and can end itself:

- iOS shows an app that leaves the screen dark and light again, for its pictures, **on every trip to the background**. The app was built twice for
  each, and came back without focus and keyboard. It keeps its look now while it is away, and looks again when it is back. What this costs: when
  the appearance changes meanwhile, the picture in the app switcher is the old one until the app is opened.
- Each of these builds installed the gate again and dropped what was open over it, so a sign-up began anew after a look at another app.
- An app that ended itself while it was built was given the same state again, and ended again.
- After a crash iOS stopped handing out the state, which was on the disk, until the Simulator was started again. Who tests there should know.

## What ran, part two

| Tier | What | State |
|---|---|---|
| headless | The whole workspace without the CLI: 2,252 tests; 11 are left out by name | passed |
| headless | Finance ended after each of 24 steps, Travel after each of 13; a form over midnight; a passcode in another tab when the phone goes dark | passed |
| headless | The queue in every order of up to five of sixteen events | passed |
| compiled | Clippy of the workspace, of the iOS host for the Simulator and of the Android host, with their base features | passed |
| simulator, iPhone 17 Pro, iOS 26.3 | A passcode typed in the sign-up and the app left: the e-mail address and the open screens are in what iOS keeps, the passcode is not | passed |
| simulator | Another app and back in the middle of the sign-up: the same screen, the text, the cursor in its field, and no second build of the app. The keys were not on the screen; Apple's Contacts did the same there | passed |
| simulator | The phone goes dark while the app is away: one build when it is back, dark, the text is there | passed |
| simulator | The app ends itself three seconds after it came back: the next start is a fresh one | passed |
| simulator | It ends itself while it is built: the next start is given the same state, does not use it, and is up | failed, corrected, then passed |
| simulator | The native tab bar and its third tab, after the system ended the app | passed |
| simulator | Finance as it ships | not executed: the app of these runs was put together by hand from the root of the repository, so nothing of its `scion.toml` was in it: another name, no Face ID |
| headless | One planted fault for each correction, 34 | 32 found, 2 not found; the tests corrected, then those 2 found as well |
| | The lints of the hosts with each optional feature and for an iPhone, the tests of the CLI | not executed |
| emulator, phone | Anything of part two | not executed |

**Two tests that showed nothing.** The 1,500 random lives made all their secrets on one line. That is a loop, a loop is never written down, and so
the test passed whatever became of the secrets. The planted fault said so: a tree that is built again and forgets its secrets was not found. With
a line for each it is found. What the lives show is this and no more: **a field that the framework holds to be secret is not written down**. A
second reading found two ways in which a field that the app had marked is not held to be one, see below. A private field that is filled before it
is shown had no test.
`scripts/restoration-point-android.sh` said "as it was" when the screen could not be read after the start: the dump fails with exit 0 and the one
from before was read again. Shown with a stand-in for `adb`, and corrected; on an emulator it has not run.

# Part three: a second reading

**State, on `3aadaa7a`, headless on a Mac.** Passed: the checks of the reading for the nine critical and six major points, apart from C7, which no check
without a device can show, and from the three checks named below; the restoration of both apps, ended and switched to dark after every step; 945
tests in all; the lints of the hosts for iOS and for Android. No screen of the two apps empties itself in the dark.

**What the full tests of both apps showed afterwards.** Four made saving fail with a folder where the `.part` file goes, which has a name of its own
for each write now; they make the folder of the app read-only instead. One compared an app that had been opened again with the one before, and had
always read the same store twice, because a signal of the one was a signal of the other. That was C5. It compares two now.

1 January 2027. Another reader, who knew neither text, found nine critical points and proved eight. **Part two was not ready.** The worst: after a
switch to dark the digits of a PIN stood in clear in the field for the recipient, when the form had one field more by then; and a tax number in a
box marked `.private()` was written to the disk, because the field was built after the box was marked. `runtime.rs` had promised that a box marks
each field in it. The reader's own random lives, with thirteen kinds of secret field, wrote no secret down apart from that, and a control showed
that they can: the same signals from the same lines, unmarked, were all there.

The lesson under most of it is one: the framework guessed where a value belongs. **It comes back only where that is certain now**: the same line of
the app, as many of that line as before, the same one of them, and the same start. Everywhere else the screen starts afresh, `started_afresh` says
so, and a debug build says which screen and why.

**Cost.** Not measured yet. What will be measured is the repair of C1 to C9 and M1 to M6 as a whole, at two sizes, 2,000 and 8,000 rows, against
the commit it was branched from: how the growth changed. Which part of the repair did it is not measured. (The reader had named a search through
all children for each new one, `scope/hooks.rs:96` as it was. It is gone, and a list does not compare each of its keys with every other one where
they are numbers or text.)

**A third search that walks everything, and it is this work's own.** `signal.rs:389` at `63af52ea`, found by whoever measures. When one line makes
several signals, each new one looked through all signals of its screen for one that was given something. Part two brought it in. It was not the
search of `hooks.rs` in another dress. *Found by reading, corrected, cost not measured.*

**Three more places that go through everything for each row.** Found by reading. Each is older than this work. The first two are corrected in one commit
with `signal.rs:389`, the third is not; cost not measured.

| Place at `3aadaa7a` | For each row | In |
|---|---|---|
| `scion-core/src/runtime.rs:2033`, `emit_mount_ops` | a view that is mounted looks for its place among all its siblings | every build |
| `scion-core/src/focus.rs:46`, `register` | a field looks whether it is in the order of the focus already | every build |
| `scion-core/src/hot/mod.rs:213`, `forget` | goes through all signals of the app when the app goes dark | **debug builds only**: it costs a developer and the checks, and no user |

**The pattern.** With the search in `hooks.rs`, the keys in `keyed.rs` and `signal.rs:389` these are six of one kind: *for each, look at all the others*. That is
where the cost of this framework lives, and where to look for the next one.

**C6, a sign-out in a process without a screen.** Can an app reach `signed_out()` without `Person` ever having been installed? **Yes.** `Person`
was installed in two places, and both ran only when a screen was built. A push or a background task starts the process without one, its handler
finds the session ended, and the next start was given the last person's drafts. The function that an app gets, from `scion` and from its prelude,
is the platform's now and brings `Person` along, in every process and however it was started. The half in the core, which knows no platform, names
what it could not do. The test starts a process for each part of the story and installs nothing. Against the reader's check two things are
changed, the function that is called and the folder of the `Person`; its assertion, `given.is_none()`, is untouched.

The reader's own C6 check describes a process that never installs `Person`, so any change to it would make it test something else. It calls the
core's half with a `Person` in a folder of its own, which no app can have. It is no part of the suite; it lies with the reading, with the reason.
The hosts install `Person` at their start as well, which another workstream adds: that is for whoever calls the core's half.

**What is left of the last person after a sign-out.** Three leaks of one shape, and no one of the corrections closes another.

| What | Where | State |
|---|---|---|
| The screens, in a process without a screen (C6) | both | corrected, headless |
| The pictures that were loaded, in an app with a screen, and the cookies (C7) | iOS | corrected; *compiled for iOS; not executed on a device, the reason being the swap* |
| The same pictures | Android | **open**: written, and comes with the runner that is built from it. It keeps no cookies |
| The pictures, in a process without a screen | iOS | **open** |
| The same | Android | **open** |

**Three checks of the reading that ask for what cannot be.** They are not in the suite; they lie with the reading, each with its reason.

| Check | It asks for | What happens |
|---|---|---|
| `p1` (C6) | the core's half, with a `Person` nobody installed, makes the mark worthless | see C6 above |
| `q1` (C9) | the server has 99, nobody is asked, and the queue sends **once** | 99, and nobody is asked. **Two** sends: the reader's own proposal, which was followed, is to send again what had been sent, and then the correction on top |
| `q1c` (C9) | the payments add up to 25 | 20 had been paid before the user made it 25, so the server can no longer have that sum. 20 is paid once, and the correction waits for the user as `Held::Made`, which carries both: "20 was paid. Your change to 25 was not made." |

