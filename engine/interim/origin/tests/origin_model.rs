//! The queue and the fold against an independent presentation model (LLP 1172.026.006 §10
//! row 2): generated sequences of adds, puts and removes, replies held, delivered and
//! refused, and windows read at the settled head or at the posted edit's successor. After
//! every step the presented window equals the model's, and the settled head and the posted
//! edit's stamp follow the model's.
mod support;
use exact_collection_door::Write;
use exact_collection_door::*;
use exact_engine_api::*;
use exact_engine_origin::CollectionCapability;
use exact_runner::runner::Draws;
use std::collections::BTreeMap;
use support::*;

type Held = CollectionWork<CollectionCapability>;

/// A small generator, so the sequence is the same on every run.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn draw(&mut self) -> [u8; 16] {
        let mut bytes = [0u8; 16];
        for b in &mut bytes {
            *b = self.next() as u8;
        }
        bytes
    }
}

#[derive(Clone)]
enum P {
    Add(String, String),
    Put(String, String),
    Remove(String),
}

struct E {
    points: Vec<P>,
    posted: Option<u64>,
    committed: bool,
    covered: bool,
}

/// The model: the port's rows and head, the committed window and head the session holds,
/// and the admitted edits.
#[derive(Default)]
struct M {
    port: BTreeMap<String, String>,
    port_seq: u64,
    base: BTreeMap<String, String>,
    settled: u64,
    edits: Vec<E>,
}

impl M {
    fn presented(&self) -> Vec<(String, String)> {
        let mut rows = self.base.clone();
        for edit in self.edits.iter().filter(|e| !e.covered) {
            for point in &edit.points {
                match point {
                    P::Add(k, t) if !rows.contains_key(k) => {
                        rows.insert(k.clone(), t.clone());
                    }
                    P::Put(k, t) if rows.contains_key(k) => {
                        rows.insert(k.clone(), t.clone());
                    }
                    P::Remove(k) => {
                        rows.remove(k);
                    }
                    _ => {}
                }
            }
        }
        rows.into_iter().collect()
    }

    fn waiting(&self) -> usize {
        self.edits.iter().filter(|e| !e.committed).count()
    }

    fn posted_at(&self) -> Option<usize> {
        (self.edits.iter()).position(|e| e.posted.is_some() && !e.committed)
    }

    /// The oldest unposted edit is posted when none waits for its outcome: its stamp.
    fn post_next(&mut self) -> Option<u64> {
        if self.posted_at().is_some() {
            return None;
        }
        let settled = self.settled;
        let next = self.edits.iter_mut().find(|e| e.posted.is_none())?;
        next.posted = Some(settled);
        Some(settled)
    }

    /// The port's answer to an edit's writes: whole, or refused at a present key's add.
    fn perform(&mut self, writes: &[Write]) -> bool {
        let mut rows = self.port.clone();
        for write in writes {
            match write {
                Write::Add(row) => {
                    let (k, t) = text(row);
                    if rows.contains_key(&k) {
                        return false;
                    }
                    rows.insert(k, t);
                }
                Write::Put(row) => {
                    let (k, t) = text(row);
                    rows.insert(k, t);
                }
                Write::Remove(key) => {
                    let exact_collection_api::Value::Text(k) = &key[0] else {
                        panic!("a text key")
                    };
                    rows.remove(k);
                }
            }
        }
        self.port = rows;
        self.port_seq += 1;
        true
    }
}

fn text(row: &exact_collection_api::Row) -> (String, String) {
    let s = |i: usize| match &row.fields[i] {
        exact_collection_api::Value::Text(s) => s.clone(),
        other => panic!("{other:?}"),
    };
    (s(0), s(1))
}

/// One generated session of `steps` steps; how many steps of each kind the session
/// accepted: adds, puts, removes, replies held, replies delivered, refusals, windows and
/// windows at the posted edit's successor.
fn session(seed: u64, steps: usize) -> [usize; 8] {
    let mut draws = Lcg(seed ^ 0x9e37_79b9);
    let mut keys = Lcg(seed ^ 0x9e37_79b9);
    let draws = Draws::Live(Box::new(move || draws.draw()));
    let mut world = World::with_rows(&notes(false), draws, 6);
    world.open();
    world.serve();
    let mut model = M::default();
    for (k, t) in world.window() {
        model.port.insert(k.clone(), t.clone());
        model.base.insert(k, t);
    }
    model.port_seq = world.engine.head().unwrap().seq;
    model.settled = model.port_seq;
    let mut rng = Lcg(seed);
    let mut edit: Option<Held> = None;
    let mut held_reply: Option<CollectionReply> = None;
    let mut read: Option<Held> = None;
    let mut kinds = [0usize; 8];
    for step in 0..steps {
        let title = format!("t{step}");
        let presented = model.presented();
        let choice = rng.below(7);
        let mut point = None;
        match choice {
            0 | 1 => {
                world.type_draft(&title);
                let busy = model.waiting() == 8;
                assert_eq!(world.press("add"), Verdict::Accepted);
                if !busy {
                    point = Some(P::Add(key(&keys.draw()), title.clone()));
                } else {
                    keys.draw();
                }
            }
            2 | 3 if !presented.is_empty() && model.waiting() < 8 => {
                // The list mounts the rows its viewport shows: eight at this pitch.
                let (k, t) = &presented[rng.below(presented.len().min(6))];
                if choice == 2 {
                    world.type_draft(&title);
                    assert_eq!(world.press(&format!("save-{t}")), Verdict::Accepted);
                    point = Some(P::Put(k.clone(), title.clone()));
                } else {
                    assert_eq!(world.press(&format!("remove-{t}")), Verdict::Accepted);
                    point = Some(P::Remove(k.clone()));
                }
            }
            4 if edit.is_some() && held_reply.is_none() => {
                // The port commits the posted edit; its reply is held.
                let work = edit.as_ref().unwrap();
                let CollectionOp::Edit(e) = &work.op else {
                    unreachable!()
                };
                assert!(model.perform(&e.writes), "no generated add repeats a key");
                held_reply = Some(world.perform(&work.op));
            }
            5 if edit.is_some() => {
                let work = edit.take().unwrap();
                let at = model.posted_at().expect("the model posted it");
                let verdict = match held_reply.take() {
                    Some(reply) => world.engine.deliver_collection(&work.capability, reply),
                    None if rng.below(2) == 0 => {
                        let CollectionOp::Edit(e) = &work.op else {
                            unreachable!()
                        };
                        assert!(model.perform(&e.writes));
                        let reply = world.perform(&work.op);
                        world.engine.deliver_collection(&work.capability, reply)
                    }
                    None => {
                        let CollectionOp::Edit(e) = &work.op else {
                            unreachable!()
                        };
                        let refused = EditReply::Refused {
                            op: e.op,
                            why: OriginRefusal::Damaged,
                        };
                        let verdict = world.engine.deliver_collection(
                            &work.capability,
                            CollectionReply::Edited(EditDelivery::Answer(refused)),
                        );
                        model.edits.remove(at);
                        model.post_next();
                        world.present();
                        assert_eq!(verdict, Verdict::Accepted);
                        kinds[5] += 1;
                        read = check(&mut world, &model, &mut edit, read, step);
                        continue;
                    }
                };
                world.present();
                assert_eq!(verdict, Verdict::Accepted, "step {step}");
                model.settled += 1;
                let e = &mut model.edits[at];
                e.committed = true;
                if e.covered {
                    model.edits.remove(at);
                }
                model.post_next();
            }
            6 if read.is_some() => {
                kinds[7] += usize::from(held_reply.is_some());
                let work = read.take().unwrap();
                let reply = world.perform(&work.op);
                let verdict = world.engine.deliver_collection(&work.capability, reply);
                world.present();
                assert_eq!(verdict, Verdict::Accepted, "step {step}");
                model.base = model.port.clone();
                let head = model.port_seq;
                for e in &mut model.edits {
                    e.covered |= e.posted.is_some_and(|stamped| head > stamped);
                }
                model.edits.retain(|e| !(e.covered && e.committed));
            }
            _ => continue,
        }
        if let Some(point) = point {
            model.edits.push(E {
                points: vec![point],
                posted: None,
                committed: false,
                covered: false,
            });
            model.post_next();
        }
        kinds[match choice {
            0 | 1 => 0,
            2 => 1,
            3 => 2,
            4 => 3,
            5 => 4,
            _ => 6,
        }] += 1;
        read = check(&mut world, &model, &mut edit, read, step);
    }
    kinds
}

/// Take released work against the model and compare the presented window and head.
fn check(
    world: &mut World,
    model: &M,
    edit: &mut Option<Held>,
    mut read: Option<Held>,
    step: usize,
) -> Option<Held> {
    world.take();
    for work in world.held.drain(..) {
        match &work.op {
            CollectionOp::Edit(e) => {
                assert!(edit.is_none(), "step {step}: one posted edit");
                let at = model.posted_at().expect("the model posts it");
                assert_eq!(
                    Some(e.expected_head.seq),
                    model.edits[at].posted,
                    "step {step}: stamped at posting"
                );
                *edit = Some(work);
            }
            CollectionOp::Read { .. } => read = Some(work),
            CollectionOp::Open { .. } => panic!("no open"),
        }
    }
    assert_eq!(world.window(), model.presented(), "step {step}");
    assert_eq!(
        world.engine.head().unwrap().seq,
        model.settled,
        "step {step}"
    );
    read
}

#[test]
fn generated_sessions_present_what_the_independent_model_presents() {
    let mut kinds = [0usize; 8];
    for seed in 1..=8 {
        for (total, n) in kinds.iter_mut().zip(session(seed, 120)) {
            *total += n;
        }
    }
    let accepted: usize = kinds[..7].iter().sum();
    println!("accepted {accepted} of 960 generated steps, by kind {kinds:?}");
    assert!(accepted >= 600, "the generator fed {accepted} steps");
    assert!(
        kinds.iter().all(|&n| n >= 10),
        "every kind of step at least ten times: {kinds:?}"
    );
}
