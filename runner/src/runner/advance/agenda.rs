//! Authored occurrences indexed by plan row. Each group has one eligibility
//! rule and two minima: nominal and capped. Clock ownership and observations
//! select heads without walking or rewriting timer rows.
use super::*;
use exact_plan::generated::TimersRow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Class {
    frame: bool,
    change: bool,
    wait: u8,
}

impl From<&TimersRow> for Class {
    fn from(row: &TimersRow) -> Self {
        Self {
            frame: row.frame,
            change: row.change,
            wait: row.wait,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    at: f64,
    nominal: f64,
    row: usize,
    #[cfg(test)]
    order: usize,
}

impl Key {
    const ABSENT: Self = Self {
        at: f64::INFINITY,
        nominal: f64::INFINITY,
        row: usize::MAX,
        #[cfg(test)]
        order: usize::MAX,
    };

    fn cmp(self, other: Self) -> std::cmp::Ordering {
        self.at
            .total_cmp(&other.at)
            .then_with(|| self.nominal.total_cmp(&other.nominal))
            .then_with(|| {
                #[cfg(test)]
                return self.order.cmp(&other.order);
                #[cfg(not(test))]
                self.row.cmp(&other.row)
            })
    }
}

#[derive(PartialEq, Eq)]
struct Group {
    class: Class,
    keys: std::ops::Range<usize>,
}

pub(in crate::runner) struct Agenda {
    groups: Vec<Group>,
    // Each group's tree occupies one range in this allocation. Leaves have
    // fixed positions, so a point change only repairs their ancestors.
    keys: Box<[[Key; 2]]>,
    positions: Vec<(usize, usize)>,
    pub(in crate::runner) gated: Vec<usize>,
    undo: Vec<(usize, Timer)>,
    has_tolerance: bool,
    #[cfg(test)]
    serial: usize,
}

impl Agenda {
    fn new(rows: &[TimersRow]) -> Self {
        let mut classes = Vec::<(Class, usize)>::new();
        let mut gated = Vec::new();
        let mut has_tolerance = false;
        let positions = rows
            .iter()
            .enumerate()
            .map(|(row, task)| {
                has_tolerance |= task.tolerance_ms != 0;
                if task.gated || task.keyed {
                    gated.push(row);
                }
                let class = Class::from(task);
                let group = classes
                    .iter()
                    .position(|entry| entry.0 == class)
                    .unwrap_or_else(|| {
                        classes.push((class, 0));
                        classes.len() - 1
                    });
                let (_, count) = &mut classes[group];
                let leaf = *count;
                *count += 1;
                (group, leaf)
            })
            .collect();
        let mut len = 0;
        let groups = classes
            .into_iter()
            .map(|(class, count)| {
                let start = len;
                len += 2 * count.next_power_of_two();
                Group {
                    class,
                    keys: start..len,
                }
            })
            .collect();
        Self {
            groups,
            keys: vec![[Key::ABSENT; 2]; len].into_boxed_slice(),
            positions,
            gated,
            undo: Vec::new(),
            has_tolerance,
            #[cfg(test)]
            serial: rows.len(),
        }
    }

    // Each ancestor compares and replaces two minima, stopping when both hold.
    fn set(&mut self, row: usize, nominal: f64, cap: f64, #[cfg(test)] visits: &mut TimerVisits) {
        let (group, offset) = self.positions[row];
        let keys = &mut self.keys[self.groups[group].keys.clone()];
        #[cfg(test)]
        let order = if visits.seed == AgendaSeed::InsertionOrder {
            self.serial += 1;
            self.serial
        } else {
            row
        };
        let key = |at: f64| {
            if at.is_finite() {
                Key {
                    at,
                    nominal,
                    row,
                    #[cfg(test)]
                    order,
                }
            } else {
                Key::ABSENT
            }
        };
        let mut i = keys.len() / 2 + offset;
        let next = [key(nominal), key(cap)];
        #[cfg(test)]
        {
            visits.index_work += 1 + usize::from(keys[i][0] == next[0]);
        }
        if keys[i] == next {
            return;
        }
        keys[i] = next;
        #[cfg(test)]
        {
            visits.index_work += 2;
        }
        while i > 1 {
            i /= 2;
            let best = std::array::from_fn(|k| {
                let [a, b] = [keys[2 * i][k], keys[2 * i + 1][k]];
                if a.cmp(b).is_le() {
                    a
                } else {
                    b
                }
            });
            #[cfg(test)]
            {
                visits.index_work += 3 + usize::from(keys[i][0] == best[0]);
            }
            if keys[i] == best {
                break;
            }
            keys[i] = best;
            #[cfg(test)]
            {
                visits.index_work += 2;
            }
        }
    }
}

impl Clock {
    fn native_class(&self, class: Class) -> bool {
        self.native_timers && !class.frame && !class.change && class.wait == 0
    }

    fn timer_time(&self, class: Class, nominal: f64, cap: f64, now: f64) -> f64 {
        if !nominal.is_finite() {
            return nominal;
        }
        if class.change {
            return nominal.max(now);
        }
        if self.sample.is_some() {
            if self.native_class(class) {
                f64::INFINITY
            } else if self.waits.contains(class.wait) {
                cap
            } else {
                nominal
            }
        } else if let Some(at) = self.takeover.filter(|at| nominal <= *at) {
            at
        } else if class.wait == 1 {
            frame_at_or_after(nominal)
        } else {
            nominal
        }
    }
}

impl<D: DataSource> Runner<D> {
    #[cfg(test)]
    pub(super) fn verify_timer_index(&self) -> Result<(), String> {
        if !D::selects_timer_index() || self.timers.is_empty() {
            return self
                .clock
                .agenda
                .is_none()
                .then_some(())
                .ok_or_else(|| "an unindexed runner has an index".into());
        }
        let actual = self.clock.agenda.as_ref().ok_or("timer index is absent")?;
        let mut rebuilt = Agenda::new(&self.plan.timers);
        let mut visits = TimerVisits::default();
        for (row, timer) in self.timers.iter().enumerate() {
            rebuilt.set(row, timer.next_ms, self.timer_cap(row), &mut visits);
        }
        if actual.positions != rebuilt.positions
            || actual.gated != rebuilt.gated
            || actual.has_tolerance != rebuilt.has_tolerance
            || actual.groups != rebuilt.groups
            || actual.keys.len() != rebuilt.keys.len()
            || !actual.undo.is_empty()
        {
            return Err("timer index metadata differs from a fresh rebuild".into());
        }
        for (index, group) in actual.groups.iter().enumerate() {
            let live = &actual.keys[group.keys.clone()];
            let fresh = &rebuilt.keys[group.keys.clone()];
            // Compare leaves first so a stale row is reported before its ancestors.
            for entry in (1..live.len()).rev() {
                if live[entry] != fresh[entry] {
                    return Err(format!(
                        "timer index group {index} entry {entry}: indexed {:?}, rebuilt {:?}",
                        live[entry], fresh[entry]
                    ));
                }
            }
        }
        Ok(())
    }

    pub(in crate::runner) fn init_agenda(&mut self) {
        if !D::selects_timer_index() || self.timers.is_empty() {
            return;
        }
        self.clock.agenda = Some(Box::new(Agenda::new(&self.plan.timers)));
        for row in 0..self.timers.len() {
            self.rekey_timer(row);
        }
    }

    pub(in crate::runner) fn gated_timer_rows(&self) -> &[usize] {
        self.clock
            .agenda
            .as_deref()
            .map_or(&[], |index| &index.gated)
    }

    pub(in crate::runner) fn rekey_timer(&mut self, row: usize) {
        if !D::selects_timer_index() {
            return;
        }
        let nominal = self.timers[row].next_ms;
        let cap = self.timer_cap(row);
        #[cfg(test)]
        if self.clock.timer_visits.seed == AgendaSeed::KeepCancelled && !nominal.is_finite() {
            return;
        }
        self.clock
            .agenda
            .as_mut()
            .expect("a plan timer has an index")
            .set(
                row,
                nominal,
                cap,
                #[cfg(test)]
                &mut self.clock.timer_visits,
            );
    }

    pub(in crate::runner) fn save_timer(&mut self, row: usize) {
        if D::selects_timer_index() && self.turn.is_some() {
            self.clock
                .agenda
                .as_mut()
                .expect("a plan timer has an index")
                .undo
                .push((row, self.timers[row].clone()));
        }
    }

    pub(in crate::runner) fn finish_timer_turn(&mut self, refused: bool) {
        if !D::selects_timer_index() {
            return;
        }
        let Some(agenda) = &mut self.clock.agenda else {
            return;
        };
        if !refused {
            agenda.undo.clear();
            return;
        }
        while let Some((row, timer)) = self.clock.agenda.as_mut().unwrap().undo.pop() {
            self.timers[row] = timer;
            #[cfg(test)]
            if self.clock.timer_visits.seed == AgendaSeed::SkipRestore {
                continue;
            }
            self.rekey_timer(row);
        }
    }

    pub(in crate::runner) fn change_deadline(&self) -> Option<f64> {
        if !D::selects_timer_index() {
            return self
                .timers
                .iter()
                .zip(&self.plan.timers)
                .filter(|(_, row)| row.change)
                .map(|(timer, _)| timer.next_ms)
                .filter(|at| at.is_finite())
                .reduce(f64::min);
        }
        let agenda = self.clock.agenda.as_ref()?;
        agenda
            .groups
            .iter()
            .filter(|group| group.class.change)
            .map(|group| agenda.keys[group.keys.start + 1][0].at)
            .filter(|at| at.is_finite())
            .reduce(f64::min)
    }

    pub(in crate::runner) fn has_timer_tolerance(&self) -> bool {
        if D::selects_timer_index() {
            self.clock
                .agenda
                .as_ref()
                .is_some_and(|agenda| agenda.has_tolerance)
        } else {
            self.plan.timers.iter().any(|row| row.tolerance_ms != 0)
        }
    }

    pub(in crate::runner) fn timer_execution(&self, row: usize) -> f64 {
        let class = Class::from(&self.plan.timers[row]);
        let nominal = self.timers[row].next_ms;
        if D::selects_timer_index() && class.change && self.clock_live() {
            return nominal;
        }
        self.clock
            .timer_time(class, nominal, self.timer_cap(row), self.now_ms)
    }

    pub(super) fn scan_timer(
        &self,
        cutoff_ms: f64,
        timers: bool,
        frames: bool,
    ) -> Option<(usize, f64)> {
        self.timers
            .iter()
            .enumerate()
            .inspect(|_| {
                #[cfg(test)]
                let scans = &self.clock.timer_visits.scans;
                #[cfg(test)]
                scans.set(scans.get() + 1);
            })
            .filter(|(i, _)| timers || (self.plan.timers[*i].change && !self.wake_stops_timers()))
            .filter(|(i, _)| frames || !self.plan.timers[*i].frame)
            .map(|(i, _)| (i, self.timer_execution(i)))
            .filter(|(_, at)| at.is_finite() && *at <= cutoff_ms)
            .min_by(|(ia, a), (ib, b)| {
                a.total_cmp(b)
                    .then_with(|| {
                        (self.plan.timers[*ia].wait == 4).cmp(&(self.plan.timers[*ib].wait == 4))
                    })
                    .then_with(|| {
                        self.timers[*ia]
                            .next_ms
                            .total_cmp(&self.timers[*ib].next_ms)
                    })
                    .then(ia.cmp(ib))
            })
    }

    pub(in crate::runner) fn due_timer(
        &self,
        cutoff_ms: f64,
        timers: bool,
        frames: bool,
    ) -> Option<(usize, f64)> {
        #[cfg(test)]
        self.clock
            .timer_visits
            .earliest
            .set(self.clock.timer_visits.earliest.get() + 1);
        if !D::selects_timer_index() {
            return self.scan_timer(cutoff_ms, timers, frames);
        }
        if !timers && self.wake_stops_timers() {
            return None;
        }
        let agenda = self.clock.agenda.as_ref()?;
        agenda
            .groups
            .iter()
            .filter(|group| (timers || group.class.change) && (frames || !group.class.frame))
            .filter_map(|group| {
                let class = group.class;
                let [nominal, cap] = agenda.keys[group.keys.start + 1];
                let capped =
                    !class.change && self.clock_live() && self.clock.waits.contains(class.wait);
                let mut key = if capped { cap } else { nominal };
                key.at = if class.change && self.clock_live() {
                    key.nominal
                } else {
                    self.clock
                        .timer_time(class, key.nominal, key.at, self.now_ms)
                };
                (key.at.is_finite() && key.at <= cutoff_ms).then_some((key, class.wait == 4))
            })
            .min_by(|(a, idle_a), (b, idle_b)| {
                a.at.total_cmp(&b.at)
                    .then(idle_a.cmp(idle_b))
                    .then_with(|| a.cmp(*b))
            })
            .map(|(key, _)| (key.row, key.at))
    }
}
