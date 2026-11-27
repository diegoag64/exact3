use exact_js_conformance::{module, LocalHost};
use exact_js_syntax::Mode;
use exact_js_value::Shape;
use exact_js_vm::Realm;
use exact_js_vm_api::{CallOutcome, JsRealm, Limits};
use exact_plan::Value;

const CALL_PATHS: &[(&str, &str)] = &[
    (
        "call",
        "function f(n){return n ? 1+f.call(null,n-1) : 0} return f(5000)===5000",
    ),
    (
        "apply",
        "function f(n){return n ? 1+f.apply(null,[n-1]) : 0} return f(5000)===5000",
    ),
    (
        "bound",
        "function f(n){return n ? 1+bound(n-1) : 0} const bound=f.bind(null).bind(null); return bound(5000)===5000",
    ),
    (
        "spread",
        "const f=(...a)=>a[0] ? 1+f(...[a[0]-1]) : 0; return f(5000)===5000",
    ),
    (
        "new with spread",
        "function F(n){this.n=n ? 1+new F(...[n-1]).n : 0} return new F(5000).n===5000",
    ),
    (
        "class field",
        "let n=5000; class C { value = n-- ? 1+new C().value : 0 } return new C().value===5000",
    ),
    (
        "explicit class field",
        "let n=5000; class C { value = n-- ? 1+new C(1).value : 0; constructor(x){this.value *= x} } return new C(1).value===5000",
    ),
    (
        "derived class field",
        "let n=5000; class B {} class C extends B { value = n-- ? 1+new C().value : 0 } return new C().value===5000",
    ),
    (
        "get",
        "let n=5000; const o={get x(){return n-- ? 1+this.x : 0}}; return o.x===5000",
    ),
    (
        "set",
        "let answer=0; const o={set x(n){if(n) this['x']=n-1; answer++}}; o.x=5000; return answer===5001",
    ),
    (
        "private accessor",
        "let n=5000; class C { get #x(){return n-- ? 1+this.#x : 0} value(){return this.#x} } return new C().value()===5000",
    ),
    (
        "private setter",
        "let answer=0; class C { set #x(n){if(n) this.#x=n-1; answer++} run(){this.#x=5000} } new C().run(); return answer===5001",
    ),
    (
        "generator next",
        "function* f(n){return n ? 1+f(n-1).next().value : 0} return f(5000).next().value===5000",
    ),
    (
        "yield delegation",
        "function* f(n){return n ? 1+(yield* f(n-1)) : 0} return f(5000).next().value===5000",
    ),
];

fn number(realm: &mut Realm, name: &str) -> CallOutcome {
    realm.start_call(name, &[], &[], &Shape::Number, &mut LocalHost)
}

fn load(src: &str) -> Realm {
    module(src, Mode::Module, limits()).unwrap()
}

fn limits() -> Limits {
    Limits {
        call_fuel: 10_000_000,
        ..Limits::default()
    }
}

fn native_depth(realm: &Realm, expected: u32) {
    #[cfg(debug_assertions)]
    assert_eq!(realm.peak_native_dispatch_depth(), expected);
    #[cfg(not(debug_assertions))]
    let _ = (realm, expected);
}

#[test]
fn javascript_frames() {
    let mut failures = Vec::new();
    for &(name, body) in CALL_PATHS {
        let run = |body: &str| {
            let src = format!(
                "export function main(){{return +function(){{{body}}}()}} export const alive=()=>7"
            );
            let mut realm = load(&src);
            let answer = number(&mut realm, "main");
            assert_eq!(
                number(&mut realm, "alive"),
                CallOutcome::Settled(Ok(Value::Number(7.))),
                "{name}: {answer:?}"
            );
            native_depth(&realm, 1);
            answer
        };
        let deep = run(body);
        let beyond = format!(
            "try{{{}}}catch(e){{return e instanceof RangeError}}",
            body.replace("5000", "20000")
        );
        let refusal = run(&beyond);
        let want = CallOutcome::Settled(Ok(Value::Number(1.)));
        if deep != want || refusal != want {
            failures.push((name, deep, refusal));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn async_frames() {
    let src = "async function f(n){return n ? 1+await f(n-1) : 0}
               async function* g(n){return n ? 1+(await g(n-1).next()).value : 0}
               export async function main(){return await f(5000)}
               export async function generator(){return (await g(5000).next()).value}
               export async function limit(){try{await f(20000)}catch(e){return +(e instanceof RangeError)} return 0}
               export async function generatorLimit(){try{await g(20000).next()}catch(e){return +(e instanceof RangeError)} return 0}";
    let mut realm = load(src);
    for (name, answer) in [
        ("main", 5000.),
        ("generator", 5000.),
        ("limit", 1.),
        ("generatorLimit", 1.),
    ] {
        assert_eq!(
            number(&mut realm, name),
            CallOutcome::Settled(Ok(Value::Number(answer))),
            "{name}"
        );
        native_depth(&realm, 1);
    }
}

#[test]
fn the_frame_limit_throws_and_unwinds_finally() {
    let mut realm = load(
        "let entered=0,left=0;
         function f(){entered++;try{f.call(null)}finally{left++}}
         export function main(){
             try{f()}catch(e){return +(e instanceof RangeError && left===entered && entered===9998)}
             return 0
         }",
    );
    assert_eq!(
        number(&mut realm, "main"),
        CallOutcome::Settled(Ok(Value::Number(1.)))
    );
    native_depth(&realm, 1);
}

#[test]
fn a_refused_generator_resumption_keeps_the_suspended_finally() {
    let mut realm = load(
        "let closed=0,reached=false;
         function* parked(){try{yield 1; return 2}finally{closed++}}
         const g=parked(); g.next();
         function f(n){
             if(n) return f(n-1);
             reached=true;
             return g.next();
         }
         export function main(){
             try{f(9997)}catch(e){if(!(e instanceof RangeError) || !reached || closed!==0) return 0}
             return +(g.next().value===2 && closed===1)
         }",
    );
    assert_eq!(
        number(&mut realm, "main"),
        CallOutcome::Settled(Ok(Value::Number(1.)))
    );
    native_depth(&realm, 1);
}

#[test]
fn native_callback_refusal_unwinds_finally_and_keeps_the_realm_live() {
    let mut realm = load(
        "let entered=0,left=0;
         function f(){entered++;try{[1].map(f)}finally{left++}}
         export function main(){
             try{f()}catch(e){return +(e instanceof RangeError && left===entered && entered===33)}
             return 0
         }
         export const alive=()=>7",
    );
    assert_eq!(
        number(&mut realm, "main"),
        CallOutcome::Settled(Ok(Value::Number(1.)))
    );
    native_depth(&realm, 33);
    assert_eq!(
        number(&mut realm, "alive"),
        CallOutcome::Settled(Ok(Value::Number(7.)))
    );
}

#[test]
fn suspended_calls_restore_and_fork() {
    for &(name, body) in CALL_PATHS {
        let src = format!(
            "function* f(){{yield 3; {body}}} const g=f();
                          export const park=()=>g.next().value;
                          export const resume=()=>+g.next().value"
        );
        let mut realm = load(&src);
        assert_eq!(
            number(&mut realm, "park"),
            CallOutcome::Settled(Ok(Value::Number(3.))),
            "{name}"
        );
        let saved = realm.snapshot().unwrap();
        let mut fork = Realm::fork(&saved).unwrap();
        let mut restored =
            Realm::from_checkpoint(&Realm::encode_snapshot(&saved), limits()).unwrap();
        for r in [&mut realm, &mut fork, &mut restored] {
            assert_eq!(
                number(r, "resume"),
                CallOutcome::Settled(Ok(Value::Number(1.))),
                "{name}"
            );
            native_depth(r, 1);
        }
        assert_eq!(
            Realm::encode_snapshot(&realm.snapshot().unwrap()).bytes,
            Realm::encode_snapshot(&restored.snapshot().unwrap()).bytes,
            "{name}"
        );
        assert_eq!(
            Realm::encode_snapshot(&realm.snapshot().unwrap()).bytes,
            Realm::encode_snapshot(&fork.snapshot().unwrap()).bytes,
            "{name}"
        );
    }
}

#[test]
fn awaited_frames_restore_and_fork() {
    let src = "let release;
               const pending=new Promise(resolve=>{release=resolve});
               async function f(n){return n ? 1+await f(n-1) : await pending}
               async function* g(n){return n ? 1+(await g(n-1).next()).value : await pending}
               export async function call(){return await f(32)}
               export async function generator(){return (await g(32).next()).value}
               export const settle=()=>{release(7); return 1}";
    let mut realm = load(src);
    let pending = ["call", "generator"].map(|name| {
        let CallOutcome::Pending(id) = number(&mut realm, name) else {
            panic!("{name} must await delivery")
        };
        id
    });
    let snapshot = realm.snapshot().unwrap();
    let mut fork = Realm::fork(&snapshot).unwrap();
    let mut restored =
        Realm::from_checkpoint(&Realm::encode_snapshot(&snapshot), limits()).unwrap();
    for r in [&mut realm, &mut fork, &mut restored] {
        assert_eq!(
            number(r, "settle"),
            CallOutcome::Settled(Ok(Value::Number(1.)))
        );
        let turn = r.step_task(&mut LocalHost);
        assert_eq!(turn.failed, None);
        for id in pending {
            assert!(turn
                .settled
                .iter()
                .any(|row| *row == (id, Ok(Value::Number(39.)))));
        }
    }
    let encode = |r: &Realm| Realm::encode_snapshot(&r.snapshot().unwrap()).bytes;
    assert_eq!(encode(&realm), encode(&fork));
    assert_eq!(encode(&realm), encode(&restored));
}
