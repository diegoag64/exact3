use super::{Command, Record, WORKSPACE};
use crate::process::tail;
use std::{
    collections::HashSet,
    ffi::OsStr,
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const OWNED: &str = ".exact-hourly-logs";
const REVISIONS: usize = 8;
const MIB: usize = 1024 * 1024;
const FILE_LIMIT: usize = 16 * MIB;
const HEAD: usize = 4 * MIB;

#[derive(Clone, Debug, Default)]
pub(super) struct Capture {
    spool: Option<Arc<Mutex<fs::File>>>,
    bytes: Option<Result<Range<u64>, String>>,
}

pub(super) fn start_capture(commands: &mut [Command]) -> io::Result<()> {
    // One anonymous file holds the failed rows until the record is ready to publish.
    let spool = Arc::new(Mutex::new(tempfile::tempfile()?));
    for command in commands {
        command.capture.spool = Some(Arc::clone(&spool));
    }
    Ok(())
}

impl Capture {
    pub(super) fn save(&mut self, output: &str) {
        let Some(spool) = &self.spool else { return };
        self.bytes = Some(
            (|| -> io::Result<_> {
                let mut spool = spool.lock().unwrap();
                let start = spool.seek(SeekFrom::End(0))?;
                write_output(&mut spool, output)?;
                Ok(start..spool.stream_position()?)
            })()
            .map_err(|e| e.to_string()),
        );
    }

    fn publish(&self, file: &mut fs::File, fallback: &str) -> io::Result<()> {
        let Some(bytes) = &self.bytes else { return write_output(file, fallback) };
        let bytes = bytes.as_ref().map_err(|error| io::Error::other(error.clone()))?;
        let mut spool = self.spool.as_ref().unwrap().lock().unwrap();
        spool.seek(SeekFrom::Start(bytes.start))?;
        let length = bytes.end - bytes.start;
        if io::copy(&mut (&mut *spool).take(length), file)? != length {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "incomplete hourly log"));
        }
        Ok(())
    }
}

fn write_output(file: &mut fs::File, output: &str) -> io::Result<()> {
    if output.len() <= FILE_LIMIT {
        return file.write_all(output.as_bytes());
    }
    let head = output.floor_char_boundary(HEAD);
    let mut tail = output.len() - (FILE_LIMIT - HEAD);
    loop {
        let notice = format!("\n... {} bytes dropped ...\n", tail - head);
        let next = output.ceil_char_boundary(output.len() - (FILE_LIMIT - HEAD - notice.len()));
        if next == tail {
            file.write_all(&output.as_bytes()[..head])?;
            file.write_all(notice.as_bytes())?;
            return file.write_all(&output.as_bytes()[tail..]);
        }
        tail = next;
    }
}

fn filename(command: &Command) -> String {
    if let Some(unit) = command.units.first() {
        // Copy-row ids include their table path. Keep each log in the revision directory.
        let unit = unit.replace('%', "%25").replace('/', "%2F");
        return format!("{unit}.log");
    }
    let index = WORKSPACE.iter().position(|&check| check == command.command).unwrap();
    format!("@workspace-{}.log", ["test", "clippy", "fmt"][index])
}

pub(super) fn publish(directory: &Path, record: &mut Record) -> Result<PathBuf, String> {
    let log_error = |e| format!("hourly-log: {}: {e}", directory.display());
    fs::create_dir_all(directory).map_err(log_error)?;
    // Worktrees may share this cache. Serialize publication and retention there.
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(".records.lock"))
        .map_err(log_error)?;
    lock.lock().map_err(log_error)?;
    let stem = record
        .subset
        .as_ref()
        .map_or_else(|| record.revision.clone(), |subset| subset.record_stem(&record.revision));
    let path = directory.join(format!("{stem}.json"));
    let files = directory.join(&stem);
    save(&files, &stem, record).map_err(log_error)?;
    for command in &mut record.commands {
        command.capture = Capture::default();
    }
    crate::write_json(&path, record)?;
    if record.subset.is_none() {
        let keep: HashSet<_> = record
            .commands
            .iter()
            .filter_map(|command| command.log_file.as_deref()?.file_name())
            .collect();
        remove_logs(&files, &keep).map_err(log_error)?;
        prune(directory, &path).map_err(log_error)?;
    }
    Ok(path)
}

fn save(files: &Path, stem: &str, record: &mut Record) -> io::Result<()> {
    if !record.commands.iter().any(failed) {
        return Ok(());
    }
    match fs::create_dir(files) {
        Ok(()) => {
            fs::File::create(files.join(OWNED))?;
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && owned(files)? => {}
        Err(e) => return Err(e),
    }
    for command in record.commands.iter_mut().filter(|command| failed(command)) {
        let name = filename(command);
        let mut file = tempfile::NamedTempFile::new_in(files)?;
        command
            .capture
            .publish(file.as_file_mut(), command.log_tail.as_deref().unwrap_or_default())?;
        file.persist(files.join(&name))?;
        command.log_file = Some(Path::new(stem).join(name));
    }
    Ok(())
}

fn failed(command: &Command) -> bool {
    matches!(command.status.as_str(), "failed" | "timed-out")
}

fn owned(files: &Path) -> io::Result<bool> {
    let check = || -> io::Result<bool> {
        Ok(fs::symlink_metadata(files)?.is_dir()
            && fs::symlink_metadata(files.join(OWNED))?.is_file())
    };
    match check() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        result => result,
    }
}

fn remove_logs(files: &Path, keep: &HashSet<&OsStr>) -> io::Result<()> {
    if !owned(files)? {
        return Ok(());
    }
    let mut empty = true;
    for entry in fs::read_dir(files)? {
        let entry = entry?;
        if entry.file_name() == OWNED {
            continue;
        }
        if entry.path().extension() == Some(OsStr::new("log"))
            && entry.file_type()?.is_file()
            && !keep.contains(entry.file_name().as_os_str())
        {
            fs::remove_file(entry.path())?;
        } else {
            empty = false;
        }
    }
    if empty {
        fs::remove_file(files.join(OWNED))?;
        fs::remove_dir(files)?;
    }
    Ok(())
}

fn prune(directory: &Path, current: &Path) -> io::Result<()> {
    let mut records = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let revision = path.file_stem().and_then(OsStr::to_str).unwrap_or_default();
        if path.extension() == Some(OsStr::new("json"))
            && matches!(revision.len(), 40 | 64)
            && revision.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && entry.file_type()?.is_file()
        {
            records.push((path == current, entry.metadata()?.modified()?, path));
        }
    }
    records.sort_unstable();
    for (_, _, path) in records.into_iter().rev().skip(REVISIONS) {
        let files = path.with_extension("");
        remove_logs(&files, &HashSet::new())?;
    }
    Ok(())
}

pub(super) const LOG_LIMIT: usize = 8000;

pub(super) fn failure_log(log: &str, prefix: &str) -> String {
    let end = tail(log, LOG_LIMIT - prefix.chars().count());
    let omitted = log.len() - end.len();
    if omitted == 0 {
        return format!("{prefix}{end}");
    }
    let pattern = r#"(?m)(?:^|: )(error[:\[])|^test [^\r\n]* (\.\.\. FAILED)\r?$|^(?:fatal:|\(fail\))|"level":"error"|panicked at"#;
    let Some(found) = regex::Regex::new(pattern).unwrap().captures(log) else {
        return format!("{prefix}{end}");
    };
    let hit = found.get(1).or_else(|| found.get(2)).or_else(|| found.get(0)).unwrap();
    if hit.start() >= omitted {
        return format!("{prefix}{end}");
    }
    let line_head = log[..hit.end()].rsplit('\n').next().unwrap();
    let start = hit.end() - tail(line_head, 256).len();
    // Only the last excerpt line can enter the original tail. Every character
    // copied there pushes the retained tail past that character.
    let cutoff = end.find('\n').map_or(log.len(), |newline| omitted + newline + 1);
    let mut kept = prefix.to_string();
    for line in log[start..cutoff].lines().take(3) {
        kept.extend(line.chars().take(512).chain(['\n']));
    }
    kept.push_str("… output omitted …\n");
    kept.push_str(&tail(&end, LOG_LIMIT - kept.chars().count()));
    kept
}
