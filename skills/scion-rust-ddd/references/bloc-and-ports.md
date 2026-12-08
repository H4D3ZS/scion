# BLoC & Ports (Scion Rust DDD reference)

Patterns for the `app-*` layer: BLoC state machines over `Store<B>`, port traits
in `app-ports`, and effects that stay testable under `scion verify`.

## Port traits (app-ports)
Define narrow, domain-typed trait seams. Infra implements them; app depends only
on the trait. Keep DTOs out — ports speak domain types.

```rust
pub trait CatalogRepository: Send + Sync {
    fn list(&self, filter: CatalogFilter) -> Result<Vec<Product>, RepoError>;
    fn get(&self, id: ProductId) -> Result<Product, RepoError>;
}
pub trait PaymentGateway: Send + Sync {
    fn charge(&self, key: IdempotencyKey, amount: Money) -> Result<PaymentReceipt, PaymentError>;
}
pub trait Clock: Send + Sync { fn now_ms(&self) -> u64; }
```

A dev/verify build registers mock implementations (e.g. `MockPaymentGateway`)
so the whole app runs offline with zero external keys.

## BLoC state machines
One `Bloc` per feature. Closed `State` + `Event` enums; `reduce` is pure except
for returning `Effect`s. No boolean flag soup — model the machine explicitly.

```rust
pub enum CheckoutState {
    Editing { address: AddressDraft },
    Submitting { key: IdempotencyKey },
    Confirmed { order: OrderId },
    Failed { reason: CheckoutDomainError },
}
```

### Idempotent submit (never double-charge)
Generate one `IdempotencyKey` per checkout attempt and carry it in the
`Submitting` state. A duplicate `CheckoutEvent::Submit` while already
`Submitting` with the same key is a no-op — the gateway dedupes on the key.

```rust
CheckoutEvent::Submit => match state {
    CheckoutState::Submitting { .. } => Effect::none(), // already in flight: ignore
    CheckoutState::Editing { address } => {
        let key = IdempotencyKey::new(clock.now_ms(), /* nonce */);
        *state = CheckoutState::Submitting { key: key.clone() };
        Effect::task(move |h| h.dispatch(CheckoutEvent::Paid(gateway.charge(key, total))))
    }
    _ => Effect::none(),
}
```

## `.then_if` post-mutation navigation
Navigate only after the reducer actually reached the target state:
```rust
store.then_if(CheckoutEvent::Paid(receipt),
    |s| matches!(s, CheckoutState::Confirmed { .. }),
    move || router.replace(ShopRoute::OrderConfirmed(order_id)));
```

## Effects stay deterministic
- Async IO via `Effect::task(|handle| ...)`; results dispatch back on the UI
  thread through the `MainThreadWaker`. With no spawner set, tasks run inline for
  deterministic headless `scion verify`.
- Timers/debounce via `VirtualClock` (`Effect::delay`, `Effect::debounce`), never
  `std::thread::sleep`.
- `Query<T>` for declarative async reads; keep prior data as `Stale` on refetch.

## Selectors for fine-grained UI
`let total = store.select(|s| s.totals.grand_total);` returns a Copy
`Selector<Money>`; mutating unrelated state marks zero unsubscribed nodes dirty.

## AI concierge: untrusted text vs. structured actions
Separate untrusted catalog/model text from structured `ProposedToolAction`.
The BLoC holds `pending_confirmation: Option<ProposedToolAction>`; a proposed
AddToCart/ApplyPromo mutates nothing until an explicit
`ConciergeEvent::ConfirmToolAction`. See the `scion-ai-patterns` skill.
