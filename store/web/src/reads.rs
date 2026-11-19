use crate::run::{DataBlock, Run};
use crate::{Rows, WebStore};
use exact_store_api::{Range, Refusal, Value};
use exact_store_files::FileLayer;
use std::ops::RangeBounds;

impl<F: FileLayer> WebStore<F> {
    pub(crate) fn get_row(&self, key: &[u8]) -> Result<Option<Value>, Refusal> {
        if let Some(value) = self.rows.map.get(key) {
            return Ok(value.clone());
        }
        let frozen = &self.frozen;
        #[cfg(test)]
        let frozen = if self.defect == crate::checks::Defect::SkipFrozen {
            None
        } else {
            Some(frozen)
        };
        #[cfg(not(test))]
        let frozen = Some(frozen);
        if let Some(value) = frozen.and_then(|rows| rows.map.get(key)) {
            return Ok(value.clone());
        }
        if let Some((run, index)) = self
            .run
            .as_ref()
            .and_then(|run| Some((run, run.block_for(key)?)))
        {
            #[cfg(test)]
            if self.defect == crate::checks::Defect::ExtraPointBlock {
                self.read_block(run, index)?;
            }
            return Ok(self.read_block(run, index)?.get(key).map(<[u8]>::to_vec));
        }
        Ok(None)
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
