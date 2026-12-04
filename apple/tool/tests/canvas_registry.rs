//! A standalone Canvas product links the list window, the seek driver and the row-pair
//! publisher by its plan's rows.
#![cfg(target_os = "macos")]

use exact_apple_tool::{build, Result};
use std::fs;

#[test]
#[ignore = "links standalone Canvas products with the simulator SDK"]
fn standalone_canvas_registry_links_list_window_and_seek_by_use() -> Result<()> {
    let out = build::product_directory("compile-only")
        .join("canvas-registry")
        .join(std::process::id().to_string());
    let fixture = exact_apple_tool::root().join("apple/tool/tests/canvas/resident");
    let staged = out.join("source");
    fs::create_dir_all(&staged).map_err(|error| error.to_string())?;
    let source = staged.join("app.contract");
    // Keep the data crate's relative dependencies rooted at the fixture.
    std::os::unix::fs::symlink(fixture.join("data"), staged.join("data"))
        .map_err(|error| error.to_string())?;
    fs::copy(fixture.join("app.json"), staged.join("app.json"))
        .map_err(|error| error.to_string())?;

    let mut failures = Vec::new();
    // The last plan keeps every row, its alert can become inert, but it has no list, so it
    // links no list row and no row-pair publisher.
    for (app, contract, links_list) in [
        (
            "canvas-visible-row",
            r##"component App
  view
    row
      canvas surface=rectangle(20,"#14954a") width=40 height=32
"##,
            false,
        ),
        (
            "canvas-list-seek",
            r##"component App
  action go
    scrollIntoView("feed", 80)
  view
    column
      canvas surface=rectangle(20,"#14954a") width=40 height=32
      button "Go" press=go
      list id="feed" virtualized=true width=180 height=80 estimated-item-height=20
        for i in range(81) key=i
          text `${i}` height=20
"##,
            true,
        ),
        (
            "canvas-inert-alert",
            r##"component App
  state held = false
  action hold
    held = true
  view
    column
      canvas surface=rectangle(20,"#14954a") width=40 height=32
      button "Open" command="show-modal" commandfor="notice"
      dialog id="notice" role="alertdialog" aria-label="Notice" inert=held
        button "Hold" press=hold command="close" commandfor="notice"
        button "Close" command="close" commandfor="notice"
"##,
            false,
        ),
    ] {
        // Concurrent runs in one checkout each link and read their own product.
        let app = &format!("{app}-{}", std::process::id());
        fs::write(&source, contract).map_err(|error| error.to_string())?;
        let product = build::build_app_from(
            build::Options {
                simulator: true,
                development: false,
                reference: false,
            },
            app,
            &source,
        )?;
        let map = product.bundle.with_file_name("link.map");
        let map_bytes = fs::read(&map).map_err(|error| error.to_string())?;
        // The product is named for this run alone, so nothing else removes it.
        fs::remove_dir_all(map.parent().unwrap()).map_err(|error| error.to_string())?;
        let bytes = canvas_list_text(&String::from_utf8_lossy(&map_bytes));
        eprintln!("{app}: {bytes:?} live text bytes in {}", map.display());
        failures.extend(
            canvas_list_mismatches(bytes, links_list).map(|message| format!("{app}: {message}")),
        );
        // The reader must see both roots where they are live, or a zero proves nothing.
        if links_list && bytes.iter().all(|&size| size != 0) {
            assert_eq!(canvas_list_mismatches(bytes, false).count(), 3);
        }
    }
    fs::remove_dir_all(&out).map_err(|error| error.to_string())?;
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

const CANVAS_LIST_SYMBOLS: [&str; 3] = ["realize_window", "drive_seek", "ROW_PAIRS"];

fn canvas_list_mismatches(bytes: [u64; 3], links_list: bool) -> impl Iterator<Item = String> {
    CANVAS_LIST_SYMBOLS
        .into_iter()
        .zip(bytes)
        .filter(move |&(_, size)| (size != 0) != links_list)
        .map(move |(symbol, size)| {
            format!("{symbol}: {size} live text bytes (expected nonzero: {links_list})")
        })
}

fn canvas_list_text(map: &str) -> [u64; 3] {
    let hex = |field: &str| u64::from_str_radix(field.trim_start_matches("0x"), 16).unwrap();
    let (address, size) = map
        .lines()
        .find_map(|line| line.strip_suffix("\t__TEXT\t__text")?.split_once('\t'))
        .expect("__TEXT,__text link-map section");
    let start = hex(address);
    let text = start..start + hex(size);
    let (_, symbols) = map
        .split_once("# Symbols:\n")
        .expect("live link-map symbols");
    let mut has_canvas = false;
    let mut bytes = [0; 3];
    for line in symbols
        .lines()
        .take_while(|line| *line != "# Dead Stripped Symbols:")
        .filter(|line| line.starts_with("0x"))
    {
        let (address, rest) = line.split_once('\t').expect("link-map symbol address");
        let (size, object) = rest.split_once('\t').expect("link-map symbol size");
        if text.contains(&hex(address)) {
            let (_, name) = object.split_once(']').expect("link-map symbol object");
            has_canvas |= name.trim() == "_exact_host_canvas_session" && hex(size) != 0;
            for (count, symbol) in bytes.iter_mut().zip(CANVAS_LIST_SYMBOLS) {
                if name.contains(symbol) {
                    *count += hex(size);
                }
            }
        }
    }
    assert!(has_canvas, "link map must retain the Canvas constructor");
    bytes
}
