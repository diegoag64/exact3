//! A sounding game's part of the web shell (LLP 1183.000 F2, F8): the exports its
//! worker calls to take the session's deliveries as [`Sound`] batches, which it posts
//! to the player on the audio thread. The output opens at a page's first gesture. A
//! game that makes no sound invokes no [`export!`] and links none of this.
#![forbid(unsafe_code)]
pub use exact_game_sound::Sound;
use exact_game_web::Session;

/// Takes the session's deliveries as `sound`'s reader: the session's code, its
/// refusal in the session's message.
pub fn take_from(sound: &mut Sound, session: &mut Session) -> u32 {
    let reader = sound.reader().clone();
    session.take(&reader, &mut |w, u| sound.take(w, u))
}

/// Defines plain shells, one a line.
#[doc(hidden)]
#[macro_export]
macro_rules! sound_calls {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $out:ty = $body:expr;)*) => {$(
        #[no_mangle]
        pub extern "C" fn $name($($arg: $ty),*) -> $out { $body }
    )*};
}

/// Exports a sounding game's part of the shell, beside [`exact_game_web::export!`],
/// for the sounds `$sounds` makes. `sound_new` is null before the world is made;
/// `sound_take` leaves the next batch in `sound_output` (empty while closed), and
/// returns the session's code, its refusal in the session's message; the ledger's
/// keys are `sound_keys`.
#[macro_export]
macro_rules! export {
    ($sounds:expr) => {
        use exact_game_web::Session as WebShell;
        use $crate::Sound as WebSound;
        $crate::sound_calls! {
            sound_new(s: &mut WebShell) -> *mut WebSound = match s.world() {
                Some(_) => Box::into_raw(Box::new(WebSound::new(&$sounds, s.reader()))),
                None => std::ptr::null_mut(),
            };
            sound_sounds(x: &mut WebSound) -> () = x.sounds();
            sound_open(x: &mut WebSound, rate: u32) -> () = x.open(rate);
            sound_close(x: &mut WebSound) -> () = x.close();
            sound_take(x: &mut WebSound, s: &mut WebShell) -> u32 = $crate::take_from(x, s);
            sound_output(x: &WebSound) -> *const u8 = x.output.as_ptr();
            sound_output_len(x: &WebSound) -> u32 = x.output.len() as u32;
            sound_count(x: &WebSound, i: u32) -> u64 = x.counts.get(i as usize).map_or(u64::MAX, |c| *c);
            sound_keys(x: &mut WebSound) -> *const u64 = x.ledger.words().as_ptr();
            sound_keys_len(x: &WebSound) -> u32 = 5 * x.ledger.keys().len() as u32;
        }
    };
}

/// Exports a test's rollback, on the session, for a check build alone: a delivery that
/// held confirmation would deliver nothing more.
#[macro_export]
macro_rules! rollback {
    () => {
        $crate::sound_calls! {
            sound_hold(s: &mut exact_game_web::Session) -> u32 = s.hold();
            sound_rewind(s: &mut exact_game_web::Session) -> u32 = s.rewind();
            sound_confirm(s: &mut exact_game_web::Session) -> u32 = s.confirm();
        }
    };
}
