#[path = "src/schema.rs"]
mod schema;
#[path = "../web-host/build.rs"]
mod worker_link;

fn main() {
    worker_link::main();
    println!("cargo::rerun-if-changed=src/schema.rs");
    if let Err(error) = schema::SCHEMA.validate() {
        panic!("collection descriptor: {error}");
    }
}
