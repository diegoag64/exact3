use exact_plan::{
    builder::PlanBuilder,
    bytes::{Reader, Writer},
    collection::{Admission, CollectionPlan, Declaration, Error, KEY_ASCENDING, ORIGIN},
    BindingKind, BindingsRow, FieldsId, PlanError, RegionKind, TypeKind, Value,
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    num::NonZeroU32,
};

struct ProbeAllocator;

thread_local! {
    static WATCH: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

#[global_allocator]
static ALLOCATOR: ProbeAllocator = ProbeAllocator;

unsafe impl GlobalAlloc for ProbeAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = WATCH.try_with(|watch| {
            let (size, count) = watch.get();
            if layout.size() == size {
                watch.set((size, count + 1));
            }
        });
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
#[ignore = "the ordinary decoder needs a contiguous v6 body with the region kind restored"]
fn damaged_tail_allocates_no_full_body_copy() {
    let mut b = PlanBuilder::new(1, 1);
    let string = b.primitive(TypeKind::String);
    let shape = b.record("Note", &[("id", string)]);
    b.list_with_maximum(shape, NonZeroU32::new(2));
    let unit = b.constant(&Value::Unit);
    let enabled = b.constant(&Value::Bool(true));
    let list = b.node(
        4,
        None,
        None,
        0,
        &[BindingsRow {
            kind: BindingKind::Prop,
            id: 37, // Virtualized
            expr: enabled,
            written: true,
        }],
        &[],
        None,
    );
    let (region, _) = b.region(RegionKind::Each, Some(list), None, 0, unit, unit, 1);
    let declaration = Declaration {
        name: "notes".into(),
        shape,
        key: FieldsId(0),
        authority: ORIGIN,
        order: vec![KEY_ASCENDING],
        region,
        pitch: 48.0,
        sites: vec![],
    };
    let mut plan = b.finish().unwrap();
    // Distinguish one body-sized allocation from the smaller decoder allocations.
    plan.data.to_mut().resize(8192, 0);
    let bytes = CollectionPlan::encode(&plan, &[declaration]).unwrap();
    let mut reader = Reader::new(&bytes);
    reader.bytes(12).unwrap();
    let declaration_len = reader.u32().unwrap();
    reader.bytes(declaration_len as usize).unwrap();
    let length_at = reader.position();
    let damaged_len = reader.u32().unwrap() - 1;
    let body = reader.bytes(damaged_len as usize).unwrap();
    let mut input = Writer::default();
    input.bytes(&bytes[..length_at]);
    input.u32(damaged_len);
    input.bytes(body);
    let input = input.into_vec();

    WATCH.with(|watch| watch.set((damaged_len as usize, 0)));
    let result = CollectionPlan::decode(&input, Admission::Open);
    let (_, allocations) = WATCH.with(|watch| watch.replace((0, 0)));
    assert_eq!(
        result,
        Err(Error::Format(PlanError::Truncated {
            needed: 4,
            available: 3,
        }))
    );
    assert_eq!(allocations, 0, "{damaged_len}-byte body-sized allocations");
}
