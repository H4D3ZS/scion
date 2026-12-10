'use strict';
const { createStore, event, totalCents } = require('./cart');
const n = Number(process.argv[2] || 1000000);
const s = createStore();
let total = 0;
s.subscribe(() => { total = totalCents(s.getState()); });
let best = Infinity;
for (let round = 0; round < 5; round++) {
  s.dispatch({ type: 'clear' });
  const t = process.hrtime.bigint();
  for (let i = 0; i < n; i++) s.dispatch(event(i));
  best = Math.min(best, Number(process.hrtime.bigint() - t) / 1e9);
}
console.log(`SCION_LOGIC {"framework":"js-node","events":${n},"best_ms":${(best * 1e3).toFixed(2)},"ns_per_event":${(best * 1e9 / n).toFixed(1)},"total":${total}}`);
