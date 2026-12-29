# Transfers that outlive the app

**Status: a contract. Nothing is built, and `scion::net` says nothing about it, so no app can rely on it.**

A photo that is uploading when the user leaves should arrive. An ordinary request cannot do that: the app is
suspended some seconds later, and its connections with it.

## What the systems offer

| | iOS | Android 14 and later | Android before 14 |
|---|---|---|---|
| Facility | background `URLSession` | user-initiated data transfer job | `DownloadManager` for downloads; for uploads a foreground service |
| Who moves the bytes | the system, in another process | our process, kept alive | the system, or our process |
| Uploads | from a file only [Apple] | yes | not with `DownloadManager`, which only downloads [Google] |
| May start | any time; when started in the background the system picks the moment [Apple] | only while the app is visible [Google] | any time |
| The user sees | nothing | a notification, which is required [Google] | a notification |
| App ended by the system | started again to hear the result [Apple] | the job is tried again [Google] | download goes on |
| User swipes the app away | transfers are cancelled [general] | not looked up | download goes on [general] |
| User presses Stop | — | the process ends at once and `onStopJob` is not called [Google] | — |

The two differ in who does the work, so the contract promises only what both can keep.

## The contract

```rust
/// Asks the system to move a file. `Ok` means accepted. The answer comes through `on_finished`, perhaps
/// in another run of the app.
transfer::request(Transfer {
    id: "photo-17",                    // the app's own; asking twice for one id is one transfer
    request: api.put("/photos/17"),    // needs to be repeatable: the system may send it again
    file: Upload(path) | Download(path),
    only_on_wifi: false,
}) -> Result<(), Failure>

/// Before the app starts, once, like `background::handle`.
transfer::on_finished(|finished: Finished| ..)   // id, and Result<Response, Failure>

transfer::pending() -> Vec<Pending>              // id, bytes done, bytes expected if known
transfer::cancel(id)
```

| Rule | Because |
|---|---|
| Files, never bytes in memory | iOS takes nothing else, and the process may be gone |
| Only GET, PUT and DELETE, or a POST with an idempotency key | Both systems send again by themselves |
| Each accepted transfer is written to disk before the system is asked, and struck off after `on_finished` returned | A new process has to know what an identifier belongs to. A crash in between reports a transfer twice, and never not at all |
| A transfer that is on the list and that the system does not know is reported as `Inconclusive` | The user stopped it, or the system dropped it. The bytes may have arrived |
| No session token in the list | Headers are stored by the system for as long as the transfer lives. Use an upload address that the server signed |
| `Unsupported` where there is no backend | As `background::request` does |

## What it takes

| Part | Whose | Can be built and tested here |
|---|---|---|
| The list on disk, its three rules, a fake system | `scion-net`, `scion-platform` | **yes**, headless |
| iOS: a session with a fixed identifier, download and upload delegates | `scion-ios` | compiles. The Simulator is no evidence for what happens after the app was ended |
| iOS: `application:handleEventsForBackgroundURLSession:completionHandler:`, kept and called on the main thread after `URLSessionDidFinishEventsForBackgroundURLSession:` | `scion-ios`, launch side | compiles |
| iOS: the session made again at every launch, before the first screen | launch side | compiles |
| Android 14: `ScionTransferService extends JobService` with a notification, `RUN_USER_INITIATED_JOBS`, the service entry | the runner and its manifest | compiles; host tests of the Java on a desktop JVM |
| Android before 14: `DownloadManager` and its broadcast for downloads. Uploads answer `Unsupported` | the runner | as above |
| Android: starting the library without an activity | the launch side; the same gap as `ScionJobService` | no |

**Blocked:** the outcome of every row that matters, the app ended by the system in the middle of a transfer.
Android needs the emulator and a build of the probe that starts one. iOS needs a phone.

**Recommendation:** build the first row when an app needs it, and not before. An API whose only answer is
`Unsupported` has been this project's commonest defect.

Sources, read 2026-12-29: Apple, *Downloading files in the background*; Google, *User-initiated data transfer* and
`DownloadManager`. [general] is from memory and has to be checked before anything is built on it.
