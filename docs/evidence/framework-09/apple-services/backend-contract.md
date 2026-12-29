# The push backend: what a server must do

A11, 2026-12-29. A contract for the app owner's server. Scion ships no server, and this names no language or product. Companion:
[apns-contract.md](apns-contract.md). **[Apple]** is Apple's documentation, listed at the end. Everything without a label is this contract's own
decision.

## Summary

- **The APNs signing key never reaches an app, a build machine that does not send, or this repository.** An app needs nothing secret to receive push.
- **The app tells the server which APNs environment its token belongs to.** The server never finds out by trying.
- **A 200 from APNs means "accepted", not "delivered".** The honest state after it is *inconclusive*.
- **Only two answers delete a token:** `Unregistered` and `ExpiredToken`, and only if the app has not reported the token since. `BadDeviceToken` does not: after
  a wrong-entitlement build it would erase every user.
- APNs does not promise to drop a repeated request. Idempotency is the server's own work.

## 1. Who holds what

| Thing | App | Server | Repository, CI logs |
|---|---|---|---|
| Device token | in memory only, sent at each launch | stored, encrypted, tied to an account | never |
| APNs key (`.p8`), key ID, team ID | **never** | secret store or signing service only | **never** |
| Topic (bundle ID), environment | yes, not secret | yes | yes |
| Push content | what the user may see on a locked screen | yes | — |

- Prefer a signing service that never releases the key: the token is one ES256 signature every 20 to 60 minutes.
- Use **topic-specific, single-environment keys**. Apple now offers them and recommends separate keys per environment **[Apple]**. A leaked sandbox key then cannot reach users.
- On suspicion: revoke, close every connection, open new ones **[Apple]**. Rehearse it. Two keys per scope exist so that a change needs no gap.
- **Three different keys end in `.p8`:** this one, the App Store Connect key that `scion ship --upload` reads (`ASC_PRIVATE_KEY_PATH`, `crates/scion-cli/src/ship.rs:1643`), and the In-App Purchase key in A10's contract. Name them apart in the secret store. None replaces another.
- *Proposed check (A15):* `scion check` refuses a `.p8` file, or the text `BEGIN PRIVATE KEY`, anywhere in an app's sources or `assets/`. I found no such check at `a268201`.

## 2. Connecting

| | Value **[all Apple]** |
|---|---|
| Hosts | `api.push.apple.com` for production, `api.sandbox.push.apple.com` for development. Port 443, or 2197 |
| Protocol | HTTP/2 over TLS 1.2 or later |
| Header | `authorization: bearer <JWT>` |
| JWT | `alg: ES256`, `kid`: key ID, `iss`: team ID, `iat`: now |
| Life | reuse for at least 20 minutes, replace before 60 |
| Connections | keep open for hours. Opening and closing often looks like an attack. One team per connection. New connection after a new topic or key |

TestFlight and App Store builds use production **[Apple]**. So the host follows the build's entitlement, not whether the user is a tester.

## 3. One request

```
POST /3/device/<token>
apns-push-type: alert
apns-topic: com.example.app
apns-id: 6b0f…            # our notification_id, one per device, kept on retry
apns-priority: 10
apns-expiration: 1767052800
apns-collapse-id: order-42

{"aps":{"alert":{"title":"Your order is on its way","body":"Arrives by 18:00"},
        "category":"order","thread-id":"order-42","mutable-content":1},
 "link":"myapp://orders/42",
 "nid":"6b0f…"}
```

| Kind | `apns-push-type` | Priority | `aps` |
|---|---|---|---|
| Alert | `alert` | 10, or 5 if it can wait | `alert`, and `sound`, `badge`, `category` as needed |
| Background hint | `background` | **5. 10 is an error** | only `content-available: 1` |
| Live Activity | `liveactivity`, topic `<bundle>.push-type.liveactivity` | 5 or 10 | `event`, `content-state`, `timestamp`. Waits on the Swift ruling |
| Widget reload | `widgets`, topic `<bundle>.push-type.widgets` | — | `content-changed`. Same |

Rules:

- 4,096 bytes at most, uncompressed; 5,120 for VoIP **[Apple]**. Check before sending.
- `link` and `nid` are the only keys Scion reads. App data goes beside `aps`, never inside it.
- Nothing private in the text or the payload: Apple's rule and guideline 4.5.4. Send an identifier and let the app fetch, or encrypt and decrypt in a service extension.
- With `mutable-content`, the visible text must still be fit to show, because the extension may not run.
- A push is a hint that something changed. The app must be able to learn the same from the server: APNs keeps **one** waiting notification per app and device, may reorder, and may drop **[Apple]**.

## 4. What each answer means

| Answer | Do | State |
|---|---|---|
| `200` | Record. Delivery is unknown | **inconclusive**, until a receipt |
| `410 Unregistered`, `410 ExpiredToken` | Retire the token, **unless** the app reported it after the `timestamp` in the answer | **blocked** (device) |
| `400 BadDeviceToken` | Do not delete, do not retry. Compare the stored environment with the host. Many at once means a wrong build: stop that topic and alert | **failed** |
| `400 DeviceTokenNotForTopic`, `TopicDisallowed`, `BadTopic` | Configuration. Stop that topic | **failed** |
| `403 ExpiredProviderToken` | New JWT, then send again | retry |
| `403 InvalidProviderToken`, `BadEnvironmentKeyIdInToken`, `UnrelatedKeyIdInToken`, `Forbidden` | **Stop all sending with that key.** Alert a person. No device is at fault | **blocked** (credential) |
| `413 PayloadTooLarge`, other `400` | A bug here. Do not retry | **failed** |
| `429 TooManyRequests` | Wait, then retry for that device | retry |
| `429 TooManyProviderTokenUpdates` | Make JWTs less often | retry |
| `500`, `503` | Retry after 15 minutes, with growing delays | retry |
| Connection lost after the request was written | Unknown. Retry with the same `apns-id` and collapse ID | **inconclusive** |
| `expires_at` reached before acceptance | Do not send | **not executed** |

Three points the table rests on. Apple lists the errors never to retry: `BadDeviceToken`, `DeviceTokenNotForTopic`, `Forbidden`, `ExpiredToken`, `Unregistered`, `PayloadTooLarge`. It
disconnects senders with many errors, soonest for `BadDeviceToken`. And 410 does not count as an error, so sending to learn that a token is dead is normal **[Apple]**.

There is no separate feedback service to poll. The answers above are the feedback.

## 5. Device registry

**Upsert, at every launch.** The account comes from the session, never from the body.

```
PUT /v1/push/devices/{installation_id}
{ "platform": "ios", "token": "…", "apns_environment": "production", "topic": "com.example.app",
  "authorization": "provisional", "locale": "fil-PH", "app_version": "2.4.1 (118)" }
```

- `installation_id` is random, made at first launch, in the Keychain. It is not a hardware identifier.
- Same body twice: same result. The server stamps `last_reported_at` with **its own** clock; that is what a `410` timestamp is compared with. The phone's clock is not used for anything.
- The app never queues a token upload for later. It sends the current token at the next launch, so an old one cannot arrive after a new one.
- `(token, topic, apns_environment)` belongs to **one** account. Seeing it under another account moves it. Otherwise the last person to use a shared phone goes on getting the previous one's messages.
- `authorization` lets the server skip alerts to people who refused, and is the only place "provisional" is visible to the business.
- **Sign-out:** `DELETE` the same path, before the session ends. If the phone is offline, queue it; the move rule above is the safety net.

## 6. Sending, and receipts

```
POST /v1/push/notifications            Idempotency-Key: order-42-shipped
{ "audience": {"account": "a_91"}, "kind": "alert", "content": {…}, "link": "myapp://orders/42",
  "collapse_id": "order-42", "expires_at": "2026-12-29T18:00:00Z" }
→ 202 { "notification_id": "n_7", "deliveries": 2 }
```

- The key is chosen by the *business event*. The same key and body returns the first answer; the same key with another body is `409`.
- One row per device: `(notification_id, installation_id)`, unique, with a stable `apns-id`. A worker claims the row before it sends. A crash between sending and recording leaves *inconclusive*, never a silent second alert.
- `collapse_id` makes a repeat replace the first on screen. It hides duplicates; it does not prevent them.

```
queued ─► sending ─► accepted ─► delivered* ─► opened | acted | dismissed
             ├─► rejected     ├─► (nothing more is ever heard: inconclusive)
             ├─► retry
             └─► expired
```

**\* `delivered` can be known only** in the foreground, or from a service extension. Without that extension target, the server can know "accepted" and "opened" and nothing between. A dashboard must not call `accepted` delivered.
Apple's console gives totals, not per-notification facts for production **[Apple]**.

```
POST /v1/push/receipts
{ "event_id": "e_…", "notification_id": "n_7", "installation_id": "…", "event": "acted",
  "action_id": "TRACK", "occurred_at": "…" }
```

- `event_id` is made on the phone, once per event. The server keeps the first and answers `200` to repeats. The app queues receipts and may send them late.
- A receipt is a claim from a client. Use it for measurement, **never as proof** of consent, payment or identity.
- An action that changes something (approve, pay) is an ordinary authenticated API call with its own idempotency key. The receipt only reports it.

### Fit with A10's commerce contract

Read against [`commerce/apple/server-contract.md`](../commerce/apple/server-contract.md) as it stood in the working tree on 29 December, before it was committed.

| | Commerce (A10) | Push (this) | Fit |
|---|---|---|---|
| What makes a repeat harmless | A unique key in the database: `notificationUUID`, `(environment, transaction_id)`, `effects` | The same: `(notification_id, installation_id)`, `event_id` | same rule: **the key does the work, not the code around it** |
| Idempotency header | None on the phone's route, because the transaction has its own ID | Only on the server's own `POST /v1/push/notifications` | no conflict |
| Order | Apple's `signedDate`, never arrival | The server's `last_reported_at` against Apple's `timestamp` | same rule: never the phone's clock |
| Answering | Store, answer, then work. `503` when inconclusive | Receipts: the same | same |
| Belongs to another account | `409`; a person decides | The token **moves** | different on purpose. A purchase has one owner. A phone changes hands, and a token left behind leaks messages |
| `environment` | StoreKit's. TestFlight buys in the **sandbox** **[Apple, by A10]** | APNs'. TestFlight receives from **production** **[Apple]** | **must be two fields**, `store_environment` and `apns_environment`. One shared field is wrong for every TestFlight user |
| Outcome names | `Passed`, `Failed`, `Blocked`, `Inconclusive`, `NotExecuted` | the same type | same |

One link between them: a push may tell the app that access changed. It is a hint. The app then asks A10's route, and a payload never carries access itself.

## 7. What the owner must decide or provide

An Apple team with push on the App ID; two keys, made by a person; where they live; who is alerted; how long tokens, contents and receipts are kept; and whether to use a provider such as FCM or OneSignal instead. With a
provider, sections 1 and 5 still hold, and the key is then in the provider's account.

## Sources

Apple, read 29 December 2026:
[token-based connection](https://developer.apple.com/documentation/usernotifications/establishing-a-token-based-connection-to-apns) ·
[sending requests](https://developer.apple.com/documentation/usernotifications/sending-notification-requests-to-apns) ·
[responses](https://developer.apple.com/documentation/usernotifications/handling-notification-responses-from-apns) ·
[payload](https://developer.apple.com/documentation/usernotifications/generating-a-remote-notification) ·
[background updates](https://developer.apple.com/documentation/usernotifications/pushing-background-updates-to-your-app) ·
[troubleshooting](https://developer.apple.com/documentation/usernotifications/troubleshooting-push-notifications) ·
[metrics](https://developer.apple.com/documentation/usernotifications/viewing-the-status-of-push-notifications-using-metrics-and-apns) ·
[`aps-environment`](https://developer.apple.com/documentation/bundleresources/entitlements/aps-environment) ·
[widget pushes](https://developer.apple.com/documentation/widgetkit/updating-widgets-with-widgetkit-push-notifications) ·
[Live Activity pushes](https://developer.apple.com/documentation/activitykit/starting-and-updating-live-activities-with-activitykit-push-notifications) ·
[review guidelines](https://developer.apple.com/app-store/review/guidelines/).

**Not assessed:** nothing here was sent to APNs. Apple does not say whether a repeated `apns-id` is dropped; this contract assumes it is not. Apple's page writes the Live Activity suffix without a leading dot in one place and with one in
another; the troubleshooting page and the widget page use the dot.
