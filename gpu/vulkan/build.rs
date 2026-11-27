#[cfg(feature = "corpus")]
#[path = "tests/support/bake_corpus.rs"]
mod bake_corpus;

#[cfg(feature = "corpus")]
fn main() {
    bake_corpus::main()
}

#[cfg(not(feature = "corpus"))]
fn main() {}
