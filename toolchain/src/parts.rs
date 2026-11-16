use crate::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
pub fn parts_for(usage: Use) -> &'static [&'static str] {
    match usage {
        Use::Hostless => &[],
        Use::WebBuild => &[],
        Use::Browser => &["javascript", "browser"],
    }
}
pub fn install_parts(
    f: &Fetch,
    core: &Manifest,
    usage: Use,
    requested: &[&str],
) -> Result<BTreeMap<String, Installed>> {
    if requested != parts_for(usage) {
        return Err(refuse(
            "toolchain.unused-part",
            "fetch only the parts required by this operation",
        ));
    }
    validate_manifest(core, &f.target)?;
    if core.component != Component::Core {
        return Err(refuse(
            "toolchain.manifest-mismatch",
            "parts must be pinned by the core manifest",
        ));
    }
    // Admit the whole requested set before contacting the origin.
    for name in requested {
        if !core.parts.contains_key(*name) {
            return Err(refuse(
                "toolchain.unpinned-part",
                format!("{name} has no hash in the core manifest"),
            ));
        }
    }
    let mut installed = BTreeMap::new();
    for name in requested {
        let part = &core.parts[*name];
        let f = Fetch {
            hash: part.sha256.clone(),
            ..f.clone()
        };
        let started = std::time::Instant::now();
        let result = install(&f)?;
        let m = manifest(&result.directory)?;
        let component = if *name == "javascript" {
            Component::Javascript
        } else {
            Component::Browser
        };
        if m.component != component
            || m.commit != core.commit
            || cache::archive_bytes(&result.directory)? != part.archive_bytes
        {
            return Err(refuse(
                "toolchain.part-mismatch",
                format!("{name} differs from its core declaration"),
            ));
        }
        eprintln!(
            "toolchain: part={name} fetched_bytes={} elapsed_ns={}",
            result.fetched_bytes,
            started.elapsed().as_nanos()
        );
        installed.insert(name.to_string(), result);
    }
    Ok(installed)
}
pub fn part_directories(f: &Fetch, core: &Manifest) -> BTreeMap<String, PathBuf> {
    core.parts
        .iter()
        .map(|(name, p)| (name.clone(), f.cache.join(&p.sha256)))
        .collect()
}
