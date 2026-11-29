const tag = Symbol('tag');
let total = 0;
function f(a) {
  a = 2;
  return arguments[0];
}
class C {
  x = 1;
}
function missing(o) {
  return o.absent;
}
export function step() {
  let k = 0;
  for (let i = 0; i < 40; i++) {
    const o = { i };
    o[tag] = i;
    k += o[tag];
    if (missing(o) === undefined) k += 1;
    if (missing(o) === undefined) k += 1;
    const c = new C();
    if (c instanceof C) k += c.x;
    k += f(1);
  }
  total = (total * 31 + k) % 1000000007;
  return String(total);
}
