//! Publication-time app sources (LLP 1177.023 §5.4 and §6).
use crate::{diagnostic, lowering, plan::Plan, provenance};
use exact_diag::Diagnostic;
use exact_plan::{builder::PlanBuilder, DerivesId, Opcode, Operand, TypeKind, TypesId, Value};
use exact_runner::{vm::instructions, DataError, DataSource};
use std::{fs::File, io::Read, path::Path};

const MODULE: &str = "app.ts";
const MODULE_BYTES: u64 = 1024;
const ARGUMENT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone)]
struct Count {
    name: String,
    unit: u16,
    #[cfg(test)]
    work: tests::Work,
}

impl Count {
    // Match the entire module before interpreting its one operation. No name
    // outside the function's two local bindings is available to its body.
    fn read(name: &str, bytes: &[u8]) -> Option<Self> {
        let prefix = format!(
            "export function {name}(text: string): number {{\n  let total = 0;\n  for (let index = 0; index < text.length; index++) {{\n    if (text.charCodeAt(index) === "
        );
        let literal = std::str::from_utf8(bytes)
            .ok()?
            .trim()
            .strip_prefix(&prefix)?
            .strip_suffix(") total++;\n  }\n  return total;\n}")?;
        let unit = literal
            .parse::<u16>()
            .ok()
            .filter(|unit| unit.to_string() == literal)?;
        Some(Self {
            name: name.into(),
            unit,
            #[cfg(test)]
            work: Default::default(),
        })
    }

    fn run(&self, text: &str) -> usize {
        text.encode_utf16()
            .filter(|unit| {
                #[cfg(test)]
                self.work.visit();
                *unit == self.unit
            })
            .count()
    }
}

impl DataSource for Count {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        if source != self.name {
            return Err(DataError::UnknownSource(source.into()));
        }
        let text = match args {
            [arg] => arg.as_str().filter(|text| text.len() <= ARGUMENT_BYTES),
            _ => None,
        }
        .ok_or_else(|| DataError::BadArguments("Expected one string of at most 16 MiB".into()))?;
        #[cfg(test)]
        self.observe_query(text);
        Ok(Value::Number(self.run(text) as f64))
    }
}

pub(crate) fn specialize(
    compiled: &mut exact_plan::Plan,
    map: &contract::SourceMap,
    app: &Path,
) -> Result<Option<(String, Vec<u8>)>, Box<Diagnostic>> {
    let mut names = compiled
        .sources
        .iter()
        .map(|s| compiled.str(s.name))
        .filter(|name| {
            !exact_plan::runner_owned_source(name)
                && compiled.fetch_named(name).is_none()
                && compiled.module_named(name).is_none()
        });
    let Some(name) = names.next() else {
        return Ok(None);
    };
    let at = compiled
        .resources
        .iter()
        .find(|row| compiled.str(row.source) == name)
        .map_or(name, |row| compiled.str(row.name));
    let diagnostic = |message: &str, fix: &str| {
        let mut d = diagnostic::refusal(
            diagnostic::STATIC,
            format!("App source {name} {message}"),
            fix,
        );
        d.range = provenance::declared(map, at, app).ok().flatten();
        Box::new(d)
    };
    let ineligible = |reason: &str| {
        diagnostic(
            &format!("cannot be specialised: {reason}"),
            "Use a declared source or use an import-free specialisable export in app.ts",
        )
    };
    let carrier = |reason: &str| {
        diagnostic(
            &format!("needs a carrier: {reason}"),
            "Give this source fixed publication arguments without refresh or use a declared source",
        )
    };
    let path = app.join(MODULE);
    let path = path
        .canonicalize()
        .map_err(|_| carrier("no specialisable app.ts for this resource"))?;
    if !path.starts_with(app) || !path.is_file() {
        return Err(ineligible("app.ts must be a file inside the app directory"));
    }
    if let Some(other) = names.next() {
        return Err(ineligible(&format!(
            "app.ts must have one export; {other} also needs a carrier"
        )));
    }
    let mut bytes = Vec::new();
    File::open(&path)
        .and_then(|file| file.take(MODULE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| ineligible(&format!("cannot read app.ts ({error})")))?;
    let data = Count::read(name, &bytes)
        .filter(|_| bytes.len() as u64 <= MODULE_BYTES)
        .ok_or_else(|| ineligible("app.ts is outside the checked pure function form"))?;
    let plan = Plan::new(compiled);
    let own = |row: &exact_plan::ResourcesRow| plan.str(row.source) == name;
    if plan.resources.is_empty() || !plan.mutations.is_empty() || !plan.resources.iter().all(own) {
        return Err(carrier("this slice needs only the app source's resources"));
    }
    for row in &plan.resources {
        if row.reader
            || row.keep
            || row.transient
            || row.placeholder.is_some()
            || !row.each.is_empty()
            || !row.gate.is_empty()
        {
            return Err(carrier(
                "the call has a resource lifetime beyond a fixed first answer",
            ));
        }
        if plan.type_(row.ty).kind != TypeKind::Number {
            return Err(ineligible("the resource must answer a number"));
        }
        let Some(id) = row.args.iter().next().filter(|_| row.args.len == 1) else {
            return Err(ineligible("the export takes one string"));
        };
        let arg = lowering::lower(&plan, plan.arg(id).expr);
        match arg.map(|body| body.value) {
            Ok(lowering::Expr::Text(text)) if text.len() <= ARGUMENT_BYTES => {}
            Ok(lowering::Expr::Text(_)) => return Err(ineligible("the argument exceeds 16 MiB")),
            _ => return Err(carrier("arguments can vary at run time")),
        }
    }
    let mut reads = Vec::new();
    for step in instructions(&compiled.code) {
        let step =
            step.map_err(|error| ineligible(&format!("cannot read plan code ({error:?})")))?;
        if step.op.operands() != [Operand::Idx("resources")] {
            continue;
        }
        match step.op {
            Opcode::LoadResource
            | Opcode::PendingResource
            | Opcode::FailedResource
            | Opcode::FailureResource
            | Opcode::CurrentResource => reads.push(step),
            _ => return Err(carrier("the call can refresh at run time")),
        }
    }
    let baked = contract::bake(compiled.clone(), data)
        .map_err(|error| ineligible(&format!("bake failed ({error})")))?;
    *compiled = fold(baked, &reads).map_err(|reason| ineligible(&reason))?;
    Ok(Some((MODULE.into(), bytes)))
}

fn fold(
    plan: exact_plan::Plan,
    reads: &[exact_runner::vm::Instruction],
) -> Result<exact_plan::Plan, String> {
    let mut values = Vec::new();
    for row in &plan.resources {
        let name = plan.str(row.name);
        let value = Value::from_bytes(plan.bytes(row.initial))
            .map_err(|_| format!("{name} has no baked answer"))?;
        if row.initial_args.len == 0 {
            return Err(format!("{name} has no baked argument identity"));
        }
        values.push((name.to_owned(), row.ty, value));
    }
    let mut b = PlanBuilder::from_plan(plan);
    let answers: Vec<_> = values
        .into_iter()
        .map(|(name, ty, value)| constant(&mut b, &name, ty, &value))
        .collect();
    let bool_ty = b.primitive(TypeKind::Bool);
    let settled = constant(&mut b, "#app-data-current", bool_ty, &Value::Bool(true));
    let idle = constant(&mut b, "#app-data-idle", bool_ty, &Value::Bool(false));
    let failure_ty = b
        .plan()
        .types
        .iter()
        .position(|ty| b.plan().str(ty.name) == "Failure");
    let failure = failure_ty.map(|id| {
        let ty = b.option(TypesId(id as u32));
        constant(&mut b, "#app-data-failure", ty, &Value::Option(None))
    });
    let mut folded = b.finish().map_err(|error| error.to_string())?;
    for step in reads {
        let id = match step.op {
            Opcode::LoadResource => answers[step.args[0] as usize],
            Opcode::CurrentResource => settled,
            Opcode::FailureResource => failure.ok_or("the plan has no Failure shape")?,
            _ => idle,
        };
        let code = folded.code.to_mut();
        code[step.pc] = Opcode::LoadDerive as u8;
        code[step.pc + 1..step.pc + 5].copy_from_slice(&id.0.to_le_bytes());
    }
    folded.resources.clear();
    folded.validate().map_err(|error| error.to_string())?;
    Ok(folded)
}

fn constant(b: &mut PlanBuilder, name: &str, ty: TypesId, value: &Value) -> DerivesId {
    let body = b.constant(value);
    b.derive(name, ty, body)
}

#[cfg(test)]
#[path = "app_data_tests.rs"]
mod tests;
