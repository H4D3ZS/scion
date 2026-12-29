# The backend half: App Store Server API and Notifications V2

A10, 2026-12-29. For an app's own backend, in any language. Nothing here was called: no key and no account exist. **[Apple]** marks
Apple's documentation, listed at the end; the rest is design. Read [storekit2-contract.md](storekit2-contract.md) first.

## Summary

- **The App Store is the truth. Your ledger is your copy of it. The phone is a messenger.** The server accepts signed facts from
  any of three routes and stores each once.
- **There is no receipt any more.** The brief asks for "receipt" handling. The current unit is a **signed transaction (JWS)**, the same string from the phone,
  the API and the notifications. New code should not touch app receipts, `verifyReceipt` or Notifications V1.
- **A `REFUND` or a `revocationDate` does not always end access.** In two documented cases ending it is wrong, and in a third Apple
  does not say. One of them is new this month.
- **Notifications can arrive 157 hours late, twice, and out of order.** Order by Apple's `signedDate`, never by arrival.
- **Scion's part is small:** hand the JWS to the app's API client and keep the outcome. **Never add a catalogue plugin for the App Store Server API.** Tier A plugins run in the app,
  and the key would ship inside it.

## 1. Who does what

| | Device | Backend |
|---|---|---|
| Show products and prices | yes, from StoreKit | may decide **which** ids to show |
| Take the purchase | yes; only StoreKit can | no |
| First check of the signature | StoreKit does it | checks again, independently |
| Decide access tied to an **account** | shows what the server said | **yes** |
| Decide access with no account | yes | not needed |
| Consumable balances | shows them | **yes.** StoreKit does not list finished consumables |
| Learn of renewals, refunds, revocations | when the app runs | at once, from notifications |
| Sign promotional and eligibility offers | asks, passes the JWS on | **yes**; needs the private key |
| Finish the transaction | after the server says "stored" | or here, with `Finish Transaction`. One of the two |
| Hold the In-App Purchase key (`.p8`) | **never** | in a secret store |

## 2. Calling Apple

| | |
|---|---|
| Production | `https://api.storekit.apple.com` |
| Sandbox | `https://api.storekit-sandbox.apple.com` |
| Note | Since May 2026 these replace the `…itunes.apple.com` hosts, which still work |
| Token | JWT, `ES256`, claims `iss`, `iat`, `exp` (60 minutes at most), `aud` = `appstoreconnect-v1`, `bid` |
| Key | The **In-App Purchase** key. Not the App Store Connect API key that `scion ship` uses (`ASC_*`) |
| Which host? | Read `environment` in the transaction. If unknown: production first, then sandbox on error `4040010` |
| Limits | Most calls 150 a second; refund history 10; set account token 20. Sandbox a tenth. On `429` obey `Retry-After`: **a UNIX time in milliseconds, not seconds to wait** |

**All [Apple].** Apple publishes a library for Swift, Java, Python and Node that signs, verifies and calls. For Rust backends there is a third-party
port: [third-party.md](third-party.md) §4.

### Endpoints

| Need | Endpoint | Use |
|---|---|---|
| **Must** | `GET /inApps/v1/transactions/{id}` | One transaction |
| **Must** | `GET /inApps/v2/history/{id}` | Everything a customer bought, paged by `revision` |
| **Must**, for subscriptions | `GET /inApps/v1/subscriptions/{id}` | Current state. 1 active, 2 expired, 3 billing retry, 4 grace, 5 revoked |
| **Must** | `POST /inApps/v1/notifications/history` | Catch up after an outage. 180 days, sandbox 30 |
| Should | `PUT /inApps/v1/transactions/{originalId}/appAccountToken` | Tie a purchase made **outside** the app, such as an offer code, to an account |
| Should | `GET /inApps/v2/refund/lookup/{id}` | Refunds you missed |
| Should | `POST /inApps/v1/transactions/{id}/finish` | Only if the server, not the app, finishes. New in April 2026 |
| Should | `POST /inApps/v1/notifications/test` | Prove the endpoint works |
| Support desk | `GET /inApps/v1/lookup/{orderId}` | From the customer's email receipt. **Production only** |
| Optional | `PUT /inApps/v2/transactions/consumption/{id}` | Answer a refund request. Only with the customer's consent, within 12 hours |
| Optional | `PUT /inApps/v1/subscriptions/extend/{originalId}` | Compensate for an outage |

## 3. Checking a signature

Do all of it, for `signedPayload` and again for the transaction and renewal strings inside it.

1. Three parts. `alg` must be `ES256`. **Refuse anything else**; never let the token choose.
2. `x5c` holds three certificates: signer, intermediate, root **[Apple]**. Compare the root with **your own pinned copy** of Apple's, not with the one you were sent.
3. Verify the chain. The intermediate carries `1.2.840.113635.100.6.2.1` **[Apple]**. The signer carries `1.2.840.113635.100.6.11.1`, as the Rust
   port checks (`chain_verifier.rs:36`); Apple's page names the section of its certificate policy instead.
4. Check validity dates and revocation. For an old stored string use the date it was signed.
5. Verify the signature. Only now parse the payload.
6. `bundleId` is yours. `appAppleId` is yours; it is absent in the sandbox. `environment` is one you accept here.

| Result | Outcome |
|---|---|
| All six hold | `Passed` |
| Any fails | `Failed`. Store nothing but a counter |
| Apple's revocation service does not answer | `Inconclusive`. Queue it. Do not grant on it |
| Signed by Xcode's test certificate | `Failed(WrongEnvironment)`, unless a developer's server pins that certificate |

**Accept the sandbox in production, in a separate ledger.** TestFlight buys in the sandbox **[Apple]**, and so does App Review
**[general knowledge]**. A server that refuses it gets the app rejected. One that mixes it grants real access for free.

## 4. Receiving notifications

- HTTPS, TLS 1.2. Apple's addresses are in `17.0.0.0/8`. The address is not proof; the signature is.
- `200` to `206` means "I have it". `4xx` or `5xx` asks for a retry: 1, 12, 24, 48 and 72 hours after the attempt before. **The sandbox tries once.**
- **Answer after storing, before working.** The unit of duplication is `notificationUUID` **[Apple]**.
- An unknown type is stored and answered `200`. Apple has added at least four types since March 2025.

### An idempotent handler

Three tables carry it. The unique keys do the work, not the code around them.

```
inbox        ( notification_uuid UNIQUE, signed_date, type, subtype, raw, processed_at )
transactions ( environment, transaction_id, UNIQUE(both), original_transaction_id, product_id,
               account, signed_date, expires, revoked_at, revocation_type, revocation_reason, bundle_product, raw )
effects      ( environment, transaction_id, kind, UNIQUE(all three) )      -- 'grant', 'clawback', 'reinstate:<uuid>'
```

```
POST /apple/notifications
    payload = verify(body.signedPayload)               failed       -> 400, count it
                                                       inconclusive -> 503, Apple retries
    INSERT payload INTO inbox ON CONFLICT DO NOTHING
    return 200                                         # the same answer for the first and the tenth copy

worker, for each unprocessed row, inside ONE database transaction:
    tx = verify(payload.data.signedTransactionInfo)    # absent for TEST, SUMMARY and others: mark processed
    lock (environment, tx.originalTransactionId)
    record(tx)
    mark the row processed

record(tx):                                            # also called by the claim route and by the sweep
    UPSERT INTO transactions
        ONLY IF the stored signed_date is missing or older than tx.signedDate
    if tx is a consumable and not revoked:
        INSERT ('grant') INTO effects ON CONFLICT DO NOTHING -> if inserted, add to the balance
    if tx is a consumable and revoked, and a 'grant' exists:  # refunded before we saw it: never granted
        INSERT ('clawback') …                                -> if inserted, subtract the refunded share
    recompute access(tx.originalTransactionId) from the rows, by §5
```

Why it holds:

- **Same notification twice:** the inbox key.
- **Same purchase by two routes:** the transaction key. The phone and the notification race every time.
- **Old news after new:** the `signed_date` guard. Retries alone can put 157 hours between them.
- **Crash halfway:** the grant and its marker are one database transaction. The row stays unprocessed.
- **Refund, then reversal:** a reversal needs its own effect, keyed by its notification, because it can happen after a clawback.

For subscriptions there is a simpler and stronger form: treat the notification as a **hint**, call `Get All Subscription Statuses`, and store the answer.
It costs one call for each event and removes the ordering question. Use it whenever something is unclear.

## 5. What each notification means for access

| Type and subtype | Access | Do |
|---|---|---|
| `SUBSCRIBED` (`INITIAL_BUY`, `RESUBSCRIBE`) | give | |
| `SUBSCRIBED` · `BUNDLE_PLAN_CHANGE` | keep | Moved into or out of a bundle |
| `ONE_TIME_CHARGE` | give | Consumable, non-consumable, non-renewing |
| `DID_RENEW`, also `BILLING_RECOVERY` | give | |
| `OFFER_REDEEMED` | keep | `UPGRADE` at once, `DOWNGRADE` at renewal |
| `DID_CHANGE_RENEWAL_PREF` · `UPGRADE` | change now | |
| `DID_CHANGE_RENEWAL_PREF` · `DOWNGRADE` or none | keep | Changes at renewal; none cancels a downgrade |
| `DID_CHANGE_RENEWAL_STATUS` | **keep** | Cancelling is not expiring |
| `DID_FAIL_TO_RENEW` · `GRACE_PERIOD` | **keep** | Ask the customer to fix the payment |
| `DID_FAIL_TO_RENEW`, no subtype | end | Apple retries for up to 60 days |
| `GRACE_PERIOD_EXPIRED` | end | The same |
| `EXPIRED` | end | |
| `EXPIRED` · `BUNDLE_PLAN_CHANGE` | **keep** | Left a bundle, continues alone |
| `REFUND`, `REVOKE` | see below | |
| `REFUND_REVERSED` | give back | |
| `REFUND_DECLINED`, `PRICE_INCREASE`, `RENEWAL_EXTENDED`, `RENEWAL_EXTENSION` | keep | Update dates |
| `CONSUMPTION_REQUEST` | keep | Answer only with consent |
| `RESCIND_CONSENT` | **end use** | A parent withdrew consent for the app itself. This needs a legal decision, not only code |
| `UNCLAIM_SEATS`, `METADATA_UPDATE`, `MIGRATION`, `PRICE_CHANGE`, `EXTERNAL_PURCHASE_TOKEN` | keep | Only for features left out of the first version. Store them and alert |
| `TEST`, or unknown | keep | Store and count |

**When a refund does not end access:**

1. **`revocationReason` is `2`.** The customer upgraded into a bundle and a replacement follows. Apple: "A server that ends a customer's access whenever it
   sees a transaction with a `revocationDate` cuts off a customer who just upgraded."
2. **`REFUND` with subtype `SEATS`.** Some seats were refunded, and there is no `revocationDate` until all are.
3. **`REFUND_PRORATED`.** Part of the price came back; `revocationPercentage` says how much. Apple does not say what access should follow. For a consumable take back that share. For the
   rest it is a product decision, written down before launch.

`ASSIGNMENT_REVOKE` and `FAMILY_REVOKE` end that person's access and nobody else's.

## 6. From the phone to the server

```
POST /store/transactions          { "jws": "…" }                    signed-in session required
  200  { "stored": true, "access": [ … ], "as_of": …, "version": 42 }
  409  { "reason": "belongs_to_another_account" }
  422  { "reason": "signature" | "environment" | "bundle" }
```

- **No idempotency key.** The `transactionId` inside the JWS is one. Sending it a hundred times is harmless, so the phone may retry freely.
- Then, and only then, the phone calls `finish`.
- **Account binding.** `appAccountToken` must equal the account of the session. If it is missing, the purchase came from outside the app: bind it with `Set App Account Token`. If it names
  someone else, answer `409` and let a person decide. Otherwise one subscription opens many accounts.
- Family-shared purchases cannot carry a token set by the server **[Apple]**. Bind them by the claim alone.
- `version` rises with each change. The phone ignores an answer older than the one it has.

| The phone sees | Outcome in Rust |
|---|---|
| `200` | `Passed`. Finish the transaction |
| `409`, `422` | `Failed`. Do not finish. Do not grant. Show a support path |
| no network, nothing sent | `Blocked(Offline)`. StoreKit offers the transaction again at the next launch |
| sent, no answer; or `5xx` | `Inconclusive`. Repeat |
| the app has no backend | `NotExecuted`. Device entitlements are all there is |

## 7. When they disagree

| Device | Server | Who is right | Action |
|---|---|---|---|
| has it | does not | usually the phone, minutes early | Send the JWS. The server answers |
| does not | has it | the server: bought elsewhere, or under another Apple Account | Give access. Do not call `sync()` for the customer |
| has it | revoked | the server | End access. The phone learns later |
| has it, sandbox | production ledger | neither | Never mix them |
| has it | bound to another account | nobody automatically | `409` |

**A sweep closes the gaps.** Daily: list notifications with `onlyFailures`, for the last few days. For each subscription that should have renewed and did not, ask for its status. After an outage: read
the notification history for the whole time. History shows the state **when each was sent**, so ask for the current state afterwards **[Apple]**.

**Do not count money from these fields.** Apple: `price` and `currency` are not for revenue recognition; App Store Connect's reports are the record.

## 8. Not assessed

- Any real response. **Blocked**: no key, no account, and the rules of this pass.
- Whether a retried notification keeps its original `signedDate`. The handler works either way.
- Accounting, tax, and what consent means in each country.

## Sources

**[Apple], read 29 December 2026:**
[App Store Server API](https://developer.apple.com/documentation/appstoreserverapi) and its [changelog](https://developer.apple.com/documentation/appstoreserverapi/app-store-server-api-changelog) (1.26, 16 December 2026) ·
[Tokens](https://developer.apple.com/documentation/appstoreserverapi/generating-json-web-tokens-for-api-requests) ·
[Rate limits](https://developer.apple.com/documentation/appstoreserverapi/identifying-rate-limits) ·
[JWS header](https://developer.apple.com/documentation/appstoreserverapi/jwsdecodedheader) ·
[Transaction payload](https://developer.apple.com/documentation/appstoreserverapi/jwstransactiondecodedpayload) ·
[revocationReason](https://developer.apple.com/documentation/appstoreserverapi/revocationreason) ·
[revocationType](https://developer.apple.com/documentation/appstoreserverapi/revocationtype) ·
[Finish Transaction](https://developer.apple.com/documentation/appstoreserverapi/finish-transaction) ·
[Set App Account Token](https://developer.apple.com/documentation/appstoreserverapi/set-app-account-token) ·
[Send Consumption Information](https://developer.apple.com/documentation/appstoreserverapi/send-consumption-information) ·
[Notification history](https://developer.apple.com/documentation/appstoreserverapi/get-notification-history) ·
[notificationType](https://developer.apple.com/documentation/appstoreservernotifications/notificationtype) ·
[subtype](https://developer.apple.com/documentation/appstoreservernotifications/subtype) ·
[Decoded payload](https://developer.apple.com/documentation/appstoreservernotifications/responsebodyv2decodedpayload) ·
[Responding and retries](https://developer.apple.com/documentation/appstoreservernotifications/responding-to-app-store-server-notifications) ·
[Enabling notifications](https://developer.apple.com/documentation/appstoreservernotifications/enabling-app-store-server-notifications) ·
[App Store Server Library](https://developer.apple.com/documentation/appstoreserverapi/simplifying-your-implementation-by-using-the-app-store-server-library)
