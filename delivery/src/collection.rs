use super::*;
use crate::assets::PIN;
use crate::directory::is_leaf;
use std::collections::{BTreeMap, BTreeSet};
use std::io;

const PINNED_MANIFEST_LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Eq, PartialEq)]
struct RetentionCheckpoint {
    activation: u64,
    roots: BTreeMap<BlobDigest, u64>,
}

impl Delivery {
    pub fn prune_unreferenced(&mut self) -> Result<usize> {
        let checkpoint = {
            let _lock = self.transaction()?;
            self.retention_checkpoint()?
        };
        let root = Directory::open(&self.root)?;
        let releases = root.child("releases")?;
        #[cfg(test)]
        if let Some(hook) = &self.hooks.after_release_open {
            hook();
        }
        let blobs = root.child("blobs")?;
        let mut keep: BTreeSet<_> = blob_index(self.embedded_assets.entries())?
            .into_keys()
            .map(hex)
            .collect();
        for (&digest, &length) in &checkpoint.roots {
            let directory = releases
                .as_ref()
                .ok_or(Error::StaleRelease)?
                .child(hex(digest))?
                .ok_or(Error::StaleRelease)?;
            retain_manifest(&mut keep, &directory, digest, Some(length))?;
        }

        let trash = Transfer::new(&self.root)?;
        self.collect_temps(&trash)?;
        if let Some(releases) = &releases {
            let retired = trash.dir.ensure("releases")?;
            let names = releases.names()?;
            #[cfg(test)]
            if let Some(hook) = &self.hooks.after_release_listing {
                hook();
            }
            for name in names {
                let Some(digest) = name
                    .to_str()
                    .filter(|name| digest_name(name))
                    .and_then(crate::digest_hex::decode)
                else {
                    continue;
                };
                if checkpoint.roots.contains_key(&digest) {
                    continue;
                }
                let _lock = self.transaction()?;
                if self.retention_checkpoint()? != checkpoint {
                    return Err(Error::StaleRelease);
                }
                let directory = releases.child(&name)?.ok_or(Error::StaleRelease)?;
                let file = directory.open_file(PIN, true)?.ok_or(Error::StaleRelease)?;
                if let Some(_pin) = record::try_lock(file, false)? {
                    releases.rename(&name, &retired, &name)?;
                    releases.sync()?;
                } else {
                    retain_manifest(&mut keep, &directory, digest, None)?;
                }
            }
        }

        let Some(blobs) = blobs else {
            return Ok(0);
        };
        let mut removed = 0;
        for batch in blobs.names()?.chunks(32) {
            let _lock = self.transaction()?;
            if self.retention_checkpoint()? != checkpoint {
                return Err(Error::StaleRelease);
            }
            for name in batch {
                let Some(digest) = name.to_str().filter(|name| digest_name(name)) else {
                    continue;
                };
                if !keep.contains(digest) {
                    match blobs.unlink_file(name) {
                        Ok(()) => removed += 1,
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) => return Err(error.into()),
                    }
                }
            }
            blobs.sync()?;
        }
        Ok(removed)
    }

    fn collect_temps(&self, trash: &Transfer) -> Result<()> {
        let tmp = trash.parent();
        let retired = trash.dir.ensure("tmp")?;
        for name in tmp.names()? {
            let _lock = self.transaction()?;
            let lease = match tmp.child(&name) {
                Ok(Some(dir)) => match dir.open_file(PIN, true)? {
                    Some(file) => {
                        let Some(lease) = record::try_lock(file, false)? else {
                            continue;
                        };
                        Some(lease)
                    }
                    None => None,
                },
                Ok(None) => continue,
                Err(Error::Io(error)) if is_leaf(&error) => None,
                Err(error) => return Err(error),
            };
            match tmp.rename(&name, &retired, &name) {
                Ok(()) => tmp.sync()?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            drop(lease);
        }
        Ok(())
    }

    fn retention_checkpoint(&self) -> Result<RetentionCheckpoint> {
        // Use the durable selections even when a different binary is reading this store.
        let boot = self.boot_record()?;
        let mut roots = BTreeMap::new();
        for (digest, length) in boot
            .active
            .into_iter()
            .chain(boot.healthy)
            .map(|release| (release.id.manifest_sha256, release.manifest_bytes))
            .chain(
                self.read_stage_for(&boot)?
                    .map(|(stage, _)| (stage.id.manifest_sha256, stage.manifest_bytes)),
            )
        {
            if roots
                .insert(digest, length)
                .is_some_and(|old| old != length)
            {
                return Err(Error::ManifestLength);
            }
        }
        Ok(RetentionCheckpoint {
            activation: boot.activation,
            roots,
        })
    }
}

fn retain_manifest(
    keep: &mut BTreeSet<String>,
    directory: &Directory,
    digest: BlobDigest,
    signed_length: Option<u64>,
) -> Result<()> {
    let length = recorded_length(directory, PIN)?.ok_or(Error::ManifestLength)?;
    if signed_length.map_or(length > PINNED_MANIFEST_LIMIT, |signed| signed != length) {
        return Err(Error::ManifestLength);
    }
    let manifest = Delivery::manifest_in(directory, digest, length)?;
    keep.extend(manifest.assets.into_values().map(|blob| hex(blob.sha256)));
    Ok(())
}

fn digest_name(name: &str) -> bool {
    name.len() == 64
        && name
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}
