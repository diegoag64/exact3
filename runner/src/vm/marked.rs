//! An action body run with its collection write markers observed (LLP 1172.026.006 §4).
//!
//! Each function is generic, so only a source that selects an origin collection
//! instantiates one; the ordinary evaluator is untouched.
use super::*;

/// Run `code` as [`eval`] does, calling `at` with the marker's index in `markers`
/// (ascending byte offsets) and the locals in force each time the VM executes a marker's
/// first instruction in the action's own frame: once per execution, never at a callback
/// body's end that shares its offset, never inside a callback. The callback also receives
/// whether the marker binds a local. When it does, `at` supplies the drawn key, which
/// is pushed in place of `None` for `BindLocal` to bind.
pub(crate) fn eval_marked<F>(
    code: &[u8],
    env: &Env<'_>,
    allowed: &[u32],
    markers: &[u32],
    mut at: F,
) -> Result<Outcome, Trap>
where
    F: FnMut(usize, &[Value], bool) -> Result<Option<Value>, Trap>,
{
    let mut scratch = Scratch::default();
    match env.demand {
        Some(demand) => {
            (demand.logged().marked)(code, env, allowed, &mut scratch, markers, &mut at)
        }
        None => run_marked(code, env, allowed, &mut scratch, (), markers, &mut at),
    }
}

/// What a marker's callback is given, and answers, once its closure's type is erased.
type Marker<'m> = dyn FnMut(usize, &[Value], bool) -> Result<Option<Value>, Trap> + 'm;

/// [`eval_marked`] with its reads logged, as a demand object's table names it.
pub(super) type Logged =
    fn(&[u8], &Env<'_>, &[u32], &mut Scratch, &[u32], &mut Marker<'_>) -> Result<Outcome, Trap>;

pub(super) fn run_logged(
    code: &[u8],
    env: &Env<'_>,
    allowed: &[u32],
    scratch: &mut Scratch,
    markers: &[u32],
    at: &mut Marker<'_>,
) -> Result<Outcome, Trap> {
    let reads = RefCell::<Vec<Read>>::default();
    run_marked(code, env, allowed, scratch, reads, markers, at)
}

/// Evaluate a write's argument unit with an empty operand stack, the enclosing action's
/// parameters (in `env`) and a copy of its locals at the marker. It writes nothing.
pub(crate) fn eval_argument<L: AsRef<[Value]>>(
    code: &[u8],
    env: &Env<'_>,
    locals: L,
) -> Result<Value, Trap> {
    let mut scratch = Scratch::default();
    scratch.machine.locals.extend_from_slice(locals.as_ref());
    let mut run = start(code, env, &[], &mut scratch, ());
    let value = machine::run(&mut run, &mut scratch.machine);
    value
}

fn start<'e, 'a, R: ReadLog>(
    code: &'e [u8],
    env: &'e Env<'a>,
    allowed: &'e [u32],
    scratch: &mut Scratch,
    reads: R,
) -> Run<'e, 'a, R> {
    Run {
        #[cfg(debug_assertions)]
        trace_writes: scratch.trace_writes,
        components: scratch.components,
        env,
        code,
        allowed_writes: allowed,
        constants: env.strings.constants.as_deref().and_then(|pool| {
            let base = code
                .as_ptr()
                .addr()
                .checked_sub(env.plan.code.as_ptr().addr())?;
            (base.checked_add(code.len())? <= env.plan.code.len()).then_some((pool, base))
        }),
        cursor: Reader::new(code),
        out: Outcome::default(),
        reads,
        extents: std::mem::take(&mut scratch.extents),
        decoded: std::mem::take(&mut scratch.decoded),
        steps: 0,
        calls: 0,
        depth: 0,
    }
}

fn run_marked<
    R: ReadLog,
    F: FnMut(usize, &[Value], bool) -> Result<Option<Value>, Trap> + ?Sized,
>(
    code: &[u8],
    env: &Env<'_>,
    allowed: &[u32],
    scratch: &mut Scratch,
    reads: R,
    markers: &[u32],
    at: &mut F,
) -> Result<Outcome, Trap> {
    let mut run = start(code, env, allowed, scratch, reads);
    let machine = &mut scratch.machine;
    let value = loop {
        if machine.callbacks.is_empty() {
            if let Ok(index) = markers.binary_search(&(machine.pos as u32)) {
                let binds_id = code.get(machine.pos + 1) == Some(&(Opcode::BindLocal as u8));
                let made = at(index, &machine.locals, binds_id)?;
                if binds_id {
                    let key = made.ok_or(Trap::Malformed { pc: machine.pos })?;
                    machine.stack.push(key);
                    machine.pos += 1;
                }
            }
        }
        if let Some(value) = machine::step(&mut run, machine)? {
            break value;
        }
    };
    run.out.reads = run.reads.finish();
    run.out.value = value;
    Ok(run.out)
}
