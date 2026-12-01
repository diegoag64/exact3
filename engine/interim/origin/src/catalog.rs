//! The partition's catalog of an app's one origin collection, as every host builds it. The
//! catalog and the rows know the collection's shape by a digest of its declaration, so the
//! rows another declaration wrote are refused when the collection opens and are never read
//! as other fields.
//!
//! The shape's id is 32 bits, as the store's catalog keeps it: two declarations whose
//! digests share their first four bytes would be taken for one (about one pair in 2^32).

use super::*;
use records::{Collection, Descriptor, Holding, Projection, Scalar, Source, SourceId};

/// The source of a served collection's rows, in its partition's catalog.
pub const SOURCE: SourceId = 1;

/// The shape's id in the catalog and in every row: [`records::digest_id`] over the
/// collection's name, its key field's name, and each field's name and declared type in
/// order: a string enum's members in order, an id's entity and carrier, else the scalar.
/// A reorder, a rename, another declared type, an added or removed field or another key
/// gives another id; a shape the collection does not hold, a comment or a moved file
/// changes nothing. A field's parts begin with a token that says how many follow.
pub fn shape_id(plan: &CollectionPlan) -> Result<u32, String> {
    let (inner, declaration) = (plan.plan(), plan.declaration());
    let kinds = row_fields(inner, declaration)?;
    let ids = inner.type_(declaration.shape).fields.iter();
    let key = inner.str(inner.field(declaration.key).name);
    let mut parts = vec![declaration.name.clone(), key.to_owned()];
    // A served collection's rows are its source's: its shape is never an origin's.
    if declaration.served.is_some() {
        parts.push("served".to_owned());
    }
    for ((id, field_kind), entity) in ids.zip(kinds).zip(&declaration.entities) {
        let field = inner.field(id);
        if field_kind.optional {
            parts.push("option".to_owned());
        }
        let scalar = match field_kind.kind {
            TypeKind::Number => "number",
            TypeKind::Bool => "bool",
            _ => "string",
        };
        let members = inner.type_(field.ty).fields;
        parts.push(inner.str(field.name).to_owned());
        if !entity.is_empty() {
            parts.extend(["id".to_owned(), entity.clone(), scalar.to_owned()]);
        } else if !members.is_empty() {
            parts.extend(["enum".to_owned(), members.len.to_string()]);
            parts.extend(
                members
                    .iter()
                    .map(|m| inner.str(inner.field(m).name).to_owned()),
            );
        } else {
            parts.push(scalar.to_owned());
        }
    }
    records::digest_id(parts.iter().map(String::as_str))
        .map_err(|e| format!("collection {:?}: {e:?}", declaration.name))
}

/// The partition's catalog as the plan declares its one collection, under `app_id`: each
/// field of the row shape by its kind, the key primary, ordered by the key ascending (the
/// slice's one order), the shape by [`shape_id`].
pub fn descriptor(plan: &CollectionPlan, app_id: &str) -> Result<Descriptor<'static>, String> {
    catalog(plan, app_id, shape_id(plan)?)
}

/// [`descriptor`] with the shape's id given: a host passes [`shape_id`], a test's seed
/// another. A served collection's catalog names its [`SOURCE`].
pub fn catalog(
    plan: &CollectionPlan,
    app_id: &str,
    shape: u32,
) -> Result<Descriptor<'static>, String> {
    let parts = Parts::new(plan, app_id)?;
    let Parts { id, fields, key } = parts;
    let order = [Projection {
        field: key,
        descending: false,
    }];
    // The catalog lives as long as the writer that reads it: once per start.
    let collections = Box::leak(Box::new([Collection {
        id,
        holding: Holding::Windowed,
        shape,
        version: SHAPE_VERSION,
        fields: Box::leak(fields.into_boxed_slice()),
        primary: Box::leak(Box::new([key])),
        order: Box::leak(Box::new(order)),
        prefix_len: 0,
    }]));
    let sources: &[Source] = match plan.declaration().served {
        Some(_) => Box::leak(Box::new([Source {
            id: SOURCE,
            collections: Box::leak(Box::new([id])),
        }])),
        None => &[],
    };
    Ok(Descriptor {
        sources,
        collections,
    })
}

/// The collection's id, its fields as the catalog declares them, and its key's number.
pub(crate) struct Parts {
    pub(crate) id: records::CollectionId,
    pub(crate) fields: Vec<records::Field>,
    pub(crate) key: u32,
}

impl Parts {
    /// Each field of the row shape by its kind, numbered by [`field_number`]; an option's
    /// field nullable. A served number key is stored exactly, as a signed integer.
    pub(crate) fn new(plan: &CollectionPlan, app_id: &str) -> Result<Self, String> {
        let (inner, declaration) = (plan.plan(), plan.declaration());
        let kinds = row_fields(inner, declaration)?;
        let key = (declaration.key.0 - inner.type_(declaration.shape).fields.start) as usize;
        let fields: Vec<_> = (kinds.into_iter().enumerate())
            .map(|(place, field)| records::Field {
                // A compiled shape numbers a field through `field_number`.
                number: field_number(place as u32),
                scalar: match field.kind {
                    TypeKind::Number if place == key && declaration.served.is_some() => {
                        Scalar::Signed
                    }
                    TypeKind::Number => Scalar::Number,
                    TypeKind::Bool => Scalar::Boolean,
                    _ => Scalar::Text,
                },
                nullable: field.optional,
                apart: None,
            })
            .collect();
        let key = fields[key].number;
        let id = collection_id(app_id, &declaration.name)
            .map_err(|e| format!("collection {:?}: {e:?}", declaration.name))?;
        Ok(Self { id, fields, key })
    }

    /// The collection these parts declare, borrowed.
    pub(crate) fn collection<'a>(
        &'a self,
        shape: u32,
        primary: &'a [u32; 1],
        order: &'a [Projection; 1],
    ) -> Collection<'a> {
        Collection {
            id: self.id,
            holding: Holding::Windowed,
            shape,
            version: SHAPE_VERSION,
            fields: &self.fields,
            primary,
            order,
            prefix_len: 0,
        }
    }
}
