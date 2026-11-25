//! Binding and lifecycle refusal fragments for a delivery's sidecar.
use crate::{BindingError, HubError};
use exact_game_core::data::refusal::Fragment;

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusalFault {
    Sentence,
    Arguments,
}

macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $(pub(crate) fn $name($($arg: $ty,)* _fault: Option<RefusalFault>) -> Fragment {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            {
                let prefix = "";
                #[cfg(debug_assertions)]
                let prefix = if _fault == Some(RefusalFault::Sentence) { "refused: " } else { prefix };
                let text = format!("{prefix}{}", format_args!($message));
                let arguments = vec![$($arg.into()),*];
                #[cfg(debug_assertions)]
                let arguments = if _fault == Some(RefusalFault::Arguments) { vec![] } else { arguments };
                Fragment::new(text, $code, arguments)
            }
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            { Fragment::delivery($code, vec![$($arg.into()),*]) }
        })*
    };
}

refusals! {
    dead_zone(value: f32) = "E0403": "invalid axis: dead_zone {value}; use a finite value in [0, 1)";
    scale(value: f32) = "E0404": "invalid axis: scale {value}; use a nonzero finite scale in [-1024, 1024]";
    overlap(player: u8, first: String, target: String, second: String, other: String) = "E0405": "ambiguous binding for p{player}: `{first}` (`{target}`) vs `{second}` (`{other}`); remove one overlapping binding";
    target(target: String) = "E0406": "invalid target `{target}`; use nonempty ASCII graphic characters except #, with no spaces or newlines";
    parse(line: usize, why: String) = "E0407": "bindings line {line}: {why}";
    duplicate(id: u64) = "E0410": "connection {id} already joined; leave it before joining again";
    absent(id: u64) = "E0411": "connection {id} is not joined; join it first";
    order(at: u64, last: u64) = "E0412": "hub tick {at} precedes {last}; use a tick at or after {last}";
}

impl BindingError {
    /// Carries the refusal as a code and plain arguments to a host's sidecar.
    pub fn into_fragment(self) -> Fragment {
        self.fragment(None)
    }
    fn fragment(self, fault: Option<RefusalFault>) -> Fragment {
        match self {
            Self::InvalidAxis(true, bits) => dead_zone(f32::from_bits(bits), fault),
            Self::InvalidAxis(false, bits) => scale(f32::from_bits(bits), fault),
            Self::UnknownControl(name) => {
                #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
                return Fragment::new(
                    Self::UnknownControl(name.clone()).to_string(),
                    "E0402",
                    vec![name.into()],
                );
                #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
                return Fragment::delivery("E0402", vec![name.into()]);
            }
            Self::Ambiguous(player, first, target, second, other) => {
                overlap(player.0, first, target, second, other, fault)
            }
            Self::InvalidTarget(name) => target(name, fault),
            Self::Parse(line, why) => parse(line, why, fault),
        }
    }
}

impl HubError {
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn into_fragment_seeded(self, fault: RefusalFault) -> Fragment {
        self.fragment(Some(fault))
    }

    /// Carries the refusal as a code and plain arguments to a host's sidecar.
    pub fn into_fragment(self) -> Fragment {
        self.fragment(None)
    }
    fn fragment(self, fault: Option<RefusalFault>) -> Fragment {
        match self {
            Self::Bindings(error) => error.fragment(fault),
            Self::DuplicateConnection(id) => duplicate(id.0, fault),
            Self::UnknownConnection(id) => absent(id.0, fault),
            Self::OutOfOrder(at, last) => order(at.0, last.0, fault),
        }
    }
}

pub(crate) fn display(error: Fragment, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    return std::fmt::Display::fmt(&error, f);
    #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
    f.write_str(error.data.code)
}
