use super::format::{checksum, damage, file_error, header, kind, u32_at, u64_at};
use exact_store_api::{Epoch, Refusal};
use exact_store_files::{FileLayer, FileNumber, Refusal as FileRefusal};

pub(crate) const MAX_BYTES: usize = 68 + 16 * 4;

#[derive(Clone, Copy)]
pub(crate) struct Manifest {
    pub(crate) generation: u64,
    pub(crate) epoch: Epoch,
    pub(crate) next: FileNumber,
    pub(crate) log: Option<FileNumber>,
}

fn decode(bytes: &[u8]) -> Option<(Manifest, bool)> {
    let count = u32_at(bytes, 52)? as usize;
    let end = 64 + count.min(16) * 4;
    if count > 16 || checksum(&[bytes.get(..end)?]) != u32_at(bytes, end)? {
        return None;
    }
    let manifest = Manifest {
        generation: u64_at(bytes, 16)?,
        epoch: u64_at(bytes, 24)?,
        next: u32_at(bytes, 32)?,
        log: (count == 1).then(|| u32_at(bytes, 56)).flatten(),
    };
    let supported = count <= 1
        && u32_at(bytes, 36)? == 0
        && u64_at(bytes, 40)? == 0
        && u32_at(bytes, 48)? == 0
        && u64_at(bytes, end - 8)? == 1;
    Some((manifest, supported))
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
    let Some((manifest, supported)) = decode(bytes) else {
        return Ok(Slot::Torn);
    };
    if !supported {
        return Err(Refusal::UnsupportedFormat { version: 1 });
    }
    if manifest.generation == 0
        || manifest.next <= manifest.log.unwrap_or(2)
        || manifest.log.is_some_and(|log| log < 2)
    {
        return Ok(Slot::Torn);
    }
    Ok(Slot::Valid(manifest))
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

pub(crate) fn publish(
    files: &mut impl FileLayer,
    slot: FileNumber,
    manifest: Manifest,
) -> Result<(), Refusal> {
    let mut bytes = header(1);
    bytes.extend(manifest.generation.to_le_bytes());
    bytes.extend(manifest.epoch.to_le_bytes());
    bytes.extend(manifest.next.to_le_bytes());
    bytes.extend([0; 16]);
    bytes.extend(u32::from(manifest.log.is_some()).to_le_bytes());
    if let Some(log) = manifest.log {
        bytes.extend(log.to_le_bytes());
    }
    bytes.extend(1u64.to_le_bytes());
    bytes.extend(checksum(&[&bytes]).to_le_bytes());
    files.write(slot, 0, &bytes).map_err(file_error)?;
    files.flush(slot).map_err(file_error)
}
