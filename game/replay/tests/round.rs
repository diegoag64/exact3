//! A history's and a recorder's exports, spills and door (LLP 1183.008.000 W1 to W3), each
//! check with the seeded failure it refuses.
use super::*;
use crate::history_checks::{event, field, message, replayed, text};
use crate::Fault;
use crate::Policy;
use exact_game_core::*;

/// Input queued before the history starts is the first tick's: its capsule replays to the
/// world's hash.
fn queued_first(fault: Fault) -> Result<(), String> {
    let mut sim = field(8, 2);
    sim.input(event(0, InputKind::Pressed("jump".into())))
        .map_err(|e| e.to_string())?;
    sim.input(event(0, message("ping", vec![1, 2])))
        .map_err(|e| e.to_string())?;
    let mut history = History::start(&mut sim, None).map_err(text)?;
    history.recorder.fault = fault;
    for _ in 0..3 {
        history.before(&mut sim).map_err(text)?;
        sim.step(1);
        history.after(&mut sim).map_err(text)?;
    }
    let capsule = history.capsule().map_err(text)?;
    match replayed(&capsule)? == sim.hash() {
        true => Ok(()),
        false => Err("the capsule replays to another hash".into()),
    }
}

#[test]
fn input_queued_before_a_tape_is_its_first_ticks() {
    assert_eq!(queued_first(Fault::None), Ok(()));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_the_queue_recorded_again_is_refused() {
    let refused = queued_first(Fault::QueuedRecordedAgain);
    assert_eq!(refused, Err("the capsule replays to another hash".into()));
}

/// A rolling recorder saving a checkpoint each 64 ticks over 192: its start moves to 128,
/// and its capsule holds no checkpoint before it, opens and replays to the world's hash.
fn rolling(fault: Fault) -> Result<(), String> {
    let mut sim = field(8, 2);
    let mut recorder = Recorder::under(&sim, Policy::Rolling { every: 64 }).map_err(text)?;
    recorder.fault = fault;
    recorder.checkpoints_every(64);
    for t in 0..192 {
        if t % 50 == 3 {
            let e = event(t, InputKind::Pressed("jump".into()));
            recorder.input(&mut sim, e).map_err(text)?;
        }
        recorder.before(&mut sim).map_err(text)?;
        sim.step(1);
        recorder.observe(&sim).map_err(text)?;
    }
    let capsule = recorder.finish().unwrap();
    if capsule.header().start_tick != Tick(128) {
        return Err(format!("it starts at {:?}", capsule.header().start_tick));
    }
    match replayed(&capsule)? == sim.hash() {
        true => Ok(()),
        false => Err("the capsule replays to another hash".into()),
    }
}

#[test]
fn a_rolling_recorder_keeps_only_the_checkpoints_in_its_range() {
    assert_eq!(rolling(Fault::None), Ok(()));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_rolling_recorder_that_keeps_old_checkpoints_is_refused() {
    let refused = rolling(Fault::RollingKeepsCheckpoints).unwrap_err();
    assert!(refused.starts_with("E0975"), "{refused}");
}

/// A history, and a recorder under the history policy, each given `ticks` messages of
/// `bytes` and then one more queued for a tick that does not run: their exports, as a
/// history (`capsule`), a crash (`crashed`), a recorder's crash and its `finish`, each
/// measured. The recording is made again for each `finish`, which takes the recorder.
struct Exports(History, Recorder, (u64, usize, Fault));
impl Exports {
    fn record(ticks: u64, bytes: usize, fault: Fault) -> Result<Exports, String> {
        let (mut a, mut b) = (field(8, 2), field(8, 2));
        let sink = Some(Box::new(Vec::<u8>::new()) as Box<dyn Sink>);
        let mut history = History::start(&mut a, sink).map_err(text)?;
        let mut recorder = Recorder::under(&b, Policy::History).map_err(text)?;
        (history.recorder.fault, recorder.fault) = (fault, fault);
        for t in 0..=ticks {
            let e = event(t, message("load", vec![t as u8; bytes]));
            history.input(&mut a, e.clone()).map_err(text)?;
            recorder.input(&mut b, e).map_err(text)?;
            history.before(&mut a).map_err(text)?;
            recorder.before(&mut b).map_err(text)?;
            if t < ticks {
                a.step(1);
                b.step(1);
                history.after(&mut a).map_err(text)?;
                recorder.observe(&b).map_err(text)?;
            }
        }
        Ok(Exports(history, recorder, (ticks, bytes, fault)))
    }
    fn limit(&mut self, limit: usize) {
        (self.0.recorder.limit, self.1.limit) = (limit, limit);
    }
    fn export(&mut self, pick: u8) -> Result<Capsule, Error> {
        match pick {
            0 => self.0.capsule(),
            1 => self.0.crashed(),
            2 => self.1.crashed(),
            _ => {
                let (ticks, bytes, fault) = self.2;
                let mut again = Exports::record(ticks, bytes, fault).expect("recorded once");
                again.1.limit = self.1.limit;
                again.1.finish()
            }
        }
    }
}

/// At the limit's two sides: each export at exactly its encoded length is made and reads
/// back; at one byte less, it is refused (E0900).
fn sides(fault: Fault) -> Result<(), String> {
    let mut exports = Exports::record(150, 40, fault)?;
    for pick in 0..4 {
        exports.limit(crate::MAX_CAPSULE_BYTES);
        let len = exports.export(pick).map_err(text)?.encode().len();
        exports.limit(len);
        let made = exports.export(pick).map_err(text)?;
        Capsule::decode(&made.encode()).map_err(text)?;
        exports.limit(len - 1);
        match exports.export(pick) {
            Err(e) if e.code() == "E0900" => {}
            Err(e) => return Err(format!("export {pick}: {}", text(e))),
            Ok(_) => return Err(format!("export {pick}: a capsule over the limit was made")),
        }
    }
    Ok(())
}

#[test]
fn every_export_is_measured_at_the_limits_two_sides() {
    assert_eq!(sides(Fault::None), Ok(()));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_unmeasured_export_is_refused() {
    let refused = sides(Fault::ExportUnmeasured).unwrap_err();
    assert_eq!(refused, "export 0: a capsule over the limit was made");
}

/// 60 ticks of 300,000-byte messages, past 16 MiB: none of the exports is made, each
/// refused with E0900.
fn over(fault: Fault) -> Result<(), String> {
    let mut exports = Exports::record(60, 300_000, fault)?;
    for pick in 0..4 {
        match exports.export(pick).map(|c| Capsule::decode(&c.encode())) {
            Err(e) if e.code() == "E0900" => {}
            Err(e) => return Err(format!("export {pick}: {}", text(e))),
            Ok(Err(e)) => return Err(format!("export {pick} reads back as {}", text(e))),
            Ok(Ok(_)) => return Err(format!("export {pick} is under the limit")),
        }
    }
    Ok(())
}

#[test]
fn a_history_past_the_limit_exports_nothing() {
    assert_eq!(over(Fault::None), Ok(()));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_unmeasured_export_past_the_limit_is_refused() {
    let refused = over(Fault::ExportUnmeasured).unwrap_err();
    assert!(refused.contains("reads back as E0900"), "{refused}");
}

/// How a sink reads back wrong.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Damage {
    Zeroed,
    Short,
    Elsewhere,
}

/// A sink that reads its second chunk back damaged.
struct Damaged(Vec<u8>, Vec<u64>, Damage);
impl Sink for Damaged {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.1.push(self.0.len() as u64);
        Sink::write(&mut self.0, bytes)
    }
    fn read(&mut self, at: u64, out: &mut [u8]) -> std::io::Result<usize> {
        if self.1.get(1) != Some(&at) {
            return Sink::read(&mut self.0, at, out);
        }
        match self.2 {
            Damage::Zeroed => out.fill(0),
            Damage::Short => return Sink::read(&mut self.0, at, &mut out[..10]),
            Damage::Elsewhere => return Sink::read(&mut self.0, at - 64, out),
        };
        Ok(out.len())
    }
}

/// A history that spilled three chunks, its sink reading the second back damaged: reaching
/// a tick in that chunk (`at`) and taking its capsule are each refused with the row.
fn damaged(how: Damage, fault: Fault) -> Result<(), String> {
    let mut sim = field(8, 2);
    let mut history =
        History::start(&mut sim, Some(Box::new(Damaged(vec![], vec![], how)))).map_err(text)?;
    history.fault = fault;
    for t in 0..3_500 {
        let e = event(t, message("load", vec![1; 1024]));
        history.input(&mut sim, e).map_err(text)?;
        history.before(&mut sim).map_err(text)?;
        sim.step(1);
        history.after(&mut sim).map_err(text)?;
    }
    let row = match how {
        Damage::Short => "E0517",
        _ => "E0517",
    };
    let at = history.at(Tick(1_500)).map(drop);
    let capsule = history.capsule().map(drop);
    match (at, capsule) {
        (Err(a), Err(c)) if a.code() == row && c.code() == row => Ok(()),
        (a, c) => Err(format!(
            "{how:?}: {:?}, {:?}",
            a.err().map(|e| e.code()),
            c.err().map(|e| e.code())
        )),
    }
}

#[test]
fn a_spill_read_back_wrong_is_refused() {
    for how in [Damage::Zeroed, Damage::Short, Damage::Elsewhere] {
        assert_eq!(damaged(how, Fault::None), Ok(()));
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_spill_digest_unchecked_is_refused() {
    let refused = damaged(Damage::Zeroed, Fault::SpillDigestUnchecked).unwrap_err();
    assert_eq!(refused, "Zeroed: Some(\"E0901\"), Some(\"E0901\")");
}

/// A chunk or one of its records with a byte left over is refused, and a frame's tag that
/// is no frame's.
#[test]
fn a_chunk_with_bytes_left_over_is_refused() {
    use exact_game_core::data::Writer;
    let record = |extra: &[u8], tag: u16| {
        let mut w = Writer::new();
        Tick(3).encode(&mut w);
        None::<u64>.encode(&mut w);
        None::<u64>.encode(&mut w);
        0u64.encode(&mut w);
        w.len(1);
        w.u16(tag);
        w.bytes(&data::encode(&crate::capsule::FrameData(0, vec![])));
        w.raw(extra);
        w.into_bytes()
    };
    let chunk = |r: Vec<u8>, extra: &[u8]| {
        let mut w = Writer::new();
        w.len(1);
        w.bytes(&r);
        w.raw(extra);
        w.into_bytes()
    };
    assert!(crate::history::decoded(&chunk(record(&[], 22), &[])).is_ok());
    assert!(crate::history::decoded(&chunk(record(&[], 22), &[0])).is_err());
    assert!(crate::history::decoded(&chunk(record(&[0], 22), &[])).is_err());
    assert!(crate::history::decoded(&chunk(record(&[], 30), &[])).is_err());
}

#[derive(Clone, Copy, Data)]
struct Blob(u64);
components! { resources: [Blob] }
/// A game whose one resource is supplied content.
struct Edited;
impl Game for Edited {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .supplied::<Blob>(|b, _| Ok(b))
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// Under every policy a content edit is refused at the door with its row, the world is
/// unchanged, and the recording goes on.
fn content(fault: Fault) -> Result<(), String> {
    let claim = Policy::claim::<Edited>(None);
    for (policy, row) in [
        (claim, "E0512"),
        (Policy::History, "E0965"),
        (Policy::Rolling { every: 64 }, "E0965"),
    ] {
        let source = Content::default();
        let a = source.add(data::encode(&Blob(1)));
        let b = source.add(data::encode(&Blob(2)));
        let mut sim =
            Sim::new_with::<Edited>((), 0, Identity::default(), &source, &[(Blob::ID, a)])
                .map_err(|e| e.to_string())?;
        let mut recorder = Recorder::under(&sim, policy).map_err(text)?;
        recorder.fault = fault;
        let (resource, digest) = (Blob::ID, b);
        let edit = event(0, InputKind::Content { resource, digest });
        let was = sim.hash();
        match recorder.input(&mut sim, edit) {
            Err(e) if e.code() == row && sim.hash() == was => {}
            Err(e) => return Err(format!("{policy:?}: {}", text(e))),
            Ok(()) if sim.hash() == was => {
                return Err(format!("{policy:?}: the edit was dropped silently"))
            }
            Ok(()) => return Err(format!("{policy:?}: the edit was admitted")),
        }
        for _ in 0..3 {
            recorder.before(&mut sim).map_err(text)?;
            sim.step(1);
            recorder
                .observe(&sim)
                .map_err(|e| format!("{policy:?}: {}", text(e)))?;
        }
    }
    Ok(())
}

#[test]
fn a_content_edit_is_refused_at_the_door_under_every_policy() {
    assert_eq!(content(Fault::None), Ok(()));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_content_edit_dropped_silently_is_refused() {
    let refused = content(Fault::ContentDropped).unwrap_err();
    assert_eq!(refused, "History: the edit was dropped silently");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_content_edit_admitted_is_refused() {
    let refused = content(Fault::ContentAdmitted).unwrap_err();
    assert_eq!(refused, "History: the edit was admitted");
}

/// A capsule read by the decoder's rules for parts as they were before crash capsules: a
/// required part it does not know is refused (E0911), an optional one skipped.
fn read_before(bytes: &[u8]) -> Result<(), u16> {
    for p in crate::codec::parts(bytes).map_err(|_| 0u16)? {
        let known = matches!(p.tag, 1..=13 | 20..=25 | 255..=511);
        match (p.tag, p.required) {
            (30, false) => {}
            (_, true) if known => {}
            (_, true) => return Err(p.tag),
            _ if known || p.tag == 30 => return Err(p.tag),
            _ => {}
        }
    }
    Ok(())
}

/// A crash capsule is refused by a reader from before it; an ordinary one is read by both,
/// and the crash reads back as one with its pending events.
fn marked(fault: Fault) -> Result<(), String> {
    let mut sim = field(8, 2);
    let mut history = History::start(&mut sim, None).map_err(text)?;
    for t in 0..70 {
        let e = event(t, message("ping", vec![1]));
        history.input(&mut sim, e).map_err(text)?;
        history.before(&mut sim).map_err(text)?;
        sim.step(1);
        history.after(&mut sim).map_err(text)?;
    }
    let ordinary = history.capsule().map_err(text)?.encode();
    let boom = event(sim.tick().0, message("boom", vec![]));
    history.input(&mut sim, boom).map_err(text)?;
    history.before(&mut sim).map_err(text)?;
    let mut crashed = history.crashed().map_err(text)?;
    crashed.fault = fault;
    let bytes = crashed.encode();
    let read = Capsule::decode(&bytes).map_err(text)?;
    if read_before(&ordinary).is_err() || !read.crashed() || read.pending().len() != 1 {
        return Err("the capsules read back otherwise".into());
    }
    match read_before(&bytes) {
        Err(41) => Ok(()),
        other => Err(format!("a reader from before reads the crash as {other:?}")),
    }
}

#[test]
fn a_crash_capsule_is_refused_by_a_reader_from_before_it() {
    assert_eq!(marked(Fault::None), Ok(()));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_crash_capsule_without_its_marker_is_refused() {
    assert!(marked(Fault::CrashUnmarked).is_err());
}

/// A crash capsule, with no pending events and with one, written as text and read back:
/// the bytes are the capsule's.
fn crash_text(fault: Fault) -> Result<(), String> {
    for pending in [false, true] {
        let mut sim = field(8, 2);
        let mut history = History::start(&mut sim, None).map_err(text)?;
        for t in 0..3 {
            let e = event(t, message("ping", vec![1]));
            history.input(&mut sim, e).map_err(text)?;
            history.before(&mut sim).map_err(text)?;
            sim.step(1);
            history.after(&mut sim).map_err(text)?;
        }
        if pending {
            let boom = event(sim.tick().0, message("boom", vec![2]));
            history.input(&mut sim, boom).map_err(text)?;
        }
        history.before(&mut sim).map_err(text)?;
        let mut crashed = history.crashed().map_err(text)?;
        crashed.fault = fault;
        let bytes = crashed.encode();
        let read = Capsule::from_text(&crashed.to_text().map_err(text)?)
            .map_err(|e| format!("pending {pending}: {}", text(e)))?;
        if read.encode() != bytes || read.pending().len() != usize::from(pending) {
            return Err(format!("pending {pending}: the text reads back otherwise"));
        }
    }
    Ok(())
}

#[test]
fn a_crash_capsule_survives_its_text_form() {
    assert_eq!(crash_text(Fault::None), Ok(()));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_crash_marker_read_as_optional_is_refused() {
    let refused = crash_text(Fault::CrashMarkerOptional).unwrap_err();
    assert!(refused.starts_with("pending false: E09"), "{refused}");
}
