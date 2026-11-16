use exact_apple_images::*;
use exact_scene::Metrics;
use exact_scene_images as scene;
unsafe extern "C" fn measure(_: *const u8, _: usize, size: f32, _: f32, out: *mut Metrics) {
    *out = Metrics::new(size, size, size);
}
fn main() {
    let plan = std::fs::read(std::env::args().nth(1).expect("supply an image plan")).unwrap();
    unsafe {
        let raw = std::hint::black_box(exact_images_create)(
            plan.as_ptr(),
            plan.len(),
            7,
            390.,
            844.,
            17.,
            Some(measure),
            Box::into_raw(Box::new(exact_engine_interim::Linked(
                exact_engine_interim::Links::CORE,
                exact_engine_interim::WALK,
            )))
            .cast(),
        );
        let revision = std::hint::black_box(exact_images_take)(raw);
        assert!(!revision.is_null());
        let held = snapshot::exact_snapshot_create();
        assert!(snapshot::exact_snapshot_apply(held, revision));
        let mut count = 0;
        let rows = revision::exact_revision_rows(revision, scene::Array::Images as u32, &mut count);
        assert!(count >= 1, "the image host must accept an image row");
        let row = *(rows.cast::<scene::ImageSource>());
        let mut len = 0;
        let source = std::hint::black_box(exact_images_snapshot_source)(held, row.node, &mut len);
        assert!(!source.is_null() && len > 0);
        println!("Accepted {count} image rows");
        snapshot::exact_snapshot_free(held);
        revision::exact_revision_release(revision);
        exact_images_free(raw);
    }
}
