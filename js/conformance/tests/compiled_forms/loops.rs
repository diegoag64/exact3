//! `for`-`of` without the protocol (LLP 1189 §12.5, stage C3): every kind of
//! subject against every way a program can observe or change an iteration:
//! the subject's iteration method and the iterators' `next` and `return`
//! replaced, aliased, bound or made accessors, before the loop and during
//! it; elements read through getters, holes and prototypes; the subject
//! changed while it is iterated; and every way out of a loop.
use super::harness::module;

/// Expressions for the subject `S`.
const SUBJECTS: &[&str] = &[
    "[1, 2, 3]",
    "[]",
    "[1, , 3]",
    "(() => { const a = [1, 2]; a[5] = 6; return a; })()",
    "(() => { const a = [1, 2, 3]; Object.defineProperty(a, 1, { get() { log += 'g'; return 'got'; } }); return a; })()",
    "Object.freeze([1, 2, 3])",
    "(() => { const a = []; a[70000] = 'far'; a.length = 3; a[1] = 'near'; return a; })()",
    "(function () { return arguments; })(1, 2, 3)",
    "'a\u{1F600}b'",
    "new Map([[1, 'a'], [2, 'b']])",
    "new Set([1, 2, 3])",
    "new Map([[1, 'a'], [2, 'b']]).keys()",
    "[1, 2, 3].entries()",
    "[1, 2, 3].keys()",
    "[1, 2, 3][Symbol.iterator]()",
    "(function* () { try { yield 1; yield 2; yield 3; } finally { log += 'f'; } })()",
    "({ [Symbol.iterator]() { let i = 0; return { next() { log += 'n'; return { done: i >= 3, value: i++ }; }, return() { log += 'r'; return {}; } }; } })",
    "new Proxy([1, 2, 3], { get(t, k, r) { log += typeof k === 'symbol' ? 's' : k[0]; return Reflect.get(t, k, r); } })",
    "(() => { class A extends Array {} const a = new A(); a.push(1, 2, 3); return a; })()",
    "(() => { class A extends Array { [Symbol.iterator]() { log += 'own'; return super[Symbol.iterator](); } } const a = new A(); a.push(1, 2); return a; })()",
    "(() => { const a = [1, 2, 3]; a[Symbol.iterator] = function () { log += 'mine'; return Array.prototype[Symbol.iterator].call(this); }; return a; })()",
    "(() => { const it = [1, 2, 3][Symbol.iterator](); it.next = function () { log += 'N'; return { done: true }; }; return it; })()",
    "(() => { const it = [1, 2, 3][Symbol.iterator](); Object.setPrototypeOf(it, { next() { log += 'P'; return { done: true }; }, [Symbol.iterator]() { return this; } }); return it; })()",
    "({ length: 2, 0: 'x', 1: 'y' })",
    "5",
    "null",
    "[1, 2, 3].values().map((x) => x * 2)",
    "[[1, 2], [3, 4]]",
];

/// Statements run before the loop; `AIP` is the array iterators' prototype.
const WORLDS: &[&str] = &[
    "",
    "AIP.next = function () { log += 'X'; return { done: true }; };",
    "const original = AIP.next; AIP.next = function () { log += 'w'; return original.call(this); };",
    "Object.defineProperty(AIP, 'next', { get() { log += 'G'; return () => ({ done: true }); } });",
    "delete AIP.next;",
    "AIP.next = new Map().entries().next;",
    "AIP.next = (function* () {})().next;",
    "AIP.return = function () { log += 'R' + JSON.stringify(this.next()); return {}; };",
    "AIP.return = function () { log += 'R'; return 1; };",
    "AIP.return = function () { log += 'R'; throw new RangeError('closing'); };",
    "Object.prototype.return = function () { log += 'OR'; return {}; };",
    "Object.defineProperty(AIP, 'return', { get() { log += 'GR'; return undefined; } });",
    "Array.prototype[Symbol.iterator] = Array.prototype.keys;",
    "Array.prototype[Symbol.iterator] = Array.prototype.entries;",
    "Array.prototype[Symbol.iterator] = Array.prototype.values.bind(['bound']);",
    "const values = Array.prototype.values; Array.prototype[Symbol.iterator] = function () { log += 'V'; return values.call(this); };",
    "Array.prototype[Symbol.iterator] = function* () { log += 'gen'; yield 'only'; };",
    "delete Array.prototype[Symbol.iterator];",
    "Object.defineProperty(Array.prototype, Symbol.iterator, { get() { log += 'GI'; return Array.prototype.values; } });",
    "Object.defineProperty(Array.prototype, 2, { get() { log += 'h'; return 'hole'; }, configurable: true }); Object.prototype[1] = 'proto';",
    "Object.freeze(AIP); Object.freeze(Array.prototype);",
    "Object.setPrototypeOf(AIP, { next() { log += 'up'; return { done: true }; } });",
];

/// Loops over the subject `s`.
const LOOPS: &[&str] = &[
    "let out = ''; for (const v of s) out += String(v) + ','; return out;",
    "let out = ''; for (const v of s) { out += String(v); break; } return out;",
    "for (const v of s) { if (String(v) !== '1') return 'returned ' + String(v); } return 'ended';",
    "for (const v of s) { throw new SyntaxError('body ' + String(v)); } return 'ended';",
    "let out = ''; outer: for (const a of [1, 2]) for (const v of s) { out += String(v); if (out.length > 3) break outer; continue outer; } return out;",
    "let out = ''; for (const v of s) { try { if (out.length) continue; out += String(v); } finally { out += '.'; } } return out;",
    "let out = '', n = 0; for (const v of s) { out += String(v); if (++n === 1 && Array.isArray(s) && !Object.isFrozen(s)) { s.push('late'); s[0] = 'gone'; } if (n > 8) break; } return out;",
    "let out = '', n = 0; for (const v of s) { out += String(v); if (++n === 1 && Array.isArray(s) && !Object.isFrozen(s)) s.length = 1; } return out;",
    "let out = '', n = 0; for (const v of s) { out += String(v); if (++n === 1) { AIP.next = function () { log += 'late'; return { done: true }; }; AIP.return = function () { log += 'LR'; return {}; }; } if (n === 2) break; } return out;",
    "let out = ''; for (const v of s) { out += String(v); if (s instanceof Map) s.delete(2); if (s instanceof Set) s.add(out.length + 10); if (out.length > 12) break; } return out;",
    "const g = (function* () { for (const v of s) yield v; })(); const first = g.next(); const second = g.next(); const closed = g.return('early'); return JSON.stringify([first, second, closed, g.next()]);",
    "let out = ''; for (const [a, b] of s) out += String(a) + String(b); return out;",
    "let out = ''; for (const v of s) { for (const w of s) out += String(w); out += '/'; if (out.length > 20) break; } return out;",
    "const fs = []; for (const v of s) fs.push(() => v); return fs.map((f) => String(f())).join();",
    "let v, out = ''; for (v of s) out += String(v); return out + String(v);",
    "let out = ''; try { for (const v of s) { out += String(v); null.x; } } catch (e) { out += e.constructor.name; } return out;",
];

pub fn cases() -> Vec<String> {
    let prelude = "const AIP = Object.getPrototypeOf([][Symbol.iterator]());";
    let mut cases = Vec::new();
    for (i, subject) in SUBJECTS.iter().enumerate() {
        for (j, world) in WORLDS.iter().enumerate() {
            for (k, body) in LOOPS.iter().enumerate() {
                // Every subject and loop in the plain world, every world and
                // loop over the first subjects, and a diagonal of the rest.
                if j == 0 || i < 4 || (i + j + k) % 5 == 0 {
                    cases.push(module(
                        prelude,
                        &format!("{world} const s = {subject}; {body}"),
                    ));
                }
            }
        }
    }
    // The second call iterates what the first left: an iterator part way
    // through, which in the restored realm comes out of the image.
    for subject in SUBJECTS {
        cases.push(module(
            &format!("{prelude} let kept = null;"),
            &format!(
                "let out = ''; if (kept) {{ for (const v of kept) out += String(v); kept = null; return out; }} \
                 const s = {subject}; kept = s[Symbol.iterator](); for (const v of kept) {{ out += String(v); break; }} return out;"
            ),
        ));
    }
    cases
}
