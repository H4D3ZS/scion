// node --test: the same checks as the Rust and Dart twins.
'use strict';
const test = require('node:test');
const assert = require('node:assert');
const { createStore, event, count, totalCents } = require('./cart');

test('adding merges lines and totals', () => {
  const s = createStore();
  s.dispatch({ type: 'add', sku: 1, priceCents: 500, qty: 2 });
  s.dispatch({ type: 'add', sku: 1, priceCents: 500, qty: 1 });
  s.dispatch({ type: 'add', sku: 2, priceCents: 250, qty: 1 });
  assert.equal(s.getState().lines.length, 2);
  assert.equal(count(s.getState()), 4);
  assert.equal(totalCents(s.getState()), 1750);
});

test('the session matches the Rust and Dart twins', () => {
  const s = createStore();
  for (let i = 0; i < 9500; i++) s.dispatch(event(i));
  assert.equal(count(s.getState()), 400);
  assert.equal(totalCents(s.getState()), 318350);
});
