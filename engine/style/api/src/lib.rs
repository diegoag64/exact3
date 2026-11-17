//! Development style facts (LLP 1172.020 E10); release hosts select no reader.
use serde::{Deserialize, Serialize};

/// A public source identity and its half-open byte range, with one-based positions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StyleRange {
    pub file: String,
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub col: u32,
    pub end_line: u32,
    pub end_col: u32,
}

/// One origin per resolved row. Inheritance references the ancestor's own record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StyleOrigin {
    Authored {
        range: StyleRange,
    },
    Shared {
        declaration: StyleRange,
        applying: StyleRange,
    },
    Token {
        name: String,
        binding: Box<StyleOrigin>,
        links: Vec<StyleRange>,
    },
    ComponentDefault {
        range: StyleRange,
    },
    Inherited {
        node: u32,
        property: String,
    },
    Default {
        owner: DefaultOwner,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultOwner {
    Platform,
    Css,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StyleValue {
    pub node: u32,
    pub property: String,
    pub value: String,
    pub origin: StyleOrigin,
}
/// The subject first, followed by referenced ancestors, each stored once.
pub type StyleTrace = Vec<StyleValue>;
