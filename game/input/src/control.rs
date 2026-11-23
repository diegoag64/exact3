//! Physical devices, connections, standard-layout controls and raw host events.
use crate::bindings::BindingError;
use exact_game_core::Pointer;
/// An opaque host-supplied identifier for one connected input device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConnectionId(pub u64);
/// The class of physical device a connection or prompt belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeviceKind {
    Keyboard,
    Gamepad,
    Pointer,
}
/// A physical device descriptor owned by the host; never enters a simulation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub kind: DeviceKind,
    pub name: String,
}
impl Device {
    pub fn new(kind: DeviceKind, name: impl Into<String>) -> Self {
        let name = name.into();
        Self { kind, name }
    }
    pub fn keyboard(n: impl Into<String>) -> Self {
        Self::new(DeviceKind::Keyboard, n)
    }
    pub fn gamepad(n: impl Into<String>) -> Self {
        Self::new(DeviceKind::Gamepad, n)
    }
    pub fn pointer(n: impl Into<String>) -> Self {
        Self::new(DeviceKind::Pointer, n)
    }
}
macro_rules! named_enum {
    ($(#[$m:meta])* pub enum $ty:ident { $($v:ident = $s:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $ty { $($v),+ }
        impl $ty {
            pub fn as_str(self) -> &'static str { match self { $(Self::$v => $s),+ } }
            pub fn parse(s: &str) -> Option<Self> { match s { $($s => Some(Self::$v),)+ _ => None } }
        }
    };
    ($(#[$m:meta])* pub enum $ty:ident : $ax:ident { $($v:ident = $s:literal => [$($a:ident),+]),+ $(,)? }) => {
        named_enum! { $(#[$m])* pub enum $ty { $($v = $s),+ } }
        impl $ty {
            pub(crate) fn axes(self) -> &'static [$ax] { match self { $(Self::$v => &[$($ax::$a),+]),+ } }
        }
    };
}
named_enum! {
    /// Standard-layout gamepad buttons (W3C Gamepad API mapping).
    pub enum GamepadButton {
        South = "GamepadSouth", East = "GamepadEast", West = "GamepadWest", North = "GamepadNorth",
        L1 = "GamepadL1", R1 = "GamepadR1", L2 = "GamepadL2", R2 = "GamepadR2",
        Select = "GamepadSelect", Start = "GamepadStart", L3 = "GamepadL3", R3 = "GamepadR3",
        Up = "GamepadUp", Down = "GamepadDown", Left = "GamepadLeft", Right = "GamepadRight",
        Home = "GamepadHome",
    }
}
named_enum! {
    /// Standard-layout scalar gamepad axes (`+x` right, `+y` up).
    pub enum GamepadAxis {
        LeftX = "GamepadLeftX", LeftY = "GamepadLeftY",
        RightX = "GamepadRightX", RightY = "GamepadRightY",
        LeftTrigger = "GamepadLeftTrigger", RightTrigger = "GamepadRightTrigger",
    }
}
named_enum! {
    /// Bindable gamepad axis sources: 2D sticks, combined triggers, or one axis.
    pub enum AxisSource : GamepadAxis {
        LeftStick = "GamepadLeftStick" => [LeftX, LeftY], RightStick = "GamepadRightStick" => [RightX, RightY],
        Triggers = "GamepadTriggers" => [LeftTrigger, RightTrigger],
        LeftX = "GamepadLeftX" => [LeftX], LeftY = "GamepadLeftY" => [LeftY],
        RightX = "GamepadRightX" => [RightX], RightY = "GamepadRightY" => [RightY],
        LeftTrigger = "GamepadLeftTrigger" => [LeftTrigger], RightTrigger = "GamepadRightTrigger" => [RightTrigger],
    }
}
named_enum! {
    /// Standard pointer buttons.
    pub enum PointerButton {
        Left = "MouseLeft", Right = "MouseRight", Middle = "MouseMiddle",
        Back = "MouseBack", Forward = "MouseForward",
    }
}
/// One physical digital control: a key code, a gamepad button, or a pointer button.
/// Keyboard controls use W3C `KeyboardEvent.code` values such as `KeyW` and `Space`;
/// pointer buttons use `MouseLeft`, `MouseMiddle`, `MouseRight`, `MouseBack`, or `MouseForward`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Control {
    Key(String),
    GamepadButton(GamepadButton),
    PointerButton(PointerButton),
}
impl Control {
    pub fn kind(&self) -> DeviceKind {
        match self {
            Self::Key(_) => DeviceKind::Keyboard,
            Self::GamepadButton(_) => DeviceKind::Gamepad,
            Self::PointerButton(_) => DeviceKind::Pointer,
        }
    }
    pub fn as_str(&self) -> &str {
        match self {
            Self::Key(c) => c,
            Self::GamepadButton(b) => b.as_str(),
            Self::PointerButton(b) => b.as_str(),
        }
    }
    pub fn parse(name: &str) -> Result<Self, BindingError> {
        GamepadButton::parse(name)
            .map(Self::GamepadButton)
            .or_else(|| PointerButton::parse(name).map(Self::PointerButton))
            .or_else(|| is_known_key_code(name).then(|| Self::Key(name.into())))
            .ok_or_else(|| BindingError::UnknownControl(name.into()))
    }
    pub(crate) fn channel(&self) -> &str {
        match self {
            Self::GamepadButton(GamepadButton::L2) => GamepadAxis::LeftTrigger.as_str(),
            Self::GamepadButton(GamepadButton::R2) => GamepadAxis::RightTrigger.as_str(),
            _ => self.as_str(),
        }
    }
}
/// Four physical keyboard keys `[up, down, left, right]` forming one 2D axis.
pub type CompositeKeys = [String; 4];
/// A raw device event delivered by the host for one connection.
#[derive(Clone, Debug, PartialEq)]
pub enum RawEvent {
    Key { code: String, down: bool },
    GamepadButton { button: GamepadButton, down: bool },
    GamepadAxis { axis: GamepadAxis, value: f32 },
    PointerButton { button: PointerButton, down: bool },
    Pointer(Pointer),
}
/// A physical control and device kind for a UI prompt glyph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub kind: DeviceKind,
    pub control: String,
}
const KNOWN_KEYS: &str = "AltLeft AltRight ArrowDown ArrowLeft ArrowRight ArrowUp Backquote \
    Backslash Backspace BracketLeft BracketRight CapsLock Comma ControlLeft ControlRight Delete \
    End Enter Equal Escape Home Insert IntlBackslash MetaLeft MetaRight Minus NumpadAdd \
    NumpadDecimal NumpadDivide NumpadEnter NumpadEqual NumpadMultiply NumpadSubtract PageDown \
    PageUp Period Quote Semicolon ShiftLeft ShiftRight Slash Space Tab";
pub(crate) fn is_known_key_code(c: &str) -> bool {
    let one = |p, f: fn(&u8) -> bool| {
        c.strip_prefix(p)
            .is_some_and(|r| r.len() == 1 && f(&r.as_bytes()[0]))
    };
    let f = c.strip_prefix('F').is_some_and(|r| {
        !r.starts_with('0') && r.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n))
    });
    one("Key", u8::is_ascii_uppercase)
        || one("Digit", u8::is_ascii_digit)
        || one("Numpad", u8::is_ascii_digit)
        || f
        || KNOWN_KEYS.split(' ').any(|k| k == c)
}
