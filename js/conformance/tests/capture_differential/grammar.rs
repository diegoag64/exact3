//! Generated functions over what can declare, redeclare or write a binding
//! `x`, where a closure over it is made and when it is called (LLP 1189
//! §12.5). A unit is a tree, so a failing one can be reduced by deleting
//! nodes; its text logs every observable step.

/// A statement, or a construct holding statement lists between its texts.
#[derive(Clone, Debug)]
pub enum Node {
    Text(String),
    Group(Vec<(String, Vec<Node>)>, String),
}

pub fn render(nodes: &[Node], out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(text) => {
                out.push_str(text);
                out.push('\n');
            }
            Node::Group(parts, close) => {
                for (open, body) in parts {
                    out.push_str(open);
                    out.push('\n');
                    render(body, out);
                }
                out.push_str(close);
                out.push('\n');
            }
        }
    }
}

/// One generated function with its driver: `open`, the body, `close`, and
/// the module's own binding `top`, if it declares one.
#[derive(Clone, Debug)]
pub struct Unit {
    pub top: String,
    pub open: String,
    pub body: Vec<Node>,
    pub close: String,
}

impl Unit {
    /// The unit as the async function `u{index}`, which answers its log,
    /// after its module binding, which is named `t{index}`.
    pub fn text(&self, index: usize) -> String {
        let mut out = format!("{}\nasync function u{index}() {{\n{}", self.top, self.open);
        render(&self.body, &mut out);
        out.push_str(&self.close);
        out.push_str("\n}\n");
        out.replace("$t", &format!("t{index}"))
    }
}

/// What every unit of a module shares, and `main`, which answers each
/// unit's log on its own line after the line `ok`.
pub fn module(units: &[String]) -> String {
    let mut out = String::from(
        "const show = (v) => (typeof v === 'function' ? 'fn' : typeof v === 'object' && v ? 'obj' : String(v));
const name = (e) => (e instanceof Error ? e.constructor.name + ':' + e.message : 'thrown ' + show(e));
",
    );
    for unit in units {
        out.push_str(unit);
    }
    out.push_str("export async function main() {\n    let all = 'ok';\n");
    for index in 0..units.len() {
        out.push_str(&format!(
            "    try {{ all += '\\n' + (await u{index}()); }} catch (e) {{ all += '\\nescaped ' + name(e); }}\n"
        ));
    }
    out.push_str("    return all;\n}\n");
    out
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// A block scope: whether `x` is declared in it lexically, and whether a
/// `var x` sits in it or below it (or a parameter `x` at its function's top).
#[derive(Clone, Copy, Default)]
struct Block {
    lexical: bool,
    hoisted: bool,
}

/// The function being generated.
#[derive(Clone, Default)]
struct Function {
    /// Its first block's index.
    start: usize,
    yields: bool,
    awaits: bool,
    loops: u32,
    labels: Vec<u32>,
    /// The labels of the loops around, which `continue` may name.
    loop_labels: Vec<u32>,
}

struct Generator {
    rng: Rng,
    value: u32,
    names: u32,
    blocks: Vec<Block>,
    functions: Vec<Function>,
    /// Statements still to make.
    budget: u32,
    arguments: bool,
    /// Whether the module declares the unit's own binding `$t`.
    top: bool,
}

const DEPTH: usize = 3;

impl Generator {
    fn v(&mut self) -> u32 {
        self.value += 1;
        self.value
    }
    fn id(&mut self) -> u32 {
        self.names += 1;
        self.names
    }
    fn function(&mut self) -> &mut Function {
        self.functions.last_mut().unwrap()
    }
    fn depth(&self) -> usize {
        self.blocks.len() - self.functions.last().unwrap().start
    }

    /// Whether a `var x` may stand here; if so every block up to the
    /// function's first holds it.
    fn hoist(&mut self) -> bool {
        let start = self.functions.last().unwrap().start;
        if self.blocks[start..].iter().any(|b| b.lexical) {
            return false;
        }
        for block in &mut self.blocks[start..] {
            block.hoisted = true;
        }
        true
    }
    /// Whether a lexical `x` may be declared in this block; then it is.
    fn lexical(&mut self) -> bool {
        let block = self.blocks.last_mut().unwrap();
        if block.lexical || block.hoisted {
            return false;
        }
        block.lexical = true;
        true
    }

    /// A list of statements in a block of its own, which `declared` says
    /// holds `x` already.
    fn block(&mut self, declared: Block) -> Vec<Node> {
        self.blocks.push(declared);
        let count = 1 + self.rng.below(3);
        let body = self.statements(count);
        self.blocks.pop();
        body
    }
    fn plain(&mut self) -> Vec<Node> {
        self.block(Block::default())
    }
    /// A loop's body, where `continue` may stand.
    fn turn(&mut self) -> Vec<Node> {
        self.function().loops += 1;
        let body = self.plain();
        self.function().loops -= 1;
        body
    }
    fn statements(&mut self, count: usize) -> Vec<Node> {
        let mut body = vec![];
        for _ in 0..count {
            if self.budget == 0 {
                break;
            }
            self.budget -= 1;
            body.push(self.statement());
        }
        body
    }
    /// The body of a nested function that is not a generator.
    fn nested(&mut self, yields: bool) -> Vec<Node> {
        self.functions.push(Function {
            start: self.blocks.len(),
            yields,
            ..Function::default()
        });
        let body = self.plain();
        self.functions.pop();
        body
    }

    fn statement(&mut self) -> Node {
        let roll = self.rng.below(100);
        let deep = self.depth() >= DEPTH;
        match roll {
            0..=13 => self.declaration(),
            14..=27 => self.write(),
            28..=49 => Node::Text(self.closure()),
            50..=63 => Node::Text(self.observation()),
            64..=87 if !deep => self.structure(),
            88..=93 => self.control(),
            _ => Node::Text(self.observation()),
        }
    }

    fn declaration(&mut self) -> Node {
        let v = self.v();
        let top = self.depth() == 1;
        match self.rng.below(24) {
            0..=6 if self.hoist() => Node::Text(match self.rng.below(5) {
                0 | 1 => format!("var x = {v};"),
                2 => "var x;".into(),
                3 => format!("var [x] = [{v}];"),
                _ => format!("var {{ x }} = {{ x: {v} }};"),
            }),
            7 if self.hoist() => {
                let body = self.turn();
                self.loop_of(format!("for (var x of [{v}, {v}1]) {{"), body)
            }
            8 if self.hoist() => {
                let body = self.turn();
                self.loop_of("for (var x in { a: 1, b: 2 }) {".into(), body)
            }
            9 if self.hoist() => {
                let body = self.turn();
                self.loop_of(
                    format!("for (var x = {v}, i = 0; i < 2; i++, x++) {{"),
                    body,
                )
            }
            10 if top && !self.blocks.last().unwrap().lexical && self.hoist() => {
                Node::Text(format!("function x() {{ return {v}; }}"))
            }
            10..=16 if self.lexical() => Node::Text(match self.rng.below(12) {
                0 | 1 => format!("let x = {v};"),
                2 => "let x;".into(),
                3 => format!("const x = {v};"),
                4 => format!("let [x] = [{v}];"),
                5 => format!("const {{ x }} = {{ x: {v} }};"),
                6 => format!("class x {{ static v = {v}; }}"),
                7 => format!("function x() {{ return {v}; }}"),
                // The class's own name, in its static block and initialisers.
                8 => "class x { static { fs.push(() => x); } static w = fs.push(() => x); f = () => x; } fs.push(() => new x().f());".into(),
                // Defaults beside `x` in one pattern, after it and before it.
                9 => {
                    let n = self.id();
                    format!("let [x = {v}, f{n} = fs.push(() => x)] = [];")
                }
                10 => {
                    let n = self.id();
                    format!("const {{ g{n} = fs.push(() => x), x = {v} }} = {{}};")
                }
                _ => format!("const x = [{v}, fs.push(() => x)][0];"),
            }),
            17..=20 => {
                let awaits = self.function().awaits;
                let label = self.rng.chance(40).then(|| self.id());
                let head = match self.rng.below(8) {
                    // A loop whose `continue` names it, so a turn ends from
                    // inside other statements and the head copies `x`.
                    _ if label.is_some() => {
                        let n = label.unwrap();
                        format!("L{n}: for (let x = {v}, i = 0; i < 2; i++, x++) {{ fs.push(() => x); if (ws.length > 1) continue L{n};")
                    }
                    7 if awaits => {
                        format!("for await (const x of [{v}, Promise.resolve({v}1)]) {{")
                    }
                    0 => format!("for (let x = {v}, i = 0; i < 2; i++, x++) {{"),
                    1 => format!("for (const x of [{v}, {v}1]) {{"),
                    2 => "for (let x in { a: 1, b: 2 }) {".into(),
                    3 => format!("for (const [x] of [[{v}], [{v}1]]) {{"),
                    4 => format!("for (const {{ x }} of [{{ x: {v} }}]) {{"),
                    5 => format!("for (let x = {v}, f = fs.push(() => x), i = 0; i < 2; i++) {{"),
                    _ => format!("for (const x of [{v}, fs.push(() => x)]) {{"),
                };
                // The head's scope holds the binding; the body is a block in it.
                self.blocks.push(Block {
                    lexical: true,
                    hoisted: false,
                });
                self.function().loop_labels.extend(label);
                self.function().labels.extend(label);
                let body = self.turn();
                if label.is_some() {
                    self.function().loop_labels.pop();
                    self.function().labels.pop();
                }
                self.blocks.pop();
                self.loop_of(head, body)
            }
            _ => {
                let (thrown, parameter, simple) = match self.rng.below(3) {
                    0 => (format!("{v}"), "x", true),
                    1 => (format!("{{ x: {v} }}"), "{ x }", false),
                    _ => (format!("[{v}]"), "[x]", false),
                };
                // The block of a simple parameter takes a `var x` and no
                // lexical one; a pattern's takes neither.
                let body = self.block(Block {
                    lexical: !simple,
                    hoisted: simple,
                });
                Node::Group(
                    vec![
                        (format!("try {{ throw {thrown};"), vec![]),
                        (format!("}} catch ({parameter}) {{"), body),
                    ],
                    "}".into(),
                )
            }
        }
    }

    fn loop_of(&mut self, head: String, body: Vec<Node>) -> Node {
        Node::Group(vec![(head, body)], "}".into())
    }

    fn write(&mut self) -> Node {
        let v = self.v();
        let text = match self.rng.below(24) {
            0..=2 => format!("x = {v};"),
            3 => "x += 1;".into(),
            4 => "x++;".into(),
            5 => "--x;".into(),
            6 => format!("[x] = [{v}];"),
            7 => format!("({{ x }} = {{ x: {v} }});"),
            8 => format!("({{ k: x = {v} }} = {{}});"),
            9 => format!("x ??= {v};"),
            10 => format!("x ||= {v};"),
            11 => format!("x &&= {v};"),
            12 => format!("(() => {{ x = {v}; }})();"),
            13 | 14 => format!("ws.push(() => {{ x = {v}; }});"),
            15 => "if (ws.length) ws.at(-1)();".into(),
            16 if self.arguments => format!("out(show(arguments[0])); arguments[0] = {v};"),
            // Destructuring targets with defaults, and a rest target.
            17 => format!("[x = {v}] = [];"),
            18 => format!("({{ x = {v} }} = {{}});"),
            19 => format!("[x = (fs.push(() => x), {v})] = [];"),
            20 => format!("[...x] = [{v}];"),
            21 => format!("({{ k: [x = {v}] }} = {{ k: [] }});"),
            22 if self.top => format!("$t = {v};"),
            _ => {
                let head = match self.rng.below(3) {
                    0 => format!("for (x of [{v}, {v}1]) {{"),
                    1 => "for (x in { a: 1, b: 2 }) {".into(),
                    _ => format!("for ([x] of [[{v}]]) {{"),
                };
                let body = self.turn();
                return Node::Group(vec![(head, body)], "}".into());
            }
        };
        Node::Text(text)
    }

    fn closure(&mut self) -> String {
        let n = self.id();
        match self.rng.below(18) {
            0..=2 => "fs.push(() => x);".into(),
            3 => "fs.push(function () { return x; });".into(),
            4 => "fs.push(() => (() => x)());".into(),
            5 => "fs.push((() => () => x)());".into(),
            6 => format!("function r{n}() {{ return x; }} fs.push(r{n});"),
            7 => format!("fs.push(r{n}); function r{n}() {{ return x; }}"),
            8 => "fs.push({ m() { return x; } }.m);".into(),
            9 => format!("const o{n} = {{ get v() {{ return x; }} }}; fs.push(() => o{n}.v);"),
            10 => format!(
                "class C{n} {{ f = x; m() {{ return x; }} static s = () => x; }} fs.push(() => new C{n}().f, () => new C{n}().m(), C{n}.s);"
            ),
            11 => "fs.push(() => [...(function* () { yield x; })()][0]);".into(),
            12 => "fs.push(() => typeof x);".into(),
            // A named function expression's own name, which it cannot write.
            14 => "fs.push(function x() { return show(x); });".into(),
            15 => "fs.push((function x() { return () => typeof x; })());".into(),
            16 => {
                "fs.push(function x() { try { x = 1; } catch (e) { return name(e); } return show(x); });"
                    .into()
            }
            17 if self.top => "fs.push(() => $t);".into(),
            _ => "fs.push(((a = () => x) => a)());".into(),
        }
    }

    fn observation(&mut self) -> String {
        match self.rng.below(6) {
            0..=2 => "out(all());".into(),
            3 => "try { out(show(x)); } catch (e) { out(name(e)); }".into(),
            4 => "out(typeof fs[fs.length - 1] === 'function' ? run(fs[fs.length - 1]) : 'none');"
                .into(),
            _ => "try { out(typeof x); } catch (e) { out(name(e)); }".into(),
        }
    }

    fn structure(&mut self) -> Node {
        let group =
            |open: &str, body, close: &str| Node::Group(vec![(open.into(), body)], close.into());
        match self.rng.below(14) {
            0 => group("{", self.plain(), "}"),
            1 => {
                let (a, b) = (self.plain(), self.plain());
                let test = if self.rng.chance(50) {
                    "fs.length % 2"
                } else {
                    "ws.length < 1"
                };
                Node::Group(
                    vec![(format!("if ({test}) {{"), a), ("} else {".into(), b)],
                    "}".into(),
                )
            }
            2 | 3 => {
                let body = self.turn();
                let n = self.id();
                group(
                    &format!("for (let i{n} = 0; i{n} < 2; i{n}++) {{"),
                    body,
                    "}",
                )
            }
            4 | 5 => {
                // One scope holds every case.
                self.blocks.push(Block::default());
                let mut parts = vec![];
                let subject = ["0", "1", "2", "fs.length % 3"][self.rng.below(4)];
                for (i, label) in ["case 0:", "case 1:", "default:"].into_iter().enumerate() {
                    let count = 1 + self.rng.below(2);
                    let mut body = self.statements(count);
                    if self.rng.chance(40) {
                        body.push(Node::Text("break;".into()));
                    }
                    let open = if i == 0 {
                        format!("switch ({subject}) {{ {label}")
                    } else {
                        label.to_owned()
                    };
                    parts.push((open, body));
                }
                self.blocks.pop();
                Node::Group(parts, "}".into())
            }
            6 | 7 => {
                let mut attempt = self.plain();
                if self.rng.chance(60) {
                    let v = self.v();
                    let at = self.rng.below(attempt.len() + 1);
                    attempt.insert(at, Node::Text(format!("throw {v};")));
                }
                let (caught, last) = (self.plain(), self.plain());
                Node::Group(
                    vec![
                        ("try {".into(), attempt),
                        ("} catch (e) { out(name(e));".into(), caught),
                        ("} finally {".into(), last),
                    ],
                    "}".into(),
                )
            }
            8 => {
                let n = self.id();
                self.function().labels.push(n);
                let body = self.plain();
                self.function().labels.pop();
                group(&format!("L{n}: {{"), body, "}")
            }
            9 => group("(() => {", self.nested(false), "})();"),
            10 => group("(function () {", self.nested(false), "})();"),
            12 => {
                let n = self.id();
                let body = self.turn();
                group(&format!("let n{n} = 0; while (n{n}++ < 2) {{"), body, "}")
            }
            13 => {
                let n = self.id();
                let body = self.turn();
                group(
                    &format!("let d{n} = 0; do {{"),
                    body,
                    &format!("}} while (++d{n} < 2);"),
                )
            }
            _ => group("[...(function* () {", self.nested(true), "})()];"),
        }
    }

    fn control(&mut self) -> Node {
        let v = self.v();
        let function = self.functions.last().unwrap().clone();
        Node::Text(match self.rng.below(8) {
            0..=2 if function.yields => format!("yield {v};"),
            0..=2 if function.awaits => "await null;".into(),
            3 if !function.loop_labels.is_empty() && self.rng.chance(50) => {
                let labels = &function.loop_labels;
                format!("continue L{};", labels[self.rng.below(labels.len())])
            }
            3 if function.loops > 0 => "continue;".into(),
            4 if !function.labels.is_empty() => {
                format!(
                    "break L{};",
                    function.labels[self.rng.below(function.labels.len())]
                )
            }
            5 if self.rng.chance(30) => format!("return {v};"),
            6 if self.rng.chance(30) => format!("throw {v};"),
            7 if !function.loop_labels.is_empty() => {
                let labels = &function.loop_labels;
                format!("continue L{};", labels[self.rng.below(labels.len())])
            }
            _ => self.observation(),
        })
    }

    /// Up to three parameters, at most one of which binds `x`, and their
    /// arguments.
    fn parameters(&mut self, only_one: bool) -> (String, String, bool) {
        let (mut parameters, mut arguments, mut binds) = (vec![], vec![], false);
        let count = if only_one { 1 } else { self.rng.below(4) };
        for i in 0..count {
            let v = self.v();
            let (parameter, argument, binding) = match self.rng.below(12) {
                0 | 1 if !binds => ("x".to_owned(), format!("{v}"), true),
                2 if !binds && !only_one => (format!("x = {v}"), "undefined".into(), true),
                3 if !binds => ("{ x }".into(), format!("{{ x: {v} }}"), true),
                4 if !binds => ("[x]".into(), format!("[{v}]"), true),
                5 if !binds && !only_one => {
                    (format!("{{ x = {v} }} = {{}}"), "undefined".into(), true)
                }
                6 if !binds && i + 1 == count && !only_one => ("...x".into(), format!("{v}"), true),
                7 if !only_one => (format!("a{i} = x"), "undefined".into(), false),
                8 if !only_one => (
                    format!("a{i} = fs.push(() => x)"),
                    "undefined".into(),
                    false,
                ),
                9 if !only_one => (
                    format!("a{i} = ws.push(() => {{ x = {v}; }})"),
                    "undefined".into(),
                    false,
                ),
                _ => (format!("a{i}"), format!("{v}"), false),
            };
            binds |= binding;
            parameters.push(parameter);
            arguments.push(argument);
        }
        (parameters.join(", "), arguments.join(", "), binds)
    }
}

/// The kinds of function a unit's body is the body of.
pub const KINDS: usize = 13;

/// The unit of `seed`: a function of one of the kinds, inside a function
/// that binds `x` too, with a driver that calls every closure the body made
/// after each step and after the writes it left behind.
pub fn unit(seed: u64) -> Unit {
    let mut g = Generator {
        rng: Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ 0x1234_5678),
        value: 10,
        names: 0,
        blocks: vec![],
        functions: vec![],
        budget: 0,
        arguments: false,
        top: false,
    };
    let kind = g.rng.below(KINDS);
    g.arguments = kind != 9;
    let (parameters, arguments, binds) = match kind {
        3 => g.parameters(true),
        4 | 9 => (String::new(), String::new(), false),
        _ => g.parameters(false),
    };
    g.functions.push(Function {
        yields: matches!(kind, 5 | 11),
        awaits: matches!(kind, 6 | 7 | 11),
        ..Function::default()
    });
    // The module's own binding, which the unit's closures read and write.
    g.top = g.rng.chance(30);
    let v = g.v();
    let top = match g.rng.below(6) {
        _ if !g.top => String::new(),
        0 => format!("let $t = {v};"),
        1 => format!("const $t = {v};"),
        2 => format!("var $t = {v};"),
        3 => "let $t;".into(),
        4 => format!("class $t {{ static v = {v}; }}"),
        _ => format!("function $t() {{ return {v}; }}"),
    };
    // A parameter `x` is the function's own, as a `var x` is.
    g.blocks.push(Block {
        lexical: false,
        hoisted: binds,
    });
    g.budget = 4 + g.rng.below(14) as u32;
    let count = 3 + g.rng.below(6);
    let body = g.statements(count);
    let (define, close, call) = match kind {
        0 => (format!("function h({parameters}) {{"), "}", format!("out(show(h({arguments})));")),
        1 => (format!("const h = ({parameters}) => {{"), "};", format!("out(show(h({arguments})));")),
        2 => (format!("const o = {{ h({parameters}) {{"), "} };", format!("out(show(o.h({arguments})));")),
        3 => (format!("const o = {{ set h({parameters}) {{"), "} };", format!("o.h = {arguments};")),
        4 => ("const o = { get h() {".into(), "} };", "out(show(o.h));".into()),
        5 => (
            format!("function* h({parameters}) {{"),
            "}",
            format!("const it = h({arguments}); for (let n = 0; n < 12; n++) {{ const r = it.next(n); out('y' + show(r.value)); out(all()); if (r.done) break; }}"),
        ),
        6 => (
            format!("async function h({parameters}) {{"),
            "}",
            format!("const pr = h({arguments}); out(all()); return pr.then((v) => {{ out(show(v)); out(all()); }});"),
        ),
        7 => (
            format!("const h = async ({parameters}) => {{"),
            "};",
            format!("const pr = h({arguments}); out(all()); return pr.then((v) => {{ out(show(v)); out(all()); }});"),
        ),
        8 => (format!("class K {{ h({parameters}) {{"), "} }", format!("out(show(new K().h({arguments})));")),
        9 => ("class K { static {".into(), "} }", "out('made');".into()),
        10 => (format!("class K {{ constructor({parameters}) {{"), "} }", format!("out(show(new K({arguments})));")),
        11 => (
            format!("async function* h({parameters}) {{"),
            "}",
            format!("const it = h({arguments}); const step = (n) => n < 12 && it.next(n).then((r) => {{ out('y' + show(r.value)); out(all()); return r.done || step(n + 1); }}); return step(0);"),
        ),
        // A derived constructor, whose `this` a closure holds before and
        // after `super()` binds it.
        _ => (
            format!("class B {{ constructor() {{ out('base'); }} }} class K extends B {{ constructor({parameters}) {{ fs.push(() => show(this)); out(all()); super(); out(all());"),
            "} }",
            format!("out(show(new K({arguments})));"),
        ),
    };
    let outer = if g.rng.chance(50) {
        "function outer(x) {"
    } else {
        "function outer() { let x = 1;"
    };
    Unit {
        top,
        open: format!(
            "let log = '';
const out = (v) => {{ log += v + ' '; }};
const fs = [], ws = [];
const run = (f) => {{ try {{ return show(f()); }} catch (e) {{ return name(e); }} }};
const all = () => fs.map(run).join('/');
{outer}
{define}"
        ),
        body,
        close: format!(
            "{close}
{call}
}}
try {{ await outer(2); }} catch (e) {{ out('threw ' + name(e)); }}
out(all());
for (const w of ws) {{ try {{ w(); }} catch (e) {{ out(name(e)); }} }}
out(all());
return log;"
        ),
    }
}
