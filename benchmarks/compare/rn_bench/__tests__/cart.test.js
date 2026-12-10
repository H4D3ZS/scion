// Jest (React Native's test runner): the same checks as the Rust and Dart twins.
const { createStore, event, count, totalCents } = require('../cart');

test('adding merges lines and totals', () => {
  const s = createStore();
  s.dispatch({ type: 'add', sku: 1, priceCents: 500, qty: 2 });
  s.dispatch({ type: 'add', sku: 1, priceCents: 500, qty: 1 });
  s.dispatch({ type: 'add', sku: 2, priceCents: 250, qty: 1 });
  expect(count(s.getState())).toBe(4);
  expect(totalCents(s.getState())).toBe(1750);
});

test('the session matches the Rust and Dart twins', () => {
  const s = createStore();
  for (let i = 0; i < 9500; i++) s.dispatch(event(i));
  expect(count(s.getState())).toBe(400);
  expect(totalCents(s.getState())).toBe(318350);
});
