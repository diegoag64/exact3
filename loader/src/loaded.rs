use super::*;
use exact_engine_api::*;

/// The slice drives the same loader and fault transport as a host.
pub struct Loaded<E: Engine> {
    pub engine: E,
    pub loader: Loader<E::Capability>,
    pub faults: faults::Faults,
    now: Time,
    refused: Vec<(u64, Turn)>,
    #[cfg(test)]
    history_materialized: usize,
}
impl<E: Engine> Loaded<E> {
    pub fn new(engine: E, faults: faults::Faults, body_ceiling: usize) -> Self {
        Self {
            engine,
            faults,
            loader: Loader::new(body_ceiling),
            now: 0,
            refused: vec![],
            #[cfg(test)]
            history_materialized: 0,
        }
    }
    fn pump(&mut self) -> Vec<(Exchange, Verdict)> {
        self.faults.clock(self.now);
        self.loader
            .pump(&mut self.engine, &mut self.faults, self.now)
    }
    pub fn settle(&mut self, now: Time) -> faults::Settled {
        self.now = now;
        loop {
            self.pump();
            let settled = self.faults.settle(now);
            if settled.completed.is_empty() {
                return settled;
            }
            for (x, reply) in settled.completed {
                self.loader.complete(&x, reply, now);
            }
        }
    }
}
impl<E: Engine> Engine for Loaded<E> {
    type Capability = Exchange;
    fn info(c: &Exchange) -> CapabilityInfo {
        c.info()
    }
    fn post(&mut self, event: Event) -> Verdict {
        self.engine.post(event)
    }
    fn run(&mut self) -> Verdict {
        self.engine.run()
    }
    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        self.engine.sync(question)
    }
    fn resize(&mut self, viewport: Viewport) -> Verdict {
        self.engine.resize(viewport)
    }
    fn refuse(&mut self, shown: exact_engine_api::Acknowledgement) -> Verdict {
        self.engine.refuse(shown)
    }
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
        self.engine.acknowledge(shown)
    }
    fn deliver(&mut self, exchange: &Exchange, reply: Reply) -> Verdict {
        self.pump();
        let queued = self.loader.complete(exchange, reply, self.now);
        if queued != Verdict::Queued {
            let at = self.engine.turns(0).len() as u64;
            #[cfg(test)]
            {
                self.history_materialized += at as usize;
            }
            let turn = Turn {
                index: at + self.refused.len() as u64,
                cause: Cause::Deliver(exchange.info().ticket),
                writes: vec![],
                reads: vec![],
                verdict: queued,
                released: vec![],
                cancelled: vec![],
                url: self.engine.url(),
            };
            self.refused.push((at, turn));
            return queued;
        }
        self.faults.forget(exchange);
        self.pump()
            .into_iter()
            .find(|(x, _)| x.same(exchange))
            .map_or(Verdict::Ended, |(_, v)| v)
    }
    fn take_work(&mut self) -> Vec<Work<Exchange>> {
        self.pump();
        self.faults.take_started()
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        self.pump();
        self.faults
            .take_aborted()
            .iter()
            .map(|e| e.info().ticket)
            .collect()
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        self.engine.take_revision()
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        self.engine.open(url)
    }
    fn url(&self) -> String {
        self.engine.url()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        // A loader refusal is a real boundary observation with no engine call.
        let mut turns = self.engine.turns(0);
        for turn in &mut turns {
            turn.index += self
                .refused
                .iter()
                .filter(|(at, _)| *at <= turn.index)
                .count() as u64;
        }
        turns.extend(self.refused.iter().map(|(_, turn)| turn.clone()));
        turns.sort_by_key(|turn| turn.index);
        turns
            .into_iter()
            .filter(|turn| turn.index >= from)
            .collect()
    }
}

#[cfg(test)]
#[test]
#[ignore = "awaits a turn-count query from the engine"]
fn a_refused_completion_does_not_materialize_history() {
    use exact_engine_interim::{Interim, Links, DEFAULT_VIEWPORT};
    use std::time::Instant;

    struct Measure;
    impl Platform for Measure {
        fn measure(&self, _: &str, _: f32, _: f32) -> Metrics {
            Metrics {
                width: 10.0,
                height: 10.0,
                baseline: 8.0,
            }
        }
    }
    let plan = contract::compile(
        "shape Item\n  value: string\nsource read() as shape Item\n  url \"https://items.example/item\"\ncomponent App\n  resource item = read() as shape Item else empty()\n  state counter = 0\n  action increment\n    counter = counter + 1\n  view\n    column\n      text item.value\n      button press=increment testId=\"turn\"\n        text `${counter}`\n",
    )
    .unwrap()
    .encode();
    let reply = || Reply::Response {
        status: 200,
        headers: vec![],
        body: br#"{"value":"done"}"#.to_vec(),
    };
    let mut copies = Vec::new();
    for retained in [8, 64, 512] {
        let engine =
            Interim::from_plan(&plan, 1, Box::new(Measure), DEFAULT_VIEWPORT, Links::ALL).unwrap();
        let mut loaded = Loaded::new(engine, faults::Faults::default(), 1024);
        loaded.open("/").unwrap();
        let work = loaded
            .take_work()
            .pop()
            .expect("opening issues the request");
        assert_eq!(loaded.deliver(&work.capability, reply()), Verdict::Accepted);
        let Ok(Answered::Node(Some(node))) = loaded.sync(Question::Find {
            test_id: "turn".into(),
        }) else {
            panic!("the turn control is shown");
        };
        for _ in loaded.engine.turns(0).len()..retained {
            assert_eq!(loaded.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(loaded.run(), Verdict::Accepted);
        }
        assert_eq!(
            loaded.history_materialized, 0,
            "the accepted completion materializes no history"
        );
        assert_eq!(loaded.engine.turns(0).len(), retained);
        let start = Instant::now();
        assert_eq!(loaded.deliver(&work.capability, reply()), Verdict::Consumed);
        let materialized = loaded.history_materialized;
        let elapsed = start.elapsed();
        let turns = loaded.turns(retained as u64);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].index, retained as u64);
        assert_eq!(turns[0].verdict, Verdict::Consumed);
        println!(
            "{retained} retained turns | {} materialized | {} µs",
            materialized,
            elapsed.as_micros()
        );
        copies.push(materialized);
    }
    assert_eq!(copies, [0; 3], "a refusal needs only the turn count");
}
