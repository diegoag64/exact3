use super::exact_runner::{
    Answer, CollectionFeedback, DataError, DataSource, Event, RowMeasurement, Runner, RunnerError,
    Store,
};
use exact_kernel::{CommitReceipt, Kernel, PropId};
use exact_plan::Value;

pub(super) struct RowData;

impl DataSource for RowData {
    fn grants(&self) -> &str {
        "secret.keep token\n"
    }

    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        match source {
            "readToken" => Ok(Answer::Now(Value::str(store.get("token").unwrap_or("old")))),
            _ => self.query(source, args).map(Answer::Now),
        }
    }
}

pub(super) fn scene<D: DataSource>(r: &Runner<D>) -> Result<Vec<u8>, String> {
    let _roles = r.bind_roles();
    r.kernel().export(None).map_err(|e| format!("{e:?}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowEdit {
    Local,
    Root,
    Count,
    Store,
    Route,
    Clock,
    Call,
    Match,
    TwoOwners,
    Unbound,
    Refusal,
    Nested,
}

fn row_program(edit: RowEdit, n: usize, amount: usize) -> String {
    use RowEdit::*;
    let route = if edit == Route {
        "routes nav\n  home \"/\"\n    detail \"/detail\"\n"
    } else {
        ""
    };
    let function = if edit == Call {
        "fn twice(value: number): number = value * 2\n"
    } else {
        ""
    };
    let (state, assign, input) = match edit {
        Root => ("  state outer = 0\n", "outer = outer + 1", "outer"),
        Count => (
            "  derive total = rows.length\n",
            "rows = range(rows.length + 1)",
            "total",
        ),
        Store => (
            "  resource kept = readToken() as shape string\n",
            "unused = unused + 1",
            "kept",
        ),
        Route => ("", "nav = go(nav, \"/detail\")", "top(nav).url"),
        Clock => ("", "unused = unused + 1", "performanceNow()"),
        _ => ("", "unused = unused + 1", "0"),
    };
    let ty = if matches!(edit, Store | Route) {
        "string"
    } else {
        "number"
    };
    let action = if matches!(edit, Root | Count | Route | TwoOwners) {
        "    bump()\n"
    } else {
        ""
    };
    let move_rows = if edit == Nested {
        format!("  action moveRows\n    rows = range({n}).map(i => {n} - 1 - i)\n")
    } else {
        String::new()
    };
    let collection = if matches!(edit, TwoOwners | Nested) {
        "      list virtualized=true height=40 estimated-item-height=24 testId=`list-${group}-${item}`\n        for entry in range(32) key=entry\n          text `${entry}:${value}`\n"
    } else {
        ""
    };
    let display = match edit {
        Call => "      text `${twice(value)}:${input}` testId=`value-${group}-${item}`\n",
        Match => "      match some(value)\n        case some(bound)\n          text `${bound}:${input}` testId=`value-${group}-${item}`\n        case none\n          text \"absent\"\n",
        _ => "      text `${value}:${input}` testId=`value-${group}-${item}`\n",
    };
    let rows =
        "for item in rows key=item\n  Counter(group=group, item=item, input=input, bump=bump)\n";
    let (mount, groups) = if matches!(edit, Nested | TwoOwners) {
        let fixture = format!(
            "
component Group
  props
    group: number
    rows: number[]
    input: {ty}
  state outerValue = 0
  action bump
    outerValue = outerValue + 1
  view
    column
      text `${{outerValue}}` testId=`outer-${{group}}`
{}",
            rows.lines()
                .map(|line| format!("      {line}\n"))
                .collect::<String>()
        );
        (
            format!("      for group in [0, 1] key=group\n        Group(group=group, rows=rows, input={input})\n"),
            fixture,
        )
    } else {
        (
            format!("      for item in rows key=item\n        Counter(group=0, item=item, input={input}, bump=bump)\n"),
            String::new(),
        )
    };
    format!(
        "{route}{function}component App
  state rows = range({n})
  state unused = 0
{state}{move_rows}  action bump
    {assign}
  view
    column
{mount}{groups}
component Counter
  props
    group: number
    item: number
    input: {ty}
    bump: action
  state value = 0
  state guard = 1
  action increment
    value = value + {amount}
{action}  action refuse
    value = value + {amount}
    guard = 0
  view
    column
      button press=increment testId=`press-${{group}}-${{item}}`
        text \"Increment\"
      button press=refuse testId=`refuse-${{group}}-${{item}}`
        text \"Refuse\"
{display}{collection}      for probe in range(1 / guard) key=probe
        text \"Kept\"
"
    )
}

fn row_press(r: &mut Runner<RowData>, id: &str) -> Result<CommitReceipt, RunnerError> {
    let key = r.kernel().find_first_by_test_id(id).unwrap();
    let view = r.kernel().node_by_key(key).unwrap().id;
    r.dispatch(view, Event::Press)
}

fn text(r: &Runner<RowData>, id: &str) -> String {
    let key = r.kernel().find_first_by_test_id(id).unwrap();
    r.kernel()
        .node_by_key(key)
        .unwrap()
        .props
        .str(PropId::Text)
        .unwrap()
        .into()
}

fn report(r: &Runner<RowData>, id: &str) -> CollectionFeedback {
    let key = r.kernel().find_first_by_test_id(id).unwrap();
    let view = r.kernel().node_by_key(key).unwrap().id;
    let list = r.collection(view).unwrap();
    assert!(!list.rows.is_empty() && list.rows.len() < list.count);
    CollectionFeedback {
        view,
        revision: list.revision,
        scroll_sequence: list.scroll_sequence + 1,
        offset: 72.0,
        port_main: 40.0,
        port_cross: 320.0,
        cross: 320.0,
        padding: [0.0; 2],
        focus_view: None,
        interaction_view: None,
        measurements: list
            .rows
            .iter()
            .map(|row| RowMeasurement {
                view: row.view,
                epoch: row.epoch,
                size: 24.0,
            })
            .collect(),
    }
}

fn pending_report(r: &mut Runner<RowData>, id: &str) -> CollectionFeedback {
    let feedback = report(r, id);
    r.collection_feedback(feedback).unwrap();
    report(r, id)
}

pub(super) fn row_case(
    edit: RowEdit,
    size: usize,
    position: usize,
    amount: usize,
    setup: impl FnOnce(&mut Runner<RowData>),
) -> Result<(), &'static str> {
    use RowEdit::*;
    let src = row_program(edit, size, amount);
    let plan = contract::compile(&src).unwrap_or_else(|e| panic!("{edit:?}: {e}\n{src}"));
    let boot = |full| {
        let mut r = Runner::boot(
            plan.clone(),
            RowData,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        r.set_full_evaluation(full);
        r
    };
    let mut selected = boot(false);
    let mut full = boot(true);
    let group = usize::from(matches!(edit, Nested | TwoOwners) && position != 0);
    let target = format!("press-{group}-{position}");
    let sibling = (position + 1) % size;
    setup(&mut selected);
    for r in [&mut selected, &mut full] {
        let pending = matches!(edit, TwoOwners | Nested).then(|| {
            (
                pending_report(r, &format!("list-{group}-{position}")),
                pending_report(r, &format!("list-{group}-{sibling}")),
            )
        });
        let initial = r.kernel().export(None).unwrap();
        match edit {
            Refusal => {
                let err = row_press(r, &format!("refuse-{group}-{sibling}")).unwrap_err();
                assert!(format!("{err:?}").contains("RangeCount"), "{err:?}");
                assert_eq!(r.kernel().export(None).unwrap(), initial);
            }
            Unbound => {
                // Use the plan's own handler, but call it from the root
                // without the row frame the VM requires to resolve a slot.
                let plan = r.plan();
                let action = plan
                    .actions
                    .iter()
                    .find(|a| plan.str(a.name).starts_with("increment"))
                    .unwrap();
                let name = plan.str(action.name).to_owned();
                let args = vec![Value::Number(0.0); action.params.len as usize];
                let err = r.act(&name, args).unwrap_err();
                assert!(format!("{err:?}").contains("BadScope"), "{err:?}");
                assert_eq!(r.kernel().export(None).unwrap(), initial);
            }
            Clock => {
                r.advance(20.0).unwrap();
            }
            Store => {
                r.store_changed(vec![("token".into(), b"new".to_vec())])
                    .unwrap()
                    .unwrap();
            }
            _ => {}
        }
        row_press(r, &target).unwrap();
        if edit == Nested {
            r.act("moveRows", vec![]).unwrap();
            assert_eq!(
                text(r, &format!("value-{group}-{position}")),
                format!("{amount}:0")
            );
            row_press(r, &target).unwrap();
        }
        if let Some((changed, untouched)) = pending {
            let (view, sequence) = (changed.view, changed.scroll_sequence);
            r.collection_feedback(changed).unwrap();
            if r.collection(view).unwrap().scroll_sequence == sequence {
                return Err("written collection accepted its stale measurement");
            }
            let (view, sequence) = (untouched.view, untouched.scroll_sequence);
            r.collection_feedback(untouched).unwrap();
            if r.collection(view).unwrap().scroll_sequence != sequence {
                return Err("untouched collection refused its captured measurement");
            }
        }
    }
    if selected.collections() != full.collections() {
        return Err("published collections differ");
    }
    if scene(&selected).unwrap() != scene(&full).unwrap() {
        return Err("published scene differs");
    }
    let input = match edit {
        Root => "1".into(),
        Count => (size + 1).to_string(),
        Store => "new".into(),
        Route => "/detail".into(),
        Clock => "20".into(),
        _ => "0".into(),
    };
    assert_eq!(
        text(&selected, &format!("value-{group}-{position}")),
        format!(
            "{}:{input}",
            amount * if matches!(edit, Call | Nested) { 2 } else { 1 }
        ),
    );
    assert_eq!(
        text(&selected, &format!("value-{group}-{sibling}")),
        format!("0:{input}")
    );
    if edit == TwoOwners {
        assert_eq!(text(&selected, &format!("outer-{group}")), "1");
        assert_eq!(text(&selected, &format!("outer-{}", 1 - group)), "0");
    }
    if edit == Local && selected.last_instance_work().rows_scanned != 2 {
        return Err("retained visits exceed one");
    }
    Ok(())
}
