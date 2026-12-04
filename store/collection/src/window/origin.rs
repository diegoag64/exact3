use crate::{
    origin::{check_primary, store_reason, visit_primaries, Origin},
    storage::{family_key, order_prefix, primary_from_position, read_primary, PrimaryRecord},
    Engine,
};
use exact_collection_api::{
    origin::{OriginPort, OriginRefusal, OriginWindow},
    Collection, Cut, Located, Presented, Run,
};
use exact_store_api::{Bound, Range, Store};

pub(crate) type ReadProjected = fn(
    &dyn Store,
    &Collection<'_>,
    u64,
    bool,
    &[Vec<u8>],
    &mut dyn FnMut(PrimaryRecord) -> Result<(), OriginRefusal>,
) -> Result<(), OriginRefusal>;

impl<S: Store> Engine<'_, S> {
    pub(crate) fn read_origin(
        &self,
        from: &Cut,
        reverse: bool,
        limit: usize,
    ) -> Result<OriginWindow, OriginRefusal> {
        let origin = self.selected_origin()?;
        let head = OriginPort::head(self)?;
        let rows = origin.checked(read_run(
            &self.store,
            origin,
            head.seq,
            from,
            reverse,
            limit,
        ))?;
        Ok(OriginWindow { head, rows })
    }
}

fn read_run(
    store: &impl Store,
    origin: &Origin<'_>,
    seq: u64,
    from: &Cut,
    reverse: bool,
    limit: usize,
) -> Result<Run, OriginRefusal> {
    use OriginRefusal::Damaged;
    let collection = origin.collection;
    let cut = collection
        .cut_key(&[], from)
        .map_err(OriginRefusal::InvalidWindow)?;
    let family = order_prefix(collection.id, &[], 0);
    let at = [family.as_slice(), &cut].concat();
    let (lo, hi) = if reverse {
        ([family.as_slice(), &[0]].concat(), at)
    } else {
        (at, [family.as_slice(), &[2]].concat())
    };
    let mut positions = Vec::new();
    let mut bad_locator = false;
    store
        .range(
            Range {
                lo: Bound::Included(&lo),
                hi: Bound::Excluded(&hi),
                limit,
                reverse,
            },
            &mut |key, value| {
                if !value.is_empty() {
                    bad_locator = true;
                    return false;
                }
                positions.push(key[family.len()..].to_vec());
                true
            },
        )
        .map_err(store_reason)?;
    if bad_locator {
        return Err(Damaged);
    }

    let mut rows = Vec::new();
    let mut positions_in_run = positions.iter();
    let mut append = |row: PrimaryRecord| {
        let position = collection
            .position_key(&row.position)
            .map_err(|_| Damaged)?;
        if positions_in_run.next() != Some(&position) {
            return Err(Damaged);
        }
        rows.push(Presented {
            at: Located {
                identity: row.identity,
                position: row.position,
            },
            row: row.body,
        });
        Ok(())
    };
    if let Some(links) = origin.links {
        let short = positions.len() < limit;
        let complete = short && matches!((from, reverse), (Cut::Low, false) | (Cut::High, true));
        (links.read)(store, collection, seq, complete, &positions, &mut append)?;
    } else {
        visit_primaries(store, collection, seq, from, reverse, limit, append)?;
    }
    if positions_in_run.next().is_some() {
        return Err(Damaged);
    }
    if reverse {
        rows.reverse();
    }
    Ok(rows)
}

#[inline(never)]
pub(crate) fn visit_projected(
    store: &dyn Store,
    collection: &Collection<'_>,
    seq: u64,
    complete: bool,
    positions: &[Vec<u8>],
    append: &mut dyn FnMut(PrimaryRecord) -> Result<(), OriginRefusal>,
) -> Result<(), OriginRefusal> {
    use OriginRefusal::Damaged;
    if complete {
        let mut primaries = 0;
        let range = Range {
            lo: Bound::Included(&family_key(collection.id, 1, false)),
            hi: Bound::Excluded(&family_key(collection.id, 2, false)),
            limit: positions.len() + 1,
            reverse: false,
        };
        store
            .range(range, &mut |_, _| {
                primaries += 1;
                true
            })
            .map_err(store_reason)?;
        if primaries != positions.len() {
            return Err(Damaged);
        }
    }
    if positions.is_empty() {
        return Ok(());
    }
    let keys = positions
        .iter()
        .map(|position| primary_from_position(collection, position))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Damaged)?;
    let borrowed: Vec<_> = keys.iter().map(Vec::as_slice).collect();
    let values = store.get_many(&borrowed).map_err(store_reason)?;
    if values.len() != keys.len() {
        return Err(Damaged);
    }
    for (key, value) in keys.iter().zip(values) {
        let row = read_primary(collection, key, value)
            .map_err(|_| Damaged)?
            .ok_or(Damaged)?;
        check_primary(&row, seq)?;
        append(row)?;
    }
    Ok(())
}
