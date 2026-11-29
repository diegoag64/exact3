# Retired command saves

Captured from revision `2d3b7d65ebcd42879b28ff13c9df43b77f85ca15` with `Args::default()`, the game's seed and identity, at tick zero. `retired-fill.save.hex` holds one pending `plant-life.command`: the retired tag 13 followed by the stress count 4, both little-endian u32 values. `retired-empty.save.hex` is the same world with no pending input. The old payload is opaque to the save codec; the current command reader refuses its retired tag at the first tick.

Each line holds 32 bytes as 64 hexadecimal digits, except the final line. To reproduce on that revision, put this source in `game/fixtures/plant-life/examples/retired_capture.rs` and run `cargo run --manifest-path game/Cargo.toml -p exact-game-plant-life --example retired_capture -- game/fixtures/plant-life/tests/fixtures`:

```rust
use exact_game_core::*;
use exact_game_plant_life::*;
fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let mut sim = Sim::new::<PlantLife>(Args::default(), SEED, IDENTITY).unwrap();
    for pending in [false, true] {
        if pending {
            sim.send(COMMAND, Command::Fill(4));
        }
        let text: String = sim.save().chunks(32).map(|row| row.iter().map(|b| format!("{b:02x}")).collect::<String>() + "\n").collect();
        std::fs::write(format!("{dir}/retired-{}.save.hex", if pending { "fill" } else { "empty" }), text).unwrap();
    }
}
```
