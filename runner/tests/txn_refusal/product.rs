use super::*;
use kinds::Shape;
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Before,
    Inside,
    After,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum TrapKind {
    Subject,
    Key,
    Initializer,
    Property,
    Style,
}
impl TrapKind {
    fn absorbed(self) -> bool {
        matches!(self, Self::Property | Self::Style)
    }
}
#[derive(Clone, Copy, Debug)]
struct Case {
    shape: Shape,
    edit: &'static str,
    place: Place,
    trap: TrapKind,
}
fn items(ids: &[usize], changed: bool) -> String {
    format!(
        "[{}]",
        ids.iter()
            .map(|id| format!(
                "Item(id={id}, text=\"{}{id}\", divisor=1)",
                if changed { "new" } else { "old" }
            ))
            .collect::<Vec<_>>()
            .join(", ")
    )
}
fn rows(c: Case) -> (Vec<usize>, Vec<usize>) {
    let initial = if c.shape == Shape::Duplicate {
        vec![0, 0, 2]
    } else {
        vec![0, 1, 2]
    };
    let ids = match c.edit {
        "insert" => vec![1, 3, 2, 0],
        "remove" => vec![2, 0],
        "reorder" => vec![1, 2, 0],
        "grow" => vec![0, 1, 2, 3, 4],
        "shrink" => vec![0],
        "zero" => vec![],
        "duplicate" => vec![0, 2, 0, 0],
        _ => initial.clone(),
    };
    (initial, ids)
}
fn program(c: Case) -> String {
    let (initial, ids) = rows(c);
    let changed = c.edit == "replace";
    let rows = items(&initial, false);
    let next = items(&ids, changed);
    let shown = if c.edit == "unmount" { "true" } else { "false" };
    let next_shown = if c.edit == "unmount" { "false" } else { "true" };
    let mut edits = String::new();
    if c.edit != "nothing" {
        edits += &format!("    rows = {next}\n");
    }
    if matches!(c.edit, "mount" | "unmount") {
        edits += &format!("    shown = {next_shown}\n");
    }
    if c.edit == "style" {
        edits += "    size = 22\n";
    }
    if c.shape == Shape::MatchKeep {
        edits += "    choice = some(\"new\")\n";
    }
    if c.shape == Shape::MatchSwap {
        edits += "    choice = some(\"new\")\n";
    }
    if matches!(c.shape, Shape::If | Shape::Switch) {
        edits += "    shown = not shown\n";
    }
    let mut s=format!("shape Item\n  id: number\n  text: string\n  divisor: number\ncomponent App\n  state rows: Item[] = {rows}\n  state shown = {shown}\n  state choice: option<string> = {}\n  state size = 16\n  state divisor = 1\n  state tick = 0\n  action step(bad: bool)\n{edits}    divisor = bad ? 0 : 1\n  action read\n    tick = tick + 1\n  view\n    column\n      text `${{tick}}` testId=\"tick\"\n", if c.shape==Shape::MatchSwap {"none"} else {"some(\"old\")"});
    let trap = |d: &str| -> String {
        match c.trap {
            TrapKind::Subject => {
                format!("for probe in range(1 / ({d})) key=probe\n  text \"probe\"\n")
            }
            TrapKind::Key => {
                format!("for probe in [0] key=range(1 / ({d})).length\n  text \"probe\"\n")
            }
            TrapKind::Initializer => format!("if ({d}) == 0\n  Init(divisor={d})\n"),
            TrapKind::Property => format!("text `${{range(1 / ({d})).length}}` testId=\"bad\"\n"),
            TrapKind::Style => {
                format!("text \"styled\" font-size=(range(1 / ({d})).length * 16) testId=\"bad\"\n")
            }
        }
    };
    fn indent(s: &str, n: usize) -> String {
        s.lines()
            .map(|l| format!("{}{l}\n", " ".repeat(n)))
            .collect()
    }
    if c.place == Place::Before {
        s += &indent(&trap("divisor"), 6);
    }
    let inside = if c.place == Place::Inside {
        trap(if c.edit == "grow" {
            "item.id == 4 ? divisor : 1"
        } else {
            "item.id == 2 ? divisor : 1"
        })
    } else {
        String::new()
    };
    let body = format!(
        "column\n  text item.text testId=`row-${{item.id}}` font-size=size\n{}",
        indent(&inside, 2)
    );
    let key = if c.shape == Shape::Index {
        "index"
    } else {
        "item.id"
    };
    let mut region = match c.shape {
        Shape::If | Shape::Switch | Shape::Mount => {
            let inner = if c.place == Place::Inside {
                trap("divisor")
            } else {
                String::new()
            };
            format!(
                "if shown\n{}else\n{}",
                indent(&format!("text \"present\" testId=\"arm\"\n{inner}"), 2),
                indent(&format!("text \"absent\" testId=\"arm\"\n{inner}"), 2)
            )
        }
        Shape::MatchKeep | Shape::MatchSwap => format!(
            "match choice\n  case some(bound)\n{}  case none\n    text \"none\" testId=\"bound\"\n",
            indent(
                &format!(
                    "text `${{bound}}:${{tick}}` testId=\"bound\"\n{}",
                    if c.place == Place::Inside {
                        trap("divisor")
                    } else {
                        String::new()
                    }
                ),
                4
            )
        ),
        Shape::Nested => format!(
            "for outer in [0] key=outer\n  for item, index in rows key={key}\n{}",
            indent(&body, 4)
        ),
        Shape::Owned => {
            "for item in rows key=item.id\n  Owned(id=item.id, divisor=divisor)\n".into()
        }
        Shape::Value | Shape::Index | Shape::Duplicate | Shape::Window | Shape::Reuse => {
            format!("for item, index in rows key={key}\n{}", indent(&body, 2))
        }
    };
    if matches!(c.shape, Shape::Window | Shape::Reuse) {
        region = format!(
            "list virtualized=true height=60 estimated-item-height=20\n{}",
            indent(&region, 2)
        );
    }
    s += &indent(&region, 6);
    if c.place == Place::After {
        s += &indent(&trap("divisor"), 6);
    }
    s+="\ncomponent Init\n  props\n    divisor: number\n  state value = range(1 / divisor).length\n  view\n    text `${value}`\n\ncomponent Owned\n  props\n    id: number\n    divisor: number\n  state count = 0\n  action bump\n    count = count + 1\n  view\n    column\n      text `${count}` testId=`owned-${id}`\n      for child in [0] key=child\n        button press=bump testId=`nested-${id}`\n          text `${count}`\n";
    if c.shape == Shape::Owned && c.place == Place::Inside {
        s += &indent(&trap("id == 2 ? divisor : 1"), 6);
    }
    s
}
fn expected(r: &Runner<NoData>, c: Case, bad: bool) {
    assert_eq!(text(r, "tick"), Some("0".into()));
    if c.trap.absorbed() && bad {
        let keys = r.kernel.find_by_test_id("bad");
        assert!(!keys.is_empty());
        let unset = keys
            .into_iter()
            .filter(|k| {
                let n = r.kernel.node_by_key(*k).unwrap();
                if c.trap == TrapKind::Property {
                    n.props.str(exact_kernel::PropId::Text).is_none()
                } else {
                    !n.style.mask.has(exact_kernel::StyleId::FontSize)
                }
            })
            .count();
        assert_eq!(unset, 1, "{c:?}: exactly the targeted row is unset");
    }
    if matches!(c.shape, Shape::MatchKeep | Shape::MatchSwap) {
        assert_eq!(text(r, "bound"), Some("new:0".into()));
    }
    if matches!(c.shape, Shape::If | Shape::Switch | Shape::Mount) {
        let present = c.edit != "unmount";
        assert_eq!(
            text(r, "arm").as_deref(),
            Some(if present { "present" } else { "absent" })
        );
    }
    if !kinds::regions(exact_plan::RegionKind::Each).contains(&c.shape) {
        return;
    }
    fn walk(k: &Kernel, view: ViewId, out: &mut Vec<(String, String, Option<f32>)>) {
        let n = k.node(view).unwrap();
        if let Some(id) = n.props.str(exact_kernel::PropId::TestId) {
            if id.starts_with("row-") || id.starts_with("owned-") {
                out.push((
                    id.into(),
                    n.props
                        .str(exact_kernel::PropId::Text)
                        .expect("row text")
                        .into(),
                    id.starts_with("row-").then_some(n.style.font_size),
                ));
            }
        }
        for child in n.children() {
            walk(k, child, out);
        }
    }
    let mut actual = Vec::new();
    for root in r.kernel.arena().roots() {
        walk(&r.kernel, r.kernel.arena().local_id(*root), &mut actual);
    }
    let owned = c.shape == Shape::Owned;
    let font = (!owned).then_some(if c.edit == "style" { 22.0 } else { 16.0 });
    let expected = rows(c)
        .1
        .into_iter()
        .map(|id| {
            (
                format!("{}-{id}", if owned { "owned" } else { "row" }),
                if owned {
                    "0".into()
                } else {
                    format!("{}{id}", if c.edit == "replace" { "new" } else { "old" })
                },
                font,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        actual, expected,
        "{c:?}: concrete row order, values and style"
    );
}
fn observe(c: Case, f: &mut BTreeSet<String>) {
    let case = format!("{:?}/{}/{:?}/{:?}", c.shape, c.edit, c.place, c.trap);
    let src = program(c);
    let plan = contract::compile(&src).unwrap_or_else(|e| panic!("{case}: {e}\n{src}"));
    let setup = || {
        let mut r = boot(&plan, false);
        r.set_row_reuse(c.shape == Shape::Reuse);
        measured_rows(&mut r);
        r
    };
    let mut r = setup();
    let mut reference = setup();
    reference.set_full_evaluation(true);
    let b = before(&r);
    let result = r.act("step", vec![Value::Bool(true)]);
    if c.trap.absorbed() {
        result.unwrap();
        let receipt = reference.act("step", vec![Value::Bool(true)]).unwrap();
        assert!(equivalent(&r, &reference), "{case}: absorbed full");
        expected(&r, c, true);
        assert_eq!(
            format!("{:?}", r.kernel.receipts().last()),
            format!("{:?}", Some(receipt))
        );
        // Repeating an absorbed trap must not produce a second unset diagnostic.
        let notes = r.journal().filter(|s| s.contains("; unset")).count();
        r.act("read", vec![]).unwrap();
        assert_eq!(notes, r.journal().filter(|s| s.contains("; unset")).count());
        r.act("step", vec![Value::Bool(false)]).unwrap();
        r.act("step", vec![Value::Bool(true)]).unwrap();
        assert!(
            r.journal().filter(|s| s.contains("; unset")).count() > notes,
            "repaired binding must report a new trap"
        );
        return;
    }
    assert!(
        format!("{:?}", result.unwrap_err()).contains("RangeCount"),
        "{case}: wrong trap"
    );
    refusal_observations(&r, &b, f, &format!("{case}/refusal1"));
    // No helper update: a second refusal must enter evaluation again.
    let retry = r.act("step", vec![Value::Bool(true)]);
    record(
        f,
        &case,
        "second_refusal_reaches_trap",
        retry
            .as_ref()
            .is_err_and(|e| format!("{e:?}").contains("RangeCount")),
    );
    refusal_observations(&r, &b, f, &format!("{case}/refusal2"));
    let next = r.act("read", vec![]);
    let control = reference.act("read", vec![]).unwrap();
    record(
        f,
        &case,
        "following_read",
        next.is_ok() && equivalent(&r, &reference) && text(&r, "tick") == Some("1".into()),
    );
    record(
        f,
        &case,
        "following_receipt",
        next.as_ref()
            .is_ok_and(|v| format!("{v:?}") == format!("{control:?}")),
    );
    // This accepted edit is independent of the refusal and has concrete assertions.
    let mut a = setup();
    let mut full = setup();
    full.set_full_evaluation(true);
    let ar = a.act("step", vec![Value::Bool(false)]).unwrap();
    let br = full.act("step", vec![Value::Bool(false)]).unwrap();
    assert!(equivalent(&a, &full), "{case}: control full");
    assert_eq!(format!("{ar:?}"), format!("{br:?}"));
    expected(&a, c, false);
    let accepted = before(&a);
    assert!(a.act("step", vec![Value::Bool(true)]).is_err());
    refusal_observations(&a, &accepted, f, &format!("{case}/accepted_then_refused"));
}
fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for shape in kinds::shapes() {
        let edits: &[_] = match shape {
            Shape::Index => &["grow", "shrink", "zero", "replace"],
            Shape::Duplicate => &["duplicate", "replace"],
            Shape::If | Shape::Switch | Shape::MatchKeep | Shape::MatchSwap => &["nothing"],
            Shape::Mount => &["mount", "unmount"],
            Shape::Value | Shape::Window | Shape::Reuse | Shape::Nested | Shape::Owned => {
                &["nothing", "insert", "remove", "reorder", "replace", "style"]
            }
        };
        for &edit in edits {
            for place in [Place::Before, Place::Inside, Place::After] {
                // A zero/shrunk list has no interior target; the later sibling supplies the refusal.
                if place == Place::Inside && matches!(edit, "zero" | "shrink") {
                    continue;
                }
                for trap in [
                    TrapKind::Subject,
                    TrapKind::Key,
                    TrapKind::Initializer,
                    TrapKind::Property,
                    TrapKind::Style,
                ] {
                    out.push(Case {
                        shape,
                        edit,
                        place,
                        trap,
                    });
                }
            }
        }
    }
    out
}
#[test]
fn generated_product() {
    let start = std::time::Instant::now();
    let mut failures = BTreeSet::new();
    let cases = cases();
    for &c in &cases {
        observe(c, &mut failures);
    }
    let mut counts = std::collections::BTreeMap::new();
    for f in &failures {
        *counts.entry(f.split_once('\t').unwrap().1).or_insert(0) += 1;
    }
    eprintln!(
        "product: {} cases in {:?}; failures: {counts:?}",
        cases.len(),
        start.elapsed()
    );
    qualify(failures, include_str!("awaited.tsv"));
}
#[test]
fn omitted_control_edit_is_refused() {
    let c = cases()
        .into_iter()
        .find(|c| c.shape == Shape::Value && c.edit == "remove")
        .unwrap();
    let assignment = format!("    rows = {}\n", items(&rows(c).1, false));
    let plan = contract::compile(&program(c).replace(&assignment, "")).unwrap();
    let mut r = boot(&plan, false);
    r.act("step", vec![Value::Bool(false)]).unwrap();
    let mut full = boot(&plan, true);
    full.act("step", vec![Value::Bool(false)]).unwrap();
    assert!(equivalent(&r, &full));
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| expected(&r, c, false))).is_err()
    );
}
