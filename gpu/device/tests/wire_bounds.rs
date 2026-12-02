use exact_gpu_device::*;
mod support;
// Each frame validated here is held to the check of every draw.
use support::validate;

/// The ring reads these same recorded frames through bytes, local tokens and live tokens.
fn check_cases(prefix: &str) {
    for row in include_str!("../../ring/tests/wire-bounds.hex").lines() {
        let mut fields = row.split_whitespace();
        let name = fields.next().unwrap();
        if !name.starts_with(prefix) {
            continue;
        }
        let expected = fields.next().unwrap();
        let hex = fields.next().unwrap();
        assert!(fields.next().is_none());
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect();
        let frame = decode(&bytes).unwrap();
        assert_eq!(encode(&frame), bytes, "{name}: wire pin");
        if name == "completed-zero" {
            let mut repaired = frame.clone();
            let Command::Present {
                target: PresentTarget::CompletedImage(image),
            } = repaired.commands.last_mut().unwrap()
            else {
                panic!("completed image fixture");
            };
            image.producer_completion = 1;
            let table =
                ResourceTable::new(1, Capabilities::default()).with_adapter(image.adapter.clone());
            assert!(
                validate(&repaired, &table).is_ok(),
                "{name}: token alone repairs"
            );
        }
        for id in [SubmissionId(0), SubmissionId(7), SubmissionId(u64::MAX)] {
            let mut device = Recorder::new(1, Capabilities::default());
            if let Some(Command::Present {
                target: PresentTarget::CompletedImage(image),
            }) = frame.commands.last()
            {
                device = device.with_adapter(image.adapter.clone());
            }
            device.attach(SurfaceId(0));
            device.submit(id, &frame);
            let replies = device.poll();
            let picture = expected == "accept" && frame.picture().is_some();
            assert_eq!(replies.len(), 1 + usize::from(picture), "{name}");
            if picture {
                assert_eq!(
                    replies[1],
                    Reply {
                        submission: id,
                        generation: 1,
                        body: ReplyBody::Presentation(Presentation::NotReported)
                    },
                    "{name}"
                );
            }
            assert_eq!(replies[0].submission, id, "{name}");
            match &replies[0].body {
                ReplyBody::Committed => {
                    assert_eq!(expected, "accept", "{name}: invalid frame committed");
                    assert_eq!(device.frames(), std::slice::from_ref(&frame));
                }
                ReplyBody::Refused(refusal) => {
                    assert_ne!(expected, "accept", "{name}: {refusal:?}");
                    assert!(refusal.reason.contains(expected), "{name}: {refusal:?}");
                    assert!(refusal.reason.contains("fix:"), "{name}: {refusal:?}");
                    assert_eq!(refusal.command_index as usize, frame.commands.len() - 1);
                    assert!(device.frames().is_empty());
                }
                reply => panic!("{name}: unexpected {reply:?}"),
            }
            assert!(device.poll().is_empty(), "{name}: one terminal only");
        }
    }
}

#[test]
fn seeded_uniform_binding_bounds() {
    check_cases("Uniform");
}

#[test]
fn seeded_storage_binding_bounds() {
    check_cases("StorageRead");
}

#[test]
fn seeded_array_readback_and_each_present_target() {
    for prefix in ["empty", "read", "surface", "shared", "completed"] {
        check_cases(prefix);
    }
}
