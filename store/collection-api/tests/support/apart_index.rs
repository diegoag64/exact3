use super::*;
use crate::{Field, Holding, Source};
use std::time::Instant;

#[test]
fn seeded_window_index_rejects_foreign_field_puts() {
    let fields = [
        Field {
            number: 1,
            scalar: Scalar::Unsigned,
            nullable: false,
            apart: None,
        },
        Field {
            number: 5,
            scalar: Scalar::Bytes,
            nullable: true,
            apart: APART,
        },
    ];
    let collections = [7_u32, 9].map(|id| Collection {
        id,
        holding: Holding::Windowed,
        shape: 1,
        version: 1,
        fields: &fields,
        primary: &[1],
        order: &[],
        prefix_len: 0,
    });
    Descriptor {
        sources: &[Source {
            id: 1,
            collections: &[7, 9],
        }],
        collections: &collections,
    }
    .validate()
    .unwrap();
    let [own, other] = collections;
    let prefix = |id: u32| {
        let [a, b, c, d] = id.to_be_bytes();
        [b'C', 1, a, b, c, d]
    };
    let own_prefix = prefix(own.id);
    let key =
        |collection: &Collection<'_>, row| [prefix(collection.id).as_slice(), &[1, row]].concat();
    let field_put = |collection: &Collection<'_>, row| {
        let mut keys = Vec::new();
        let mark = collection.fields[1].apart.unwrap();
        (mark.keys)(collection, &key(collection, row), &mut keys);
        Operation::Put(keys.pop().unwrap(), vec![row])
    };
    for foreign in [1, 8] {
        for local in [0, 1] {
            let batch = Batch::new(
                (0..local)
                    .map(|row| field_put(&own, row))
                    .chain((0..foreign).map(|row| field_put(&other, row)))
                    .chain([
                        Operation::Put(key(&own, 1), vec![1]),
                        Operation::Delete(field_key(&key(&own, 2), fields[1].number)),
                    ]),
            )
            .unwrap();
            let start = Instant::now();
            let found = field_puts(&batch, &own_prefix).len();
            println!(
                "{foreign} foreign, {local} local: indexed {found} field puts in {:?}",
                start.elapsed()
            );
            let check = |count| {
                (count == local as usize).then_some(()).ok_or_else(|| {
                    format!("indexed {count} field puts for collection 7, expected {local}")
                })
            };
            check(found).unwrap();
            let mark = own.fields[1].apart.unwrap();
            let own_puts = (mark.puts)(&own, &own_prefix, &batch);
            assert_eq!(
                own_puts(&key(&own, 0)),
                [if local == 1 { Some(vec![0]) } else { None }]
            );
            assert_eq!(own_puts(&key(&other, 0)), [None]);
            let seeded = field_puts(&batch, &[]).len();
            let refusal = check(seeded).unwrap_err();
            println!("seed omitting the collection prefix: {refusal}");
            assert_eq!(seeded, (local + foreign) as usize);
        }
    }
}
