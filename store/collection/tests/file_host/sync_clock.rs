use std::time::Duration;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Input {
    Demand,
    Edit,
}

impl Input {
    const ALL: [Self; 2] = [Self::Demand, Self::Edit];

    fn period(self) -> Duration {
        Duration::from_millis(match self {
            Self::Demand => 250,
            Self::Edit => 500,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Due {
    pub input: Input,
    pub at: Duration,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Sample {
    pub due: Due,
    pub issued: Duration,
    pub replied: Duration,
    pub latency: Duration,
}

pub(super) fn verify(samples: &[Sample], rest: Duration) -> Result<(), String> {
    for input in Input::ALL {
        let expected = rest.as_nanos() / input.period().as_nanos() + 1;
        let delivered = samples.iter().filter(|sample| sample.due.input == input);
        let count = delivered.clone().count();
        if count as u128 != expected {
            return Err(format!(
                "{input:?}: scheduled {expected}, delivered {count}"
            ));
        }
        for (index, sample) in delivered.enumerate() {
            let expected_at = input.period() * u32::try_from(index).unwrap();
            if sample.due.at != expected_at
                || sample.issued < expected_at
                || sample.replied < sample.issued
                || sample.latency != sample.replied - expected_at
            {
                return Err(format!(
                    "{input:?} due at {} ms: latency must include time before issue",
                    expected_at.as_millis()
                ));
            }
        }
    }
    Ok(())
}

#[test]
fn first_sync_clock_counts_late_inputs() {
    let now = Duration::from_millis(760);
    let mut schedule = Schedule::default();
    let mut samples = Vec::new();
    while let Some(due) = schedule.next(now) {
        samples.push(due.reply(now, now + Duration::from_millis(2)));
    }
    verify(&samples, now).unwrap();
    assert_eq!(samples.len(), 6);
    assert_eq!(samples[0].latency, Duration::from_millis(762));
}

#[test]
fn seeded_first_sync_clock() {
    let now = Duration::from_millis(760);
    let mut schedule = Schedule::default();
    let mut samples = Vec::new();
    while let Some(due) = schedule.next(now) {
        samples.push(due.reply(now, now + Duration::from_millis(2)));
    }

    let mut dropped = samples.clone();
    dropped.remove(0);
    let error = verify(&dropped, now).unwrap_err();
    assert_eq!(error, "Demand: scheduled 4, delivered 3");
    println!("{error}");

    samples[0].latency = samples[0].replied - samples[0].issued;
    let error = verify(&samples, now).unwrap_err();
    assert_eq!(
        error,
        "Demand due at 0 ms: latency must include time before issue"
    );
    println!("{error}");
}

#[test]
fn first_sync_due_refill_goes_first() {
    let mut schedule = Schedule::default();
    assert_eq!(schedule.next(Duration::ZERO).unwrap().input, Input::Demand);
    assert_eq!(schedule.next(Duration::ZERO).unwrap().input, Input::Edit);
    let now = Duration::from_millis(750);
    for at in [250, 500, 750] {
        assert_eq!(
            schedule.next(now),
            Some(Due {
                input: Input::Demand,
                at: Duration::from_millis(at),
            })
        );
    }
    assert_eq!(
        schedule.next(now),
        Some(Due {
            input: Input::Edit,
            at: Duration::from_millis(500),
        })
    );
}

#[derive(Default)]
pub(super) struct Schedule([Duration; 2]);

impl Schedule {
    pub(super) fn next(&mut self, now: Duration) -> Option<Due> {
        let index = usize::from(self.0[0] > now);
        let at = self.0[index];
        if at > now {
            return None;
        }
        let input = Input::ALL[index];
        self.0[index] += input.period();
        Some(Due { input, at })
    }
}

impl Due {
    pub(super) fn reply(self, issued: Duration, replied: Duration) -> Sample {
        Sample {
            due: self,
            issued,
            replied,
            latency: replied - self.at,
        }
    }
}

pub(super) fn drive<T>(
    state: &mut T,
    now: impl Fn(&T) -> Duration,
    mut service: impl FnMut(&mut T, Due),
    mut background: impl FnMut(&mut T) -> bool,
) -> Duration {
    let mut schedule = Schedule::default();
    let mut rested = None;
    loop {
        let at = rested.unwrap_or_else(|| now(state));
        if let Some(due) = schedule.next(at) {
            service(state, due);
            rested = None;
        } else if rested.is_some() {
            return at;
        } else if !background(state) {
            rested = Some(now(state));
        }
    }
}

#[test]
fn first_sync_checks_the_queue_between_slices() {
    const SLICE: Duration = Duration::from_millis(8);

    #[derive(Default)]
    struct Timeline {
        elapsed: Duration,
        slices: u32,
        samples: Vec<Sample>,
    }

    let measure = |slices, seed| {
        let mut timeline = Timeline::default();
        let rest = drive(
            &mut timeline,
            |time| time.elapsed,
            |time, due| time.samples.push(due.reply(time.elapsed, time.elapsed)),
            |time| {
                let before = time.elapsed.as_millis();
                time.slices += 1;
                time.elapsed += SLICE;
                if seed && before / 250 != time.elapsed.as_millis() / 250 {
                    time.slices += 2;
                    time.elapsed += 2 * SLICE;
                }
                time.slices < slices
            },
        );
        verify(&timeline.samples, rest).unwrap();
        for sample in &timeline.samples {
            let delayed = sample.issued - sample.due.at;
            if delayed > SLICE {
                return Err(format!(
                    "{:?} due at {} ms started {} ms late, beyond one {} ms slice",
                    sample.due.input,
                    sample.due.at.as_millis(),
                    delayed.as_millis(),
                    SLICE.as_millis()
                ));
            }
        }
        Ok((timeline.slices, timeline.samples.len(), rest))
    };

    for slices in [128, 1_024] {
        let (ran, inputs, rest) = measure(slices, false).unwrap();
        assert_eq!((ran, rest), (slices, SLICE * slices));
        println!("{ran} slices, {inputs} scheduled inputs in {rest:?}");
        let refusal = measure(slices, true).unwrap_err();
        assert_eq!(
            refusal,
            "Demand due at 250 ms started 22 ms late, beyond one 8 ms slice"
        );
        println!("{refusal}");
    }
}
