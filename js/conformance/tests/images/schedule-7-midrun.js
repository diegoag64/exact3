let total = 0;
let held = null;
const o = {
  base: 3,
  m0() { return this.base; },
  m3(a, b, c) { return a + b + c + this.base; },
  m8(a, b, c, d, e, f, g, h) { return a + b + c + d + e + f + g + h; },
  get g() { return this.base * 2; },
};
function few(a, b, c) { return (a | 0) + (b === undefined ? 1 : 0) + (c === undefined ? 1 : 0); }
function many(a) { return a + arguments.length; }
function kept(a, b) { a = 9; return arguments[0] + arguments[1] + a; }
function rest(a, ...r) { return a + r.length; }
function depth(n) { return n ? 1 + depth(n - 1) : 0; }
function guarded(n) {
  try {
    if (n % 7 === 3) throw new Error('x');
    return n;
  } finally {
    total += 0;
  }
}
const bound = o.m3.bind(o, 1);
function* counter() { let i = 0; for (;;) yield i++; }
export function step() {
  if (held === null) held = counter();
  let k = 0;
  for (let i = 0; i < 40; i++) {
    k += o.m0() + o.m3(i, 1, 2) + o.m8(1, 2, 3, 4, 5, 6, 7, i) + o.g;
    k += few(i) + many(i, 1, 2, 3) + kept(i, 2) + rest(i, 1, 2);
    k += bound(2, 3) + [1, 2, 3].map((x) => x + i).length;
    try { k += guarded(i); } catch (e) { k += 1; }
    const box = { v: [i, i + 1], s: 'n' + i };
    k += box.v.length + box.s.length;
  }
  k += depth(200) + held.next().value;
  total = (total * 31 + k) % 1000000007;
  return String(total);
}
