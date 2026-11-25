#![forbid(unsafe_code)]

#[cfg(target_arch = "wasm32")]
mod wasm {
    use exact_game_belfry::Belfry;

    #[derive(Default)]
    pub struct DriveSession {
        input: Vec<u8>,
        output: Vec<u8>,
    }

    #[no_mangle]
    pub extern "C" fn drive_new() -> *mut DriveSession {
        Box::into_raw(Box::new(DriveSession::default()))
    }

    #[no_mangle]
    pub extern "C" fn drive_alloc(s: &mut DriveSession, len: u32) -> *mut u8 {
        s.input.resize(len as usize, 0);
        s.input.as_mut_ptr()
    }

    #[no_mangle]
    pub extern "C" fn drive_run(s: &mut DriveSession) -> u32 {
        s.output.clear();
        match exact_game_scenario::drive::<Belfry>(&s.input) {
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

    #[no_mangle]
    pub extern "C" fn drive_output(s: &DriveSession) -> *const u8 {
        s.output.as_ptr()
    }

    #[no_mangle]
    pub extern "C" fn drive_output_len(s: &DriveSession) -> u32 {
        s.output.len() as u32
    }
}
