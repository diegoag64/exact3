use exact_kernel::PropId;
use exact_plan::{BindingKind, Opcode, Plan, StrId};

/// Select the native action carrier from executable plan rows.
pub fn dialog_commands_required(plan: &Plan) -> bool {
    let mut required = false;
    plan.each_code(&mut |code| {
        required |= exact_runner::vm::instructions(plan.code(code))
            .flatten()
            .any(|instruction| {
                instruction.op == Opcode::Command
                    && match plan.str(StrId(instruction.args[0] as u32)) {
                        "showModal" => true,
                        "close" => instruction.args[1] != 0,
                        _ => false,
                    }
            });
    });
    required
}

/// Select the Back reader from the route plan's authored bindings.
pub fn back_guards_required(plan: &Plan) -> bool {
    plan.router.is_some()
        && plan.bindings.iter().any(|binding| {
            if binding.kind != BindingKind::Prop || binding.id != PropId::NavigationBack as u16 {
                return false;
            }
            let (code, _) = plan.read_code(plan.code(binding.expr));
            match code {
                [op, a, b, c, d, ret]
                    if *op == Opcode::Str as u8 && *ret == Opcode::Return as u8 =>
                {
                    !plan
                        .str(StrId(u32::from_le_bytes([*a, *b, *c, *d])))
                        .is_empty()
                }
                _ => true,
            }
        })
}
