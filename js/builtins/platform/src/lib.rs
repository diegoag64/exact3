#![forbid(unsafe_code)]
//! Build inputs for the optional platform units (LLP 1189 E7, E9).
use exact_js_vm_api::{
    platform::{self, HostEntry, Operation},
    BuiltinUnit,
};

pub struct Unit {
    pub bit: BuiltinUnit,
    pub module: &'static str,
    pub source: &'static str,
    pub entries: &'static [HostEntry<'static>],
    /// Units whose modules this unit imports.
    pub requires: u32,
}

pub const UNITS: &[Unit] = &[
    Unit {
        bit: BuiltinUnit::Fetch,
        module: platform::module(BuiltinUnit::Fetch),
        source: include_str!("fetch.mjs"),
        entries: &[HostEntry {
            module: platform::module(BuiltinUnit::Fetch),
            name: "request",
            operation: Operation::Fetch as u32,
            arguments: 4,
            asynchronous: true,
        }],
        requires: BuiltinUnit::Url as u32,
    },
    Unit {
        bit: BuiltinUnit::Url,
        module: platform::module(BuiltinUnit::Url),
        source: include_str!("url.mjs"),
        entries: &[],
        requires: 0,
    },
    Unit {
        bit: BuiltinUnit::Console,
        module: platform::module(BuiltinUnit::Console),
        source: include_str!("console.mjs"),
        entries: &[HostEntry {
            module: platform::module(BuiltinUnit::Console),
            name: "write",
            operation: Operation::ConsoleWrite as u32,
            arguments: 2,
            asynchronous: false,
        }],
        requires: 0,
    },
    Unit {
        bit: BuiltinUnit::TextEncoding,
        module: platform::module(BuiltinUnit::TextEncoding),
        source: include_str!("text-encoding.mjs"),
        entries: &[],
        requires: 0,
    },
    Unit {
        bit: BuiltinUnit::Timers,
        module: platform::module(BuiltinUnit::Timers),
        source: include_str!("timers.mjs"),
        entries: &[
            HostEntry {
                module: platform::module(BuiltinUnit::Timers),
                name: "schedule",
                operation: Operation::TimerSchedule as u32,
                arguments: 2,
                asynchronous: true,
            },
            HostEntry {
                module: platform::module(BuiltinUnit::Timers),
                name: "cancel",
                operation: Operation::TimerCancel as u32,
                arguments: 1,
                asynchronous: false,
            },
        ],
        requires: 0,
    },
    Unit {
        bit: BuiltinUnit::WebSocket,
        module: platform::module(BuiltinUnit::WebSocket),
        source: include_str!("socket.mjs"),
        entries: &[
            HostEntry {
                module: platform::module(BuiltinUnit::WebSocket),
                name: "open",
                operation: Operation::SocketOpen as u32,
                arguments: 2,
                asynchronous: true,
            },
            HostEntry {
                module: platform::module(BuiltinUnit::WebSocket),
                name: "send",
                operation: Operation::SocketSend as u32,
                arguments: 2,
                asynchronous: false,
            },
            HostEntry {
                module: platform::module(BuiltinUnit::WebSocket),
                name: "close",
                operation: Operation::SocketClose as u32,
                arguments: 3,
                asynchronous: true,
            },
            HostEntry {
                module: platform::module(BuiltinUnit::WebSocket),
                name: "receive",
                operation: Operation::SocketReceive as u32,
                arguments: 1,
                asynchronous: true,
            },
        ],
        requires: BuiltinUnit::Url as u32,
    },
];

/// The units `mask` names and the units they import.
pub fn selected(mask: u32) -> impl Iterator<Item = &'static Unit> {
    let mask = UNITS
        .iter()
        .filter(|unit| mask & unit.bit as u32 != 0)
        .fold(mask, |mask, unit| mask | unit.requires);
    UNITS.iter().filter(move |unit| mask & unit.bit as u32 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn seeded_registry_is_unique_and_selects_each_unit_independently() {
        let mut modules = BTreeSet::new();
        let mut operations = BTreeSet::new();
        let mut mask = 0;
        for unit in UNITS {
            let bit = unit.bit as u32;
            assert_eq!(mask & bit, 0);
            mask |= bit;
            assert!(modules.insert(unit.module));
            let selected: Vec<_> = selected(bit).map(|unit| unit.bit as u32).collect();
            assert_eq!(selected.iter().fold(0, |a, b| a | b), bit | unit.requires);
            for entry in unit.entries {
                assert_eq!(entry.module, unit.module);
                assert!(operations.insert(entry.operation));
            }
        }
        assert_eq!(mask, exact_js_vm_api::platform::UNITS);
        assert_eq!(selected(0).count(), 0);
    }
}
