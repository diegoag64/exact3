//! The played session's drive as wasm: the wasm legs of `scripts/three-architectures`.
//! The page's exports give it a session to hold the drive's bytes; the drive runs
//! Plant Life's simulation alone, as the hostless scenario does.
#![forbid(unsafe_code)]

#[cfg(all(target_arch = "wasm32", any(debug_assertions, exact_game_development)))]
#[path = "../tests/support/development.rs"]
mod development;

#[cfg(target_arch = "wasm32")]
mod wasm {
    use exact_game_plant_life::PlantLife;

    exact_game_web::calls! {
        drive_alloc(s, len: u32) -> *mut u8 = s.allocate(len);
        drive_run(s) -> u32 = run(s);
        drive_output(s) -> *const u8 = s.output.as_ptr();
        drive_output_len(s) -> u32 = s.output.len() as u32;
    }
    #[cfg(any(debug_assertions, exact_game_development))]
    exact_game_web::calls! {
        development_hash(s) -> u64 = { let _ = s; crate::development::hash() };
    }

    fn run(s: &mut exact_game_web::Session) -> u32 {
        s.output.clear();
        match exact_game_scenario::drive::<PlantLife>(&s.bytes) {
            Ok(hashes) => {
                for h in hashes {
                    s.output.extend_from_slice(&h.tick.0.to_le_bytes());
                    s.output.extend_from_slice(&h.world.to_le_bytes());
                    s.output.extend_from_slice(&h.emitted.to_le_bytes());
                }
                0
            }
            Err(error) => {
                s.output.extend_from_slice(error.as_bytes());
                1
            }
        }
    }
}
