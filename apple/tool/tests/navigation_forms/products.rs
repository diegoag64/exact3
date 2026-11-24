use exact_apple_tool::build::{self, resident::Publication, resident::Resident, Options, Product};
use exact_apple_tool::{Failure, Result};
use std::path::Path;

pub struct Products {
    pub development: Result<Publication>,
    pub release: Result<Product>,
}

pub fn build_both(source: &Path, out: &Path) -> Products {
    let development = Resident::preflight("navigation-forms", source)
        .and_then(|_| Resident::launch("navigation-forms", &out.join("stamped"), source));
    let release = build_release(source);
    Products {
        development,
        release,
    }
}

pub fn build_release(source: &Path) -> Result<Product> {
    release_named("navigation-forms", source)
}

fn release_named(name: &str, source: &Path) -> Result<Product> {
    let options = Options {
        simulator: true,
        development: false,
        reference: false,
    };
    let build = || build::build_app_from(options, name, &source.join("app.contract"));
    match build() {
        Err(Failure::Environment(message)) if message.contains("catalogue for inputs") => {
            build::prebuild(true)?;
            build()
        }
        result => result,
    }
}

pub fn seeded_source(source: &Path, out: &Path) -> Result<()> {
    use std::fs;
    fs::create_dir_all(out).map_err(|error| error.to_string())?;
    fs::copy(source.join("app.json"), out.join("app.json")).map_err(|error| error.to_string())?;
    let original =
        fs::read_to_string(source.join("app.contract")).map_err(|error| error.to_string())?;
    let with_echo = replace_once(
        &original,
        "  mutation saved as shape Item refreshes list, item",
        "  mutation saved as shape Item refreshes list, item then echoSave\n  mutation echo as shape Item",
    )?;
    let variant = replace_once(
        &with_echo,
        "  action leave\n",
        "  action echoSave\n    send echo = updateItem(itemId, \"Duplicate\", 0)\n  action leave\n",
    )?;
    let variant = replace_once(
        &variant,
        "  action leave\n    if dirty\n      showModal(\"discard\")\n    else\n      discard()",
        "  action leave\n    discard()",
    )?;
    fs::write(out.join("app.contract"), variant).map_err(|error| error.to_string())?;
    Ok(())
}

fn replace_once(source: &str, anchor: &str, seeded: &str) -> Result<String> {
    let occurrences = source.matches(anchor).count();
    if occurrences != 1 {
        return Err(format!("seed anchor {anchor:?} matched {occurrences} times").into());
    }
    Ok(source.replacen(anchor, seeded, 1))
}

pub fn seeded_development(source: &Path, out: &Path) -> Result<Publication> {
    Resident::preflight("navigation-forms-seed", source)?;
    Resident::launch("navigation-forms-seed", out, source)
}

pub fn seeded_release(source: &Path) -> Result<Product> {
    release_named("navigation-forms-seed", source)
}
