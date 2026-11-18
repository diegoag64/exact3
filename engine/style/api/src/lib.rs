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
    /// Omitted intent, followed by this reader's independently resolved default.
    Omitted {
        record: OmittedReader,
        default: Box<StyleOrigin>,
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
    /// The live declaration decision for a conditional class, state part or token mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<SelectedDeclaration>,
}
/// A decision is separate from its origin: two declarations may resolve to one value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectedDeclaration {
    pub candidates: Vec<StyleRange>,
    /// None when no authored candidate applies; the value's origin names the fallback.
    pub winner: Option<usize>,
    pub inputs: Vec<SelectionInput>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SelectionInput {
    Condition {
        value: bool,
        reads: Vec<String>,
    },
    State {
        name: String,
        value: bool,
        reads: Vec<String>,
    },
    Mode {
        axis: String,
        value: String,
    },
}
/// The subject first, followed by referenced ancestors, each stored once.
pub type StyleTrace = Vec<StyleValue>;

/// One unconditional alias to an inherited dial, with no observed value or owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OmittedReader {
    pub token: String,
    pub applying: StyleRange,
    pub alias: StyleRange,
    pub dial: String,
    pub declaration: StyleRange,
    pub kind: String,
    pub value: String,
}
