# Scion Finance Lab — frozen specification

**Frozen at the commit that adds this file.** FRAMEWORK-07.2 P7 requires the requirements to be
settled before implementation starts and the elapsed time measured from here, so nothing in this
document may be reduced to make a deadline. Scope that is not finished is reported as not finished.

No real banking integration, no real credentials, no sensitive financial information. All data is
synthetic and generated locally.

## Acceptance (the whole scope, not a subset)

1. **26 functional screens**, listed below. A screen counts as functional when it is reachable by
   navigation from a cold start, renders real data from the application's own store, and its stated
   interactions work.
2. **Local persistence.** Accounts, transactions, budgets, goals, recurring items, settings and the
   security choice survive a process restart. Backed by `scion::storage` (the app owns no file
   format of its own).
3. **Navigation.** A tab root with pushed detail screens, modal sheets, interactive back, and state
   that survives switching tabs.
4. **Forms and validation.** Every form validates per field, shows the first error against the
   field, blocks submission while invalid, and keeps what the user typed.
5. **Filtering and search.** Transactions filter by account, category, date range and text; global
   search spans transactions, accounts, budgets and goals.
6. **Light and dark**, both polished, and both correct when the system appearance changes while the
   app is running.
7. **Animated charts**: the spending ring, the balance line and the budget bars animate from their
   previous value, not from zero on every rebuild.
8. **Interactive sheets** with detents (filters, contribute to a goal, add transaction).
9. **Responsive**: usable at 320pt, and uses the extra width at 768pt+ rather than stretching.
10. **Micro-interactions**: press feedback, list entrance stagger, value counters, swipe actions,
    pull-to-refresh where the platform supports it.
11. **Accessibility**: every control has a name and a 44pt target, dynamic type up to 1.5× does not
    clip or overlap, and the headless audit passes at every audited viewport in light and dark.
12. **Native acceptance**: builds and runs on Android (device-class evidence) with no Gradle files
    in the application, and compiles clean for `aarch64-apple-ios`.

## The 26 screens

### Onboarding (3)
1. **Welcome** — paged value carousel, page dots, "Get started".
2. **Profile setup** — name, email, currency picker; validated.
3. **Security setup** — offer biometric lock, PIN fallback; writes the choice to storage.

### Local authentication (2)
4. **Lock** — shown on cold start when the lock is on: biometric prompt, PIN keypad fallback, error shake.
5. **PIN management** — change the PIN, turn the lock off; requires the current PIN.

**Amendment, 2026-12-31 (screens 3 and 4).** Face ID, Touch ID or a fingerprint opens the lock where the owner said so in screen 3
or under "You". It is asked for by itself, and the passcode stays beside it. The passcode of the phone is not taken for an answer, and
a phone that does not hold the passcode of the ledger is not asked at all: see the next amendment.

**Amendment, 2026-12-28 (screen 4).** The passcode digits live in `SecureStorage` — the iOS Keychain
and the Android KeyStore — while the ledger records only that the lock is on. Those two can come
apart: a ledger restored onto another phone says it is locked and the passcode did not travel with
it. Nothing opens that ledger, so screen 4 offers one way out, and only then. A **Start over** button
appears solely when the passcode is *unreadable* — never when it is merely wrong — and after an
explicit confirmation it erases the locked ledger and begins a new one. It shows nothing from the
ledger it erases, so it is not a way past the lock. Without it a restored ledger would be a
permanently unopenable application, which is the worse failure.

**Amendment, 2026-12-31.** The list of screens and what each has to do stand as they were frozen. The five tabs are Home, Spending,
Budgets, Insights and Search, which a new iPhone sets apart, and the profile (26) is opened from the bar of the dashboard. Forms and the
filters are laid over the page that asks for them. What is deleted can be taken back for six seconds.

### Dashboard (3)
6. **Dashboard** — net worth with a trend sparkline, account strip, this month's spending ring, recent transactions, an insight card.
7. **Notifications** — grouped alerts (budget exceeded, bill due, goal reached), read/unread, swipe to dismiss.
8. **Search** — global, debounced, grouped results, recent searches.

### Accounts (3)
9. **Accounts** — grouped by kind with totals, reorderable priority, balances.
10. **Account detail** — balance history line chart, that account's transactions, actions.
11. **Account form** — add or edit: name, kind, opening balance, colour; validated.

### Transactions (4)
12. **Transactions** — virtualized, sticky month headers, swipe to categorize or delete, running balance.
13. **Filters** — a detented sheet: account, categories, amount range, date range, text.
14. **Transaction detail** — amount, merchant, category, notes, attachments placeholder, split marker.
15. **Transaction form** — add or edit, amount keypad, category grid, date, recurring toggle; validated.

### Analytics (3)
16. **Spending analytics** — month switcher, category donut, trend line, category list with deltas.
17. **Category detail** — merchants in the category, month-over-month bars, the transactions behind them.
18. **Cash flow** — income against expense by month, net bars, a savings-rate figure.

### Budgets (3)
19. **Budgets** — per-category progress with pace against the month, over-budget state.
20. **Budget detail** — history, projection to month end, the transactions counted.
21. **Budget form** — category, limit, period, carry-over; validated.

### Savings goals (2)
22. **Goals** — progress rings, target dates, "on track" or "behind".
23. **Goal detail** — projection chart, contribution history, a contribute sheet.

### Calendar and recurring (2)
24. **Calendar** — month grid marked with due bills and expected income, a day agenda below.
25. **Recurring** — subscriptions and bills, next date, monthly total, pause or cancel.

### Profile (1)
26. **Profile and settings** — profile, appearance (system/light/dark), currency, security, synthetic
    data reset, export, about with the framework version.

## Out of scope

Real network access, real authentication, multi-user, currency conversion rates, bank imports,
notifications from the OS, and anything requiring a developer account.

## Measurements recorded against this specification (P7)

Screens completed, workflow acceptance, visual acceptance, elapsed development time, build time,
debugging time, failed builds, human interventions, application source size, framework-specific
boilerplate, binary size, native performance — kept in `FRAMEWORK_07_UI_REPORT.md`, with time spent
improving Scion itself separated from time spent writing the application.
