use exact_game_bridge::{Args, CounterGame as Drift};
mod exact_game_drift {
    pub const SEED: u64 = 0;
}
mod schema {
    use super::*;
    include!("../../../web/fixture/examples/schema/body.rs");
    pub fn print() {
        use exact_game_bridge::{Counter, ADD, ADDED, NAMES, PAYLOAD};
        let rows = NAMES
            .iter()
            .map(|name| {
                let (name, value) = exact_game_core::Publication::<Counter>::named(name).shape();
                format!(
                    "{name:?}:{}",
                    shape_with_caps(&value, Some((u32::MAX, u32::MAX)))
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let (name, value) = PAYLOAD.shape();
        println!(
            "export const publications = {{{rows},{name:?}:{}}};",
            shape_with_caps(&value, Some((u32::MAX, u32::MAX)))
        );
        for (key, declaration) in [("messagesIn", ADD), ("messagesOut", ADDED)] {
            let (name, value) = declaration.shape();
            println!(
                "export const {key} = {{{name:?}:{}}};",
                shape_with_caps(
                    &value,
                    Some(if key == "messagesIn" {
                        (256, 4096)
                    } else {
                        (u32::MAX, u32::MAX)
                    })
                )
            );
        }
        println!(
            "export const bridgeWire = {};",
            shape(&Vec::<exact_game_web::HostRecord>::shape())
        );
        println!("export const actions = {:?};", exact_game_bridge::ACTIONS);
        main();
    }
}
fn main() {
    schema::print();
}
