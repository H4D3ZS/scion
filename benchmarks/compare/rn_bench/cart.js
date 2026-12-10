// Cart business logic as a Redux-style reducer (the React Native idiom), the twin of
// ../scion_cart/src/lib.rs and ../../flutter_bench/lib/cart.dart. Plain JS, no React import.
'use strict';

const initial = () => ({ lines: [], discountPct: 0 });

function reduce(cart, e) {
  switch (e.type) {
    case 'add': {
      const i = cart.lines.findIndex((l) => l.sku === e.sku);
      const lines = i >= 0
        ? cart.lines.map((l, j) => (j === i ? { ...l, qty: l.qty + e.qty } : l))
        : [...cart.lines, { sku: e.sku, priceCents: e.priceCents, qty: e.qty }];
      return { ...cart, lines };
    }
    case 'removeOne': {
      const i = cart.lines.findIndex((l) => l.sku === e.sku);
      if (i < 0) return cart;
      const qty = cart.lines[i].qty - 1;
      const lines = qty === 0 ? cart.lines.filter((_, j) => j !== i) : cart.lines.map((l, j) => (j === i ? { ...l, qty } : l));
      return { ...cart, lines };
    }
    case 'coupon':
      return { ...cart, discountPct: e.code === 'SAVE10' ? 10 : 0 };
    case 'clear':
      return initial();
    default:
      return cart;
  }
}

const count = (c) => c.lines.reduce((n, l) => n + l.qty, 0);
function totalCents(c) {
  const gross = c.lines.reduce((n, l) => n + l.priceCents * l.qty, 0);
  return gross - Math.floor((gross * c.discountPct) / 100);
}

// A minimal store: dispatch, then notify subscribers (react-redux's useSelector re-runs selectors).
function createStore() {
  let state = initial();
  const listeners = [];
  return {
    getState: () => state,
    subscribe: (f) => listeners.push(f),
    dispatch(e) {
      state = reduce(state, e);
      for (const f of listeners) f();
    },
  };
}

function event(i) {
  const sku = (i * 7) % 50;
  switch (i % 10) {
    case 0: case 1: case 2: case 3: case 4: case 5:
      return { type: 'add', sku, priceCents: 199 + sku * 25, qty: 1 };
    case 6: case 7:
      return { type: 'removeOne', sku };
    case 8:
      return { type: 'coupon', code: i % 20 === 8 ? 'SAVE10' : 'NOPE' };
    default:
      return i % 1000 === 999 ? { type: 'clear' } : { type: 'add', sku, priceCents: 199 + sku * 25, qty: 2 };
  }
}

module.exports = { createStore, event, count, totalCents };
