//! The optional platform units and their recorded operations (LLP 1189 E7, E9).
use crate::BuiltinUnit;

pub const UNITS: u32 = BuiltinUnit::Console as u32
    | BuiltinUnit::Fetch as u32
    | BuiltinUnit::Url as u32
    | BuiltinUnit::TextEncoding as u32
    | BuiltinUnit::Timers as u32
    | BuiltinUnit::WebSocket as u32;

/// The module whose evaluation installs a platform unit's globals. An
/// artifact that requires a unit embeds its module, or compilation refuses.
pub const fn module(unit: BuiltinUnit) -> &'static str {
    match unit {
        BuiltinUnit::Console => "exact:console",
        BuiltinUnit::Fetch => "exact:fetch",
        BuiltinUnit::Url => "exact:url",
        BuiltinUnit::TextEncoding => "exact:text-encoding",
        BuiltinUnit::Timers => "exact:timers",
        BuiltinUnit::WebSocket => "exact:socket",
        _ => "",
    }
}

/// Each platform unit with its module.
pub const MODULES: [(BuiltinUnit, &str); 6] = [
    (BuiltinUnit::Console, module(BuiltinUnit::Console)),
    (BuiltinUnit::Fetch, module(BuiltinUnit::Fetch)),
    (BuiltinUnit::Url, module(BuiltinUnit::Url)),
    (BuiltinUnit::TextEncoding, module(BuiltinUnit::TextEncoding)),
    (BuiltinUnit::Timers, module(BuiltinUnit::Timers)),
    (BuiltinUnit::WebSocket, module(BuiltinUnit::WebSocket)),
];

pub fn unit_for_global(name: &str) -> u32 {
    (match name {
        "console" => BuiltinUnit::Console,
        "fetch" | "Headers" | "Response" => BuiltinUnit::Fetch,
        "URL" | "URLSearchParams" => BuiltinUnit::Url,
        "TextEncoder" | "TextDecoder" => BuiltinUnit::TextEncoding,
        "setTimeout" | "clearTimeout" => BuiltinUnit::Timers,
        "WebSocket" => BuiltinUnit::WebSocket,
        _ => return 0,
    }) as u32
}

#[derive(Clone, Copy)]
pub struct HostEntry<'a> {
    pub module: &'a str,
    pub name: &'a str,
    pub operation: u32,
    pub arguments: u32,
    pub asynchronous: bool,
}

#[derive(Clone, Copy, Debug)]
#[repr(u32)]
pub enum Operation {
    /// Arguments are the level and a list of formatted strings. Reply undefined.
    ConsoleWrite = 256,
    /// Method, URL, list of header pairs and optional text body. The answer
    /// has status, headers (a list of pairs) and body (text).
    Fetch = 257,
    /// Arguments are a timer identity and a delay in milliseconds. The
    /// host answers true when due or false after a recorded cancellation.
    TimerSchedule = 258,
    /// An identity of a scheduled timer. The host acknowledges with undefined.
    TimerCancel = 259,
    /// A socket identity and URL. The completion signals that it opened.
    SocketOpen = 260,
    /// A socket identity and text frame, sent synchronously. Reply undefined.
    SocketSend = 261,
    /// A socket identity, close code and reason. The completion signals closure.
    SocketClose = 262,
    /// A socket identity. The completion is the next text frame the server
    /// sent on that socket, or null once the socket has closed.
    SocketReceive = 263,
}
