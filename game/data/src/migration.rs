//! Typed steps over one saved record, selected by the save's identity.
use crate::{Data, DecodeError, Reader, Shape, Writer};
use std::rc::Rc;

type Apply = dyn Fn(&mut Reader, &mut Writer) -> Result<bool, DecodeError>;
/// One pure row step, a declared removal, or a change of record id.
///
/// Construct steps with `migrate`, `renamed` or `dropped`.
/// ```compile_fail
/// use exact_game_data::Migration;
/// let step = Migration { from: 1, to: None, shapes: None, apply: None };
/// ```
#[derive(Clone)]
pub struct Migration {
    from: u64,
    to: Option<u64>,
    shapes: Option<(Shape, Shape)>,
    apply: Option<Rc<Apply>>,
}
impl Migration {
    /// The saved record this step selects.
    pub fn source(&self) -> u64 {
        self.from
    }
    /// The resulting record id, or removal of the record.
    pub fn destination(&self) -> Option<u64> {
        self.to
    }
    /// The typed input and output schemas, absent for header-only steps.
    pub fn shapes(&self) -> Option<&(Shape, Shape)> {
        self.shapes.as_ref()
    }
    /// Whether this step decodes and rewrites each row.
    pub fn is_typed(&self) -> bool {
        self.apply.is_some()
    }
    /// Rewrites one row, or retains its bytes for a rename; refuses invalid input.
    pub fn rewrite(&self, r: &mut Reader, w: &mut Writer) -> Result<bool, DecodeError> {
        if let Some(apply) = &self.apply {
            return apply(r, w);
        }
        let bytes = r.take(r.rest().len())?;
        if self.to.is_some() {
            w.raw(bytes);
        }
        Ok(self.to.is_some())
    }
}
/// A typed conversion. `None` removes the row; unnamed arguments use id zero.
/// Refuses saved bytes that the old type cannot decode.
pub fn migrate<Old: Data + 'static, New: Data + 'static>(f: fn(Old) -> Option<New>) -> Migration {
    let (old, new) = (Old::shape(), New::shape());
    Migration {
        from: record_id(&old),
        to: Some(record_id(&new)),
        shapes: Some((old, new)),
        apply: Some(Rc::new(move |r, w| {
            Ok(f(Old::decode(r)?).map(|v| v.encode(w)).is_some())
        })),
    }
}
/// Removes every row of the named record; no decoder for its old Rust type is kept.
pub fn dropped(id: u64) -> Migration {
    Migration {
        from: id,
        to: None,
        shapes: None,
        apply: None,
    }
}
/// Changes a record's id, retaining its field tags and bytes.
pub fn renamed(old: u64, new: u64) -> Migration {
    Migration {
        to: Some(new),
        ..dropped(old)
    }
}
/// A record's stable id, or zero for unnamed argument values.
pub fn record_id(shape: &Shape) -> u64 {
    match shape {
        Shape::Record(r) => r.id,
        Shape::Enum(e) => e.id,
        _ => 0,
    }
}
/// Counts for a saved record. Migrated counts rows selected by any step, including unchanged results.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordChange {
    pub id: u64,
    pub migrated: u64,
    #[cfg(debug_assertions)]
    pub visited: u64,
    pub changed: u64,
    pub defaulted: u64,
    pub removed: u64,
}
/// Counts for one field tag of a record, once per containing row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldChange {
    pub id: u64,
    pub tag: u32,
    pub changed: u64,
    pub defaulted: u64,
    pub removed: u64,
}
/// What loading changed, in first-visit order: arguments precede columns and resources.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoadReport {
    pub records: Vec<RecordChange>,
    pub fields: Vec<FieldChange>,
}
/// A broken preparation path selected only by development checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationFault {
    AllColumns,
    AfterDecode,
    SkipEvolved,
    KeepRuns,
    SkipSealed = 5,
    SkipQueued,
    KeepDropped,
    SkipRename,
    OrdinaryOnly,
    KeepIdentity,
    ShapeOnlyQueued,
}

impl LoadReport {
    /// Each field's canonical bytes in declaration order; refuses truncated rows.
    pub fn field_bytes(shape: &crate::Record, bytes: &[u8]) -> Result<Vec<Vec<u8>>, DecodeError> {
        let mut r = Reader::new(bytes);
        shape
            .fields
            .iter()
            .map(|f| {
                let start = r.rest();
                f.shape.skip(&mut r)?;
                Ok(start[..start.len() - r.rest().len()].to_vec())
            })
            .collect()
    }

    /// Finds or starts the count for a record.
    pub fn record(&mut self, id: u64, migrated: bool, changed: bool, removed: bool) -> usize {
        let at = if let Some(at) = self.records.iter().position(|r| r.id == id) {
            at
        } else {
            self.records.push(RecordChange {
                id,
                ..Default::default()
            });
            self.records.len() - 1
        };
        let r = &mut self.records[at];
        #[cfg(debug_assertions)]
        {
            r.visited += 1;
        }
        r.migrated += u64::from(migrated);
        r.changed += u64::from(changed);
        r.removed += u64::from(removed);
        at
    }
    /// Reports added tags as supplied or defaulted, returning whether any were defaulted.
    pub fn defaults(
        &mut self,
        id: u64,
        old: &crate::Record,
        supplied: &crate::Record,
        now: &crate::Record,
    ) -> bool {
        let mut found = false;
        for f in &now.fields {
            if !old.fields.iter().any(|o| o.tag == f.tag) {
                let changed = supplied.fields.iter().any(|s| s.tag == f.tag);
                self.field(id, f.tag, changed, !changed, false);
                found |= !changed;
            }
        }
        found
    }
    /// Counts each removed top-level field once, retaining first-visit report order.
    /// Returns the comparisons and entries visited for development cost checks.
    pub fn removed_fields(&mut self, id: u64, fields: &[crate::Field]) -> u64 {
        let mut indices = crate::KeyMap::new();
        for (index, field) in self.fields.iter().enumerate() {
            if field.id == id {
                indices.insert(field.tag, index);
            }
        }
        #[cfg(debug_assertions)]
        let visited = self.fields.len() + fields.len();
        for field in fields {
            let index = match indices.get(field.tag) {
                Some(index) => *index,
                None => {
                    let index = self.fields.len();
                    self.fields.push(FieldChange {
                        id,
                        tag: field.tag,
                        ..Default::default()
                    });
                    indices.insert(field.tag, index);
                    index
                }
            };
            self.fields[index].removed += 1;
        }
        #[cfg(debug_assertions)]
        {
            indices.comparisons() + visited as u64
        }
        #[cfg(not(debug_assertions))]
        {
            0
        }
    }
    /// Adds one containing row to the field's counts.
    pub fn field(&mut self, id: u64, tag: u32, changed: bool, defaulted: bool, removed: bool) {
        self.field_counted(id, tag, changed, defaulted, removed);
    }
    /// Accumulates one field and returns development-only comparisons for cost checks.
    #[doc(hidden)]
    pub fn field_counted(
        &mut self,
        id: u64,
        tag: u32,
        changed: bool,
        defaulted: bool,
        removed: bool,
    ) -> u64 {
        if !(changed || defaulted || removed) {
            return 0;
        }
        #[allow(unused_mut)]
        let mut work = 0;
        #[cfg(debug_assertions)]
        {
            work += 1;
        }
        let at = if let Some(at) = self.fields.iter().position(|f| {
            #[cfg(debug_assertions)]
            {
                work += 1;
            }
            (f.id, f.tag) == (id, tag)
        }) {
            at
        } else {
            self.fields.push(FieldChange {
                id,
                tag,
                ..Default::default()
            });
            self.fields.len() - 1
        };
        let f = &mut self.fields[at];
        f.changed += u64::from(changed);
        f.defaulted += u64::from(defaulted);
        f.removed += u64::from(removed);
        work
    }
}

#[cfg(all(test, debug_assertions))]
#[path = "../tests/migration/work.rs"]
mod work_tests;
