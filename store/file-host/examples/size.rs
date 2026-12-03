#![forbid(unsafe_code)]

#[cfg(all(unix, any(feature = "file-size", feature = "sqlite-size")))]
fn exercise(directory: impl exact_store_api::StoreDirectory, path: &std::path::Path) {
    use exact_store_api::{Batch, Bound, Durability, Operation, Range, Store};

    let (mut store, epoch) = directory.open_next(path).unwrap();
    let batch = Batch::new([
        Operation::Put(b"small".to_vec(), b"answer".to_vec()),
        Operation::Put(b"big".to_vec(), vec![7; 16_384]),
    ])
    .unwrap();
    store.commit(&batch, Durability::Strict).unwrap();
    assert_eq!(store.get(b"small").unwrap().unwrap(), b"answer");
    assert_eq!(
        store.get_many(&[b"small", b"big"]).unwrap(),
        vec![Some(b"answer".to_vec()), Some(vec![7; 16_384])]
    );
    let mut visited = 0usize;
    store
        .range(
            Range {
                lo: Bound::Included(b"big"),
                hi: Bound::Excluded(b"z"),
                limit: 8,
                reverse: false,
            },
            &mut |key, value| {
                visited += 1;
                assert_eq!(store.get(key).unwrap().as_deref(), Some(value));
                true
            },
        )
        .unwrap();
    assert_eq!(visited, 2);
    assert!(store.space().unwrap().disk > 0);
    let batch = Batch::new([
        Operation::Delete(b"big".to_vec()),
        Operation::Put(b"small".to_vec(), b"next".to_vec()),
    ])
    .unwrap();
    store.commit(&batch, Durability::Relaxed).unwrap();
    assert_eq!(store.get(b"big").unwrap(), None);
    while store.maintain().unwrap() {}
    drop(store);

    let (reopened, next) = directory.open_next(path).unwrap();
    assert!(next > epoch);
    assert_eq!(reopened.get(b"small").unwrap().unwrap(), b"next");
    directory.close(reopened).unwrap();

    let reopened = directory.open(path, next).unwrap();
    assert_eq!(reopened.get(b"small").unwrap().unwrap(), b"next");
    directory.close(reopened).unwrap();
}

fn main() {
    let path = std::env::args_os().nth(1);
    std::hint::black_box(&path);
    #[cfg(all(unix, feature = "file-size"))]
    exercise(
        exact_store_file_host::NativeDirectory::new(1, exact_store_web::Options::default()),
        std::path::Path::new(&path.unwrap()),
    );
    #[cfg(all(unix, feature = "sqlite-size", not(feature = "file-size")))]
    {
        #[cfg(feature = "system-size")]
        println!("SQLite {}", rusqlite::version());
        exercise(
            exact_store_sqlite::SqliteDirectory,
            std::path::Path::new(&path.unwrap()),
        );
    }
}
