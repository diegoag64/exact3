use crate::format::{file_error, ENTRY_HEADER, UNIT};
use crate::manifest::MAX_BYTES;
use crate::WebStore;
use exact_store_api::{Batch, Durability, Refusal, Space, MAX_KEY_BYTES};
use exact_store_files::{FileInventory, FileLayer, FileNumber};

pub(crate) struct Quota {
    allowance: Option<u64>,
    retired: Vec<(FileNumber, u64)>,
    retired_bytes: u64,
}

impl Quota {
    pub(crate) fn open(
        files: &mut impl FileLayer,
        allowance: Option<u64>,
        finished: &[FileNumber],
    ) -> Result<Self, Refusal> {
        let mut quota = Self {
            allowance,
            retired: Vec::new(),
            retired_bytes: 0,
        };
        if allowance.is_some() {
            for &file in finished {
                quota.retire(file, files.len(file).map_err(file_error)?);
            }
        }
        Ok(quota)
    }

    pub(crate) fn retire(&mut self, file: FileNumber, bytes: u64) {
        if self.allowance.is_some() {
            self.retired.push((file, bytes));
            self.retired_bytes = self.retired_bytes.saturating_add(bytes);
        }
    }

    pub(crate) fn refresh(&mut self, present: &[FileNumber]) {
        self.retired.retain(|(file, _)| present.contains(file));
        self.retired_bytes = self
            .retired
            .iter()
            .map(|(_, bytes)| *bytes)
            .fold(0, u64::saturating_add);
    }
}

pub(crate) fn put_bytes(key: &[u8], value: Option<&[u8]>) -> u64 {
    value.map_or(0, |value| (ENTRY_HEADER + key.len() + value.len()) as u64)
}

#[derive(Clone, Copy)]
pub(crate) struct Reservation {
    append: u64,
    puts: u64,
}

impl Reservation {
    fn new(batch: &Batch, durability: Durability) -> Self {
        let (edits, puts) = batch.entries().fold((0, 0), |(edits, puts), (key, value)| {
            let put = put_bytes(key, value);
            let edit = if value.is_some() {
                put
            } else {
                (ENTRY_HEADER + key.len()) as u64
            };
            (edits + edit, puts + put)
        });
        let record = edits + 32;
        let append = record
            + 8 * record.div_ceil(UNIT - 8)
            + if durability == Durability::Strict {
                UNIT - 1
            } else {
                0
            };
        Self { append, puts }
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
        let (Some(allowance), Some(Reservation { append, puts })) =
            (self.quota.allowance, reservation)
        else {
            return Ok(());
        };
        let run = self.run.as_ref().map_or(0, |run| run.file.length);
        let data = run
            .saturating_add(self.frozen.put_bytes)
            .saturating_add(self.rows.put_bytes)
            .saturating_add(puts);
        // Each pair of consecutive blocks needs at least 4,092 data bytes.
        let blocks = 2 * (data / (UNIT - 4)) + 2;
        let output = data
            .saturating_add(blocks * (MAX_KEY_BYTES as u64 + 18))
            .saturating_add(52);
        let charge = (2 * MAX_BYTES as u64 + UNIT)
            .saturating_add(self.log.end)
            .saturating_add(self.frozen_extent)
            .saturating_add(run)
            .saturating_add(output)
            .saturating_add(append);
        if charge.saturating_add(self.quota.retired_bytes) > allowance {
            if !self.quota.retired.is_empty() {
                self.quota.refresh(&self.files.get_mut().present());
            }
            if charge.saturating_add(self.quota.retired_bytes) > allowance {
                return Err(Refusal::Full);
            }
        }
        Ok(())
    }

    pub(crate) fn file_space(&self) -> Result<Space, Refusal> {
        let mut files = self.files.try_borrow_mut().map_err(|_| Refusal::Busy)?;
        let mut space = Space {
            allowance: self.quota.allowance,
            ..Space::default()
        };
        for number in files.present() {
            let length = files.len(number).map_err(file_error)?;
            space.disk = space.disk.checked_add(length).ok_or(Refusal::Full)?;
            if self.requests.finished.contains(&number) {
                space.reclaimable = space.reclaimable.checked_add(length).ok_or(Refusal::Full)?;
            }
        }
        Ok(space)
    }
}
