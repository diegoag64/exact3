// A development-only diagnostic for large answers crossing the web seam
// (perf.js installs it; production references none of it). Each ask copies
// the answer whole: Rust bytes are decoded (rust-data.js), TypeScript
// objects converted (ts-data.js), then the result is shape-checked. Report
// an answer once per resource or mutation when its longest list exceeds
// ROWS, in the journal (`exact.journal`, or the agent's logs), so the app
// can bound that answer (LLP 1027.004).
//
// ROWS comes from a Chrome measurement on 2026-10-04: a rich message row
// with paragraphs, runs and reactions cost about 5 µs at the seam, about
// 4 µs of it decoding; a flat row cost about 0.9 µs. At 2,000 rich rows the
// seam approaches a 60 Hz frame. A 10,000-row feed answer made a tap cost
// 80–96 ms, compared with 16–24 ms for a bounded answer. The threshold
// diagnoses whole-history answers rather than small working windows.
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
