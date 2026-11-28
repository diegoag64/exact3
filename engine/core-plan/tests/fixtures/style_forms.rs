//! The value forms of each style field the census admits computed, shared by the
//! scene comparison and the whole-note comparison with the runner.
#![allow(dead_code)]

/// A value form as written in source: a bare number or a quoted string.
#[derive(Clone, Copy)]
pub enum Form {
    Num(&'static str),
    Str(&'static str),
}

impl Form {
    pub fn source(self) -> String {
        match self {
            Form::Num(n) => n.to_owned(),
            Form::Str(s) => format!("{s:?}"),
        }
    }
}

use Form::{Num, Str};

/// Every CSS colour name in the colour crate's own table.
pub fn named_colours() -> Vec<&'static str> {
    let table = include_str!("../../../../color/src/named.rs");
    let names: Vec<_> = table
        .lines()
        .filter_map(|l| l.trim().strip_prefix("(\"")?.split_once('"'))
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names.len(), 148, "the colour table's row shape changed");
    names
}

const COLOURS: &[&str] = &[
    "#fff",
    "#FfF",
    "#ffff",
    "#1234",
    "#123456",
    "#12345678",
    "#AbCdEf",
    "RED",
    "transparent",
    "currentcolor",
    "rgb(1, 2, 3)",
    "rgb(1 2 3 / 50%)",
    "rgba(10,20,30,0.5)",
    "hsl(120 50% 50%)",
    "hwb(120 10% 10%)",
    "oklch(0.5 0.1 120)",
    "color(display-p3 1 0 0)",
    "#12",
    "#12345",
    "#gggggg",
    "notacolour",
    "",
    " #123456",
];

const SIZES: &[Form] = &[
    Num("0"),
    Num("12"),
    Num("13.1"),
    Num("13.125"),
    Num("1000"),
    Str("12"),
    Str("12px"),
    Str("13.1px"),
    Str("0.8125em"),
    Str("1.5em"),
    Str("-1em"),
    Str("120%"),
    Str("1rem"),
    Str("12pt"),
    Str("large"),
    Str("smaller"),
    Str("-exact-body"),
    Str("-exact-headline"),
    Str("-apple-system-title1"),
    Str("-exact-nothing"),
    Str("-1px"),
    Str("abc"),
    Str(""),
];

const WEIGHTS: &[Form] = &[
    Num("100"),
    Num("400"),
    Num("550"),
    Num("650.5"),
    Num("1000"),
    Num("0"),
    Num("1001"),
    Str("bold"),
    Str("normal"),
    Str("bolder"),
    Str("lighter"),
    Str("550"),
    Str("BOLD"),
    Str("x"),
    Str(""),
];

const ALIGNS: &[Form] = &[
    Str("left"),
    Str("center"),
    Str("right"),
    Str("justify"),
    Str("start"),
    Str("end"),
    Str("CENTER"),
    Str("match-parent"),
    Str("middle"),
    Str(""),
];

const DIRECTIONS: &[Form] = &[Str("ltr"), Str("rtl"), Str("RTL"), Str("auto"), Str("")];

/// A property the census admits computed, a valid value of each type to edit from, and
/// its forms.
pub fn computed() -> Vec<(&'static str, [Form; 2], Vec<Form>)> {
    let mut colours: Vec<Form> = COLOURS.iter().map(|&c| Str(c)).collect();
    colours.extend(named_colours().into_iter().map(Str));
    vec![
        ("color", [Str("#123456"), Str("#123456")], colours),
        ("font-size", [Num("12"), Str("12px")], SIZES.to_vec()),
        ("font-weight", [Num("500"), Str("bold")], WEIGHTS.to_vec()),
        ("text-align", [Str("left"), Str("left")], ALIGNS.to_vec()),
        ("direction", [Str("ltr"), Str("ltr")], DIRECTIONS.to_vec()),
    ]
}
