use super::*;
use crate::poses::Poses;
use crate::spatial::{Box3, Planes, Spatial};

impl Store {
    pub(crate) fn spatial(&self) -> Option<&Spatial> {
        self.seams.as_ref().and_then(|s| s.spatial())
    }

    pub(crate) fn spatial_mut(&mut self) -> Option<&mut Spatial> {
        self.seams.as_mut().and_then(|s| s.spatial_mut())
    }

    pub(crate) fn filter_spans(&self, spans: &mut Vec<(u32, u32)>, planes: &Planes) {
        self.spatial().unwrap().boxes.filter(spans, planes);
    }

    pub(crate) fn invalidate_bound(&mut self, i: u32) {
        let row = self.rows[i as usize].as_ref().unwrap();
        let entry = row.entry(i);
        let (id, entries) = self.lists.get(ScopeKey(row.scope)).unwrap().bucket(&entry);
        self.seams
            .as_mut()
            .and_then(|s| s.spatial_mut())
            .unwrap()
            .boxes
            .touch(id, Some(entries[0].1));
    }

    pub(crate) fn subscribe_bound(&mut self, i: u32, added: bool) {
        let row = self.rows[i as usize].as_ref().unwrap();
        self.owner_changes.push((
            row.scope,
            row.owner.clone(),
            row.record.pose,
            PoseUse::Bound(i),
            added,
        ));
    }

    pub(crate) fn replace_bound(&mut self, id: u32, b: Box3) {
        self.spatial_mut().unwrap().bounds[id as usize] = b;
        for i in 0..self.rows.len() {
            if self.rows[i].is_some() && self.spatial().unwrap().ids[i] == id {
                self.invalidate_bound(i as u32);
                self.spatial_mut().unwrap().queue(i as u32);
            }
        }
    }

    pub(crate) fn arriving_bounds(
        &mut self,
        bounds: &[(
            crate::BoundId,
            exact_game_core::math::Vec3,
            exact_game_core::math::Vec3,
        )],
    ) {
        let table = self.spatial_mut().unwrap();
        let mut arrived = vec![false; table.bounds.len()];
        for &(id, lo, hi) in bounds {
            let at = id.index();
            table.bounds[at] = Box3 { lo, hi };
            arrived[at] = true;
        }
        for i in 0..self.rows.len() {
            if self.rows[i].is_some()
                && arrived.get(self.spatial().unwrap().ids[i] as usize) == Some(&true)
            {
                self.invalidate_bound(i as u32);
                self.spatial_mut().unwrap().queue(i as u32);
            }
        }
    }

    pub(crate) fn sync_spatial(&mut self, poses: &Poses) -> (u64, u64) {
        let current_only = self.seeded(RenderFault::CullCurrentCellOnly);
        let (mut bytes, mut writes) = (0, 0);
        let table = self.seams.as_mut().and_then(|s| s.spatial_mut()).unwrap();
        table.settled(poses.now());
        let mut changed = std::mem::take(&mut table.changed);
        self.revision = self.revision.wrapping_add(u64::from(!changed.is_empty()));
        for index in changed.drain(..) {
            table.dequeue(index);
            let Some(row) = self.rows.get_mut(index as usize).and_then(Option::as_mut) else {
                continue;
            };
            let code = table.evaluate(index, row.record.pose, poses, current_only);
            let sort = row.record.sort & !u64::from(u32::MAX) | u64::from(code);
            let list = self.lists.get_mut(ScopeKey(row.scope)).unwrap();
            if sort != row.record.sort {
                let before = row.entry(index);
                row.record.sort = sort;
                bytes += list.rekey(
                    before,
                    sort,
                    &mut self.chunks,
                    table,
                    &mut self.order,
                    false,
                );
                writes += 1;
            }
            let (id, entries) = list.bucket(&row.entry(index));
            table.boxes.touch(id, Some(entries[0].1));
        }
        table.changed = changed;
        let boxes = &mut table.boxes;
        let mut dirty = boxes.drain();
        for id in dirty.drain(..) {
            let Some(index) = boxes.clean(id) else {
                continue;
            };
            let row = self.rows[index as usize].as_ref().unwrap();
            let (actual, entries) = self
                .lists
                .get(ScopeKey(row.scope))
                .unwrap()
                .bucket(&row.entry(index));
            debug_assert_eq!(actual, id);
            boxes.refit(id, entries, |i| table.fitted[i as usize]);
        }
        boxes.reuse(dirty);
        self.revision = self.revision.wrapping_add(writes);
        (bytes, writes)
    }

    pub(crate) fn semantic(&self, instance: u32) -> (&Owner, u32) {
        let index = u32::from_le_bytes(self.order.get(instance).try_into().unwrap());
        let row = self.rows[index as usize].as_ref().unwrap();
        (&row.owner, row.part)
    }
}

impl Row {
    fn entry(&self, index: u32) -> crate::order::Entry {
        crate::order::Entry(
            (self.record.sort, self.owner.clone(), self.part as u16),
            index,
        )
    }
}

#[cfg(all(test, debug_assertions))]
#[path = "../../tests/unit/cull_work.rs"]
mod work_tests;
