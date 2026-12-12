//! Versioned, streaming XR sessions. Each complete record survives an interrupted launch.
use crate::XrInput;
use exact_game_core::Data;
use exact_game_data::{Reader, Writer};
use std::io::{self, ErrorKind::InvalidData, Read, Write};

const MAGIC: &[u8; 8] = b"ExactXR\x01";
const MAX_RECORD: usize = 4096;
/// Stop at a reproducible prefix instead of overwriting the initial state.
pub const MAX_FRAMES: usize = 108_000;

#[derive(Debug, Clone, PartialEq, Data)]
pub struct Frame {
    pub time: i64,
    pub input: XrInput,
    pub focused: bool,
    /// Changes on every focus transition, including a loss between two updates.
    pub epoch: u64,
    /// Game-defined progress markers after the update.
    pub tick: u64,
    pub digest: Option<u64>,
    #[data(owned)]
    pub scene: String,
}

#[derive(Default)]
struct Progress {
    previous: Option<i64>,
    frames: usize,
}
impl Progress {
    fn accept(&mut self, f: &Frame) -> io::Result<()> {
        if self.frames >= MAX_FRAMES || self.previous.is_some_and(|t| t >= f.time) {
            return Err(io::Error::new(InvalidData, "invalid XR timeline"));
        }
        f.input
            .validate()
            .map_err(|e| io::Error::new(InvalidData, e))?;
        self.previous = Some(f.time);
        self.frames += 1;
        Ok(())
    }
}
fn write<T: Data>(out: &mut impl Write, value: &T) -> io::Result<()> {
    let mut w = Writer::new();
    value.encode(&mut w);
    let bytes = w.into_bytes();
    if bytes.len() > MAX_RECORD {
        return Err(InvalidData.into());
    }
    let mut block = [0u8; MAX_RECORD + 4];
    block[..4].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
    block[4..4 + bytes.len()].copy_from_slice(&bytes);
    out.write_all(&block[..4 + bytes.len()])
}
fn read<T: Data>(source: &mut impl Read) -> io::Result<Option<T>> {
    let mut size = [0; 4];
    if source.read(&mut size[..1])? == 0 {
        return Ok(None);
    }
    source.read_exact(&mut size[1..])?;
    let n = u32::from_le_bytes(size) as usize;
    if n > MAX_RECORD {
        return Err(InvalidData.into());
    }
    let mut bytes = vec![0; n];
    source.read_exact(&mut bytes)?;
    let mut r = Reader::new(&bytes);
    let value = T::decode(&mut r).map_err(|_| InvalidData)?;
    r.finish().map_err(|_| InvalidData)?;
    Ok(Some(value))
}

pub struct Recording<W> {
    out: W,
    progress: Progress,
}
impl<W: Write> Recording<W> {
    pub fn new(mut out: W, application: &str, build: &str) -> io::Result<Self> {
        out.write_all(MAGIC)?;
        write(&mut out, &application.to_owned())?;
        write(&mut out, &build.to_owned())?;
        Ok(Self {
            out,
            progress: Progress::default(),
        })
    }
    pub fn append(&mut self, frame: &Frame) -> io::Result<()> {
        self.progress.accept(frame)?;
        write(&mut self.out, frame)
    }
}

pub struct Replay<R> {
    source: R,
    progress: Progress,
    pub build: String,
}
impl<R: Read> Replay<R> {
    pub fn new(mut source: R, application: &str) -> io::Result<Self> {
        let mut magic = [0; 8];
        source.read_exact(&mut magic)?;
        if &magic != MAGIC || read::<String>(&mut source)?.as_deref() != Some(application) {
            return Err(io::Error::new(InvalidData, "incompatible XR recording"));
        }
        let build = read(&mut source)?.ok_or(InvalidData)?;
        Ok(Self {
            source,
            progress: Progress::default(),
            build,
        })
    }
    pub fn next_frame(&mut self) -> io::Result<Option<Frame>> {
        let frame = read(&mut self.source)?;
        if let Some(f) = &frame {
            self.progress.accept(f)?
        }
        Ok(frame)
    }
}
