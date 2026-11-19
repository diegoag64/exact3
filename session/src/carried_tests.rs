use super::*;
use std::cell::Cell;

fn call(ticket: Ticket) -> Call<CapabilityInfo> {
    let capability = serde_json::from_value(serde_json::json!({
        "session": 1, "generation": 1, "owner": 0, "ticket": ticket, "kind": "OneShot"
    }))
    .unwrap();
    Call {
        capability,
        target: "message".into(),
        source: format!("source{ticket}"),
        args: vec![],
    }
}

fn shell(script: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]);
    command
}

#[test]
fn a_cancelled_answer_is_discarded_on_the_live_pipe() {
    let mut channel = CarrierChannel::new(Box::new(|| {
        shell(
            r#"read -r a; read -r b
printf '%s\n' 'exact-carrier {"key":1,"reply":{"Called":{"Ok":[1]}}}' \
              'exact-carrier {"key":2,"reply":{"Called":{"Ok":[2]}}}'"#,
        )
    }));
    assert!(channel.ask(call(1)).is_empty());
    channel.cancel(1);
    let next = call(2);
    let capability = next.capability.clone();
    assert!(channel.ask(next).is_empty());
    assert_eq!(
        channel.receive(Duration::from_secs(5)),
        [(capability, Reply::Called(Ok(vec![2])))]
    );
    assert!(!channel.is_pending());
}

#[test]
fn process_loss_fails_only_pending_calls_and_the_next_ask_restarts() {
    let started = Cell::new(false);
    let mut channel = CarrierChannel::new(Box::new(move || {
        if started.replace(true) {
            shell(
                r#"read -r a; printf '%s\n' 'exact-carrier {"key":2,"reply":{"Called":{"Ok":[2]}}}'"#,
            )
        } else {
            shell("read -r a; exit 17")
        }
    }));
    let first = call(1);
    let capability = first.capability.clone();
    assert!(channel.ask(first).is_empty());
    let replies = channel.receive(Duration::from_secs(5));
    assert!(
        matches!(replies.as_slice(), [(info, Reply::Called(Err(why)))]
        if info == &capability && why.message.starts_with("source1: the carrier ended")
        && why.kind == CallFailureKind::Unavailable)
    );
    assert!(!channel.is_pending());
    let second = call(2);
    let capability = second.capability.clone();
    assert!(channel.ask(second).is_empty());
    assert_eq!(
        channel.receive(Duration::from_secs(5)),
        [(capability, Reply::Called(Ok(vec![2])))]
    );
}

#[derive(Default, Debug)]
pub(super) struct Work {
    seed_scan: bool,
    keys: usize,
    visits: usize,
    writes: usize,
    starts: usize,
}

impl Work {
    pub fn lookup<C>(&mut self, sent: &BTreeMap<Ticket, C>) {
        self.keys += 1;
        if self.seed_scan {
            for entry in sent.values() {
                std::hint::black_box(entry);
                self.visits += 1;
            }
        }
    }
    pub fn change_and_send(&mut self) {
        self.keys += 1;
        self.writes += 1;
    }
    pub fn remove(&mut self) {
        self.keys += 1;
    }
    pub fn start(&mut self) {
        self.starts += 1;
    }
    pub fn visit(&mut self, entries: usize) {
        self.visits += entries;
    }
}

fn cost(pending: usize, seed_scan: bool) -> Result<(), String> {
    let script = format!(
        "left={}; until [ \"$left\" -eq 0 ]; do read -r line || exit 1; left=$((left-1)); done; exit 17",
        pending + 1
    );
    #[cfg(debug_assertions)]
    let started = CarrierStarts::counting();
    #[cfg(not(debug_assertions))]
    let started = CarrierStarts::default();
    let mut channel =
        CarrierChannel::with_starts(Box::new(move || shell(&script)), started.clone());
    channel.carried.work.seed_scan = seed_scan;
    let start = Instant::now();
    for ticket in 1..=pending as u64 {
        assert!(channel.ask(call(ticket)).is_empty());
    }
    let work = &mut channel.carried.work;
    let first_starts = work.starts;
    #[cfg(debug_assertions)]
    assert_eq!(started.count(), 1);
    *work = Work {
        seed_scan,
        ..Work::default()
    };
    channel.cancel(1);
    let ask = pending as u64 + 1;
    assert!(channel.ask(call(ask)).is_empty());
    let settled = channel.receive(Duration::from_secs(5));
    assert_eq!(settled.len(), pending);
    assert!(settled
        .iter()
        .enumerate()
        .all(|(i, (info, reply))| info.ticket == (i + 2) as u64
            && matches!(reply, Reply::Called(Err(_)))));
    let work = &channel.carried.work;
    eprintln!(
        "{pending} retained calls: {work:?}, elapsed {:?}",
        start.elapsed()
    );
    #[cfg(debug_assertions)]
    assert_eq!(started.count(), 1);
    if (
        first_starts,
        work.starts,
        work.keys,
        work.writes,
        work.visits,
    ) != (1, 0, 3, 1, pending)
    {
        return Err(format!(
            "one cancellation, one ask and one loss at {pending}: {work:?}"
        ));
    }
    Ok(())
}

#[test]
fn carried_work_visits_only_the_touched_keys_and_fails_each_pending_call_once() {
    for pending in [2, 16, 128] {
        cost(pending, false).unwrap();
        assert!(cost(pending, true)
            .unwrap_err()
            .contains("one cancellation, one ask and one loss"));
    }
}

#[test]
fn a_broken_input_keeps_the_answer_already_written() {
    let mut channel = CarrierChannel::new(Box::new(|| {
        shell(
            r#"read -r a
printf '%s\n' 'exact-carrier {"key":1,"reply":{"Called":{"Ok":[1]}}}'
exit 17"#,
        )
    }));
    let first = call(1);
    let first_info = first.capability.clone();
    assert!(channel.ask(first).is_empty());
    // Let the reader observe the exit before the actor applies either notice.
    let answer = channel.inbox.recv_timeout(Duration::from_secs(2)).unwrap();
    let end = channel.inbox.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(matches!(end.1, Heard::Ended(_)));

    let second = call(2);
    let second_info = second.capability.clone();
    assert!(
        channel.ask(second).is_empty(),
        "the write discarded a queued answer"
    );
    assert_eq!(
        channel.carried.heard(answer),
        [(first_info, Reply::Called(Ok(vec![1])))]
    );
    let failed = channel.carried.heard(end);
    assert!(matches!(
        failed.as_slice(), [(info, Reply::Called(Err(failure)))]
        if info == &second_info && failure.message.starts_with("source2: the carrier ended")
    ));
    assert!(!channel.is_pending());
}
