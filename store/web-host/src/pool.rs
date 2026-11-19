//! The browser host's fixed pool of files, LLP 1172.026.004.000 §1.
use exact_store_api::{Epoch, Refusal};
use exact_store_files::{
    FileInventory, FileLayer, FileNumber, FileRequests, Refusal as FileRefusal,
};
use exact_store_web::{Host, OpenFailure, Requests, WebDirectory, WebStore};
use std::{cell::RefCell, path::Path, rc::Rc, vec::Vec};

pub(crate) const UNIT: usize = 4096;
/// Two logs, two runs and two files asked for ahead are held at once. Two more are the margin.
pub(crate) const FILES: usize = 8;
/// A write above this is issued as pieces that meet on unit boundaries.
pub(crate) const PIECE: usize = 1 << 20;
/// Raw files 0 and 1 are the manifest's slots. Pool file `i` is raw file `FIRST + i`.
const FIRST: FileNumber = 2;
const MAGIC: [u8; 12] = *b"ExPF\r\n\x1a\0\x01\0\0\0";

#[derive(Clone, Copy, Eq, PartialEq)]
enum Slot {
    /// Free, and known to hold no byte.
    Empty,
    /// Free, with bytes that are no unit. It is emptied and flushed before its next unit.
    Stale,
    Holds(FileNumber),
}

/// A pool that is wrong in one way. A release has only `Sound`.
#[derive(Clone, Copy, Eq, PartialEq)]
#[cfg_attr(not(test), expect(dead_code))]
pub(crate) enum Seed {
    Sound,
    UnflushedUnit,
    UnitOverStaleBytes,
    FreedByUnit,
    UncheckedUnit,
    ReusesHeld,
    Unclaimed,
    ExtraCall,
    UnalignedPieces,
}

struct State<F> {
    raw: F,
    slots: Vec<Slot>,
    piece: usize,
    #[cfg(test)]
    seed: Seed,
}

pub struct Pool<F>(Rc<RefCell<State<F>>>);

impl<F> Clone for Pool<F> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

fn checksum(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0x82f6_3b78 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

fn unit(number: FileNumber) -> [u8; UNIT] {
    let mut unit = [0; UNIT];
    unit[..12].copy_from_slice(&MAGIC);
    unit[12..16].copy_from_slice(&number.to_le_bytes());
    let sum = checksum(&unit[..16]);
    unit[16..20].copy_from_slice(&sum.to_le_bytes());
    unit
}

pub(crate) fn failed(error: FileRefusal) -> Refusal {
    match error {
        FileRefusal::NoSpace => Refusal::Full,
        FileRefusal::Host(reason) => Refusal::HostFailure(reason),
        _ => Refusal::HostFailure("a pool file is missing or short".into()),
    }
}

impl<F: FileLayer> State<F> {
    #[cfg(test)]
    fn seeded(&self, seed: Seed) -> bool {
        self.seed == seed
    }

    #[cfg(not(test))]
    fn seeded(&self, _: Seed) -> bool {
        false
    }

    /// Reads one pool file's unit. A unit that does not verify leaves the file free.
    fn read(&mut self, slot: usize) -> Result<(), Refusal> {
        let file = FIRST + slot as FileNumber;
        let length = self.raw.len(file).map_err(failed)?;
        let mut bytes = [0; UNIT];
        if length >= UNIT as u64 {
            self.raw.read(file, 0, &mut bytes).map_err(failed)?;
        }
        let number = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
        let layout = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let sealed = bytes[16..20] == checksum(&bytes[..16]).to_le_bytes()
            && bytes[20..].iter().all(|&byte| byte == 0);
        let ours = bytes[..8] == MAGIC[..8] && (sealed || self.seeded(Seed::UncheckedUnit));
        let found = if length == 0 {
            Slot::Empty
        } else if !ours || number < FIRST {
            Slot::Stale
        } else if layout != 1 {
            return Err(Refusal::UnsupportedFormat { version: layout });
        } else if self.slots.contains(&Slot::Holds(number)) {
            let reason = "two pool files hold one file number";
            return Err(Refusal::CannotRecover(reason.into()));
        } else {
            Slot::Holds(number)
        };
        self.slots.push(found);
        Ok(())
    }

    fn place(&mut self, file: FileNumber) -> Result<(FileNumber, u64), FileRefusal> {
        if file < FIRST {
            return Ok((file, 0));
        }
        let held = self
            .slots
            .iter()
            .position(|&slot| slot == Slot::Holds(file));
        let raw = FIRST + held.ok_or(FileRefusal::NotFound)? as FileNumber;
        if self.seeded(Seed::ExtraCall) {
            self.raw.len(raw)?;
        }
        Ok((raw, UNIT as u64))
    }

    /// Gives the store a numbered file: a free pool file, empty, then its unit, flushed.
    /// Returns false when no pool file is free.
    fn give(&mut self, number: FileNumber) -> Result<bool, FileRefusal> {
        if self.slots.contains(&Slot::Holds(number)) {
            return Ok(true);
        }
        let free = |want: Slot| self.slots.iter().position(|&slot| slot == want);
        let mut slot = free(Slot::Empty).or_else(|| free(Slot::Stale));
        if self.seeded(Seed::ReusesHeld) {
            slot = Some(0);
        }
        let Some(slot) = slot else {
            return Ok(false);
        };
        let file = FIRST + slot as FileNumber;
        if self.slots[slot] != Slot::Empty {
            // A unit written before this truncate is flushed could outlive it, over old bytes.
            self.raw.truncate(file, 0)?;
            if !self.seeded(Seed::UnitOverStaleBytes) {
                self.raw.flush(file)?;
            }
        }
        self.slots[slot] = Slot::Stale;
        self.raw.write(file, 0, &unit(number))?;
        if !self.seeded(Seed::UnflushedUnit) {
            self.raw.flush(file)?;
        }
        self.slots[slot] = Slot::Holds(number);
        Ok(true)
    }

    /// Takes back a finished file: emptied and flushed, its pool file is free.
    fn take_back(&mut self, number: FileNumber) -> Result<(), FileRefusal> {
        let Some(slot) = self
            .slots
            .iter()
            .position(|&slot| slot == Slot::Holds(number))
        else {
            return Ok(());
        };
        let file = FIRST + slot as FileNumber;
        if self.seeded(Seed::FreedByUnit) {
            self.raw.write(file, 0, &[0; UNIT])?;
        } else {
            self.raw.truncate(file, 0)?;
        }
        self.raw.flush(file)?;
        self.slots[slot] = Slot::Empty;
        Ok(())
    }
}

impl<F: FileLayer> Pool<F> {
    pub(crate) fn new(raw: F, piece: usize) -> Self {
        Self(Rc::new(RefCell::new(State {
            raw,
            slots: Vec::new(),
            piece,
            #[cfg(test)]
            seed: Seed::Sound,
        })))
    }

    #[cfg(test)]
    pub(crate) fn seed(&self, seed: Seed) {
        self.0.borrow_mut().seed = seed;
    }

    /// The inventory at open: reads the unit of every pool file not yet read, up to `files`.
    pub(crate) fn scan(&self, files: usize) -> Result<(), Refusal> {
        let mut pool = self.0.borrow_mut();
        for slot in pool.slots.len()..files {
            pool.read(slot)?;
        }
        Ok(())
    }

    /// Serves the store's file requests after an operation the store accepted. Its writer
    /// check passed in that call and nothing has run since, so this host holds the writer's
    /// claim. After a refusal it prepares no file. Returns how many pool files it lacked.
    pub(crate) fn after<T>(
        &self,
        accepted: &Result<T, Refusal>,
        finished: &[FileNumber],
        needed: &[FileNumber],
    ) -> Result<u32, Refusal> {
        let mut pool = self.0.borrow_mut();
        if accepted.is_err() && !pool.seeded(Seed::Unclaimed) {
            return Ok(0);
        }
        let mut short = 0;
        for &number in finished {
            pool.take_back(number).map_err(failed)?;
        }
        for &number in needed {
            short += u32::from(!pool.give(number).map_err(failed)?);
        }
        Ok(short)
    }

    /// An open: the inventory, the reserved first log, the store's open, then its requests.
    pub(crate) fn open<H: Host<Files = Self> + 'static>(
        &self,
        dir: &WebDirectory<H>,
        files: usize,
        epoch: Epoch,
    ) -> Result<(WebStore<Self>, Result<u32, Refusal>), OpenFailure> {
        self.scan(files)?;
        if let Some(first) = dir.bootstrap_file(Path::new(""))? {
            self.0.borrow_mut().give(first).map_err(failed)?;
        }
        let store = dir.open_checked(Path::new(""), epoch)?;
        let served = self.after(&Ok(()), store.finished(), store.needed());
        Ok((store, served))
    }

    /// A destroy takes back every numbered file once the empty manifest is flushed.
    pub(crate) fn destroy<H: Host<Files = Self>>(
        &self,
        dir: &WebDirectory<H>,
        files: usize,
    ) -> Result<Result<u32, Refusal>, Refusal> {
        self.scan(files)?;
        let requests: Requests = dir.destroy_checked(Path::new(""))?;
        Ok(self.after(&Ok(()), requests.finished(), &[]))
    }
}

impl<F> FileInventory for Pool<F> {
    fn present(&self) -> Vec<FileNumber> {
        let mut present = Vec::from([0, 1]);
        for slot in &self.0.borrow().slots {
            if let Slot::Holds(number) = slot {
                present.push(*number);
            }
        }
        present
    }
}

impl<F: FileLayer> FileLayer for Pool<F> {
    fn len(&mut self, file: FileNumber) -> Result<u64, FileRefusal> {
        let mut pool = self.0.borrow_mut();
        let (raw, shift) = pool.place(file)?;
        Ok(pool.raw.len(raw)?.saturating_sub(shift))
    }

    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), FileRefusal> {
        let mut pool = self.0.borrow_mut();
        let (raw, shift) = pool.place(file)?;
        pool.raw.read(raw, at + shift, out)
    }

    fn write(&mut self, file: FileNumber, at: u64, mut bytes: &[u8]) -> Result<(), FileRefusal> {
        let mut pool = self.0.borrow_mut();
        let (raw, shift) = pool.place(file)?;
        let mut at = at + shift;
        loop {
            let cut = if bytes.len() > pool.piece && pool.seeded(Seed::UnalignedPieces) {
                pool.piece
            } else if bytes.len() > pool.piece {
                pool.piece - (at % UNIT as u64) as usize
            } else {
                bytes.len()
            };
            pool.raw.write(raw, at, &bytes[..cut])?;
            bytes = &bytes[cut..];
            if bytes.is_empty() {
                return Ok(());
            }
            at += cut as u64;
        }
    }

    fn truncate(&mut self, file: FileNumber, length: u64) -> Result<(), FileRefusal> {
        let mut pool = self.0.borrow_mut();
        let (raw, shift) = pool.place(file)?;
        pool.raw.truncate(raw, length + shift)
    }

    fn flush(&mut self, file: FileNumber) -> Result<(), FileRefusal> {
        let mut pool = self.0.borrow_mut();
        let (raw, _) = pool.place(file)?;
        pool.raw.flush(raw)
    }
}
