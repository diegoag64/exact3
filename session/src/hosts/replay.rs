use super::*;

pub(super) struct ReplayLaunch {
    pub hosts: Arc<Hosts>,
    pub carrier: String,
    pub app: PathBuf,
    pub scratch: PathBuf,
}

impl ReplayLaunch {
    pub(super) fn candidate(
        &self,
        live: &Launched,
    ) -> Result<(tempfile::TempDir, Launched), String> {
        std::fs::create_dir_all(&self.scratch).map_err(|e| e.to_string())?;
        let scratch = candidate_dir(&self.scratch).map_err(|e| e.to_string())?;
        let dir = scratch.path().join(&self.carrier);
        if let Some(candidate) = live.replay_copy(&dir)? {
            return Ok((scratch, Launched::Plain(candidate)));
        }
        let mut candidate = self.hosts.launch_resident(&self.carrier, &self.app, &dir)?;
        match candidate.send(Record::Relaunch).result {
            Ok(Answered::Relaunched) => Ok((scratch, candidate)),
            result => {
                candidate.send(Record::Close);
                match result {
                    Err(diagnostic) => Err(diagnostic.message),
                    result => Err(format!("The candidate did not relaunch: {result:?}")),
                }
            }
        }
    }
}

/// A carrier may take its session id from this directory's name, and the iOS
/// one does: the name is ASCII letters, digits and hyphens, at most 40.
fn candidate_dir(scratch: &Path) -> std::io::Result<tempfile::TempDir> {
    tempfile::Builder::new()
        .prefix("replay-")
        .tempdir_in(scratch)
}

#[cfg(test)]
#[test]
fn a_candidate_directory_name_is_a_session_id() {
    let scratch = tempfile::tempdir().unwrap();
    let candidate = candidate_dir(scratch.path()).unwrap();
    let name = candidate.path().file_name().unwrap().to_str().unwrap();
    let valid = name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    assert!(valid && name.len() <= 40, "{name}");
}
