use exact_engine_api::*;
use exact_engine_interim::{Interim, Links, DEFAULT_VIEWPORT};
use exact_engine_shell::Shell;
use exact_scene::Snapshot;
use serde_json::{json, Value};
use std::{hint::black_box, time::Instant};

struct Font;
impl Platform for Font {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        let natural = text.chars().count() as f32 * size * 0.5;
        let lines = if width > 0. { (natural / width).ceil().max(1.) } else { text.len().max(1) as f32 };
        Metrics { width: natural.min(width), height: size * lines, baseline: size * 0.8 }
    }
}
fn instructions() -> u64 {
    let mut r = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // The SDK's v4 record is provided by libc; the kernel writes the entire record.
    let status = unsafe { libc::proc_pid_rusage(std::process::id() as i32, 4, r.as_mut_ptr().cast()) };
    assert_eq!(status, 0, "proc_pid_rusage failed; run on macOS with process counters available");
    let n = unsafe { r.assume_init() }.ri_instructions;
    assert!(n > 0, "instruction counter unavailable; use a host exposing ri_instructions");
    n
}
#[derive(Clone, Default)]
struct Cost {
    instructions: u64,
    ns: u64,
}
fn measured<T>(f: impl FnOnce() -> T) -> (T, Cost) {
    let a = instructions();
    let t = Instant::now();
    let v = f();
    let ns = t.elapsed().as_nanos() as u64;
    let b = instructions();
    (v, Cost { instructions: b - a, ns })
}
#[derive(Default)]
struct Sample {
    phases: Vec<(String, Cost)>,
    bytes: usize,
    changed: usize,
    revisions: usize,
    reads: usize,
    writes: usize,
    read_names: Vec<String>,
    write_names: Vec<String>,
    texts: Vec<String>,
    url: String,
}
impl Sample {
    fn cost(&self) -> Cost {
        Cost {
            instructions: self.phases.iter().map(|p| p.1.instructions).sum(),
            ns: self.phases.iter().map(|p| p.1.ns).sum(),
        }
    }
    fn phase<T>(&mut self, label: &str, f: impl FnOnce() -> T) -> T {
        let (v, c) = measured(f);
        self.phases.push((label.into(), c));
        v
    }
}
fn accepted(v: Verdict) {
    assert_eq!(v, Verdict::Accepted);
}
fn find<E: Engine>(e: &mut E, id: &str) -> u32 {
    match e.sync(Question::Find { test_id: id.into() }).unwrap() {
        Answered::Node(Some(n)) => n,
        v => panic!("missing {id}: {v:?}"),
    }
}
fn event<E: Engine>(e: &mut E, v: Event) {
    assert_eq!(e.post(v), Verdict::Queued);
    accepted(e.run());
    assert_eq!(e.run(), Verdict::Idle);
}
fn work<E: Engine>(e: &mut E, method: &str, suffix: &str) -> E::Capability {
    let mut w = e.take_work();
    assert_eq!(w.len(), 1, "expected one {method} {suffix}: {w:?}");
    let w = w.pop().unwrap();
    assert_eq!(w.method, method);
    assert!(w.url.ends_with(suffix), "{}", w.url);
    w.capability
}
fn response(body: &[u8]) -> Reply {
    Reply::Response { status: 200, headers: vec![], body: body.to_vec() }
}
fn present<E: Engine>(e: &mut E, snapshot: &mut Snapshot, sample: &mut Sample) {
    let r = sample.phase("layout+scene", || e.take_revision().unwrap());
    if let Some(r) = r {
        sample.bytes += r.size();
        // Node identities affected by node records, side rows or removals; geometry-only
        // node records alone would miss a text-only delta.
        let mut ids = std::collections::BTreeSet::new();
        ids.extend(r.nodes.iter().map(|n| n.node));
        struct Changed<'a>(&'a exact_scene::Revision, &'a mut std::collections::BTreeSet<u32>);
        impl exact_scene::Visit for Changed<'_> {
            fn side<R: exact_scene::Side>(&mut self) {
                if R::BY_NODE {
                    self.1.extend(R::rows(self.0).iter().map(|r| r.key() as u32));
                }
            }
        }
        exact_scene::each_side(&mut Changed(&r, &mut ids));
        ids.extend(r.removals.iter().filter(|r| r.table == exact_scene::Table::Node as u32).map(|r| r.key as u32));
        sample.changed += ids.len();
        sample.revisions += 1;
        snapshot.apply(&r).unwrap();
        let h = r.header;
        accepted(e.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)));
    }
}
fn settle<E: Engine>(e: &mut E, s: &mut Snapshot) {
    present(e, s, &mut Sample::default());
}
fn press<E: Engine>(e: &mut E, id: &str) {
    let n = find(e, id);
    event(e, Event::Press { node: n });
}
fn listed<E: Engine>(e: &mut E, s: &mut Snapshot, body: &[u8]) {
    e.open("/").unwrap();
    let c = work(e, "GET", "/notes");
    accepted(e.deliver(&c, response(body)));
    settle(e, s);
}
fn detail<E: Engine>(e: &mut E, s: &mut Snapshot) {
    press(e, "row-1");
    let c = work(e, "GET", "/notes/1");
    accepted(e.deliver(&c, response(br#"{"id":1,"title":"Note 1"}"#)));
    settle(e, s);
}
fn bodies(n: usize, changed: bool) -> Vec<u8> {
    serde_json::to_vec(
        &(1..=n)
            .map(|id| {
                json!({"id":id,
        "title":format!("Note {id}{}", if changed && id == 1 { "x" } else { "" })})
            })
            .collect::<Vec<_>>(),
    )
    .unwrap()
}
fn run<E: Engine>(mut e: E, n: usize, turn: usize) -> Sample {
    let body = bodies(n, false);
    let changed = bodies(n, true);
    let mut s = Snapshot::default();
    if turn != 1 {
        listed(&mut e, &mut s, &body);
    }
    if turn >= 5 || turn == 2 || turn == 3 {
        detail(&mut e, &mut s);
    }
    let mut pending = None;
    if turn == 2 || turn == 3 {
        press(&mut e, "save");
        let c = work(&mut e, "PATCH", "/notes/1");
        accepted(e.deliver(&c, response(br#"{"id":1,"title":"Note 1"}"#)));
        pending = Some(work(&mut e, "GET", "/notes"));
        event(&mut e, Event::Back);
        settle(&mut e, &mut s);
    }
    if turn == 6 || turn == 7 {
        let node = find(&mut e, "title");
        event(&mut e, Event::Text { node, text: "Note 1x".into() });
        settle(&mut e, &mut s);
    }
    let node = match turn {
        4 => find(&mut e, "row-1"),
        5 => find(&mut e, "title"),
        7 => find(&mut e, "save"),
        _ => 0,
    };
    let from = e.turns(0).len() as u64;
    let mut sample = Sample::default();
    match turn {
        1 => {
            let reply = response(&body);
            sample.phase("open+list-reply", || {
                e.open("/").unwrap();
                let c = work(&mut e, "GET", "/notes");
                accepted(e.deliver(&c, reply));
            });
        }
        2 | 3 => {
            let reply = response(if turn == 2 { &changed } else { &body });
            sample.phase("list-reply", || accepted(e.deliver(pending.as_ref().unwrap(), reply)));
        }
        4 => {
            let c = sample.phase("press", || {
                event(&mut e, Event::Press { node });
                work(&mut e, "GET", "/notes/1")
            });
            present(&mut e, &mut s, &mut sample);
            let reply = response(br#"{"id":1,"title":"Note 1"}"#);
            sample.phase("detail-reply", || accepted(e.deliver(&c, reply)));
        }
        5 => sample.phase("type", || event(&mut e, Event::Text { node, text: "Note 1x".into() })),
        6 => sample.phase("back", || event(&mut e, Event::Back)),
        7 => {
            let c = sample.phase("send", || {
                event(&mut e, Event::Press { node });
                work(&mut e, "PATCH", "/notes/1")
            });
            present(&mut e, &mut s, &mut sample);
            let reply = response(br#"{"id":1,"title":"Note 1x"}"#);
            let c = sample.phase("mutation-reply", || {
                accepted(e.deliver(&c, reply));
                work(&mut e, "GET", "/notes")
            });
            present(&mut e, &mut s, &mut sample);
            let reply = response(&changed);
            sample.phase("refresh-reply", || accepted(e.deliver(&c, reply)));
        }
        _ => unreachable!(),
    }
    present(&mut e, &mut s, &mut sample);
    for t in e.turns(from) {
        sample.reads += t.reads.len();
        sample.writes += t.writes.len();
        sample.read_names.extend(t.reads.iter().map(|r| format!("{:?}:{}", r.kind, r.name)));
        sample.write_names.extend(t.writes.iter().map(|w| w.slot.clone()));
    }
    sample.texts = s.tables().sides.texts.values().map(|(_, t)| t.clone()).collect();
    sample.url = e.url();
    sample
}
fn shell(plan: &[u8]) -> Shell {
    Shell::from_plan(plan, 7, Box::new(Font), DEFAULT_VIEWPORT, Links::ALL).unwrap()
}
fn interim(plan: &[u8]) -> Interim {
    Interim::from_plan(plan, 7, Box::new(Font), DEFAULT_VIEWPORT, Links::ALL).unwrap()
}
fn same(a: &Sample, b: &Sample) -> Result<(), String> {
    if a.texts != b.texts || a.url != b.url {
        return Err("published texts or URL differ".into());
    }
    Ok(())
}
fn median(mut v: Vec<u64>) -> u64 {
    v.sort_unstable();
    v[v.len() / 2]
}
fn summary(v: &[Sample]) -> Value {
    let first = &v[0];
    let phases: Vec<_> = first
        .phases
        .iter()
        .enumerate()
        .map(|(i, (name, _))| {
            json!({
        "name":name, "instructions":median(v.iter().map(|s| s.phases[i].1.instructions).collect()),
        "wall_ns_min":v.iter().map(|s| s.phases[i].1.ns).min(),
        "wall_ns_median":median(v.iter().map(|s| s.phases[i].1.ns).collect())})
        })
        .collect();
    json!({"repetitions":v.len(), "instructions":median(v.iter().map(|s| s.cost().instructions).collect()),
        "wall_ns_min":v.iter().map(|s| s.cost().ns).min(),
        "wall_ns_median":median(v.iter().map(|s| s.cost().ns).collect()),
        "revision_bytes":first.bytes,"changed_nodes":first.changed,"revisions":first.revisions,
        "reads":first.reads,"writes":first.writes,"read_names":first.read_names,
        "write_names":first.write_names,"phases":phases})
}
fn main() {
    let mode = std::env::args().nth(1).expect("use smoke, instrument, or measure");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plan = contract::compile_path(&root.join("apps/notes/app.contract")).unwrap().encode();
    if mode == "smoke" || mode == "seed" {
        let mut errors = vec![];
        for turn in 1..=7 {
            let a = run(shell(&plan), 10, turn);
            let mut b = run(interim(&plan), 10, turn);
            if mode == "seed" && turn == 2 {
                b.texts.push("wrong title".into());
            }
            if let Err(e) = same(&a, &b) {
                errors.push(format!("turn {turn}: {e}"));
            }
            let has = |text: &str| a.texts.iter().any(|s| s == text);
            assert!(
                has(if [2, 5, 6, 7].contains(&turn) && turn != 6 { "Note 1x" } else { "Note 1" }),
                "turn {turn}: expected title missing: {:?}",
                a.texts
            );
            println!(
                "turn {turn}: shell {} bytes/{} nodes, interim {} bytes/{} nodes",
                a.bytes, a.changed, b.bytes, b.changed
            );
        }
        assert!(errors.is_empty(), "{}", errors.join("; "));
    } else if mode == "instrument" {
        let empty: Vec<_> = (0..200).map(|_| measured(|| black_box(())).1.instructions).collect();
        let mut checks = vec![];
        for name in ["shell", "interim"] {
            let mut batches = vec![];
            for _ in 0..2 {
                let v: Vec<_> = (0..30)
                    .map(|_| if name == "shell" { run(shell(&plan), 1000, 5) } else { run(interim(&plan), 1000, 5) })
                    .collect();
                batches.push(summary(&v)["instructions"].as_u64().unwrap());
            }
            let fraction = (batches[0] as f64 / batches[1] as f64 - 1.).abs();
            checks.push(json!({"engine":name,"n":1000,"turn":5,"batches":batches,
                "difference_fraction":fraction,"within_two_percent":fraction <= 0.02}));
        }
        println!(
            "{}",
            json!({"empty_instructions_median":median(empty.clone()),
            "empty_instructions_min":empty.iter().min(),"checks":checks})
        );
    } else {
        assert_eq!(mode, "measure", "use smoke, seed, instrument, or measure");
        for n in [10, 100, 1000, 10000] {
            for turn in 1..=7 {
                let repetitions = if n == 10000 { 30 } else { 200 };
                let (mut a, mut b) = (vec![], vec![]);
                for i in 0..repetitions + 2 {
                    // Alternate engine order; discard two warm-ups for each cell.
                    let (x, y) = if i % 2 == 0 {
                        (run(shell(&plan), n, turn), run(interim(&plan), n, turn))
                    } else {
                        let y = run(interim(&plan), n, turn);
                        (run(shell(&plan), n, turn), y)
                    };
                    same(&x, &y).unwrap();
                    if i >= 2 {
                        a.push(x);
                        b.push(y);
                    }
                }
                println!("{}", json!({"n":n,"turn":turn,"shell":summary(&a),"interim":summary(&b)}));
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parity_refuses_a_changed_published_title() {
        let a = Sample { texts: vec!["Note 1".into()], ..Sample::default() };
        let b = Sample { texts: vec!["wrong title".into()], ..Sample::default() };
        assert!(same(&a, &a).is_ok());
        assert!(same(&a, &b).is_err());
    }
}
