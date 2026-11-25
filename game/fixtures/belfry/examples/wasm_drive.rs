#![forbid(unsafe_code)]

#[cfg(target_arch = "wasm32")]
#[path = "../tests/migration_support.rs"]
mod migration_support;

#[cfg(target_arch = "wasm32")]
mod wasm {
    use exact_game_belfry::Belfry;

    exact_game_web::calls! {
        drive_alloc(s, len: u32) -> *mut u8 = s.allocate(len);
        drive_run(s) -> u32 = run(s);
        drive_output(s) -> *const u8 = s.output.as_ptr();
        drive_output_len(s) -> u32 = s.output.len() as u32;
    }

    fn run(s: &mut exact_game_web::Session) -> u32 {
        s.output.clear();
        let result = if let Some(bytes) = s.bytes.strip_prefix(b"SAVE") {
            let mut r = exact_game_core::data::Reader::new(bytes);
            r.bytes().map_err(|e| e.to_string()).and_then(|save| {
                exact_game_scenario::drive_from_save::<super::migration_support::Continued>(
                    save,
                    r.rest(),
                    &exact_game_core::Content::default(),
                )
            })
        } else {
            exact_game_scenario::drive::<Belfry>(&s.bytes)
        };
        match result {
            Ok(hashes) => {
                for h in hashes {
                    s.output.extend_from_slice(&h.tick.0.to_le_bytes());
                    s.output.extend_from_slice(&h.world.to_le_bytes());
                    s.output.extend_from_slice(&h.emitted.to_le_bytes());
                }
                0
            }
            Err(err) => {
                s.output.extend_from_slice(err.as_bytes());
                1
            }
        }
    }
}
