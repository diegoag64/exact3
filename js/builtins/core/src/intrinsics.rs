//! Property layouts of the core intrinsics. The realm supplies their values
//! and retains their identities.
use super::GROUPS;

#[derive(Clone, Copy)]
pub struct Family {
    pub constructor: &'static str,
    pub methods: &'static str,
    pub length: i32,
    pub constructable: bool,
}

pub const FAMILIES: &[Family] = &[
    Family {
        constructor: "Object",
        methods: "object",
        length: 1,
        constructable: true,
    },
    Family {
        constructor: "Array",
        methods: "array",
        length: 1,
        constructable: true,
    },
    Family {
        constructor: "String",
        methods: "string",
        length: 1,
        constructable: true,
    },
    Family {
        constructor: "Number",
        methods: "number",
        length: 1,
        constructable: true,
    },
    Family {
        constructor: "Boolean",
        methods: "boolean",
        length: 1,
        constructable: true,
    },
    Family {
        constructor: "Symbol",
        methods: "symbol",
        length: 0,
        constructable: false,
    },
    Family {
        constructor: "Promise",
        methods: "promise",
        length: 1,
        constructable: true,
    },
    Family {
        constructor: "Map",
        methods: "map",
        length: 0,
        constructable: true,
    },
    Family {
        constructor: "Set",
        methods: "set",
        length: 0,
        constructable: true,
    },
    Family {
        constructor: "WeakMap",
        methods: "weakMap",
        length: 0,
        constructable: true,
    },
    Family {
        constructor: "WeakSet",
        methods: "weakSet",
        length: 0,
        constructable: true,
    },
    Family {
        constructor: "BigInt",
        methods: "bigint",
        length: 1,
        constructable: false,
    },
    Family {
        constructor: "Date",
        methods: "date",
        length: 7,
        constructable: true,
    },
    Family {
        constructor: "Iterator",
        methods: "iterator-prototype",
        length: 0,
        constructable: true,
    },
];

/// The length of each group under fuel schedule 3. Identities are appended
/// to a group or as a new group, never inserted, so an identity past these
/// lengths entered with schedule 4; a checkpoint written under schedule 3
/// installs only the identities that schedule had.
const SCHEDULE_3_LENGTHS: [u8; 43] = [
    77, 22, 6, 2, 36, 27, 3, 6, 4, 25, 2, 9, 14, 4, 3, 6, 3, 2, 1, 8, 6, 2, 2, 1, 3, 3, 24, 1, 2,
    13, 2, 3, 3, 43, 1, 4, 1, 1, 1, 11, 2, 2, 2,
];

/// Identities appended after schedule 4, by group and name, with the
/// schedule that introduced each.
const LATER: &[(&str, &str, u32)] = &[("array", "at", 5), ("global", "\0argumentCount", 7)];

/// The first fuel schedule whose realms install identity `id`.
pub fn introduced(id: u16) -> u32 {
    let (group, slot) = (usize::from(id >> 8), id & 255);
    let later = GROUPS.get(group).and_then(|(_, name, members)| {
        let member = members.get(usize::from(slot))?.name();
        LATER
            .iter()
            .find(|(g, m, _)| g == name && *m == member)
            .map(|later| later.2)
    });
    match (later, SCHEDULE_3_LENGTHS.get(group)) {
        (Some(schedule), _) => schedule,
        (None, Some(&length)) if slot < u16::from(length) => 3,
        _ => 4,
    }
}

pub fn members(group: &str) -> impl Iterator<Item = (u16, &'static str, i32)> {
    let index = GROUPS.iter().position(|(_, name, _)| *name == group);
    index.into_iter().flat_map(move |g| {
        GROUPS[g]
            .2
            .iter()
            .enumerate()
            .map(move |(slot, &operation)| {
                let name = operation.name();
                let id = ((g as u16) << 8) | slot as u16;
                (id, name, method_length(GROUPS[g].1, name))
            })
    })
}

fn method_length(group: &str, name: &str) -> i32 {
    match (group, name) {
        ("Iterator", "from" | "zip" | "zipKeyed") => 1,
        ("Iterator", "concat") => 0,
        ("normalize", _) => 0,
        ("Promise", "withResolvers") | ("promise-keyed", _) => 0,
        ("Array", "of")
        | ("TypedArray", "of" | "get [Symbol.species]")
        | ("typed-array-tag", _) => 0,
        ("iterator-prototype", "toArray") | ("iterator-wrapper" | "iterator-helper", _) => 0,
        ("iterator-prototype", _) => 1,
        (
            "Object",
            "assign"
            | "create"
            | "hasOwn"
            | "is"
            | "setPrototypeOf"
            | "defineProperties"
            | "getOwnPropertyDescriptor",
        ) => 2,
        ("Object", "defineProperty") => 3,
        ("object", "__defineGetter__" | "__defineSetter__") => 2,
        ("object-proto", "get __proto__") => 0,
        ("object", "toString" | "valueOf")
        | ("array", "pop" | "shift" | "reverse" | "values" | "keys" | "entries" | "toString")
        | ("typed-array", "values" | "keys" | "entries")
        | ("string-keyed", "[Symbol.iterator]") => 0,
        ("array", "slice" | "splice") => 2,
        ("array", "toReversed") => 0,
        ("array", "toSpliced" | "with") => 2,
        (
            "string",
            "trim" | "trimStart" | "trimEnd" | "toLowerCase" | "toUpperCase" | "toString"
            | "valueOf" | "big" | "blink" | "bold" | "fixed" | "italics" | "small" | "strike"
            | "sub" | "sup",
        ) => 0,
        ("string", "slice" | "substring" | "substr" | "replace" | "replaceAll" | "split") => 2,
        ("number", "valueOf") | ("boolean" | "symbol", "toString" | "valueOf") => 0,
        ("map" | "set" | "weakMap" | "weakSet", "clear" | "keys" | "values" | "entries") => 0,
        ("map" | "weakMap", "set" | "getOrInsert" | "getOrInsertComputed")
        | ("Map" | "Object", "groupBy") => 2,
        ("promise", "then") | ("Math", "pow" | "atan2" | "min" | "max" | "imul" | "hypot") => 2,
        ("Math", "random") | ("iterator", "next") => 0,
        ("JSON", "parse") | ("global" | "Number", "parseInt") => 2,
        ("JSON", "stringify") => 3,
        ("Reflect", "apply" | "defineProperty" | "set") => 3,
        (
            "Reflect",
            "construct"
            | "deleteProperty"
            | "get"
            | "getOwnPropertyDescriptor"
            | "has"
            | "setPrototypeOf",
        ) => 2,
        ("BigInt", "asIntN" | "asUintN") => 2,
        ("bigint", "valueOf" | "toString" | "toLocaleString") => 0,
        ("Date", "now") => 0,
        ("Date", "UTC") => 7,
        (
            "date",
            "getDate" | "getDay" | "getFullYear" | "getHours" | "getMilliseconds" | "getMinutes"
            | "getMonth" | "getSeconds" | "getTime" | "getTimezoneOffset" | "getUTCDate"
            | "getUTCDay" | "getUTCFullYear" | "getUTCHours" | "getUTCMilliseconds"
            | "getUTCMinutes" | "getUTCMonth" | "getUTCSeconds" | "toDateString" | "toISOString"
            | "toLocaleDateString" | "toLocaleTimeString" | "toTimeString" | "toUTCString"
            | "toLocaleString" | "toString" | "valueOf",
        ) => 0,
        ("date", "getYear") => 0,
        ("date", "setMonth" | "setUTCMonth" | "setSeconds" | "setUTCSeconds") => 2,
        ("date", "setFullYear" | "setUTCFullYear" | "setMinutes" | "setUTCMinutes") => 3,
        ("date", "setHours" | "setUTCHours") => 4,
        ("array", "copyWithin") => 2,
        ("array" | "object" | "number" | "typed-array", "toLocaleString")
        | ("string", "toLocaleLowerCase" | "toLocaleUpperCase") => 0,
        _ => 1,
    }
}

pub fn constants(group: &str) -> impl Iterator<Item = (&'static str, f64)> + use<'_> {
    let names: &[&str] = match group {
        "Math" => &[
            "E", "LN10", "LN2", "LOG10E", "LOG2E", "PI", "SQRT1_2", "SQRT2",
        ],
        "Number" => &[
            "MAX_SAFE_INTEGER",
            "MIN_SAFE_INTEGER",
            "EPSILON",
            "MAX_VALUE",
            "MIN_VALUE",
            "NaN",
            "POSITIVE_INFINITY",
            "NEGATIVE_INFINITY",
        ],
        _ => &[],
    };
    names
        .iter()
        .filter_map(move |&name| super::constant(group, name.as_bytes()).map(|v| (name, v)))
}
