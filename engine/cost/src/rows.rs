use super::*;
pub fn rows_plan() -> Vec<u8> {
    contract::compile(include_str!("rows.contract"))
        .unwrap()
        .encode()
}
pub fn rows_run<E: Engine>(mut e: E, n: usize, turn: usize) -> Sample {
    let body = bodies(n, false);
    let mut snapshot = Snapshot::default();
    e.open("/").unwrap();
    let c = work(&mut e, "GET", "/notes");
    accepted(e.deliver(&c, response(&body)));
    settle(&mut e, &mut snapshot);
    let mut sample = Sample::default();
    if turn == 1 {
        let node = find(&mut e, "row-1");
        sample.phase("press", || event(&mut e, Event::Press { node }));
    } else {
        press(&mut e, "refresh");
        let c = work(&mut e, "PATCH", "/refresh");
        accepted(e.deliver(&c, response(br#"{"id":1,"title":"Note 1"}"#)));
        let c = work(&mut e, "GET", "/notes");
        settle(&mut e, &mut snapshot);
        let body = if turn == 4 {
            serde_json::to_vec(
                &(1..=n)
                    .map(|id| json!({"id":id,"title":format!("Note {id}x")}))
                    .collect::<Vec<_>>(),
            )
            .unwrap()
        } else {
            bodies(n, turn == 3)
        };
        let reply = response(&body);
        sample.phase("list-reply", || accepted(e.deliver(&c, reply)));
    }
    present(&mut e, &mut snapshot, &mut sample);
    sample.texts = snapshot
        .tables()
        .sides
        .texts
        .values()
        .map(|(_, t)| t.clone())
        .collect();
    let expected = if turn == 1 {
        "Note 1 1"
    } else if turn >= 3 {
        "Note 1x 0"
    } else {
        "Note 1 0"
    };
    assert!(
        turn == 2 || sample.texts.iter().any(|t| t == expected),
        "{expected} missing"
    );
    assert_eq!(
        sample.changed,
        if turn == 2 {
            0
        } else if turn == 4 {
            n
        } else {
            1
        }
    );
    sample
}
