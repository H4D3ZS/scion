# State: where it lives and what survives

> **For development only, 31 December 2026.** An independent reading found that a passcode can be written down with the state of the screens
> when the phone goes dark or the size of the text changes, that what one account typed can reach the next one after a sign-out, and that a step
> of `migrate` which rebuilds a table deletes the rows that point to it. It is being corrected, and this note goes when a second reader has said yes.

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
- A route comes back through `Route::from_route_id`. One it does not know is left out, with what was opened from it.
- **Secrets are left out**, though not yet in every case (see the note above): a masked field, a `content_type` of `Password`, `NewPassword` or `OneTimeCode`, and a field marked `.private()`.
  A keypad of your own is not bound to a field, so it is not saved either, unless you ask for it with `restores`. Do not.
- Another build of the app starts its screens fresh. So does a field whose record has changed since, and a value behind a list that has another length.
- Alerts, menus, toasts, the keyboard and the focus do not come back.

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
  (`push::unfinished()` has them before), the registration for pushes, what was shared, what a widget shows, and transfers. Live Activities
  are the app's to name, because it started them (`end_activities` in `examples/notifications`).
- **Expect something in `left`**: iOS does not say when it has drawn a widget again or stopped a transfer, and Firebase needs a connection to
  stop. The registration is ended by a later start then, and until that a push for the last person can still come. Have the server forget the
  token first, and name whom each push is for: [NOTIFICATIONS.md](NOTIFICATIONS.md#whom-a-push-is-for).
- Somebody else can come without a sign-out: the sign-in ran out, and another person signs in. Compare, and call it then too.
- Never ignore `left`. It names what is still there and why.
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

## A new version of the app

- A new field: `#[serde(default)]`, and nothing else.
- Another shape: raise the version and give the way there. `SaveFile::new(.., 3).upgrade(|from, saved| ..)`, one version at a time.
- SQLite: `db.migrate(&["CREATE ..", "ALTER .."])`. Never change a step that was shipped.
- Test it from **every** version you shipped. Without a way, the old document is set aside, not deleted.
