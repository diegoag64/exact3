//! Facts (LLP 1183.006 B1): what a tick may know of an asset. The bake writes the
//! facts each declaration asks for, and no others, into one resource supplied as
//! content by digest, so it is whole at tick 0 and a picture's pixels are in no
//! world's hash.

use crate::{Picture, Sound};
use exact_game_core::data::refusal::Fragment;
use exact_game_core::{Data, Registration};

/// The names a declaration's `facts(…)` takes, each the bit `1 << i`: a picture's
/// rectangles, its size as its file has it, and a sound's length in ticks.
pub const FACT_NAMES: [&str; 3] = ["frames", "size", "ticks"];
const FRAMES: u8 = 1;
const SIZE: u8 = 2;
const TICKS: u8 = 4;

/// One asset's facts: those its declaration asked for (`asked`, by bit), each
/// other zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
#[data(name = "exact.asset.fact")]
pub struct Fact {
    pub handle: u64,
    pub asked: u8,
    pub frames: u32,
    pub width: u32,
    pub height: u32,
    pub ticks: u32,
}

/// Every asset's facts, sorted by handle. A game registers it with
/// [`register`](crate::register) and reads it in a tick:
/// `w.resource::<Facts>().frames(KEEPER)`.
#[derive(Clone, Debug, Default, PartialEq, Data)]
#[data(name = "exact.asset.facts")]
pub struct Facts {
    #[data(owned)]
    rows: Vec<Fact>,
}

macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $(fn $name($($arg: $ty),*) -> Fragment {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            { Fragment::new(format!($message), $code, vec![$($arg.into()),*]) }
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            { Fragment::delivery($code, vec![$($arg.into()),*]) }
        })*
    };
}

refusals! {
    order(handle: u64) = "E0800": "the asset facts hold {handle:#018x} out of order or twice; bake the assets again";
    unasked(handle: u64) = "E0801": "the asset facts of {handle:#018x} hold a fact its declaration did not ask for; bake the assets again";
}

impl Facts {
    /// Facts of the given rows, in any order.
    pub fn new(mut rows: Vec<Fact>) -> Facts {
        rows.sort_unstable_by_key(|f| f.handle);
        Facts { rows }
    }

    pub fn rows(&self) -> &[Fact] {
        &self.rows
    }

    /// A picture's rectangles: a grid's cells, or its named rectangles.
    pub fn frames(&self, picture: Picture) -> u32 {
        self.fact(picture.0, FRAMES).frames
    }

    /// A picture's width and height as its file has them.
    pub fn size(&self, picture: Picture) -> [u32; 2] {
        let f = self.fact(picture.0, SIZE);
        [f.width, f.height]
    }

    /// A sound's length in ticks, rounded up.
    pub fn ticks(&self, sound: Sound) -> u32 {
        self.fact(sound.0, TICKS).ticks
    }

    fn fact(&self, handle: u64, bit: u8) -> &Fact {
        match self.rows.binary_search_by_key(&handle, |f| f.handle) {
            Ok(i) if self.rows[i].asked & bit != 0 => &self.rows[i],
            _ => not_asked(handle, bit),
        }
    }
}

/// A fact read that its declaration did not ask for: a development refusal
/// naming the clause to write.
#[cold]
fn not_asked(handle: u64, bit: u8) -> ! {
    #[cfg(debug_assertions)]
    {
        let name = FACT_NAMES[bit.trailing_zeros() as usize];
        panic!(
            "the asset {handle:#018x} is not declared with `facts({name})`; write `facts({name})` in its `assets!` declaration, and bake again"
        );
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = (handle, bit);
        panic!("E0802: an asset fact read that its declaration did not ask for");
    }
}

/// The resolve a registration names: refuses facts the bake did not write (rows
/// out of order, a fact not asked for held), and installs the rest unchanged.
pub fn resolve(facts: Facts, _: &Registration) -> Result<Facts, Fragment> {
    let mut last = None;
    for f in &facts.rows {
        if last.is_some_and(|l| l >= f.handle) {
            return Err(order(f.handle));
        }
        last = Some(f.handle);
        let held = [f.frames, f.width | f.height, f.ticks].map(|v| v != 0);
        let asked = [FRAMES, SIZE, TICKS].map(|bit| f.asked & bit != 0);
        if f.asked > 7 || held.iter().zip(asked).any(|(h, a)| *h && !a) {
            return Err(unasked(f.handle));
        }
    }
    Ok(facts)
}
