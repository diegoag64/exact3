//! Shell executor under the existing observations; ceiling: 600 adapter lines excluding tests and corpus. The extra 150 lines buy checked refusal laws and the census floor.
use crate::{
    observe,
    oracle::Oracle,
    script::{Case, Event},
};
use exact_engine_api::{Answered, Engine, Question, Reply, Verdict};
use exact_engine_shell::Shell;
use exact_plan::Plan;
use exact_runner::DataSource;
use std::{cell::RefCell, collections::BTreeMap, path::PathBuf, rc::Rc};

fn outside(plan: &Plan, case: &Case) -> Option<&'static str> {
    Shell::refused_class(plan).or_else(|| case.prerendered.then_some("prerendered tab boot"))
}

fn state(shell: &mut Shell, plan: &Plan, out: &mut Vec<String>) {
    for (kind, name, v) in shell.observed_values() {
        out.push(format!("{kind} {name} {}", observe::value(&v)));
    }
    for (m, n) in plan
        .mutations
        .iter()
        .zip(shell.observed_queues())
        .filter(|(m, _)| m.mode == exact_plan::MutationMode::Queue)
    {
        out.push(format!("queued {} {n}", plan.str(m.name)));
    }
    for (name, args) in shell.take_commands() {
        let args: String = args
            .iter()
            .map(|a| format!(" {}", observe::value(a)))
            .collect();
        out.push(format!("command {name}{args}"));
    }
    for (name, text) in shell.observed_views() {
        out.push(format!(
            "view {} {}",
            observe::quote(&name),
            text.as_deref().map_or("-".into(), observe::quote)
        ));
    }
}

#[path = "shell_initializers.rs"]
mod initializers;
#[path = "shell_urls.rs"]
mod urls;

fn execute(plan: &Plan, case: &Case) -> Result<Vec<String>, String> {
    let answers = Rc::new(RefCell::new(Vec::<Reply>::new()));
    let saved = answers.clone();
    let oracle = RefCell::new(Oracle::for_case(plan, case));
    let source_plan = plan.clone();
    let mut shell = Shell::with_format(
        plan.clone(),
        1,
        Box::new(move |name, args| {
            let value = oracle
                .borrow_mut()
                .query(name, args)
                .map_err(|e| format!("{e:?}"))?;
            let source = source_plan
                .sources
                .iter()
                .find(|s| source_plan.str(s.name) == name)
                .ok_or_else(|| format!("source {name} has no declared shape"))?;
            let shape = exact_js_value::Shape::from_plan(&source_plan, source.ty)?;
            let body = serde_json::to_vec(&exact_js_value::to_json(&value, &shape)?)
                .map_err(|e| e.to_string())?;
            let index = saved.borrow().len();
            saved.borrow_mut().push(Reply::Response {
                status: 200,
                headers: vec![],
                body,
            });
            Ok(exact_runner::Request::get(&format!("oracle:{index}")))
        }),
        Some(exact_runner::formatting),
    )?;
    let mut out = vec!["== boot".into()];
    if shell.open("/").is_err() {
        out.push("outcome refused".into());
        return Ok(out);
    }
    let refused = drain(&mut shell, &answers, false)?;
    out.push(
        if refused.is_some() {
            "outcome refused"
        } else {
            "outcome ok"
        }
        .into(),
    );
    if let Some(kept) = refused {
        out.push(format!("# CommitRefused kept-state={kept}"));
    }
    state(&mut shell, plan, &mut out);
    for event in &case.events {
        out.push(format!("== {}", event.label()));
        let turn = shell.turns(0).len() as u64;
        let mut input_checkpoint = None;
        let verdict = match event {
            Event::Tap(test) | Event::Type(test, _) => {
                let _ = drain(&mut shell, &answers, true)?;
                if let Ok(Answered::Node(Some(node))) = shell.sync(Question::Find {
                    test_id: test.clone(),
                }) {
                    let input = match event {
                        Event::Type(_, text) => exact_engine_api::Event::Text {
                            node,
                            text: text.clone(),
                        },
                        _ => exact_engine_api::Event::Press { node },
                    };
                    input_checkpoint = Some(shell.checkpoint_fingerprint()?);
                    shell.post(input);
                    shell.run()
                } else {
                    Verdict::CommitRefused
                }
            }
            Event::Clock(ms) | Event::TestClock(ms) => {
                if shell.advance_clock(*ms).is_err() || drain(&mut shell, &answers, true)?.is_some()
                {
                    Verdict::CommitRefused
                } else {
                    Verdict::Accepted
                }
            }
            Event::Land | Event::InputLand => {
                if drain(&mut shell, &answers, true)?.is_some() {
                    Verdict::CommitRefused
                } else {
                    Verdict::Accepted
                }
            }
        };
        let refused = drain(&mut shell, &answers, false)?;
        let outcome = if verdict == Verdict::Accepted && refused.is_none() {
            "ok"
        } else {
            "refused"
        };
        out.push(format!("outcome {outcome}"));
        for record in shell.turns(turn) {
            let ran = shell
                .input_at(record.index)
                .filter(|r| r.refused_at != Some(exact_engine_shell::InputStage::Payload))
                .and_then(|r| r.handler.as_ref())
                .map(|n| format!("handler {n}"))
                .or_else(|| match &record.cause {
                    exact_engine_api::Cause::Edit(n)
                        if n.starts_with("then ") || n.starts_with("queue ") =>
                    {
                        Some(n.clone())
                    }
                    _ => None,
                });
            if let Some(ran) = ran {
                out.push(format!(
                    "ran {ran} {}",
                    if record.verdict == Verdict::Accepted {
                        "ok"
                    } else {
                        "refused"
                    }
                ));
            }
        }
        if let Some(kept) = refused {
            out.push(format!("# CommitRefused kept-state={kept}"));
        }
        if verdict == Verdict::CommitRefused {
            if let Some(before) = input_checkpoint {
                out.push(format!(
                    "# CommitRefused kept-state={}",
                    before == shell.checkpoint_fingerprint()?
                ));
            }
        }
        state(&mut shell, plan, &mut out);
    }
    Ok(out)
}

fn drain(
    shell: &mut Shell,
    answers: &RefCell<Vec<Reply>>,
    land: bool,
) -> Result<Option<bool>, String> {
    for _ in 0..64 {
        if land {
            let before = shell.checkpoint_fingerprint()?;
            if shell.land() != Verdict::Accepted {
                return Ok(Some(before == shell.checkpoint_fingerprint()?));
            }
        }
        let work = shell.take_work();
        if work.is_empty() {
            return Ok(None);
        }
        for w in work {
            let index = w
                .url
                .strip_prefix("oracle:")
                .and_then(|s| s.parse::<usize>().ok())
                .ok_or_else(|| format!("no oracle response for {}", w.url))?;
            let reply = answers
                .borrow()
                .get(index)
                .cloned()
                .ok_or("oracle reply missing")?;
            let before = shell.checkpoint_fingerprint()?;
            if shell.deliver(&w.capability, reply) == Verdict::CommitRefused {
                let after = shell.checkpoint_fingerprint()?;
                return Ok(Some(before == after));
            }
        }
    }
    Err("shell source settlement exceeded 64 rounds".into())
}

fn differing_fields(left: &[String], right: &[String]) -> Vec<String> {
    let blocks = |lines: &[String]| {
        let mut block = 0;
        let mut fields = BTreeMap::new();
        let mut ordinals = BTreeMap::<String, usize>::new();
        for line in lines.iter().filter(|l| !l.starts_with('#')) {
            if line.starts_with("== ") {
                block += 1;
                ordinals.clear();
            }
            let mut words = line.split_whitespace();
            let kind = words.next().unwrap_or("empty");
            let key = match kind {
                "slot" | "derive" | "resource" | "queued" | "view" | "store" => {
                    format!("{kind}/{}", words.next().unwrap_or("?"))
                }
                _ => kind.into(),
            };
            let ordinal = ordinals.entry(key.clone()).or_default();
            fields.insert((block, key, *ordinal), line.clone());
            *ordinal += 1;
        }
        fields
    };
    let (a, b) = (blocks(left), blocks(right));
    let mut classes = std::collections::BTreeSet::new();
    for key in a.keys().chain(b.keys()) {
        if a.get(key) != b.get(key) {
            classes.insert(key.1.split('/').next().unwrap().to_string());
        }
    }
    if classes.is_empty() {
        let keep = |lines: &[String]| {
            lines
                .iter()
                .filter(|l| !l.starts_with('#'))
                .cloned()
                .collect::<Vec<_>>()
        };
        if keep(left) != keep(right) {
            classes.insert("order".into());
        }
    }
    classes.into_iter().collect()
}

fn declared_law(case: &str) -> Result<Option<String>, String> {
    let table: toml::Value =
        toml::from_str(include_str!("../shell-differences.toml")).map_err(|e| e.to_string())?;
    Ok(table["law"]
        .as_array()
        .ok_or("expected law rows")?
        .iter()
        .find(|law| {
            law["cases"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|v| v.as_str() == Some(case)))
        })
        .and_then(|law| law["name"].as_str().map(str::to_owned)))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Census {
    agree: usize,
    differ: usize,
    declared: usize,
    outside: usize,
    refused: usize,
}
impl Census {
    fn failures(&self, floor: &Self) -> Vec<String> {
        let mut out = vec![];
        for (name, actual, bound, bad) in [
            ("agree", self.agree, floor.agree, self.agree < floor.agree),
            (
                "differ",
                self.differ,
                floor.differ,
                self.differ > floor.differ,
            ),
            (
                "outside",
                self.outside,
                floor.outside,
                self.outside > floor.outside,
            ),
            ("refused", self.refused, 0, self.refused != 0),
        ] {
            if bad {
                out.push(format!("{name}: {actual}, recorded bound {bound}"));
            }
        }
        out
    }
    fn read(v: &toml::Value) -> Result<Self, String> {
        let n = |key: &str| {
            v.get(key)
                .and_then(toml::Value::as_integer)
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| format!("census needs nonnegative {key}"))
        };
        let count = |key| match v.get(key).and_then(toml::Value::as_table) {
            Some(cases) => Ok(cases.len()),
            None => n(key),
        };
        Ok(Self {
            agree: n("agree")?,
            differ: count("differ")?,
            declared: n("declared")?,
            outside: count("outside")?,
            refused: 0,
        })
    }
}
#[derive(Default)]
struct CaseLists {
    differ: Vec<(String, Vec<String>)>,
    outside: Vec<(String, &'static str)>,
}

impl CaseLists {
    fn failures(&self, bound: &toml::Value) -> Result<Vec<String>, String> {
        let names = |key| {
            bound
                .get(key)
                .and_then(toml::Value::as_table)
                .ok_or_else(|| format!("corpus census needs named {key} cases"))
        };
        let differ = names("differ")?;
        let outside = names("outside")?;
        let mut failures = vec![];
        for (name, fields) in &self.differ {
            let recorded = differ.get(name).and_then(toml::Value::as_str);
            if recorded.is_none_or(|why| why.trim().is_empty())
                || fields.iter().any(|field| field == "Lean/runner")
            {
                failures.push(format!("DIFFER {name}: {}", fields.join(", ")));
            }
        }
        for (name, why) in &self.outside {
            if outside.get(name).and_then(toml::Value::as_str) != Some(*why) {
                failures.push(format!("OUTSIDE-SHELL {name}: the shell has no {why}"));
            }
        }
        Ok(failures)
    }
}

pub fn run(args: &[String]) -> Result<bool, String> {
    if args.first().is_none_or(|a| a != "check") {
        let (actual, _) = measure(args)?;
        return Ok(actual.differ == 0 && actual.refused == 0);
    }
    if args.len() != 1 {
        return Err("shell check takes no arguments".into());
    }
    let path = crate::leanrun::project().join("../engine/shell/census.toml");
    let floor: toml::Value =
        toml::from_str(&std::fs::read_to_string(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let mut failures = vec![];
    for (name, argv) in [
        ("corpus", vec!["corpus", "--lean"]),
        (
            "random",
            vec!["random", "--seed", "7", "--count", "500", "--lean"],
        ),
    ] {
        let (actual, cases) = measure(&argv.into_iter().map(str::to_owned).collect::<Vec<_>>())?;
        let row = floor
            .get(name)
            .ok_or_else(|| format!("missing {name} census"))?;
        let bound = Census::read(row)?;
        if name == "corpus" {
            failures.extend(cases.failures(row)?);
        }
        failures.extend(
            actual
                .failures(&bound)
                .into_iter()
                .map(|f| format!("{name}: {f}")),
        );
        if actual != bound {
            println!("RECORD {name}: {actual:?}");
        }
    }
    if failures.is_empty() {
        Ok(true)
    } else {
        Err(failures.join("\n"))
    }
}

fn measure(args: &[String]) -> Result<(Census, CaseLists), String> {
    let lean = std::process::Command::new(crate::leanrun::lake())
        .arg("--version")
        .current_dir(crate::leanrun::project())
        .output()
        .is_ok_and(|o| o.status.success());
    if args.iter().any(|a| a == "--lean") && !lean {
        return Err("Lean was requested but is unavailable; install the pinned toolchain".into());
    }
    let args: Vec<_> = args.iter().filter(|a| *a != "--lean").cloned().collect();
    let cases = if args.first().is_some_and(|a| a == "random") {
        let (mut seed, mut count) = (1u64, 100usize);
        let mut it = args[1..].iter();
        while let Some(a) = it.next() {
            let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
            match a.as_str() {
                "--seed" => seed = v.parse().map_err(|e| format!("seed: {e}"))?,
                "--count" => count = v.parse().map_err(|e| format!("count: {e}"))?,
                _ => return Err(format!("unknown shell argument {a}")),
            }
        }
        (0..count as u64)
            .map(|i| crate::gen::case(seed.wrapping_add(i), &Default::default()))
            .collect::<Vec<_>>()
    } else {
        let paths: Vec<_> = args
            .iter()
            .filter(|a| *a != "corpus")
            .map(PathBuf::from)
            .collect();
        let paths = if paths.is_empty() {
            vec![crate::leanrun::project().join("corpus")]
        } else {
            paths
        };
        let (scripts, errors) = crate::corpus(&paths)?;
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        scripts.into_iter().map(|s| s.case).collect()
    };
    let lean_outcomes = if lean {
        crate::leanrun::build()?;
        Some(crate::check(cases.clone(), 64, "shell")?)
    } else {
        println!("shell: Lean unavailable; comparing the shell and copied runner");
        None
    };
    let dir = crate::work_dir().join("failures");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let (mut agree, mut refused, mut declarations) = (0, 0, 0);
    let mut case_lists = CaseLists::default();
    let mut classes = BTreeMap::<String, usize>::new();
    for (i, case) in cases.iter().enumerate() {
        let plan = match crate::compile(case) {
            Ok(p) => p,
            Err(e) => {
                refused += 1;
                println!("REFUSED {}: {e}", case.name);
                continue;
            }
        };
        if let Some(why) = outside(&plan, case) {
            *classes
                .entry(format!("OUTSIDE-SHELL: the shell has no {why}"))
                .or_default() += 1;
            println!("OUTSIDE-SHELL {}: the shell has no {why}", case.name);
            case_lists.outside.push((case.name.clone(), why));
            continue;
        }
        let (runner, _) = observe::run(plan.clone(), Oracle::for_case(&plan, case), &case.events);
        let actual = match execute(&plan, case) {
            Ok(lines) => lines,
            Err(e) => vec![format!("adapter error: {e}")],
        };
        let mut fields = differing_fields(&runner, &actual);
        if let Some(outcomes) = &lean_outcomes {
            match &outcomes[i].verdict {
                crate::Verdict::Agree => {}
                crate::Verdict::Unsupported(why) => println!("OUTSIDE-LEAN {}: {why}", case.name),
                other => {
                    println!("LEAN {}: {other:?}", case.name);
                    fields.push("Lean/runner".into());
                }
            }
        }
        let law = declared_law(&case.name)?;
        let declaration = if law.as_deref() == Some("typed-link-admission") {
            urls::check(&plan, case, &actual)
        } else if law.as_deref() == Some("owned-initializers-run-on-first-mount") {
            initializers::check(&plan, case, &actual)
        } else {
            Ok(false)
        };
        match declaration {
            Ok(true) if !fields.contains(&"Lean/runner".into()) => {
                declarations += 1;
                println!("DECLARED {}: {}", case.name, law.as_deref().unwrap());
                continue;
            }
            Err(e) => {
                refused += 1;
                fields.push(e);
            }
            _ => {}
        }
        if fields.is_empty() {
            agree += 1;
            continue;
        }
        for field in &fields {
            *classes.entry(format!("DIFFER: {field}")).or_default() += 1;
        }
        let group = if args.first().is_some_and(|a| a == "random") {
            "random"
        } else {
            "corpus"
        };
        let stem = dir.join(format!("shell-{group}-{}-{i}", std::process::id()));
        for (ext, contents) in [
            ("contract", case.source.clone()),
            (
                "events",
                case.events
                    .iter()
                    .map(Event::label)
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            ("rust.txt", runner.join("\n")),
            ("shell.txt", actual.join("\n")),
        ] {
            std::fs::write(stem.with_extension(ext), contents).map_err(|e| e.to_string())?;
        }
        println!(
            "DIFFER {}: {}; kept {}",
            case.name,
            fields.join(", "),
            stem.display()
        );
        case_lists.differ.push((case.name.clone(), fields));
    }
    for (class, count) in classes {
        println!("CLASS {class}: {count}");
    }
    let differ = case_lists.differ.len();
    let outside = case_lists.outside.len();
    println!("shell: {} cases: {agree} agree, {differ} differ, {declarations} DECLARED, {outside} OUTSIDE-SHELL, {refused} refused", cases.len());
    Ok((
        Census {
            agree,
            differ,
            declared: declarations,
            outside,
            refused,
        },
        case_lists,
    ))
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
