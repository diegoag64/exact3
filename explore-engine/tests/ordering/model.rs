use super::{Fixture, Schedule, Step, Trace, mark};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy)]
enum Job {
    Press(&'static str),
    Timer,
    SecondTimer,
    Poll { period: u32, slot: &'static str },
    Change,
}

const EARLY_PERIOD: u32 = 5;
const LATE_PERIOD: u32 = 8;

#[derive(Clone, Copy)]
struct Item {
    key: u32,
    job: Job,
}

struct Model {
    fixture: Fixture,
    queue: VecDeque<Item>,
    due: Vec<Item>,
    shown_at: Option<u32>,
    committed_time: u32,
    change_at: i64,
    count: u32,
    writes: BTreeMap<String, i64>,
    trace: Trace,
}

pub(super) fn decided(schedule: &Schedule) -> Trace {
    let due: &[(u32, Job)] = match schedule.fixture {
        Fixture::Timer => &[(5, Job::Timer)],
        Fixture::Polls => &[
            (1, Job::Timer),
            (
                EARLY_PERIOD,
                Job::Poll {
                    period: EARLY_PERIOD,
                    slot: "earlyAt",
                },
            ),
            (
                LATE_PERIOD,
                Job::Poll {
                    period: LATE_PERIOD,
                    slot: "lateAt",
                },
            ),
        ],
        Fixture::Tied => &[(5, Job::Timer), (5, Job::SecondTimer)],
        Fixture::Resize | Fixture::Reply | Fixture::Clockless => &[],
    };
    let mut model = Model {
        fixture: schedule.fixture,
        queue: VecDeque::new(),
        due: due.iter().map(|&(key, job)| Item { key, job }).collect(),
        shown_at: None,
        committed_time: 0,
        change_at: -1,
        count: 0,
        writes: BTreeMap::new(),
        trace: Vec::new(),
    };
    if schedule.fixture == Fixture::Clockless {
        model.trace.push(mark("classifications", 1));
    }
    for &step in schedule.steps {
        model.trace.push(format!("{step:?}"));
        match step {
            Step::Show(time) => model.shown_at = Some(time),
            Step::Post(ingress, id, shown) => {
                if shown {
                    assert!(
                        model.shown_at.is_some_and(|time| time <= ingress),
                        "the captured target was shown before this post"
                    );
                }
                model.queue.push_back(Item {
                    key: ingress,
                    job: Job::Press(id),
                });
                model.trace.push(format!("{id}:Queued"));
            }
            Step::Deliver(time) => {
                model.serve(time, false);
                model.commit(time);
                model.arm_change();
                model.serve(time, false);
                model.trace.push("reply:Accepted".into());
            }
            Step::Resize(time) => {
                model.serve(time, true);
                model.commit(time);
                model.arm_change();
                model.trace.push("resize:Accepted".into());
            }
            Step::Drive(time) => model.serve(time, true),
            Step::ReadQueue => model.trace.push(mark("queued", model.queue.len())),
            Step::ReplayFirst => model
                .trace
                .push(mark("prefix", format!("{}/-1", model.writes["timerAt"]))),
        }
    }
    model.trace.push(mark("shown", model.published()));
    if schedule.fixture == Fixture::Clockless {
        model.trace.push(mark("classifications", 1));
    }
    model.trace
}

pub(super) fn resize_while_ack_is_held() -> Trace {
    let mut trace = Trace::new();
    let mut viewport = 390;
    let mut shown = (viewport, -1);
    let mut handed_out = Some(shown);
    trace.push(mark("ack", "held"));
    trace.push(mark("shown", format!("{}/{}", shown.0, shown.1)));

    let mut posted = VecDeque::from([()]);
    trace.push("first:Queued".into());
    trace.push(mark("unsettled", posted.len()));

    let requested = 600;
    trace.push(mark("resize-width", requested));
    let Some(()) = posted.pop_front() else {
        unreachable!("the press was posted before resize");
    };
    let pressed_width = viewport;
    trace.push(mark("firstWidth", pressed_width));
    trace.push("first:Accepted".into());
    viewport = requested;
    trace.push("resize:Accepted".into());
    trace.push(mark("unsettled", posted.len()));
    trace.push(mark("publication-held", handed_out.is_some()));

    if handed_out.take().is_some() {
        trace.push("ack:Accepted".into());
        shown = (viewport, pressed_width);
    }
    trace.push(mark("shown", format!("{}/{}", shown.0, shown.1)));
    trace
}

pub(super) fn reply_after_retiring_press_is_posted() -> Trace {
    let mut trace = reply_and_retirement(false);
    trace.push("control:run press before delivery".into());
    trace.extend(reply_and_retirement(true));
    trace
}

fn reply_and_retirement(run_press_first: bool) -> Trace {
    let mut trace = vec![
        format!("{:?}", Step::Post(1, "first", false)),
        "first:Queued".into(),
    ];
    let mut queued = true;
    let mut reply_pending = true;
    let mut cancelled = false;
    let retire = |trace: &mut Trace, queued: &mut bool, pending: bool| {
        *queued = false;
        trace.push(mark("visible", false));
        trace.push("first:Accepted".into());
        pending
    };
    if run_press_first {
        trace.push(format!("{:?}", Step::Drive(1)));
        cancelled = retire(&mut trace, &mut queued, reply_pending);
        reply_pending = false;
    }

    trace.push(format!("{:?}", Step::Deliver(5)));
    let shown = if reply_pending {
        trace.push("reply:Accepted".into());
        reply_pending = false;
        "9"
    } else {
        trace.push("reply:Cancelled".into());
        "retired"
    };
    trace.push(mark("queued", usize::from(queued)));
    trace.push(mark("shown-after-reply", shown));

    trace.push(format!("{:?}", Step::Drive(6)));
    if queued {
        cancelled = retire(&mut trace, &mut queued, reply_pending);
    }
    trace.push(mark("ticket-cancelled", cancelled));
    trace.push(mark("shown", if queued { shown } else { "retired" }));
    trace
}

impl Model {
    fn arm_change(&mut self) {
        self.due.push(Item {
            key: self.committed_time,
            job: Job::Change,
        });
    }

    fn commit(&mut self, sample: u32) {
        self.committed_time = self.committed_time.max(sample);
    }

    fn serve(&mut self, horizon: u32, include_input: bool) {
        loop {
            let head = self
                .queue
                .front()
                .filter(|item| include_input && item.key <= horizon);
            let cutoff = head.map_or(horizon, |item| item.key);
            let due = self
                .due
                .iter()
                .enumerate()
                .filter(|(_, item)| item.key <= cutoff)
                .min_by_key(|(_, item)| item.key)
                .map(|(index, _)| index);
            let item = if let Some(index) = due {
                self.due.remove(index)
            } else if head.is_some() {
                self.queue.pop_front().unwrap()
            } else {
                return;
            };
            self.commit(horizon);
            self.run(item.job);
        }
    }

    fn write(&mut self, slot: &str, value: impl Into<i64>) {
        let value = value.into();
        self.writes.insert(slot.to_owned(), value);
        self.trace.push(mark(slot, value));
    }

    fn published(&self) -> String {
        let slot = |name| self.writes.get(name).copied().unwrap_or(-1);
        let first = slot("firstAt");
        let second = slot("secondAt");
        let timer = slot("timerAt");
        let change = slot("changeAt");
        let saw = slot("firstSaw");
        match self.fixture {
            Fixture::Timer => format!("{first}/{second}/{timer}"),
            Fixture::Reply => format!("true/{first}/{saw}/{change}"),
            Fixture::Resize => format!("600/{first}/{saw}/{change}"),
            Fixture::Polls => format!(
                "{EARLY_PERIOD}/{LATE_PERIOD}/{}/{}/{timer}/{}/{}/{first}/{}/{}",
                self.poll_value("earlyAt"),
                self.poll_value("lateAt"),
                slot("earlyAt"),
                slot("lateAt"),
                slot("firstEarly"),
                slot("firstLate"),
            ),
            Fixture::Tied => format!("{timer}/{}", slot("secondTimerAt")),
            Fixture::Clockless => self.count.to_string(),
        }
    }

    fn poll_value(&self, slot: &str) -> i64 {
        self.writes.get(slot).copied().unwrap_or(0)
    }

    fn run(&mut self, job: Job) {
        let time = self.committed_time;
        match job {
            Job::Timer => self.write("timerAt", time),
            Job::SecondTimer => self.write("secondTimerAt", time),
            Job::Poll { period, slot } => {
                self.write(slot, time);
                self.due.push(Item {
                    key: time + period,
                    job,
                });
            }
            Job::Change => {
                self.change_at = i64::from(time);
                self.write("changeAt", time);
            }
            Job::Press(id) => {
                if self.fixture == Fixture::Clockless {
                    self.count += 1;
                    self.write("count", self.count);
                } else {
                    self.write(&format!("{id}At"), time);
                }
                match self.fixture {
                    Fixture::Resize | Fixture::Reply => self.write("firstSaw", self.change_at),
                    Fixture::Polls => {
                        self.write("firstEarly", self.poll_value("earlyAt"));
                        self.write("firstLate", self.poll_value("lateAt"));
                    }
                    Fixture::Timer | Fixture::Tied | Fixture::Clockless => {}
                }
                self.trace.push(format!("{id}:Accepted"));
            }
        }
    }
}
