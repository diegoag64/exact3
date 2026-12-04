fn main() {
    if std::env::args_os().len() != 1 {
        eprintln!("Usage: export-declarations (writes the registry declarations directory)");
        std::process::exit(1);
    }
    if let Err(errs) = exact_module_registry::write_declarations() {
        eprintln!("{}", errs.join("\n"));
        std::process::exit(1);
    }
}
