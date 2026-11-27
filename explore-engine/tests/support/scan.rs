//! The package's named tests, read from its sources by following each crate
//! root's module declarations with the attributes they carry.
use std::{collections::BTreeMap, fs, path::Path};
use syn::{Attribute, Item, Meta};

/// Test functions of this package, read from its sources: None for a test the
/// hourly unit runs, or why it does not.
pub type Tests = BTreeMap<String, Option<String>>;

pub fn tests() -> Tests {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut names = Tests::new();
    scan(&root.join("src/lib.rs"), true, None, &mut names);
    for entry in fs::read_dir(root.join("tests")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "rs") {
            scan(&path, true, None, &mut names);
        }
    }
    names
}

/// Reads a crate root, or a module file whose declaration carried `outer`,
/// and follows the file's `mod name;` declarations with their attributes.
pub fn scan(path: &Path, own_dir: bool, outer: Option<String>, names: &mut Tests) {
    let source = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let file = syn::parse_file(&source).unwrap();
    let here = path.parent().unwrap();
    let dir = if own_dir || path.ends_with("mod.rs") {
        here.to_owned()
    } else {
        path.with_extension("")
    };
    collect(&file.attrs, &file.items, outer, (here, &dir), names);
}

/// `dirs` is the declaring file's directory, where a `#[path]` is resolved,
/// and the directory of the module's own children.
fn collect(
    attrs: &[Attribute],
    items: &[Item],
    outer: Option<String>,
    dirs: (&Path, &Path),
    names: &mut Tests,
) {
    let outer = outer.or_else(|| unrun(attrs));
    for item in items {
        match item {
            Item::Fn(item) if item.attrs.iter().any(|a| a.path().is_ident("test")) => {
                let unrun = outer.clone().or_else(|| unrun(&item.attrs));
                let name = item.sig.ident.to_string();
                let entry = names.entry(name).or_insert_with(|| unrun.clone());
                if unrun.is_none() {
                    *entry = None;
                }
            }
            Item::Mod(item) => match &item.content {
                Some((_, items)) => {
                    let dir = dirs.1.join(item.ident.to_string());
                    collect(&item.attrs, items, outer.clone(), (dirs.0, &dir), names);
                }
                None => {
                    let declared = outer.clone().or_else(|| unrun(&item.attrs));
                    let named = item.attrs.iter().find_map(|attr| match &attr.meta {
                        Meta::NameValue(pair) if pair.path.is_ident("path") => match &pair.value {
                            syn::Expr::Lit(syn::ExprLit {
                                lit: syn::Lit::Str(text),
                                ..
                            }) => Some(dirs.0.join(text.value())),
                            _ => None,
                        },
                        _ => None,
                    });
                    match named {
                        Some(path) => scan(&path, true, declared, names),
                        None => {
                            let file = dirs.1.join(format!("{}.rs", item.ident));
                            let file = if file.exists() {
                                file
                            } else {
                                dirs.1.join(item.ident.to_string()).join("mod.rs")
                            };
                            scan(&file, false, declared, names);
                        }
                    }
                }
            },
            _ => {}
        }
    }
}

/// Why the hourly unit (`cargo test -p exact-explore-engine -- --nocapture`,
/// without `--include-ignored`) does not run an item with these attributes.
/// `cfg(test)` holds in a test build; the scanner evaluates no other `cfg`.
fn unrun(attrs: &[Attribute]) -> Option<String> {
    attrs.iter().find_map(|attr| match &attr.meta {
        meta if meta.path().is_ident("ignore") => {
            Some("is ignored, and the hourly unit runs no ignored test".into())
        }
        Meta::List(list) if list.path.is_ident("cfg") && list.tokens.to_string() == "test" => None,
        Meta::List(list) if list.path.is_ident("cfg") || list.path.is_ident("cfg_attr") => {
            let path = list.path.get_ident().unwrap();
            Some(format!(
                "is under `{path}({})`, which the scanner cannot evaluate",
                list.tokens
            ))
        }
        _ => None,
    })
}
