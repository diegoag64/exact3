use exact_engine_api::{Read as NamedRead, ReadKind};
use exact_plan::{Opcode, Value};
use exact_runner::{
    compare,
    vm::{self, Demand, Env, Frame, Outcome, Read, Trap},
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type ResultValue = Result<Option<Value>, Trap>;

fn result_equivalent(a: &ResultValue, b: &ResultValue) -> bool {
    match (a, b) {
        (Ok(a), Ok(b)) => compare::equivalent_opt(a, b),
        (Err(a), Err(b)) => a == b,
        _ => false,
    }
}

fn frame_equivalent(a: &Frame, b: &Frame) -> bool {
    let Frame {
        key: ak,
        item: ai,
        index: an,
        bound: ab,
        region: ar,
        row: arow,
    } = a;
    let Frame {
        key: bk,
        item: bi,
        index: bn,
        bound: bb,
        region: br,
        row: brow,
    } = b;
    let key_eq = match (ak, bk) {
        (None, None) => true,
        (Some(a), Some(b)) => compare::equivalent(a, b),
        _ => false,
    };
    let row_eq = match (arow, brow) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            Rc::ptr_eq(a, b) || {
                let (a, b) = (a.borrow(), b.borrow());
                a.len() == b.len()
                    && a.iter()
                        .zip(b.iter())
                        .all(|((ak, av), (bk, bv))| ak == bk && compare::equivalent(av, bv))
            }
        }
        _ => false,
    };
    key_eq
        && compare::equivalent_opt(ai, bi)
        && an == bn
        && compare::equivalent_opt(ab, bb)
        && ar == br
        && row_eq
}

fn frames_equivalent(a: &[Frame], b: &[Frame]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| frame_equivalent(a, b))
}
#[derive(Clone, Debug)]
struct Dependency {
    read: Read,
    named: Option<NamedRead>,
    value: ResultValue,
    trace: Vec<(Read, Option<NamedRead>)>,
}
#[derive(Clone, Debug)]
struct Entry {
    index: u32,
    frames: Vec<Frame>,
    direct: Vec<Dependency>,
    trace: Vec<(Read, Option<NamedRead>)>,
    result: Result<Value, Trap>,
    store: bool,
}

/// Direct edges govern reuse; the expanded trace describes the current turn.
#[derive(Clone, Default, Debug)]
pub struct Memo {
    entries: RefCell<Vec<Entry>>,
    active: RefCell<Vec<Vec<Dependency>>>,
    reads: RefCell<Vec<(Read, Option<NamedRead>)>>,
    failures: Cell<bool>,
    depth: Cell<u16>,
    evaluated: RefCell<Vec<u32>>,
    pub uncached: bool,
    pub(crate) before_clock: Option<f64>,
    pub(crate) params: RefCell<Vec<String>>,
    #[cfg(test)]
    pub stale: bool,
    #[cfg(test)]
    pub(crate) lose_pending_trace: bool,
    #[cfg(test)]
    pub(crate) check_instances: bool,
    #[cfg(test)]
    retained: Cell<usize>,
    #[cfg(test)]
    pub(crate) observed: RefCell<Vec<NamedRead>>,
}
impl Memo {
    pub(crate) fn clear_instances(&self) {
        self.entries
            .borrow_mut()
            .retain(|e| e.frames.iter().all(|f| f.row.is_none()));
    }
    pub fn begin(&self) {
        self.reads.borrow_mut().clear();
        #[cfg(test)]
        self.observed.borrow_mut().clear();
        self.failures.set(false);
        self.evaluated.borrow_mut().clear();
        #[cfg(test)]
        self.retained.set(0);
    }
    pub fn reads(&self) -> Vec<Read> {
        self.reads.borrow().iter().map(|r| r.0).collect()
    }
    pub fn named_reads(&self) -> Vec<NamedRead> {
        let mut out = vec![];
        for r in self.reads.borrow().iter().filter_map(|r| r.1.as_ref()) {
            if !out.contains(r) {
                out.push(r.clone());
            }
        }
        out
    }
    pub(crate) fn root_values(&self, count: usize) -> Vec<Option<Value>> {
        let entries = self.entries.borrow();
        (0..count)
            .map(|i| {
                entries
                    .iter()
                    .find(|e| e.index == i as u32 && e.frames.is_empty())
                    .and_then(|e| e.result.clone().ok())
            })
            .collect()
    }
    pub fn evaluated(&self) -> Vec<u32> {
        self.evaluated.borrow().clone()
    }
    pub fn failed(&self) -> bool {
        self.failures.get()
    }
    pub fn clear(&self) {
        self.entries.borrow_mut().clear();
    }

    fn pull(&self, index: u32, env: &Env<'_>, pc: usize) -> Result<Entry, Trap> {
        if self.depth.get() >= 64 {
            return Err(Trap::CallDepth { pc });
        }
        self.depth.set(self.depth.get() + 1);
        let result = self.entry(index, env, pc);
        self.depth.set(self.depth.get() - 1);
        result
    }
    fn entry(&self, index: u32, env: &Env<'_>, pc: usize) -> Result<Entry, Trap> {
        let row = env
            .plan
            .derives
            .get(index as usize)
            .ok_or(Trap::Malformed { pc })?;
        let frames = env
            .plan
            .owner_frames(env.frames, row.owner, |f| f.region)
            .ok_or(Trap::BadScope { pc, depth: 0 })?;
        let nested = Env {
            now_ms: self
                .before_clock
                .filter(|_| exact_runner::runner::root_derive(row))
                .unwrap_or(env.now_ms),
            frames,
            params: &[],
            ..*env
        };
        let kept = self
            .entries
            .borrow()
            .iter()
            .find(|e| !self.uncached && e.index == index && frames_equivalent(&e.frames, frames))
            .cloned();
        let mut valid = !self.uncached && kept.is_some();
        let mut trace = vec![];
        if let Some(e) = &kept {
            for dep in &e.direct {
                trace.push((dep.read, dep.named.clone()));
                let value = if dep.read.0 == Opcode::LoadDerive {
                    let child = self.pull(dep.read.1 as u32, &nested, pc)?;
                    trace.extend(child.trace);
                    child.result.map(Some)
                } else {
                    Ok(input(&nested, dep.read))
                };
                valid &= result_equivalent(&value, &dep.value);
                if !valid {
                    break;
                }
            }
        }
        #[cfg(test)]
        {
            valid |= self.stale && kept.is_some();
        }
        let mut entry = if valid {
            let mut e = kept.unwrap();
            e.trace = trace;
            e
        } else {
            self.evaluated.borrow_mut().push(index);
            self.active.borrow_mut().push(vec![]);
            let result = vm::eval(env.plan.code(row.body), &nested, &[]);
            let direct = self.active.borrow_mut().pop().unwrap();
            let mut trace = vec![];
            for dep in &direct {
                trace.push((dep.read, dep.named.clone()));
                trace.extend(dep.trace.clone());
            }
            Entry {
                index,
                frames: frames.to_vec(),
                direct,
                trace,
                store: result.as_ref().is_ok_and(|o| o.store_dependent),
                result: result.map(|o| o.value),
            }
        };
        let settled = exact_runner::runner::root_derive(row);
        #[cfg(test)]
        let settled = settled || self.check_instances;
        if settled
            && entry
                .result
                .as_ref()
                .is_ok_and(|v| !v.conforms(env.plan, row.ty))
        {
            entry.result = Err(Trap::Malformed { pc });
        }
        let mut entries = self.entries.borrow_mut();
        entries.retain(|e| {
            #[cfg(test)]
            self.retained.set(self.retained.get() + 1);
            e.index != index || !frames_equivalent(&e.frames, frames)
        });
        if !matches!(entry.result, Err(Trap::Pending { .. })) {
            entries.push(entry.clone());
        }
        Ok(entry)
    }
}

fn input(env: &Env<'_>, (op, i): Read) -> Option<Value> {
    let k = i as usize;
    if matches!(
        op,
        Opcode::PendingResource
            | Opcode::CurrentResource
            | Opcode::FailedResource
            | Opcode::FailureResource
    ) && vm::resource_hidden(env, k)
    {
        return None;
    }
    let flag = |v| Some(Value::Bool(v));
    match op {
        Opcode::LoadSlot => {
            let row = env.plan.slots.get(k)?;
            match env.plan.owner_region(row) {
                Some(r) => Frame::row_of(env.frames, r.0)?
                    .borrow()
                    .get(&(i as u32))
                    .cloned(),
                None => env.slots.get(k).cloned(),
            }
        }
        Opcode::LoadResource => env.resources.get(k)?.as_ref().map(|h| h.read(env.plan)),
        Opcode::PendingResource => flag(env.pending_resources.get(k).copied().unwrap_or(false)),
        Opcode::CurrentResource => flag(env.current_resources.get(k).copied().unwrap_or(false)),
        Opcode::FailedResource => flag(env.failed_resources.get(k).is_some_and(Option::is_some)),
        Opcode::FailureResource => Some(Value::str(&format!("{:?}", env.failed_why.get(k)))),
        Opcode::PendingMutation => flag(env.pending_mutations.get(k).copied().unwrap_or(false)),
        Opcode::FailedMutation | Opcode::FailureMutation => {
            Some(Value::str(&format!("{:?}", env.failed_mutations.get(k))))
        }
        Opcode::LoadParam => env.params.get(k).cloned(),
        Opcode::LoadItem => env.frames.iter().rev().nth(k).and_then(|f| f.item.clone()),
        Opcode::LoadIndex => env
            .frames
            .iter()
            .rev()
            .nth(k)
            .and_then(|f| f.index)
            .map(|i| Value::Number(i as f64)),
        Opcode::LoadBound => env.frames.iter().rev().nth(k).and_then(|f| f.bound.clone()),
        Opcode::Call => Some(Value::Number(env.now_ms)),
        _ => None,
    }
}
fn named(env: &Env<'_>, (op, i): Read) -> Option<NamedRead> {
    let k = i as usize;
    let (kind, name, owner) = match op {
        Opcode::LoadSlot => {
            let r = env.plan.slots.get(k)?;
            (ReadKind::State, r.name, r.owner)
        }
        Opcode::LoadDerive => {
            let r = env.plan.derives.get(k)?;
            (ReadKind::Derive, r.name, r.owner)
        }
        Opcode::LoadResource
        | Opcode::PendingResource
        | Opcode::CurrentResource
        | Opcode::FailedResource
        | Opcode::FailureResource => {
            let r = env.plan.resources.get(k)?;
            (ReadKind::Resource, r.name, None)
        }
        Opcode::PendingMutation | Opcode::FailedMutation | Opcode::FailureMutation => {
            let r = env.plan.mutations.get(k)?;
            (ReadKind::Mutation, r.name, None)
        }
        _ => return None,
    };
    let frames = env.plan.owner_frames(env.frames, owner, |f| f.region)?;
    let scope = frames
        .iter()
        .filter_map(|f| f.key.as_ref())
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| crate::json(v))
        })
        .collect::<Vec<_>>()
        .join("/");
    Some(NamedRead {
        kind,
        name: env.plan.str(name).into(),
        scope,
    })
}
impl Demand for Memo {
    fn read(&self, read: Read, env: &Env<'_>) {
        #[cfg(test)]
        crate::acceptance::loads::observe(self, read, env);
        let named = if read.0 == Opcode::LoadParam {
            self.params
                .borrow()
                .get(read.1 as usize)
                .map(|name| NamedRead {
                    kind: ReadKind::Param,
                    name: name.clone(),
                    scope: String::new(),
                })
        } else {
            named(env, read)
        };
        if let Some(active) = self.active.borrow_mut().last_mut() {
            if read.0 != Opcode::LoadDerive {
                active.push(Dependency {
                    read,
                    named,
                    value: Ok(input(env, read)),
                    trace: vec![],
                });
            }
        } else {
            self.reads.borrow_mut().push((read, named));
        }
    }
    fn derive(&self, index: u32, env: &Env<'_>, pc: usize) -> Result<Outcome, Trap> {
        let entry = self.pull(index, env, pc)?;
        #[cfg(test)]
        let entry = checks::trace_seed(self, entry);
        if let Some(active) = self.active.borrow_mut().last_mut() {
            let read = (Opcode::LoadDerive, u64::from(index));
            active.push(Dependency {
                read,
                named: named(env, read),
                value: entry.result.clone().map(Some),
                trace: entry.trace.clone(),
            });
        } else {
            self.reads.borrow_mut().extend(entry.trace.clone());
        }
        match entry.result {
            Ok(value) => Ok(Outcome {
                value,
                reads: entry.trace.iter().map(|r| r.0).collect(),
                store_dependent: entry.store,
                ..Outcome::default()
            }),
            Err(trap) => {
                if self.active.borrow().is_empty() && !matches!(trap, Trap::Pending { .. }) {
                    self.failures.set(true);
                }
                Err(trap)
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/acceptance/memo.rs"]
mod checks;
