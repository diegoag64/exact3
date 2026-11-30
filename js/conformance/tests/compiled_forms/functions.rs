//! Functions made by one instruction (LLP 1189 §12.5, stage C3): every kind
//! of function against everything a program can read of one: its name,
//! length and source, its own properties and their attributes, whether it
//! constructs and what its `prototype` is, with few and many captures, read
//! where it was made and in a later call, after an image.
use super::harness::module;

/// Statements that make `f`, each another kind of function.
const FUNCTIONS: &[&str] = &[
    "function f(a, b) { return a + p; }",
    "const f = function (a, b = 1, c) { return a; };",
    "const f = function named(a, ...rest) { return named.name + rest.length; };",
    "const f = (a, b, c) => a + q;",
    "const f = async (a) => a;",
    "const f = function* (a, b) { yield a; };",
    "const f = async function* () {};",
    "const f = async function (a, { b }, [c]) {};",
    "const o = { m(a, b) { return a; } }; const f = o.m;",
    "const o = { get v() { return p; } }; const f = Object.getOwnPropertyDescriptor(o, 'v').get;",
    "const o = { set v(x) { log += x; } }; const f = Object.getOwnPropertyDescriptor(o, 'v').set;",
    "class K { m(a) { return a; } } const f = K.prototype.m;",
    "class K { static s(a, b) { return b; } } const f = K.s;",
    "class K { constructor(a, b) { this.a = a; } } const f = K;",
    "class K { field = (a) => a + p; } const f = new K().field;",
    "class K { #hidden(a) { return a; } static reveal() { return new K().#hidden; } } const f = K.reveal();",
    "const o = { ['computed' + p](a) {} }; const f = o.computed3;",
    "const o = { [Symbol.iterator]() {} }; const f = o[Symbol.iterator];",
    "const o = { f: () => q }; const f = o.f;",
    "const o = { f: function () {} }; const f = o.f;",
    "let f; f = () => {};",
    "const [f = () => 1] = [];",
    "const f = (() => () => p + q)();",
    "const f = (a = p, b) => a;",
    "const f = function () { return new.target === undefined; };",
    "const f = function () { return arguments.length; };",
    "const f = function (a, b) { 'use strict'; return this === undefined; };",
    "const f = function* named() { yield named.length; };",
];

/// Statements that answer what a program can read of `f`.
const OBSERVATIONS: &[&str] = &[
    "return f.name + ':' + f.length;",
    "return String(f).length + String(f).slice(0, 14);",
    "return Object.getOwnPropertyNames(f).join();",
    "return JSON.stringify(Object.getOwnPropertyDescriptor(f, 'name')) + JSON.stringify(Object.getOwnPropertyDescriptor(f, 'length'));",
    "return JSON.stringify(Object.getOwnPropertyDescriptor(f, 'prototype') || 'none');",
    "return typeof f.prototype + ':' + (f.prototype ? f.prototype.constructor === f : 'none');",
    "try { const o = new f(1, 2); return 'made ' + typeof o + (o instanceof f); } catch (e) { return e.constructor.name; }",
    "let r; try { r = f(1, 2, 3); } catch (e) { return 'threw ' + e.constructor.name; } return typeof r + ':' + (r && r.then ? 'promise' : r && r.next ? 'iterator' : String(r));",
    "f.name = 'other'; return f.name;",
    "try { f.length = 9; } catch (e) { log += e.constructor.name; } return f.length;",
    "Object.defineProperty(f, 'name', { value: 'renamed' }); delete f.length; return f.name + ':' + f.length + ':' + Object.getOwnPropertyNames(f).join();",
    "f.extra = 1; return Object.keys(f).join() + ('extra' in f) + Object.isExtensible(f);",
    "const g = f.bind(null, 1); return g.name + ':' + g.length;",
    "return Object.getPrototypeOf(f) === Function.prototype ? 'function' : String(Object.getPrototypeOf(f)[Symbol.toStringTag]);",
    "return Reflect.ownKeys(f).length + ':' + f.hasOwnProperty('prototype') + ':' + f.hasOwnProperty('caller');",
    "Object.freeze(f); return Object.isFrozen(f) + f.name + Object.getOwnPropertyNames(f).join();",
    "return typeof f + (f instanceof Function) + Object.prototype.toString.call(f);",
    "return Function.prototype.toString.call(f).length;",
    "try { return String(Reflect.construct(Object, [], f) instanceof f); } catch (e) { return e.constructor.name; }",
    "try { class D extends f {} return typeof new D(1, 2); } catch (e) { return e.constructor.name; }",
    "try { return typeof Reflect.construct(f, [1]); } catch (e) { return e.constructor.name; }",
    "f.prototype = null; try { return String(Object.getPrototypeOf(new f(1)) === Object.prototype); } catch (e) { return e.constructor.name; }",
    "const made = new Set(); for (let i = 0; i < 3; i++) { made.add(f); made.add(() => i); } return made.size;",
];

/// A function over `n` bindings nothing reassigns and `cells` that are.
fn captures(n: usize, cells: usize) -> String {
    let mut body = String::new();
    let mut sum = String::from("0");
    for i in 0..n {
        body += &format!("const c{i} = p + {i}; ");
        sum += &format!(" + c{i}");
    }
    for i in 0..cells {
        body += &format!("let m{i} = {i}; ");
        sum += &format!(" + m{i}++");
    }
    body += &format!(
        "const fs = []; for (let i = 0; i < 3; i++) fs.push((a, b) => {sum} + i); \
         return fs.map((f) => f() + f()).join() + fs[0].length + fs[0].name + (fs[0] === fs[1]);"
    );
    body
}

pub fn cases() -> Vec<String> {
    let mut cases = Vec::new();
    for function in FUNCTIONS {
        for observation in OBSERVATIONS {
            cases.push(module("", &format!("{function} {observation}")));
            // The second call reads the function the first made; in the
            // restored realm it comes out of the image.
            cases.push(module(
                "let kept = null;",
                &format!(
                    "if (kept) {{ const f = kept; kept = null; {observation} }} {function} kept = f; {observation}"
                ),
            ));
        }
    }
    for n in [0, 1, 2, 7, 8, 9, 12, 40] {
        for cells in [0, 1, 3] {
            cases.push(module("", &captures(n, cells)));
        }
    }
    cases
}
