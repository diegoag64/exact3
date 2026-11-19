use super::format::{checksum, damage, file_error, header, kind, u32_at, u64_at};
use super::run;
use exact_store_api::{Epoch, Refusal};
use exact_store_files::{FileLayer, FileNumber, Refusal as FileRefusal};

pub(crate) const MAX_BYTES: usize = 68 + 16 * 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Manifest {
    pub(crate) generation: u64,
    pub(crate) epoch: Epoch,
    pub(crate) next: FileNumber,
    pub(crate) log: Option<FileNumber>,
    pub(crate) frozen: Option<FileNumber>,
    pub(crate) run: Option<run::File>,
    pub(crate) first: u64,
}

impl Manifest {
    pub(crate) fn destroyed(self) -> bool {
        self.first == 0
    }

    pub(crate) fn names(self, file: FileNumber) -> bool {
        self.log == Some(file)
            || self.frozen == Some(file)
            || self.run.is_some_and(|run| run.number == file)
    }
}

fn payload_end(bytes: &[u8]) -> Option<usize> {
    let count = u32_at(bytes, 52)? as usize;
    let end = 64 + count.min(16) * 4;
    (count <= 16
        && checksum(&[bytes.get(..end)?]) == u32_at(bytes, end)?
        && (bytes.len() != MAX_BYTES || bytes[end + 4..].iter().all(|&byte| byte == 0)))
    .then_some(end)
}

fn decode(bytes: &[u8], end: usize) -> Option<Manifest> {
    let count = (end - 64) / 4;
    let run_number = u32_at(bytes, 36)?;
    let run_length = u64_at(bytes, 40)?;
    let run_checksum = u32_at(bytes, 48)?;
    let run = (run_number != 0).then_some(run::File {
        number: run_number,
        length: run_length,
        checksum: run_checksum,
    });
    let state = Manifest {
        generation: u64_at(bytes, 16)?,
        epoch: u64_at(bytes, 24)?,
        next: u32_at(bytes, 32)?,
        log: match count {
            1 => Some(u32_at(bytes, 56)?),
            2 => Some(u32_at(bytes, 60)?),
            _ => None,
        },
        frozen: if count == 2 {
            Some(u32_at(bytes, 56)?)
        } else {
            None
        },
        run,
        first: u64_at(bytes, end - 8)?,
    };
    if state.generation == 0
        || state.next < 3
        || state.log.is_some_and(|file| file < 2 || file >= state.next)
        || state
            .frozen
            .is_some_and(|file| file < 2 || Some(file) >= state.log)
        || run.is_some_and(|run| {
            run.number < 2
                || run.number >= state.next
                || Some(run.number) == state.log
                || Some(run.number) == state.frozen
                || run.length < 52
        })
        || (run.is_none() && (run_length != 0 || run_checksum != 0 || state.first > 1))
        || (state.log.is_none() && run.is_some())
        || (state.destroyed() && (state.epoch != 0 || state.log.is_some()))
    {
        return None;
    }
    Some(state)
}

enum Slot {
    Valid(Manifest),
    Torn,
    Foreign,
}

fn read(files: &mut impl FileLayer, slot: FileNumber) -> Result<Slot, Refusal> {
    let extent = match files.len(slot) {
        Err(FileRefusal::NotFound) => return Ok(Slot::Torn),
        length => length.map_err(file_error)?,
    };
    let mut bytes = [0; MAX_BYTES];
    let bytes = &mut bytes[..extent.min(MAX_BYTES as u64) as usize];
    if bytes.is_empty() {
        return Ok(Slot::Torn);
    }
    files.read(slot, 0, bytes).map_err(file_error)?;
    if extent <= MAX_BYTES as u64 && bytes.iter().all(|&byte| byte == 0) {
        return Ok(Slot::Torn);
    }
    match kind(bytes) {
        Ok(1) => {}
        Err(Refusal::NotAByteStore) => return Ok(Slot::Foreign),
        Ok(_) | Err(Refusal::CannotRecover(_)) => return Ok(Slot::Torn),
        Err(error) => return Err(error),
    }
    let Some(end) = payload_end(bytes).filter(|_| extent <= MAX_BYTES as u64) else {
        return Ok(Slot::Torn);
    };
    if end > 64 + 2 * 4 {
        return Err(Refusal::UnsupportedFormat { version: 1 });
    }
    Ok(decode(bytes, end).map_or(Slot::Torn, Slot::Valid))
}

pub(crate) fn latest(
    files: &mut impl FileLayer,
) -> Result<Option<(FileNumber, Manifest)>, Refusal> {
    let a = read(files, 0)?;
    let b = read(files, 1)?;
    use Slot::*;
    match (a, b) {
        (Valid(a), Valid(b)) if a.generation > b.generation => Ok(Some((0, a))),
        (Valid(a), Valid(b)) if a.generation < b.generation => Ok(Some((1, b))),
        (Valid(_), Valid(_)) => Err(damage("manifest generations are tied")),
        (Valid(manifest), _) => Ok(Some((0, manifest))),
        (_, Valid(manifest)) => Ok(Some((1, manifest))),
        (Foreign, _) | (_, Foreign) => Err(Refusal::NotAByteStore),
        (Torn, Torn) => Ok(None),
    }
}

pub(crate) fn write(
    files: &mut impl FileLayer,
    slot: FileNumber,
    manifest: Manifest,
) -> Result<(), Refusal> {
    let mut bytes = header(1);
    bytes.extend(manifest.generation.to_le_bytes());
    bytes.extend(manifest.epoch.to_le_bytes());
    bytes.extend(manifest.next.to_le_bytes());
    let (run, length, footer) = manifest
        .run
        .map_or((0, 0, 0), |run| (run.number, run.length, run.checksum));
    bytes.extend(run.to_le_bytes());
    bytes.extend(length.to_le_bytes());
    bytes.extend(footer.to_le_bytes());
    let count = u32::from(manifest.log.is_some()) + u32::from(manifest.frozen.is_some());
    bytes.extend(count.to_le_bytes());
    for log in [manifest.frozen, manifest.log].into_iter().flatten() {
        bytes.extend(log.to_le_bytes());
    }
    bytes.extend(manifest.first.to_le_bytes());
    bytes.extend(checksum(&[&bytes]).to_le_bytes());
    bytes.resize(MAX_BYTES, 0);
    files.write(slot, 0, &bytes).map_err(file_error)
}
