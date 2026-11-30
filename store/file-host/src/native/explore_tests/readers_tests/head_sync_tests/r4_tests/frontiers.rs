use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stop {
    BeforeHead,
    BeforeSync,
    BeforeWitness,
    Returned,
    Dropped,
}
use Stop::*;

pub(super) const CLOSE_STOPS: [Stop; 4] = [BeforeHead, BeforeSync, BeforeWitness, Returned];
pub(super) const OPEN_STOPS: [Stop; 5] = [BeforeHead, BeforeSync, BeforeWitness, Returned, Dropped];

#[derive(Default)]
pub(super) struct Visits {
    pub images: usize,
    pub sampled: usize,
    pub failed: usize,
    pub sync_failed: usize,
    pub evidence: usize,
    pub unbacked: usize,
    pub first: Option<String>,
}

impl Visits {
    pub fn check(&mut self, image: &Image, floor: u8, sync_floor: u8, place: &str) {
        // Creation has no reader until its selector is present.
        if !image.contains_key("selector") {
            assert_eq!(floor, 0, "{place}");
            return;
        }
        self.images += 1;
        let reading = judge_tests::synced(image, Seed::None);
        let holds = |floor| {
            reading
                .as_ref()
                .is_ok_and(|(actual, _)| rows(floor).iter().all(|row| actual.contains(row)))
        };
        if !holds(floor) {
            self.failed += 1;
            self.first.get_or_insert_with(|| {
                format!(
                    "{place}: close floor {floor}, image {:016x}, reader {reading:?}",
                    digest(image)
                )
            });
        }
        self.sync_failed += usize::from(!holds(sync_floor));
    }

    pub fn finish(self, family: &str, started: Instant) {
        println!(
            "{family}: L-close {}/{}, L-sync {}/{}, sampled {}, evidence absent {}/{}; {:?}",
            self.failed,
            self.images,
            self.sync_failed,
            self.images,
            self.sampled,
            self.unbacked,
            self.evidence,
            started.elapsed()
        );
        assert!(self.images > 0, "{family} must visit a readable partition");
        assert_eq!(self.failed, 0, "{family}: {:?}", self.first);
        assert_eq!(self.unbacked, 0, "{family}: {:?}", self.first);
    }
}

pub(super) enum Frontiers {
    End,
    Heads,
    All,
}

pub(super) struct History {
    pub root: tempfile::TempDir,
    pub host: NativeDirectory,
    pub medium: NativeCut,
    pub inode: u64,
    store: u128,
    pub close_floor: u8,
    pub sync_floor: u8,
    pub steps: usize,
}

impl History {
    pub fn start() -> Self {
        let root = tempfile::tempdir().unwrap();
        let host = plain_host().with_draws(101);
        committed(&host, root.path(), 1);
        Self::from_tree(root, host, 1, 1)
    }

    pub fn reboot(&self, image: &Image) -> Self {
        let root = materialize(image);
        let host = plain_host().with_draws(self.host.draws.get());
        Self::from_tree(root, host, self.close_floor, self.sync_floor)
    }

    pub fn from_tree(
        root: tempfile::TempDir,
        host: NativeDirectory,
        close_floor: u8,
        sync_floor: u8,
    ) -> Self {
        let inode = fs::metadata(slots_path(&host, root.path())).unwrap().ino();
        let store = read_selector(&fs::read(root.path().join("selector")).unwrap())
            .unwrap()
            .store;
        let medium = Tree::take(root.path()).model();
        host.events.take();
        Self {
            root,
            host,
            medium,
            inode,
            store,
            close_floor,
            sync_floor,
            steps: 0,
        }
    }

    pub fn cuts(&self, visits: &mut Visits, label: &str) {
        let before = self.medium.sampled();
        self.medium.images(self.root.path(), |image| {
            visits.check(&image, self.close_floor, self.sync_floor, label);
        });
        visits.sampled += self.medium.sampled() - before;
    }

    pub fn reboot_images(&self, visits: &mut Visits, label: &str) -> BTreeSet<Image> {
        let mut images = BTreeSet::new();
        let before = self.medium.sampled();
        self.medium.images(self.root.path(), |image| {
            visits.check(&image, self.close_floor, self.sync_floor, label);
            images.insert(image);
        });
        visits.sampled += self.medium.sampled() - before;
        images
    }

    pub fn without_witness(&self, visits: &mut Visits, label: &str) -> Image {
        self.reboot_images(visits, label)
            .into_iter()
            .find(|image| {
                let (selector, files) = selected(image).unwrap();
                let store = read_selector(&selector).unwrap().store;
                read_slots(&files["0"], store).unwrap().view.class.is_some()
            })
            .expect("a cut must be able to lose the witness with H and D intact")
    }

    fn arm(&self, stop: Stop) {
        let inode = self.inode;
        let mut head = false;
        *self.host.fault.borrow_mut() = Some(Box::new(move |op| match op {
            NativeOp::Write(i, at, _) if *i == inode && *at >= HEADS * UNIT => {
                let abort = (BeforeHead == stop && !head) || (BeforeWitness == stop && head);
                head = true;
                abort.then_some(io::ErrorKind::Interrupted)
            }
            NativeOp::Sync(i) if *i == inode && head && matches!(stop, BeforeSync | Dropped) => {
                Some(io::ErrorKind::Interrupted)
            }
            _ => None,
        }));
    }

    fn changes(&mut self, stop: Stop, success: bool) -> Vec<NativeOp> {
        let armed = self.host.fault.borrow_mut().take().is_some();
        let mut ops = changes(&self.host);
        assert_eq!(
            success, armed,
            "a fault failed before the requested {stop:?}"
        );
        if !success {
            let attempted = ops.pop().unwrap();
            match stop {
                BeforeHead | BeforeWitness => assert!(
                    matches!(attempted, NativeOp::Write(i, at, _) if i == self.inode && at >= HEADS * UNIT)
                ),
                BeforeSync | Dropped => {
                    assert!(matches!(attempted, NativeOp::Sync(i) if i == self.inode));
                    if stop == Dropped {
                        self.replay(&ops, 0, &mut Visits::default(), "", Frontiers::End);
                        self.medium.lose(self.inode);
                        return Vec::new();
                    }
                }
                Returned => unreachable!(),
            }
        }
        ops
    }

    fn replay(
        &mut self,
        ops: &[NativeOp],
        promotes: u8,
        visits: &mut Visits,
        label: &str,
        frontiers: Frontiers,
    ) {
        let mut advertised = None;
        for op in ops {
            let writes_head = match op {
                NativeOp::Write(i, at, bytes) if *i == self.inode && *at >= HEADS * UNIT => {
                    advertised = Some(read_head(bytes, self.store).unwrap().synced);
                    true
                }
                _ => false,
            };
            let syncs_head =
                matches!(op, NativeOp::Sync(i) if *i == self.inode) && advertised.is_some();
            let cut = match frontiers {
                Frontiers::All => true,
                Frontiers::Heads => writes_head || syncs_head,
                Frontiers::End => false,
            };
            if cut {
                self.cuts(visits, label);
            }
            self.medium.step(op);
            self.steps += 1;
            if syncs_head && advertised.take() == Some(true) {
                self.sync_floor = self.sync_floor.max(promotes);
            }
        }
    }

    pub fn open(
        &mut self,
        stop: Stop,
        rows: u8,
        visits: &mut Visits,
        frontiers: Frontiers,
    ) -> Option<Handle> {
        self.arm(stop);
        let result = self.host.open(self.root.path(), 1);
        let ops = self.changes(stop, result.is_ok());
        let label = format!("open {stop:?} at operation {}", self.steps);
        self.replay(&ops, rows, visits, &label, frontiers);
        self.cuts(visits, &label);
        match result {
            Ok(h) => Some(h),
            Err(Refusal::HostFailure(_)) if stop != Returned => None,
            Err(e) => panic!("{label}: {e:?}"),
        }
    }

    pub fn continue_open(&mut self, rows: u8, visits: &mut Visits, frontiers: Frontiers) -> Handle {
        self.open(Returned, rows, visits, frontiers)
            .expect("open returns")
    }

    pub fn close(
        &mut self,
        h: Handle,
        stop: Stop,
        rows: u8,
        visits: &mut Visits,
        frontiers: Frontiers,
    ) {
        self.arm(stop);
        let result = self.host.close(h);
        let ops = self.changes(stop, result.is_ok());
        let label = format!("close {stop:?} at operation {}", self.steps);
        self.replay(&ops, rows, visits, &label, frontiers);
        match result {
            Ok(()) => self.close_floor = self.close_floor.max(rows),
            Err(Refusal::HostFailure(_)) if stop != Returned => (),
            Err(e) => panic!("{label}: {e:?}"),
        }
        self.cuts(visits, &label);
    }

    pub fn offer(
        &mut self,
        h: &mut Handle,
        key: u8,
        durability: Durability,
        visits: &mut Visits,
        frontiers: Frontiers,
    ) {
        h.commit(&put(key), durability).unwrap();
        let ops = changes(&self.host);
        let label = format!("offer {key} at operation {}", self.steps);
        self.replay(&ops, 0, visits, &label, frontiers);
        if durability == Durability::Strict {
            self.cuts(visits, &label);
        }
    }

    pub fn begin_close(&mut self, key: u8, stop: Stop, visits: &mut Visits, frontiers: Frontiers) {
        let mut h = self.continue_open(key - 1, visits, Frontiers::End);
        self.offer(&mut h, key, Durability::Relaxed, visits, Frontiers::End);
        self.close(h, stop, key, visits, frontiers);
    }

    pub fn evidence(&self, visits: &mut Visits, label: &str) {
        let cache = Tree::take(self.root.path()).image();
        let (selector, files) = selected(&cache).unwrap();
        let store = read_selector(&selector).unwrap().store;
        let slots = read_slots(&files["0"], store).unwrap();
        let durable = slots.heads[slots.view.durable.unwrap()].unwrap().generation;
        let before = self.medium.sampled();
        self.medium.images(self.root.path(), |image| {
            visits.check(&image, self.close_floor, self.sync_floor, label);
            let (_, files) = selected(&image).unwrap();
            visits.evidence += 1;
            let found = files["0"][HEADS * UNIT..]
                .chunks_exact(UNIT)
                .filter_map(|b| read_head(b, store))
                .any(|head| head.generation == durable);
            if !found {
                visits.unbacked += 1;
                visits.first.get_or_insert_with(|| {
                    format!(
                        "{label}: cached durable generation {durable} absent from cut {:016x}",
                        digest(&image)
                    )
                });
            }
        });
        visits.sampled += self.medium.sampled() - before;
    }
}
