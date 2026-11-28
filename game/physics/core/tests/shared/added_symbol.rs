//! Seed of the shipment check: an exported symbol holding 8 KiB of bytes
//! Brotli cannot shrink, linked into an exercised module only under
//! `--cfg physics_added_symbol`. The module then exceeds its byte bar.

const LEN: usize = 8192;

const fn table() -> [u8; LEN] {
    let mut out = [0u8; LEN];
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut i = 0;
    while i < LEN {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        out[i] = (state >> 56) as u8;
        i += 1;
    }
    out
}

static TABLE: [u8; LEN] = table();

#[no_mangle]
pub extern "C" fn added_symbol(i: u32) -> u32 {
    u32::from(TABLE[i as usize % LEN])
}
