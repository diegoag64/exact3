use crate::format::{boundary, file_error, ENTRY_HEADER, UNIT};
use crate::manifest::MAX_BYTES;
use crate::{Host, WebStore};
use exact_store_api::{Batch, Durability, Refusal, Space};
use exact_store_files::{FileInventory, FileLayer, FileNumber, Refusal as FileRefusal};
use std::{collections::BTreeMap, rc::Rc};

pub(crate) fn present_length(
    files: &mut impl FileLayer,
    file: FileNumber,
) -> Result<Option<u64>, Refusal> {
    match files.len(file) {
        Ok(length) => Ok(Some(length)),
        Err(FileRefusal::NotFound) => Ok(None),
        Err(error) => Err(file_error(error)),
    }
}

trait Allowance<F> {
    fn read(&self, files: &F) -> Option<u64>;
}

impl<H: Host> Allowance<H::Files> for H {
    fn read(&self, files: &H::Files) -> Option<u64> {
        self.allowance(files)
    }
}

pub(crate) struct Quota<F> {
    allowance: Option<u64>,
    ask: Option<Rc<dyn Allowance<F>>>,
    retired: BTreeMap<FileNumber, u64>,
    retired_bytes: u64,
}

impl<F: FileLayer> Quota<F> {
    pub(crate) fn open(
        files: &mut F,
        host: &Rc<impl Host<Files = F> + 'static>,
        finished: &[FileNumber],
    ) -> Result<Self, Refusal> {
        let allowance = host.allowance(files);
        let mut quota = Self {
            allowance,
            ask: allowance.map(|_| Rc::clone(host) as Rc<dyn Allowance<F>>),
            retired: BTreeMap::new(),
            retired_bytes: 0,
        };
        if allowance.is_some() {
            for &file in finished {
                if let Some(length) = present_length(files, file)? {
                    quota.retire(file, length);
                }
            }
        }
        Ok(quota)
    }

    pub(crate) fn retire(&mut self, file: FileNumber, bytes: u64) {
        if self.allowance.is_some() {
            self.retired.insert(file, bytes);
            self.retired_bytes = self.retired_bytes.saturating_add(bytes);
        }
    }

    pub(crate) fn forget_removed(&mut self, file: FileNumber) {
        if let Some(length) = self.retired.remove(&file) {
            self.retired_bytes = self.retired_bytes.saturating_sub(length);
        }
    }

    fn refresh(&mut self, files: &mut impl FileLayer) -> Result<(), Refusal> {
        let mut still_held = BTreeMap::new();
        let mut bytes = 0u64;
        for &file in self.retired.keys() {
            if let Some(length) = present_length(files, file)? {
                still_held.insert(file, length);
                bytes = bytes.saturating_add(length);
            }
        }
        self.retired = still_held;
        self.retired_bytes = bytes;
        Ok(())
    }
}

pub(crate) fn put_bytes(key: &[u8], value: Option<&[u8]>) -> u64 {
    value.map_or(0, |value| (ENTRY_HEADER + key.len() + value.len()) as u64)
}

#[derive(Clone, Copy)]
pub(crate) struct Reservation {
    record: usize,
    puts: u64,
    max_key: usize,
    strict: bool,
}

impl Reservation {
    fn new(batch: &Batch, durability: Durability) -> Self {
        let mut reservation = Self {
            record: crate::log::RECORD_OVERHEAD,
            puts: 0,
            max_key: 0,
            strict: durability == Durability::Strict,
        };
        for (key, value) in batch.entries() {
            reservation.record += ENTRY_HEADER + key.len() + value.map_or(0, <[u8]>::len);
            reservation.puts += put_bytes(key, value);
            if value.is_some() {
                reservation.max_key = reservation.max_key.max(key.len());
            }
        }
        reservation
    }

    fn end(self, start: u64) -> Result<u64, Refusal> {
        start
            .checked_add(crate::log::framed_length(start, self.record) as u64)
            .ok_or(Refusal::Full)
    }
}

impl<F: FileLayer + FileInventory> WebStore<F> {
    pub(crate) fn reservation(&self, batch: &Batch, mode: Durability) -> Option<Reservation> {
        self.quota.allowance.map(|_| Reservation::new(batch, mode))
    }

    pub(crate) fn reserve(&mut self, reservation: Option<Reservation>) -> Result<(), Refusal> {
        #[cfg(test)]
        if self.defect == crate::checks::Defect::IgnoreAllowance {
            return Ok(());
        }
        let (Some(allowance), Some(reservation)) = (self.quota.allowance, reservation) else {
            return Ok(());
        };
        let log_only = reservation.puts == 0;
        #[cfg(test)]
        let log_only = log_only && self.defect != crate::checks::Defect::DeleteReservation;
        #[cfg(test)]
        let log_only = log_only || self.defect == crate::checks::Defect::LogOnlyPut;
        let end = reservation.end(self.log.end)?;
        let charge = if log_only {
            let disk = self.file_space()?.disk;
            let live = self.live();
            let length = self.files.get_mut().len(live).map_err(file_error)?;
            disk.saturating_add(end.saturating_sub(length))
        } else {
            self.rewrite_charge(reservation, end)?
        };
        let retired = if log_only {
            0
        } else {
            self.quota.retired_bytes
        };
        if charge.saturating_add(retired) <= allowance {
            return Ok(());
        }
        #[cfg(test)]
        let ask = self.defect != crate::checks::Defect::StaleAllowance;
        #[cfg(not(test))]
        let ask = true;
        if ask {
            self.quota.allowance = self
                .quota
                .ask
                .as_ref()
                .and_then(|ask| ask.read(self.files.get_mut()));
        }
        let Some(allowance) = self.quota.allowance else {
            return Ok(());
        };
        if !log_only && charge.saturating_add(self.quota.retired_bytes) > allowance {
            #[cfg(test)]
            if self.defect == crate::checks::Defect::StaleQuota {
                return Err(Refusal::Full);
            }
            self.quota.refresh(self.files.get_mut())?;
        }
        let retired = if log_only {
            0
        } else {
            self.quota.retired_bytes
        };
        if charge.saturating_add(retired) > allowance {
            return Err(Refusal::Full);
        }
        Ok(())
    }

    fn rewrite_charge(&self, reservation: Reservation, end: u64) -> Result<u64, Refusal> {
        let (run, retained_data, retained_key) = self.run.as_ref().map_or((0, 0, 0), |run| {
            (run.file.length, run.data_bytes(), run.max_key)
        });
        let data = retained_data
            .saturating_add(self.frozen.put_bytes)
            .saturating_add(self.rows.put_bytes)
            .saturating_add(reservation.puts);
        let key = retained_key
            .max(self.frozen.max_key())
            .max(self.rows.max_key())
            .max(reservation.max_key);
        #[cfg(test)]
        let key = if self.defect == crate::checks::Defect::WideReservation {
            exact_store_api::MAX_KEY_BYTES
        } else {
            key
        };
        // Each pair of consecutive blocks needs at least 4,092 data bytes.
        let blocks = 2 * (data / (UNIT - 4)) + 2;
        let output = data
            .saturating_add(blocks * (key as u64 + 18))
            .saturating_add(52);
        let end = if reservation.strict {
            boundary(end)?
        } else {
            end
        };
        Ok((2 * MAX_BYTES as u64 + UNIT)
            .saturating_add(end)
            .saturating_add(self.frozen_extent)
            .saturating_add(run)
            .saturating_add(output))
    }

    pub(crate) fn file_space(&self) -> Result<Space, Refusal> {
        let mut files = self.files.try_borrow_mut().map_err(|_| Refusal::Busy)?;
        let mut space = Space {
            allowance: self.quota.allowance,
            ..Space::default()
        };
        let mut numbers = BTreeMap::<FileNumber, u64>::new();
        for number in files
            .present()
            .into_iter()
            .chain([0, 1, self.live()])
            .chain(self.state.frozen)
            .chain(self.state.run.map(|run| run.number))
            .chain(self.requests.needed.iter().copied())
            .chain(
                self.retired
                    .iter()
                    .flat_map(|retired| retired.files)
                    .flatten(),
            )
        {
            numbers.insert(number, 0);
        }
        for &number in &self.requests.finished {
            numbers.insert(number, 1);
        }
        for (&number, &reclaimable) in &numbers {
            #[cfg(test)]
            if self.defect == crate::checks::Defect::StaleSpace {
                files.len(number).map_err(file_error)?;
            }
            let Some(length) = present_length(&mut *files, number)? else {
                continue;
            };
            space.disk = space.disk.checked_add(length).ok_or(Refusal::Full)?;
            if reclaimable != 0 {
                space.reclaimable = space.reclaimable.checked_add(length).ok_or(Refusal::Full)?;
            }
        }
        Ok(space)
    }
}
