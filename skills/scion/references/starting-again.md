### Starting again where the user left off

You do nothing. After the system ended the app in the background, the router has its tabs, its stacks and its modal screens
again as soon as it is made, and each screen has what the user left in it. `Route::from_route_id` has to know every id that
`route_id` gives: a screen it does not know is left out, with what was opened from it, and so is one whose `comes_back`
says no, or that was opened for a result. The ids are written down, so an id is no place for data. A `router.gate(..)`
covers what came back until it opens.

```rust
# use scion::prelude::*;
# let mut rt = Runtime::new();
rt.build(|cx| {
    let picked = cx.use_state(None::<u32>);
    // Fields, switches, choices and sheets come back by themselves. A row of your own does with this,
    // right after the hook:
    cx.restores(picked);
});
```

A screen comes back whole or not at all: when one of its values does not fit any more, all of it starts afresh, and
`cx.started_afresh()` says so. A signal made in a `for` has no name of its own and does not come back, so build rows with
`cx.keyed`. A setting that you store yourself is `cx.never_restores(..)`.

A field that masks its text, or asks for a password, a code or a card, is left out. Mark another secret with
`Field::private(..)` or `.private()`. This is for development only until it has been read a second time: see the note in
`docs/STATE.md`.
