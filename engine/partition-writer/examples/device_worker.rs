use exact_collection_api::{Collection, Cut, Descriptor, Field, Holding, Projection, Scalar};
use exact_collection_door::{collection_id, CollectionOp, CollectionReply, CollectionWork};
use exact_partition_writer::{Answer, Posted, Report, Start, Worker};
use exact_store_file_host::NativeDirectory;
use std::sync::mpsc;

fn main() {
    let path = std::env::args_os().nth(1).expect("absolute partition path");
    let app_id = "dev.exact.notes";
    let name = "notes";
    let schema = Descriptor {
        sources: &[],
        collections: Box::leak(Box::new([Collection {
            id: collection_id(app_id, name).unwrap(),
            holding: Holding::Windowed,
            shape: 1,
            version: 1,
            fields: &[Field {
                number: 0,
                scalar: Scalar::Text,
                nullable: false,
                apart: None,
            }],
            primary: &[0],
            order: &[Projection {
                field: 0,
                descending: false,
            }],
            prefix_len: 0,
        }])),
    };
    let (reply, reports) = mpsc::channel();
    let worker = Worker::<()>::start(
        Start {
            origin_links: None,
            directory: || NativeDirectory::new(7, Default::default()),
            path: path.into(),
            schema,
            app_id: app_id.into(),
            name: name.into(),
        },
        move |report| reply.send(report).unwrap(),
        || {},
    )
    .unwrap();

    assert!(matches!(reports.recv().unwrap(), Report::Launched(Ok(_))));
    for op in [
        CollectionOp::Open {
            app_id: app_id.into(),
            name: name.into(),
        },
        CollectionOp::Read {
            from: Cut::Low,
            limit: 1,
        },
    ] {
        worker.pumped();
        worker
            .post(Posted::Origin(CollectionWork { capability: (), op }))
            .unwrap();
        assert!(matches!(
            reports.recv().unwrap(),
            Report::Answered(Answer::Origin {
                reply: CollectionReply::Opened(Ok(_)) | CollectionReply::Read(Ok(_)),
                ..
            })
        ));
    }
}
