//! Durable head selection and publication (LLP 1172.026.004.002.003 §3).
use super::*;

pub(super) struct Resolution {
    pub newest: usize,
    pub oldest: usize,
    pub layout: Layout,
}

impl Volume {
    /// Vacant slots precede written ones. The anchor and durable head stay in place.
    fn spare_head(&self, durable: Option<usize>, keep: Option<usize>) -> usize {
        (0..self.heads.len())
            .filter(|&i| Some(i) != self.first_head && Some(i) != durable && Some(i) != keep)
            .min_by_key(|&i| self.heads[i].map(|h| h.generation))
            .expect("four head slots leave a spare")
    }

    pub(super) fn head_slot(&self) -> usize {
        let durable = self.durable_head.filter(|_| !self.seeded("HeadOverSynced"));
        self.spare_head(durable, None)
    }

    fn head_for_root(&self) -> io::Result<Slot> {
        Ok(Slot {
            root: self.root.generation,
            ends: self.ends()?,
            ..self.root
        })
    }

    pub(super) fn write_head(&mut self, slot: usize) -> io::Result<()> {
        self.put_head(slot, self.head_for_root()?, false, None)
    }

    pub(super) fn sync_head(&mut self, slot: usize) -> io::Result<()> {
        self.sync_and_witness(slot, self.head_for_root()?, None)
    }

    pub(super) fn resolve_heads(&mut self) -> io::Result<()> {
        let Some(class) = self.head_resolution.take() else {
            return Ok(());
        };
        if self.seeded("RestsOnFirstHead") {
            return Ok(());
        }
        let scratch = if class.newest == class.oldest {
            self.spare_head(self.durable_head, Some(class.oldest))
        } else {
            class.newest
        };
        let newest = self.heads[class.newest].expect("the decoder found a class");
        self.sync_and_witness(scratch, newest, Some(&class.layout))
    }

    fn sync_and_witness(
        &mut self,
        slot: usize,
        head: Slot,
        layout: Option<&Layout>,
    ) -> io::Result<()> {
        if self.head_generation >= u64::MAX - 2 {
            return Err(io::ErrorKind::StorageFull.into());
        }
        self.put_head(slot, head, true, layout)?;
        self.names.barrier(&self.slots)?;
        let former = self.durable_head.replace(slot);
        let witness = match former {
            Some(i) if Some(i) != self.first_head => i,
            _ => self.spare_head(Some(slot), None),
        };
        self.put_head(witness, head, false, layout)
    }

    fn put_head(
        &mut self,
        slot: usize,
        mut head: Slot,
        flagged: bool,
        layout: Option<&Layout>,
    ) -> io::Result<()> {
        let generation = self
            .head_generation
            .checked_add(1)
            .filter(|&n| n != u64::MAX)
            .ok_or(io::ErrorKind::StorageFull)?;
        head.generation = generation;
        head.synced = flagged;
        head.durable = self
            .durable_head
            .map_or(0, |i| self.heads[i].unwrap().generation);
        let bytes = layout_slot_bytes(head, true, layout.unwrap_or(&self.layout));
        self.names.arm();
        self.names
            .put(&self.slots, ((HEADS + slot) * UNIT) as u64, &bytes)?;
        (self.head_generation, self.heads[slot]) = (generation, Some(head));
        Ok(())
    }
}
