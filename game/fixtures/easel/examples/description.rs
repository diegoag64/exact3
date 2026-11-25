//! `description <path>`: writes Easel's authoring description, with its
//! `assets!` declarations, where the bake reads it (LLP 1183.004 K14; LLP
//! 1183.006 B2).
fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let [path] = &argv[..] else {
        panic!("usage: description <path>");
    };
    let described = exact_game_core::authoring::describe::<exact_game_easel::Easel, ()>();
    let mut description = described.unwrap_or_else(|refused| panic!("{refused}"));
    description.declare(exact_game_easel::ASSETS);
    std::fs::write(path, description.export()).expect("the description is written");
}
