let total = 0;
let held = null;
const tag = Symbol('tag');
class Point {
  x = 1;
  y = 2;
  label = 'p';
  flag = true;
  none = null;
  made = total;
  ['k' + 1] = 5;
  #secret = 9;
  static count = 0;
  constructor(scale) { this.scale = scale; Point.count++; }
  sum() { return (this.x + this.y) * this.scale + this.#secret; }
}
class Derived extends Point {
  z = 3;
  w = 'w';
  constructor() { super(2); this.extra = () => this.z + this.scale; }
}
function adders(base, list) {
  const out = [];
  for (const item of list) {
    const scaled = item * base;
    out.push(() => scaled + base, function named(a) { return a + scaled; });
  }
  return out;
}
function pick(n) {
  switch (n % 3) {
    case 0: { const a = n + 1; return () => a; }
    case 1: { let b = n; b += 2; return () => b; }
    default: return () => n;
  }
}
function* counter() { let i = 0; for (;;) yield i++; }
function* three(a) { yield a; yield a + 1; yield a + 2; }
const walker = {
  [Symbol.iterator]() {
    let i = 0;
    return { next: () => (i < 3 ? { value: i++, done: false } : { value: undefined, done: true }), return() { total += 1; return {}; } };
  },
};
const source = { a: 1, get b() { total += 2; return this.a + 1; }, [tag]: 7 };
export function step() {
  if (held === null) held = counter();
  let k = 0;
  for (let i = 0; i < 12; i++) {
    const p = new Point(i);
    const d = new Derived();
    k += p.sum() + d.sum() + d.extra() + p.k1 + p.made % 7;
    for (const f of adders(i, [1, 2, 3])) k += f(i);
    k += pick(i)() + pick(i + 1)() + pick(i + 2)();
    const m = new Map([[i, 1], ['s', 2]]);
    for (const [key, value] of m) k += value + (typeof key === 'number' ? key : 0);
    for (const v of new Set([i, i + 1, i])) k += v;
    for (const v of m.keys()) { if (v === 's') break; k += 1; }
    for (const c of 'a\u{1F600}b') k += c.length;
    for (const v of three(i)) { if (v > i) break; k += v; }
    for (const v of walker) { if (v === 1) break; k += v; }
    for (const v of [i, , 3]) k += v === undefined ? 1 : v;
    const copy = { first: 0, ...source, ...p, ...[i], last: 1 };
    k += copy.a + copy.b + copy[tag] + copy.x + copy[0] + Object.keys(copy).length;
    const both = { ...copy, ...null, ...'hi' };
    k += Object.keys(both).length;
  }
  k += held.next().value + Point.count;
  total = (total * 31 + k) % 1000000007;
  return String(total);
}
