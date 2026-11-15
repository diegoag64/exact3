//! `exact`: the one command. Everything it does is a row of
//! `tables/operations.toml`.

fn main() {
    std::process::exit(exact_cli::main(std::env::args_os().skip(1).collect()));
}
