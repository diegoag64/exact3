use super::{Fixture, Schedule, Step, Trace, mark};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy)]
enum Job {
    Press(&'static str),
    Timer,
    SecondTimer,
    EarlyPoll,
    LatePoll,
    Change,
}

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
    early: u32,
    late: u32,
    count: u32,
    writes: BTreeMap<String, i64>,
    trace: Trace,
}

pub(super) fn decided(schedule: &Schedule) -> Trace {
    let due: &[(u32, Job)] = match schedule.fixture {
        Fixture::Timer => &[(5, Job::Timer)],
        Fixture::Polls => &[(1, Job::Timer), (5, Job::EarlyPoll), (8, Job::LatePoll)],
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
        early: 0,
        late: 0,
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

impl Model {
    fn arm_change(&mut self) {
        self.due.push(Item {
            key: self.committed_time,
            job: Job::Change,
        });
    }

    fn commit(&mut self, key: u32) {
        self.committed_time = self.committed_time.max(key);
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
            self.commit(item.key);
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
                "5/8/{}/{}/{timer}/{}/{}/{first}/{}/{}",
                self.early,
                self.late,
                slot("earlyAt"),
                slot("lateAt"),
                slot("firstEarly"),
                slot("firstLate"),
            ),
            Fixture::Tied => format!("{timer}/{}", slot("secondTimerAt")),
            Fixture::Clockless => self.count.to_string(),
        }
    }

    fn run(&mut self, job: Job) {
        let time = self.committed_time;
        match job {
            Job::Timer => self.write("timerAt", time),
            Job::SecondTimer => self.write("secondTimerAt", time),
            Job::EarlyPoll => {
                self.early = time;
                self.write("earlyAt", time);
            }
            Job::LatePoll => {
                self.late = time;
                self.write("lateAt", time);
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
                        self.write("firstEarly", self.early);
                        self.write("firstLate", self.late);
                    }
                    Fixture::Timer | Fixture::Tied | Fixture::Clockless => {}
                }
                self.trace.push(format!("{id}:Accepted"));
            }
        }
    }
}
