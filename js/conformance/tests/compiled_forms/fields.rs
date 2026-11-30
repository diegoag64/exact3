//! Runs of class fields (LLP 1189 §12.5, stage C3): field lists whose
//! constants form runs, broken by initialisers that read or change the
//! object, against every receiver a constructor can hand its fields (a new
//! instance, one a base constructor filled, froze or replaced by a proxy, an
//! array, a function or an object with fixed properties) and against
//! setters and read-only properties on the prototype chain, which a
//! definition must not consult.
use super::harness::module;

/// Field lists for the class `K`.
const FIELDS: &[&str] = &[
    "a = 1; b = 'two'; c = null; d; e = void 0; f = true;",
    "a = 1;",
    "a; b;",
    "a = 1; a = 2; b = 3; b; c = -4.5;",
    "a = 1; b = this.a + 1; c = 3; d = Object.keys(this).join('');",
    "a = 1; b = (log += 'i' + Object.keys(this).length, 2); c = 3; d = 4;",
    "'quoted key' = 1; 0 = 'zero'; 1 = 'one'; b = 2; 1.5 = 'f';",
    "__proto__ = 1; b = 3; prototype = 4; length = 5; name = 'n';",
    "#p = 1; a = 2; b = 3; #q = 4; c = 5; static s = 6; static t = 7; z = 8;",
    "a = 1; b = () => this.a; c = 2; d = function () {}; e = 3;",
    "a = 1; b = Object.preventExtensions(this) && 2; c = 3; d = 4;",
    "a = 1; b = 2; [Symbol.iterator] = 3; ['comp' + 'uted'] = 4; c = 5; d = 6;",
    "a = 1; b = 2; c = (delete this.a, 3); d = 4; a = 5;",
    "b = 1; a = 2; c = Object.defineProperty(this, 'd', { value: 'fixed' }) && 3; d = 4; e = 5;",
];

/// Statements that define the class `K` around a field list `F`.
const CLASSES: &[&str] = &[
    "class K { F }",
    "class B { constructor() { this.a = 'base'; this.z = 0; } } class K extends B { F }",
    "class K { F } Object.defineProperty(K.prototype, 'a', { set(v) { log += 'S' + v; }, get() { return 'got'; }, configurable: true }); Object.defineProperty(K.prototype, 'b', { value: 'ro', writable: false });",
    "Object.defineProperty(Object.prototype, 'b', { set(v) { log += 'OS'; }, configurable: true }); class K { F }",
    "class B { constructor() { return Object.freeze({ z: 1 }); } } class K extends B { F }",
    "class B { constructor() { Object.preventExtensions(this); } } class K extends B { F }",
    "class B { constructor() { return new Proxy({}, { defineProperty(t, k, d) { log += 'D' + String(k) + JSON.stringify(d); return Reflect.defineProperty(t, k, d); }, set(t, k, v) { log += 'SET' + String(k); t[k] = v; return true; } }); } } class K extends B { F }",
    "class B { constructor() { return [7]; } } class K extends B { F }",
    "class B { constructor() { return function named() {}; } } class K extends B { F }",
    "class B { constructor() { return Object.create(null); } } class K extends B { F }",
    "class B { constructor() { return Object.defineProperty({}, 'a', { value: 'fixed' }); } } class K extends B { F }",
    "class B { constructor() { Object.defineProperty(this, 'b', { get() { return 'getter'; }, set(v) { log += 'OWNSET'; }, configurable: true, enumerable: false }); } } class K extends B { F }",
    "class B { a = 0; z = 9; b = 'base'; } class K extends B { F }",
    "class K { F constructor() { log += Object.keys(this).join(''); this.a = 'ctor'; } }",
    "class B { constructor() { for (let i = 0; i < 70; i++) this['k' + i] = i; delete this.k3; } } class K extends B { F }",
    "class P { set a(v) { log += 'PS'; } } class K { F } log += Object.getPrototypeOf(Reflect.construct(K, [], P)) === P.prototype;",
    "class B { constructor() { return Object.seal({ a: 1, b: 2 }); } } class K extends B { F }",
    "class B { constructor() { return new Map(); } } class K extends B { F }",
    "class B { constructor() { return new String('ab'); } } class K extends B { F }",
    "class K extends Error { F }",
    "class K extends Array { F }",
    "class B { constructor() { return { b: 'own', a: 'own' }; } } class K extends B { F }",
    "class B { set a(v) { log += 'BS'; } get b() { return 'BG'; } } class K extends B { F }",
];

/// Statements that answer what a program can read of `make`'s instances.
const OBSERVATIONS: &[&str] = &[
    "const o = make(); return JSON.stringify(Object.getOwnPropertyDescriptors(o)) + Reflect.ownKeys(o).length;",
    "const o = make(); o.b = 'set'; delete o.a; o.added = 1; let ks = ''; for (const k in o) ks += k + ','; return ks + JSON.stringify(o);",
    "const o = make(), o2 = make(); o.a = 'changed'; o.c = 'too'; return String(o2.a) + String(o.a) + String(o2.c) + Object.keys(o2).join() + (o === o2);",
];

/// A class of `n` constant fields, to past what one shape names.
fn many(n: usize) -> String {
    (0..n).map(|i| format!("f{i} = {i}; ")).collect()
}

pub fn cases() -> Vec<String> {
    let mut cases = Vec::new();
    let lists = FIELDS
        .iter()
        .map(|s| s.to_string())
        .chain([5, 9, 64, 65, 70].map(many));
    for fields in lists {
        for class in CLASSES {
            let class = class.replace('F', &fields);
            for observation in OBSERVATIONS {
                cases.push(module(
                    "",
                    &format!("{class} const make = () => new K(1, 2); {observation}"),
                ));
            }
            // The second call reads the instance the first made; in the
            // restored realm it comes out of the image.
            cases.push(module(
                "let kept = null;",
                &format!(
                    "if (kept) {{ const make = () => kept; {} }} {class} kept = new K(); return Object.keys(kept).join();",
                    OBSERVATIONS[1]
                ),
            ));
        }
    }
    cases
}
