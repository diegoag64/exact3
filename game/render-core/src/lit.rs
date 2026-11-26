//! A lit view's statement: the views a game asks a renderer to light, and what it
//! refuses of one, which a host raises where the statement is made. A statement
//! of a view that is attached is the host's to refuse: it knows its views.

use crate::Renderer;
use exact_game_core::data::refusal::Fragment;
use exact_game_core::ViewId;

/// The views asked lit, a bit an id, and the first statement refused and not yet
/// raised: its refusal's maker and the view's id, made when it is raised.
#[derive(Default)]
pub(crate) struct Lit {
    asked: u64,
    refused: Option<(Maker, u32)>,
}

/// What makes a refusal from the view's id.
type Maker = fn(u32) -> Fragment;

fn bit(view: ViewId) -> Option<u64> {
    1u64.checked_shl(view.0)
}

impl Lit {
    /// Asks for `view` lit, or keeps the refusal of the statement: an id the mask
    /// cannot hold, or a renderer with no lit post when it is made, unless the
    /// renderer's seeded fault drops that refusal.
    pub(crate) fn state(&mut self, view: ViewId, posted: bool, dropped: [bool; 2]) {
        let why: Maker = match bit(view) {
            None if dropped[0] => return,
            None => lit_wide,
            Some(_) if !posted && !dropped[1] => lit_unposted,
            Some(bit) => return self.asked |= bit,
        };
        self.refused.get_or_insert((why, view.0));
    }

    /// Takes back a statement a host refused, so nothing later is refused for it.
    pub(crate) fn unask(&mut self, view: ViewId) {
        self.asked &= !bit(view).unwrap_or(0);
    }

    pub(crate) fn asked(&self, view: ViewId) -> bool {
        bit(view).is_some_and(|bit| self.asked & bit != 0)
    }
}

impl Renderer {
    /// Takes back the statement that `view` be lit: a host calls it for one it
    /// refused as late, so the next producers it runs are not refused for it.
    pub fn unlight(&mut self, view: ViewId) {
        self.lit.unask(view);
    }

    /// The first lit view's statement refused since the last call: what a host
    /// raises after it hands the renderer to a game's producers.
    #[inline]
    pub fn unlit(&mut self) -> Result<(), Fragment> {
        self.lit
            .refused
            .take()
            .map_or(Ok(()), |(why, view)| Err(why(view)))
    }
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
// The page's table reads these rows; a host shows them as the session's refusal.
refusals! {
    lit_wide(view: u32) = "E0177": "view {view} is asked lit, and a renderer lights the views 0 to 63; fix: give the lit view an id under 64";
    lit_unposted(view: u32) = "E0179": "view {view} is asked lit, and its renderer has no lit post producer; fix: add `Post::builtins().lit()` to the renderer before lighting the view, or leave it unlit";
}
