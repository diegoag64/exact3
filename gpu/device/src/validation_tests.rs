use super::*;
fn retained(n: u32) -> ResourceTable {
    let mut table = ResourceTable::new(1, Capabilities::default());
    let frame = Frame {
        commands: (0..n)
            .map(|i| {
                Command::CreateBuffer(
                    Handle::new(i, 1),
                    BufferDesc {
                        size: 4,
                        usage: BufferUsage::COPY_DST,
                    },
                )
            })
            .collect(),
        bytes: vec![],
    };
    table.commit(validate(&frame, &table).unwrap());
    table
}
/// Work is counted in development builds only.
#[cfg(debug_assertions)]
fn work(clone_retained: bool) -> bool {
    let mut accepted = true;
    for n in [100, 6400] {
        let mut table = retained(n);
        for retired in [false, true] {
            if retired {
                let frame = Frame {
                    commands: (1..n)
                        .map(|i| Command::Destroy(Kind::Buffer, Handle::new(i, 1)))
                        .collect(),
                    bytes: vec![],
                };
                table.commit(validate(&frame, &table).unwrap());
            }
            for write in [false, true] {
                let frame = Frame {
                    commands: if write {
                        vec![Command::WriteBuffer {
                            buffer: Handle::new(0, 1),
                            offset: 0,
                            bytes: ByteRange {
                                offset: 0,
                                length: 4,
                            },
                        }]
                    } else {
                        vec![]
                    },
                    bytes: vec![0; 4],
                };
                let start = std::time::Instant::now();
                let delta = validate_inner(&frame, &table, clone_retained, false).unwrap();
                let count = delta.entries_visited();
                let bound = u64::from(write);
                eprintln!(
                    "TABLE n={n} retired={retired} write={write} visited={count} bound={bound} elapsed={:?}",
                    start.elapsed()
                );
                accepted &= count <= bound;
                table.commit(delta);
            }
        }
    }
    accepted
}
#[cfg(debug_assertions)]
#[test]
fn validation_work_follows_commands() {
    assert!(work(false));
}
#[cfg(debug_assertions)]
#[test]
fn seeded_validator_clones_retained_table() {
    assert!(!work(true));
}
#[test]
fn seeded_validator_skips_buffer_bounds() {
    let table = retained(1);
    let frame = Frame {
        commands: vec![Command::WriteBuffer {
            buffer: Handle::new(0, 1),
            offset: 4,
            bytes: ByteRange {
                offset: 0,
                length: 4,
            },
        }],
        bytes: vec![0; 4],
    };
    let accepts = |result: Result<ResourceChanges, Refusal>| matches!(result, Err(e) if e.command_index==0 && e.reason.contains("bounds"));
    assert!(accepts(validate_inner(&frame, &table, false, false)));
    assert!(!accepts(validate_inner(&frame, &table, false, true)));
}
