//! `description <path>`: writes Plant Life's authoring description, with every
//! model of its art declared, where the bake reads it (LLP 1183.006 B2).
fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let [path] = &argv[..] else {
        panic!("usage: description <path>");
    };
    let described = exact_game_core::authoring::describe::<
        exact_game_plant_life::Drawn,
        exact_game_plant_life::tuning::Tuning,
    >();
    let description = described.unwrap_or_else(|refused| panic!("{refused}"));
    std::fs::write(path, description.export()).expect("the description is written");
}
