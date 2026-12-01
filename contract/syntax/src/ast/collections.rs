use super::{File, NameSpans};
use crate::Span;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct CollectionSyntax {
    pub(crate) declarations: Vec<CollectionDecl>,
    pub(crate) writes: BTreeMap<Span, CollectionWrite>,
    pub(crate) reads: Vec<Span>,
}

/// `from <source>(…)`: the declared source whose one reply holds a served collection's rows.
#[derive(Debug, Clone, PartialEq)]
pub struct ServedFrom {
    /// The source's name.
    pub source: String,
    /// The authored source name.
    pub span: Span,
    /// The call's arguments; a served collection's source takes none in this slice.
    pub arguments: Vec<super::Expr>,
}

/// One collection and its single order (LLP 1172.026.006): its rows are the origin's, or a
/// declared source's when it is served.
#[derive(Debug, Clone, PartialEq)]
pub struct CollectionDecl {
    /// The collection's name.
    pub name: String,
    /// Its declared row shape.
    pub shape: String,
    /// The authored shape name.
    pub shape_span: Span,
    /// The field holding each row's key: a string, or for a served collection a number.
    pub key: String,
    /// The field in the single order.
    pub order: String,
    /// The order keyword.
    pub order_span: Span,
    /// The declaration keyword.
    pub span: Span,
    /// The authored authority word: `origin`, or `from` before a served collection's source.
    pub origin_span: Span,
    /// A served collection's source; none for an origin collection.
    pub served: Option<ServedFrom>,
    /// The authored key field.
    pub key_span: Span,
}

/// The point operation requested by a collection write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionOp {
    /// Insert a row with a generated key.
    Add,
    /// Store a row with a supplied key.
    Put,
    /// Change the named fields of the row at a key.
    Set,
    /// Remove a row by key.
    Remove,
}

/// Authored operands beside a write statement's argument expressions.
#[derive(Debug, Clone, PartialEq)]
pub struct CollectionWrite {
    /// The action containing the authored statement.
    pub action: Span,
    /// The collection being written.
    pub target: String,
    /// The collection name's range.
    pub target_span: Span,
    /// The requested point operation.
    pub op: CollectionOp,
    /// The operation's name, where a refusal of the call as a whole points.
    pub op_span: Span,
    /// An optional status name and its range.
    pub result: Option<(String, Span)>,
}

impl NameSpans {
    /// Collection writes by the span of their statement.
    pub fn collection_writes(&self) -> impl Iterator<Item = (&Span, &CollectionWrite)> {
        self.collections.iter().flat_map(|syntax| &syntax.writes)
    }

    /// The list operands of collection repeats with a key supplied by the declaration.
    pub fn collection_reads(&self) -> &[Span] {
        self.collections
            .as_deref()
            .map_or(&[], |syntax| &syntax.reads)
    }
}

impl File {
    /// The collections declared by the file, in source order.
    pub fn collections(&self) -> &[CollectionDecl] {
        self.names
            .collections
            .as_deref()
            .map_or(&[], |syntax| &syntax.declarations)
    }
}
