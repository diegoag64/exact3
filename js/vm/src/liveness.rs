//! Whether a function's windowed calls may begin their callee's window at
//! the receiver (LLP 1189 §12.4, stage F1).
//!
//! From fuel schedule 8 a `CallMethod` whose receiver register is just below
//! its arguments starts the callee's window at the receiver, so the callee
//! writes every caller register from the receiver up. That is the copying
//! call's behaviour only if none of those registers is read again before it
//! is written: after the call returns, other than its destination, and at
//! the handler a throw out of the call reaches. The verifier proves that by
//! a backward liveness analysis over each function's registers from its
//! lowest windowed receiver up. A function where any such call is not proven
//! makes all its calls copy.
use crate::verify::Instruction;
use exact_js_vm_api::bytecode::{HandlerRange, Op, Operand};

/// The bits of liveness the proof holds for one function before it answers
/// "not proven", so verifying a program takes bounded memory and time.
const LIMIT: u64 = 1 << 24;

/// Whether `inst` would begin a window at its receiver.
pub(crate) fn windowed(inst: &Instruction) -> bool {
    inst.op == Op::CallMethod && inst.args[2] + 1 == inst.args[3]
}

/// Whether `op` writes its first operand without reading it. Any other
/// operation's registers are all taken as read and none as written, which
/// can only make more registers live.
fn defines(op: Op) -> bool {
    use Op::*;
    matches!(
        op,
        LoadConst
            | LoadInt
            | LoadUndef
            | LoadNull
            | LoadBool
            | Move
            | Add
            | Sub
            | Mul
            | Div
            | Mod
            | Neg
            | BitAnd
            | BitOr
            | BitXor
            | Shl
            | Shr
            | UShr
            | Not
            | Eq
            | StrictEq
            | Lt
            | Le
            | Gt
            | Ge
            | TypeOf
            | NewCell
            | LoadCell
            | NewClosure
            | NewFunction
            | ArrayIterator
            | NativeIterator
            | LoadUpvalue
            | LoadGlobal
            | NewObject
            | GetProp
            | GetElem
            | NewArray
            | ArrayLen
            | Call
            | CallMethod
            | CallConstructor
            | CallBuiltin
            | HostCall
            | StrConcat
            | StrCharCodeAt
            | StrSlice
            | StrLen
            | ToNumber
            | ToNumeric
            | Increment
            | Decrement
            | BitNot
            | LoadClosure
            | CoreGlobal
            | TypedGlobal
            | ErrorConstructor
            | RegExpGlobal
            | IsObject
            | HasProperty
            | RestArgs
            | CallExport
            | GetSuper
            | DeleteProp
            | DeleteElem
            | RegExpLiteral
            | BigIntLiteral
            | NewModuleNamespace
            | NewArrayBuffer
            | NewUint8Array
            | BufferByteLen
            | TypedArrayGet
            | DataViewGetF64
            | NewPromise
            | PromiseThen
            | NewWeakMap
            | NewWeakSet
            | WeakMapGet
            | NewWeakRef
            | WeakRefDeref
            | NewFinalizationRegistry
            | Getter
            | NewClass
            | NewInstance
            | Constructor
            | ConstructorResult
            | InstanceOf
            | IteratorStep
            | RegistrySymbol
    )
}

/// Registers from `floor` up, one bit each.
struct Set<'a> {
    floor: u32,
    bits: &'a mut [u64],
}
impl Set<'_> {
    fn add(&mut self, r: u32) {
        if let Some(k) = r.checked_sub(self.floor) {
            self.bits[k as usize / 64] |= 1 << (k % 64);
        }
    }
    fn remove(&mut self, r: u32) {
        if let Some(k) = r.checked_sub(self.floor) {
            self.bits[k as usize / 64] &= !(1 << (k % 64));
        }
    }
    /// Whether a register from `from` up is in the set.
    fn any_from(&self, from: u32) -> bool {
        let k = (from - self.floor) as usize;
        let (word, bit) = (k / 64, k % 64);
        self.bits[word] >> bit != 0 || self.bits[word + 1..].iter().any(|&w| w != 0)
    }
}

/// Whether every windowed call of a function of `registers` registers is
/// proven to leave dead every register its callee's window could write.
pub(crate) fn windows_proven(
    code: &[Instruction],
    handlers: &[HandlerRange],
    registers: u32,
) -> bool {
    let Some(floor) = code.iter().filter(|i| windowed(i)).map(|i| i.args[2]).min() else {
        return true;
    };
    let words = ((registers - floor) as usize).div_ceil(64);
    let n = code.len();
    if n as u64 * words as u64 * 64 > LIMIT {
        return false;
    }
    let mut live = vec![0u64; n * words];
    let (mut normal, mut thrown) = (vec![0u64; words], vec![0u64; words]);
    // The registers live after `i` on its normal edges and on the edges a
    // throw out of it takes, from the live sets at its successors.
    let outs = |live: &[u64], i: usize, normal: &mut [u64], thrown: &mut [u64]| {
        normal.fill(0);
        thrown.fill(0);
        let inst = &code[i];
        let join = |out: &mut [u64], at: usize| {
            if at < n {
                for (o, l) in out.iter_mut().zip(&live[at * words..(at + 1) * words]) {
                    *o |= l;
                }
            }
        };
        match inst.op {
            Op::Jump => join(normal, inst.args[0] as usize),
            Op::JumpIfFalse | Op::JumpIfTrue => {
                join(normal, i + 1);
                join(normal, inst.args[1] as usize);
            }
            Op::Return | Op::Throw => {}
            _ => join(normal, i + 1),
        }
        for h in handlers {
            if (h.start as usize..h.end as usize).contains(&i) {
                // The unwinder writes the thrown value before the handler runs.
                let mut at = vec![0u64; words];
                join(&mut at, h.handler_pc as usize);
                Set {
                    floor,
                    bits: &mut at,
                }
                .remove(h.catch_reg);
                for (t, a) in thrown.iter_mut().zip(&at) {
                    *t |= a;
                }
            }
        }
    };
    loop {
        let mut changed = false;
        for i in (0..n).rev() {
            outs(&live, i, &mut normal, &mut thrown);
            let inst = &code[i];
            let mut before = Set {
                floor,
                bits: &mut normal,
            };
            let operands = inst.op.operands();
            let written = defines(inst.op) && operands.first() == Some(&Operand::Reg);
            if written {
                before.remove(inst.args[0]);
            }
            for (k, kind) in operands.iter().enumerate() {
                match kind {
                    Operand::Reg if !(written && k == 0) => before.add(inst.args[k]),
                    Operand::Span => {
                        for r in inst.args[k]..inst.args[k] + inst.args[k + 1] {
                            before.add(r);
                        }
                    }
                    _ => {}
                }
            }
            for (b, t) in normal.iter_mut().zip(&thrown) {
                *b |= t;
            }
            let at = &mut live[i * words..(i + 1) * words];
            if at != normal.as_slice() {
                at.copy_from_slice(&normal);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    (0..n).filter(|&i| windowed(&code[i])).all(|i| {
        outs(&live, i, &mut normal, &mut thrown);
        let (receiver, dest) = (code[i].args[2], code[i].args[0]);
        let mut after = Set {
            floor,
            bits: &mut normal,
        };
        after.remove(dest);
        let after_throw = Set {
            floor,
            bits: &mut thrown,
        };
        !after.any_from(receiver) && !after_throw.any_from(receiver)
    })
}
