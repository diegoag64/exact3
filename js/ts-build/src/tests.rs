use super::*;

#[test]
fn seeded_tools_resolve_relative_paths_before_running_in_the_snapshot() {
    let cwd = env::current_dir().unwrap();
    let tools = tempfile::tempdir_in(&cwd).unwrap();
    for name in ["bin/esbuild", "lib/tsc"] {
        let path = tools
            .path()
            .join(name)
            .with_extension(env::consts::EXE_EXTENSION);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"fixture").unwrap();
    }
    let paths = Tools::resolve_in(tools.path().strip_prefix(&cwd).unwrap()).unwrap();
    assert_eq!(
        paths.bundler,
        tools
            .path()
            .join("bin/esbuild")
            .with_extension(env::consts::EXE_EXTENSION)
            .canonicalize()
            .unwrap()
    );
    assert_eq!(
        paths.checker,
        tools
            .path()
            .join("lib/tsc")
            .with_extension(env::consts::EXE_EXTENSION)
            .canonicalize()
            .unwrap()
    );
}
