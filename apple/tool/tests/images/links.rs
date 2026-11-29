#[allow(dead_code)]
#[path = "../../src/build/swift_hooks.rs"]
mod swift_hooks;

pub(super) fn loader_links() -> String {
    let mut source = include_str!("LoaderHost.swift").to_owned();
    // This fixture compiles the image loader and view without a session.
    swift_hooks::SwiftHooks {
        images: true,
        ..Default::default()
    }
    .emit(&mut source);
    source
}
