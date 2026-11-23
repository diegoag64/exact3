use super::PROBE_READER;
use crate::Prepared;
use exact_model::{DoorSubject, PressMode, Schedule, fixtures::Fixture};
use exact_plan::Plan;

/// Add readers for every flag through Contract, so both engines execute their VM inputs.
pub fn probes(source: &str) -> Result<Plan, String> {
    let plan = contract::compile(source).map_err(|e| e.to_string())?;
    let mut readers = String::new();
    let resources = plan
        .resources
        .iter()
        .map(|r| ("resource", plan.str(r.name)));
    let mutations = plan
        .mutations
        .iter()
        .map(|r| ("mutation", plan.str(r.name)));
    for (kind, name) in resources.chain(mutations) {
        for line in include_str!("../../programs/probes.contract")
            .lines()
            .filter(|l| kind == "resource" || !l.contains("_current"))
        {
            readers.push_str(&line.replace("KIND", kind).replace("NAME", name));
            readers.push('\n');
        }
    }
    // The probes are real readers: their settled values participate in a queue
    // basis on both executors, while unrelated unread derives stay unread.
    let (head, body) = source
        .split_once("  view\n")
        .ok_or("add a root view for observation probes")?;
    let end = body.find("\ncomponent ").map_or(body.len(), |i| i + 1);
    let mounted: String = readers
        .lines()
        .filter_map(|line| line.strip_prefix("  derive "))
        .map(|line| {
            let name = line.split(" =").next().unwrap();
            format!("      text `${{{name}}}` testId=\"{PROBE_READER}{name}\"\n")
        })
        .collect();
    let nested: String = body[..end]
        .lines()
        .map(|line| format!("  {line}\n"))
        .collect();
    contract::compile(&format!(
        "{head}{readers}  view\n    column\n{mounted}{nested}{}",
        &body[end..]
    ))
    .map_err(|e| e.to_string())
}

/// Breadth-first histories from the explorer's own alphabet, without stopping at a finding.
pub fn schedules(p: &Prepared, bound: usize) -> Vec<Schedule> {
    let app = Fixture::from_id(p.subject_id()).unwrap();
    let mut histories = vec![app.setup()];
    let mut out = vec![];
    for _ in 0..bound {
        let mut next = vec![];
        for commands in histories {
            let mut subject = p.subject(PressMode::Posted);
            if commands
                .iter()
                .any(|c| subject.try_step(c.clone()).is_err())
            {
                continue;
            }
            for c in exact_explore::alphabet(&subject.observe(), app) {
                let mut commands = commands.clone();
                commands.push(c);
                out.push(Schedule {
                    scenario: app as u16,
                    seed: 0,
                    commands: commands.clone(),
                });
                next.push(commands);
            }
        }
        histories = next;
    }
    out
}

/// Mutation cardinality, trapping continuation, mode and sends per action are independent.
pub fn mutation_program(mode: &str, count: usize, trap: bool, sends: usize) -> String {
    let rows: String = (0..count)
        .map(|i| {
            include_str!("../../programs/mutation.contract")
                .replace("INDEX", &i.to_string())
                .replace("MODE", if mode == "parallel" { "queue" } else { mode })
                .replace("DIVISOR", if trap && i == 0 { "0" } else { "1" })
        })
        .collect();
    let sends: String = (0..count)
        .flat_map(|i| (0..sends).map(move |_| format!("    send saved{i} = read({i})\n")))
        .collect();
    include_str!("../../programs/mutations.contract")
        .replace("ROWS", &rows)
        .replace("SENDS", &sends)
}

pub fn status_program(status: &str, reverse: bool, open: bool) -> String {
    let mut rows = [
        "  resource more = read(1) when quiet as shape number else empty()\n",
        "  resource count = read(2) when open as shape number else empty()\n",
    ];
    rows.rotate_left(usize::from(reverse));
    include_str!("../../programs/status.contract")
        .replace("STATUS", status)
        .replace("OPEN", if open { "true" } else { "false" })
        .replace("ROWS", &rows.concat())
}

pub fn instance_program(count: usize, resource: bool) -> String {
    include_str!("../../programs/instances.contract")
        .replace("INITIAL", ["[]", "[1]", "[1, 2]"][count])
        .replace(
            "RESOURCE",
            if resource {
                "  resource answer = read(id) for id in ids.filter(x => enabled) as shape number"
            } else {
                ""
            },
        )
        .replace(
            "TEXT",
            if resource {
                "      text `${answer.length}`"
            } else {
                ""
            },
        )
}

/// Resource modes and send shapes are a closed product over one source template.
pub fn async_programs() -> Vec<(String, usize, String)> {
    let template = include_str!("../../programs/resources.contract");
    ["queue", "parallel"]
        .into_iter()
        .flat_map(|mode| {
            ["", "    send saved = read(2)\n", "    saved = some(99)\n"]
                .into_iter()
                .enumerate()
                .map(move |(shape, tail)| {
                    let source = template.replace("MODE", mode).replace("TAIL", tail);
                    (mode.into(), shape, source)
                })
        })
        .collect()
}
