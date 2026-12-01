//! Where a reading keeps the pipeline caches its cold launches save. The warm launch gives
//! those bytes to `with_trusted_pipeline_cache`, whose caller vouches that no other party
//! could have written them, so they are kept apart from the fixtures, which anyone who can
//! write the fixture directory can replace.
use rustix::fs::{Mode, OFlags};
use std::{fs::File, os::fd::OwnedFd, path::Path};

const NAME: &str = "saved-caches";

/// Opens the reading's own directory under `within`, which a cold launch makes for its
/// owner alone. It is opened without following a link, and what was opened is then held to
/// be this user's directory with no access for anyone else, so a directory or a link
/// another party put there is refused. Everything in it is reached through the result.
pub fn directory(within: &Path, create: bool) -> Result<OwnedFd, String> {
    let path = within.join(NAME);
    let refuse = |what: String| {
        let path = path.display();
        format!(
            "the reading's directory {path} {what}; fix: remove it and take the cold launch again"
        )
    };
    if create {
        match rustix::fs::mkdir(&path, Mode::RWXU) {
            Ok(()) | Err(rustix::io::Errno::EXIST) => {}
            Err(e) => return Err(refuse(format!("was not made ({e})"))),
        }
    }
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let opened = rustix::fs::open(&path, flags, Mode::empty())
        .map_err(|e| refuse(format!("was not opened ({e})")))?;
    let stat = rustix::fs::fstat(&opened).map_err(|e| refuse(format!("was not read ({e})")))?;
    if stat.st_uid != rustix::process::geteuid().as_raw() {
        return Err(refuse("belongs to another user".into()));
    }
    if Mode::from_raw_mode(stat.st_mode).intersects(Mode::RWXG | Mode::RWXO) {
        return Err(refuse("is open to others".into()));
    }
    Ok(opened)
}

/// Opens one saved cache in that directory, to write it whole or to read it, without
/// following a link in its place.
pub fn saved(directory: &OwnedFd, name: &str, write: bool) -> Result<File, String> {
    let access = if write {
        OFlags::WRONLY | OFlags::CREATE | OFlags::TRUNC
    } else {
        OFlags::RDONLY
    };
    let flags = access | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    rustix::fs::openat(directory, name, flags, Mode::RUSR | Mode::WUSR)
        .map(File::from)
        .map_err(|e| {
            format!(
                "saved pipeline cache {name} was not opened ({e}); fix: take the cold launch again"
            )
        })
}
