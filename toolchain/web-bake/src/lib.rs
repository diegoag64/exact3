//! The optional Rust data evaluator for static web publication.
mod interpreter;
pub use interpreter::{Batch, Module};

use serde::Serialize;

pub const MAX_VALUE_BYTES: usize = 16 << 20;
pub const MAX_MEMORY_BYTES: usize = 64 << 20;
const MAX_TABLE_ELEMENTS: u64 = 1 << 20;

#[derive(Debug, Serialize)]
pub struct Refusal {
    pub id: &'static str,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl Refusal {
    pub fn new(id: &'static str, detail: impl Into<String>) -> Self {
        Self {
            id,
            detail: detail.into(),
            source: None,
        }
    }

    pub fn at(mut self, source: &str) -> Self {
        self.source = Some(source.into());
        self
    }
}

/// Work is counted only in development builds of the toolchain part.
#[derive(Default)]
pub struct Work {
    #[cfg(debug_assertions)]
    counts: [std::cell::Cell<usize>; 3],
}

impl Work {
    pub fn built(&self) {
        #[cfg(debug_assertions)]
        self.count(0);
    }

    #[cfg(debug_assertions)]
    fn count(&self, operation: usize) {
        self.counts[operation].set(self.counts[operation].get() + 1);
    }

    #[cfg(debug_assertions)]
    pub fn counts(&self) -> [usize; 3] {
        self.counts.each_ref().map(std::cell::Cell::get)
    }
}
