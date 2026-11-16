//! Correctness runs independently of instruction measurement.
#[allow(dead_code)]
#[path = "receipt_reference.rs"]
pub(crate) mod reference;
use exact_kernel::{Kernel, Offer};
use exact_runner::{Outcome, Response, Runner};
use exact_scene::{Acknowledgement, Facts, Producer};

struct Subject {
    runner: Runner<()>,
    actual: Producer,
    expected: reference::Producer,
    turns: usize,
    visits: Vec<(u64, String)>,
}
impl Subject {
    fn check(&mut self) {
        if let Some(change) = self.runner.take_router_change() { self.visits = change.visits; }
        for root in self.runner.roots() {
            self.runner.kernel_mut().compute_layout(root, Offer::definite(390., 844.)).unwrap();
        }
        let facts = Facts {
            visits: &self.visits,
            ..Facts::default()
        };
        for _ in 0..2 {
            let a = self.actual.publish(self.runner.kernel(), &facts).unwrap();
            let b = self.expected.publish(self.runner.kernel(), &facts).unwrap();
            assert_eq!(serde_json::to_vec(&a).unwrap(), serde_json::to_vec(&b).unwrap(), "turn {}", self.turns);
            if let Some(r) = a {
                let ack = Acknowledgement::new(1, r.header.revision, 1);
                self.actual.acknowledge(&ack).unwrap();
                self.expected.acknowledge(&ack).unwrap();
            }
            self.turns += 1;
        }
    }
    fn press(&mut self, id: &str) {
        let key = self.runner.kernel().find_first_by_test_id(id).unwrap();
        let id = self.runner.kernel().node_by_key(key).unwrap().id;
        self.runner.dispatch(id, exact_runner::runner::Event::Press).unwrap();
        self.check();
    }
    fn back(&mut self) {
        let visit = self.visits.last().unwrap().0;
        assert!(self.runner.host_back(visit).unwrap().is_some());
        self.check();
    }
    fn reply(&mut self, body: &[u8]) {
        let requests = self.runner.take_requests();
        assert_eq!(requests.len(), 1);
        self.runner.fulfill(requests[0].ticket, Outcome::Response(Response {
            status: 200, headers: vec![], body: body.to_vec(),
        })).unwrap();
        self.check();
    }
}
#[test]
fn every_cost_subject_turn_compares_both_producers_and_empty_attempts() {
    let mut attempts = 0;
    for rows in [false, true] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/app.contract");
        let base = if rows { include_str!("../../../cost/src/rows.contract").to_string() }
            else { std::fs::read_to_string(&path).unwrap().replace("color=\"note.ink\"", "color=\"black\"") };
        // The same refused-action subject used by the cost laws.
        let base = base.replacen("  view\n", "  state divisor = 1\n  derive checked = 1 / divisor\n  action refuse\n    divisor = 0\n  view\n", 1);
        let marker = if rows { "      for item in list" } else { "      for e in stack" };
        let source = base.replacen(marker, &format!("      button press=refuse testId=\"refuse\"\n        text `${{checked}}`\n{marker}"), 1);
        let plan = contract::compile(&source).unwrap();
        for n in [10, 100, 1000, 10000] {
            let mut s = Subject {
                runner: Runner::boot(plan.clone(), (), Kernel::with_monospace(), Default::default(), "/").unwrap(),
                actual: Producer::new(1, 1).unwrap(), expected: reference::Producer::new(1, 1).unwrap(), turns: 0, visits: vec![],
            };
            s.check();
            let body = |change: usize| serde_json::to_vec(&(1..=n).map(|id|
                serde_json::json!({"id":id,"title":format!("Note {id}{}", if change == 2 || (change == 1 && id == 1) { "x" } else { "" })})
            ).collect::<Vec<_>>()).unwrap();
            s.reply(&body(0));
            if rows {
                s.press("row-1");
                for change in [0, 1, 2] {
                    s.press("refresh");
                    s.reply(br#"{"id":1,"title":"Note 1"}"#);
                    s.reply(&body(change));
                }
            } else {
                s.press("row-1");
                s.reply(br#"{"id":1,"title":"Note 1"}"#);
                s.runner.act("edit", vec![exact_plan::Value::str("Note 1x")]).unwrap();
                s.check();
                s.press("save");
                s.reply(br#"{"id":1,"title":"Note 1x"}"#);
                s.reply(&body(1));
                s.back();
                // Equal and one-row refresh replies have independent publication attempts.
                for change in [1, 0] {
                    s.press("row-1");
                    s.reply(br#"{"id":1,"title":"Note 1"}"#);
                    s.press("save");
                    s.reply(br#"{"id":1,"title":"Note 1"}"#);
                    s.reply(&body(change));
                    s.back();
                }
            }
            assert!(s.runner.act("refuse", vec![]).is_err());
            s.check();
            attempts += s.turns;
        }
    }
    println!("cost subjects: {attempts} publication attempts");
}
