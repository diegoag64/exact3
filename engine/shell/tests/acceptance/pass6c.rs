//! Unimplemented reconciliation boundaries, checked through the awaited product.
use super::{pass6a::Case, *};
use exact_explore_runner::differential::Snapshot;

pub(super) fn findings(cases: &mut Vec<Case>) {
    let mut c = Case::new("refresh/assign-last-writer".into());
    let mut p = c.pair(
        r#"source read(id: number) as shape number
  url "https://example.test/read/{id}"
component App
  resource rows = read(9) as shape number
  mutation q0 as shape number refreshes rows
  mutation q1 as shape number refreshes rows
  action start
    send q0 = read(0)
    send q1 = read(1)
  action cancel
    q1 = some(7)
  view
    text `${rows}:${pending(q0)}:${pending(q1)}`
"#,
    );
    p.act("start", &mut c.report);
    p.reply(1, 500, "failed", &mut c.report);
    p.act("cancel", &mut c.report);
    cases.push(c);

    for (refresh, recover, closed) in [
        (false, false, false),
        (true, false, false),
        (true, true, false),
        (true, false, true),
    ] {
        let source = format!(
            r#"source read(id: number) as shape number
  url "https://example.test/read/{{id}}"
component App
  state armed = false
  resource rows = read(9) as shape number
{}  mutation q as shape number queue{}
  derive guard = armed and not pending(q){} ? 1 / 0 : 1
  action start
    send q = read(0)
  action wait
    send q = unbound()
  action arm
    armed = true
  action repair
    armed = false
  view
    text `${{guard}}:${{pending(q)}}:${{failed(rows)}}`
"#,
            if closed {
                "  resource hidden = read(8) when false as shape number\n"
            } else {
                ""
            },
            if closed {
                " refreshes rows, hidden"
            } else if refresh {
                " refreshes rows"
            } else {
                ""
            },
            if recover { " and not failed(rows)" } else { "" }
        );
        let mut c = Case::new(format!(
            "refused-drop/refresh={refresh}/recover={recover}/closed={closed}"
        ));
        let mut p = c.pair(&source);
        p.act("start", &mut c.report);
        p.act("wait", &mut c.report);
        p.reply(1, 200, "1", &mut c.report);
        p.act("arm", &mut c.report);
        let from = p.shell.0.turns.len();
        p.land(&mut c.report);
        assert_eq!(
            p.shell.0.turns.last().unwrap().verdict,
            if recover {
                Verdict::Accepted
            } else {
                Verdict::CommitRefused
            }
        );
        if closed {
            let i = p
                .plan
                .resources
                .iter()
                .position(|r| p.plan.str(r.name) == "hidden")
                .unwrap();
            c.report.compare(
                &Snapshot::from([(
                    "closed-failure-projection".into(),
                    p.shell.0.observation_state().resources[i]
                        .failed
                        .is_some()
                        .to_string(),
                )]),
                &Snapshot::from([(
                    "closed-failure-projection".into(),
                    p.shell.0.state.resources[i].failed.is_some().to_string(),
                )]),
                &c.name,
                &[],
            );
        }
        let projection = p.shell.0.observation_state();
        c.report.compare(
            &Snapshot::from([(
                "settled-drop".into(),
                format!("{:?}", (projection.waiting, projection.pending_mutations)),
            )]),
            &Snapshot::from([(
                "settled-drop".into(),
                format!("{:?}", p.runner.queue_observation()),
            )]),
            &c.name,
            &[],
        );
        let turns = &p.shell.0.turns[from..];
        // Effects observed at the door must be in an accepted turn's record.
        let recorded = turns
            .iter()
            .flat_map(|t| &t.cancelled)
            .copied()
            .collect::<Vec<_>>();
        let escaped = &p.last_cancelled;
        c.report.compare(
            &Snapshot::from([("cancellation-record".into(), format!("{escaped:?}"))]),
            &Snapshot::from([("cancellation-record".into(), format!("{recorded:?}"))]),
            &c.name,
            &[],
        );
        if turns.iter().all(|t| t.verdict != Verdict::Accepted) {
            c.report.compare(
                &Snapshot::from([("refused-cancellations".into(), format!("{escaped:?}"))]),
                &Snapshot::from([("refused-cancellations".into(), "[]".into())]),
                &c.name,
                &[],
            );
        }
        p.act("repair", &mut c.report);
        cases.push(c);
    }
}
