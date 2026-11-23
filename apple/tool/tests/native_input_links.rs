use exact_apple_tool::{
    build::{self, Options},
    root, Result,
};
use std::fs;

#[test]
#[ignore = "reads live symbols from device products with each native input selection"]
fn control_readers_link_by_use() -> Result<()> {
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
        let symbols = live_symbols(&data);
        assert!(symbols.len() > 100, "{name}: no native link symbols");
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
                            && (symbol.contains("dispatch_reader")
                                || symbol.contains("live_reader"))
                    })
                    .map(|symbol| format!("{name}: unselected native receiver routine {symbol}")),
            );
        }
        failures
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
