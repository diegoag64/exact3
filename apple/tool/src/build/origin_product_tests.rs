use super::*;

const RELEASE: Options = Options {
    simulator: true,
    development: false,
    reference: false,
};

const CONSTRUCTOR: &[u8] = b"18exact_apple_origin11open_styled";
const IDENTIFIERS: &[u8] = b"_exact_origin_view_identifiers";
const ORDINARY_CONSTRUCTORS: &[&[u8]] = &[b"_exact_clock_shown_create", b"_exact_session_create"];

pub(super) type LinkEdit<'a> = dyn Fn(&mut Vec<String>) -> Result<()> + 'a;

fn check_map(app: &str, map: &[u8], origin: bool) -> Result<()> {
    let names = ledger::live_symbols(map)?;
    let starts = names
        .iter()
        .filter(|&&name| name == origin_product::START.as_bytes())
        .count();
    let selected = names
        .iter()
        .filter(|name| name.ends_with(CONSTRUCTOR))
        .count();
    if (starts, selected) != (usize::from(origin), usize::from(origin)) {
        return Err(
            format!("{app}: {starts} origin starts, {selected} selected constructors").into(),
        );
    }
    if origin {
        if let Some(name) = names.iter().find(|name| {
            ORDINARY_CONSTRUCTORS
                .iter()
                .any(|prefix| name.starts_with(prefix))
        }) {
            return Err(format!(
                "{app}: second engine root {}",
                String::from_utf8_lossy(name)
            )
            .into());
        }
    }
    if let Some(name) = names.iter().find(|name| {
        name.starts_with(b"_exact_origin_probe_")
            || (!origin && name.starts_with(b"_exact_origin_view_"))
    }) {
        return Err(format!(
            "{app}: unselected origin entry {}",
            String::from_utf8_lossy(name)
        )
        .into());
    }
    if origin && !names.iter().any(|name| scroll_input(name)) {
        return Err(format!("{app}: selected origin constructor has no scroll input").into());
    }
    let registry = [
        IDENTIFIERS,
        b"_exact_apple_origin_product_links".as_slice(),
        b"_exact_origin_links_create",
        b"_exact_origin_links_lists",
    ];
    for symbol in registry {
        let count = names.iter().filter(|&&name| name == symbol).count();
        if count != usize::from(origin) {
            return Err(format!(
                "{app}: {count} live {} entries",
                String::from_utf8_lossy(symbol)
            )
            .into());
        }
    }
    if let Some(name) = names.iter().find(|name| {
        contains(name, b"exact_engine_origin_development")
            || (contains(name, b"7Calling") && contains(name, b"8compiled"))
    }) {
        return Err(format!(
            "{app}: development constructor {}",
            String::from_utf8_lossy(name)
        )
        .into());
    }
    Ok(())
}

fn scroll_input(name: &[u8]) -> bool {
    contains(name, b"exact_engine_host") && name.ends_with(b"4Host12scroll_input")
}

fn contains(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}

fn check_origin(product: &Product) -> Result<()> {
    let map = ledger::product_link_map(product)?;
    check_map("notebook", &map, true)?;
    let (removed, retained): (Vec<_>, Vec<_>) = map
        .split_inclusive(|&byte| byte == b'\n')
        .partition(|line| {
            line.strip_suffix(b"\n")
                .unwrap_or(line)
                .ends_with(IDENTIFIERS)
        });
    assert_eq!(removed.len(), 1, "remove the selected identifier entry");
    refuse(
        check_map("notebook", &retained.concat(), true),
        "notebook: 0 live _exact_origin_view_identifiers entries",
    );
    let envelope =
        fs::read(product.bundle.join(origin_product::RESOURCE)).map_err(|e| e.to_string())?;
    let source = root().join("apps/notebook/app.contract");
    let contract::PortCompiled::Collection(compiled) =
        contract::compile_path_ported(&source).map_err(|error| error.to_string())?
    else {
        return Err("Notebook must compile to a collection envelope".into());
    };
    assert_eq!(envelope, compiled.envelope, "deliver the compiled envelope");
    assert_eq!(
        product.ledger[&format!("resource:{}", origin_product::RESOURCE)],
        envelope.len() as u64
    );
    Ok(())
}

fn check_ordinary(app: &str, product: &Product, controls: &Path) -> Result<()> {
    check_map(app, &ledger::product_link_map(product)?, false)?;
    let control = controls.join(format!("simulator-{app}-release"));
    let out = product
        .bundle
        .parent()
        .ok_or("product has no build directory")?;
    assert!(!product.bundle.join(origin_product::RESOURCE).exists());
    same_bytes(app, "Hello.app/Hello", out, &control)?;
    if app == "hello" {
        for artifact in ["Hello.app/hello.plan", "Links.h", "Links.swift"] {
            same_bytes(app, artifact, out, &control)?;
        }
    }
    Ok(())
}

fn same_bytes(app: &str, file: &str, out: &Path, control: &Path) -> Result<()> {
    let actual = artifact(&out.join(file))?;
    let expected = artifact(&control.join(file))?;
    same_digest(app, file, &actual.revision, &expected.revision)
}

fn same_digest(app: &str, file: &str, actual: &str, expected: &str) -> Result<()> {
    if actual != expected {
        return Err(format!(
            "{app}: {file} differs from its recorded bytes ({actual} versus {expected})"
        )
        .into());
    }
    eprintln!("{app}: {file} {actual}");
    Ok(())
}

struct SeedDirectory(PathBuf);

impl SeedDirectory {
    fn new(name: &str) -> Result<Self> {
        let directory =
            product_directory(&format!("origin-link-seed-{name}-{}", std::process::id()));
        fs::create_dir_all(directory.parent().ok_or("seed needs a parent directory")?)
            .map_err(|error| error.to_string())?;
        fs::create_dir(&directory).map_err(|error| error.to_string())?;
        Ok(Self(directory))
    }
}

impl Drop for SeedDirectory {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("remove the origin link seed directory");
    }
}

fn build_seed(app: &str, origin: bool, out: &Path, edit: &LinkEdit<'_>) -> Result<Product> {
    let source = root().join(format!("apps/{app}/app.contract"));
    let edit = |args: &mut Vec<String>| {
        edit(args)?;
        check_output(args, out)
    };
    app_product_at(
        RELEASE,
        (app, &source),
        true,
        false,
        None,
        BuildAction::OriginLinkSeed {
            origin,
            out,
            edit: &edit,
        },
        None,
    )
}

fn refuse(actual: Result<()>, starts_with: &str) {
    let reason = actual.unwrap_err().to_string();
    eprintln!("Seed refused: {reason}");
    assert!(reason.starts_with(starts_with), "{reason}");
}

#[test]
fn a_development_origin_constructor_in_the_live_map_is_refused() -> Result<()> {
    let map = b"# Symbols:\n# Address\tSize\tFile  Name\n0x1000\t0x10\t[  1] _main\n";
    check_map("hello", map, false)?;
    let mut seeded = map.to_vec();
    seeded.extend_from_slice(
        b"0x1010\t0x10\t[  1] __RNvX31exact_engine_origin_development11Development8compiled\n",
    );
    refuse(
        check_map("hello", &seeded, false),
        "hello: development constructor",
    );
    Ok(())
}

#[test]
#[ignore = "relinks a simulator product with a second shown constructor"]
fn a_product_with_a_live_shown_back_guards_constructor_is_refused() -> Result<()> {
    let ordinary_root = "_exact_clock_shown_create_styled_inputs_back_guards";
    let seed = SeedDirectory::new("second-root")?;
    let double = build_seed("notebook", true, &seed.0, &|args| {
        args.extend(strings(&["-Xlinker", "-u", "-Xlinker", ordinary_root]));
        Ok(())
    })?;
    refuse(
        check_origin(&double),
        &format!("notebook: second engine root {ordinary_root}"),
    );
    Ok(())
}

#[test]
#[ignore = "links an ordinary simulator control at the seed's output path"]
fn an_origin_link_seed_stays_in_the_directory_owned_by_the_test() -> Result<()> {
    let seed = SeedDirectory::new("control")?;
    let out = seed.0.clone();
    let control = build_seed("notes", false, &out, &|_| Ok(()))?;
    assert_eq!(control.bundle.parent(), Some(out.as_path()));
    drop(seed);
    assert!(!out.exists());
    Ok(())
}

fn check_output(args: &[String], out: &Path) -> Result<()> {
    let Some([_, executable]) = args.windows(2).find(|pair| pair[0] == "-o") else {
        return Err("the origin link seed has no executable output".into());
    };
    if Path::new(executable) != out.join("Hello.app/Hello") {
        return Err("the origin link seed is outside the directory owned by the test".into());
    }
    Ok(())
}

#[test]
#[ignore = "links a simulator product to qualify the carrier's scroll input"]
fn the_origin_carrier_links_scrolling_input() -> Result<()> {
    let product = build_origin_product(RELEASE)?;
    let map = ledger::product_link_map(&product)?;
    check_map("notebook", &map, true)?;
    // A release compiled with INPUTS=false loses this host entry.
    let (missing, kept): (Vec<_>, Vec<_>) = map
        .split_inclusive(|&byte| byte == b'\n')
        .partition(|line| scroll_input(line.strip_suffix(b"\n").unwrap_or(line)));
    assert_eq!(
        missing.len(),
        1,
        "remove one scroll entry from the live map"
    );
    refuse(
        check_map("notebook", &kept.concat(), true),
        "notebook: selected origin constructor has no scroll input",
    );
    Ok(())
}

#[test]
#[ignore = "links simulator SDK products against recorded same-path control builds"]
fn origin_product_links_once_and_ordinary_products_keep_their_bytes() -> Result<()> {
    // Save ordinary release products built on main at these same output paths.
    // A different path can change the Mach-O UUID and simulator signature.
    let controls = PathBuf::from(std::env::var_os("EXACT_ORIGIN_CONTROL_PRODUCTS").ok_or(
        "set EXACT_ORIGIN_CONTROL_PRODUCTS to the directory of recorded simulator control products",
    )?);
    let origin = build_origin_product(RELEASE)?;
    check_origin(&origin)?;
    let out = origin
        .bundle
        .parent()
        .ok_or("product has no build directory")?;
    // Cargo names the archive it already built.
    let archive = origin_product::archive(
        out,
        catalogue::target(RELEASE.simulator),
        "rust",
        "shown",
        false,
    )?;
    assert!(archive.is_file());
    let seed = SeedDirectory::new("wrong-archive")?;
    let control = build_seed("notes", false, &seed.0, &|_| Ok(()))?;
    let revision = artifact(&control.executable)?.revision;
    let wrong = build_seed("notes", false, &seed.0, &|args| {
        let matches: Vec<_> = args
            .iter_mut()
            .filter(|arg| arg.ends_with("/libexact_apple_shown.a"))
            .collect();
        let [arg]: [_; 1] = matches
            .try_into()
            .map_err(|_| "the Notes seed needs one shown archive argument")?;
        *arg = archive.display().to_string();
        Ok(())
    })?;
    check_map("notes", &ledger::product_link_map(&wrong)?, false)?;
    refuse(
        same_digest(
            "notes",
            "Hello.app/Hello",
            &artifact(&wrong.executable)?.revision,
            &revision,
        ),
        "notes: Hello.app/Hello differs from its recorded bytes",
    );
    drop(seed);

    for app in ["hello", "apple-list", "notes"] {
        check_ordinary(app, &build_app(RELEASE, app)?, &controls)?;
    }
    Ok(())
}

#[test]
#[ignore = "links and records the Notebook release with the iOS device SDK"]
fn origin_product_device_ledger_records_the_release_link() -> Result<()> {
    let product = build_origin_product(Options {
        simulator: false,
        ..RELEASE
    })?;
    check_origin(&product)?;
    eprintln!(
        "Notebook device release: executable {} B, bundle {} B",
        product.executable_bytes, product.bundle_bytes
    );
    if std::env::var_os("EXACT_RECORD_ORIGIN_LEDGER").is_some_and(|value| value == "1") {
        crate::ratchets::recording::record_device_product("notes", "notebook", &product)
    } else {
        crate::ratchets::check_product("notebook", &product)
    }
}
