# Commerce on Apple platforms: what exists, and the order to build it

A10, 2026-12-29. Read at `32ec6c7`; `a268201` changed documents only. **Every row is code-read.** Nothing was built, run or bought.
Detail is in [storekit2-contract.md](storekit2-contract.md), [server-contract.md](server-contract.md),
[testing-and-sandbox.md](testing-and-sandbox.md) and [third-party.md](third-party.md).

**Classes.** *verified*: the code does it and a test in the tree covers it; I did not run the test. *partial*, *defective*, *missing* as they read. *delegated*: the app or another party does it, by design.
*unsupported*: cannot be expressed today, or deliberately refused.

## Result

| verified | partial | defective | missing | delegated | unsupported |
|---|---|---|---|---|---|
| 2 | 3 | 7 | 18 | 5 | 2 |

**No purchase can be made with Scion today, on any path.** The two verified rows are plumbing.

## 1. What exists

| Capability | Class | Evidence |
|---|---|---|
| Linking StoreKit in the generated Xcode project (`[ios] frameworks`) | verified | `xcode.rs:99`; `tests/release_tests.rs:1142`, `:1161` |
| Rust registry that reports a missing adapter | verified | `client.rs:55-61`, test `:148` |
| Merging a plugin's `Info.plist` keys and entitlements | partial | `ship.rs:1309`, `:1363`. Values are not checked against the profile (A12, S3) |
| Adding a vendor `.xcframework` | partial | Xcode path only: `xcode.rs:188`. The direct path drops it silently (A12, S2) |
| Catalogue entry `storekit2` | **defective** | `catalog.toml:76-99`. No `finish`, no `unfinished`, no renewal status, all untyped JSON. Nothing calls the native half (A14) |
| Mock for plugin tests | **defective** for commerce | An unscripted `purchase` answers `{"ok": true}`: `client.rs:120` |
| Retry advice | **defective** for commerce | `is_transient` marks an unclear purchase as worth retrying: `error.rs:40-46` |
| `scion plugin new` | **defective** | Writes `.swift` and `.kt` (`plugin.rs:1461-1462`), which `scion check` refuses (`check.rs:313`, `:768`). Not run |
| Tiers of `revenuecat`, `adapty`, `qonversion` | **defective** | Tier B, for vendor SDKs: `catalog.toml:24`, `:126`, `:178` |
| `lemon-squeezy` on iOS | **defective** | Licence keys to unlock software: `catalog.toml:366-377`, against guideline 3.1.1 |
| Policy advice to agents | **defective** | `scion docs --task` offers Stripe and in-app purchase plugins with no word on when each is allowed: `task_context.rs:236-246` |

## 2. StoreKit capabilities

Column **Swift**: *yes* needs ruling R1, one framework crate that carries Swift. *no* can start now.

| Capability | Class | Swift | Note |
|---|---|---|---|
| Typed products, orders, transactions, outcomes | missing | no | Pure Rust |
| Products with localized price | missing | yes | |
| Consumables | missing | yes | Needs `finish`, and a balance on the server |
| Non-consumables | missing | yes | |
| Auto-renewable subscriptions | missing | yes | |
| Non-renewing subscriptions | missing | yes | The end date is computed by the app |
| Introductory, promotional, win-back offers, offer codes | missing | yes | iOS 15, 15, 18, 16 |
| Pending and Ask to Buy | missing | yes | |
| Restore | missing | yes | A review requirement |
| Device verification | missing | yes | StoreKit does it. The adapter must not drop the reason |
| Renewal state, grace, retry | missing | yes | |
| Refund and revocation events | missing | yes | |
| Refund request, manage subscription | missing | yes | |
| Purchases started in the App Store | missing | yes | iOS 16.4. Also wants a launch hook |
| Entitlement model with its basis and date | missing | no | |
| Fake store on the virtual clock | missing | no | |
| Consumable history key, and other plist keys | partial | no | A plugin manifest can add them. No typed setting |
| `.storekit` file in the generated scheme | missing | no | `xcode.rs:525-549` |
| Guard: no fake store in a store build | missing | no | |
| Bundles, seats, 12-month plans, Advanced Commerce, external purchase | unsupported | | Left out on purpose. Data for bundles still passes through |
| Any of this from Windows or Linux without a prebuilt archive | unsupported | | Swift for iOS needs Apple's SDK |

## 3. Outside the app

| Capability | Class | Who |
|---|---|---|
| App Store Server API, Notifications V2, ledger | delegated | The app's backend, by [server-contract.md](server-contract.md) |
| Signing offers | delegated | The same |
| Products, prices, agreements, sandbox accounts | delegated | A person, in App Store Connect. Keep it so |
| RevenueCat | delegated | An app's choice; not bundled |
| Stripe: hosted page | delegated | The browser and the app's backend |

Apple Pay without a vendor is a further *missing* row, not counted above because it is not in-app purchase. It needs no Swift.

## 4. Order

Each step is useful alone, and each has a test that needs no account.

| # | Step | Blocked by | Done when |
|---|---|---|---|
| 1 | **Correct what misleads.** Two policy notes in `task_context.rs`, the tiers, `lemon-squeezy`, and `plugin new` against `check` | nothing | host tests, including one that runs `check` on a new plugin |
| 2 | **Types, `Outcome`, `FakeStore`, entitlement model.** No Swift | nothing; agree on `Outcome` with A14 and A13 | the scenario table in [testing-and-sandbox.md](testing-and-sandbox.md) §2 passes. Tier: headless |
| 3 | **The bridge in `scion-ios`** (A14's contract: asynchronous, one reply, host controller) | A14's design, workstream A2 | a small echo class, written in Rust with `define_class!`, answers through it. That proves it without StoreKit and without Swift |
| 4 | **Ask the owner for R1** | the owner | a written answer |
| 5 | **Adapter, first cut:** products, purchase, unfinished, finish, entitlements, restore, updates | 3, 4 | tested on macOS with `StoreKitTest`, and compiled for iOS |
| 6 | **Subscriptions:** status, grace, manage, refund events | 5 | the same |
| 7 | **Offers, purchase intents, offer codes** | 6 | the same |
| 8 | **Apple Pay through `objc2-pass-kit`** | 3 is not needed | compiled; sheet **blocked** on a device |
| 9 | **One sandbox pass by the owner** | account, phone | the list in [testing-and-sandbox.md](testing-and-sandbox.md) §5, one state for each line |

**If R1 is refused,** steps 1, 2, 3 and 8 stand, and step 5 becomes the old API with a mandatory backend.

Steps 5 to 7 cannot exceed *tested on macOS* here. "StoreKit works" is a sentence for after step 9.

## 5. Decisions for the owner

1. **R1: may a framework crate contain Swift?** This is not the question already pending, which is about Swift in apps. I recommend yes, one directory per crate.
2. **May a Mac-hosted `StoreKitTest` target run behind the lock?** No Simulator, no account, no download.
3. **What does a partial refund do?** A default for Scion's guide. I suggest: take back the share of a consumable, keep the rest.

## 6. Where the brief was off

| The brief | Evidence |
|---|---|
| The Swift ruling decides StoreKit | The pending text is about Swift in an app, for extensions (`SCION_FRAMEWORK_08_4_COMPLETION_REPORT.md:328`). An adapter in a Scion crate puts none there |
| "A verification that cannot run offline is `blocked`" | True of the **server's** check. StoreKit's own always answers `verified` or `unverified`, so it is `Passed` or `Failed` |
| "Idempotent receipt handling" | Receipts are the old model. The unit is a signed transaction |
| IAP is mandatory for digital goods | On the United States storefront an app may also link to another way to pay. Elsewhere only with Apple's entitlement |
| Purchase flows need a device with a sandbox account | Most do not. Only the ones in [testing-and-sandbox.md](testing-and-sandbox.md) §5 do |
| *(A14)* No RevenueCat crate exists | `revenuecat-rs` 1.2.6 does, unofficial |
| *(A14)* StoreKit waits for a launch hook | Reading `unfinished` at start makes a late listener safe. Only purchase intents want the hook |

## 7. Not assessed

- **No account:** every answer from Apple, signing with In-App Purchase, review.
- **No device or Simulator:** the sheet over a Scion screen, order of events at launch, interrupted purchases.
- **No builds:** whether Swift links into a Scion app by either path, and what it weighs. Whether `scion check` really refuses a new plugin.
- **No ruling:** R1, so the † parts of the contract are designs without a date.
