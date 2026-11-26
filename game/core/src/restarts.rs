//! Restore provenance for readers of the look store's two-present window.
use crate::Tick;

/// Why a presentation reader starts over. This is neither saved nor hashed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restart {
    /// The earliest checkpoint tick restored since the reader's last read.
    Restore(Tick),
    /// A new history, or a reader outside the retained presentation window.
    AnotherHistory,
}

pub(crate) enum Event {
    Begin(u64),
    Clear(u64),
    Restored(Tick),
}

trait Observed {
    fn event(&mut self, event: Event);
    fn since(&self, serial: Option<u64>) -> Option<Restart>;
    fn cloned(&self) -> Box<dyn Observed>;
}

#[derive(Default)]
pub(crate) struct Observer(Option<Box<dyn Observed>>);

impl Clone for Observer {
    fn clone(&self) -> Self {
        Self(self.0.as_ref().map(|o| o.cloned()))
    }
}
impl Observer {
    pub fn event(&mut self, event: Event) {
        if let Some(observer) = &mut self.0 {
            observer.event(event);
        }
    }
    pub fn since(&mut self, since: Option<u64>, serial: u64) -> Option<Restart> {
        self.0
            .get_or_insert_with(|| {
                Box::new(Restarts {
                    presents: [serial; 2],
                    floor: serial,
                    ..Restarts::default()
                })
            })
            .since(since)
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Restarts {
    presents: [u64; 2],
    floor: u64,
    before_clear: Option<Restart>,
    #[cfg(all(test, debug_assertions))]
    separate: bool,
    events: [Option<(u64, Restart)>; 3],
}

impl Restarts {
    pub fn begin(&mut self, serial: u64) {
        self.floor = self.presents[0];
        self.presents = [self.presents[1], serial];
        for event in &mut self.events {
            if event.is_some_and(|e| e.0 <= self.floor) {
                *event = None;
            }
        }
    }

    pub fn clear(&mut self, serial: u64) {
        self.before_clear = None;
        #[cfg(all(test, debug_assertions))]
        let coalesce = !self.separate;
        #[cfg(not(all(test, debug_assertions)))]
        let coalesce = true;
        if let Some(last) = self
            .events
            .iter_mut()
            .flatten()
            .find(|e| coalesce && e.0 > self.presents[1])
        {
            self.before_clear = Some(last.1);
            *last = (serial, Restart::AnotherHistory);
        } else {
            *self
                .events
                .iter_mut()
                .find(|e| e.is_none())
                .expect("two presentations and one pending summary") =
                Some((serial, Restart::AnotherHistory));
        }
    }

    pub fn restored(&mut self, tick: Tick) {
        self.events
            .iter_mut()
            .flatten()
            .max_by_key(|e| e.0)
            .expect("a restore cleared the looks")
            .1 = match self.before_clear {
            Some(Restart::AnotherHistory) => Restart::AnotherHistory,
            Some(Restart::Restore(before)) => Restart::Restore(before.min(tick)),
            None => Restart::Restore(tick),
        };
    }

    pub fn since(&self, serial: Option<u64>) -> Option<Restart> {
        let Some(serial) = serial.filter(|s| *s >= self.floor) else {
            return Some(Restart::AnotherHistory);
        };
        let mut least = None;
        for &(_, event) in self.events.iter().flatten().filter(|e| e.0 > serial) {
            match event {
                Restart::AnotherHistory => return Some(Restart::AnotherHistory),
                Restart::Restore(tick) => least = Some(least.map_or(tick, |t: Tick| t.min(tick))),
            }
        }
        least.map(Restart::Restore)
    }
}

impl Observed for Restarts {
    fn event(&mut self, event: Event) {
        match event {
            Event::Begin(serial) => self.begin(serial),
            Event::Clear(serial) => self.clear(serial),
            Event::Restored(tick) => self.restored(tick),
        }
    }
    fn since(&self, serial: Option<u64>) -> Option<Restart> {
        Restarts::since(self, serial)
    }
    fn cloned(&self) -> Box<dyn Observed> {
        Box::new(self.clone())
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    #[test]
    fn an_unused_observer_holds_no_history() {
        for n in [128, 1_024] {
            let mut observer = Observer::default();
            for serial in 1..=n {
                observer.event(Event::Clear(serial));
                observer.event(Event::Restored(Tick(serial)));
                observer.event(Event::Begin(serial + 1));
            }
            assert!(observer.0.is_none());
            assert_eq!(observer.since(None, n + 1), Some(Restart::AnotherHistory));
            for (offset, tick) in [8, 2, 5].into_iter().enumerate() {
                observer.event(Event::Clear(n + 2 + offset as u64));
                observer.event(Event::Restored(Tick(tick)));
            }
            assert_eq!(
                observer.since(Some(n + 1), n + 5),
                Some(Restart::Restore(Tick(2)))
            );
        }
    }
    fn law(seed: bool) -> Result<(), &'static str> {
        for n in [10, 10_000] {
            let mut r = Restarts {
                separate: seed,
                ..Restarts::default()
            };
            r.begin(1);
            for i in 0..n {
                r.clear(i + 2);
                r.restored(Tick(n - i));
                if r.events.iter().flatten().count() > 1 {
                    return Err("restores retain more than one summary");
                }
            }
            assert_eq!(r.since(Some(1)), Some(Restart::Restore(Tick(1))));
            eprintln!(
                "restores={n}: summaries={} capacity={}",
                r.events.iter().flatten().count(),
                r.events.len()
            );
            if r.events.iter().flatten().count() != 1 || r.events.len() > 4 {
                return Err("restores retain more than one summary");
            }
            for serial in n + 2..n + 12 {
                r.begin(serial);
                r.clear(serial + 1);
                r.restored(Tick(5));
            }
            assert!(r.events.iter().flatten().count() <= 3 && r.events.len() <= 4);
            assert_eq!(r.since(Some(1)), Some(Restart::AnotherHistory));
        }
        Ok(())
    }
    #[test]
    fn restores_between_presentations_hold_one_summary() {
        law(false).unwrap();
    }
    #[test]
    fn seeded_uncoalesced_restores_are_refused() {
        assert_eq!(law(true), Err("restores retain more than one summary"));
    }
    #[test]
    fn a_load_between_restores_keeps_another_history() {
        let mut r = Restarts::default();
        r.begin(1);
        r.clear(2);
        r.restored(Tick(8));
        r.clear(3);
        r.clear(4);
        r.restored(Tick(3));
        assert_eq!(r.since(Some(1)), Some(Restart::AnotherHistory));
    }
}
