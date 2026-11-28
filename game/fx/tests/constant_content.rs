use exact_game_fx::*;
mod corpus;

mod fast {
    use super::*;
    effects! { pub STREAM = Effect::rate(40000.0).life(1); }
}
mod burst {
    use super::*;
    effects! { pub SPARKS = Effect::burst(24).life(1); }
}
fn same(
    a: Result<Prepared, Refusal>,
    b: Result<Prepared, Refusal>,
    change: impl FnOnce(&mut Vec<[u8; 192]>),
) -> (usize, usize) {
    match (a, b) {
        (Ok(a), Ok(b)) => {
            let (a, mut bytes) = a.into_parts();
            let (b, expected) = b.into_parts();
            assert_eq!(a.rows(), b.rows(), "table rows");
            change(&mut bytes);
            assert_eq!(bytes, expected, "all 192 payload bytes");
            (bytes.len(), 0)
        }
        (Err(a), Err(b)) => {
            assert_eq!(a, b, "refusal code, effect, field and remedy");
            (0, 1)
        }
        (a, b) => panic!("acceptance differs: {a:?}, {b:?}"),
    }
}
fn unspecified(mut rate: impl FnMut(u32) -> u32) {
    for (hz, stream, burst) in [
        (
            120,
            Some((96, 125, 375, 288, 14585062342856440751)),
            8760951274116368687,
        ),
        (30, None, 14144157105231363277),
        (60, None, 14389991278156782955),
        (
            144,
            Some((47, 51, 306, 282, 3976419400911497899)),
            7741684420486022983,
        ),
    ] {
        for (rows, expected) in [
            (fast::EFFECTS, stream),
            (burst::EFFECTS, Some((1, 1, 24, 256, burst))),
        ] {
            match (rows.compile(rate(hz), 1), expected) {
                (Ok(prepared), Some((q, m, slots, period, hash))) => {
                    let (table, bytes) = prepared.into_parts();
                    let row = &table.rows()[0].1;
                    assert_eq!(
                        (row.hz, row.q, row.m, row.slots, row.period),
                        (hz, q, m, slots, period),
                        "retained interval"
                    );
                    let actual = bytes[0].iter().fold(0xcbf29ce484222325u64, |h, b| {
                        (h ^ *b as u64).wrapping_mul(0x100000001b3)
                    });
                    assert_eq!(actual, hash, "retained payload");
                }
                (Err(refusal), None) => assert_eq!(
                    (refusal.code, refusal.effect, refusal.field),
                    ("FX01", "STREAM", "rate")
                ),
                (actual, expected) => {
                    panic!("retained acceptance differs: {actual:?}, {expected:?}")
                }
            }
        }
    }
    assert_eq!((fast::STREAM, burst::SPARKS), (Id(0), Id(0)));
}
#[test]
fn unspecified_rates_use_the_installation_rate() {
    unspecified(|hz| hz);
}
#[test]
fn declared_rate_refuses_another_installation_rate() {
    mod stream {
        use super::*;
        effects! { hz: 120; pub STREAM = Effect::rate(40000.0).life(1); }
    }
    mod burst {
        use super::*;
        effects! { hz: 120; pub SPARKS = Effect::burst(24).life(1); }
    }
    assert_eq!((stream::STREAM, burst::SPARKS), (Id(0), Id(0)));
    for (content, effect) in [(stream::EFFECTS, "STREAM"), (burst::EFFECTS, "SPARKS")] {
        same(
            content.compile(120, 1),
            (&**content).compile(120, 1),
            |_| {},
        );
        rate_names(content.compile(60, 1).unwrap_err());
        assert_eq!(
            content.compile(60, 1).unwrap_err(),
            Refusal {
                code: "FX00",
                effect,
                field: "hz",
                fix: "declare effects at the installation tick rate",
                rates: Some((std::num::NonZeroU32::new(120).unwrap(), 60)),
            }
        );
    }
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "retained acceptance differs")]
fn seeded_implicit_sixty_is_refused() {
    unspecified(|_| 60);
}

const RATES: [u32; 4] = [30, 60, 120, 144];
const fn constants(hz: u32) -> [Result<Constants<1>, Refusal>; corpus::COUNT] {
    let rows = corpus::definitions(hz);
    let mut compiled = [const {
        Err(Refusal {
            code: "",
            effect: "",
            field: "",
            fix: "",
            rates: None,
        })
    }; corpus::COUNT];
    let mut at = 0;
    while at < rows.len() {
        compiled[at] = Constants::new([rows[at]], hz);
        at += 1;
    }
    compiled
}
static COMPILED: [[Result<Constants<1>, Refusal>; corpus::COUNT]; 4] =
    [constants(30), constants(60), constants(120), constants(144)];
fn corpus_check(mut change: impl FnMut(&mut Vec<[u8; 192]>)) -> (usize, usize) {
    let (mut payloads, mut refusals) = (0, 0);
    for (rate, hz) in RATES.into_iter().enumerate() {
        for (at, row) in corpus::definitions(hz).into_iter().enumerate() {
            for cells in [0, 1, 4, 8] {
                let constant = match &COMPILED[rate][at] {
                    Ok(c) => c.compile(hz, cells),
                    Err(r) => Err(r.clone()),
                };
                let runtime = [row].as_slice().compile(hz, cells);
                let (p, r) = same(constant, runtime, &mut change);
                payloads += p;
                refusals += r;
            }
        }
    }
    (payloads, refusals)
}
#[test]
fn constant_and_runtime_paths_agree_over_the_corpus() {
    let (payloads, refusals) = corpus_check(|_| {});
    println!("definitions={} rates=4 atlas_sizes=4 payloads={payloads} payload_bytes={} refusals={refusals}", corpus::COUNT, payloads * 192);
    assert!(payloads > 0 && refusals > 0);
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "all 192 payload bytes")]
fn seeded_constant_payload_byte_is_refused() {
    corpus_check(|bytes| bytes[0][191] ^= 1);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "both tick rates")]
fn seeded_missing_rates_are_refused() {
    let mut refusal = COMPILED[2][0].as_ref().unwrap().compile(60, 8).unwrap_err();
    refusal.rates = None;
    rate_names(refusal);
}

fn rate_names(refusal: Refusal) {
    let message = format!("{refusal:?}");
    assert!(
        message.contains("120") && message.contains("60"),
        "both tick rates: {message}"
    );
}
