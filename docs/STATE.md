# State: where it lives and what survives

> **For development only, 1 January 2027.** What a first reading found is corrected and tested. **A second reading has since proved more, and worse:**
> a passcode shown in clear in another field after the phone goes dark, `.private()` that does not cover a field built inside the box later, a payment
> that comes back with an account nobody chose, what one person left writing into the next one's field, a document lost while `save` answered `Ok`,
> and a correction dropped or paid twice in the queue. None of it is corrected yet. Keep nothing in an app that you would not lose or show.

One reactive runtime, plain structs, no macros. Pick the row, use the call.

| State | Use | It ends |
|---|---|---|
| Of a screen or a widget | `cx.use_state` | with the screen |
| Of a feature, with events | `cx.create_store::<B>(..)`, `cx.use_store` | with the screen or the app, wherever it was made |
| Computed | `cx.use_derived`, `store.select` | with who asked |
| From a server | `cx.use_query` | with the screen or the app |
| Of a form | `Field`, `Form` | with the screen |
| Where the user is | `Router` | with the app |
| What they would miss | `SaveFile`, or `sdk::sqlite` for many rows | when deleted |
| Changes the server does not have | `storage::sync::Replica`, inside that document | when the server has them |
| A secret | `secure::Vault`; `Redacted` in memory | when deleted |

## The app was ended in the background

**You do nothing.** The router's stacks, the text in fields, switches, choices, open sheets and scroll offsets are there again. iOS keeps them
with the scene, Android with the activity, and both drop them when the user closes the app. Three things are yours:

```rust
let editing = cx.use_state(None::<u32>);
cx.restores(editing);               // chosen by a tap on something of your own: a chip, a row, a pin
cx.restores_as(day, save, read);    // the same, for a type without a text form
rt.persist_store("cart", store, encode, decode); // the state of a store
```

- Call `restores` **right after the hook**: the saved value is there when it returns, so what you compute next is right.
- What `cx.dynamic` and `cx.keyed` are keyed on has to come back too, or what is under the key is not found. A revision counter needs `restores`.
- **A screen comes back whole or not at all.** When one of its values no longer fits, all of the screen starts afresh: a field whose record has
  changed since, a choice whose option is gone, another build of the app. `cx.started_afresh()` tells you, so that you can say it.
- A value has the line of your code that made its signal for a name. So **rows need `cx.keyed`**: a signal made in a `for` has the same line for
  each row, nobody can say which row of today it belongs to, and the screen starts afresh. A helper that makes signals needs `#[track_caller]`.
- What starts from a suggestion that moves, such as today, starts from something else the next time: `cx.restores_over(date)`. A signal that
  starts from another restored one is worked out from it again: `cx.never_restores(page)`.
- A text that is read as a number is another number in another region. `cx.restores_number(text)` keeps the number. A field with a rule for
  numbers does it by itself; `Field::for_number` is for a field whose text you read yourself.
- A choice of `select_picker`, `radio_group` and the segmented control comes back as what was chosen, not as its number.
- **A setting that you store when its switch is turned** is right where you stored it: `cx.never_restores(signal)`.
- A route comes back through `Route::from_route_id`. One it does not know is not written, nor is what was opened from it. `Route::comes_back` can
  say no, and a screen that was opened for a result does not come back; its caller does. The id of a sheet or a route is written down as it is,
  so it is no place for data.
- **Secrets are left out**: a masked field, a `content_type` of a password, a code or a card, and one marked `Field::private(..)` or `.private()`. The
  signal is a secret from then on, for life. A keypad of your own is not bound to a field, so it is not saved either, unless you ask for it with
  `restores`. Do not.
- 200 KiB is all there is room for: about 1,400 rows with ten typed characters each. Of what is more, what nobody would miss goes first, such as how far
  a list was scrolled, and then the largest store or screen. **Everything typed on one screen goes together.** A draft in a store can go while the
  form beside it stays, because a store does not say what was typed. What your app itself writes into a signal that is restored counts as typed.
- An app that ends itself while it comes back, starts afresh the time after.
- **On a full disk a form can come back empty once.** That a state was used is noted in a file, and the note is taken back when the app leaves the screen, which needs room. Where
  there is none and the next state is the same one, it counts as used.

What did not come back, you can say:

- **On the screen**, `cx.started_afresh()`: "What you had typed here could not be kept", at the top of the form. With a router, and in a child of `cx.keyed`, the answer is
  final in the build that stays. One that does not fit is thrown away and built again, so do not store the answer or count with it while you build.
  A part that is built later, such as the form in a sheet, answers for itself.
- **Without a router** ask `rt.started_afresh()` after the first flush. While the app is built, the answer can still be `false` and become `true`.
- **For a store**, `rt.left_out()`. It is known before the app is built and says `LeftOut::{Store, Screen, Other}`. A screen that is in it says so itself as
  well, so show only one of the two. Its names are for you and not for the user.
- **After an end that was none of the user's doing**, `rt.last_start_did_not_leave()`: "The app could not keep where you were, so it starts from the beginning", once, when the app
  opens. The last start came back and did not leave in the normal way. **It does not say that it crashed.** What it came back with is not used again. That a close
  on purpose is never told as such an end is read from the code, and not yet tried on a phone.
- A line that is missing is better than one that is false. Where the framework is not certain that something was lost, it says nothing.

Further:

- Alerts, menus, toasts, the keyboard and the focus do not come back.
- A sheet that was open comes back at the height it opens at, on purpose. How far a finger had it down is no value that somebody entered.

Try it: `rt.snapshot_state(|_| None)`, a new `Runtime`, `restore_state(&saved)`, your builder. `examples/scion-finance/tests/restoration.rs`
ends the app after each of 24 steps.

## Somebody signs out

```rust
vault.forget("session")?;          // first what is yours: the token, the documents of the account
for left in signed_out().left {    // then this, on the UI thread, in the one place where the app does it
    say(format!("{} is still on this phone: {}", left.what, left.why.message()));
}
```

- **The app starts over**: the runtime ends with every signal, store, stack, waiting link, query and running task in it, and your builder runs again
  in an empty one. So tell your server before, and wait for its answer: a request that is out ends here.
- What iOS and Android still hold of the screens is not used any more, also when the app ends in the next second.
- What you keep outside the runtime for a person you name once, with how it goes: `cx.forgets("the draft", || ..)`, or `forgets(..)` for a part of
  the process. These are named by the framework: notifications that wait and that are shown, answers nobody has dealt with
  (`push::unfinished()` has them before), the registration for pushes, what was shared, what a widget shows, transfers, the
  pictures that were loaded, and the photos, videos and documents that the camera and the pickers gave your app (`sdk::taken`: copy what you want
  to keep, and delete the rest yourself, because without a sign-out nothing of Scion's does). It also ends a recording and every sound of `sdk::audio`. Live Activities
  are the app's to name, because it started them (`end_activities` in `examples/notifications`).
- Work of `carry_on` is told to stop, and named until its thread has ended. **A handler of yours that is at work goes on**: of an answer, a silent
  push or a task. Have it look at who is signed in (`push::person()`) before it writes.
- **Expect something in `left`**: iOS does not say when it has drawn a widget again or stopped a transfer, and Firebase needs a connection to
  stop. The registration is ended by a later start then, and until that a push for the last person can still come. Have the server forget the
  token first, and name whom each push is for: [NOTIFICATIONS.md](NOTIFICATIONS.md#whom-a-push-is-for).
- Somebody else can come without a sign-out: the sign-in ran out, and another person signs in. Compare, and call it then too. An app that
  names people with `push::signed_in` has this done for it, late: the app starts over in the middle of the second sign-in.
- **It is good in every process**, also in one that a push or a background task has started and that builds no screen. Take it from the prelude or from
  `scion::signed_out`; the one in `scion_core` is half of it, and says so in `left`. What `cx.forgets` names waits for the next start that builds
  the app, which clears it before anybody can type and starts over. **Once, and never later**: somebody else may be signed in by then.
- `scion::may_hold_former_data()` is `true` until that has worked. It says *may*, and not what. It is for your app and your support, and not for the
  person who holds the phone: what is there is not theirs.
- Never ignore `left`. It names what is still there and why.
- **One document for each account**, in a place of its own: `app_data_path(&format!("people/{id}"))`, with an id that is no name and no address. A document
  for everybody shows the first account to the second.
- Changes that still wait for the server are in that document. Send them before, or ask: `waiting()` and `held()` say how many are lost with it.
- `request_rebuild()` starts over too, and is **no** sign-out: what the system holds stays good.

## A request ends in one of six ways

`Result<T, Failure>`: passed, `Failed`, `Unsupported`, `NotExecuted`, `Blocked`, `Inconclusive`. **An inconclusive request is never sent again by the
framework.** It may have taken effect, and a payment sent twice is paid twice.

```rust
let places = cx.use_query::<Vec<Place>>();
places.load(cx, || load());                 // from a build
places.reload(|| load());                   // from a tap
places.change(|list| list.push(p), || send(p))?;  // on screen at once, taken back unless the server confirms
match (places.state(), places.failure()) {
    (QueryState::Ready(list), Some(why)) => { /* what was there before; `why` says that it is old */ }
    _ => {}
}
```

Two screens share a query by making it at the root and passing the handle. Two queries run beside each other; one that depends on another loads in an effect that reads it.

## Without a network

`Replica` is what the server had, plus the changes made here. Save it in the same `SaveFile` as everything else, so that a change and the note
to send it are one write. `waiting()` is your "not there yet", `held()` what the user has to decide, `on_conflict` your rule.

- Hand `settle` the entry that you sent. What the user changed in the meantime is still to be sent, and an answer that comes late or twice changes
  nothing.
- One handle writes a document. A second one, of an extension or a second store, gets `StorageFault::ChangedElsewhere` and loses nothing.

## A new version of the app

- A new field: `#[serde(default)]`, and nothing else.
- Another shape: raise the version and give the way there. `SaveFile::new(.., 3).upgrade(|from, saved| ..)`, one version at a time.
- SQLite: `db.migrate(&["CREATE ..", "ALTER .."])`. Never change a step that was shipped. A step may rebuild a table that others point to: the rows
  stay, and a step that leaves one pointing at nothing is taken back.
- Test it from **every** version you shipped. Without a way, the old document is set aside, not deleted.
