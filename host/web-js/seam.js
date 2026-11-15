// A development-only diagnostic for large answers crossing the web seam.
// Answers are decoded or converted whole, then shape-checked on each ask.
// Report an answer once per resource or mutation when its longest list
// exceeds ROWS, so the app can bound that answer (LLP 1027.004).
export const ROWS = 2000;

/** The rows of the longest list in `v`, at any depth, by its plan type
 * (`sourceTypes`' result: a leaf letter, `['[', T]`, `['?', T]`, or a
 * record's fields by name): what an author counts as the list's length. */
export function rows(v, t) {
  if (v == null || !t || typeof t === 'string') return 0;
  if (Array.isArray(t)) {
    if (t[0] === '?') return rows(v, t[1]);
    let n = v.length;
    if (t[1] && typeof t[1] !== 'string') for (const x of v) n = Math.max(n, rows(x, t[1]));
    return n;
  }
  let n = 0, k = 0;
  for (const f in t) n = Math.max(n, rows(v[k++], t[f]));
  return n;
}

/** Watch `data`'s answers (`answer`, and `parse` after a request) as rust-data.js
 * and ts-data.js install them, before or after this runs. `owner(args)` names
 * the resource or mutation whose ticket a parsed reply answers. */
export function watch(data, { types, say, owner = () => null, limit = ROWS }) {
  const told = new Set();
  const check = (source, target, a) => {
    const t = types[source]?.[1];
    if (!a || !('v' in a) || !t || told.has(target)) return;
    const n = rows(a.v, t);
    if (n <= limit) return;
    told.add(target);
    say(`big answer: ${target} (source ${source}) carries ${n} list rows across the web seam (over ${limit}); each ask copies them all. Answer a window: LLP 1027.004, docs/agent-pitfalls.md "A tap that changes one row of a long list"`);
  };
  const wrap = {
    answer: f => (source, args, store, target, mutation) => {
      const a = f(source, args, store, target, mutation), name = target ?? source;
      if (a?.promise) return { ...a, promise: a.promise.then(v => (check(source, name, { v }), v)) };
      if (a?.then) return a.then(v => (check(source, name, { v }), v));
      check(source, name, a);
      return a;
    },
    parse: f => (source, args, outcome, store) => {
      const a = f(source, args, outcome, store);
      check(source, owner(args) ?? source, a);
      return a;
    },
  };
  for (const key of Object.keys(wrap)) {
    let f = data[key] && wrap[key](data[key]);
    Object.defineProperty(data, key, { configurable: true, enumerable: true, get: () => f, set: g => { f = g && wrap[key](g); } });
  }
}
