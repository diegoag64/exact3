#![allow(dead_code)] // The native histories share the maker without the driver.

use exact_store_api::Operation;
use std::fmt;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum EditKind {
    #[default]
    Stamp,
    Whole,
    Resize,
}

impl EditKind {
    pub const USAGE: &str = "  edits=stamp   Stamp the last four bytes (default).\n  edits=whole   Replace every byte at the same length.\n  edits=resize  Replace every byte and change length by 1 to 16 bytes.";

    pub fn argument(word: Option<&str>) -> Self {
        match word {
            None | Some("edits=stamp") => Self::Stamp,
            Some("edits=whole") => Self::Whole,
            Some("edits=resize") => Self::Resize,
            Some(word) => {
                panic!("unknown edit choice {word}; use edits=stamp, edits=whole or edits=resize")
            }
        }
    }
}

impl fmt::Display for EditKind {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(match self {
            Self::Stamp => "stamp",
            Self::Whole => "whole",
            Self::Resize => "resize",
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Row {
    id: u32,
    len: usize,
    fill_stamp: Option<u32>,
}

impl Row {
    pub fn new(mixed: bool, id: u32) -> Self {
        let len = match (mixed, id % 2) {
            (false, _) => 200,
            (true, 0) => 100,
            (true, _) => 16 * 1024,
        };
        Self {
            id,
            len,
            fill_stamp: None,
        }
    }

    /// A row whose value is always `len` bytes.
    pub fn sized(id: u32, len: usize) -> Self {
        Self {
            id,
            len,
            fill_stamp: None,
        }
    }

    pub fn stamped_fill(self, stamp: u32) -> Self {
        Self {
            fill_stamp: Some(stamp),
            ..self
        }
    }

    pub fn with_length(self, len: usize) -> Self {
        Self { len, ..self }
    }

    pub fn len(self, revision: Option<u32>, kind: EditKind) -> usize {
        if kind == EditKind::Resize && revision.is_some_and(|n| n % 2 == 1) {
            self.len + (self.id % 16 + 1) as usize
        } else {
            self.len
        }
    }

    fn replacement(self, revision: u32, offset: usize, original: u8, plain: u8) -> u8 {
        let pattern = self
            .id
            .wrapping_add(revision.rotate_right((offset % 4) as u32 * 8))
            .wrapping_add(offset as u32);
        // Adjacent revisions use disjoint nonzero masks. Skip the original
        // unstamped byte too, so an edit can follow either fill representation.
        let group = (revision % 2) as u8 * 127;
        let byte = original ^ (group + 1 + (pattern % 126) as u8);
        if byte == plain {
            original ^ (group + 127)
        } else {
            byte
        }
    }

    pub fn first(self, revision: Option<u32>, kind: EditKind) -> u8 {
        let plain = (self.id % 251) as u8;
        match revision {
            Some(n) if kind != EditKind::Stamp => self.replacement(n, 0, plain, plain),
            _ => plain,
        }
    }

    pub fn value(self, revision: Option<u32>, kind: EditKind) -> Vec<u8> {
        let plain = (self.id % 251) as u8;
        let mut bytes = vec![plain; self.len(revision, kind)];
        let start = self.len - 4;
        let stamp = if kind == EditKind::Stamp {
            revision.or(self.fill_stamp)
        } else {
            self.fill_stamp
        };
        if let Some(stamp) = stamp {
            bytes[start..start + 4].copy_from_slice(&stamp.to_be_bytes());
        }
        if let Some(n) = revision.filter(|_| kind != EditKind::Stamp) {
            for (offset, byte) in bytes.iter_mut().enumerate() {
                *byte = self.replacement(n, offset, *byte, plain);
            }
        }
        bytes
    }

    pub fn put(self, revision: Option<u32>, kind: EditKind) -> Operation {
        Operation::Put(self.id.to_be_bytes().into(), self.value(revision, kind))
    }
}

pub(crate) struct Revisions {
    pub kind: EditKind,
    rows: Vec<u32>,
}

impl Revisions {
    pub fn new(kind: EditKind, rows: u32) -> Self {
        Self {
            kind,
            rows: vec![0; rows as usize],
        }
    }

    pub fn next(&mut self, id: u32, stamp: u32) -> u32 {
        let previous = &mut self.rows[id as usize];
        *previous = match self.kind {
            EditKind::Stamp => stamp,
            EditKind::Whole | EditKind::Resize => {
                previous.checked_add(1).expect("too many edits of one row")
            }
        };
        *previous
    }

    pub fn get(&self, id: u32) -> Option<u32> {
        let revision = self.rows[id as usize];
        (revision != 0).then_some(revision)
    }
}
