use exact_apple_tool::{
    build::{self, Options},
    ratchets, root, Result,
};
use std::fs;

fn byte_product_lock() -> Result<fs::File> {
    let directory = root().join("target/skelios");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let lock = fs::File::options()
        .create(true)
        .append(true)
        .open(directory.join("byte-build.lock"))
        .map_err(|error| error.to_string())?;
    lock.lock().map_err(|error| error.to_string())?;
    Ok(lock)
}

#[test]
#[ignore = "reads live symbols from device products with each native input selection"]
fn control_readers_link_by_use() -> Result<()> {
    let _product = byte_product_lock()?;
    let options = Options {
        simulator: false,
        development: false,
        reference: false,
    };
    let selected = [
        (
            "control-link-field",
            "    input aria-label=\"Field\"\n",
            [true, false, false, false],
        ),
        (
            "control-link-key",
            "    input key=readKey aria-label=\"Key\"\n",
            [true, true, false, false],
        ),
        (
            "control-link-hover",
            "    column hover=readHover width=80 height=44\n",
            [false, false, true, false],
        ),
        (
            "control-link-edit",
            "    input input=readInput aria-label=\"Edit\"\n",
            [true, false, false, true],
        ),
    ];
    let selection = |name: &str, product: build::Product, expected: [bool; 4]| {
        let map = product.bundle.parent().unwrap().join("link.map");
        let data = fs::read(map).unwrap();
        assert!(
            live_symbols(&data).len() > 100,
            "{name}: no native link symbols"
        );
        audit(name, &data, expected)
    };
    let mut failures = Vec::new();
    for (name, view, expected) in selected {
        let source = root().join("target/lane/native-input-links").join(name);
        fs::create_dir_all(&source).map_err(|e| e.to_string())?;
        fs::copy(root().join("apps/hello/app.json"), source.join("app.json"))
            .map_err(|e| e.to_string())?;
        let path = source.join("app.contract");
        fs::write(&path, format!(
            "component App\n  state count = 0\n  action readKey(value: string)\n    count = count + 1\n  action readHover(entered: bool)\n    count = count + 1\n  action readInput(value: string)\n    count = count + 1\n  view\n{view}"
        )).map_err(|e| e.to_string())?;
        failures.extend(selection(
            name,
            build::build_app_from(options, name, &path)?,
            expected,
        ));
    }
    for name in [
        "hello",
        "apple-images",
        "apple-navigation",
        "apple-list",
        "notes",
    ] {
        failures.extend(selection(
            name,
            build::build_app(options, name)?,
            [false, false, false, matches!(name, "apple-list" | "notes")],
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

fn audit(name: &str, data: &[u8], expected: [bool; 4]) -> Vec<String> {
    let symbols = live_symbols(data);
    let names = [
        "_exact_clock_shown_install_field_policy",
        "_exact_clock_shown_install_key_receiver",
        "_exact_clock_shown_install_hover_receiver",
        "_exact_clock_shown_text",
    ];
    let mut failures: Vec<_> = names
        .into_iter()
        .zip(expected)
        .filter_map(|(symbol, present)| {
            (symbols.contains(symbol) != present)
                .then(|| format!("{name}: {symbol} expected live={present}"))
        })
        .collect();
    if !expected[1] && !expected[2] {
        failures.extend(
            symbols
                .iter()
                .filter(|symbol| {
                    symbol.contains("input_slots")
                        && (symbol.contains("dispatch_reader") || symbol.contains("live_reader"))
                })
                .map(|symbol| format!("{name}: unselected native receiver routine {symbol}")),
        );
    }
    failures
}

#[test]
#[ignore = "awaited: the device Navigation native-reader link audit permits less than 100 extra linked text bytes"]
fn navigation_native_reader_link_fits_the_control() -> Result<()> {
    let _product = byte_product_lock()?;
    let product = build::build_app(
        Options {
            simulator: false,
            development: false,
            reference: false,
        },
        "apple-navigation",
    )?;
    let data = navigation_link_map(&product)?;
    ratchets::check_navigation_linked_text(&data, navigation_text_baseline())?;
    Ok(())
}

fn navigation_link_map(product: &build::Product) -> Result<Vec<u8>> {
    let map = product
        .bundle
        .parent()
        .ok_or("Navigation has no product directory")?
        .join("link.map");
    fs::read(map).map_err(|error| error.to_string().into())
}

fn navigation_text_control(record: &serde_json::Value) -> Result<u64> {
    record["control_linked_text_bytes"]
        .as_u64()
        .ok_or_else(|| "record Navigation's control linked text".into())
}

fn check_navigation_text(ceiling: u64, after: u64) -> Result<()> {
    if after > ceiling {
        return Err(format!(
            "navigation linked text exceeds its recorded ceiling of {ceiling} bytes by {}",
            after - ceiling
        )
        .into());
    }
    Ok(())
}

#[test]
#[ignore = "awaited: device Navigation's linked text and compact unwind fit the control build"]
fn navigation_device_sections_fit_the_control() -> Result<()> {
    let _product = byte_product_lock()?;
    let records: serde_json::Value =
        serde_json::from_str(include_str!("images/main-products.json"))
            .map_err(|error| error.to_string())?;
    let navigation = &records["navigation"];
    let product = build::build_app(
        Options {
            reference: false,
            simulator: false,
            development: false,
        },
        "apple-navigation",
    )?;
    let map = navigation_link_map(&product)?;
    let (text, unwind) = ratchets::navigation_linked_sections(&map)?;
    let mut failures = Vec::new();
    if let Err(error) = check_navigation_text(navigation_text_control(navigation)?, text) {
        failures.push(error.to_string());
    }
    let control = navigation["current_main_unwind_info_bytes"]
        .as_u64()
        .ok_or("record Navigation's control unwind size")?;
    if unwind > control {
        failures.push(format!(
            "navigation compact unwind exceeds its {control}-byte control by {} bytes",
            unwind - control
        ));
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

#[test]
fn device_navigation_control_refuses_the_recorded_oversized_product() {
    let record: serde_json::Value =
        serde_json::from_str(include_str!("images/main-products.json")).unwrap();
    let navigation = &record["navigation"];
    let baseline = navigation["control_linked_text_bytes"].as_u64().unwrap();
    let size = navigation["linked_text_bytes"].as_u64().unwrap();
    let error = check_navigation_text(navigation_text_control(navigation).unwrap(), size)
        .unwrap_err()
        .to_string();
    assert!(error.contains(&format!(
        "ceiling of {baseline} bytes by {}",
        size - baseline
    )));
}

#[test]
fn device_navigation_check_refuses_one_byte_over_its_allowance() {
    check_navigation_text(8192, 8191).unwrap();
    check_navigation_text(8192, 8192).unwrap();
    let error = check_navigation_text(8192, 8193).unwrap_err();
    assert!(error.to_string().contains("ceiling of 8192 bytes by 1"));
}

fn navigation_text_baseline() -> u64 {
    let record: serde_json::Value =
        serde_json::from_str(include_str!("images/main-products.json")).unwrap();
    record["navigation"]["control_linked_text_bytes"]
        .as_u64()
        .unwrap()
}

fn live_symbols(map: &[u8]) -> std::collections::BTreeSet<&str> {
    let mut lines = map.split(|byte| *byte == b'\n');
    assert!(
        lines.any(|line| line == b"# Symbols:"),
        "the linker emitted no symbol table"
    );
    lines
        .skip_while(|line| line.starts_with(b"# Address\t"))
        .take_while(|line| !line.starts_with(b"# "))
        .filter_map(|line| std::str::from_utf8(line).ok()?.split_once(']'))
        .map(|(_, name)| name.trim())
        .collect()
}

#[test]
fn a_longer_link_symbol_cannot_supply_a_missing_entry() {
    let symbols = live_symbols(b"# Symbols:\n# Address\tSize    \tFile  Name\n0x1000 0x10 [ 1] \xff\n0x1010 0x10 [ 1] _exact_clock_shown_text_matches\n# Dead Stripped Symbols:\n<<dead>> 0x10 [ 1] _exact_clock_shown_text\n");
    assert!(symbols.contains("_exact_clock_shown_text_matches"));
    assert!(!symbols.contains("_exact_clock_shown_text"));
}

#[test]
fn navigation_link_audit_refuses_one_hundred_extra_text_bytes() {
    let recorded = navigation_text_baseline();
    for growth in [-1, 0, 99, 100] {
        let size = recorded.checked_add_signed(growth).unwrap();
        let map = format!(
            "# Sections:\n# Address\tSize\tSegment\tSection\n0x1000\t{size:#x}\t__TEXT\t__text\n# Symbols:\n"
        );
        let result = ratchets::check_navigation_linked_text(map.as_bytes(), recorded);
        assert_eq!(result.is_ok(), growth < 100, "{growth} bytes: {result:?}");
        if growth == 100 {
            let error = result.unwrap_err().to_string();
            assert!(error.contains("require growth below 100 bytes"));
            eprintln!("size seed refused: {error}");
        }
    }
}

#[test]
fn navigation_link_audit_refuses_the_recorded_oversized_product() {
    let record: serde_json::Value =
        serde_json::from_str(include_str!("images/main-products.json")).unwrap();
    let navigation = &record["navigation"];
    let control = navigation["control_linked_text_bytes"].as_u64().unwrap();
    let size = navigation["linked_text_bytes"].as_u64().unwrap();
    assert!(
        size >= control + 100,
        "the recorded seed must exceed the allowance"
    );
    let map = format!(
        "# Sections:\n# Address\tSize\tSegment\tSection\n0x1000\t{size:#x}\t__TEXT\t__text\n# Symbols:\n"
    );
    let error = ratchets::check_navigation_linked_text(map.as_bytes(), control)
        .unwrap_err()
        .to_string();
    assert!(error.contains(&format!("by {};", size - control)));
}
