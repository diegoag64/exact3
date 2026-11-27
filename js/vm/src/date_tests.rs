use super::*;
use exact_js_vm_api::bytecode::{BytecodeArtifact, Constant, Function, Op as ByteOp};
use sha2::{Digest, Sha256};
use std::time::Instant;

struct NoHost;
impl Host for NoHost {
    fn call_sync(
        &mut self,
        _: u32,
        _: Vec<exact_js_vm_api::HostArg>,
    ) -> Result<exact_js_vm_api::HostValue, String> {
        Err("synchronous operation unavailable".into())
    }
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        unreachable!()
    }
}

#[test]
fn a_date_replays_the_recorded_clock_and_keeps_its_own_time() {
    let limits = Limits::default();
    let session = SessionInputs {
        clock_ms: -1,
        ..Default::default()
    };
    let mut r = Realm::new(limits, session);
    let mut keep = Function::new("keep", 2);
    keep.emit(ByteOp::CoreGlobal, &[0, 0]);
    keep.emit(ByteOp::Return, &[0]);
    let mut p = BytecodeArtifact::new(vec![keep]);
    p.constants.push(Constant::String(b"Date".to_vec()));
    p.globals = 1;
    let fixture = Realm::verify_bytecode(&p.encode()).unwrap();
    r.load(fixture).unwrap();
    let date = r.date_constructor(&[], true, &mut NoHost).unwrap();
    r.state.globals[0] = date;
    r.finish(Ok(())).unwrap();
    let encoded = Realm::encode_snapshot(&r.snapshot().unwrap());
    assert_eq!(encoded.bytes[4], 16);
    let mut replay = Realm::from_checkpoint(&encoded, limits).unwrap();
    let value = replay
        .date_method(Op::ToISOString, date, &[], &mut NoHost)
        .unwrap();
    assert_eq!(replay.describe(value), "1969-12-31T23:59:59.999Z");
    assert_eq!(
        replay.date_static(Op::DateNow, &[], &mut NoHost),
        Ok(V::number(-1.))
    );
    let future = SessionInputs {
        clock_ms: 1234,
        time_zone: "America/New_York".into(),
        ..Default::default()
    };
    let mut launch = Realm::from_launch_snapshot(&encoded, limits, future).unwrap();
    assert_eq!(
        launch.date_static(Op::DateNow, &[], &mut NoHost),
        Ok(V::number(1234.))
    );
    assert_eq!(launch.date_value(date), Ok(-1.));
    assert!(matches!(
        launch.date_method(Op::SetFullYear, date, &[V::int(1999)], &mut NoHost),
        Err(Failure::Refused(r)) if r.code == "DateTimeZone"
    ));
    assert_eq!(launch.date_value(date), Ok(-1.));

    let mut seed = encoded;
    seed.bytes[4] = 14;
    seed.digest = Sha256::digest(&seed.bytes).into();
    assert!(Realm::from_checkpoint(&seed, limits)
        .err()
        .unwrap()
        .message
        .contains("invalid record layout"));
}

type Parse = fn(&mut Realm, V) -> Run<f64>;

/// `Date.parse` debits one unit per input byte, at 16 and 128 bytes.
fn parsing_law(parse: Parse) -> Result<(), String> {
    for len in [16, 128] {
        let mut r = Realm::new(Default::default(), Default::default());
        let text = r.text(&vec![b'x'; len]).unwrap();
        r.root(text).unwrap();
        let start = Instant::now();
        let before = r.fuel_spent();
        let parsed = parse(&mut r, text).map_err(|e| format!("{e:?}"))?;
        let work = r.fuel_spent() - before;
        if !parsed.is_nan() || work != len as u64 {
            return Err(format!("{len} bytes: {work} fuel"));
        }
        eprintln!("{len} bytes, {work} fuel, {:?}", start.elapsed());
    }
    Ok(())
}

#[test]
fn seeded_date_parsing_debits_each_input_byte_once() {
    assert_eq!(parsing_law(|r, text| r.date_parse_input(text)), Ok(()));
    // Seed: one more unit per parse is refused.
    let seeded: Parse = |r, text| {
        r.spend(1)?;
        r.date_parse_input(text)
    };
    assert_eq!(parsing_law(seeded), Err("16 bytes: 17 fuel".into()));
}

#[test]
fn seeded_local_operations_refuse_outside_utc_on_every_path() {
    let zone = |time_zone: &str| SessionInputs {
        time_zone: time_zone.into(),
        ..Default::default()
    };
    let refused =
        |result: Run<V>| matches!(result, Err(Failure::Refused(r)) if r.code == "DateTimeZone");
    let run = |time_zone: &str| {
        let mut r = Realm::new(Limits::default(), zone(time_zone));
        let invalid = r
            .date_constructor(&[V::number(f64::NAN)], true, &mut NoHost)
            .unwrap();
        r.root(invalid).unwrap();
        let local = r.text(b"2020-01-01T00:00").unwrap();
        r.root(local).unwrap();
        [
            refused(r.date_constructor(&[V::int(275_761), V::int(0)], true, &mut NoHost)),
            refused(r.date_constructor(&[V::int(1999), V::int(0)], true, &mut NoHost)),
            refused(r.date_method(Op::SetMonth, invalid, &[V::int(1)], &mut NoHost)),
            refused(r.date_method(Op::GetHours, invalid, &[], &mut NoHost)),
            refused(r.date_method(Op::ToString, invalid, &[], &mut NoHost)),
            refused(r.date_parse_input(local).map(V::number)),
            r.date_value(invalid).is_ok_and(f64::is_nan),
        ]
    };
    assert_eq!(run("America/New_York"), [true; 7]);
    // Seed: the same paths in UTC do not refuse, so the check can fail.
    assert_eq!(run("UTC"), [false, false, false, false, false, false, true]);
}
