use super::*;

#[test]
fn streaming_chat_list_10k_rows_measures_one_dirty_row_with_zero_whole_invalidations() {
    const CHAT_DOC: &str = r#"type Msg = {
  id: number,
  body: string,
  has_widget: bool,
}
component App:
  state messages: Msg[] = []
  state stream_tail = ""
  action set_messages(m: Msg[]):
    messages = m
  action append_token(tok: string):
    stream_tail = tok
  view:
    list listStyle="none" virtualized=true scrollFollowEnd=true estimated-item-height=24 height=96 width=160 testId="chat":
      for m in messages key=m.id:
        view testId=`msg-${m.id}`:
          if m.has_widget:
            text stream_tail height=24
          else:
            text m.body height=24
"#;
    let p = Plan::decode(&contract::compile(CHAT_DOC).unwrap().encode()).unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(160 * 64, 96 * 64)).unwrap();
    let id = s.target("chat").unwrap();

    let msg = |i: i32, body: &str, has_widget: bool| {
        Value::record(vec![
            Value::Number(f64::from(i)),
            Value::str(body),
            Value::Bool(has_widget),
        ])
    };
    let n = 10_000i32;
    let mut rows: Vec<Value> = (0..n)
        .map(|i| msg(i, "earlier message", i == n - 1))
        .collect();
    s.action(ActionsId(0), &[Value::list(rows.clone())])
        .unwrap();
    let end = s.window_position(id).unwrap().1;
    settle(&mut s, id, end);

    let base_whole = s.list(id).unwrap().whole_invalidations;
    // Stream 10 tokens into the tail row via `stream_tail`: only 1 mounted row reads
    // `stream_tail`, so 0 whole-index invalidations happen and only 1 dirty row renders.
    for step in 1..=10 {
        let render_before = s.core().table_work().read().rows_rendered;
        s.action(ActionsId(1), &[Value::str(&format!("token {step}"))])
            .unwrap();
        let rendered = s.core().table_work().read().rows_rendered - render_before;
        if cfg!(debug_assertions) {
            assert_eq!(
                rendered, 1,
                "streaming token {step} rendered {rendered} rows"
            );
        }
        assert_eq!(
            s.list(id).unwrap().whole_invalidations,
            base_whole,
            "streaming token {step} must not invalidate the entire 10k SizeIndex"
        );
        let at = s.window_position(id).unwrap().0;
        let _ = s.report_window(id, at).unwrap();
        assert_eq!(s.list(id).unwrap().whole_invalidations, base_whole);
    }

    // Appending a new chat message also preserves all 10,000 surviving measured heights
    // with 0 whole-index invalidations and follows the end automatically.
    let before_max = s.window_position(id).unwrap().1;
    rows.push(msg(n, "brand new reply", false));
    s.action(ActionsId(0), &[Value::list(rows)]).unwrap();
    assert_eq!(
        s.list(id).unwrap().whole_invalidations,
        base_whole,
        "appending a chat row must not trigger whole-index invalidation"
    );
    let (after_offset, after_max) = s.window_position(id).unwrap();
    assert!(after_max > before_max, "extent grew on append");
    assert!(
        (after_offset - after_max).abs() <= 1.0,
        "scrollFollowEnd keeps offset ({after_offset}) pinned to end ({after_max})"
    );
}

#[test]
fn changing_the_active_row_only_renders_the_two_changed_backgrounds() {
    let src = r#"component App:
  state items: number[] = []
  state cursor = 0
  state checked: number[] = []
  derive active = match items.at(cursor) { case some(item) => item, case none => -1 }
  action load(data: number[]):
    items = data
  action select(i: number):
    cursor = i
  action check(data: number[]):
    checked = data
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=240 width=160 testId="list":
      for i in items key=i:
        row height=24 background-color=(i == active ? "red" : checked.includes(i) && i > 1 ? "blue" : "white"):
          text (checked.includes(i) ? "yes" : "no") testId=`mark-${i}`
"#;
    let p = contract::compile(src).unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(160 * 64, 240 * 64)).unwrap();
    s.action(ActionsId(0), &[numbers(0..200)]).unwrap();
    let id = s.target("list").unwrap();
    settle(&mut s, id, 0.);
    let mounted = rows(&s, id);
    assert!(mounted.len() > 5);
    let select = |s: &mut Session, cursor: i32, count| {
        let before = s.core().table_work().read().rows_rendered;
        s.action(ActionsId(1), &[Value::Number(f64::from(cursor))])
            .unwrap();
        if cfg!(debug_assertions) {
            assert_eq!(s.core().table_work().read().rows_rendered - before, count);
        }
        settle(s, id, 0.);
        assert_eq!(rows(s, id), mounted);
    };
    for i in [1, 4, 0] {
        select(&mut s, i, 2);
    }
    select(&mut s, 180, 1);
    select(&mut s, 181, 0);
    select(&mut s, 0, 1);
    s.action(ActionsId(2), &[numbers(0..2)]).unwrap();
    for i in 0..3 {
        let mark = s.target(&format!("mark-{i}")).unwrap();
        assert_eq!(
            s.reader().get(mark).unwrap().text,
            if i < 2 { "yes" } else { "no" }
        );
    }
    select(&mut s, 1, 2);
}

#[test]
fn same_height_on_a_new_branch_subscribes_to_its_inputs() {
    let src = r#"component App:
  state values: number[] = []
  state second = false
  state firstHeight = 24
  state secondHeight = 24
  action load(data: number[]):
    values = data
  action switchBranch:
    second = !second
  action grow:
    secondHeight = 36
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=240 width=160 testId="list":
      for i in values key=i:
        view height=(second ? secondHeight : firstHeight) testId=`row-${i}`
"#;
    let p = contract::compile(src).unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(160 * 64, 240 * 64)).unwrap();
    s.action(ActionsId(0), &[numbers(0..50)]).unwrap();
    let id = s.target("list").unwrap();
    settle(&mut s, id, 0.);
    let row = s.target("row-0").unwrap();
    for (action, expected) in [(1, 24.), (2, 36.), (1, 24.)] {
        s.action(ActionsId(action), &[]).unwrap();
        settle(&mut s, id, 0.);
        assert_eq!(s.reader().get(row).unwrap().frame()[3], expected);
    }
}
