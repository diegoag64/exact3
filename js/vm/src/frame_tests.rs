//! The frame record a call pushes.
use super::*;

/// A frame record is small and fixed: 32 bytes, whatever the call.
#[test]
fn a_frame_record_is_32_bytes() {
    assert_eq!(std::mem::size_of::<Frame>(), 32);
    let mut frame = Frame::new(1, V::UNDEFINED, 7, 9, 3, 2).unwrap();
    frame.set_iterator_result(true);
    assert_eq!((frame.base(), frame.top, frame.argc()), (7, 9, 3));
    assert!(frame.iterator_result());
    frame.set_iterator_result(false);
    assert_eq!((frame.argc(), frame.iterator_result()), (3, false));
    assert!(Frame::new(1, V::UNDEFINED, 1 << 31, 0, 0, 0).is_err());
}

struct Quiet;
impl Host for Quiet {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        unreachable!()
    }
    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        unreachable!()
    }
}

/// Loads `bytes` in a realm with `seeds`, collecting at every allocation
/// if `stress`, and answers each export's result, then the fuel spent and
/// the charge at the last turn's end.
fn turns(
    bytes: &[u8],
    seeds: &[Seed],
    stress: bool,
    exports: &[&str],
    shape: &Shape,
) -> (Vec<String>, u64, usize) {
    let mut realm = Realm::new(Limits::default(), SessionInputs::default());
    #[cfg(debug_assertions)]
    {
        realm.gc_stress = stress;
        for &seed in seeds {
            realm.seed(seed);
        }
    }
    #[cfg(not(debug_assertions))]
    assert!(
        seeds.is_empty() && !stress,
        "seeds and stress are development only"
    );
    let code = verify::verify_bytecode(bytes).unwrap();
    JsRealm::load(&mut realm, code).unwrap();
    let answers = exports
        .iter()
        .map(
            |name| match realm.start_call(name, &[], &[], shape, &mut Quiet) {
                CallOutcome::Settled(Ok(value)) => format!("{value:?}"),
                other => format!("{other:?}"),
            },
        )
        .collect();
    (answers, realm.fuel_spent(), realm.charged_bytes())
}

/// A callee whose window began inside its caller's leaves nothing the
/// collector reads: in one turn an object and a weak reference to it are
/// stored in globals; in the next a two-register callee drops the global
/// and returns, having held the object in its second register (a dead
/// register of its caller) or received it as its argument; the caller
/// allocates once, which collects under stress, and the weak reference
/// answers as it does when the call copies, with the same fuel and charge.
#[cfg(debug_assertions)]
#[test]
fn a_returned_window_keeps_no_weak_target_alive() {
    use exact_js_vm_api::bytecode::{BytecodeArtifact, Function, Op::*};
    let (strong, weak) = (5, 6);
    for argument in [false, true] {
        let mut setup = Function::new("setup", 2);
        setup.emit(NewObject, &[0, 0]);
        setup.emit(StoreGlobal, &[strong, 0]);
        setup.emit(NewWeakRef, &[1, 0]);
        setup.emit(StoreGlobal, &[weak, 1]);
        setup.emit(TypeOf, &[0, 1]);
        setup.emit(Return, &[0]);
        let mut probe = Function::new("probe", 6);
        probe.emit(NewClosure, &[0, 2, 0, 0]);
        probe.emit(LoadUndef, &[1]);
        if argument {
            probe.emit(LoadGlobal, &[2, strong]);
        }
        probe.emit(CallMethod, &[1, 0, 1, 2, u32::from(argument)]);
        probe.emit(NewArray, &[3]);
        probe.emit(LoadGlobal, &[4, weak]);
        probe.emit(WeakRefDeref, &[5, 4]);
        probe.emit(TypeOf, &[5, 5]);
        probe.emit(Return, &[5]);
        let mut take = Function::new("", 2);
        if !argument {
            take.emit(LoadGlobal, &[1, strong]);
        }
        take.emit(LoadUndef, &[0]);
        take.emit(StoreGlobal, &[strong, 0]);
        take.emit(Return, &[0]);
        let mut artifact = BytecodeArtifact::new(vec![setup, probe, take]);
        artifact.required_units |= BuiltinUnit::WeakRef as u32;
        artifact.globals = 8;
        let bytes = artifact.encode();
        let code = verify::verify_bytecode(&bytes).unwrap();
        assert!(code.0.functions[1].windows);
        let exports = ["setup", "probe"];
        let windows = turns(&bytes, &[], true, &exports, &Shape::String);
        let copies = turns(&bytes, &[Seed::FrameCopy], true, &exports, &Shape::String);
        assert_eq!(
            windows.0[1], "Str(\"undefined\")",
            "{argument}: {windows:?}"
        );
        assert_eq!(windows, copies, "{argument}");
        if !argument {
            let kept = turns(
                &bytes,
                &[Seed::WindowKeepsValues],
                true,
                &exports,
                &Shape::String,
            );
            assert_eq!(kept.0[1], "Str(\"object\")", "{kept:?}");
        }
    }
}

/// The caller of one hand-made case: `r0` holds the callee, the receiver
/// is `undefined` in `receiver`, the arguments `10 + i` start at `start`,
/// `live` holds 41 across the call, and the result lands in `dest`. It
/// answers `dest + live` (or `dest`), and a throw out of the call answers
/// `live` (or the thrown value).
fn caller(
    receiver: u32,
    start: u32,
    len: u32,
    live: Option<u32>,
    dest: u32,
) -> exact_js_vm_api::bytecode::Function {
    use exact_js_vm_api::bytecode::{Function, HandlerRange, Op::*};
    let mut main = Function::new("main", 8);
    main.emit(NewClosure, &[0, 1, 0, 0]);
    main.emit(LoadUndef, &[receiver]);
    for i in 0..len {
        main.emit(LoadInt, &[start + i, 10 + i]);
    }
    if let Some(l) = live {
        main.emit(LoadInt, &[l, 41]);
    }
    let from = main.code.len() as u32;
    main.emit(CallMethod, &[dest, 0, receiver, start, len]);
    let to = main.code.len() as u32;
    if let Some(l) = live {
        main.emit(Add, &[dest, dest, l]);
    }
    main.emit(Return, &[dest]);
    let handler = main.code.len() as u32;
    main.emit(Return, &[live.unwrap_or(0)]);
    main.handlers.push(HandlerRange {
        start: from,
        end: to,
        handler_pc: handler,
        catch_reg: 0,
    });
    main
}

/// Bytecode the compiler does not emit and the verifier admits: a receiver
/// not adjacent to its arguments, a register live across the call above the
/// receiver or among the arguments, a destination inside the window, and a
/// callee that writes each of its registers and returns or throws. Each
/// answers, spends and charges as the same program of fuel schedule 7 does,
/// whose calls all copy and clear nothing; the calls the verifier proves
/// take windows and the others copy.
#[test]
fn seeded_verified_bytecode_calls_as_copies_do() {
    use exact_js_vm_api::bytecode::{BytecodeArtifact, Function, Op::*};
    let (mut cases, mut windowed, mut differ) = (0, 0, vec![]);
    for receiver in [1, 3] {
        for adjacent in [true, false] {
            let start = receiver + if adjacent { 1 } else { 2 };
            for len in 0..3 {
                let mut lives = vec![None, Some(receiver - 1), Some(receiver)];
                lives.extend([start, start + len, 7].map(Some));
                lives.retain(|l| *l != Some(0));
                for live in lives {
                    let mut dests = vec![0, receiver, start + len, 7];
                    dests.dedup();
                    for dest in dests {
                        for registers in [2, 6] {
                            for throws in [false, true] {
                                let mut callee = Function::new("", registers);
                                for r in 0..registers {
                                    callee.emit(LoadInt, &[r, 100 + r]);
                                }
                                callee.emit(if throws { Throw } else { Return }, &[registers - 1]);
                                let main = caller(receiver, start, len, live, dest);
                                let mut bytes = BytecodeArtifact::new(vec![main, callee]).encode();
                                let windows = turns(&bytes, &[], false, &["main"], &Shape::Number);
                                let code = verify::verify_bytecode(&bytes).unwrap();
                                bytes[8..12].copy_from_slice(&7u32.to_le_bytes());
                                let copies = turns(&bytes, &[], false, &["main"], &Shape::Number);
                                windowed += usize::from(adjacent && code.0.functions[0].windows);
                                cases += 1;
                                if windows != copies {
                                    differ.push(format!(
                                        "receiver {receiver} start {start} len {len} live {live:?} dest {dest} callee {registers} throws {throws}: {windows:?} against {copies:?}"
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    eprintln!(
        "{cases} cases, {windowed} take windows, {} differ",
        differ.len()
    );
    assert!(differ.is_empty(), "{}", differ.join("\n"));
    assert!(
        windowed >= 100 && windowed + 100 <= cases,
        "{windowed} of {cases}"
    );
}
