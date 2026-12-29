# Reference application architecture audit

Audited at `6bed49e`, by reading source only. Nothing was built, run or tested, so no finding here rests on an observed run. Where a finding says "static proof", the framework code that makes it true is cited beside it.

- **Finance** = `examples/scion-finance/` (spec: `docs/FINANCE_LAB_SPEC.md`)
- **Travel** = `examples/scion-travel/` (spec: `docs/TRAVEL_LAB_SPEC.md`)
- Paths below are relative to each app's `src/` unless they start with `tests/`, `crates/` or `docs/`.

## Verdict

Neither application follows the target architecture. Both have two real layers:

1. `data.rs`: plain entities that depend only on `serde`. This part is sound.
2. Everything else: screens that read, calculate, validate, mutate, persist and navigate through one global `Store`.

There is no application layer, no view model, no repository interface and no typed error in either app. The folders suggest layers that the code does not have.

This has already produced wrong behaviour. The most serious cases:

| # | What is wrong | Finding |
|---|---|---|
| 1 | Finance: the passcode lock can be turned off without the current passcode, which the spec requires | F-1 |
| 2 | Finance: a non-monthly budget is "fine" and "over" on the same card, and the overspend is printed as `$0.00` | F-2 |
| 3 | Finance: editing a recurring transaction silently makes it non-recurring | F-3 |
| 4 | Finance: applying a filter does not refresh the ledger; changing month does not refresh Insights; picking a day does not refresh the agenda | F-4 |
| 5 | Travel: the filter is stored and counted, but no screen ever applies it | T-1 |
| 6 | Travel: moving a journey's start date leaves all its days on the old dates | T-2 |
| 7 | Both: a save that cannot be decoded is replaced by generated data and overwritten; failed writes are discarded | S-6 |

### Findings by classification

| Classification | Count | Findings |
|---|---|---|
| COMPLIANT | 4 | S-1, S-11, S-12, S-15 |
| DEFECTIVE | 22 | S-2, S-3, S-4, S-5, S-6, S-7, S-8, F-1 to F-8, T-1 to T-7 |
| PARTIALLY-IMPLEMENTED | 5 | S-9, S-10, S-13, F-9, T-8 |
| UNVERIFIED | 2 | S-14, S-16 |

`S` = both apps, `F` = Finance, `T` = Travel.

---

## 1. Finance Lab: module map

Line counts exclude `#[cfg(test)]` modules.

| Module | Lines | What it actually contains | Layer(s) it belongs to |
|---|---|---|---|
| `data.rs` | 880 | Entities, calendar arithmetic (`Day`), a few entity rules (`Goal::progress`, `Recurring::monthly_cost`), the persisted `Ledger` document, and the fixture generator. Also SF Symbol names and hex colours (`Category::color`, :189) | Domain + Data (fixtures) + some Presentation |
| `store.rs` | 661 | Reactive signal, persistence, save versioning, every query, every mutation, and the pure rules `Filter`, `SearchResults`, `Pace`, `pace()` | Domain + Application + Data + UI state, all in one |
| `format.rs` | 122 | Numbers and dates to strings. Pure | Presentation (formatting) |
| `routes.rs` | 206 | Route enum, addresses, titles, tabs, and which screens rebuild on data change (`follows_the_ledger`, :70) | Navigation + UI logic |
| `ui.rs` | 321 | The `App` handle, shared widgets, and the budget warning threshold (:294) | Presentation + UI state + one domain rule |
| `lib.rs` | 154 | Composition root, `ACCESS` gate global, `TODAY` clock global | Composition + Infrastructure (clock) |
| `screens/mod.rs` | 90 | Route to screen dispatch, rebuild policy, page shells | Presentation |
| `screens/onboarding.rs` | 301 | Screens 1 to 5, **plus the whole passcode policy** | Presentation + Application + Domain |
| `screens/dashboard.rs` | 515 | Screens 6 to 8, plus budget ranking and income share | Presentation + Domain |
| `screens/accounts.rs` | 264 | Screens 9 to 11, plus subtotals, money parsing, liability sign rule | Presentation + Application + Domain |
| `screens/transactions.rs` | 531 | Screens 12 to 15, plus filter construction, money parsing, entity construction | Presentation + Application + Domain |
| `screens/analytics.rs` | 331 | Screens 16 to 18, plus averages, merchant totals, cash flow totals | Presentation + Domain |
| `screens/budgets.rs` | 377 | Screens 19 to 21, plus totals, projection, over-limit decisions | Presentation + Application + Domain |
| `screens/goals.rs` | 404 | Screens 22 to 25, plus the monthly saving plan | Presentation + Application + Domain |
| `screens/profile.rs` | 137 | Screen 26, plus appearance and currency workflows | Presentation + Application |

### Finance: real dependency graph

```text
data            -> serde                                              data.rs:7
format          -> data                                               format.rs:3
routes          -> data, scion::prelude::Route                        routes.rs:3,5
store           -> data, scion::prelude::*, scion::storage            store.rs:13-16
ui              -> data, format, routes, store, scion::prelude::*     ui.rs:10-15
screens/mod     -> routes, ui, store (via App), scion::prelude::*     screens/mod.rs:3-6,30
screens/*       -> data, format, routes, ui, scion::prelude::*
screens/*       -> store     Filter, pace, Store by name in accounts:8, analytics:8,
                             budgets:8, dashboard:8, transactions:12,368;
                             through `app.store` everywhere else
screens/onboarding -> crate root (`unlock`)                           onboarding.rs:9
screens/profile    -> screens/onboarding                              profile.rs:17
crate root      -> data, routes, store, ui, screens, scion::prelude::*  lib.rs:20-32
```

- **Cycle:** crate root -> `screens` -> crate root, through `unlock()`.
- **Missing edges:** nothing depends on an interface, because there are none.

## 2. Travel Lab: module map

| Module | Lines | What it actually contains | Layer(s) it belongs to |
|---|---|---|---|
| `data.rs` | 1,265 | Entities, `Day`, interest bit masks "so a screen can hold it in a plain `Signal`" (:276), the persisted `Atlas`, and the entire world catalogue | Domain + Data (catalogue) + some Presentation |
| `store.rs` | 754 | Same mixture as Finance, plus `describe()` which returns image seeds (:654) | Domain + Application + Data + UI state |
| `format.rs` | 190 | Pure formatting and unit conversion | Presentation (formatting) |
| `media.rs` | 200 | PNG generation and **filesystem writes** (:25-35), captions, alt text | Infrastructure + Presentation |
| `routes.rs` | 207 | Route enum, addresses, titles, tabs, rebuild policy (:67) | Navigation + UI logic |
| `ui.rs` | 430 | `App` handle, widgets, `App::open` navigation (:56), save workflow (:226) | Presentation + UI state + Application |
| `lib.rs` | 172 | Composition root, `ACCESS` and `TODAY` globals | Composition + Infrastructure (clock) |
| `screens/mod.rs` | 232 | Dispatch, rebuild policy, page shells | Presentation |
| `screens/onboarding.rs` | 203 | Screens 1 to 2, plus the "at least one interest" rule | Presentation + Application + Domain |
| `screens/discover.rs` | 548 | Screens 3 to 7, plus filter construction | Presentation + Application |
| `screens/places.rs` | 577 | Screens 8 to 12 | Presentation (closest to clean) |
| `screens/saved.rs` | 328 | Screens 13 to 15, plus list naming rules | Presentation + Application |
| `screens/journeys.rs` | 711 | Screens 16 to 22, plus the budget calculation and journey editing | Presentation + Application + Domain |
| `screens/system.rs` | 439 | Screens 23 to 26, plus badge rules, expiry urgency, reset workflow | Presentation + Application + Domain |

### Travel: real dependency graph

```text
data            -> serde (`media` appears only in a doc link, :5)     data.rs:8
format          -> data                                               format.rs:3
routes          -> scion::prelude::Route                              routes.rs:3
media           -> std::env, std::fs                                  media.rs:30-32
store           -> data, scion::prelude::*, scion::storage            store.rs:10-14
ui              -> data, format, media, routes, store, scion::prelude::*  ui.rs:9-15
screens/mod     -> routes, ui, store (via App), scion::prelude::*     screens/mod.rs:3-6,27
screens/*       -> data, routes, ui, scion::prelude::*
screens/*       -> format    all except onboarding and saved
screens/*       -> store     Filter (discover:8), pace_of (journeys:11);
                             through `app.store` everywhere else
screens/places  -> media (reaches std::fs)                            places.rs:7,408
screens/onboarding -> crate root (`begin`)                            onboarding.rs:5
screens/system     -> crate root (`restart`)                          system.rs:9
crate root      -> data, routes, store, ui, screens, scion::prelude::*  lib.rs:25-38
```

- **Cycle:** the same crate root <-> `screens` cycle.
- **Rendering reaches the disk:** `ui::plate` -> `media::plate_url` -> `std::fs::write` (T-6).

---

## 3. Findings common to both apps

### S-1. Entities do not depend on the UI or on storage. COMPLIANT

*Question 2.* `data.rs` imports only `serde` in both apps (Finance :7, Travel :8). It has no `scion` import, no I/O and no signals. Entity rules on it can be tested directly, and are.

Two impurities do not break the dependency rule but do put presentation in the entities:

- Symbol names and packed colours: Finance :53, :170, :189, :531; Travel :125, :177, :264.
- Finished sentences with figures baked in: `"$59.00 will leave Everyday"` (Finance :853) stays in dollars when the profile currency is EUR. Travel's country summary does the same with a daily cost (:1005-1011).

### S-2. The rest of the domain is inside a module coupled to the UI runtime and the disk. DEFECTIVE

*Questions 1 and 2.* `store.rs` imports `scion::prelude::*` **and** `scion::storage` (Finance :13-14, Travel :10-11). It also holds the business queries:

- Finance: `net_worth` :165, `spending_by_category` :201, `balance_history` :259, `monthly_commitments` :332.
- Travel: `feature` :246, `near_home` :270, `next_journey` :479.

These need only a `&Ledger` or `&Atlas`, but are methods on a handle made of `Signal`s. Every constructor takes `&UiContext` (Finance :42, :72, :88; Travel :43, :73, :89).

`Filter::matches`, `pace` and `pace_of` are already pure functions, and are in the same file only by placement.

**Consequence:** the net worth calculation cannot be called without a `Runtime`. The rules cannot move to a shared crate, a server or a background task without the UI framework.

### S-3. There are no repository interfaces. DEFECTIVE

*Question 7.* Neither app declares a trait. The only `impl Trait for` lines are `RouteTrait` and `Default` (Finance `routes.rs:135`, `data.rs:604`; Travel `routes.rs:130`, `data.rs:652`). The concrete `Store` is a public field of `App` (`ui.rs:21` in both).

The one variation point is a path sentinel: `None` means the default directory, and an *empty* path means "do not save" (Finance `store.rs:97-103`, Travel `store.rs:98-104`).

**Consequence:** a failing, slow or remote store cannot be substituted. "The disk is full" is not a testable state. Adding a backend means rewriting `Store` and its callers.

### S-4. There is no application layer; tap handlers are the use cases. DEFECTIVE

*Question 6.* No type or function is named as a use case, command or query. The nearest thing is a method on `Store`, which covers only the mutation step.

There are 22 mutation call sites in Finance's screens, and 28 in Travel (27 in screens, plus `ui.rs:227`). These handlers run a multi-step workflow inline:

| Finance handler | Steps performed inline |
|---|---|
| `transactions.rs:466-492` | validate, parse money, decide sign, map account, build entity, choose add or edit, save, toast, navigate |
| `accounts.rs:237-255` | validate, parse money, apply liability sign, build entity, save, toast, navigate |
| `budgets.rs:345-364` | validate, check uniqueness, parse money, build entity, save, toast, navigate |
| `onboarding.rs:263-292` | the full passcode change and disable policy |
| `onboarding.rs:158-174` | check PIN, write three profile fields, save, open global gate, refresh gate, navigate |
| `onboarding.rs:213-223` | compare PIN, open gate or fail and animate |
| `transactions.rs:233-257` | build the filter: categories, money, date band |
| Others | `onboarding.rs:115-128`, `goals.rs:186-196`, `transactions.rs:356-361`, `transactions.rs:516-523`, `budgets.rs:369-374`, `profile.rs:123-128` |

| Travel handler | Steps performed inline |
|---|---|
| `journeys.rs:473-499` | validate, parse, convert dates, branch between edit and create, toast, navigate |
| `journeys.rs:411-423` | validate, check choice, compute minute of day, save, toast, navigate |
| `onboarding.rs:182-201` | validate, decode mask, write five fields, open gate, refresh, navigate |
| `system.rs:248-254` | reset world, clear onboarding, close global gate, refresh gate, toast |
| Others | `journeys.rs:585-593`, `system.rs:211-221`, `system.rs:385-395`, `saved.rs:149-159`, `saved.rs:201-207`, `saved.rs:312-316` |

**Consequence:** none of these workflows can run without mounting a screen and tapping it. A second entry point (deep link, widget, notification action) would have to copy the steps. F-1, F-3, T-2 and T-3 are all errors in inline workflows.

### S-5. Screens control persistence. DEFECTIVE

*Question 5.* No screen calls `scion::storage` or `KvStore` directly. That boundary holds. But Finance's screens call `store.save()` explicitly **17 times**:

- `transactions.rs` :99, :358, :489, :519
- `onboarding.rs` :126, :170, :270, :289
- `goals.rs` :192, :339, :344
- `profile.rs` :59, :76, :125
- `budgets.rs` :361, :371
- `accounts.rs` :252

**All 17 are redundant**, because `Store::update` already saves (`store.rs:130-136`) and `save` is documented as "Called for you by every change" (:105). Travel's screens make no such call.

One `save()` makes two `KvStore::set` calls (`store.rs:109-110`). Each `set` reads, parses, re-serializes and rewrites the whole file (`crates/scion-platform/src/storage.rs:97-112`). A Finance tap with a redundant save therefore does **four full read-and-rewrite cycles** instead of two, synchronously in the tap handler.

Screens also read the raw document with `store.with(..)`:

- Finance: `profile.rs:21`, `transactions.rs:141,376`, `goals.rs:14,296`, `dashboard.rs:157,429`
- Travel: `discover.rs:438`

**Consequence:** presentation code depends on the persisted schema and on when it is written. A contributor cannot tell from a screen whether `save()` matters.

### S-6. Errors are discarded, and a save that cannot be decoded is overwritten. DEFECTIVE

*Question 8.* There is no `Result`, no error enum and no string error in either app's non-test source. Panics are not the problem:

| Non-test source | `unwrap()` | `expect(` | `panic!` / `unreachable!` / `todo!` |
|---|---|---|---|
| Every module in both apps | 0 | 0 | 0 |

| Test modules inside `src/` | `unwrap()` | `expect(` |
|---|---|---|
| Finance `store.rs` | 14 | 0 |
| Travel `store.rs` | 0 | 17 |
| Travel `media.rs` | 0 | 1 |

The framework returns a typed `StorageError` (`crates/scion-platform/src/storage.rs:17`), and both apps throw it away:

- **Reads:** `.ok().flatten()` turns every error into "no save" (Finance `store.rs:44-46`, Travel `store.rs:45-47`).
- **Writes:** `let _ = kv.set(..)` (Finance `store.rs:109-110`, Travel `store.rs:110-111`; also Travel `media.rs:32`).

**Data loss path (static proof):** if the stored document no longer deserializes, for example after a field is added without raising `VERSION`, then `get` returns an error, `load` substitutes a generated world, and `store.save()` writes it over the user's data (Finance `store.rs:48-53`, Travel `store.rs:49-54`). Raising `VERSION` has the same effect, because there is no migration.

If the whole file is unparseable, `set` also fails at its own read (`storage.rs:109`). The app then runs normally and never saves again.

**Consequence:** "Saved", "Added" and "Paid in" toasts appear whether or not anything was written. No test covers a failed read or write, and with S-3 none can be written at the application level.

### S-7. There is no view model; every screen receives the whole application. DEFECTIVE

*Question 4.* `App` is a `Copy` struct with eight public fields (`ui.rs:18` in both): the store, router, theme, toasts and four global signals. It is created once (Finance `lib.rs:99`, Travel `lib.rs:112`) and passed by value to every screen as `fn screen(cx, app)`.

- **Shared screen state** lives in `App`: `filter`, `month`, `query`, `confirm_delete` in Finance; `filter`, `query`, `compare`, `filing` in Travel.
- **Local screen state** is raw signals created in the screen body: 33 `create_signal` calls and 11 `Field::new` in Finance's screens, 36 and 8 in Travel's.
- **Store calls from screens:** 119 in Finance, 98 in Travel.

The framework already provides the missing piece. `Bloc` is a pure reducer with typed events (`crates/scion-core/src/store.rs:44`), and the repository's own guide points business logic to it (`skills/scion/SKILL.md:188`). Two small demos use it; neither reference app does.

**Consequence:** no signature says what a screen reads or changes. "Which screens modify the filter?" needs a full-text search. Screen state cannot be tested without a UI tree.

### S-8. The gate and the clock are process-wide globals, and the clock never advances. DEFECTIVE

*Questions 4 and 10.*

- **Gate:** `static ACCESS: AtomicBool` (Finance `lib.rs:37`, Travel `lib.rs:43`) duplicates `profile.onboarded` and `profile.lock`. Handlers must update both and then call `refresh_gate()`. The shell tests need a mutex because of it (`tests/shell.rs:23` Finance, `:26` Travel).
- **Clock:** `TODAY` is hard-coded to 12 December 2026 (Finance `lib.rs:42`, Travel `lib.rs:48`). `set_today` is called only from tests, and `build_app` uses the constant.

**Consequence:** in a shipped build every countdown, due date, budget pace and expiry is fixed on one day forever. A fixed date suits screenshots, but here it is the production path. No clock interface exists to replace it.

### S-9. Navigation has one route table, but every handler decides where to go. PARTIALLY-IMPLEMENTED

*Question 10.* `routes.rs` owns the route enum, addresses, titles and tabs, and round-trips are tested. That part is good.

Decisions are scattered: about 45 navigation calls in Finance and 49 in Travel, inside screens and shared widgets. Reusable rows navigate by themselves (Finance `ui.rs:163,244,286`; Travel `ui.rs:56-62`).

Three specific problems:

- **A display label is an address.** Finance builds `category/{label}` and parses it back (`routes.rs:156,202`, `data.rs:214`). Renaming or translating "Dining" breaks saved routes. `spending_by_category` also groups totals by that label (`store.rs:202-205`).
- **Rebuild policy is in the route enum** (`follows_the_ledger`, `follows_the_atlas`). A screen author must know to edit another file.
- **Reachability is tested by searching source text** for `push(Route::X` (`tests/screens.rs:242` Finance, `:148` Travel). A call in dead code passes; a call through a helper fails.

**Consequence:** a flow such as onboarding cannot be read or tested in one place. A row cannot be reused with a different destination.

### S-10. Validation exists per field, but rules are not shared or complete. PARTIALLY-IMPLEMENTED

*Question 3.* Both apps use the framework's `Rule`, `Field` and `Form` consistently, and forms do block invalid submission. The rules are declared inline in each screen, so:

- Nothing stops a caller outside the form from storing invalid data. `Store` methods validate nothing.
- The same rule differs between entry points (T-3).
- **Finance accepts `inf`, `nan` and `1e30` as money.** `Rule::number` accepts any `f64` that parses (`crates/scion-ui/src/validate.rs:122,130`). `inf` becomes `i64::MAX` in the cast (`transactions.rs:470`, `accounts.rs:241`, `goals.rs:190`, `budgets.rs:357`). Adding it to a positive balance overflows (`store.rs:387`): a panic in a debug build, a wrapped negative balance in release. Travel sets a maximum (`journeys.rs:447`); Finance does not.

**Consequence:** the domain has no invariants of its own. Correct data depends on every form being complete.

### S-11. Direct storage access is confined to one module. COMPLIANT

*Question 5.* All `scion::storage` use is in `store.rs` (Finance :14, :43-110; Travel :11, :44-111). No screen opens a file or a key-value store for user data. S-5 is about screens controlling *when* saving happens, and T-6 is about image files.

### S-12. Entities and formatting are testable without any runtime. COMPLIANT

*Question 11.* Verified by reading the tests. These build no `Runtime`:

- **Finance:** `data.rs` (4 tests), `format.rs` (4), `routes.rs` (2), and the `pace` test (`store.rs:766`).
- **Travel:** `data.rs` (3), `format.rs` (6), `media.rs` (4), `routes.rs` (3).

### S-13. Tests cover rules in the store, not the rules in the screens. PARTIALLY-IMPLEMENTED

*Question 11.* Does any test exercise business rules without a UI tree? **Yes**, at two levels: the pure tests in S-12, and store tests that need a `Runtime` but create no nodes.

| Tests | Finance | Travel | What they exercise |
|---|---|---|---|
| Pure unit tests | 11 | 16 | Entities, calendar, formatting, routes, image generation |
| Store tests in `store.rs` | 9 | 9 | Queries and mutations, through a `Runtime`, no nodes |
| `tests/screens.rs` | 9 | 9 | Layout, contrast, targets. Finance has 3 store-only tests here (:160, :195, :214) |
| `tests/workflows.rs` | 6 | 17 | Taps and typing on a mounted tree. One store-only restart test each |
| `tests/shell.rs` | 3 | 6 | Dock, insets, gate |
| `tests/composed_form.rs` | 1 | none | Compiles generated code; not about this app |

The shared harness (`tests/common/mod.rs`, the same file as the gallery's) offers only tree operations: mount, tap, type, read text, audit. It has no way to exercise a rule.

**Rules with no test at a domain level**, because they exist only in a screen:

- The passcode policy, the budget projection and overspend, the category average, the liability sign and the saving plan (Finance).
- Badge thresholds and document urgency (Travel).
- Travel's journey budget is tested, but by reading `"$1,115"` off the mounted screen (`tests/workflows.rs:363-374`).

**One test hides a defect.** `the_filters_narrow_the_world_and_say_how_much` (Travel `tests/workflows.rs:173`) says "The filter the screen applied is the one the store now answers with". It then builds its own `Filter` and queries the store directly. It never checks that a screen used the applied filter, and none does (T-1).

### S-14. The networking seam has never been exercised. UNVERIFIED

*Question 9.* Neither app uses `scion::net`, `reqwest` or any HTTP. Finance generates a year of data from a seed (`data.rs:717`); Travel ships its world as source (`data.rs:697`). Both specs exclude network access, so this is not a defect.

It limits what these apps can prove. `scion::net` exists with typed errors (`crates/scion-net/src/lib.rs:172`), but no reference app shows:

- a request, a cache, a retry, or an offline state;
- a loading or error state. Travel defines `loading_cards` (`ui.rs:361`) and never calls it. Finance has nothing equivalent.

**Consequence:** every `Store` method is synchronous and infallible, and every screen assumes data is present. A backend would change most signatures. These apps are no evidence that Scion supports a networked architecture.

### S-15. Missing entities and empty results are handled. COMPLIANT

*Question 4.* Detail screens handle an id that no longer exists (Finance `accounts.rs:67`, `budgets.rs:131`, `goals.rs:87`, `transactions.rs:267`; Travel `screens/mod.rs:219`), and Travel tests it (`tests/screens.rs:177`). Lists have written empty states. Loading and error states are covered by S-14 and S-6.

### S-16. The cost of saving on every change has not been measured here. UNVERIFIED

Every mutation deep-clones the full document and rewrites the file synchronously (`Store::update`; Finance `store.rs:130`, Travel `store.rs:131`). Travel's document includes the whole world catalogue (T-5). The module comment says this is "fast enough to be invisible" (Finance `store.rs:6`). This audit measured nothing, so that claim is neither confirmed nor refuted.

---

## 4. Finance Lab findings

### F-1. The lock can be turned off without the current passcode. DEFECTIVE

`docs/FINANCE_LAB_SPEC.md:46` says of the PIN screen: "change the PIN, turn the lock off; **requires the current PIN**." The handler returns before that check:

```rust
let wanted = on.get();
if !wanted {
    store.update_profile(|p| { p.lock = false; p.pin = String::new(); });
    ...
    return;                       // onboarding.rs:265-274
}
let saved = store.profile();
if saved.lock && current.get() != saved.pin {   // :276, never reached when turning off
```

Related problems with the same cause:

- The PIN is stored in plaintext in the ledger JSON (`data.rs:599`, `store.rs:109`). The comment at `data.rs:598` admits "a real one would never". The framework has a secure store (`crates/scion-platform/src/secure.rs:40`), and the reference app does not demonstrate it.
- The policy is spread over three handlers (`onboarding.rs:158`, `:213`, `:263`), each with its own length check or comparison. There is no attempt limit.
- No test submits any of the three. The lock test only checks that a field and some text exist (`tests/screens.rs:227`).

**Consequence:** anyone holding the unlocked phone can remove the lock. The defect is an ordering error inside a tap handler, which a `DisableLock` use case with a unit test would have exposed.

### F-2. Budget rules are split between the domain and three screens, and they disagree. DEFECTIVE

`pace()` converts a weekly, quarterly or yearly limit to a monthly one before deciding `over` (`store.rs:651-659`). The screens compare against the **raw** limit:

- `budgets.rs:68`: `let left = limit - spent;`
- `budgets.rs:212,215,226,228`: `projected > limit`, four times
- `budgets.rs:243`: `*amount > limit`, for bar colours
- `budgets.rs:21-25`: adds raw limits of different periods and treats the sum as monthly
- `dashboard.rs:217-220`: ranks budgets by raw limit

**Worked example,** using the figures from the app's own test (`store.rs:776`): a 150.00 weekly budget with 300.00 spent by day 15.

| Shown on the same card | Computed by | Result |
|---|---|---|
| Bar colour | `pace()` | green, "not over" |
| Remaining text | `budgets.rs:68,93` | red, "over" |

Three more errors in the same calculation:

- **The overspend is hidden for every budget, monthly included.** The card prints `money(left.max(0))` above the word "over" (`budgets.rs:85,93`), so it always reads `$0.00 over`.
- **The percentage stops at 100%.** `Pace::ratio` is deliberately uncapped, "so 1.3 means 30% over" (`store.rs:641`). The screens pass it to `percent()`, which clamps (`format.rs:96`; `budgets.rs:44,107,184`).
- **`carry_over` does nothing.** It is stored, edited and shown as "carries over" (`budgets.rs:77,326,359`), and no calculation reads it.

**Consequence:** the budget feature misreports overspending, which is its purpose. To change one budget rule, an agent must load `data.rs`, `store.rs`, `ui.rs`, `format.rs`, `budgets.rs` and `dashboard.rs`: 3,181 lines in total.

### F-3. Money and entity rules are written inside form handlers. DEFECTIVE

*Question 3.* The worst offenders:

```rust
let cents = (amount.number().unwrap_or(0.0) * 100.0).round() as i64;        // transactions.rs:470
let signed = if kind.get() == 1 { cents.abs() } else { -cents.abs() };      // transactions.rs:471
balance: if picked_kind.is_liability() { -cents.abs() } else { cents },     // accounts.rs:248
let projected = if today.day > 0 { spent * i64::from(days) / i64::from(today.day) } else { spent };  // budgets.rs:144
let average = if totals.is_empty() { 0 } else { totals.iter().sum::<i64>() / totals.len() as i64 };  // analytics.rs:173
money(remaining / months_left.max(1), &plan_unit)                           // goals.rs:148
let share = if earned > 0 { (spent as f32 / earned as f32).clamp(0.0, 1.0) } else { .. };  // dashboard.rs:120
```

- **Parsing decimal text to cents is duplicated five times:** `accounts.rs:241`, `budgets.rs:357`, `goals.rs:190`, `transactions.rs:240,470`. The reverse conversion, through `f64`, is duplicated five more times: `accounts.rs:180`, `budgets.rs:285`, `transactions.rs:159,164,389`.
- Merchant totals and ranking are computed in the screen (`analytics.rs:220-228`), as are cash flow totals (`:270-283`), account subtotals (`accounts.rs:32`) and goal totals (`goals.rs:22-23`).

Behaviour errors this has caused:

- **Editing destroys the recurring flag.** The save handler rebuilds the whole entity with `recurring: false` (`transactions.rs:481`). Correcting a note on "Rent", which is generated as recurring (`data.rs:757`), makes it non-recurring.
- **A credit card in credit cannot be represented.** The sign rule at `accounts.rs:248` turns a positive balance into a debt every time the form is saved.
- **Type and category can contradict each other.** "Expense" with category "Income" is accepted. It changes the balance but counts as neither spending (`data.rs:372`) nor income (`store.rs:226`).
- **An unknown account falls back to id 0** (`transactions.rs:475`). The transaction is stored, no balance moves (`store.rs:386`), and "Added" is shown.
- **Yen is shown with cents.** Every currency is assumed to have two decimals (`format.rs:28-38`), but JPY is offered (`onboarding.rs:31`).

**Consequence:** none of these rules can be unit tested. Fixing money parsing means finding and changing ten places.

### F-4. Screen state changes do not reach the figures that depend on them. DEFECTIVE

*Question 4. Static proof; not executed.*

**The mechanism.** Data screens are rebuilt only when `store.revision()` changes (`screens/mod.rs:28-36`). `dynamic` rebuilds only for a new key (`crates/scion-core/src/runtime/keyed.rs:49-51`). Its documentation says a plain stack "reads its data once, when the screen is built, and keeps showing it" (:174). `vstack` takes an `FnOnce`, so it cannot run again (`crates/scion-core/src/runtime.rs:2774`). The router keeps screens mounted rather than rebuilding them (`crates/scion-ui/src/router_host.rs:267-312`).

**What breaks:**

| Screen | State | What happens |
|---|---|---|
| Insights | `app.month` is read once in the body (`analytics.rs:20-23`) | The month arrows change the title (`:136`), but the ring, totals and list keep the first month's figures |
| Calendar | `selected` is read once in a plain `vstack` (`goals.rs:234-237`) | Picking a day does not update the agenda below |
| Transactions | Filtered rows are held in `Rc<RefCell<Vec>>` (`ui.rs:167`) | An effect refreshes the vector (`transactions.rs:43-46`), but the count (`:50-57`), the empty state (`:72`), the list length (`:79`) and the visible cells read no signal that changed. They update only when scrolling recycles a cell or the ledger changes |

Search does this correctly, with the query in the key (`dashboard.rs:426`), so the mechanism is known but not applied consistently. No test changes the month, picks a day or applies a filter.

**Consequence:** three screens can show figures that contradict their own controls. A view model with derived signals would give the dependency one place to live. This should be confirmed at runtime before it is fixed.

### F-5. The budget form shows one category's spending under another's name. DEFECTIVE

`budgets.rs:331-334` computes `spent` once, for the initial category. The reactive text below it reads the *current* category for the label but reuses the old figure (`:336-338`). Choosing "Dining" on a new budget shows Groceries' spending as Dining's.

**Consequence:** the user sets a limit from the wrong number. The query and its presentation were combined in the view, and only half was made reactive.

### F-6. Alerts are fixed text, not a rule. DEFECTIVE

`docs/FINANCE_LAB_SPEC.md` screen 7 describes alerts for "budget exceeded, bill due, goal reached". No code creates an `Alert` outside the generator (`data.rs:851-857`). Nothing evaluates a budget, bill or goal.

The text already contradicts the data beside it: alert 2 says Fibrelink "is due in 3 days" (:853), while the bill is generated for the 14th with today fixed at the 12th (:843).

**Consequence:** exceeding a budget, or funding a goal, never raises an alert. The feature is a picture of a rule.

### F-7. Ordering and counting promised by the code are not performed. DEFECTIVE

- The Budgets screen is documented as "worst first" (`budgets.rs:11`). `budget_progress` returns stored order (`store.rs:283`) and the screen does not sort. Only the dashboard ranks them (`dashboard.rs:217`).
- Alerts are documented as "unread first" (`dashboard.rs:331`) and "newest first" (`store.rs:531`). `alerts()` clones the list unsorted (`store.rs:533`).
- Recurring shows a total "across N commitments". The total counts only bills (`store.rs:333`), while N counts every active item including the salary (`goals.rs:299`). With the generated data that is 7 instead of 6.

**Consequence:** the same question gets different answers on different screens, because each screen owns its own version of the rule.

### F-8. The filter screen loses part of the filter. DEFECTIVE

Opening Filters restores the account, categories, amounts and text, but always resets the period to "All time" (`transactions.rs:167`). Pressing Apply then drops an active date filter without saying so (`:241-252`).

**Consequence:** changing the text of a filter silently widens its date range. Converting between a `Filter` and its form is untested because it exists only in the screen.

### F-9. Some specified calculations are missing. PARTIALLY-IMPLEMENTED

A search of the source finds no implementation of:

- the "savings-rate figure" (screen 18). A "Kept" total is shown instead (`analytics.rs:283`);
- "on track" or "behind" for goals (screen 22). The screen shows a date, and discards the day it would need: `let _ = today;` (`goals.rs:80`);
- the goal "projection chart" (screen 23).

**Consequence:** with no domain module listing the rules, their absence is not visible. The test suite checks only that these screens lay out.

---

## 5. Travel Lab findings

### T-1. The filter is never applied to anything. DEFECTIVE

`app.filter` has exactly four uses, all in `discover.rs`: the button's highlight (:54), the form's starting values (:295), "Clear" (:351) and "Show places" (:354).

The only non-test call to `filtered_cities` counts matches while the user edits (:333). Discover lists come from `somewhere_new`, `near_home` and `feature` (:19-22), and Search calls `store.search(text)` (:204). None takes a filter.

**Consequence:** the user picks "Europe", sees "N cities match", presses **"Show places"**, and the sheet closes with nothing narrowed. This fails acceptance clause 5. The domain rule is correct and tested, but no use case connects it to a screen, and the existing test does not notice (S-13).

### T-2. Editing a journey's date breaks the journey. DEFECTIVE

`journeys.rs:484-489` sets `j.start` directly through the open-ended `update_journey` closure (`store.rs:505`). Each `JourneyDay` stores its own date (`data.rs:438-440`), and nothing moves them. `Journey::end()` reads the last day's date (`data.rs:473`).

**Example:** move "Coastal Portugal" three months later. The countdown follows the new start, the listed days keep the old dates, and the range shows an end before its start.

**Consequence:** the entity has an invariant (`start` equals the first day's date) that nothing enforces. No test edits an existing journey.

### T-3. The same rule differs between two screens. DEFECTIVE

| Rule | Enforced at | Missing at |
|---|---|---|
| At least one interest | `onboarding.rs:121,183` | Profile sheet, `system.rs:385-394`: saves none |
| List name of at most 40 characters | `saved.rs:107` | Rename, `saved.rs:174`: any length |

**Consequence:** a traveller can reach a state that onboarding exists to prevent, and `Store::feature` then has nothing to match (`store.rs:252`). To know the real rule, an agent must read every screen that writes the field.

### T-4. Domain rules are written inside screens. DEFECTIVE

*Question 3.*

```rust
let left = limit.saturating_sub(spent_total);                              // journeys.rs:609
let per_person = limit.checked_div(journey.travellers).unwrap_or(limit);   // journeys.rs:611
let urgent = left < 60;                                                    // system.rs:35
badge_tile(cx, "globe.americas", "Continental", visited_count >= 3, theme); // system.rs:326
badge_tile(cx, "bookmark.fill", "Collector", saved >= 5, theme);           // system.rs:327
let minute = u32::from(hour.get()) * 60 + if half.get() == 1 { 30 } else { 0 };  // journeys.rs:419, also :345
```

- The whole budget reconciliation is in the screen: remaining, overspend, cost each, and the merge of planned and spent categories (`journeys.rs:607-626`).
- All four badge rules are arguments to a drawing function (`system.rs:326-329`).
- "Days planned" is calculated twice, once in the screen (`system.rs:268`) and once in an unused public function (`:437`).

**Consequence:** the budget and badge rules can be tested only by reading text from a mounted tree. The 60-day limit exists as an unnamed number in a view.

### T-5. The world catalogue and the user's data are one saved document. DEFECTIVE

`Atlas` holds 12 countries, 24 cities and 72 attractions next to saved places, journeys and settings (`data.rs:670-693`). The store comment says "The world itself never changes" (`store.rs:5`), yet it is cloned and rewritten on every bookmark.

**Consequence:**

- **Catalogue corrections never reach existing users.** `load` returns the saved atlas, so an app update with a fixed visa note shows the old one.
- The only way to deliver a correction is to raise `VERSION`, which **deletes the user's journeys and lists** (S-6).

A read-only catalogue repository and a separate user-data repository would remove both problems.

### T-6. Drawing an image generates a file on disk. DEFECTIVE

`ui::plate` (`ui.rs:80`) and the gallery (`places.rs:408`) call `media::plate_url`. On first use it renders a 768 x 512 image pixel by pixel and writes it with `std::fs`, all synchronously during the screen build (`media.rs:25-35`).

- A write error is discarded (:32), and the function still returns a URL to a missing file.
- The check is `path.exists()` (:31), so a partly written file is treated as valid from then on.

**Consequence:** building a screen has filesystem side effects, including in layout tests. This is infrastructure work inside presentation, with no interface to replace it. Its cost on a device was not measured.

### T-7. Presentation shortcuts replace real data. DEFECTIVE

- **"Write a note" does not let the user write one.** It stores the fixed text `"Noted on the day."` and overwrites any existing note (`journeys.rs:309-311`). The spec says "write a note" (screen 18).
- **City screens price attractions in dollars whatever the currency setting:** `attraction_line(attraction, "USD")` (`places.rs:199,231`). The map screen does it correctly (:563).
- The map announces "pin N of 3" with the 3 hard-coded (`places.rs:512`).
- An alert says the insurance "runs out before the Lisbon trip ends" (`data.rs:798`). It expires on day 41 (:775) and the trip ends on day 26 (:1190).
- Image seeds are a hidden numbering scheme repeated across layers: `store.rs:658-671` (100, 200, 300), `places.rs:43,137,293`, `discover.rs:109,504`, `journeys.rs:49`, `saved.rs:173`.

**Consequence:** a user can lose a real note with one tap. A traveller using EUR sees two currencies on adjacent screens.

### T-8. The map is honest, but it is not an abstraction. PARTIALLY-IMPLEMENTED

The app labels its drawn plan "Not a map", which clause 11 asks for (`places.rs:544-547`), and tests it. The choice, however, is `const fn host_has_a_map() -> bool { false }` (:24), so the platform branch (:488-492) cannot run.

**Consequence:** the platform view path is dead code and unproven. A host that registered a map would still get the plan.

---

## 6. Other applications under `examples/`

| App | What it is | Architecture note |
|---|---|---|
| `hello-lippie` | Counter demo, 330 lines | Demo. Uses a pure `Bloc` reducer (`src/lib.rs:16-38`) |
| `scion-commerce-wasm` | Browser storefront demo, 562 lines | Demo. **Better separated than either reference app:** cart rules are on `CartState` and changes go through typed `CartEvent`s (`src/lib.rs:94-175`) |
| `scion-gallery` | Component catalogue, 1,782 lines in one file | Showcase, not a reference app |
| `hello-lippie-wasm`, `scion-gallery-wasm` | Browser wrappers | Demos |
| `motion-acceptance`, `motion-lab-wasm`, `native-input` | Platform test apps | Test tools |
| `hot-fixture` | Hot-reload test guest | Test fixture |

Only Finance and Travel claim to be reference applications. An agent told to "copy the reference app" would learn a worse structure than the counter demo shows.

---

## 7. What an agent must load to make one change

| Change | Files needed today | With the target layering |
|---|---|---|
| Budget over-limit rule | `data`, `store`, `ui`, `format`, `budgets`, `dashboard` (3,181 lines with tests) | One domain module and its test |
| How typed money is parsed | Four screens, ten call sites | One domain function |
| Passcode policy | `onboarding`, `lib`, `store`, `data` | One use case and its test |
| "At least one interest" | `onboarding`, `system`, `data`, `store` | One domain rule |
| Add a backend | `Store` and most of its screen call sites (119 in Finance, 98 in Travel) | One repository implementation |

## 8. Suggested order of repair

1. **Fix the user-visible defects first:** F-1, F-2, F-3 (recurring flag), T-1, T-2, T-7 (notes). Confirm F-4 at runtime, then fix it.
2. **Stop the data loss (S-6):** make `load` and `save` return typed results, and never overwrite a save that failed to decode.
3. **Move pure rules out of `store.rs` and the screens** into a domain module over plain data: budget, money parsing, filter, pace, badges, passcode policy. Little framework work is needed, and it gives the largest testing gain.
4. **Introduce named use cases** for the handlers listed in S-4.
5. **Put repository and clock traits behind them** (S-3, S-8), and split Travel's catalogue from its user data (T-5).
6. **Add view models** using the existing `Bloc` type (S-7).

## 9. Limits of this audit

- No code was built or run. F-4, T-1 and the data loss path in S-6 are argued from source, and should be confirmed with a failing test before repair.
- Native behaviour, performance and accessibility were out of scope.
- Counts of navigation and store calls come from pattern matching, and may be off by a few.
