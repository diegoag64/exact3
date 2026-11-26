use super::*;
use exact_store_web::native::{replay, Replay};

pub(super) struct Log {
    pub stream: Group,
    pub logical: u64,
    pub last: u64,
    pub physical: u64,
    pub image: Vec<u8>,
    pub repair: Option<Replay>,
}
impl Log {
    pub fn new(b: &[u8]) -> Self {
        Self {
            stream: Group::default(),
            logical: UNIT as u64,
            physical: UNIT as u64,
            last: u64::from_le_bytes(b[24..32].try_into().unwrap()).saturating_sub(1),
            image: b.to_vec(),
            repair: None,
        }
    }
    pub fn load(b: &[u8]) -> Result<Self, Refusal> {
        let replay = replay(b)?;
        let mut l = Self::new(&replay.logical[..UNIT]);
        l.logical = replay.logical.len() as u64;
        l.physical = b.len() as u64;
        if let Some(&(at, n)) = replay.records.last() {
            l.last = commit_at(&replay.logical[at..at + n], at as u64)
                .ok_or_else(|| damage("invalid log record prefix"))?;
        }
        l.repair = Some(replay);
        Ok(l)
    }
    pub fn view(&self) -> &[u8] {
        self.repair.as_ref().map_or(&self.image, |r| &r.logical)
    }
    pub fn append(&mut self, file: &File, io: &mut Names, at: u64, b: &[u8]) -> io::Result<()> {
        let last = commit_at(b, at).ok_or(io::ErrorKind::InvalidData)?;
        let (offset, bytes) = self.stream.append(at, b);
        io.put(file, offset, &bytes)?;
        self.physical = offset + bytes.len() as u64;
        self.logical = at + b.len() as u64;
        self.last = last;
        Ok(())
    }
    pub fn cover(&mut self, file: &File, io: &mut Names) -> io::Result<()> {
        if let Some((at, bytes)) = self.stream.barrier() {
            io.put(file, at, &bytes)?;
            self.physical = at + bytes.len() as u64;
        }
        Ok(())
    }
    pub fn seal(&mut self, file: &File, io: &mut Names) -> io::Result<()> {
        if let Some((at, bytes)) = self.stream.seal(self.logical) {
            io.put(file, at, &bytes)?;
            self.physical = at + bytes.len() as u64;
            io.barrier(file)?;
        }
        Ok(())
    }
    pub fn rewrite(&mut self, file: &File, io: &mut Names) -> io::Result<()> {
        let r = self.repair.take().ok_or(io::ErrorKind::InvalidData)?;
        let mut first = self.image.clone();
        change_header(&mut first, 1, 2).map_err(data_error)?;
        io.put(file, 0, &first)?;
        self.physical = UNIT as u64;
        let limit = self.logical;
        let mut starts = r.group_starts.into_iter().skip(1).peekable();
        for (at, n) in r.records {
            if (at + n) as u64 > limit {
                break;
            }
            if starts.next_if_eq(&at).is_some() {
                self.cover(file, io)?;
            }
            self.append(file, io, at as u64, &r.logical[at..at + n])?;
        }
        self.cover(file, io)?;
        // The new root will witness this log. Include the large-group floor in its file sync.
        if let Some((at, b)) = self.stream.seal(self.logical) {
            io.put(file, at, &b)?;
            self.physical = at + b.len() as u64;
        }
        self.logical = limit;
        Ok(())
    }
}

// The engine's commit field can cross a continuation word.
fn commit_at(b: &[u8], at: u64) -> Option<u64> {
    let mut prefix = [0; 16];
    let mut i = 0;
    for (j, byte) in prefix.iter_mut().enumerate() {
        if j != 0 && (at + i as u64).is_multiple_of(UNIT as u64) {
            i += 8;
        }
        *byte = *b.get(i)?;
        i += 1;
    }
    Some(u64::from_le_bytes(prefix[8..].try_into().ok()?))
}
