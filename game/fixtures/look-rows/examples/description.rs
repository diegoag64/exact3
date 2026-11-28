use exact_game_core::authoring::describe;
use exact_game_look_rows_fixture::{Listed, Picture};
fn main() {
    let path = std::env::args().nth(1).expect("description output path");
    std::fs::write(path, describe::<Picture, Listed>().unwrap().export()).unwrap();
}
