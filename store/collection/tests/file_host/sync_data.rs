use crate::fixture::*;
use exact_collection_api::*;
use std::ops::Range;

pub(super) const RETIRED: usize = 1_001;
pub(super) const VISIBLE: usize = 50;
pub(super) const GRANT: u64 = 1;

#[derive(Clone, Copy, Debug)]
pub(super) struct Case {
    pub rows: usize,
    pub mixed: bool,
    pub scattered: bool,
    pub reverse: bool,
}

impl Case {
    pub fn chunk(self) -> usize {
        if self.mixed {
            480
        } else {
            1_000
        }
    }

    pub fn label(self) -> String {
        format!(
            "{}-{}-{}-{}",
            self.rows,
            if self.mixed { "mixed" } else { "control" },
            if self.scattered {
                "scattered"
            } else {
                "sequential"
            },
            if self.reverse { "reverse" } else { "forward" }
        )
    }

    pub fn body_bytes(self, position: usize) -> usize {
        match (self.mixed, position % 2) {
            (false, _) => 200,
            (true, 0) => 100,
            (true, _) => 16 * 1024,
        }
    }

    pub fn position(self, index: usize) -> Position {
        let id = if self.scattered {
            (index * 7_919) % 1_048_576
        } else {
            index
        };
        Position {
            order: vec![all().prefix[0].clone(), Value::Number(index as f64)],
            key: key(&format!("{id:08}")),
        }
    }

    pub fn row(self, index: usize, edited: bool) -> Row {
        let position = self.position(index);
        let Value::Text(id) = position.key.into_iter().next().unwrap() else {
            unreachable!()
        };
        Message {
            id,
            thread: "room\0".into(),
            sent_at: index as f64,
            from: "sender".into(),
            text: if edited { "e" } else { "v" }.repeat(self.body_bytes(index)),
        }
        .row()
    }

    pub fn cut(self, index: usize) -> Cut {
        match index {
            0 => Cut::Low,
            n if n == self.rows => Cut::High,
            _ => Cut::Before(self.position(index)),
        }
    }

    pub fn span(self, rows: Range<usize>) -> Span {
        Span {
            lo: self.cut(rows.start),
            hi: self.cut(rows.end),
            ..all()
        }
    }

    pub fn next(self, cursor: usize, count: usize) -> Range<usize> {
        let stop = self.rows.min(cursor + count);
        if self.reverse {
            self.rows - stop..self.rows - cursor
        } else {
            cursor..stop
        }
    }

    pub fn filled(self, cursor: usize) -> Range<usize> {
        self.next(0, cursor)
    }

    pub fn target(self, cursor: usize, toward_fill: bool) -> Range<usize> {
        let filled = self.filled(cursor);
        if self.reverse == toward_fill {
            filled.start..filled.start + VISIBLE
        } else {
            filled.end - VISIBLE..filled.end
        }
    }

    pub fn demand(self, visible: Range<usize>) -> Demand {
        let index = if self.reverse {
            visible.end - 1
        } else {
            visible.start
        };
        let position = self.position(index);
        let mut demand = demand(Anchor::At(Located {
            identity: Identity {
                collection: MESSAGES,
                key: position.key.clone(),
            },
            position,
        }));
        if self.reverse {
            demand.before = (VISIBLE - 1) as u32;
            demand.velocity_rows_per_second = -1.0;
        } else {
            demand.after = (VISIBLE - 1) as u32;
        }
        demand
    }
}

pub(super) fn archive(edit: DeltaEdit) -> Delta {
    Delta {
        collection: ARCHIVE,
        edit,
    }
}

pub(super) fn retired_row(index: usize) -> Row {
    message(&format!("{index:08}"), index as f64)
}

pub(super) fn token(cursor: usize) -> Vec<u8> {
    if cursor == 0 {
        return vec![];
    }
    let cursor = cursor as u64;
    [cursor.to_be_bytes(), (!cursor).to_be_bytes()].concat()
}

pub(super) fn cursor(token: &[u8]) -> usize {
    if token.is_empty() {
        return 0;
    }
    assert_eq!(token.len(), 16);
    let offset = u64::from_be_bytes(token[..8].try_into().unwrap());
    assert_eq!(u64::from_be_bytes(token[8..].try_into().unwrap()), !offset);
    offset.try_into().unwrap()
}
