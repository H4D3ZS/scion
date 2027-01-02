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
| headless | The queue in every order of up to five events, as it was on 31 December ([since then](#a-claim-that-nothing-held-any-more)): an edit, an answer, a lost answer, killed before saving, offline, killed, another writer, a refresh asked for and answered late | passed |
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

**Cost: a list built the plain way became faster than before this work, and one built with `cx.keyed` slower to leave and to go dark.** Measured by
another workstream in release on an Apple M1, three rounds of two pairs; each figure is the median of the three, in milliseconds. Before is `3aadaa7a` (the
code of `63af52ea`), the repair of C1 to C9 and M1 to M6 as a whole is `f611ce2c`, and with the three corrections after it `46fed30a`.

| | 1,000 rows: before | repair | now | 8,000 rows: before | repair | now |
|---|---|---|---|---|---|---|
| Build, a plain loop | 1.56 | 3.21 | **1.19** | 64.8 | 156 | **27.8** |
| Go dark, a plain loop | 1.79 | 3.65 | **1.61** | 85.1 | 160 | **30.9** |
| Leave, a plain loop | 0.10 | 0.18 | 0.18 | 0.39 | 1.32 | 1.31 |
| Build, `cx.keyed` | 1.56 | 1.70 | 1.71 | 49.7 | 32.7 | **32.7** |
| Go dark, `cx.keyed` | 2.50 | 3.96 | **3.98** | 113 | 134 | **134** |
| Leave, `cx.keyed` | 6.32 | 7.24 | **7.48** | 8.42 | 13.1 | **13.4** |
| First frame, `cx.keyed` | 5.27 | 5.25 | 4.66 | 104 | 104 | **63.7** |

- The plain loop costs less than half at 4,000 rows and more, and at 1,000 rows a quarter less to build and a tenth less to go dark. The search in
  `signal.rs` and the two others cost more the more rows there were. They are older than the repair, or came with part two.
- **The loss with `cx.keyed` is larger in share the fewer rows there are**: going dark takes 59 % longer at 1,000 rows, which is 1.5 ms, and 19 % at 8,000,
  which is 21 ms.
- A `VirtualList` costs next to nothing before and after.
- Most of the first-frame gain is the search in `focus.rs`, and the smaller part the mounting in `runtime.rs`. That is a conclusion from two shapes of row, not a
  measurement of each place: at 8,000 rows with a text field the first frame went from 104 to 64 ms, and with text only, which takes no focus, from
  89 to 79.
- The before was measured in the first pair only, so now is compared with it over two sessions. What both pairs measured, `f611ce2c`, was the same within
  2 % with `cx.keyed` and up to 9 % slower in the second with a plain loop.
  Both claims survive that: 64.8 to 27.8 is far outside of 9 %, and 113 to 134 is about nine times the 2 % of its own series. At 1,000 rows the two
  pairs agreed within 1 % for a plain loop; its gain in going dark there, a tenth, is small all the same, and one of the three rounds did not show it.
- One of the three rounds of the plain loop now was slower as a whole: 41.2 and 44.4 at 8,000 rows. The median leaves it out.
- Which part of the repair cost what is not measured. What came after `46fed30a` is not measured either; that it changes the work
  only above the 200 KiB is a reading. A smaller form of what is saved will need a measurement of its own, of the size and of going dark.
- A debug build is no judge of this: there going dark got *faster* with `cx.keyed`.

One debug round of this workstream's own, `cx.keyed`, on `f611ce2c`, with no matching before: 2,000 rows build 48 ms, dark 76 ms; 8,000 rows build 556 ms,
dark 895 ms; 200 screens of 5 kB, leave 230 ms. *A debug build shows going dark as faster with `cx.keyed`, so these figures are no measure of it.*

**What is kept grew too, by 29 %.** 1,000 typed rows with `cx.keyed`, measured: 112 kB before, **145 kB** after. There is room for 204,800 bytes.

| | before | after |
|---|---|---|
| Bytes for one row of about ten typed characters, measured | 112 | **145** |
| Rows that fit, worked out from that | about 1,828 | **about 1,412** |

Where the growth is, worked out from the format and not measured, 32 of the 33 bytes of a row: 21 are the place of the list, which is written again in
each row and is a number of 20 digits now, where it was one digit; 7 say whether anybody would miss the value; 2 are an empty count of the lists in
the row; 1 says that there is a text. Two thirds of it is one number, the same in every row. Written once for each list it costs nothing. *Not done yet.*

**What happens above that.** Nothing is cut off in the middle. The largest store, screen or list is left out as a whole, then the next, until the rest
fits. The next process has the names in `left_out()`, `started_afresh()` is true, and a debug build prints a line. Read in `restore.rs`, `fit`.
- *At `859e8f4e`*, without a router the list was left out and the fields beside it returned: half a form.
- **The rule now: everything somebody typed on a screen comes back together or not at all, and the app is told. What nobody would miss may be left
  out alone.** It goes first, where that is enough. The mark that is already in each value carries it. *Passed*, `so3-14`.
- **No app in this repository asks.** No host, lab or example calls `left_out()` or `started_afresh()`, so a person there is not told.
- A test at the edge, with and without a router: the last number of typed rows that fits comes back whole, and with one more nothing of that screen
  does. *Passed*, `so3-14`: 1,408 rows, which is what was worked out from the bytes (1,412) less the names around them.

**A screen that came back empty and denied it.** Three ways, each where `cx.started_afresh()` answers `false` though something typed is gone.

| What happens | In what is public, `86a08218` | In this work |
|---|---|---|
| The app is updated, and a form was half filled in | **yes, at once**: nothing of another build is read, and no screen is told. The guide there says that it is told | corrected with M2, `ddc57c0c` |
| The same, the form is in a tab nobody opens, and the process ends once more | yes, as above | still so at `7f34d219`: what was lost was not written down again. Corrected after it |
| No screen can be kept, because their names alone take more than half of the 200 KiB | the state does not get that far, `fit` runs for ever there | still so at `7f34d219`: only the root was marked, and a screen does not look past itself. Corrected after it. Found by the workstream of the two labs, by reading |

**The published code was run, and not only read.** `so3-pub`, a plain checkout of `86a08218` with one test file beside it, headless on a Mac:

| Test | Result there |
|---|---|
| Control: a half-filled screen, the same build | passed, the text comes back |
| `an_update_of_the_app_is_told`, as it is in this work | failed: `assertion failed: rt.started_afresh()`. The line before it, that the field is empty, held |
| The same with a screen as a router makes it | failed: `the form is empty and says no` |
| Control: 300 screens with short names | passed |
| 300 screens whose names alone are more than 200 KiB | had not ended after 20 seconds |

The job itself says "passed" when the test file was built; the five results are read from their own exit codes. The controls are what keeps the red ones from
meaning something else. Still only read: that *one* huge id of a route is enough, and what a phone does with an app that hangs there. The second is
for the next run on a device. The guide says this since `184411d2`.

**All three are shown by a test**, without a phone: `an_update_of_the_app_is_told` in `so3-14`, `a_screen_of_another_build_says_it_after_a_second_end_too` in `so3-16`, and
`each_screen_says_it_when_no_screen_could_be_kept` in `so3-19`. In the last a screen that held nothing says nothing.

The correction of the last two keeps a number for the name of each lost screen, at most 1,000, and writes it down again until the screen was opened.

**Silent uses of a handle from another runtime**, in core, `scion-ui`, the router, `scion-layout` and both apps, 1,085 tests passed: **on purpose, 2 tests with 5 uses**
(`an_id_is_good_in_its_own_arena_only` and `a_callback_that_comes_after_the_sign_out_writes_nothing`); **tests that were empty because of one, 0**. Counted
by writing down each use under the name of its test. It sees signals and stores. Ids of views have no such mark; for those there is the reading of 22 tests.

**Three limits of that rule.** It is not complete.
1. The mark cannot tell what a person wrote from what the app wrote. A list that the app fetched into a signal that is restored counts as typed. **It
   errs on the safe side**: too much goes together, never too little.
2. An app cannot mark anything as not missed. `restores_if_it_fits` is hidden, so only the components of the framework do.
3. **A store has no mark at all.** A draft in a store can be left out while the form beside it stays. This is the next hole in the rule.

**Three defects found while this was answered.** By reading.

| What | What happens | State |
|---|---|---|
| `fit` runs for ever | A screen that is left out keeps its name and was left out again. It needs more than 200 KiB of names, such as one huge id of a route. The app hangs as it leaves the screen, the system ends it, and everything is lost | corrected, `so3-14`. **The test proves its own failure**: the job puts the old line back and asks that the test has *not* ended after 20 seconds |
| `left_out()` is empty after the switch to dark | `hand_over` did not take it along, so a line that is built from it disappears | corrected, `so3-14` |
| A start after a crash is silent | The state is used once, on purpose. Neither call says that there was one | `last_start_did_not_leave`, see below. The rule is tested, no phone has shown it |

**`last_start_did_not_leave`** says that the last start came back and did not leave in the normal way. It does not say that it crashed. The file that keeps a
state from being used twice answers it, with a line more once the app is no longer in front. *Passed without a phone*, `so3-21`, with the lints for both phones.
- The first thought, to take the absence of a saved state for it, was wrong: Android saves none of an activity that finishes, so Back on the first screen
  would have been told as such an end. The word is written at `onPause` and `sceneWillResignActive`, before the user can close the app.
- The file cannot be removed there instead. It is what keeps Android from giving the same state to an app that crashes on it, again and again.
- **The rule for every line of this kind: a line that is missing is better than one that is false.** An app that leaves the front for a moment, returns
  and ends then says nothing.
- It is told once. A sign-out clears it, in the one list that everything else is on: `scion_platform::signed_out()`, `scion_core::signed_out()`, what
  `forgets` has put there, and in it `SCREENS_OF_THE_SYSTEM`, which is `Person::another`. The four parts of push are on the same list
  (`sdk/push.rs:754-757`). Whoever has a further thing to forget adds one line of `forgets`.
- **Finding: a sign-out that cannot finish must say which part it could not clear.** The first draft of this clearing did not: on a full disk the sign-out
  looked complete, and the next person could be told how the app of the last one ended. Both go in one write now, and where that fails `left` says it.
- *Read from the code, not executed*, and for the next run on a device, by name: an app that is swiped away from the app switcher of an iPhone,
  and an activity that finishes on Android. Neither may be told.

**Two loops without an end, both in `fit`, with one cause.** The first is in the table. The second came with the correction of the first, and a planted fault showed it: the
outer loop trusted that each pass leaves something out, and nothing made sure of that. Each pass leaves out at least one thing now. *Passed*, `so3-19`.

**Three planted faults that no test found**, in `so3-11`: a start that changed in the dark, a list known by its number and not by its line, and a choice known
by its value. Each has a test now, which passes on the correct code (`so3-19`). In `so3-17` each found its own fault, and no other test did.
The 25 that were found stand for `7f34d219`. Two of them are planted again on what comes after it, because the code they change is another one there, together with
the ten without a good answer and two new ones: 14, and those stand for that commit only. The other 23 are not carried over to it.

**When the answers are final.** `left_out()` before the build. `started_afresh()` on a screen of a router, or in a child of `cx.keyed`, in the build that
stays: one that does not fit is thrown away and built again, and the second says so from its first line. Without a router only after the first flush,
because the root cannot be built twice: **there "ask while it is built" is a trap**, and a signal is to take its place. A part that is built later
answers for itself.

**Finding: our own recipe lost saved lists.** `saved-list.md` read with `.ok().flatten().unwrap_or_default()`. An update of an app gives the type one more required
field, the list cannot be read, the screen shows an empty one, and the next save writes that over the real list. That is an ordinary update, and it meets
somebody who did everything as we said. By reading, not run.
- The recipe, the guide and the changelog are corrected, and public since `51d053b2`. Its code compiles: 24 of 24 recipes of the guide ran as tests in `so3-14`.
- `KvStore` is to put a value it could not read aside before it writes over it, which protects an app that copied the recipe and only updates. At
  most one for each key, the write fails where the value cannot be put aside, and the guide says how to get at it. See [below](#after-it-was-public-1-and-2-january).
- There is no rule in `scion check`: a theme that is read with a default looks the same and is right, so it would raise false alarms.
- `benchmarks/agentic/tasks/todo-persist/reference` and five variants of `field-journal` carry the old line. Results were graded against them, so they
  stay as they are while they are a baseline, and have to be corrected before anybody takes them for an example.

**Open: going dark with `cx.keyed`.** It costs about 2.6 µs for each kept value of a row, by the estimate of who measured it: 19 % more than before the
repair at 8,000 rows, 59 % at 1,000. The three corrections changed nothing there. From 4,000 to
8,000 rows building grows 3.1 times and going dark 3.6 times, where twice would be the share of the rows: something still goes through many for each
row. Leaving the screen is the other place to look. **Answered since, and most of it was not what these numbers seemed to say**: see
[below](#what-going-dark-really-costs).

**What was decided with this.** A PIN in the wrong field, a secret on the disk and the data of one person with the next are faults of security; 20 ms at 8,000 rows
and 3 ms at 2,000 are a cost. The repair lands with the cost of `cx.keyed`. It was not to land with that of the plain loop, which is how most first
screens are written, until that was back to about what it had been. It is, and below it.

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
| The same pictures | Android | corrected with `fbf7f1ed`, with the runner that has it; *not executed on a device*. It keeps no cookies |
| The pictures, in a process without a screen | iOS | corrected, by what every start of a process does now; *not executed on a device* |
| The same | Android | corrected with `fbf7f1ed`; *not executed on a device* |

**Three checks of the reading that ask for what cannot be.** They are not in the suite; they lie with the reading, each with its reason.

| Check | It asks for | What happens |
|---|---|---|
| `p1` (C6) | the core's half, with a `Person` nobody installed, makes the mark worthless | see C6 above |
| `q1` (C9) | the server has 99, nobody is asked, and the queue sends **once** | 99, and nobody is asked. **Two** sends: the reader's own proposal, which was followed, is to send again what had been sent, and then the correction on top |
| `q1c` (C9) | the payments add up to 25 | 20 had been paid before the user made it 25, so the server can no longer have that sum. 20 is paid once, and the correction waits for the user as `Held::Made`, which carries both: "20 was paid. Your change to 25 was not made." |

**How the results were read.** The scripts of this workstream ended with `true`, so a job with red steps exited with 0: `so3-8` did, with two of three. A
check that cannot fail, in what runs the tests and not in them. A job now ends with every step or is red, its last line says which, and a planted
fault that is not found makes it red as well. Every earlier job was gone through again, step by step, in its log:

| Job | On | Steps | |
|---|---|---|---|
| `so-6`, `so-7` | part one | 21 and 5 | two 101 in each, corrected afterwards |
| `so-8` | part one | 5 | four 101: three of an import that was missing, corrected; the tests of the CLI with one red of 728, the generated documents, reported |
| `so-9` | part one | 4 | one 101: the command named a package that does not exist, so the recipes of the guide were *not executed*, reported as that |
| `so2-9` | part two | the first 11, then the disk was full | all 0; the planted faults did not run |
| `so2-11` | part two | 9 | all 0; its step of planted faults was 0 with 2 of 34 not found, which was said then |
| `so2-14` | part two | 3 | all 0 |
| `so3-3` | the repair | 2 | one 101, reported |
| `so3-4` | the repair | 4 | three 101, reported, with an exit of 0 |
| `so3-5b` | the repair, base before | 6 | all 0 |
| `so3-6` | `f611ce2c` | 8 | all 0; of the two apps only `--test restoration` |
| `so3-8` | `46fed30a` | 3 | two 101, reported, with an exit of 0 |
| `so3-9` | `859e8f4e` | 4 | one 101, and the job red: the lint of the workspace, one remark in `storage.rs`, so what is built after that crate was not judged. Three 0: both apps with all their tests, core and `scion-ui`, `scion-platform`; 1,077 passed, 7 ignored |
| `so3-10` | the narrowed rule | 6 | all red: the code did not compile, so nothing was judged |
| `so3-12` | the same, corrected | 10 | four red: the lint of the workspace at the tests of `scion-ui`, one test of `fit`, and two about the recipes, for a package name that does not exist; 1,123 passed, 1 failed, 8 ignored |
| `so3-14` | the same, corrected | 10 | one red, and no fault: the expectation was wrong, the behaviour was right, see above; the lint went through the whole workspace and is clean; 1,148 passed, 1 failed, 12 ignored |
| `so3-15` | `f03d0eda` and the corrected test | 2 | all 0: that file, 24 tests, and the lint of `scion-ui` with its tests |
| `so3-11` | `7f34d219` | 4 | one red, ended from outside because a planted fault made a test run for ever. Of 35 faults: 25 found by a test with a name, 3 not found, 3 red without the name of a test, 1 that hangs, 3 that did not run |
| `so3-16` | the lost screens | 2 of 6 | one red, and the job ended there: the expectation was wrong, see above. 314 passed, 1 failed, 1 ignored; no lint ran |
| `so3-pub` | `86a08218`, as it is public | 1, and five tests read one by one | two failed and one did not end, as the guide says since; both controls passed |
| `so3-18` | the lost screens | 1 of 7 | red: one remark of the lint on a type in a new test, and the job ended there, so no test ran |
| `so3-19` | the lost screens, the loop in `fit`, three new tests | 7 | all 0. The lint went through the whole workspace, for this Mac as the target; 1,140 passed, 0 failed, 7 ignored, and the tests of `scion-core` that run in two steps count twice |
| `so3-17` | `f74c7084` | 4 | `scion-platform` and both apps 0, 300 passed. 14 faults: 12 found by a test with a name, 2 red without one, so the job is red |
| `so3-20` | `f74c7084` and the corrected test | 3 | all 0: the two faults are found, each by the test that is about it |
| `so3-21` | `last_start_did_not_leave`, and three tests of overlays | 9 | one red, by a planted fault that one test did not find; the rest 0, with the lints of iOS, of Android and of the whole workspace |
| `so3-22` | `14a6c7fc` and the tests of overlays | 3 | all 0, and the planted fault is found by the three tests that are about it |
| `so3-23` | `aaf5057f` and what a component keeps for itself | 7 | all 0. Core, `scion-ui`, the router and both apps with all their tests; the lint went through the whole workspace, for this Mac as the target |

**A test that compared an app with itself.** "What the app holds survives a restart", in Travel, compares the store of the app that was opened again with
that of the one before. Every runtime counted its stores from the same number (C5), so both handles led to the same store, and the test was green for as
long as it existed. The defect hid its own test. Since C5 is corrected a handle belongs to one runtime, and a plain read through another ends the
test; that is how this one was found.

**Four tests that read a value and checked it nowhere.** In `second_reading_tests.rs`, which came in with `3c11fc59`: what a form of four fields holds after going dark and the end of the process,
a note after two ends, a note after an update of the app, and a country beside its city. The lint found them as unused variables. They are checked
now, and all four are right. **In one the expectation was wrong, and the behaviour was right**: the new
assertion asked for the PIN after the end of the process. The field is masked, so it must never reach the disk and has to be empty. The test asks for exactly that now. The first lint after the file came in was that of `so3-9`, which stopped at another crate before it, so they were green for
one round. A lint that stops early has judged nothing that comes after it.

**Checks that did not check, found while this was done.** None of them was a fault of what they were to check.

| What | How it showed |
|---|---|
| A test that compared an app with itself | C5 was corrected, and it went red |
| Four tests that read a value and checked it nowhere | the lint for unused variables |
| A filter that selects nothing, and is green: `--doc cookbook` for the recipes of the guide, which are not there | by reading, before it ran. The recipes are counted since, and the count found the wrong name of the package next |
| A lint that stops at the first crate with a remark | its log says where it stopped |
| The coordinator's: a comparison whose own wrapper wrote into the file it compared, and so was red for a guide that was right | another test of the same text was green in the same run |
| A search for "not found" in the log of a job whose lines come there only at its end, and the report that there was none. Three were there already | the job was ended, and its lines came |
| "It is only text, so no test ran", said of `docs/TESTING.md`. That is a claim about the checks and not about the text, and nobody had looked | somebody looked: `intelligence_tests.rs` reads that file. Run since: 44 of 44 passed |

One more of the coordinator's, about the queue and not about a check: two small jobs ran `cargo` outside of the build lock. They met nothing. But a
reservation for a job that never takes the lock blocks everybody until it lapses, and one did for six minutes after its job was done. Both take
the lock now. The first correction was worse than the fault: a limit of twelve minutes by the clock looked as if it protected the queue, and would have
dropped every job that waits behind a long one. Found by reading, not by running. A name is given up now when the lock has been free for two
minutes, because a job that is queued takes a free lock within seconds.
A probe for whether the lock is free must not be able to delete the lock: `lockf` without `-k` removes the file it tested, and two builds could then run side
by side while every job reports as usual. The probe has the `-k`; it was looked at, and nothing went wrong.

**A test that can panic while it cleans up hides itself, and its neighbours, when it fails.** Seen in `so3-17`: the job was red, the file had failed, and no test was named. The
reason was a reading first: a value that is dropped on the way out writes a signal, and panics a second time, which ends the process. The test stops that before it
asserts now, nothing else was changed, and in `so3-20` the same fault is found by its name.

**Found before it landed: the repair took what was typed when a list had another window.** Somebody types into a search field above a long list, scrolls, and turns the phone. Later it goes
dark, and the app is built again. The list has another number of rows in its window by then, which one line makes, and some of them were written by the
scrolling. The repair counted them as something a person had put there, was not certain any more whose they are, and the whole screen started afresh. Before the repair
the text stayed. Found by reading, when another workstream asked what three signals of a sheet do in here. What a component of the framework keeps for itself is marked as that
now and never counts as typed, and a list works out its rows again. *Passed*, `so3-23`: four kinds of list and seven components. With the mark taken away both tests fail by name, and
the text is gone beside a carousel, a password field, comments, a table and a list.

**A gap of its own: no test built an app again in the same process with another window.** The walks of both apps through the dark change the appearance and hold the window; `scion verify` changes
the window between runs, and not inside of one. Both apps walk through the dark with another height at each step now. *Passed*, and **these walks would not have seen the
fault**: they pass with the mark taken away as well, because no step types beside a list that is scrolled. The two tests above are what guards it. Another width, where a
page gets another shape on a tablet, is *not executed*.

**An overlay belongs to who opened it.** Another workstream puts sheets over the whole window, and the first thought is to hang them at the root of the tree. What is private, and
what goes with a screen, is found by the parents of a node, so that was tried for the length of one step, and taken out again (`runtime.rs` was the same file before and after):

| Test | With the overlay at the root |
|---|---|
| A field that is there from the start, in a sheet of a private box | `what was typed in a private box is on the disk` |
| The same field, built when the sheet opens | the same |
| A sheet, when its screen closes | `the sheet of the closed screen is still there` |
| The order of mounting, an overlay added late | passes, as it should |

The third passed there at first: nothing stood above the screens in the test, so their container was the root. It ends at its first failure, so a screen
that is refused and built again is *not executed* against that fault; on the correct code it passes.

**A cost of one file for the person's mark and the notes beside it.** On a full disk the note that a state was used cannot be taken back when the app leaves the screen: that is
a write, and was a deletion. Somebody whose disk is full and who leaves the same state again starts afresh once. Taken on purpose, because the mark and the
notes are written together so. The guide says it.

What of this is of use to everybody is in `docs/TESTING.md`, public since `3640c5ba`.

Looked for the same elsewhere: 113 tests of both apps, core, `scion-ui` and the router start more than one runtime, by a search of their text. No plain
read among them is of that kind, or `so3-9` would be red. Ids of views carry no such mark; 22 of the 113 use some, and none compares a view
with itself, by reading. A write through an old handle, and a read that may answer "nothing", are silent; they are counted above.

No result that was called green had a red step. What was too wide was a sentence: "the tests of both labs" for one file of each.

## After it was public, 1 and 2 January

The repair is public as fourteen commits that end with `860315bd`. Each of the twelve with code was green by itself, with the lints and tests of the landing
(`so3-h1` to `so3-h5`).

### What a sign-out takes along now

| What stayed for the next person | Commit | Held by | Not shown |
|---|---|---|---|
| What a sign-out without a screen could not clear | `c6362091` is the half of the core. **The half that calls it is push's and waits**, so nothing uses it yet | the tests of the core | a phone |
| The pictures that were loaded, on Android | `fbf7f1ed` | the runner's Java on a desktop JVM, three planted faults | a phone |
| Photos, videos and copies of documents from the camera and the pickers | `afb695e0` | eight tests with stand-ins, seven planted faults, one test that ties the names in the Java to the rule | **any line of the three iOS files: they are only compiled, and nobody has reviewed them** |
| A sound that plays, and a recording | `b146b75f` | three tests with a stand-in, four planted faults | that Rust ends the sounds on Android: a test reads that the method is there |
| Pictures that the plugin `image-editor` made | `2ecccfc8` | the rule: tests of Rust, headless. The Swift half ran on a Mac under Catalyst: of 40 calls that were to be stopped 3 were done first and left their file, as they should, 1 never began, and 36 were stopped while they ran and left none. The adapter of before was found to write elsewhere | the Java half is only compiled; a phone. `so3-37` ran on files that were not committed and printed no digest of them, so its log cannot prove that they are the ones of the commit |
| The events that wait in the offline queue of seven analytics plugins | "a sign-out empties the offline queue of an analytics plugin" | five tests, headless, the first of their own for that queue; eight planted faults | a phone. **Not covered:** a process that never makes the client, such as one that a push has started, and an event that is posted after the sign-out |

- **The iOS half was promised a review and did not get one.** Who was to give it was gone by then. Four questions for a reader are with the next reading. The one that
  matters most: a recording that ends with an error is deleted, and iOS can leave a usable video with one.
- **What a sign-out cannot know stays**: what was picked on iOS with an earlier version, pictures of `image-editor` that are there already, and whatever a plugin of somebody
  else writes elsewhere. The changelog and the guide say so.
- A handle that could stop a sound lies in the app that ends with the sign-out. So it was never a question of who should decide: nobody else could.
- Defects seen on the way that are not of this workstream: a camera that runs on after its screen was left (iOS, **nobody has it**).

### When the app is built again

The app is built again over its own state when the phone goes dark, for another text size, on a new day, in another region, and when a host asks for it. It is one path, and it is
not told why it runs. Three defects met there. All three were public. They came to light once tests were pointed at the rebuild; the crash was found by one that looked for a lost date.

| What happened | Public since | Shown broken | Shown mended |
|---|---|---|---|
| The draft beside a component was gone, if there was one more or one fewer of the component by then and it had been used | `b6869e88`, 1 January 06:44 | `06099db9` mends it. `so3-38` and `so3-45` in the dark; `so3-49` through four ways: 32 of 32 | `so3-45`, `so3-48`, `so3-49`: eleven components, four ways, both directions |
| **The app ended**, if its builder or an effect called `update()` on a restored value that nobody had changed | `b6869e88` | `c9ce7ba5` mends it. `so3-46`, seen once: Finance, open at midnight, a debug build. `so3-48` again with the code of before, and in a test of the core | `so3-48` |
| **A number became another one** in another region: "1.800" was 1.8 and is 1,800 | `87adfb37`, 1 January 03:17 | `695e6ac4` mends it. `so3-48` measured it; `so3-50` with the text kept as before | `so3-50`: five regions in the core, two in the app, in the running app and after a restart |

- **They share the moment and not the cause.** The draft went by the rule that counts the signals of a line. The crash came from one value that was held in two places. The number
  was kept as a text and read by other rules.
- **How far the crash reached is not known.** It takes an app that calls `update()` while it is built. A search of the text of the framework's own components found none that does; each
  of the two labs has one place. That a release build ends there follows from `panic = "abort"`. Nobody has watched it.
- **Why no test had seen it:** one walks Finance through the dark after every step and is green, because Finance counts up only on a new day.
- **Remains:** an app that reads a plain text as a number and does not say so has it as before. `Field::for_number` and `restores_number` are how it says so. A day that starts
  from `today()` needs `restores_over`, or the form starts afresh at midnight; `so3-49` holds both.
- **Not tried:** what a host asks for itself with `restyle()`, a phone, and when an app that is suspended is really built again.
- A page of the guide had promised that what is typed stays, without that exception. The first correction recommended `restores_over` for an amount, which would have
  kept the text and changed the number. It was public for less than two minutes, 04:13:12 to 04:14:44, and is withdrawn.

### What going dark really costs

The figures above for `cx.keyed` were measured in a build with the developer tools, which no shipped app has. Somebody else measured, with a count of
processor instructions for each step; their results are in `benchmarks/perf/results/host-m1-rows-counted-ships.txt`.

- **Most of it was a loop of hot reload.** For each row that is kept it looked at every signal of the app so far: 32 million looks at 8,000 rows. **This record had that very line in the table above,
  `hot/mod.rs:213`, "found by reading, cost not measured", and nobody put the two together**, because the benchmark was not known to have the tools in it.
- It was found by a number: a step between two commits was 32.1 million instructions, and 8,000 times 8,000 by two is 32.0 million. The step itself was no line of
  anybody: the compiler had made that loop one instruction longer.
- **Two guesses before that were wrong**, and were withdrawn: that a small function was no longer inlined, and that one more field had changed the layout.
- In an app as it ships the repair costs 29 % more instructions at 1,000 rows, and saves 45 % at 8,000.
- The same table showed two more loops, in shipped code. One came with this repair (`SignalStore::bound`), one is older (`FrameResolver::attach`, both phones). `so3-32` is green with
  both gone.
- **What the two save**, `ccb67b6f` against `c510c19b`, counted by the workstream for performance in `mp-count-3`, eight processes for each, the lowest count, as an app ships. In
  millions of instructions, `cx.keyed` and plain:

  | Rows | building | first frame | going dark |
  |---|---|---|---|
  | 1,000 | 18.9 to 16.0, 12.5 to 9.6 | 56.6 to 53.1, the same | 27.8 to 25.0, 17.6 to 14.8 |
  | 8,000 | 349.2 to 130.6, 298.3 to 79.7 | 661.9 to 438.1, 661.6 to 437.4 | 403.1 to 185.2, 322.2 to 104.4 |

  Leaving does not change. **It means leaving the app**, when all that is open is written down, with every row still there. Closing a screen with many rows is counted nowhere.
  This workstream had read it as that until 2 January. Turned round, the tool finds the loops again, and it raises no alarm about a commit that is held to itself. The ranges for 8,000 rows had been written down before
  anything was counted, and each figure lies in its range. Instructions and not time, headless, no native view. 4,000 rows were not counted again.
- **How to see such a loop without knowing where it is:** count for each row at 1,000 and at 8,000 rows. If the second number is larger, something walks.

### Planted faults on the tip

All 37 were planted again on `860315bd`, because those of before stood for other commits. All 37 were found, each by a test with a name. What came after that commit
has its own faults, in the table of jobs.

| Part | Planted | Found by a test with a name | Other |
|---|---|---|---|
| `so3-f1` | 14 | 14 | 0 |
| `so3-f2` | 14 | 14 | 0 |
| `so3-f3` | 9 | 9 | 0 |

### Jobs

| Job | On | Result |
|---|---|---|
| `so3-24` | storage that says when it does not know | red: one caller of `KvStore::contains` was not known, after it had been said that all are. 36 tests passed; what came after did not run |
| `so3-26` | `finish_sign_out`, pictures on Android | all 0, 4 planted faults found |
| `so3-27` | taken files | red: one lint, for an app with nothing but sound. Six planted faults found |
| `so3-28` | plugins without a screen | red: a test did not compile. Nothing of Android was compiled |
| `so3-29` | taken files | **did not run**: its script could not be started |
| `so3-30` | taken files | red by two generated documents; all about the code 0, 7 planted faults found |
| `so3-31` | components, and a sheet | red: a test found a fault in a commit of another workstream that was not public yet, and which had been read and passed here |
| `so3-32` | three loops | all 0; 1,233 passed, 7 ignored, 2 planted faults found |
| `so3-35` | taken files as they were handed in | all 0; 178 passed, 1 ignored |
| `so3-36` | taken files and sounds | all 0; 438 results, some files twice, 4 ignored; 4 planted faults found. It covers the two commits together |
| `so3-33` | the first whole run of the loops | 855 passed; red by a recipe of the guide that no longer compiled, which was not of this workstream |
| `so3-34` | plugins without a screen | red: two lists of the calls that Java may make were not known to whoever changed them. 392 passed |
| `so3-37` | pictures of `image-editor` | 650 passed; two reds that were not of this workstream |
| `so3-38` | components and a sheet | 706 passed; the draft is shown to be lost in public code |
| `so3-39` | three loops, as handed in | all 0; 1,704 passed |
| `so3-42` | plugins without a screen | all 0; 488 passed |
| `so3-44` | pictures of `image-editor`, on `faac845a` | red: a count of 98 that the head said as 97, repaired there since. 573 passed, three lints green |
| `so3-45` | components, 04:15 to 04:19 | all 0; 730 passed, 6 ignored |
| `so3-46` | the other ways to be built again | red: a test that did not compile, **and the crash** |
| `so3-47` | the red step of `so3-44` again | all 0; 167 passed, 4 ignored |
| `so3-48` | the crash, 04:25 to 04:34 | all 0; found with the code of before by both tests |
| `so3-49` | four ways, as tests | all 0; 32 of 32 |
| `so3-50` | numbers, 04:51 to 04:59 | all 0; 1,127 passed, 6 ignored, 4 planted faults found |
| `so3-41` | storage that says when it does not know, as handed in, and the longer walk; 06:18 to 06:22 | all 0; 787 passed, 12 ignored |
| `so3-43` | the queue of the analytics plugins, 06:27 to 06:29 | all 0; 8 planted faults found |
| `so3-51` | the same where it lands, 07:47 to 07:50 | all 0; 205 passed, 2 ignored |
| `so3-52`, `so3-54` | the packages for the emulator, and the lock for the walk with Finance | see above |
| `so3-53` | a smaller scope for each row, 08:36 to 08:40 | all 0; 1,480 passed, 9 ignored |
| `so3-55` | a page that is scrolled once it is laid out, 09:54 to 09:58 | all 0; with the code as it was the page is at 0 |
| `so3-56` | the sheet that was dragged low, 10:15 to 10:16 | all 0; found without the line |
| `so3-57`, `so3-58` | the package without the scroll repair; what 2,000 rows take | *not executed* |

Passed is the raw sum of a log. A suite that ran twice in a job is in it twice.

**Scripts that did harm or nothing.** One that plants faults wrote one source file over another as it ended, because a fault that was passed over had left its
file name behind. It was seen because the next script looks whether the checkout is clean; no result was touched. Two scripts had no permission to run, and one of them
cost its place in the queue. What starts jobs refuses such a one at once now.

### A claim that nothing held any more

"Every order of up to five events" was true on 31 December, when the longer walk of up to seven ran as well (`so-8`). Then the queue was changed twice, by this workstream, with more kinds
of events, and both walks were made shorter: four in the ordinary test, five in the one that is ignored by default. **Nothing ran the second one from then on**: no job named it, neither did the gate,
and "ignored" in a total reads like nothing at all. Another workstream asked, after it had found the same on itself. The test also asked for no number of orders, so a walk that
ends early would have been green. It asks for at least 200,000 now. It ran again in `so3-41`, on the
queue as it is: **333,219 orders of up to five events, in 37.9 seconds, and none loses or repeats a change.** Six and seven have not run since 31 December.

### On an emulator, 2 January, 08:20 to 08:27

Android 16, `scion_accept_api36`, a debug build of `a3b034fe` with the fixture `android-leaving`, which writes on its page what it holds (`so3-52`, package `267e65115824`). It was opened, tapped and typed in from
outside, and what the page said was read each time. **It is an emulator and no phone, and nothing of it is about iOS.** The log has no crash of the app.

| What was done | What was there |
|---|---|
| A note, 1.800 and another day, then the dark, larger text, and a time zone where it is still yesterday | all of it, in the same process, built again three times |
| The same, for the builder that calls `update()` on a value nobody had changed | it counted 1, 2, 3, and the app went on. Before `c9ce7ba5` this was the panic |
| The language changed to German of Austria while the app is open | 1.800 is 1,800, and still 1.8. Android makes the activity anew for that, so this is what is written down and read again, and not the tree that is built again |
| Left, ended by the system, opened in French | the same: 1,800, still 1.8, in a new process |
| On the second page, built again for the light, then Back | the form, and not out of the app |
| On the second page, ended by the system, opened, then Back | the second page, and then the form with everything in it |
| A loaded picture, a picked photo and a sound that plays, then a sign-out | both files gone from the cache, no player left, the form empty. `left` is empty |
| A note, a sign-out, ended by the system, opened | an empty form |
| Closed by hand from the list of recent apps, opened | an empty form, as it should be |

- **Once it was no result:** the system did not end the process at the first try, which was seen by its number. It was done again.
- **A language that is changed while the app is not running** did not reach it: the system started it in the old one, twice, and said so itself. So that case was not tried.
- *Not executed*: the camera, a video, documents, pictures of `image-editor`, the queue of the analytics plugins, and `restyle()`.

**Finance, twenty points, 08:59 to 09:09** (package `0a0ff8e546ed`, `so3-54`, which kept every build away). At each the app was left, its process was ended by the system, it was opened, and what is
on the screen was read before and after. A point only counts where the process has another number.

| Points | Result |
|---|---|
| Overview; second tab; filter form empty, with a text, with a category, an amount and a period; the filtered list; an empty payment; a merchant and a wrong amount; the right amount and another category; the budgets; the empty search; the search with a word and what it found; the page of a payment; the sheet over it; a form in the dark | as it was |
| The saved payment in the list | as it was, but for the passing message |
| The filtered list after a scroll | as it was. It shows nothing about scrolling: the list may be too short for it |
| The system's calendar open over the form | the form with everything in it. **The calendar is closed** |
| The form scrolled to its end, and the overview scrolled | everything typed is there. **Both are at the top again** |

- **A defect, found here: on Android no page comes back to where it was scrolled.** The offset is written down and given back; that is tested headless, and on the iPhone simulator it was seen. This record said
  "scroll" for both phones, and for Android nobody had looked. By reading, the offset was set before Android had laid out the content, when there is nothing to scroll yet.
  **Mended since, and seen on the same emulator** (10:00 to 10:01, package `bc721e9ad2be`, `so3-55`): the overview, the whole list of payments and the form scrolled to its end were each where they had
  been, in a new process. That package also has the work on overlays in it, so this does not show which change did it; the same package without this one is built for that (`so3-57`) and *not executed* yet.
  Scrolling to the side goes the same way and was not tried.
- With the payment form open, the day changed with the time zone. Finance went on, the form was there, and the day it suggests was the new one. A payment had been saved before, so it is not the
  very state in which it once ended.
- **No results, and done again:** a walk on the lock screen, a list that was read while a form was closing over it, and twice a search in which nothing had been typed.

### Open on 2 January

- **Nothing of this section ran on a phone, and nothing of iOS outside a Mac.**
- **A row had become about 300 bytes larger through the restoration work**, also one that is open. Found by the workstream for performance, with its own test. What a scope needs only while it is built
  again or after a restart is made then, and no longer lies in every one: **568 bytes**, measured in `so3-53`, which holds it with a test. Before it was 896 by the sum of its fields,
  which nobody measured. It is the size of the scope alone. What a whole row takes was not measured again.
- Closing a screen with many rows is measured nowhere.
- The sheet that could be left open and out of sight is mended by another workstream. The test for it from this side is in and green (`so3-56`): with one sheet more or less after the app
  was built again, a sheet counts from where it is drawn. Without the line it is about, the sheet lies 272 points too low.
- A camera on iOS that runs on after its screen was left: nobody has it.
