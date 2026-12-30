# The independent reading of purchases, and what became of each finding

30 December 2026. The reviewer read the package at one commit, and it was not ready to sell. Their text is below, without the
paths of their machine, in their order, with a state after each finding: *closed* with the test that failed before and passes now, *not a fault*, *blocked* or *open*.

## Independent reading of the commerce package, 30 December 2026, at `f3533bc3`

**Not ready to sell.** The signature checks and the "write down, then finish" rule hold up. The faults are where the phone meets the server, and no test ever joins the two real halves.
*Proved* means a throwaway test that asserts the right behaviour and fails.

## Critical
1. **With a server, spent coins come back.** *Proved.* `store/src/engine.rs:325`, `ledger.rs:275`. Buy 100, `store.spend("coins", 100)`, leave the app and return while owning anything: the claim's answer sets the balance back to 100, because nothing tells the server about the spending. Unlimited coins. Fix: with a server, `spend` goes through it (a route with a request id), or ends as *unsupported*.
   **State: *closed*.** joined.rs: `what_was_spent_stays_spent`, `a_spending_without_an_answer_is_not_taken_twice`, `two_phones_do_not_spend_the_same_coins`. Spending goes through the server, once for each id.
2. **An older server version number eats a purchase.** *Proved.* `ledger.rs:268`, `engine.rs:560-590`. The server is restored from a backup, or the example server restarts; its version is below the phone's. `hear` ignores the answer but returns `Ok`, so the phone counts nothing and still finishes. Paid, reads "Given", no coins, and the store never brings it again. Fix: `hear` says whether it took the answer; if not, stay `Confirming` and ask again.
   **State: *closed*.** joined.rs: `a_server_from_a_backup_is_told_again_and_eats_nothing`. There is no number of a version any more; the answer names what the server has, and what it lost is handed in again.
3. **A server that does not know the product says yes.** *Proved in both halves.* `store-server/src/book.rs:102`, `engine.rs:582`. A new app version sells `coins_500`, the server has the old catalogue: 200 with nothing for it. If the account has any other balance, the phone counts nothing and finishes. Fix: 503 when the catalogue lacks an item.
   **State: *closed*.** joined.rs: `a_server_with_an_old_catalogue_takes_nothing_it_does_not_know`; routes.rs: `a_product_that_this_server_does_not_know_comes_again`; scenarios.rs: `an_answer_that_does_not_name_the_purchase_finishes_nothing`.
4. **A subscription's status opens what was refused.** *Proved twice.* `engine.rs:518-530`, `Storekit2Plugin.swift:187`. (a) The server answers 409 (another account), then `look_at_statuses` learns "active" from the phone. (b) StoreKit calls the transaction unverified and `take` refuses it; the Swift drops that verdict from the status, so the status opens the door. Fix: pass `refused` along with a status, and learn a status only for a line that `take` accepted.
   **State: *closed*.** adapters.rs: `a_status_opens_nothing_that_was_not_believed`; joined.rs: `what_the_server_refuses_is_closed_also_when_it_says_so_late`; the Swift says why it doubts a status, checked with Apple's StoreKit.
5. **After a deferred downgrade at Play, the dear plan stays open.** *Proved.* `play/mod.rs:263-277`, `book.rs:104`. `Move::AtRenewal` from pro to basic; after the renewal Google's documentation shows two line items, the old one in the past, the new one in the future; the code gives the latest date to both. Fix: an end date for each item; skip an item without one.
   **State: *closed*.** routes.rs: `after_a_change_at_the_renewal_each_plan_has_its_own_end`; adapters.rs: `a_change_at_the_renewal_is_arranged_and_not_unclear`. Google: "two line items", the old one "with an expiryTime in the past" ([Subscriptions, Handle deferred replacement](https://developer.android.com/google/play/billing/subscriptions#handle-deferred-replacement)). A real change is *blocked* on a Play account.
6. **The phone can only hear the server by handing in a purchase.** *Proved.* `store/src/server.rs:10`. Play stops listing a refunded unlock, so there is nothing to claim and it stays open for good although the server knows. On a new phone 500 coins on the server show as 0, also after Restore; a purchase of the other platform never opens here. Fix: a "what does this account have" request, at start, on return and on restore.
   **State: *closed*.** joined.rs: `a_new_phone_and_the_other_platform_have_what_the_account_has`, `a_refund_that_only_the_server_heard_of_closes_the_door`, `nobody_reads_that_there_is_nothing_while_nobody_could_say`.

## Major
7. **An account id in capitals gets 409.** *Proved.* `book.rs:62`. Apple's notification arrives first and stores the owner in small letters; the claim compares exactly. Fix: compare without case.
   **State: *closed*.** routes.rs: `an_account_in_capitals_is_the_same_account`.
8. **An old genuine Apple purchase gets 422 for good** once its signing certificate has expired: a claim is checked at `At::Now`. *Proved with a test chain.* `route.rs:70`. Apple's own library uses the signing date when online checks are off. Not known: how often StoreKit signs again. Fix: `At::Signed` for claims.
   **State: *closed*.** routes.rs: `an_old_genuine_transaction_outlives_the_certificate_that_signed_it`. Apple's library: `effectiveDate = enableOnlineChecks ? new Date() : signedDate` ([jws_verification.ts](https://github.com/apple/app-store-server-library-node/blob/main/jws_verification.ts), line 241). How often StoreKit signs again stays *blocked*: only a phone with an old purchase tells.
9. **A late 409 takes nothing back.** *Proved.* `engine.rs:564`. With the server offline the phone opens an unlock; the later refusal leaves it open. Fix: withdraw what `learn_from` gave.
   **State: *closed*.** joined.rs: `what_opened_offline_and_was_refused_later_closes`.
10. **RevenueCat: a refunded unlock stays open.** *Proved.* `revenuecat/src/lib.rs:105`. Stored twice, and only one copy hears "inactive". Fix: only the entitlement opens an unlock.
   **State: *closed*.** revenuecat/tests/store.rs: `an_unlock_that_revenuecat_calls_inactive_is_closed`.
11. **Partial refunds at Play are lost.** *Proved.* `play/mod.rs:161, 310`. Two of three packs refunded with `take_share`: still 300 coins. Google gives `refundableQuantity`; nobody reads it.
   **State: *closed*.** routes.rs: `packs_that_play_paid_back_are_taken_if_the_app_says_so`. By the owner's ruling nothing is taken back unless `partial_refund` says so.
12. **Two plans of one Play product.** *Both proved.* `catalog.rs:122`, `engine.rs:488`. If they open different things the catalogue accepts it and buying `pro` opens `basic`. If the answer for the second plan is lost, the purchase is found and given, yet reported as unclear for ever. Fix: refuse different `opens`; compare by store id.
   **State: *closed*.** catalog.rs: `a_purchase_means_one_line`; scenarios.rs: `a_lost_answer_for_the_second_plan_of_a_product_is_found`. A server also hears which plan it is.
13. **An app cannot change a plan at Play.** *Read.* `shop.rs:152`, `ledger.rs:345`. `Order::replaces` needs the old token, and `Store` has no way to give it; buying another product without it leaves two subscriptions running. Fix: `Store::change_plan(product, Move)`.
   **State: *closed*.** `Store::change_plan`. scenarios.rs: `a_second_plan_at_play_is_not_bought_beside_the_first`; joined.rs: `a_change_of_plan_leaves_one_subscription`.
14. **The book belongs to the phone and not to an account.** *Read.* `engine.rs:148`, `paywall.rs:408`. After A signs out, B has A's access and coins. The ready paywall never names an account, so the first to claim a purchase owns it. Fix: an account in `Setup`, and a book for each.
   **State: *closed*.** `Setup::account` and `Store::sign_in`, a book for each. scenarios.rs: `each_account_has_a_book_of_its_own`; joined.rs: `two_accounts_on_one_phone_have_their_own`, `a_session_of_somebody_else_gets_nothing`, `what_waits_for_one_account_is_not_given_to_the_next`.
15. **"You were not charged" after a charge.** *Proved.* `engine.rs:579`, `paywall.rs:117`. The app's `deliver` fails with, say, *offline*, and the paywall says so in red. Fix: turn every `deliver` error into `NotStored`.
   **State: *closed*.** scenarios.rs: `a_delivery_that_failed_is_no_purchase_that_failed`.
16. **`deliver` runs far more often than documented.** *Proved.* `engine.rs:24, 578`. It says twice, after a crash; 4 calls were counted in one run. It is also reached for refunded and suspended purchases (*read*). Fix: skip what the book has; pass refunds separately.
   **State: *closed*.** scenarios.rs: `the_app_delivers_once_and_hears_of_a_refund_as_one`; refunds go to `Setup::take_back`.
17. **Apple refunds made while the app was closed can be missed.** *Read.* `Storekit2Plugin.swift:172`. The adapter never asks `Transaction.latest(for:)`, which Apple documents as returning refunded purchases, finished consumables included. That contradicts the guide, which rests on Xcode's test world. Fix: ask it for each product at start; correct the guide.
   **State: *closed*.** adapters.rs: `a_refund_while_the_app_was_closed_is_found_in_the_history`. Apple: the history has "finished consumables that are refunded or revoked" ([Transaction.all](https://developer.apple.com/documentation/storekit/transaction/all)). It is asked in place of `latest(for:)`, which has one for each product. The guide is corrected. Xcode's own world did not list one, so what the App Store lists is *blocked* on a sandbox account.
18. **One unreadable Apple message silences the rest.** *Proved.* `storekit2/src/lib.rs:76`, `engine.rs:422`. One bad transaction empties the whole list; one bad status ends the event stream until the app restarts, with no log. Fix: skip the bad one; listen again.
   **State: *closed*.** adapters.rs: `one_that_cannot_be_read_does_not_silence_the_rest`, `a_stream_that_broke_is_opened_again`.
19. **SCION031 misses the fake store** in `crates/features/home`, where `scion new` puts screens, and with single quotes. *Proved.* `commerce.rs:47, 85`. Fix: read workspace members with a TOML parser.
   **State: *closed*.** store_tests.rs: `the_fake_store_is_found_wherever_and_however_it_is_written`, `a_workspace_that_cargo_cannot_read_is_not_called_clean`. Cargo reads the manifests now, and the receipt says what was looked at. The reviewer's own control had failed; the finding was confirmed with the built tool.

## Minor
20. Restore in which everything was refused reports `Ok(1)` and shows no note. *Proved.* `engine.rs:290`
   **State: *closed*.** joined.rs and scenarios.rs: a restore in which everything was refused ends as that, with a note of its own.
21. A TestFlight purchase stays open in the App Store version on that phone. *Proved.* The facts have no environment.
   **State: *closed*.** scenarios.rs: `what_was_bought_in_a_test_world_opens_nothing_in_the_real_one`. That a TestFlight copy says so by the name of its receipt is read and not seen: *blocked* on a phone.
22. `RESCIND_CONSENT` is answered "stored", while access stays and the server's developer is not told. *Proved.* `route.rs:119`
   **State: *closed*.** routes.rs: `what_no_code_can_decide_waits_for_a_person`. The notification has no purchase in it and names the customer's app ([notificationType](https://developer.apple.com/documentation/appstoreservernotifications/notificationtype), [appData](https://developer.apple.com/documentation/appstoreservernotifications/appdata)). Access is not ended by itself: what a withdrawn consent means for an account is a question of law, and it waits in `Book::matters`.
23. Unsigned Pub/Sub posts: a forged test message with a guessed id makes the real refund with that id be ignored. *Proved.* The guide does not mention checking Google's token. Fix: do not remember ids of messages that ask Google nothing.
   **State: *closed*.** routes.rs: `a_forged_push_does_not_swallow_a_refund`. No number of a message is remembered at all. The guide says how to check Google's token.
24. Stripe's webhook accepts an empty secret, so an unset variable lets anybody forge "paid". *Proved.* Refuse it.
   **State: *closed*.** stripe.rs: `stripe_is_believed_and_nobody_else`.
25. A deferred plan change that worked ends as "Play named another purchase", inconclusive. *Proved.* `play.rs:100`
   **State: *closed*.** adapters.rs: `a_change_at_the_renewal_is_arranged_and_not_unclear`; it ends as `Bought::Later`.
26. The paywall takes the first Play offer and assumes Play filtered them. Google does not evaluate "developer determined" offers, so everybody may get that discount. *Read.* It also breaks "Scion never picks between two prices".
   **State: *closed*.** paywall.rs: `an_offer_of_play_is_taken_only_by_its_name`. Google: "Google Play does not evaluate any eligibility criteria" for developer determined offers ([Understanding subscriptions](https://support.google.com/googleplay/android-developer/answer/12154973)). An offer is taken only if `scion.toml` names it.
27. Purchase tokens are printed in full by `Debug` of `Claim`, `Notice`, `Call` and `PlayPurchase`. *Read.*
   **State: *closed*.** claim.rs: `a_token_is_not_printed`; play.rs and routes.rs: `what_opens_a_purchase_is_not_printed`.
28. `Desk::answer` has no limit on the body, and the inbox of ids grows for ever. *Read.*
   **State: *closed*.** routes.rs: `nobody_sends_this_server_a_novel`. The list of messages is gone, because taking one in twice changes nothing.

## Tests that prove less than their name
- `nothing_is_finished_before_the_server_has_it` uses an empty answer that the real server gives only when it knows nothing. **One test with the real `Desk` behind the real `Store` would have caught 1, 3 and 6.**
- `a_cancelled_purchase_at_play_is_looked_up` counts the lookups and never shows that a found purchase is given.

## Tried and could not break
Apple's signature: algorithm, pinned root, both purposes, the third certificate being ignored. Renewal or notification text sent as a transaction; another app's bundle; sandbox against production in the server's book. Stripe's signature, age and constant-time comparison, given a real secret. Double grants from sheet, event, restart and server, a crash before or after the write included. A full disk, a locked Keychain, an Android backup restored on another phone. Refund before purchase, twice, reversed or late at Apple; an upgrade into a bundle. Pending purchases, multi-quantity and the acknowledgement deadlines at Play. An old Play token after an upgrade. The fake store in a release build without its feature: not compiled. An app that sells nothing: no template or framework crate depends on the store crates; only the CLI has the small contract crate.

## Not looked at
Any real store, account, phone, emulator or Simulator. The Swift, Java and Catalyst suites were not run again. Whether the Play connection can hang if the service drops during setup (`PlayBillingPlugin.java:171`): it looks possible. `singleTask` closing Play's screen. `ScionBridge.swift`, download size in numbers, tax or regional rules.

**State of the Play connection: it was so, and is *closed*.** The JVM suite: `a_service_that_goes_away_while_it_connects_ends_all_who_wait`.
`singleTask` stays *blocked*: only Play's own screen on a phone tells. The three suites were run again on the corrected code.

Order the reviewer would correct them in: 1 to 4 and 6 together, since they are one contract between phone and server, starting with the joined test. Then 5, 7, 13 and 14.
