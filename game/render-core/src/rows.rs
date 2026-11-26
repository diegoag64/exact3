//! The rows a sync gives a producer: a change, or a key it was given before.

use exact_game_core::data::KeyMap;
use exact_game_core::{Look, LookChange, Looks, Owner};

/// A row a producer is given: a change, which reads its own row, or a key it was
/// given before. A store that starts over yields each of its rows as a change,
/// which the key gives way to, so a key left over is a row gone.
#[derive(Clone, Copy)]
pub(crate) enum LookRow<'a> {
    Changed(LookChange<'a>),
    Known(&'a Owner, u64),
}

impl<'a> LookRow<'a> {
    pub(crate) fn key(&self) -> (&'a Owner, u64) {
        match *self {
            LookRow::Changed(change) => (change.owner(), change.look()),
            LookRow::Known(owner, look) => (owner, look),
        }
    }
    /// Orders a change ahead of a key that names the same row.
    pub(crate) fn order(&self) -> ((&'a Owner, u64), bool) {
        (self.key(), matches!(self, LookRow::Known(..)))
    }
    /// `search` is the seed `SearchChangedLook`: a change found by its key.
    pub(crate) fn value<L: Look>(&self, looks: &'a Looks, search: bool) -> Option<&'a L> {
        match *self {
            LookRow::Changed(c) if cfg!(debug_assertions) && search => {
                Some(looks.row(c.owner())?.0)
            }
            LookRow::Changed(change) => Some(change.value::<L>()?.0),
            LookRow::Known(..) => None,
        }
    }
}

/// The rows a sync gives each producer, and the owners whose places changed.
pub(crate) struct Rows<'a> {
    pub by: Vec<Vec<LookRow<'a>>>,
    pub placed: Vec<Owner>,
}

impl<'a> Rows<'a> {
    /// Allocates nothing until a row is pushed.
    pub fn new() -> Rows<'a> {
        Rows {
            by: Vec::new(),
            placed: Vec::new(),
        }
    }
    pub fn push(&mut self, producer_of: &KeyMap<u64, u32>, row: LookRow<'a>) {
        match producer_of.get(row.key().1) {
            Some(&producer) => {
                let at = producer as usize;
                if self.by.len() <= at {
                    self.by.resize_with(at + 1, Vec::new);
                }
                self.by[at].push(row);
            }
            None => self.placed.push(row.key().0.clone()),
        }
    }
}
