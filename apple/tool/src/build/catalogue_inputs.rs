use super::*;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::BTreeSet, ffi::OsStr, io, os::unix::fs::MetadataExt};

type Hash = [u8; 32];

// Files read across package boundaries that are not implied by the Rust dependency
// graph. Cargo target paths below also cover the sibling image and scene source trees.
fn declared_sources(package: &str) -> &'static [&'static str] {
    match package {
        "exact-apple-session" => &["apple/canvas/commands.rs", "apple/canvas/session.rs"],
        "exact-apple-inputs" => &[
            "apple/link_table.rs",
            "apple/transport/carrier.rs",
            "apple/transport/tests/bridge.rs",
        ],
        "exact-apple-transport" => &["apple/link_table.rs", "apple/transport/tests/bridge.rs"],
        "exact-apple-images" | "exact-apple-vectors" => &[
            "apple/src/observation.rs",
            "apple/src/revision.rs",
            "apple/src/snapshot.rs",
        ],
        "exact-engine-interim" => &["engine/calls/src/source.rs"],
        "exact-engine-images" => &["engine/interim/src/images.rs"],
        "exact-image-api" => &["engine/api/src/images.rs"],
        "exact-kernel" => &[
            "vendor/taffy/src/style/grid.rs",
            "vendor/taffy/src/style/grid/tracks.rs",
        ],
        "contract-lower" | "exact-scene" | "exact-scene-images" => &["kernel/tables/schema.json"],
        "contract" => &[
            "canvas/types.d.ts",
            "contract/lib/content.contract",
            "contract/lib/motion.contract",
            "contract/reference/docs/contract-grammar.md",
            "contract/reference/docs/recipes",
            "contract/reference/operations.txt",
            "kernel/tables/schema.json",
            "vendor/ibex/crates/ibex2/src/bindings/storage.d.ts",
        ],
        _ => &[],
    }
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    source: Option<String>,
    manifest_path: PathBuf,
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct Target {
    kind: Vec<String>,
    src_path: PathBuf,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    pkg: String,
    dep_kinds: Vec<Kind>,
}

#[derive(Deserialize)]
struct Kind {
    kind: Option<String>,
}

#[derive(Default)]
pub(super) struct Snapshot {
    files: BTreeMap<PathBuf, Option<FileState>>,
    listing: Option<(Vec<String>, String)>,
}

#[derive(PartialEq, Eq)]
struct FileState {
    identity: (u64, u64),
    changed: (i64, i64),
    modified: (i64, i64),
    size: u64,
}

fn file_state(path: &Path) -> io::Result<Option<FileState>> {
    match fs::metadata(path) {
        Ok(meta) => Ok(Some(FileState {
            identity: (meta.dev(), meta.ino()),
            changed: (meta.ctime(), meta.ctime_nsec()),
            modified: (meta.mtime(), meta.mtime_nsec()),
            size: meta.len(),
        })),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

impl Snapshot {
    pub(super) fn watch(&mut self, path: &Path) -> io::Result<()> {
        if !self.files.contains_key(path) {
            self.files.insert(path.to_owned(), file_state(path)?);
        }
        Ok(())
    }

    pub(super) fn verify(&self) -> Result<()> {
        if let Some((args, before)) = &self.listing {
            if run("git", args)? != *before {
                return Err("the archive source list changed; rerun its publisher".into());
            }
        }
        for (file, before) in &self.files {
            let after = file_state(file)
                .map_err(|error| format!("check archive input {}: {error}", file.display()))?;
            if after != *before {
                return Err(format!(
                    "archive input {} changed; rerun its publisher",
                    file.display()
                )
                .into());
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn watched(&self) -> usize {
        self.files.len()
    }
}

pub(super) struct Settings {
    pub(super) hash: Hash,
    pub(super) bypass: Option<&'static str>,
    sysroot: PathBuf,
    host: String,
}

#[cfg_attr(test, derive(Default))]
pub(super) struct Inputs {
    common: Hash,
    pub(super) bypass: Option<&'static str>,
    pub(super) snapshot: Snapshot,
    packages: BTreeMap<String, (Hash, BTreeSet<PathBuf>)>,
    covered: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    common_files: BTreeSet<PathBuf>,
    exempt: Vec<PathBuf>,
    targets: BTreeMap<String, Hash>,
}

fn cargo_metadata(recipe: &[String]) -> Result<Metadata> {
    let mut args = strings(&["metadata", "--locked", "--offline", "--format-version", "1"]);
    if let Some(manifest) = flag(recipe, "--manifest-path") {
        args.extend(strings(&["--manifest-path", manifest]));
    }
    // The release config is checked to contain only compiler and profile settings.
    for config in
        recipe_configs(recipe).filter(|config| *config != RELEASE_CONFIG && !only_rustflags(config))
    {
        args.extend(strings(&["--config", config]));
    }
    let mut metadata: Metadata =
        serde_json::from_str(&run("cargo", &args)?).map_err(|error| error.to_string())?;
    for package in &mut metadata.packages {
        for target in &mut package.targets {
            let path = &target.src_path;
            let normalized = audit::normalize(path);
            if path != &normalized && path.canonicalize().ok() == normalized.canonicalize().ok() {
                target.src_path = normalized;
            }
        }
    }
    Ok(metadata)
}

fn local_path<'a>(workspace: &Path, file: &'a Path) -> Option<&'a Path> {
    let relative = file.strip_prefix(workspace).ok()?;
    if relative
        .components()
        .any(|part| part == std::path::Component::ParentDir)
    {
        return None;
    }
    file.canonicalize()
        .ok()?
        .starts_with(workspace)
        .then_some(relative)
}

impl Inputs {
    pub(super) fn load(
        sdk: &str,
        packages: &BTreeSet<&str>,
        targets: &BTreeSet<&str>,
        recipes: &[Vec<String>],
        read: impl Fn(&Path) -> std::io::Result<Vec<u8>>,
    ) -> Result<Self> {
        let workspace = root();
        let snapshot = RefCell::new(Snapshot::default());
        let watch = |path: &Path| snapshot.borrow_mut().watch(path);
        let read_file = |path: &Path| {
            watch(path)?;
            read(path)
        };
        let cargo_home = cargo_home(&workspace);
        let Settings {
            hash: common,
            mut bypass,
            sysroot,
            host,
        } = settings(&workspace, sdk, &read_file, cargo_home.clone())?;
        let common_files = snapshot
            .borrow()
            .files
            .iter()
            .filter(|(_, state)| state.is_some())
            .map(|(path, _)| path.clone())
            .collect();
        let exempt = std::iter::once(sysroot.clone())
            .chain(cargo_home.map(|home| home.join("registry/src")))
            .filter_map(|directory| directory.canonicalize().ok())
            .collect();
        let representative = recipes.first().ok_or("Apple catalogue has no recipes")?;
        // Inline Rust flags select Rust code after dependency resolution.
        let resolution = |recipe: &[String]| {
            recipe_configs(recipe)
                .filter(|config| !only_rustflags(config))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let configs = resolution(representative);
        bypass = bypass.or_else(|| recipes.iter().find_map(|recipe| recipe_bypass(recipe)));
        if configs.iter().any(|config| config != RELEASE_CONFIG)
            || recipes.iter().any(|recipe| resolution(recipe) != configs)
        {
            bypass = bypass.or(Some("unkeyed recipe Cargo configuration"));
        }
        if bypass.is_some() {
            return Ok(Self {
                common,
                bypass,
                snapshot: snapshot.into_inner(),
                packages: BTreeMap::new(),
                covered: BTreeMap::new(),
                common_files,
                exempt,
                targets: BTreeMap::new(),
            });
        }
        let metadata = cargo_metadata(representative)?;
        let nodes: BTreeMap<_, _> = metadata
            .resolve
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), &node.deps))
            .collect();
        let mut roots = BTreeSet::new();
        let mut outside = BTreeSet::new();
        let mut local = BTreeMap::new();
        for package in metadata
            .packages
            .iter()
            .filter(|package| package.source.is_none())
        {
            match local_path(&workspace, &package.manifest_path).and_then(Path::parent) {
                Some(directory) => {
                    local.insert(directory, package);
                }
                None => {
                    outside.insert(package.id.as_str());
                }
            }
        }
        let owners: BTreeSet<_> = local.keys().copied().collect();
        let mut paths = BTreeMap::new();
        let mut required = BTreeMap::new();
        for (&owner, package) in &local {
            let mut inputs = BTreeSet::from([owner]);
            let mut files = vec![package.manifest_path.as_path()];
            inputs.extend(declared_sources(&package.name).iter().map(Path::new));
            // Vectors and image scene targets are declared in one crate and written in another.
            for target in &package.targets {
                if !target.kind.iter().any(|kind| {
                    matches!(
                        kind.as_str(),
                        "lib" | "rlib" | "staticlib" | "custom-build" | "proc-macro"
                    )
                }) {
                    continue;
                }
                let Some(path) = local_path(&workspace, &target.src_path) else {
                    outside.insert(package.id.as_str());
                    continue;
                };
                files.push(&target.src_path);
                if !path.starts_with(owner) {
                    let parent = path.parent().unwrap();
                    inputs.insert(
                        parent
                            .ancestors()
                            .find(|dir| owners.contains(dir))
                            .unwrap_or(parent),
                    );
                }
            }
            paths.insert(package.id.as_str(), inputs);
            required.insert(package.id.as_str(), files);
        }
        let registry: BTreeMap<_, _> = metadata
            .packages
            .iter()
            .filter(|package| package.source.is_some())
            .map(|package| (package.id.as_str(), package.manifest_path.parent().unwrap()))
            .collect();
        let mut registry_inputs = BTreeMap::new();
        let covered = RefCell::new(BTreeMap::<PathBuf, BTreeSet<PathBuf>>::new());
        let mut closures = BTreeMap::new();
        for package in packages {
            let id = metadata
                .packages
                .iter()
                .find(|candidate| candidate.name == *package && candidate.source.is_none())
                .ok_or_else(|| format!("missing archive package {package}"))?
                .id
                .as_str();
            let mut pending = vec![id];
            let mut selected = BTreeSet::new();
            let mut inputs = BTreeSet::<&Path>::new();
            while let Some(id) = pending.pop() {
                if !selected.insert(id) {
                    continue;
                }
                if outside.contains(id) {
                    bypass = bypass.or(Some("Cargo dependency or target outside the workspace"));
                }
                if let Some(paths) = paths.get(id) {
                    inputs.extend(paths.iter().copied());
                } else if !outside.contains(id) && !registry_inputs.contains_key(id) {
                    let directory = registry.get(id).ok_or("archive dependency lacks sources")?;
                    let read = |path: &Path| {
                        let data = read_file(path)?;
                        covered
                            .borrow_mut()
                            .entry(path.to_owned())
                            .or_default()
                            .insert(directory.to_path_buf());
                        Ok(data)
                    };
                    registry_inputs.insert(id, external_sources(directory, &read, &watch)?);
                }
                let deps = nodes.get(id).ok_or("missing archive dependency node")?;
                pending.extend(
                    deps.iter()
                        .filter(|dep| {
                            dep.dep_kinds
                                .iter()
                                .any(|kind| kind.kind.as_deref() != Some("dev"))
                        })
                        .map(|dep| dep.pkg.as_str()),
                );
            }
            roots.extend(inputs.iter().copied());
            closures.insert(package.to_string(), (selected, inputs));
        }
        let listing = source_list(&roots)?;
        let inputs = hash_sources(
            &workspace, &roots, &owners, &listing.1, &read_file, &covered,
        )?;
        snapshot.borrow_mut().listing = Some(listing);
        let covered = covered.into_inner();
        if closures.values().any(|(selected, _)| {
            selected
                .iter()
                .filter_map(|id| required.get(id))
                .flatten()
                .any(|file| !covered.contains_key(*file))
        }) {
            bypass = bypass.or(Some("Cargo dependency or target absent from keyed sources"));
        }
        let packages = closures
            .into_iter()
            .map(|(package, (selected, paths))| {
                let mut hash = Sha256::new();
                let mut covered_roots = BTreeSet::new();
                for id in selected {
                    if let Some(digest) = registry_inputs.get(id) {
                        frame(&mut hash, id.as_bytes());
                        hash.update(digest);
                        covered_roots.insert(registry[id].to_owned());
                    }
                }
                for path in paths {
                    frame(&mut hash, path.as_os_str().as_encoded_bytes());
                    hash.update(inputs[path]);
                    covered_roots.insert(path.to_owned());
                }
                (package, (hash.finalize().into(), covered_roots))
            })
            .collect();
        let mut snapshot = snapshot.into_inner();
        let libraries = |target: &str, snapshot: &mut Snapshot| {
            let path = sysroot.join("lib/rustlib").join(target).join("lib");
            target_libraries(&path, snapshot)
                .map_err(|error| format!("read Rust libraries for {target}: {error}"))
        };
        let host_libraries = libraries(&host, &mut snapshot)?;
        let targets = targets
            .iter()
            .map(|&target| {
                let digest = if target == host {
                    host_libraries
                } else {
                    libraries(target, &mut snapshot)?
                };
                Ok((target.into(), digest))
            })
            .collect::<Result<_>>()?;
        let mut hash = Sha256::new();
        hash.update(common);
        hash.update(host_libraries);
        Ok(Self {
            common: hash.finalize().into(),
            bypass,
            snapshot,
            packages,
            covered,
            common_files,
            exempt,
            targets,
        })
    }

    pub(super) fn key(&self, package: &str, target: &str, args: &[String]) -> String {
        if self.bypass.is_some() {
            return archive_key(&self.common, &[0; 32], args);
        }
        let mut hash = Sha256::new();
        hash.update(self.packages[package].0);
        hash.update(self.targets[target]);
        archive_key(&self.common, &hash.finalize().into(), args)
    }

    pub(super) fn covers(&self, package: &str, path: &Path) -> bool {
        self.common_files.contains(path)
            || self
                .covered
                .get(path)
                .is_some_and(|roots| !roots.is_disjoint(&self.packages[package].1))
            || self.exempt.iter().any(|root| {
                path.starts_with(root)
                    && path.canonicalize().is_ok_and(|path| path.starts_with(root))
            })
    }
}

pub(super) fn frame(hash: &mut Sha256, value: &[u8]) {
    hash.update((value.len() as u64).to_le_bytes());
    hash.update(value);
}

pub(super) fn archive_key(common: &Hash, sources: &Hash, args: &[String]) -> String {
    let mut hash = Sha256::new();
    hash.update(common);
    hash.update(sources);
    for argument in args {
        frame(&mut hash, argument.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

fn source_list(roots: &BTreeSet<&Path>) -> Result<(Vec<String>, String)> {
    let mut args = strings(&[
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
    ]);
    args.extend(roots.iter().map(|p| p.display().to_string()));
    let files = run("git", &args)?;
    Ok((args, files))
}

fn hash_sources(
    workspace: &Path,
    roots: &BTreeSet<&Path>,
    owners: &BTreeSet<&Path>,
    files: &str,
    read: &impl Fn(&Path) -> io::Result<Vec<u8>>,
    covered: &RefCell<BTreeMap<PathBuf, BTreeSet<PathBuf>>>,
) -> Result<BTreeMap<PathBuf, Hash>> {
    let mut hashes: BTreeMap<_, _> = roots
        .iter()
        .map(|path| (path.to_path_buf(), Sha256::new()))
        .collect();
    for name in files.split_terminator('\0').collect::<BTreeSet<_>>() {
        let path = Path::new(name);
        let Some(owner) = path
            .ancestors()
            .find(|path| owners.contains(path) || roots.contains(path))
        else {
            continue;
        };
        if !hashes.contains_key(owner) {
            continue;
        }
        // Only the Rust session and the shared link declaration feed its archive.
        if owner == Path::new("apple")
            && !path.starts_with("apple/src")
            && !matches!(name, "apple/Cargo.toml" | "apple/link_table.rs")
        {
            continue;
        }
        if owner != path
            && (path.components().any(|component| {
                matches!(
                    component.as_os_str().to_str(),
                    Some("tests" | "benches" | "target")
                )
            }) || name.ends_with("_tests.rs"))
        {
            continue;
        }
        match read(&workspace.join(path)) {
            Ok(bytes) => {
                let mut covered = covered.borrow_mut();
                let groups = covered.entry(workspace.join(path)).or_default();
                groups.insert(owner.to_owned());
                let hash = hashes.get_mut(owner).unwrap();
                frame(hash, name.as_bytes());
                frame(hash, &bytes);
                if owner == path {
                    if let Some(parent) = path.parent().and_then(|path| {
                        path.ancestors()
                            .find(|path| owners.contains(path) || roots.contains(path))
                    }) {
                        if let Some(hash) = hashes.get_mut(parent) {
                            groups.insert(parent.to_owned());
                            frame(hash, name.as_bytes());
                            frame(hash, &bytes);
                        }
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("read archive input {name}: {error}").into()),
        }
    }
    Ok(hashes
        .into_iter()
        .map(|(path, hash)| (path, hash.finalize().into()))
        .collect())
}

fn external_sources(
    directory: &Path,
    read: &impl Fn(&Path) -> io::Result<Vec<u8>>,
    watch: &impl Fn(&Path) -> io::Result<()>,
) -> Result<Hash> {
    fn visit(
        root: &Path,
        dir: &Path,
        files: &mut BTreeSet<PathBuf>,
        watch: &impl Fn(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        watch(dir)?;
        for entry in dir.read_dir()? {
            let entry = entry?;
            let name = entry.file_name();
            if matches!(name.to_str(), Some(".git" | ".cargo-ok" | "target")) {
                continue;
            }
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                visit(root, &path, files, watch)?;
            } else {
                files.insert(path.strip_prefix(root).unwrap().to_path_buf());
            }
        }
        Ok(())
    }
    let mut paths = BTreeSet::new();
    visit(directory, directory, &mut paths, watch)
        .map_err(|e| format!("list archive dependencies: {e}"))?;
    let mut hash = Sha256::new();
    for file in paths {
        frame(&mut hash, file.as_os_str().as_encoded_bytes());
        frame(
            &mut hash,
            &read(&directory.join(&file))
                .map_err(|e| format!("read archive dependency {}: {e}", file.display()))?,
        );
    }
    Ok(hash.finalize().into())
}

pub(super) fn settings(
    workspace: &Path,
    sdk: &str,
    read: &impl Fn(&Path) -> std::io::Result<Vec<u8>>,
    cargo_home: Option<PathBuf>,
) -> Result<Settings> {
    let mut hash = Sha256::new();
    frame(&mut hash, b"apple-archive-v4");
    let mut release = Vec::new();
    for file in [
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        RELEASE_CONFIG,
        "apple/tool/remap-rustc",
    ] {
        frame(&mut hash, file.as_bytes());
        let bytes = read(&workspace.join(file)).map_err(|e| format!("read {file}: {e}"))?;
        frame(&mut hash, &bytes);
        if file == RELEASE_CONFIG {
            release = bytes;
        }
    }
    let sdk_path = sdk_tool("xcrun", &strings(&["--sdk", sdk, "--show-sdk-path"]))?;
    let sysroot = run("rustc", &strings(&["--print", "sysroot"]))?;
    let rustc = run("rustc", &strings(&["-vV"]))?;
    let host = rustc
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .ok_or("rustc did not report its host target")?
        .to_owned();
    let tool_roots = [Path::new(&sysroot), Path::new(&sdk_path)];
    let mut bypass = config_bypass(&release, tool_roots, true);
    for identity in [
        run("cargo", &strings(&["-V", "-v"]))?,
        rustc,
        sysroot.clone(),
        sdk_tool(
            "xcrun",
            &strings(&["--sdk", sdk, "--show-sdk-build-version"]),
        )?,
        sdk_tool("xcrun", &strings(&["--sdk", sdk, "clang", "--version"]))?,
        sdk_path.clone(),
    ] {
        frame(&mut hash, identity.as_bytes());
    }
    frame(
        &mut hash,
        &read(&Path::new(&sdk_path).join("SDKSettings.json")).map_err(|e| e.to_string())?,
    );
    for (name, value) in std::env::vars_os().collect::<BTreeMap<_, _>>() {
        bypass = bypass.or_else(|| environment_bypass(&name, &value, tool_roots));
        if name == "DYLD_FALLBACK_LIBRARY_PATH" {
            let executable = std::env::current_exe().ok();
            for path in loader_overrides(
                workspace,
                Path::new(&sysroot),
                &value,
                executable.as_deref(),
            ) {
                frame(&mut hash, name.as_encoded_bytes());
                frame(&mut hash, path.as_os_str().as_encoded_bytes());
            }
        } else if build_environment(&name) {
            frame(&mut hash, name.as_encoded_bytes());
            frame(&mut hash, value.as_encoded_bytes());
            let selected = Path::new(&value);
            if bypass.is_none() && selected.is_absolute() && selected.is_file() {
                frame(
                    &mut hash,
                    &read(selected).map_err(|e| format!("read compiler input: {e}"))?,
                );
            }
        }
    }
    let directories = workspace
        .ancestors()
        .enumerate()
        .map(|(depth, path)| (Some(depth), path.join(".cargo")))
        .filter(|(_, path)| Some(path) != cargo_home.as_ref());
    for (depth, directory) in directories.chain(cargo_home.clone().map(|path| (None, path))) {
        for file in ["config", "config.toml"] {
            match read(&directory.join(file)) {
                Ok(bytes) => {
                    match depth {
                        Some(depth) => frame(&mut hash, &(depth as u64).to_le_bytes()),
                        None => frame(&mut hash, b"user"),
                    }
                    frame(&mut hash, file.as_bytes());
                    frame(&mut hash, &bytes);
                    bypass = bypass.or_else(|| config_bypass(&bytes, tool_roots, false));
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("read Cargo configuration: {error}").into()),
            }
        }
    }
    if let Some(reason) = bypass {
        frame(&mut hash, reason.as_bytes());
        frame(&mut hash, workspace.as_os_str().as_encoded_bytes());
    }
    Ok(Settings {
        hash: hash.finalize().into(),
        bypass,
        sysroot: sysroot.into(),
        host,
    })
}

fn only_rustflags(config: &str) -> bool {
    if !config.starts_with("build.rustflags=") {
        return false;
    }
    config.parse::<toml::Table>().is_ok_and(|table| {
        table.len() == 1
            && table
                .get("build")
                .and_then(toml::Value::as_table)
                .is_some_and(|build| build.len() == 1 && build.contains_key("rustflags"))
    })
}

fn response_file_flags(value: &str) -> bool {
    value
        .split(|ch: char| {
            ch.is_whitespace() || matches!(ch, '\u{1f}' | '\'' | '"' | '[' | ']' | ',' | '=')
        })
        .any(|argument| argument.starts_with('@') && argument.len() > 1)
}

pub(super) fn recipe_bypass(args: &[String]) -> Option<&'static str> {
    if args.iter().any(|arg| response_file_flags(arg)) {
        return Some("response file flags");
    }
    if recipe_configs(args).any(|config| config.starts_with("build.build-dir=")) {
        return Some("external Cargo build directory");
    }
    args.iter()
        .any(|arg| profile_flags(arg))
        .then_some("profile-guided flags")
}

fn profile_flags(value: &str) -> bool {
    [
        "profile-use",
        "profile-generate",
        "profile-instr-use",
        "profile-instr-generate",
        "profile-sample-use",
        "sample-profile",
        "auto-profile",
        "llvm-profdata",
    ]
    .iter()
    .any(|flag| value.contains(flag))
}

fn outside_toolchain(value: &OsStr, tool_roots: [&Path; 2]) -> bool {
    let path = Path::new(value);
    !path.is_absolute()
        || !path
            .canonicalize()
            .is_ok_and(|canonical| tool_roots.iter().any(|root| canonical.starts_with(root)))
}

pub(super) fn environment_bypass(
    name: &OsStr,
    value: &OsStr,
    tool_roots: [&Path; 2],
) -> Option<&'static str> {
    let name = name.to_str()?;
    match name {
        "RUSTC_WRAPPER"
        | "RUSTC_WORKSPACE_WRAPPER"
        | "CARGO_BUILD_RUSTC_WRAPPER"
        | "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER" => Some("compiler wrapper"),
        "RUSTC" | "CARGO_BUILD_RUSTC" if outside_toolchain(value, tool_roots) => {
            Some("compiler outside the toolchain or SDK")
        }
        name if name.starts_with("CARGO_TARGET_")
            && name.ends_with("_LINKER")
            && outside_toolchain(value, tool_roots) =>
        {
            Some("linker outside the toolchain or SDK")
        }
        "ICU4X_DATA_DIR" => Some("external ICU data directory"),
        "CARGO_BUILD_BUILD_DIR" => Some("external Cargo build directory"),
        _ if build_environment(OsStr::new(name))
            && response_file_flags(&value.to_string_lossy()) =>
        {
            Some("response file flags")
        }
        _ if build_environment(OsStr::new(name)) && profile_flags(&value.to_string_lossy()) => {
            Some("profile-guided flags")
        }
        _ => None,
    }
}

fn config_bypass(bytes: &[u8], tool_roots: [&Path; 2], release: bool) -> Option<&'static str> {
    let Some(config) = std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
    else {
        return Some("unreadable Cargo configuration");
    };
    if config.contains_key("include") || config.contains_key("env") {
        return Some("Cargo configuration adds files or environment");
    }
    let build = config.get("build").and_then(toml::Value::as_table);
    if release && build.is_none() {
        return Some("compiler wrapper");
    }
    if release
        && (config.keys().any(|key| key != "build" && key != "profile")
            || build.is_some_and(|build| {
                build
                    .keys()
                    .any(|key| key != "rustflags" && key != "rustc-wrapper")
            }))
    {
        return Some("release configuration may change Cargo metadata");
    }
    if let Some(build) = build {
        if build.contains_key("build-dir") {
            return Some("external Cargo build directory");
        }
        let wrapper = build.get("rustc-wrapper");
        if (release && wrapper.and_then(toml::Value::as_str) != Some("tool/remap-rustc"))
            || (!release && wrapper.is_some())
            || build.contains_key("rustc-workspace-wrapper")
        {
            return Some("compiler wrapper");
        }
        if build
            .get("rustc")
            .and_then(toml::Value::as_str)
            .is_some_and(|value| outside_toolchain(OsStr::new(value), tool_roots))
        {
            return Some("compiler outside the toolchain or SDK");
        }
    }
    let targets = config.get("target").and_then(toml::Value::as_table);
    let targets = targets
        .into_iter()
        .flat_map(|table| table.values())
        .filter_map(toml::Value::as_table);
    for section in targets.chain(build) {
        if section
            .get("linker")
            .and_then(toml::Value::as_str)
            .is_some_and(|value| outside_toolchain(OsStr::new(value), tool_roots))
        {
            return Some("linker outside the toolchain or SDK");
        }
        if let Some(flags) = section.get("rustflags").map(ToString::to_string) {
            if response_file_flags(&flags) {
                return Some("response file flags");
            }
            if profile_flags(&flags) {
                return Some("profile-guided flags");
            }
        }
    }
    None
}

pub(super) fn declared_build_environment(name: &str) -> bool {
    // The build-script output records for the catalogue's Cargo units.
    matches!(
        name,
        "ICU4X_DATA_DIR"
            | "LIBC_BUILD_VERBOSE"
            | "RUSTC_BOOTSTRAP"
            | "RUST_LIBC_UNSTABLE_FREEBSD_VERSION"
    )
}

fn cargo_home(workspace: &Path) -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|path| PathBuf::from(path).join(".cargo")))
        .map(|path| workspace.join(path))
}

// Cargo and rustup add their host executable and default loader directories to this variable.
fn loader_overrides(
    workspace: &Path,
    sysroot: &Path,
    value: &OsStr,
    executable: Option<&Path>,
) -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::env::split_paths(value).collect();
    let prepared = workspace.join("target/hourly/prebuilt-artifacts");
    if paths.first().is_some_and(|path| {
        path.starts_with(&prepared) && executable.and_then(Path::parent) == Some(path.as_path())
    }) {
        // The dispatcher prefixes the test's own dependency directory and joins its inherited value.
        paths.remove(0);
        if paths == [PathBuf::new()] {
            paths.clear();
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let defaults = [
            PathBuf::from(home).join("lib"),
            PathBuf::from("/usr/local/lib"),
            PathBuf::from("/usr/lib"),
        ];
        if paths.ends_with(&defaults) {
            paths.truncate(paths.len() - defaults.len());
        }
    }
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .or_else(|| std::env::var_os("CARGO_BUILD_TARGET_DIR"))
        .map_or_else(|| workspace.join("target"), |path| workspace.join(path));
    paths.retain(|path| !path.starts_with(&target) && !path.starts_with(sysroot.join("lib")));
    paths
}

fn build_environment(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    declared_build_environment(name)
        || [
            "CARGO_PROFILE_",
            "CARGO_TARGET_",
            "CARGO_BUILD_",
            "CARGO_CFG_",
            "CARGO_FEATURE_",
            "RUSTC_",
            "RUSTFLAGS",
            "RUSTDOCFLAGS",
            "SOURCE_DATE_EPOCH",
            "CARGO_ENCODED_RUSTFLAGS",
            "SDKROOT",
            "DEVELOPER_DIR",
            "MACOSX_DEPLOYMENT_TARGET",
            "IPHONEOS_DEPLOYMENT_TARGET",
            "CC_",
            "CFLAGS",
            "AR_",
            "CXX_",
            "CXXFLAGS",
            "LDFLAGS",
            "DYLD_",
        ]
        .into_iter()
        .any(|prefix| name.starts_with(prefix))
            && !matches!(
                name,
                "CARGO_TARGET_DIR" | "CARGO_BUILD_JOBS" | "CARGO_BUILD_TARGET_DIR"
            )
        || matches!(name, "RUSTC" | "CC" | "AR" | "CXX" | "CARGO_INCREMENTAL")
}

pub(super) fn target_libraries(directory: &Path, snapshot: &mut Snapshot) -> io::Result<Hash> {
    snapshot.watch(directory)?;
    let files = fs::read_dir(directory)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<BTreeSet<_>>>()?;
    let mut hash = Sha256::new();
    for file in files {
        snapshot.watch(&file)?;
        let state = snapshot.files[&file]
            .as_ref()
            .ok_or_else(|| io::Error::other(format!("{} disappeared", file.display())))?;
        frame(&mut hash, file.file_name().unwrap().as_encoded_bytes());
        hash.update(state.size.to_le_bytes());
        hash.update(state.modified.0.to_le_bytes());
        hash.update(state.modified.1.to_le_bytes());
    }
    Ok(hash.finalize().into())
}

#[cfg(test)]
#[path = "catalogue_metadata_tests.rs"]
mod metadata_tests;
