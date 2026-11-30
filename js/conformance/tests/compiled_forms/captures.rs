//! Closures over bindings (LLP 1189 §12.5, stage C3): every declaration form
//! against every closure form, made before and after the declaration, called
//! before and after it, in loops, past a `switch` case and a labelled exit,
//! with the binding reassigned by its function and by a closure.
use super::harness::module;

/// Declarations of `x` with the value `V`.
const DECLARATIONS: &[&str] = &[
    "const x = V;",
    "let x = V;",
    "let x;",
    "const { x } = { x: V };",
    "const [x] = [V];",
];

/// Statements that make `f`, a function answering `x`, each through another
/// kind of closure.
const CLOSURES: &[&str] = &[
    "const f = () => x;",
    "const f = function () { return x; };",
    "const f = () => (() => x)();",
    "function f() { return x; }",
    "let f; { function inner() { return x; } f = inner; }",
    "class K { f = x; m() { return x; } } const f = () => { const k = new K(); return k.f === k.m() ? k.f : 'split'; };",
    "const f = () => [...(function* () { yield x; })()][0];",
    "const o = { get v() { return x; } }; const f = () => o.v;",
    "class K { f = x; } const f = () => new K().f;",
    "class K { static s = (() => x); } const f = K.s;",
];

/// Function bodies over a declaration `D` and a closure `C`.
const TEMPLATES: &[&str] = &[
    "D C return f();",
    "C D return f();",
    "C D const late = () => x; return f() + '/' + late();",
    "C let r = 'none'; try { r = f(); } catch (e) { r = e.constructor.name; } D return r + f();",
    "D C x = x + 'w'; return f();",
    "D C x++; return f();",
    "D C const g = () => { x = 'w'; }; g(); return f();",
    "const fs = []; for (let i = 0; i < 3; i++) { D C fs.push(f); log += i; } return fs.map((f) => f()).join();",
    "let prev = null, out = ''; for (let i = 0; i < 3; i++) { if (prev) out += prev(); D C prev = f; p += 10; } return out;",
    "let out = ''; for (let i = 0; i < 2; i++) { C try { out += f(); } catch (e) { out += 'E'; } D out += f(); p += 1; } return out;",
    "L: { if (q === 4) break L; D C return f(); } return 'skipped';",
    "try { D C return f(); } finally { log += 'F'; }",
    "switch (p) { case 0: D case 3: { C try { return f(); } catch (e) { return e.constructor.name; } } }",
    "switch (p) { case 3: D case 0: { C return f(); } }",
    "D C return [1, 2].map(() => f()).join();",
];

/// Bodies whose binding is not a plain declaration.
const OTHERS: &[&str] = &[
    // Parameters, their defaults and reassignment.
    "const f = () => p + q; return f();",
    "const f = () => p + q; p = 9; return f();",
    "const f = () => p; const g = () => { p = 'w'; }; g(); return f();",
    "function inner(a, b = () => a) { return b(); } return inner(p);",
    "function inner(a = () => b, b = 2) { return a(); } return inner();",
    "function inner(a = () => b, b = a()) { return b; } return inner();",
    "function inner(a, b = () => a) { a = 7; return b(); } return inner(p);",
    "function inner({ a, b }, [c] = [() => a + b]) { return c(); } return inner({ a: p, b: q });",
    "function inner(...rest) { return () => rest.length; } return inner(1, 2)();",
    // A parameter its body declares again.
    "function inner(a) { const g = () => a; var a = 2; return g(); } return inner(p);",
    "function inner(a) { const g = () => a; var [a] = [2]; return g(); } return inner(p);",
    "function inner(a) { const g = () => a; var { a } = { a: 2 }; return g(); } return inner(p);",
    "function inner(a) { const g = () => a; for (var a of [2]) {} return g(); } return inner(p);",
    "function inner(a) { const g = () => a; for (var a in { k: 1 }) {} return g(); } return inner(p);",
    "function inner(a) { const g = () => a; function a() {} return typeof g(); } return inner(p);",
    "const inner = (a) => { const g = () => a; var a = 2; return g(); }; return inner(p);",
    "const o = { m(a) { const g = () => a; var a = 2; return g(); }, set s(a) { const g = () => a; var a = 2; log += g(); } }; o.s = p; return o.m(p);",
    "function* inner(a) { const g = () => a; var a = 2; yield g(); } return [...inner(p)][0];",
    // The receiver.
    "const o = { v: 5, m() { const f = () => this.v; return f(); } }; return o.m();",
    "const o = { v: 5, m() { return () => () => this.v; } }; return o.m()()();",
    "function plain() { return (() => this)(); } return String(plain.call(7)) + typeof plain();",
    "class A { constructor() { this.v = p; this.f = () => this.v; } } const a = new A(); a.v = 8; return a.f();",
    "class A { v = p; g = () => this.v + q; } return new A().g();",
    "class A { constructor() { this.v = 1; } } class B extends A { constructor() { const early = () => this.v; let r; try { r = early(); } catch (e) { r = e.constructor.name; } super(); return { r: r + early() }; } } return new B().r;",
    "class A {} class B extends A { constructor() { const f = () => this; super(); this.w = f() === this; } } return new B().w;",
    // Loop heads.
    "const fs = []; for (const x of [1, 2, 3]) fs.push(() => x); return fs.map((f) => f()).join();",
    "const fs = []; for (let x = 0; x < 3; x++) fs.push(() => x); return fs.map((f) => f()).join();",
    "const fs = []; for (let x = 0; x < 3; x++) { fs.push(() => x); x++; } return fs.map((f) => f()).join();",
    "const fs = []; for (const x in { a: 1, b: 2 }) fs.push(() => x); return fs.map((f) => f()).join();",
    "const fs = []; for (const [k, v] of [[1, 2], [3, 4]]) fs.push(() => k + v); return fs.map((f) => f()).join();",
    "const fs = []; try { for (const x of [(fs.push(() => x), 1), 2]) log += x; return String(fs[0]()); } catch (e) { return e.constructor.name; }",
    "const fs = []; try { for (const x in (fs.push(() => x), { a: 1 })) log += x; return String(fs[0]()); } catch (e) { return e.constructor.name; }",
    "const fs = []; for (let i = 0, n = 2; i < n; i++) fs.push(() => n); return fs.map((f) => f()).join();",
    "const fs = []; for (let i = 0, f = () => i; i < 2; i++) fs.push(f); return fs.map((f) => f()).join();",
    // Its own initializer, and declarations the closure's function makes.
    "const x = (() => { try { return typeof x; } catch (e) { return e.constructor.name; } })(); return x;",
    "const { x, y = () => x } = { x: p }; return y() + (() => x)();",
    "let r; try { r = mk()(); } catch (e) { r = e.constructor.name; } const x = p; function mk() { return () => x; } return r + mk()();",
    "const x = p; { function mk() { return () => x; } return mk()(); }",
    // Bindings that stay in cells.
    "try { throw p; } catch (e) { const f = () => e; e = 5; return f(); }",
    "class K { static me() { return K; } } const f = () => K; return f() === K.me();",
    "const f = function self() { return () => self; }; return f()() === f;",
    "let x = 0; const inc = () => ++x; const get = () => x; inc(); inc(); return get();",
    "var v = p; const f = () => v; v = 6; return f();",
    // A generator keeps what its closures copied across suspension.
    "function* g() { const x = p; const f = () => x; yield f; const y = q; yield () => x + y; } const [a, b] = [...g()]; return a() + ':' + b();",
    "function* g() { for (const x of [1, 2]) yield () => x; } return [...g()].map((f) => f()).join();",
    "async function a() { const x = p; await 0; log += (() => x)(); } a(); return 'pending';",
];

/// Module bindings, which no closure holds: a prelude and a body.
const MODULE_BINDINGS: &[(&str, &str)] = &[
    (
        "let early; try { early = peek(); } catch (e) { early = e.constructor.name; } const top = 5; function peek() { return top; }",
        "return early + peek();",
    ),
    (
        "let early; try { early = (() => top)(); } catch (e) { early = e.constructor.name; } let top = 5; const late = () => top; top = 6;",
        "return early + late();",
    ),
    (
        "const top = 5; const get = () => top; class K { f = top; static s = top; }",
        "return get() + new K().f + K.s;",
    ),
    (
        "let made = 0; { const inner = 7; var keep = () => inner + made; made = 1; }",
        "return keep();",
    ),
];

pub fn cases() -> Vec<String> {
    let mut cases = vec![];
    for template in TEMPLATES {
        for declaration in DECLARATIONS {
            for closure in CLOSURES {
                for value in ["p + 1", "'s' + q"] {
                    let body = template
                        .replace('D', &format!("{} ", declaration.replace('V', value)))
                        .replace('C', &format!("{closure} "));
                    cases.push(module("", &body));
                }
            }
        }
    }
    cases.extend(OTHERS.iter().map(|body| module("", body)));
    cases.extend(
        MODULE_BINDINGS
            .iter()
            .map(|(prelude, body)| module(prelude, body)),
    );
    cases
}
