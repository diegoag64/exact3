use crate::run::{DataBlock, Run};
use crate::{Rows, WebStore};
use exact_store_api::{validate_key, Range, Refusal, Value};
use exact_store_files::FileLayer;
use std::ops::RangeBounds;

impl<F: FileLayer> WebStore<F> {
    fn memory_row(&self, key: &[u8]) -> Option<&Option<Value>> {
        if let Some(value) = self.rows.map.get(key) {
            return Some(value);
        }
        #[cfg(test)]
        if self.defect == crate::checks::Defect::SkipFrozen {
            return None;
        }
        self.frozen.map.get(key)
    }

    pub(crate) fn get_row(&self, key: &[u8]) -> Result<Option<Value>, Refusal> {
        if let Some(value) = self.memory_row(key) {
            return Ok(value.clone());
        }
        if let Some((run, index)) = self
            .run
            .as_ref()
            .and_then(|run| Some((run, run.point_block(key)?)))
        {
            #[cfg(test)]
            if self.defect == crate::checks::Defect::ExtraPointBlock {
                self.read_block(run, index)?;
            }
            let mut files = self.files.try_borrow_mut().map_err(|_| Refusal::Busy)?;
            let mut answer = [None];
            run.read_points(
                &mut *files,
                &[(index, key, 0)],
                &mut answer,
                #[cfg(test)]
                self.defect,
            )?;
            let [answer] = answer;
            return Ok(answer);
        }
        Ok(None)
    }

    pub(crate) fn get_rows(&self, keys: &[&[u8]]) -> Result<Vec<Option<Value>>, Refusal> {
        #[cfg(test)]
        if self.defect == crate::checks::Defect::PerKeyBlock {
            return keys.iter().map(|key| self.get_row(key)).collect();
        }
        for key in keys {
            validate_key(key)?;
        }
        let mut answers = vec![None; keys.len()];
        let run = self.run.as_ref();
        let mut requests = Vec::with_capacity(run.map_or(0, |_| keys.len()));
        for (position, &key) in keys.iter().enumerate() {
            if let Some(value) = self.memory_row(key) {
                answers[position] = value.clone();
            } else if let Some(block) = run.and_then(|run| run.point_block(key)) {
                requests.push((block, key, position));
            }
        }
        if let Some(run) = run.filter(|_| !requests.is_empty()) {
            sort(&mut requests);
            let mut files = self.files.try_borrow_mut().map_err(|_| Refusal::Busy)?;
            for group in requests.chunk_by(|left, right| left.0 == right.0) {
                run.read_points(
                    &mut *files,
                    group,
                    &mut answers,
                    #[cfg(test)]
                    self.defect,
                )?;
            }
        }
        Ok(answers)
    }

    fn read_block(&self, run: &Run, index: usize) -> Result<DataBlock, Refusal> {
        let mut files = self.files.try_borrow_mut().map_err(|_| Refusal::Busy)?;
        run.read_block(
            &mut *files,
            index,
            #[cfg(test)]
            self.defect,
        )
    }

    pub(crate) fn scan(
        &self,
        mut range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), Refusal> {
        if !range.has_entries()? {
            return Ok(());
        }
        #[cfg(test)]
        if self.defect == crate::checks::Defect::ForwardOnly {
            range.reverse = false;
        }
        let mut live = edits(&self.rows, range).peekable();
        let mut frozen = edits(&self.frozen, range).peekable();
        let mut disk = self.run.as_ref().map(|run| (run, run.cursor(range)));
        let bounds = (range.lo, range.hi);
        while range.limit > 0 {
            if let Some((run, cursor)) = &mut disk {
                loop {
                    cursor.load(run, |index| {
                        #[cfg(test)]
                        if self.defect == crate::checks::Defect::ExtraRangeBlock {
                            self.read_block(run, index)?;
                        }
                        self.read_block(run, index)
                    })?;
                    if !cursor
                        .entry()
                        .is_some_and(|(key, _)| !bounds.contains(&key))
                    {
                        break;
                    }
                    cursor.advance();
                }
            }
            let entries = [
                live.peek().copied(),
                frozen.peek().copied(),
                disk.as_ref()
                    .and_then(|(_, cursor)| cursor.entry())
                    .map(|(key, value)| (key, Some(value))),
            ];
            let keys = entries.map(|entry| entry.map(|(key, _)| key));
            let key = if range.reverse {
                keys.into_iter().flatten().max()
            } else {
                keys.into_iter().flatten().min()
            };
            let Some(key) = key else { break };
            let [live_matches, frozen_matches, disk_matches] = keys.map(|found| found == Some(key));
            // Sources are in precedence order, including a winning delete.
            if let Some((_, Some(value))) = entries
                .into_iter()
                .flatten()
                .find(|(found, _)| *found == key)
            {
                if !visit(key, value) {
                    break;
                }
                range.limit -= 1;
            }
            if live_matches {
                live.next();
            }
            if frozen_matches {
                frozen.next();
            }
            if disk_matches {
                if let Some((_, cursor)) = &mut disk {
                    cursor.advance();
                }
            }
        }
        Ok(())
    }
}

type Entry<'a> = (&'a [u8], Option<&'a [u8]>);

// Orders a batch's requests by block, key and position in place, in at most
// 3 n log2(n) comparisons. The library's sort costs the shipped module 1.5 KB
// after compression for this one use.
pub(crate) fn sort<T: Ord + Copy>(heap: &mut [T]) {
    let sift = |heap: &mut [T], mut at: usize| loop {
        let child = 2 * at + 1;
        let greater = (child..heap.len().min(child + 2)).max_by_key(|&index| heap[index]);
        let Some(greater) = greater.filter(|&greater| heap[greater] > heap[at]) else {
            break;
        };
        heap.swap(at, greater);
        at = greater;
    };
    for at in (0..heap.len() / 2).rev() {
        sift(heap, at);
    }
    for end in (1..heap.len()).rev() {
        heap.swap(0, end);
        sift(&mut heap[..end], 0);
    }
}

fn edits<'a>(rows: &'a Rows, range: Range<'a>) -> impl Iterator<Item = Entry<'a>> {
    let mut iter = rows.map.range::<[u8], _>((range.lo, range.hi));
    std::iter::from_fn(move || {
        let entry = if range.reverse {
            iter.next_back()
        } else {
            iter.next()
        };
        entry.map(|(key, value)| (key.as_slice(), value.as_deref()))
    })
}
