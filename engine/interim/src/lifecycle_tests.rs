use super::*;
use std::time::Instant;

#[test]
fn completion_admission_reads_activity_once_at_both_sizes() {
    // A delivery adds one flag read regardless of preceding lifecycle records. Gate
    // refusal adds one journal row and calls no underlying admission or clock code.
    for retained in [8, 64] {
        let plan = contract::compile(
            r#"
shape Answer
  enabled: bool
source read() as shape Answer
  url "https://fixture.example/answer"
component App
  resource answer = read() as shape Answer else empty()
  view
    text `${answer.enabled}`
"#,
        )
        .unwrap();
        let source = Interim::from_plan(
            &plan.encode(),
            7,
            Box::new(Monospace),
            DEFAULT_VIEWPORT,
            Links::required(&plan),
        )
        .unwrap();
        let mut selected = Lifecycle::select(source);
        selected.open("/").unwrap();
        let first = selected.take_revision().unwrap().unwrap().header;
        assert_eq!(
            selected.acknowledge(Acknowledgement::new(
                first.session,
                first.revision,
                first.generation
            )),
            Verdict::Accepted
        );
        let work = selected.take_work().pop().unwrap();
        for _ in 0..retained / 2 {
            selected.post_session_activity(SessionActivity::Suspended);
            selected.post_session_activity(SessionActivity::Running);
        }
        selected.post_session_activity(SessionActivity::Suspended);
        let reply = Reply::Response {
            status: 200,
            headers: vec![],
            body: br#"{"enabled":true}"#.to_vec(),
        };
        let check = |engine: &mut Lifecycle<Interim>, seed, expected| {
            let before = engine.flag_reads.get();
            let rows = engine.session_records().len();
            engine.read_flag_twice = seed;
            let start = Instant::now();
            let verdict = engine.deliver(&work.capability, reply.clone());
            let reads = engine.flag_reads.get() - before;
            println!(
                "{retained} retained activity records, {verdict:?}, {reads} flag reads, {:?}",
                start.elapsed()
            );
            assert_eq!(verdict, expected);
            assert_eq!(
                engine.session_records()[rows..].len(),
                usize::from(expected == Verdict::Suspended)
            );
            reads <= 1
        };
        assert!(check(&mut selected, false, Verdict::Suspended));
        assert!(!check(&mut selected, true, Verdict::Suspended));
        selected.post_session_activity(SessionActivity::Running);
        assert!(check(&mut selected, false, Verdict::Accepted));
    }
}

struct Monospace;
impl Platform for Monospace {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn each_posted_viewport_enters_layout_once_at_both_sizes() {
    fn fits(layouts: usize) -> Result<(), usize> {
        if layouts == 1 {
            Ok(())
        } else {
            Err(layouts)
        }
    }

    for retained in [8, 64] {
        let plan = contract::compile(&format!(
            r#"component App
  view
    column width="100%"
      for row in range({retained}) key=row
        text `${{row}}`
"#
        ))
        .unwrap();
        let interim = Interim::from_plan(
            &plan.encode(),
            7,
            Box::new(Monospace),
            DEFAULT_VIEWPORT,
            Links::required(&plan),
        )
        .unwrap();
        let mut engine = Lifecycle::select(interim);
        engine.open("/").unwrap();
        let first = engine.take_revision().unwrap().unwrap().header;
        assert_eq!(
            engine.acknowledge(Acknowledgement::new(
                first.session,
                first.revision,
                first.generation
            )),
            Verdict::Accepted
        );
        let viewport = Viewport {
            width: 236.,
            ..DEFAULT_VIEWPORT
        };
        for doubled in [false, true] {
            assert_eq!(
                engine.post_session_activity(SessionActivity::Suspended),
                Verdict::Accepted
            );
            engine.engine.take_scroll_work();
            assert_eq!(engine.post_viewport(viewport), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Suspended);
            assert_eq!(engine.engine.take_scroll_work()[0], 0);
            assert_eq!(
                engine.post_session_activity(SessionActivity::Running),
                Verdict::Accepted
            );
            let start = Instant::now();
            assert_eq!(engine.run(), Verdict::Accepted);
            if doubled {
                assert_eq!(
                    engine.engine.apply_posted_viewport(viewport),
                    Verdict::Accepted
                );
            }
            let layouts = engine.engine.take_scroll_work()[0];
            assert_eq!(engine.run(), Verdict::Idle);
            println!(
                "{retained} retained rows, doubled={doubled}, {layouts} layout entries, {:?}",
                start.elapsed()
            );
            assert_eq!(fits(layouts), if doubled { Err(2) } else { Ok(()) });
        }
    }
}
