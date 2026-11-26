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

#[derive(Default)]
pub(super) struct Schedule([Duration; 2]);

impl Schedule {
    pub(super) fn next(&mut self, now: Duration) -> Option<Due> {
        let index = usize::from(self.0[1] < self.0[0]);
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
