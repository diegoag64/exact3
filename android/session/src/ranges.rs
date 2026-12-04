use exact_scene::{each_side, Array, Header, Revision, Side, Visit};
use std::marker::PhantomData;

/// The address and native byte length of a scene table. Read only the fields
/// defined by the scene schema. The other bytes may be padding.
pub struct BorrowedRange<'a> {
    pub address: *const u8,
    pub byte_len: usize,
    _borrow: PhantomData<&'a Revision>,
}

pub struct RevisionView<'a>(pub(super) &'a Revision);

impl RevisionView<'_> {
    pub fn header(&self) -> BorrowedRange<'_> {
        BorrowedRange {
            address: (&raw const self.0.header).cast(),
            byte_len: std::mem::offset_of!(Header, roots) + size_of::<u32>(),
            _borrow: PhantomData,
        }
    }

    pub fn array(&self, array: Array) -> BorrowedRange<'_> {
        let revision = self.0;
        let (address, count) = revision.array(array);
        let byte_len = match array {
            _ if count == 0 => 0,
            Array::Nodes => size_of_val(revision.nodes.as_slice()),
            Array::Children => size_of_val(revision.children.as_slice()),
            Array::Removals => size_of_val(revision.removals.as_slice()),
            Array::Utf8 => count,
            Array::Replaces => size_of_val(revision.replaces.as_slice()),
            _ => {
                let mut size = SideSize {
                    revision,
                    address,
                    byte_len: None,
                };
                each_side(&mut size);
                size.byte_len
                    .expect("every scene array has a declared row type")
            }
        };
        BorrowedRange {
            address,
            byte_len,
            _borrow: PhantomData,
        }
    }
}

// The generated array reader supplies the address; the generated side visitor
// supplies the type. Each nonempty table has a distinct live allocation.
struct SideSize<'a> {
    revision: &'a Revision,
    address: *const u8,
    byte_len: Option<usize>,
}

impl Visit for SideSize<'_> {
    fn side<R: Side>(&mut self) {
        let rows = R::rows(self.revision);
        if !rows.is_empty() && rows.as_ptr().cast() == self.address {
            self.byte_len = Some(size_of_val(rows.as_slice()));
        }
    }
}
