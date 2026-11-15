use crate::support::*;
use crate::{value_in, value_out};
use exact_kernel::{Kernel, NodeType};
use exact_plan::{Opcode, TypeKind, asm::Asm, builder::PlanBuilder};
use exact_runner::{DataError, DataSource, Runner, Value};
struct Data(Value);
impl DataSource for Data {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(self.0.clone())
    }
}
pub(crate) fn step(args: Vec<V>) -> V {
    let prev = args[0].clone();
    let old = nth(prev.clone(), n(1.0));
    let gate = truth(args[1].clone());
    let now = args[2].clone();
    let force = truth(args[3].clone());
    let mut p = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let num = p.primitive(TypeKind::Number);
    let boolean = p.primitive(TypeKind::Bool);
    let mut code = Asm::new();
    code.number(if matches!(old, V::Nil) {
        0.0
    } else {
        number(nth(old.clone(), n(0.0)))
    });
    let code = p.code(code);
    let input = p.slot("input", num, code);
    let mut code = Asm::new();
    code.bool(true);
    let code = p.code(code);
    let enabled = p.slot("enabled", boolean, code);
    let mut code = Asm::new();
    code.load_slot(input);
    let argument = p.code(code);
    let r = p.resource(
        "r",
        "source",
        &[argument],
        num,
        Some(&value_in(nth(prev.clone(), n(0.0)))),
    );
    p.set_resource_initial_args(
        r,
        &[Value::Number(if matches!(old, V::Nil) {
            0.0
        } else {
            number(nth(old, n(0.0)))
        })],
    );
    let mut code = Asm::new();
    code.load_slot(enabled);
    let code = p.code(code);
    p.set_resource_gate(r, code);
    for (name, refresh) in [("set", false), ("refresh", true)] {
        let mut code = Asm::new();
        code.load_param(0)
            .store_slot(input)
            .load_param(1)
            .store_slot(enabled);
        if refresh {
            code.refresh(r);
        }
        code.op(Opcode::Unit, &[]);
        let code = p.code(code);
        p.action(
            name,
            &[("input", num), ("enabled", boolean)],
            &[input, enabled],
            code,
        );
    }
    p.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let mut r = Runner::boot(
        p.finish().unwrap(),
        Data(value_in(nth(prev, n(0.0)))),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    if matches!(nth(args[0].clone(), n(1.0)), V::Nil) {
        r.act("set", vec![Value::Number(0.0), Value::Bool(false)])
            .unwrap();
    }
    r.data().0 = value_in(args[4].clone());
    r.act(
        if force { "refresh" } else { "set" },
        vec![value_in(nth(now, n(0.0))), Value::Bool(gate)],
    )
    .unwrap();
    let v = value_out(r.resource("r").unwrap().clone());
    let held = if gate {
        a(r.resource_args("r")
            .unwrap()
            .iter()
            .cloned()
            .map(value_out)
            .collect())
    } else {
        nil()
    };
    a(vec![v, held, b(!gate)])
}
