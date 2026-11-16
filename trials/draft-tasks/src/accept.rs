//! A task's hidden acceptance script, run under the copied runner: `test`
//! blocks in the language's own test steps (`tap`, `type`, `clock`,
//! `expect text`, `expect tree`), delivered to the author's program as the
//! difftest delivers a corpus test, with the task's server answers seeded.

use contract_difftest::{observe, oracle, script};
use contract_syntax::{Step, TapForm};
use exact_plan::{Plan, TypeKind, TypesId, Value};

/// What the acceptance script found.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Every step held.
    Pass,
    /// The first step that did not hold.
    Fail(Failure),
}

/// A failing step, as a person running the script would see it.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    /// The test's name.
    pub test: String,
    /// The script's lines up to and including the failing one.
    pub steps: String,
    /// What the failing line expected.
    pub expected: String,
    /// What the app showed instead, and any action it refused on the way.
    pub actual: String,
}

impl Failure {
    /// The text the author is given.
    pub fn shown(&self) -> String {
        format!(
            "The check `{}` failed. Its steps, up to the one that failed:\n\n{}\n\nExpected: {}\nActual: {}\n",
            self.test, self.steps, self.expected, self.actual
        )
    }
}

/// One answer a task's server gives: a call and its reply, as JSON.
#[derive(Debug, Clone)]
pub struct Answer {
    pub source: String,
    pub args: Vec<serde_json::Value>,
    pub reply: serde_json::Value,
}

/// The answers in a task's `answers.json` (`[{"source", "args", "reply"}]`).
pub fn answers(json: &str) -> Result<Vec<Answer>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    v.as_array()
        .ok_or("answers: not a list")?
        .iter()
        .map(|a| {
            Ok(Answer {
                source: a["source"].as_str().ok_or("answer without source")?.into(),
                args: a["args"].as_array().ok_or("answer without args")?.clone(),
                reply: a["reply"].clone(),
            })
        })
        .collect()
}

/// Run `tests` (the hidden script's text) against `program`. Each input is
/// followed by the landing a host makes after it, so a request it sends is
/// answered and its `then` has run before the next step. `Err` is the
/// instrument's own failure: a step the script may not use, or a program
/// the in-process compiler refuses.
pub fn run(program: &str, tests: &str, answers: &[Answer]) -> Result<Verdict, String> {
    let decls = contract::tests(tests).map_err(|e| format!("acceptance script: {e}"))?;
    let lines: Vec<&str> = tests.lines().collect();
    let case = script::Case {
        name: "acceptance".into(),
        seed: None,
        source: program.to_string(),
        events: Vec::new(),
        path: None,
        stored: false,
        prerendered: false,
        launch: Default::default(),
    };
    let plan = contract::testing::compile_snapshot(program).0.map_err(|e| e.to_string())?;
    for t in &decls {
        let o = oracle::Oracle::for_case(&plan, &case);
        seed(&plan, &o, answers)?;
        let (mut driver, boot) = observe::Driver::new(plan.clone(), o);
        let mut now = boot;
        let mut refused = String::new();
        for step in &t.steps {
            let mut deliver = |e: script::Event, refused: &mut String| {
                let out = driver.step(&e);
                *refused += &refusals(&e.label(), &out);
                out
            };
            match step {
                Step::Tap { target, form: TapForm::Press, modifiers, .. } if modifiers.is_empty() => {
                    deliver(script::Event::Tap(target.clone()), &mut refused);
                    now = deliver(script::Event::InputLand, &mut refused);
                }
                Step::Type { target, text, append: false, .. } => {
                    deliver(script::Event::Type(target.clone(), text.clone()), &mut refused);
                    now = deliver(script::Event::InputLand, &mut refused);
                }
                Step::Clock { arg, .. } => {
                    let ms = arg.strip_prefix('+').and_then(|m| m.parse::<f64>().ok());
                    let ms = ms.ok_or_else(|| format!("acceptance script: `clock {arg}`: only `clock +ms`"))?;
                    now = deliver(script::Event::Clock(ms), &mut refused);
                }
                Step::ExpectText { .. } | Step::ExpectTree { .. } => {
                    let (ok, expected, actual) = holds(step, &now);
                    if !ok {
                        let start = t.span.line as usize;
                        let steps = lines[start - 1..step.span().line as usize].join("\n");
                        return Ok(Verdict::Fail(Failure {
                            test: t.name.clone(),
                            steps,
                            expected,
                            actual: format!("{actual}{refused}"),
                        }));
                    }
                }
                other => return Err(format!("acceptance script line {}: a step the script may not use", other.span().line)),
            }
        }
    }
    Ok(Verdict::Pass)
}

fn holds(step: &Step, now: &[String]) -> (bool, String, String) {
    match step {
        Step::ExpectText { target: id, value: v, .. } => {
            let prefix = format!("view {} ", observe::quote(id));
            let shown = now.iter().find_map(|l| l.strip_prefix(&prefix));
            let want = observe::quote(v);
            let actual = match shown {
                Some(s) => format!("the element `{id}` shows {s}"),
                None => format!("no element with testId `{id}` is shown"),
            };
            (shown == Some(want.as_str()), format!("the element `{id}` shows {want}"), actual)
        }
        Step::ExpectTree { target: id, present, .. } => {
            let prefix = format!("view {} ", observe::quote(id));
            let is = now.iter().any(|l| l.starts_with(&prefix));
            let say = |p: bool| {
                if p {
                    format!("an element with testId `{id}` is shown")
                } else {
                    format!("no element with testId `{id}` is shown")
                }
            };
            (is == *present, say(*present), say(is))
        }
        _ => unreachable!("only expectations are held"),
    }
}

/// A step's refused action, as a host's console shows it.
fn refusals(label: &str, out: &[String]) -> String {
    if !out.iter().any(|l| l == "outcome refused" || l == "outcome poisoned") {
        return String::new();
    }
    let why = out.iter().find_map(|l| l.strip_prefix("# ")).unwrap_or("");
    format!("\n(after `{label}`, the app refused the action: {why})")
}

/// Put the task's answers in the source's transcript, which it answers
/// from before it generates anything.
pub fn seed(plan: &Plan, o: &oracle::Oracle, answers: &[Answer]) -> Result<(), String> {
    for a in answers {
        let Some(row) = plan.sources.iter().find(|r| plan.str(r.name) == a.source) else {
            continue;
        };
        let params: Vec<TypesId> = row.params.iter().map(|p| plan.source_param(p).ty).collect();
        if params.len() != a.args.len() {
            continue;
        }
        let args = (params.iter().zip(&a.args))
            .map(|(t, v)| Ok((*t, value(plan, *t, v)?)))
            .collect::<Result<Vec<_>, String>>();
        let (Ok(args), Ok(reply)) = (args, value(plan, row.ty, &a.reply)) else {
            continue;
        };
        o.transcript.borrow_mut().push(oracle::Call {
            source: a.source.clone(),
            args,
            answer: (row.ty, reply),
        });
    }
    Ok(())
}

/// A JSON value as a value of type `ty`, or why it is not one.
fn value(plan: &Plan, ty: TypesId, v: &serde_json::Value) -> Result<Value, String> {
    let row = plan.type_(ty);
    Ok(match row.kind {
        TypeKind::Number => Value::Number(v.as_f64().ok_or("not a number")?),
        TypeKind::Bool => Value::Bool(v.as_bool().ok_or("not a bool")?),
        TypeKind::String => Value::str(v.as_str().ok_or("not a string")?),
        TypeKind::Unit => Value::Unit,
        TypeKind::Option => match (v, row.elem) {
            (serde_json::Value::Null, _) => Value::Option(None),
            (x, Some(e)) => Value::some(value(plan, e, x)?),
            _ => return Err("an option without an element type".into()),
        },
        TypeKind::List => {
            let e = row.elem.ok_or("a list without an element type")?;
            Value::list(
                (v.as_array().ok_or("not a list")?.iter())
                    .map(|x| value(plan, e, x))
                    .collect::<Result<_, _>>()?,
            )
        }
        TypeKind::Record => Value::record(
            row.fields
                .iter()
                .map(|f| {
                    let f = plan.field(f);
                    value(plan, f.ty, &v[plan.str(f.name)])
                })
                .collect::<Result<_, _>>()?,
        ),
    })
}

/// Every configuration the runner shows while `tests` drive `program`: the
/// differential check compares two programs by it.
pub fn observe(program: &str, tests: &str) -> Result<Vec<String>, String> {
    let decls = contract::tests(tests).map_err(|e| format!("script: {e}"))?;
    let case = script::Case {
        name: "acceptance".into(),
        seed: None,
        source: program.to_string(),
        events: Vec::new(),
        path: None,
        stored: false,
        prerendered: false,
        launch: Default::default(),
    };
    let plan = contract::testing::compile_snapshot(program).0.map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for t in &decls {
        let o = oracle::Oracle::for_case(&plan, &case);
        let (mut driver, boot) = observe::Driver::new(plan.clone(), o);
        out.push(format!("== test {}", t.name));
        out.extend(boot.into_iter().filter(|l| !l.starts_with("ran ")));
        for step in &t.steps {
            let events = match step {
                Step::Tap { target, .. } => vec![script::Event::Tap(target.clone()), script::Event::InputLand],
                Step::Type { target, text, .. } => vec![script::Event::Type(target.clone(), text.clone()), script::Event::InputLand],
                _ => Vec::new(),
            };
            for e in events {
                out.extend(driver.step(&e).into_iter().filter(|l| !l.starts_with("ran ")));
            }
        }
    }
    Ok(out)
}
