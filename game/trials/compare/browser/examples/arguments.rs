#![forbid(unsafe_code)]
use exact_game_compare_browser::{Args, Turning};
use exact_game_core::data::encode;

fn main() {
    for sprites in [false, true] {
        for n in [8_000, 64_000] {
            for turning in [Turning::All, Turning::OneInHundred, Turning::Still] {
                let mut bytes = encode(&Args {
                    n,
                    turning,
                    sprites,
                });
                bytes.extend(7u64.to_le_bytes());
                println!("{bytes:?}");
            }
        }
    }
    for sprites in [false, true] {
        for n in [8_000, 64_000] {
            let mut bytes = encode(&Args {
                n,
                turning: Turning::Stationary,
                sprites,
            });
            bytes.extend(7u64.to_le_bytes());
            println!("{bytes:?}");
        }
    }
}
