//! The log and memtable of LLP 1172.026.004 and LLP 1172.026.004.000.

#![forbid(unsafe_code)]

mod format;
mod log;
mod manifest;

use exact_store_api::{
    validate_key, Batch, Durability, Epoch, Range, Refusal, Space, Store, StoreDirectory, Value,
};
use exact_store_files::{FileInventory, FileLayer, FileNumber};
use format::{boundary, damage, file_error};
use manifest::Manifest;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

pub trait Host {
    type Files: FileLayer + FileInventory;

    /// Acquires the directory's file handles. The host excludes simultaneous writers.
    fn files(&self, dir: &Path) -> Result<Self::Files, Refusal>;
    /// Claims this epoch for the lifetime of the file handles, or returns Busy
    /// if another live handle to the directory already claims it.
    fn claim_writer(&self, files: &mut Self::Files, epoch: Epoch) -> Result<(), Refusal>;
    /// Opens or creates the requested files before the store uses those handles.
    fn prepare(&self, files: &mut Self::Files, numbers: &[FileNumber]) -> Result<(), Refusal>;
    /// Removes the names durably and releases their handles.
    fn remove(&self, files: &mut Self::Files, numbers: &[FileNumber]) -> Result<(), Refusal>;
    fn busy(&self, dir: &Path) -> bool;
    fn allowance(&self, files: &Self::Files) -> Option<u64>;
}

pub struct WebDirectory<H> {
    host: H,
    #[cfg(test)]
    defect: checks::Defect,
}

impl<H> WebDirectory<H> {
    pub fn new(host: H) -> Self {
        Self {
            host,
            #[cfg(test)]
            defect: checks::Defect::None,
        }
    }
}

#[derive(Debug)]
pub struct OpenFailure {
    pub refusal: Refusal,
    pub during_repair: bool,
}

impl From<Refusal> for OpenFailure {
    fn from(refusal: Refusal) -> Self {
        Self {
            refusal,
            during_repair: false,
        }
    }
}

type Rows = BTreeMap<Vec<u8>, Value>;

pub struct WebStore<F> {
    files: RefCell<F>,
    live: FileNumber,
    log: log::Log,
    rows: Rows,
    epoch: Epoch,
    stopped: Option<Refusal>,
    allowance: Option<u64>,
    #[cfg(test)]
    defect: checks::Defect,
}

impl<H: Host> WebDirectory<H> {
    pub fn open_checked(
        &self,
        dir: &Path,
        epoch: Epoch,
    ) -> Result<WebStore<H::Files>, OpenFailure> {
        let mut files = self.host.files(dir)?;
        let present = files.present();
        let latest = manifest::latest(&mut files)?;
        let (mut slot, mut state) = match latest {
            Some((slot, state)) => (slot, state),
            None => {
                for &number in present.iter().filter(|&&number| number > 1) {
                    if files.len(number).map_err(file_error)? != 0 {
                        return Err(damage("neither manifest identifies the files").into());
                    }
                }
                (
                    1,
                    Manifest {
                        generation: 0,
                        epoch,
                        next: 3,
                        log: None,
                    },
                )
            }
        };
        let live = state.log.unwrap_or(state.next - 1);
        self.check_epoch(epoch, state.epoch)?;
        let claim = true;
        #[cfg(test)]
        let claim = claim && self.defect != checks::Defect::DuplicateWriter;
        if claim {
            self.host.claim_writer(&mut files, epoch)?;
        }
        let ended: Vec<_> = present
            .into_iter()
            .filter(|&number| number > 1 && number != live)
            .collect();
        if latest.is_some() {
            check_file_headers(&mut files, &ended, None)?;
            #[cfg(test)]
            if self.defect == checks::Defect::ExtraOpenLength {
                files.len(live).map_err(file_error)?;
            }
        }
        let head = log::head(&mut files, live, state.log.is_none())?;
        let (log, rows) = if let Some(head) = head {
            self.check_epoch(epoch, head.epoch)?;
            if epoch != state.epoch || state.log.is_none() {
                advance(state, epoch, Some(live))?;
            }
            log::recover(
                &mut files,
                live,
                &head,
                #[cfg(test)]
                self.defect,
            )?
        } else {
            if state.generation == 0 || epoch != state.epoch {
                state = advance(state, epoch, None)?;
                slot = self.publish(&mut files, slot, state)?;
            }
            advance(state, epoch, Some(live))?;
            self.host.prepare(&mut files, &[live])?;
            (log::initialize(&mut files, live, epoch)?, Rows::new())
        };
        if epoch != state.epoch || state.log.is_none() {
            self.publish(&mut files, slot, advance(state, epoch, Some(live))?)?;
        }
        if !ended.is_empty() {
            self.host.remove(&mut files, &ended)?;
        }
        Ok(WebStore {
            allowance: self.host.allowance(&files),
            files: RefCell::new(files),
            live,
            log,
            rows,
            epoch,
            stopped: None,
            #[cfg(test)]
            defect: self.defect,
        })
    }

    fn check_epoch(&self, requested: Epoch, recorded: Epoch) -> Result<(), Refusal> {
        #[cfg(test)]
        if self.defect == checks::Defect::LowerEpoch {
            return Ok(());
        }
        fence(requested, recorded)
    }

    fn publish(
        &self,
        files: &mut H::Files,
        prev: FileNumber,
        state: Manifest,
    ) -> Result<FileNumber, Refusal> {
        let slot = 1 - prev;
        #[cfg(test)]
        let slot = if self.defect == checks::Defect::OverwriteManifest && state.generation > 2 {
            prev
        } else {
            slot
        };
        self.host.prepare(files, &[slot])?;
        manifest::publish(files, slot, state)?;
        Ok(slot)
    }
}

fn advance(state: Manifest, epoch: Epoch, log: Option<FileNumber>) -> Result<Manifest, Refusal> {
    let generation = state.generation.checked_add(1).ok_or(Refusal::Full)?;
    Ok(Manifest {
        generation,
        epoch,
        log,
        ..state
    })
}

fn fence(requested: Epoch, recorded: Epoch) -> Result<(), Refusal> {
    if requested < recorded {
        return Err(Refusal::Superseded {
            requested,
            recorded,
        });
    }
    Ok(())
}

impl<H: Host> StoreDirectory for WebDirectory<H> {
    type Handle = WebStore<H::Files>;

    fn open(&self, dir: &Path, epoch: Epoch) -> Result<Self::Handle, Refusal> {
        self.open_checked(dir, epoch)
            .map_err(|failure| failure.refusal)
    }

    fn close(&self, _: Self::Handle) -> Result<(), Refusal> {
        Ok(())
    }

    fn destroy(&self, dir: &Path) -> Result<(), Refusal> {
        if self.host.busy(dir) {
            return Err(Refusal::Busy);
        }
        let mut files = self.host.files(dir)?;
        let present = files.present();
        let reserved = manifest::latest(&mut files)?
            .and_then(|(_, state)| state.log.is_none().then_some(state.next - 1));
        check_file_headers(&mut files, &present, reserved)?;
        self.host.remove(&mut files, &present)
    }
}

fn check_file_headers(
    files: &mut impl FileLayer,
    present: &[FileNumber],
    reserved: Option<FileNumber>,
) -> Result<(), Refusal> {
    for &number in present.iter().filter(|&&number| number > 1) {
        let length = files.len(number).map_err(file_error)?;
        if length == 0 {
            continue;
        }
        let reserved_unit = reserved == Some(number) && length <= format::UNIT;
        let cap = if reserved_unit { format::UNIT } else { 16 };
        let mut header = [0; format::UNIT as usize];
        let header = &mut header[..length.min(cap) as usize];
        files.read(number, 0, header).map_err(file_error)?;
        if reserved_unit && header.iter().all(|&byte| byte == 0) {
            continue;
        }
        format::kind(header)?;
    }
    Ok(())
}

fn apply<'a>(rows: &mut Rows, entries: impl IntoIterator<Item = (&'a [u8], Option<&'a [u8]>)>) {
    for (key, value) in entries {
        if let Some(value) = value {
            rows.insert(key.to_vec(), value.to_vec());
        } else {
            rows.remove(key);
        }
    }
}

impl<F: FileLayer> WebStore<F> {
    fn append(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        let files = self.files.get_mut();
        let (_, manifest) =
            manifest::latest(files)?.ok_or_else(|| damage("neither manifest is valid"))?;
        fence(self.epoch, manifest.epoch)?;
        if manifest.epoch != self.epoch || manifest.log != Some(self.live) {
            return Err(damage("writer no longer matches the live manifest"));
        }
        #[cfg(test)]
        if self.defect == checks::Defect::ExtraRead {
            files.len(self.live).map_err(file_error)?;
        }
        let number = self.log.number.checked_add(1).ok_or(Refusal::Full)?;
        let (bytes, crc) = log::encode(batch, &self.log, number);
        let end = self
            .log
            .end
            .checked_add(bytes.len() as u64)
            .ok_or(Refusal::Full)?;
        let strict = durability == Durability::Strict;
        let (next, through) = if strict {
            (boundary(end)?, number)
        } else {
            (end, self.log.through)
        };
        #[cfg(test)]
        if self.defect == checks::Defect::ApplyBeforeWrite {
            apply(&mut self.rows, batch.entries());
        }
        files
            .write(self.live, self.log.end, &bytes)
            .map_err(file_error)?;
        let flush = strict;
        #[cfg(test)]
        let flush = flush && self.defect != checks::Defect::EarlyAck;
        if flush {
            files.flush(self.live).map_err(file_error)?;
        }
        self.log = log::Log {
            end: next,
            number,
            through,
            previous: crc,
        };
        apply(&mut self.rows, batch.entries());
        Ok(())
    }
}

impl<F: FileLayer> Store for WebStore<F> {
    fn get(&self, key: &[u8]) -> Result<Option<Value>, Refusal> {
        validate_key(key)?;
        Ok(self.rows.get(key).cloned())
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Value>>, Refusal> {
        keys.iter().map(|key| self.get(key)).collect()
    }

    fn range(
        &self,
        range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), Refusal> {
        if !range.has_entries()? {
            return Ok(());
        }
        let mut rows = self.rows.range::<[u8], _>((range.lo, range.hi));
        let reverse = range.reverse;
        #[cfg(test)]
        let reverse = reverse && self.defect != checks::Defect::ForwardOnly;
        for _ in 0..range.limit {
            let entry = if reverse {
                rows.next_back()
            } else {
                rows.next()
            };
            match entry {
                Some((key, value)) if visit(key, value) => {}
                _ => break,
            }
        }
        Ok(())
    }

    fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        if let Some(refusal) = &self.stopped {
            #[cfg(test)]
            if self.defect == checks::Defect::ForgetRefusal {
                return Err(Refusal::HostFailure(
                    "open the store again after a refused commit".into(),
                ));
            }
            return Err(refusal.clone());
        }
        let result = self.append(batch, durability);
        #[cfg(test)]
        if self.defect == checks::Defect::Retry {
            return result;
        }
        self.stopped = result.as_ref().err().cloned();
        result
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        Ok(false)
    }

    fn space(&self) -> Result<Space, Refusal> {
        let mut files = self.files.try_borrow_mut().map_err(|_| Refusal::Busy)?;
        let mut disk = 0u64;
        for number in [0, 1, self.live] {
            match files.len(number) {
                Ok(length) => disk = disk.checked_add(length).ok_or(Refusal::Full)?,
                Err(exact_store_files::Refusal::NotFound) if number < 2 => {}
                Err(error) => return Err(file_error(error)),
            }
        }
        Ok(Space {
            disk,
            reclaimable: 0,
            allowance: self.allowance,
        })
    }
}

#[cfg(test)]
#[path = "../tests/checks/mod.rs"]
mod checks;
