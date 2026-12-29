# Networking, storage and offline work: design

**Status: built and tested on a desktop, compiled for every device target, never run on a phone.** What was run is in the last
section. Two decisions changed when it was built: what a lost connection means for a read, and what a client sends again.

## One answer for everything

`Result<T, Failure>`, as in the [state design](../state/design.md). There is no second model.

| Outcome | A request | A change that waits |
|---|---|---|
| passed | 2xx | the server has it |
| failed | 4xx and 5xx; a read whose answer cannot be decoded | tried again, 8 times at most |
| unsupported | the transport cannot do it; 405, 501 | held for the user |
| not executed | — | stays, costs no try |
| blocked | 401, 403; the server was never reached | stays, and the run stops |
| inconclusive | a deadline that passed or a connection that broke, for a read too; a **write** that a gateway gave up on, or whose answer cannot be decoded | stays; the next run that the app starts sends it with the same key |

**Nothing was sent** is `NetError::Unreachable`, approved by the owner on 2026-12-29. A transport says it only when it is certain:

| | When |
|---|---|
| Android | `connect()` failed. Everything after that is `Transport` |
| iOS | one of seven error codes, no byte sent or received, and no redirect: after one, a server has had the request |
| Desktop | the name has no address, or nobody accepted the connection |

A connection attempt that runs into the timeout stays `Timeout` everywhere, since iOS cannot tell it from a silent server.

**A limit.** `?` turns a `NetError` into `Failure::Failed`, whatever it was, because the conversion takes everything that can be
printed. So `query.load(.., || fetch(..))` calls a timeout failed, and `load_with_retry` sends it again, against the owner's rule. The
recipes use `Client` now, which answers with the right one. Closing it takes a decision: `NetError` stops being `Display`, or
`load` takes a `Failure` and nothing else.

## The client

`scion::net::Client` is one server: a base address, headers, a deadline, retries.

| | Rule |
|---|---|
| Number | Each request has one. An answer with a lower number than one already used is the older |
| Deadline | 45 s for everything, attempts and pauses. A query gives up at 60 s, so the client is the one that says why |
| Cancel | Dropping the future closes the connection |
| Same request twice | Reads that are equal to the last header and out at the same time share one connection. It closes when the last caller has gone. Nothing is cached |
| Retry | **Only after a clear no**: a busy or broken server that said so, or one that was never reached. Never after a timeout or a lost connection, by the owner's rule. Reads, PUT, DELETE; POST and PATCH only with an idempotency key. 3 attempts, never more than 5. The pause is random up to a time that doubles. A `Retry-After` over 8 s is an answer |
| In a log | A request shows its method, its address without the query, and the names of its headers. A response shows its status and the names |
| Session | Set on the client, and added only to requests that it builds, which always go to its server |

`fetch` stays as it is. `Fetch::wait` is for background tasks, which have a thread and no runtime.

Use one of `Client`'s retries and `Query::load_with_retry`, not both, or 3 attempts become 9.

## Storage in a browser

**Decision: a function of the host, `host_storage`, which the browser shell answers from `localStorage`.**

| | IndexedDB | `localStorage` |
|---|---|---|
| Answers | later | at once |
| `save` can say that nothing was saved | no: it would have to say yes and hope | yes |
| Changes to the API and the apps | all of them would have to wait for a load | none |
| Room | much | 5 MiB for the site, which is about 2.5 MB of data |

A lab's ledger is some 100 KB. An app that keeps photos needs another store, on every platform.

- Six operations (`storage::disk::Disk`) lie under `KvStore` and `SaveFile`. Damaged saves, the three copies and *start over* are the
  same code everywhere.
- iOS and Android are one implementation, files. The browser is the other.
- **Two tabs.** A tab that has not seen what another one saved may not save any more, and says why.
- A development guest inside a phone app is told that nothing is kept. It has the hot-reload snapshot, and must not write into the
  app's files.
- Safari deletes what a page stored after seven days without a visit, and any browser may when the disk is full [MDN]. **A
  browser is a preview here, not a place for the only copy.**
- The new import changes the ABI fingerprint: a guest built now does not start in an older host.

## Secrets

Each value says whether it may leave the device. There is no default to overlook:

```rust
let mut vault = secure::Vault::open()?;
vault.keep("session", token, Moves::Never)?;
```

| | iOS | Android | Browser |
|---|---|---|---|
| `Moves::Never` | `AfterFirstUnlockThisDeviceOnly` | a key of this installation | **unsupported** |
| `Moves::WithBackup` | `AfterFirstUnlock`: goes along in an encrypted backup [Apple] | **refused**, nothing is stored: a Keystore key cannot leave the phone [Google] | unsupported |

A browser has a key store that a page cannot read out (WebCrypto), and it answers later, like IndexedDB. Keeping secrets in
`localStorage` would be a secure store in name only.

**After a restore** `recall` answers `LeftBehind`, which is not an error: sign in again. Two things know it:

1. **The names.** `Vault` keeps the names of what it stored in the app's ordinary data, which a backup takes. A name without a value was
   left behind. This is all there is on iOS, and on Android with the [backup rules](android-backup-rules.md).
2. **The record**, on Android without the rules. Each installation makes a key with an id of its own, and each value says which
   key it needs. The id is what makes it work: with one fixed name, the first new value would create a key under that name, and all
   the others would read as damaged.

`SecureStorage::get` answers `None` for such a value, so apps that use it now ask for a sign-in and are no longer stuck. Nothing is deleted.
Values stored before this can still be read.

On iOS a Keychain item outlives deleting the app [general]. `Vault` then finds a value without a name and returns it, as `get`
does today. Whether a fresh install should forget it is a decision for each app.

## Working offline

`scion::storage::sync::Replica` is what the server had, plus the changes made here since. It reads and sends nothing.

```
tap ─► change() ─► view() shows it ─► saved in the app's own document
                                            │
refresh answer ─► refresh(ticket, ..) ──────┤  the changes stay on top
                                            ▼
           begin_run() ─► next() ─► the app sends ─► settle() ─► save ─► next() …
```

**It is part of the app's document**, so a change and the note to send it are one write. A crash cannot separate them. A queue in a file of
its own can lose either half.

| Fault | What happens |
|---|---|
| Killed while sending | It is sent again with the same key. The server does it once |
| The server changed the record | `on_conflict` of that type decides: send this instead, take theirs, or ask. **It has no default** |
| … and there are later changes to the record | Each meets the conflict itself. Agreeing about a name does not overwrite an amount |
| An entry that cannot be read | Kept byte for byte as JSON, and shown to the app. It holds back its own record and no other |
| An old refresh comes last | Dropped |
| One entry never gets through | Entries tried least go first |
| A week without a network | Costs nothing. Only an answer counts as a refusal |
| A backup restored on a second phone | The time is part of the key, so the two phones do not use the same one |

What the server needs: `Idempotency-Key` for every write, and a version for each record. **Without the first, a lost answer can make a
change twice. Without the second, conflicts cannot be seen.**

Not included: merging text, changes that depend on changes of another record, and leaving out changes that a later one replaces. Neither lab
needs them.

No repository interface was added. It belongs in the app's `ports` crate, where the architecture work has put it; `Replica` is what an
implementation is made of.

## What ran, and what did not

On a Mac, 2026-12-29 and 30. **The tests ran by crate on the tree as it stood on `5fcc852`, before the last edits and two moves of the
branch. The run of the whole workspace on the final tree did not happen: the disk was full.**

| | Outcome |
|---|---|
| The tests of `scion-net`, `scion-platform`, `scion-wasm-abi`, `scion-ota` and `scion-web`; those of `scion-core`'s `secrets`; three of `scion-android`; `request_in_a_log` | 300 **passed**, 1 **failed** |
| That one, `a_pause_is_random_and_never_longer_than_said`, after it was corrected | not executed |
| The whole workspace | not executed: the disk guard ended it before the first test |
| `ScionSecureStorage.java`: one phone restored on another, a busy Keystore, two values swapped, a full disk. `ScionNet.java`: no connection, a connection that breaks, a cancel before there is one | **passed**, on a desktop JVM with stand-ins for the Keystore and Android's connections |
| `storage.js` against the 23 steps of `host_storage.json` | **passed**, in Node |
| The manifest with its backup rules, put to `aapt2`, and the recipes of `ai/SKILL.md` as doc tests | not executed. The tests are written and compile (the recipes do not even have that) |
| Lints of the workspace, and for the iOS Simulator, the iPhone, Android and `wasm32` | **passed** on `d5f2e11` |
| Thirteen old defects put back, one at a time: each of them made the test that is about it fail | **passed** |
| `NSURLSession`: which errors count as `Unreachable`, and `net_sim_tests.rs` | not executed: compiled only, there is no Simulator here |
| The Keychain, `Moves::WithBackup`, an iPhone backup | not executed: needs a phone |
| The real Keystore, and a backup that is restored | not executed: [steps](android-backup-rules.md#the-check-that-is-missing) |
| An app that keeps its data in a real browser, over a reload and in two tabs | not executed. Both labs still keep theirs in memory there |

**What building it found**

- The test of the random pause asked for a pause that its policy does not have, and compared nothing.
- `scion-net` tests use `scion-platform`, which is published later. With a version on that line `cargo publish` would have stopped.
- Error texts quoted the whole address, with the query: the desktop transport, iOS and `ScionNet.java`. They leave it out now.
- The ABI fingerprint went from `915af78f…` to `1376f03a…`: the import `host_storage`, and the tag `Unreachable=5`.

## For other owners

| Who | What |
|---|---|
| Owner | What `?` does with a `NetError` (above). And whether a `Replica` may send an *inconclusive* change again in the next run: it has the same key, and the app starts the run, but nobody is asked |
| Labs | [`labs-web-storage.patch`](patches/labs-web-storage.patch). The shell has `host_storage` now |
| Reconnecting streams | `ReconnectPolicy` has no random part. `client::jitter` is there for it |
| Logs | `ws::Message` and `SseEvent` still print what they hold: an app prints them on purpose, and a test does |

Sources, read 2026-12-29. **[Google]** *Back up user data with Auto Backup*; *Android Keystore system*. **[Apple]**
`kSecAttrAccessibleAfterFirstUnlock` and `…ThisDeviceOnly`. **[MDN]** *Storage quotas and eviction criteria*. **[AOSP]**
`AndroidKeyStoreSpi.java`, `main`. **[general]** is from memory.
