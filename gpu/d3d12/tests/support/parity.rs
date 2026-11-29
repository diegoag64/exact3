//! Parity with the reference executor on the same adapter, over the recorded frames the
//! offscreen Vulkan executor's checks replay (LLP 1187 D6.2): every reply agrees in kind,
//! submission and generation, every readback byte is equal, and the barriers the executor
//! derived over its native objects are the ones derived from the frames alone.
use super::*;
use exact_gpu_wgpu::{WgpuDevice, WgpuShaderSource};

#[allow(dead_code)]
#[path = "../../../vulkan/tests/support/fixtures.rs"]
pub(super) mod fixtures;

fn oracle(caps: Capabilities) -> Result<WgpuDevice, String> {
    pollster::block_on(WgpuDevice::new_native_comparison(caps))
}

/// Compares reply identities and readback bytes; returns the bytes compared.
pub(super) fn pixels(name: &str, actual: &[Reply], expected: &[Reply]) -> usize {
    let meta = |r: &[Reply]| {
        let mut out: Vec<_> = r
            .iter()
            .filter_map(|reply| match reply.body {
                ReplyBody::Committed => Some((reply.submission.0, 0, 0, reply.generation)),
                ReplyBody::PipelineReady(h) => {
                    Some((reply.submission.0, 1, h.index, reply.generation))
                }
                ReplyBody::PassTime { pass, .. } => {
                    Some((reply.submission.0, 2, pass, reply.generation))
                }
                _ => None,
            })
            .collect();
        out.sort();
        out
    };
    assert_eq!(
        meta(actual),
        meta(expected),
        "{name}: reply identities or kinds differ"
    );
    let reads = |r: &[Reply]| {
        let mut out: Vec<_> = r
            .iter()
            .filter_map(|reply| match &reply.body {
                ReplyBody::Readback {
                    id,
                    width,
                    height,
                    format,
                    bytes,
                } => Some((
                    reply.submission.0,
                    *id,
                    *width,
                    *height,
                    *format,
                    bytes.clone(),
                )),
                _ => None,
            })
            .collect();
        out.sort_by_key(|r| (r.0, r.1));
        out
    };
    let (a, e) = (reads(actual), reads(expected));
    assert_eq!(a.len(), e.len(), "{name}: readback count");
    let mut compared = 0;
    for (a, e) in a.iter().zip(&e) {
        assert_eq!(
            (a.0, a.1, a.2, a.3, a.4, a.5.len()),
            (e.0, e.1, e.2, e.3, e.4, e.5.len()),
            "{name}: readback metadata"
        );
        let first = a.5.iter().zip(&e.5).position(|(x, y)| x != y);
        assert!(
            first.is_none(),
            "{name}: readback {} differs in {} bytes; first at {first:?}: {:?} against {:?}",
            a.1,
            a.5.iter().zip(&e.5).filter(|(x, y)| x != y).count(),
            first.map(|f| &a.5[f..(f + 8).min(a.5.len())]),
            first.map(|f| &e.5[f..(f + 8).min(e.5.len())]),
        );
        compared += e.5.len();
    }
    compared
}

/// Replays one case on both executors. A case whose indirect draw needs a capability this
/// executor does not grant is refused by name, and its direct equivalent is compared.
pub(super) fn parity(case: &fixtures::Case, drop_draw: bool) -> usize {
    let traces = super::barriers::derive(&super::barriers::as_run(case), states::Rule::Kept);
    let (mut dx, direct) = match D3d12Device::with_debug_layer(case.capabilities) {
        Ok(device) => (device, None),
        Err(e) if case.direct.is_some() && e.contains("ungranted Direct3D 12 capabilities") => {
            eprintln!("{}: {e}", case.name);
            (native(Capabilities::BASE_INSTANCE), case.direct.clone())
        }
        Err(e) => panic!("{}: open: {e}", case.name),
    };
    let mut reference = match oracle(case.capabilities) {
        Ok(device) => device,
        Err(e) if case.direct.is_some() => {
            eprintln!("{}: reference: {e}; comparing direct draws", case.name);
            oracle(Capabilities::BASE_INSTANCE).unwrap()
        }
        Err(e) => panic!("{}: reference: {e}", case.name),
    };
    let (_, adapter) = dx.adapter();
    let info = reference.adapter();
    assert_eq!(
        (adapter.vendor, adapter.device),
        (info.vendor, info.device),
        "same adapter"
    );
    let (frames, records) = baked_frames(&case.frames);
    reference
        .register_shaders(
            records
                .iter()
                .map(|(wgsl, r)| WgpuShaderSource {
                    wgsl: wgsl.clone(),
                    reflection: r.reflection.clone(),
                })
                .collect(),
        )
        .unwrap();
    dx.register_shaders(records.into_iter().map(|(_, r)| r).collect())
        .unwrap();
    super::barriers::calls(&dx);
    let mut bytes = 0;
    for (i, frame) in frames.iter().enumerate() {
        let id = SubmissionId(i as u64 + 1);
        let mut changed = frame.clone();
        if drop_draw {
            let at = changed
                .commands
                .iter()
                .position(|c| matches!(c, Command::Draw(..)))
                .expect("a draw to drop");
            changed.commands.remove(at);
        }
        let mut expected_frame = frame.clone();
        if let Some(direct) = &direct {
            let at = changed
                .commands
                .iter()
                .position(|c| {
                    matches!(
                        c,
                        Command::DrawIndirect(..) | Command::DrawIndexedIndirect(..)
                    )
                })
                .unwrap();
            changed.commands[at] = direct.clone();
            if !reference
                .capabilities()
                .contains(Capabilities::INDIRECT_FIRST_INSTANCE)
            {
                expected_frame = changed.clone();
            }
        }
        let expected = replay(&mut reference, id, &expected_frame);
        let actual = replay(&mut dx, id, &changed);
        bytes += pixels(case.name, &actual, &expected);
        assert_eq!(
            super::barriers::canonical(&super::barriers::calls(&dx)),
            super::barriers::canonical(&traces[i]),
            "{}: frame {i}: the barrier calls made differ from the frames' own trace",
            case.name
        );
    }
    assert_clean(dx, case.name);
    bytes
}

/// Every fixture, in the order the Vulkan executor's corpus lists them. A case that fails
/// is named with its first difference; the count of matched cases is printed.
#[test]
fn exact_corpus_on_the_same_adapter() {
    let _serial = serial();
    let reference = oracle(Capabilities::default()).unwrap();
    eprintln!("reference {:?}", reference.adapter());
    drop(reference);
    let only = std::env::var("EXACT_D3D12_CASE").ok();
    let (mut cases, mut bytes, mut failed) = (0, 0, Vec::new());
    for case in fixtures::cases() {
        if only.as_deref().is_some_and(|name| name != case.name) {
            continue;
        }
        cases += 1;
        match std::panic::catch_unwind(|| parity(&case, false)) {
            Ok(compared) if compared == case.bytes => {
                eprintln!(
                    "{}: {} frames, {compared} equal bytes",
                    case.name,
                    case.frames.len()
                );
                bytes += compared;
            }
            Ok(compared) => failed.push(format!("{}: compared {compared} bytes", case.name)),
            Err(_) => failed.push(case.name.to_string()),
        }
    }
    eprintln!(
        "{} of {cases} cases matched, {bytes} equal readback bytes",
        cases - failed.len()
    );
    assert!(cases > 0, "no fixture selected");
    assert!(failed.is_empty(), "differ or fail: {failed:?}");
}

/// The parity check catches a seeded defect: the native recording drops its draw.
#[test]
fn seeded_dropped_draw_differs_from_the_reference() {
    let _serial = serial();
    let case = fixtures::cases()
        .into_iter()
        .find(|c| c.name == "instanced quads")
        .unwrap();
    let failed = std::panic::catch_unwind(|| parity(&case, true));
    let message = failed
        .err()
        .and_then(|e| e.downcast_ref::<String>().cloned())
        .expect("a dropped draw must differ");
    assert!(message.contains("differs"), "{message}");
}
