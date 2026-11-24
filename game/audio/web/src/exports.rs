//! Plain exports, read by the audio worklet with no bindings generator. The host
//! keeps a player's pointer, writes `input` before `player_open` and `player_push`,
//! and reads the block `player_render` returns before its next call. Every pointer
//! belongs to one instance and is invalid after memory grows.
use exact_game_audio_player::Player;

macro_rules! exports {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $out:ty = $body:expr;)*) => {$(
        #[no_mangle]
        #[allow(unsafe_code)]
        pub extern "C" fn $name($($arg: $ty),*) -> $out { $body }
    )*};
}

exports! {
    player_new(rate: u32, hz: u32, delay: u32, held: u32) -> *mut Player =
        Box::into_raw(Box::new(Player::new(rate, hz, delay, held != 0)));
    player_input(p: &mut Player, len: u32) -> *mut u8 = {
        p.input.resize(len as usize, 0);
        p.input.as_mut_ptr()
    };
    player_open(p: &mut Player) -> u32 = p.open();
    player_push(p: &mut Player, arrived: u64) -> u32 = p.push(arrived);
    player_pause(p: &mut Player, bits: u32) -> () = p.paused = bits;
    player_clock(p: &mut Player, held: u32) -> () = p.held = held != 0;
    // The next block: `frames` left, then `frames` right.
    player_render(p: &mut Player, frames: u32) -> *const f32 = {
        p.render(frames as usize);
        p.output.as_ptr()
    };
    // A count by its place in `Count`; the lead's histogram after it, from −8 up.
    player_count(p: &Player, which: u32) -> u64 =
        p.all().get(which as usize).copied().unwrap_or(u64::MAX);
    // The ledger: the keys of the one-shots this history started or dropped, five
    // words each (`Ledger::words`); read the pointer before the length.
    player_keys(p: &mut Player) -> *const u64 = p.ledger.words().as_ptr();
    player_keys_len(p: &Player) -> u32 = 5 * p.ledger.keys().len() as u32;
    player_message(p: &Player) -> *const u8 = p.receipt.bytes.as_ptr();
    player_message_len(p: &Player) -> u32 = p.receipt.bytes.len() as u32;
}
