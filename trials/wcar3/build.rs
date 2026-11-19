use quote::quote;
use std::{env, fs, path::PathBuf};
use syn::{Expr, ImplItem, Item, Lit, Pat, Stmt};

const HOME: [&str; 6] = [
    "defaultLocation",
    "station",
    "board",
    "nearest",
    "stations",
    "search",
];

fn main() {
    let source = "../../apps/caltrain/data/src/lib.rs";
    println!("cargo:rerun-if-changed={source}");
    if env::var("CARGO_CFG_TARGET_ARCH").unwrap() != "wasm32" {
        return;
    }
    let mut app = syn::parse_file(&fs::read_to_string(source).unwrap()).unwrap();
    let mut query = None;
    app.items.retain_mut(|item| match item {
        Item::Mod(_) => false,
        Item::Use(import) if matches!(&import.tree, syn::UseTree::Path(path) if path.ident == "exact_runner") => false,
        Item::Impl(implementation)
            if implementation.trait_.as_ref().is_some_and(|(_, path, _)| path.is_ident("DataSource")) =>
        {
            for method in std::mem::take(&mut implementation.items) {
                if let ImplItem::Fn(method) = method
                    && method.sig.ident == "query"
                {
                    assert!(query.replace(method).is_none(), "duplicate Caltrain query");
                }
            }
            false
        }
        _ => true,
    });
    let mut query = query.expect("Caltrain query changed");
    let [Stmt::Expr(Expr::Match(dispatch), None)] = query.block.stmts.as_mut_slice() else {
        panic!("Caltrain query dispatch changed");
    };
    let mut names = Vec::new();
    let mut fallback = 0;
    dispatch.arms.retain(|arm| match &arm.pat {
        Pat::Lit(literal) if matches!(&literal.lit, Lit::Str(value) if HOME.contains(&value.value().as_str())) => {
            let Lit::Str(value) = &literal.lit else { unreachable!() };
            names.push(value.value());
            true
        }
        Pat::Ident(_) => {
            fallback += 1;
            true
        }
        _ => false,
    });
    names.sort();
    let mut expected = HOME;
    expected.sort();
    assert_eq!(names, expected, "Caltrain Home sources changed");
    assert_eq!(fallback, 1, "Caltrain query fallback changed");
    let items = app.items;
    let generated = quote! { #(#items)* impl Caltrain { #query } };
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("home.rs"),
        generated.to_string(),
    )
    .unwrap();
}
