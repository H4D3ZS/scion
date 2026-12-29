# Networking, storage and offline work: what there is

Read at `544ce55` on 2026-12-29. **Verified** means that a test ran at that commit or before; every such test
is a desktop one, unless the row says otherwise. Nothing here was seen on a phone.

## Networking

| Capability | State | Evidence, or what is wrong |
|---|---|---|
| HTTP requests, JSON | verified, headless | `mock_server_tests.rs`; iOS and Android transports have tests of their own (`net_sim_tests.rs` runs only on iOS) |
| Server-Sent Events, WebSocket, reconnect | verified, headless | `reconnect_tests.rs`. The delays have no random part: after an outage every app comes back in the same moment. `scion_net::client::jitter` is there for it now |
| Idle timeout | verified, headless | `Request::timeout`. **A server that sends a byte now and then is waited for without end** |
| Deadline for the whole request | was missing | Added: `Client` |
| Cancelling | **defective on the desktop transport** | It set a flag. The connection stayed open until the server spoke or 30 s passed, and a WebSocket that was still opening had no limit at all. Fixed |
| Cancelling, iOS | by reading | `NSURLSessionTask.cancel` |
| Cancelling, Android | **was defective** | A cancel between `openConnection` and the first byte was lost, and the request went out: `disconnect` does nothing before there is a connection. Fixed, and tested on a desktop JVM |
| Retries | was missing | Only `Query::load_with_retry`, which cannot tell a read from a payment. Added |
| Identical requests at once | was missing | Added, for reads |
| What an error means | **defective** | `NetError` turns into `Failure::Failed` through `?`, a timeout too. A payment without an answer then reads as one that failed. `NetError::outcome` and `Client` say *inconclusive* |
| Secrets in logs | **defective** | `Request`'s `Debug` printed `Authorization` and the body. Fixed |
| Building URLs | was missing | Nothing encoded a query. Added: `Request::query`, `encode` |
| TLS, proxies, HTTP/2, HTTP/3 | delegated | To the system |
| Certificate pinning | missing | Android can do it in a resource file, iOS in `Info.plist` (`NSPinnedDomains`) [general]. No code of ours is needed, only a way to declare it |
| Upload and download progress, multipart, download to a file | missing | A body is held in memory whole |
| HTTP cache | delegated on iOS, off on Android | `ScionNet.java` sets `setUseCaches(false)`. Not a decision anybody wrote down |
| Transfers that outlive the app | unsupported | [Contract](background-transfers.md) |
| OpenAPI generation | missing | See below |
| GraphQL | missing | See below |
| A second HTTP interface, `scion_platform::http::Api` | **defective** | It has a debug mock and no implementation on any platform, and the generated plugins are built on it. It blocks, and has no timeout and no way to cancel. It belongs on top of `scion::net`. Not touched: the generated plugins are A14's |

**OpenAPI and GraphQL are not implemented, on purpose.** Neither lab needs one. The Rust generators for OpenAPI
write clients for `reqwest`, which brings its own runtime and TLS. What would fit is a generator that writes the
types and one `Client` call per operation, as `scion plugin` writes its clients. A GraphQL request is a POST with
`query` and `variables`; `Client::json` sends it today, and only the `errors` list is left to the app. To be done
when an app has such a server.

## Storage

| Capability | State | Evidence, or what is wrong |
|---|---|---|
| `KvStore`, `SaveFile` on files | verified, headless | `p5_save_file_tests.rs`, and the persistence tests of both labs |
| … in a browser | was unsupported | Every call failed. Added |
| A copy of a damaged save when the clock was set back | **defective** | Copies are kept by their time, so the newest could count as the oldest. Fixed |
| `SecureStorage`, Android, after a restore | **defective** | Below |
| `SecureStorage`, Android, `delete` | **defective** | It could not say that the value is still there. Fixed |
| `SecureStorage`, Android, two values swapped in the file | **defective** | Nothing tied a value to its name. Fixed |
| `SecureStorage`, iOS, two writers | **defective** | When another thread had just added the item, `set` answered `Ok` and dropped the value. Fixed |
| `SecureStorage`, iOS, before the first unlock | partial | Read as a system error. Now `Unavailable`, which means later |
| `SecureStorage` in a browser | unsupported | See [design](design.md#secrets) |
| Changes that wait for a server | was missing | Added |

## Corrections to what was reported before

1. **Not only a new phone.** Android restores a backup whenever the app is installed [Google]. Removing the app and
   installing it again on the same phone gives the same broken values, because the key goes with the app.
2. **On iOS it was never an error.** Items of this class "will not be present" after a restore [Apple], so `get`
   answers `None`. The user is signed out and nobody can say why.
3. **An unreadable value must not be deleted.** The earlier proposal was to delete it and answer `None`. Android's
   `containsAlias` answers no when the Keystore has a problem of its own (`AndroidKeyStoreSpi.getKeyMetadata` logs it
   and returns null [AOSP]), so a moment's trouble would have deleted a good secret.
4. **`SaveFile` is not what stops Finance in a browser.** Since `f5c2c67` a browser build of both labs keeps its data
   in memory and never reaches `SaveFile`. By reading, choosing a passcode is refused in a release build because a
   browser has no secure store; going on without one works. Data that is there after a reload needs the backend
   added here **and** [two lines less in each lab](patches/labs-web-storage.patch).
