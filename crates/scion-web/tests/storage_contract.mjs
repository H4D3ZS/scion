// Runs storage.js against the table that the Rust side of the call is tested with, over a localStorage
// that can be full. `node storage_contract.mjs <storage.js> <host_storage.json>`.
import { readFileSync } from "node:fs";
import { deepStrictEqual } from "node:assert";

const [source, table] = process.argv.slice(2).map((path) => readFileSync(path, "utf8"));
const hostStorage = new Function(`${source}\nreturn hostStorage;`)();

class Items {
  held = new Map();
  full = false;
  get length() { return this.held.size; }
  key(i) { return [...this.held.keys()][i] ?? null; }
  getItem(key) { return this.held.get(key) ?? null; }
  setItem(key, value) {
    if (this.full) throw new DOMException("no room", "QuotaExceededError");
    this.held.set(key, String(value));
  }
  removeItem(key) { this.held.delete(key); }
}

const items = new Items();
const page = new EventTarget();
const storage = hostStorage(items, "app.wasm", page);
const saved = (key) => page.dispatchEvent(Object.assign(new Event("storage"), { key }));

// Another app of the same site is none of this one's business.
hostStorage(items, "other.wasm", new EventTarget())(2, "data/a.json", new Uint8Array([1]));
saved("scion/other.wasm/data/a.json");

let steps = 0;
for (const [what, op, name, given, answer, bytes] of JSON.parse(table).steps) {
  steps += 1;
  if (op === "fill") items.full = true;
  else if (op === "other") { items.full = false; saved("scion/app.wasm/data/a.json"); }
  else {
    const buffer = Array.isArray(given) ? Uint8Array.from(given) : new Uint8Array(given);
    deepStrictEqual(storage(op, name, buffer), answer, what);
    if (bytes === null) continue;
    const want = typeof bytes === "string" ? new TextEncoder().encode(bytes) : Uint8Array.from(bytes);
    deepStrictEqual(buffer.slice(0, want.length), want, what);
    deepStrictEqual(buffer.slice(want.length).some((b) => b !== 0), false, `${what}: more was filled in`);
  }
}

// A browser that keeps nothing for this page, and an item that no app wrote.
deepStrictEqual(hostStorage(null, "app.wasm", page)(1, "data/a.json", new Uint8Array(8)), -4);
items.held.set("scion/app.wasm/data/typed", "€");
deepStrictEqual(storage(1, "data/typed", new Uint8Array(8)), -2);
console.log(`STORAGE_OK ${steps}`);
