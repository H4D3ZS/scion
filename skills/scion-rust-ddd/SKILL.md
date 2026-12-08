---
name: scion-rust-ddd
description: Structure a Project Scion app with Clean Architecture / DDD — pure domain crates, app-ports traits, infra anti-corruption layers, thin UI — plus idiomatic Rust hygiene (newtypes, i64 money, closed enums, typed errors, no unwrap). Read before designing crates, domain types, or BLoCs.
---

# Scion Rust DDD — Clean Architecture & Domain Modeling

Read before laying out crates, modeling domain types, or writing a `Store<B>`.
BLoC/port recipes live in `references/bloc-and-ports.md`.

## The dependency rule (inward only) — `scion check` enforces SCION012
Dependencies point inward; outer layers depend on inner, never the reverse.

```
crates/domain-*   (pure Rust: entities, value objects, domain errors)
      ▲                 zero scion_*, zero IO, zero DTOs
crates/app-*      (Store<B>, Query<T>, Selector<T>, Effect; depends on app-ports traits)
      ▲
crates/infra-*    (TryFrom<Dto> anti-corruption layers; implements app-ports traits)
      ▲
crates/ui-*  +  apps/*   (thin declarative views; wire everything together)
```

- **`domain-*` is 100% pure Rust.** No `scion_core`, `scion_ui`,
  `scion_platform`, `scion_ios/android/web/ai`, no `serde` DTOs, no IO. SCION012
  flags any such import. Domain depends only on `std` (+ `thiserror`).
- **`app-ports`** holds the trait seams (`CatalogRepository`, `CartRepository`,
  `OrderRepository`, `PaymentGateway`, `AuthGateway`, `PushGateway`,
  `TelemetryGateway`, `Clock`). The app layer programs against these traits; infra
  provides the implementations. This keeps `scion verify` running against mocks.
- **`infra-*`** converts vendor/transport DTOs to domain types with explicit
  `TryFrom<Dto>` anti-corruption layers — untrusted shapes never leak inward.

## Idiomatic Rust hygiene — `scion check` enforces SCION010
- **Money is `i64` minor units**, never `f32`/`f64`. Wrap it:
  ```rust
  pub struct Money { pub currency: CurrencyCode, pub minor_units: i64 }
  impl Money {
      pub fn checked_add(self, o: Money) -> Result<Money, CatalogDomainError> { /* same currency, checked i64 */ }
      pub fn apply_bps(self, bps: i64) -> Result<Money, CatalogDomainError> { /* basis points, checked */ }
  }
  ```
  SCION010 flags floats in `domain-*` and any field named
  `price/amount/total/subtotal/tax/discount/balance` typed as float.
- **Newtypes over primitives:** `ProductId`, `VariantId`, `Sku`, `Email`,
  `CartId`, `OrderId`, `IdempotencyKey` — never bare `String`/`u64` passed around.
- **Closed state enums, not bool soup:** `OrderStatus { PendingPayment,
  Confirmed, Packed, Shipped, Delivered, Cancelled }`, not `is_paid: bool,
  is_shipped: bool`. Model illegal states as unrepresentable.
- **Exhaustive `match` on domain enums** — no catch-all `_ =>` arm, so adding a
  variant forces every site to handle it.
- **Typed errors with `thiserror`** per domain crate (`CatalogDomainError`,
  `CartDomainError`, …). Return `Result`, never panic.
- **No `.unwrap()` / `.expect()` in non-test code.** Use `?`, `match`, or
  `ok_or(DomainError::…)`. This is a hard rule across every crate.
- **Secrets are `Redacted<T>`.** PII (recipient name, phone, address lines) and
  tokens live in `Redacted<String>`; read the real value only via `.expose()`.

## Enforce the boundary with a test
Add an architecture test that reads each `domain-*` crate's `Cargo.toml` and
asserts zero dependencies on `app-*`, `infra-*`, `ui-*`, `scion-*`, or IO crates
— the compile-time complement to SCION012's source scan.

See `references/bloc-and-ports.md` for BLoC state-machine and port-trait patterns.
