//! Host-side correlation. The executor's drawable callback supplies the submission and wall-independent presented time.
use super::{HostTime, SubmissionId};
use std::collections::VecDeque;

struct Picture {
    id: SubmissionId,
    generation: u32,
    stamps: Vec<HostTime>,
    // Earliest presentation between this pending picture and the next pending one.
    next_shown: Option<HostTime>,
}
#[derive(Default)]
pub struct Stamps {
    pub accepted: VecDeque<HostTime>,
    waiting: Vec<HostTime>,
    hold_later_replies: bool,
    pictures: VecDeque<Picture>,
}
impl Stamps {
    pub fn admitted(&mut self, n: usize) {
        self.waiting.extend(self.accepted.drain(..n));
    }
    pub fn picture(&mut self, id: SubmissionId, generation: u32) {
        self.pictures.push_back(Picture {
            id,
            generation,
            stamps: std::mem::take(&mut self.waiting),
            next_shown: None,
        });
    }
    pub fn reply(
        &mut self,
        id: SubmissionId,
        shown: Option<HostTime>,
        carry: bool,
        out: &mut Vec<(HostTime, HostTime)>,
    ) -> bool {
        let Some(i) = self.pictures.iter().position(|pic| pic.id == id) else {
            return false;
        };
        if self.hold_later_replies && i > 0 {
            return false;
        }
        let mut picture = self.pictures.remove(i).unwrap();
        if !carry {
            picture.stamps.clear();
        }
        if let Some(time) = shown.or(picture.next_shown) {
            if let Some(prev) = i.checked_sub(1).and_then(|j| self.pictures.get_mut(j)) {
                prev.next_shown.get_or_insert(time);
            }
            out.extend(picture.stamps.into_iter().map(|s| (s, time)));
        } else {
            let next = self
                .pictures
                .get_mut(i)
                .map_or(&mut self.waiting, |p| &mut p.stamps);
            picture.stamps.append(next);
            *next = picture.stamps;
        }
        true
    }
    pub fn lost(&mut self, generation: u32, out: &mut Vec<(HostTime, HostTime)>) {
        while let Some(pic) = self.pictures.iter().find(|p| p.generation == generation) {
            self.reply(pic.id, None, true, out);
        }
    }
    pub fn is_empty(&self) -> bool {
        self.accepted.is_empty() && self.waiting.is_empty() && self.pictures.is_empty()
    }
    pub fn retire(&mut self) {
        self.accepted.clear();
        self.waiting.clear();
        self.pictures.clear();
    }
}

#[cfg(debug_assertions)]
fn late_reply_bound(hold_later_replies: bool) {
    for n in [8, 64] {
        let mut s = Stamps {
            hold_later_replies,
            ..Stamps::default()
        };
        let mut received = Vec::new();
        for id in 1..=n {
            s.accepted.push_back(HostTime(id));
            s.admitted(1);
            s.picture(SubmissionId(id), 7);
            if id > 1 {
                s.reply(
                    SubmissionId(id),
                    Some(HostTime(id * 10)),
                    true,
                    &mut received,
                );
            }
            assert_eq!(s.pictures.len(), 1, "retain only in-flight pictures");
        }
        s.lost(7, &mut received);
        s.reply(SubmissionId(1), Some(HostTime(999)), true, &mut received);
        assert_eq!(received.len(), n as usize);
        assert!(received.contains(&(HostTime(1), HostTime(20))));
    }
}

#[test]
fn every_reply_order_pairs_with_the_first_shown_successor() {
    // Four overlapping submissions, every skip mask and every callback order.
    for bits in 0..16 {
        for a in 0..4 {
            for b in (0..4).filter(|i| *i != a) {
                for c in (0..4).filter(|i| *i != a && *i != b) {
                    let d = 6 - a - b - c;
                    let mut s = Stamps::default();
                    let mut received = Vec::new();
                    for id in 0..4 {
                        s.accepted.push_back(HostTime(id));
                        s.admitted(1);
                        s.picture(SubmissionId(id), 7);
                    }
                    for id in [a, b, c, d] {
                        let shown = (bits & (1 << id) != 0).then_some(HostTime(10 + id));
                        assert!(s.reply(SubmissionId(id), shown, true, &mut received));
                        assert!(!s.reply(SubmissionId(id), shown, true, &mut received));
                    }
                    s.picture(SubmissionId(4), 8);
                    s.reply(SubmissionId(4), Some(HostTime(14)), true, &mut received);
                    let expected: Vec<_> = (0..4)
                        .map(|id| {
                            let next = (id..4).find(|i| bits & (1 << i) != 0).unwrap_or(4);
                            (HostTime(id), HostTime(10 + next))
                        })
                        .collect();
                    received.sort_by_key(|p| p.0);
                    assert_eq!(received, expected);
                }
            }
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn one_late_reply_retains_only_the_picture_still_in_flight() {
    late_reply_bound(false);
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "retain only in-flight pictures")]
fn seeded_ledger_keeps_answered_pictures() {
    late_reply_bound(true);
}
