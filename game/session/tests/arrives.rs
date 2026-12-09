//! A game's own arrival (`Session::shelve_with`): the host gives it records
//! through `Session::arrives`, as one guarded call of the session; the session
//! steps it once an advance within the host's bound, runs none of the ticks it
//! is asked for, and shows no frame until every row is written and an upload
//! has put them on the device. Then the world presents at the tick it was made
//! at. The picture path's calls refuse such a session, naming `arrives`.
use exact_game_asset::{Missed, Refused, Shelf};
use exact_game_core::math::Pose;
use exact_game_core::*;
use exact_game_render_core::{Changes, Pass, Pipeline, Producer, Records, Registrar};
use exact_game_render_core::{Reported, Role, ViewMath};
use exact_game_session::{Adding, Arrives, Origin, Refusal, Renderer, Seed, Session};
use exact_gpu_device::{Command, Frame};
use std::panic;

struct Still;
impl Game for Still {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(4.0)));
    }
}

/// The side of the layer arrival writes into: a row is 64 bytes.
const SIDE: u32 = 16;
const ROW: u32 = SIDE * 4;

/// A producer that keeps the one layer arrival writes rows into.
struct Pool(Vec<u8>);
impl Producer for Pool {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("arrives-pool");
        r.shader("@vertex fn v(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{return vec4f(f32(i),0,0,1);}@fragment fn f()->@location(0) vec4f{return vec4f(1);}");
        r.pipeline(Pipeline::new(Role::Color, "v", &[]).fragment("f"));
        r.array(0, "arrives.pool", [SIDE; 2], 1);
    }
    fn sync(&mut self, _: &Changes<'_>, _: &mut Records<'_>) {}
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
    fn layer(&mut self, _: u32, _: u32) -> &mut [u8] {
        &mut self.0
    }
}

/// Waits for records 7 and 9, then writes its rows into the pool, as many
/// whole rows a step as the bound it is given holds.
struct Rows {
    given: Vec<u64>,
    rows: u32,
    row: u32,
    /// The bound each step was given, and the bytes it wrote.
    steps: Vec<(u32, u32)>,
}

impl Arrives for Rows {
    fn wanted(&self) -> Vec<u64> {
        [7, 9]
            .into_iter()
            .filter(|d| !self.given.contains(d))
            .collect()
    }
    fn record(&mut self, digest: u64, bytes: Vec<u8>) -> Result<(), Missed> {
        if bytes != [digest as u8] {
            return Err((Refused::Digest, digest));
        }
        self.given.push(digest);
        Ok(())
    }
    fn missing(&self) -> Option<u64> {
        self.wanted().first().copied()
    }
    fn step(&mut self, renderer: &mut Renderer, bound: u32) -> Result<bool, Missed> {
        if !self.wanted().is_empty() {
            return Ok(false);
        }
        let mut wrote = 0;
        while self.row < self.rows && wrote + ROW <= bound {
            let rgba = [self.row as u8; ROW as usize];
            renderer.write_layer("arrives.pool", 0, [0, self.row % SIDE, SIDE, 1], &rgba);
            (self.row, wrote) = (self.row + 1, wrote + ROW);
        }
        self.steps.push((bound, wrote));
        Ok(self.row == self.rows)
    }
}

/// The pool, and rows to write as many as the catalogue has bytes: what adds
/// producers is all a shelving callback is given of the renderer.
fn add(renderer: &mut Adding<'_>, _: &Shelf, catalogue: &[u8]) -> Result<Rows, Refusal> {
    renderer.add(Pool(vec![0; (SIDE * ROW) as usize]));
    Ok(Rows {
        given: vec![],
        rows: catalogue.len() as u32,
        row: 0,
        steps: vec![],
    })
}

fn made(seed: Option<Seed>) -> Result<Session, String> {
    let mut s = Session::new(1, 1);
    s.seed = seed;
    let origin = || {
        Ok(Origin::of::<Still>(
            Identity::default(),
            data::encode(&()),
            1,
            |_| {},
        ))
    };
    s.make(origin).map_err(String::from)?;
    Ok(s)
}

/// Shelves rows as many as the catalogue's bytes, then attaches the view: a
/// producer is added before the renderer's first sync.
fn shelved(s: &mut Session, catalogue: Vec<u8>) -> Result<(), String> {
    s.shelve_with(catalogue, add).map_err(String::from)?;
    s.attach(ViewId(0), [64.0, 48.0], 1.0)
        .map(drop)
        .map_err(String::from)
}

/// The bytes of layer rows `frame` writes, and the widest row's pitch.
fn queued(frame: &Frame) -> (u32, u32) {
    let rows = frame.commands.iter().filter_map(|c| match c {
        Command::WriteTexture(_, _, bytes, pitch, _) => Some((bytes.length, *pitch)),
        Command::WriteTextureMip(_, _, bytes, pitch, _, _) => Some((bytes.length, *pitch)),
        _ => None,
    });
    rows.fold((0, 0), |(sum, most), (length, pitch)| {
        (sum + length, most.max(pitch))
    })
}

/// Shelves `rows` rows under the host's `bound`, set before shelving when
/// `before` and once shelved otherwise, before any advance; gives the records
/// and advances, asking for ticks, until it has arrived: what fails, if
/// anything, of what the session must do.
fn arrives(seed: Option<Seed>, rows: u32, bound: u32, before: bool) -> Result<(), String> {
    let mut s = made(seed)?;
    if before {
        s.layer_bound(bound).map_err(String::from)?;
    }
    shelved(&mut s, vec![0; rows as usize])?;
    if !before {
        s.layer_bound(bound).map_err(String::from)?;
    }
    let wanted = s.arrives(|a: &mut Rows| a.wanted()).unwrap();
    assert_eq!(wanted, [7, 9]);
    let refused = s.arrives(|a: &mut Rows| a.record(7, vec![0])).unwrap();
    assert_eq!(
        refused,
        Err((Refused::Digest, 7)),
        "a record is refused by its reader"
    );
    for digest in wanted {
        s.arrives(|a: &mut Rows| a.record(digest, vec![digest as u8]))
            .unwrap()
            .unwrap();
    }
    let mut steps = 0;
    while !s.arrived() {
        steps += 1;
        if s.frame(ViewId(0), 1.0).is_ok() {
            return Err(format!("a frame was shown before step {steps}"));
        }
        let before = s.arrives(|a: &mut Rows| a.row).unwrap();
        s.advance(3).map_err(String::from)?;
        let wrote = s.arrives(|a: &mut Rows| a.row).unwrap() != before;
        if s.arrived() && wrote {
            return Err(format!(
                "arrived at step {steps}, which wrote rows no upload has put on the device"
            ));
        }
        let (wrote, pitch) = queued(&s.upload().map_err(String::from)?);
        if wrote > bound || pitch > bound {
            return Err(format!(
                "upload {steps} wrote {wrote} bytes in rows of {pitch}, over a host's bound of {bound}"
            ));
        }
        if steps > 10_000 {
            return Err("arrival never ended".into());
        }
    }
    let tick = s.read(|sim| sim.tick()).map_err(String::from)?;
    if tick != Tick(0) {
        return Err(format!("the world ran to {tick:?} while arriving"));
    }
    s.frame(ViewId(0), 1.0).map_err(String::from)?;
    let given = s.arrives(|a: &mut Rows| a.steps.clone()).unwrap();
    for (step, (given, wrote)) in given.into_iter().enumerate() {
        if given != bound || wrote > bound {
            return Err(format!(
                "step {} was given {given} bytes and wrote {wrote}, under a host's bound of {bound}",
                step + 1
            ));
        }
    }
    // Whole rows a step, and one step more for the upload of the last.
    let most = rows.div_ceil(bound / ROW) + 1;
    if steps > most {
        return Err(format!("{steps} steps for {rows} rows, over {most}"));
    }
    Ok(())
}

#[test]
fn a_games_own_arrival_is_stepped_within_the_hosts_bound_until_written_before_a_frame() {
    for rows in [8, 64] {
        for bound in [ROW, 4 * ROW] {
            for before in [false, true] {
                arrives(None, rows, bound, before).unwrap();
            }
        }
    }
}

/// What `seed` makes of the arrival of 64 rows under a bound of four, or that
/// a release build ignores it.
fn refused(seed: Seed) -> Option<String> {
    let refused = arrives(Some(seed), 64, 4 * ROW, false);
    cfg!(debug_assertions).then(|| refused.unwrap_err())
}

#[test]
fn seeded_frame_shown_while_arriving_is_refused() {
    if let Some(why) = refused(Seed::ShowsArriving) {
        assert_eq!(why, "a frame was shown before step 1");
    }
}

#[test]
fn seeded_gate_open_before_the_upload_is_refused() {
    if let Some(why) = refused(Seed::OpensAtCopy) {
        assert!(why.contains("no upload has put on the device"), "{why}");
    }
}

#[test]
fn seeded_ticks_run_while_arriving_are_refused() {
    if let Some(why) = refused(Seed::ArrivingTicks) {
        assert!(why.starts_with("the world ran to"), "{why}");
    }
}

#[test]
fn seeded_bound_not_given_is_refused() {
    if let Some(why) = refused(Seed::BoundIgnored) {
        assert!(why.contains("under a host's bound of 256"), "{why}");
    }
}

#[test]
fn seeded_default_bound_taken_at_shelving_is_refused() {
    let refused = arrives(Some(Seed::ShelfBoundDefault), 64, 4 * ROW, true);
    if cfg!(debug_assertions) {
        let why = refused.unwrap_err();
        assert!(why.contains("under a host's bound of 256"), "{why}");
    }
    arrives(Some(Seed::ShelfBoundDefault), 64, 4 * ROW, false).unwrap();
}

/// The calls of a host that copied the picture path: each refusal's sentence.
fn picture_calls(s: &mut Session) -> [String; 3] {
    [
        s.wanted().map(|_| ()),
        s.record(7, vec![7]),
        Err(s.absent()),
    ]
    .map(|done| done.map_or_else(String::from, |()| "taken".into()))
}

#[test]
fn the_picture_paths_calls_refuse_a_games_own_shelf_naming_arrives() {
    let mut s = made(None).unwrap();
    shelved(&mut s, vec![0; 8]).unwrap();
    for sentence in picture_calls(&mut s) {
        assert!(sentence.contains("`Session::arrives`"), "{sentence}");
    }
}

/// A callback that changes the arrival and panics, then one on the poisoned
/// session: what fails of the guard.
fn guarded(seed: Option<Seed>) -> Result<(), String> {
    let mut s = made(seed)?;
    shelved(&mut s, vec![0; 8])?;
    let panicked = panic::catch_unwind(panic::AssertUnwindSafe(|| {
        s.arrives(|a: &mut Rows| {
            a.row = 5;
            panic!("a host's callback panics after a change");
        })
    }));
    match panicked {
        Ok(Err(refused)) => assert!(String::from(refused).contains("after a change")),
        _ => return Err("a panic in the callback unwound through the host".into()),
    }
    if s.advance(0).is_ok() {
        return Err("a session whose callback panicked advances".into());
    }
    let mut ran = false;
    let again = s.arrives(|_: &mut Rows| ran = true);
    if again.is_ok() || ran {
        return Err("a callback ran on a poisoned session".into());
    }
    Ok(())
}

#[test]
fn a_callback_that_panics_poisons_the_session_and_none_runs_after() {
    guarded(None).unwrap();
}

#[test]
fn seeded_arrives_outside_the_guard_is_refused() {
    let refused = guarded(Some(Seed::ArrivesUnguarded));
    if cfg!(debug_assertions) {
        assert_eq!(
            refused.unwrap_err(),
            "a panic in the callback unwound through the host"
        );
    }
}

#[test]
fn a_session_shelved_for_pictures_refuses_a_games_arrival() {
    let mut s = made(None).unwrap();
    let catalogue = exact_game_asset::catalogue::write(256, [0; 2], &[], &[]);
    s.shelve(catalogue, |_, _| {}, |_, _| Ok(true)).unwrap();
    assert!(s.shelved());
    let refused = s.arrives(|a: &mut Rows| a.row).map(drop);
    assert!(
        refused.is_err(),
        "a picture shelf is given to a game's arrival"
    );
}

/// The layer the picture path writes a picture into, as wide as the picture.
struct Wide(Vec<u8>, u32);
impl Producer for Wide {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("arrives-wide");
        r.shader("@vertex fn v(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{return vec4f(f32(i),0,0,1);}@fragment fn f()->@location(0) vec4f{return vec4f(1);}");
        r.pipeline(Pipeline::new(Role::Color, "v", &[]).fragment("f"));
        r.array(0, "arrives.wide", [self.1, SIDE], 1);
    }
    fn sync(&mut self, _: &Changes<'_>, _: &mut Records<'_>) {}
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
    fn layer(&mut self, _: u32, _: u32) -> &mut [u8] {
        &mut self.0
    }
}

/// A picture `width` pixels wide and 16 high shelved on the picture path
/// under a host's `bound`, set before shelving when `before` and once shelved
/// otherwise, advanced and uploaded until it has arrived: the steps it took,
/// or what was refused, or the first upload that wrote more than the bound.
fn picture(seed: Option<Seed>, width: u32, bound: u32, before: bool) -> Result<u32, String> {
    use exact_game_asset::catalogue::{self, Cells, Entry, Place};
    use exact_game_asset::record::{self, Cut, Sampling};
    let mut s = made(seed)?;
    if before {
        s.layer_bound(bound).map_err(String::from)?;
    }
    let pixels = vec![9; (width * SIDE * 4) as usize];
    let cut = Cut::Grid { cols: 1, rows: 1 };
    let bytes = record::write_picture([width, SIDE], Sampling::Nearest, 0, cut, &pixels);
    let mut hash = data::Hasher::new();
    hash.bytes(&bytes);
    let entry = Entry {
        handle: 1,
        digest: hash.finish(),
        group: exact_game_asset::START,
        bytes: bytes.len() as u32,
        kind: exact_game_asset::Kind::Picture,
        place: Place::Nearest,
        sampling: Sampling::Nearest,
        border: 0,
        layer: 0,
        origin: [0; 2],
        size: [width, SIDE],
        cells: Cells::Grid([1; 2]),
        keepers: 0,
    };
    let catalogue = catalogue::write(width.max(SIDE), [1, 0], &[entry], &[]);
    let add: fn(&mut Renderer, &Shelf) = |r, _| r.add(Wide(vec![0; 128 * 64], 128));
    let arrive: exact_game_session::Arrive = |r, arrival| {
        arrival.step(&mut |_, rect, rows| r.write_layer("arrives.wide", 0, rect, rows))
    };
    s.shelve(catalogue, add, arrive).map_err(String::from)?;
    s.attach(ViewId(0), [64.0, 48.0], 1.0)
        .map_err(String::from)?;
    if !before {
        s.layer_bound(bound).map_err(String::from)?;
    }
    s.record(entry.digest, bytes).map_err(String::from)?;
    let mut steps = 0;
    while !s.arrived() && steps < 10_000 {
        steps += 1;
        s.advance(1).map_err(String::from)?;
        // Every row the step gave the producers, uploaded within the bound.
        let mut rows = 0;
        loop {
            let (wrote, pitch) = queued(&s.upload().map_err(String::from)?);
            if wrote > bound || pitch > bound {
                return Err(format!(
                    "an upload of step {steps} wrote {wrote} bytes in rows of {pitch}"
                ));
            }
            if wrote == 0 {
                break;
            }
            rows += wrote;
        }
        if rows > bound {
            return Err(format!(
                "step {steps} wrote {rows} bytes of rows, over {bound}, before {before}"
            ));
        }
    }
    Ok(steps)
}

/// In both orders the picture path arrives a row at a time under a bound of
/// one row, and refuses, by the bound's code, a row wider than the bound.
fn picture_law(seed: Option<Seed>) -> Result<(), String> {
    for before in [false, true] {
        let steps = picture(seed, 64, 256, before)?;
        if steps < SIDE {
            return Err(format!(
                "{steps} steps for {SIDE} rows of the bound, before {before}"
            ));
        }
        match picture(seed, 128, 256, before) {
            Err(refusal) if refusal.starts_with("E0") && !refusal.contains("poisoned") => {}
            other => {
                return Err(format!(
                    "a row wider than the bound, before {before}: {other:?}"
                ));
            }
        }
    }
    Ok(())
}

#[test]
fn the_picture_paths_arrival_begins_at_the_hosts_bound_in_either_order() {
    picture_law(None).unwrap();
}

#[test]
fn seeded_picture_shelf_begun_at_the_default_bound_is_refused() {
    let refused = picture_law(Some(Seed::ShelfBoundDefault));
    if cfg!(debug_assertions) {
        let refused = refused.unwrap_err();
        assert!(refused.contains("over 256, before true"), "{refused}");
    }
}

#[test]
fn shelve_projects_multi_variant_catalogue_and_refuses_unsupported_encoding() {
    use exact_game_asset::catalogue::{self, Cells, Entry, Place, Variant};
    use exact_game_asset::model_picture::Encoding;
    use exact_game_asset::record::Sampling;
    use exact_gpu_device::Capabilities;

    let base_entry = Entry {
        handle: 10,
        digest: 0x1000,
        group: 1,
        bytes: (16 + Encoding::Rgba8.chain_bytes(256)) as u32,
        kind: exact_game_asset::Kind::ModelPicture,
        place: Place::Unplaced,
        sampling: Sampling::Linear,
        border: 1,
        keepers: Encoding::Rgba8 as u32,
        layer: 0,
        origin: [0, 0],
        size: [256, 256],
        cells: Cells::Grid([9, 1]),
    };
    let multi = catalogue::write_with_variants(
        256,
        [0, 0],
        &[base_entry],
        &[],
        &[
            Variant {
                handle: 10,
                encoding: Encoding::Astc4x4,
                digest: 0x1001,
                bytes: (16 + Encoding::Astc4x4.chain_bytes(256)) as u32,
            },
            Variant {
                handle: 10,
                encoding: Encoding::Bc7,
                digest: 0x1003,
                bytes: (16 + Encoding::Bc7.chain_bytes(256)) as u32,
            },
        ],
    );

    // Session::shelve projects multi-variant EXCV1 cleanly under ASTC, BC7, and default caps.
    for caps in [
        Capabilities::TEXTURE_COMPRESSION_ASTC,
        Capabilities::TEXTURE_COMPRESSION_BC,
        Capabilities::default(),
    ] {
        let mut s = Session::new(1, 1);
        s.set_capabilities(caps);
        let origin = || {
            Ok(Origin::of::<Still>(
                Identity::default(),
                data::encode(&()),
                1,
                |_| {},
            ))
        };
        s.make(origin).unwrap();
        s.shelve(multi.clone(), |_, _| {}, |_, _| Ok(true))
            .expect("Session::shelve must project multi-variant EXCV1 before Arrival::begin");
    }

    // Compressed-only catalogue without RGBA8 fallback is refused with E0839 under default caps.
    let astc_only = catalogue::write(
        256,
        [0, 0],
        &[Entry {
            digest: 0x1001,
            bytes: (16 + Encoding::Astc4x4.chain_bytes(256)) as u32,
            keepers: Encoding::Astc4x4 as u32,
            ..base_entry
        }],
        &[],
    );
    let mut s = made(None).unwrap();
    let refused = String::from(s.shelve(astc_only, |_, _| {}, |_, _| Ok(true)).unwrap_err());
    assert!(refused.contains("E0839"), "expected E0839, got: {refused}");
}
