//! The sounding script as the worker runs it, rendered offline: the digest the
//! browser's worklet output must equal (`pin.txt`), through `Mixer::render` in one
//! call and through the player a block at a time, and the digest of the buffer the
//! held check captures (`heard.txt`). And the session's delivery, read by each of
//! its readers once.
use exact_game_audio::{decode, AudioKind, Mixer, Rendered, PLAY};
use exact_game_audio_player::{Count, Player};
use exact_game_core::data::fnv1a;
use exact_game_core::{data, CueKey, CueKind, Outbound, Tick};
use exact_game_web::{Entry, Session};
use exact_game_web_sound::Sound;
use exact_game_web_sounding::{sounds, Args, Sounding, FLASH, PERIOD};

const RATE: u32 = 48_000;
/// The quantum of silence the held check's buffer begins and ends with.
const QUANTUM: usize = 128;

fn made() -> Session {
    let mut session = Session::new(1, 1);
    let args = Args {
        bodies: 64,
        ..Args::default()
    };
    session.bytes = data::encode(&args);
    session.bytes.extend(exact_game_drift::SEED.to_le_bytes());
    assert_eq!(session.make::<Sounding>(), 0, "{}", session.message);
    session
}

/// The batches of `ticks` ticks advanced one at a time, as the held check does.
fn batches(ticks: u64) -> (Vec<Vec<u8>>, Sound) {
    let mut session = made();
    let mut sound = Sound::new(&sounds(), session.reader());
    sound.open(RATE);
    take(&mut session, &mut sound);
    let mut out = vec![sound.output.clone()];
    for _ in 0..ticks {
        assert_eq!(session.advance(1), 0, "{}", session.message);
        take(&mut session, &mut sound);
        out.push(sound.output.clone());
    }
    (out, sound)
}

/// The sound reads the session's deliveries, as `sound_take` does.
fn take(session: &mut Session, sound: &mut Sound) {
    let code = exact_game_web_sound::take_from(sound, session);
    assert_eq!(code, 0, "{}", session.message);
}

fn sorted(mut keys: Vec<CueKey>) -> Vec<CueKey> {
    keys.sort();
    keys
}

#[test]
fn the_script_renders_to_the_pinned_digest_both_ways() {
    let (batches, sound) = batches(PERIOD);
    let mut mixer = Mixer::new(RATE, &sounds());
    let mut plays = Vec::new();
    for bytes in &batches {
        let batch = decode(bytes).unwrap();
        for c in &batch.commands {
            if let AudioKind::Play { key, .. } = c.kind {
                plays.push(key);
            }
        }
        mixer.push(&batch).unwrap();
    }
    let mut out = Rendered::default();
    mixer.render(Tick(0)..Tick(PERIOD), 60, &mut out).unwrap();
    let pinned = include_str!("pin.txt").trim();
    assert_eq!(
        format!("{:016x}", out.digest()),
        pinned,
        "Mixer::render's digest"
    );
    let plays = sorted(plays);
    assert_eq!(sound.ledger.keys(), plays, "the ledger is what was sent");

    let mut player = Player::new(RATE, 60, 0, true);
    player.input = sounds().encode();
    assert_eq!(player.open(), 0);
    for (t, bytes) in batches.iter().enumerate() {
        player.input.clone_from(bytes);
        assert_eq!(player.push(t as u64), 0, "{}", player.sentence());
    }
    while player.counter(Count::Frames) < PERIOD * 800 {
        player.render(128);
    }
    assert_eq!(
        format!("{:016x}", player.counter(Count::Digest)),
        pinned,
        "the player's"
    );
    assert_eq!(
        player.ledger.keys(),
        plays,
        "each cue sent starts once, by key"
    );
    let peak = out.samples.iter().fold(0f32, |m, x| m.max(x.abs()));
    assert!(
        peak > 0.2 && out.sounds.len() > 12,
        "the script is heard: {peak}"
    );
    // The held check's buffer: a quantum of silence, the script, a quantum of silence.
    let silence = [0f32; 2 * QUANTUM];
    let frames = silence.iter().chain(&out.samples).chain(&silence);
    let bytes: Vec<u8> = frames.flat_map(|x| x.to_le_bytes()).collect();
    let heard = include_str!("heard.txt").trim();
    assert_eq!(
        format!("{:016x}", fnv1a(&bytes)),
        heard,
        "the captured buffer's"
    );
    // The moving and circling sources tell the channels apart in what is pinned.
    let apart = out
        .samples
        .chunks(2)
        .filter(|f| (f[0] - f[1]).abs() > 0.01)
        .count();
    assert!(apart > 10_000, "the channels differ in {apart} frames");
}

type Check = Result<(), String>;

/// A reader the test supplies: what it reads of the session's deliveries, in order.
struct Heard {
    reader: exact_game_web::Reader,
    read: Vec<Outbound>,
}

impl Heard {
    fn new(session: &mut Session) -> Heard {
        let reader = session.reader();
        Heard {
            reader,
            read: vec![],
        }
    }
    fn take(&mut self, session: &mut Session) {
        let read = &mut self.read;
        let code = session.take(&self.reader, &mut |_, u| {
            read.extend(u.entries.iter().filter_map(|e| match e {
                Entry::Out { out, .. } => Some(out.clone()),
                Entry::Replaced { .. } => None,
            }));
        });
        assert_eq!(code, 0, "{}", session.message);
    }
    fn messages(&self) -> Vec<&str> {
        let mut topics = vec![];
        for o in &self.read {
            if let Outbound::Message(m) = o {
                topics.push(m.topic.as_str());
            }
        }
        topics
    }
    fn cues(&self, kind: CueKind) -> usize {
        let of = |o: &&Outbound| matches!(o, Outbound::Cue(c) if c.key.kind == kind.id);
        self.read.iter().filter(of).count()
    }
}

/// Tick 30 emits a message, a cue that is not a sound and a sound: each reader of
/// the session's delivery gets its own, once, however often it reads.
fn readers(seed: Option<fn(&Outbound) -> bool>) -> Check {
    let mut session = made();
    #[cfg(debug_assertions)]
    if let Some(keep) = seed {
        session.seed_delivery(exact_game_web::DeliverySeed::Keep(keep));
    }
    let _ = seed;
    let mut sound = Sound::new(&sounds(), session.reader());
    let mut reader = Heard::new(&mut session);
    sound.open(RATE);
    for _ in 0..31 {
        assert_eq!(session.advance(1), 0, "{}", session.message);
        for _ in 0..2 {
            take(&mut session, &mut sound);
            reader.take(&mut session);
        }
    }
    let blips = reader.messages().iter().filter(|m| **m == "blip").count();
    let flashes = reader.cues(FLASH);
    if (blips, flashes) != (1, 1) {
        return Err(format!(
            "the test's reader gets the message and the flash once: {blips} and {flashes}"
        ));
    }
    let blip = CueKey {
        tick: Tick(30),
        kind: PLAY.id,
        source: None,
        n: 0,
    };
    let heard = sound.ledger.keys().iter().filter(|k| **k == blip).count();
    if heard != 1 {
        return Err(format!("the sound gets its play once: {heard}"));
    }
    Ok(())
}

#[test]
fn each_reader_gets_its_own_once() {
    readers(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_sound_delivering_for_itself_is_refused() {
    let only_plays = |o: &Outbound| matches!(o, Outbound::Cue(c) if c.key.kind == PLAY.id);
    let found = readers(Some(only_plays)).expect_err("the check passed a seeded failure");
    println!("refused: {found}");
    assert!(found.contains("the test's reader gets"), "{found}");
}
