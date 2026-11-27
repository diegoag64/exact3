//! The row schema of a repeated text node and its optional published identifier.
use super::*;
use crate::codec::FieldDesc;
pub struct Row<V> {
    pub key: String,
    pub text: Option<V>,
    pub test_id: Option<V>,
}
const fn field(id: u16, wire_kind: WireKind) -> FieldDesc {
    FieldDesc {
        id,
        wire_kind,
        offset: 0,
        max_len: u32::MAX,
    }
}
const ROW: RowSchema = RowSchema {
    desc: TypeDesc {
        tag: 1,
        version: 1,
        fields: &[
            field(0, WireKind::Utf8),
            field(1, WireKind::Utf8),
            field(2, WireKind::Bool),
            field(3, WireKind::Utf8),
            field(4, WireKind::Bool),
        ],
    },
    key_field: 0,
};
impl<V> Row<V> {
    fn fields(self, text: fn(&V) -> &str) -> Vec<Scalar> {
        vec![
            Scalar::Utf8(self.key),
            Scalar::Utf8(self.text.as_ref().map_or("", text).into()),
            Scalar::Bool(self.test_id.is_some()),
            Scalar::Utf8(self.test_id.as_ref().map_or("", text).into()),
            Scalar::Bool(self.text.is_some()),
        ]
    }
}
pub fn mount<V>(
    turn: &mut Turn<'_>,
    space: Constraints,
    rows: Vec<Row<V>>,
    text: fn(&V) -> &str,
) -> Result<SlotId, CoreFault> {
    let parent = turn.layout_node("", None, LayoutKind::Container, space, StyleSite::default())?;
    attach(turn, parent)?;
    reconcile(turn, parent, rows, text)?;
    Ok(parent)
}
pub fn attach(turn: &mut Turn<'_>, parent: SlotId) -> Result<(), CoreFault> {
    turn.mount_collection(
        parent,
        ROW,
        RowBinding {
            text_field: 1,
            render_with_position: None,
            named_text: true,
        },
    )
}
pub fn reconcile<V>(
    turn: &mut Turn<'_>,
    parent: SlotId,
    rows: Vec<Row<V>>,
    text: fn(&V) -> &str,
) -> Result<(), CoreFault> {
    turn.replace_keyed(parent, rows.into_iter().map(|r| r.fields(text)).collect())
}
pub fn role(core: &CoreSession, parent: SlotId, id: SlotId) -> Option<(bool, Option<&str>)> {
    match core.collection(parent)?.row(id)?.fields() {
        [_, _, Scalar::Bool(named), Scalar::Utf8(name), Scalar::Bool(shown)] => {
            Some((*shown, named.then_some(name.as_str())))
        }
        _ => None,
    }
}
fn named(core: &CoreSession, parent: SlotId) -> impl Iterator<Item = (SlotId, &str)> {
    core.collection(parent).into_iter().flat_map(|collection| {
        collection
            .iter()
            .filter_map(move |id| match collection.row(id)?.fields() {
                [_, _, Scalar::Bool(true), Scalar::Utf8(name), _] => Some((id, name.as_str())),
                _ => None,
            })
    })
}
pub fn views(
    core: &CoreSession,
    parent: SlotId,
) -> impl Iterator<Item = (&str, Option<crate::scene_delta::Text>)> {
    let scene = core.reader();
    named(core, parent).map(move |(id, name)| {
        (
            name,
            role(core, parent, id)
                .filter(|r| r.0)
                .and_then(|_| scene.get(id))
                .map(|n| n.text),
        )
    })
}
pub fn find(core: &CoreSession, parent: SlotId, test_id: &str) -> Option<SlotId> {
    named(core, parent)
        .find(|(_, name)| *name == test_id)
        .map(|(id, _)| id)
}

impl Turn<'_> {
    pub(super) fn stage_row_name(
        &mut self,
        id: SlotId,
        fields: &[Scalar],
    ) -> Result<(), CoreFault> {
        use crate::scene_delta::StringProperty::TestId;
        match fields {
            [_, _, Scalar::Bool(true), Scalar::Utf8(name), _] => {
                self.set_string_property(id, TestId, name)
            }
            [_, _, Scalar::Bool(false), _, _] => self.clear_string_property(id, TestId),
            _ => Err(CoreFault::TypeMismatch),
        }
    }
}
