use exact_collection_api::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub head: u64,
    pub anchor: Option<Located>,
    pub low: Edge,
    pub high: Edge,
    pub rows: Run,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Consumer {
    base: u64,
    answer: Option<Answer>,
}

impl Consumer {
    pub fn base(&self) -> u64 {
        self.base
    }

    pub fn answer(&self) -> Option<&Answer> {
        self.answer.as_ref()
    }

    pub fn apply(
        &mut self,
        receipt: Receipt,
        owner: (u64, u64, u64),
        demand: &Demand,
        expected_next: u64,
    ) -> Result<(), &'static str> {
        let Receipt {
            grant: from_grant,
            lease: from_lease,
            generation: from_generation,
            base,
            next,
            head,
            collection,
            prefix,
            anchor,
            low,
            high,
            changes,
        } = receipt;
        if (from_grant, from_lease, from_generation) != owner {
            return Err("receipt is superseded");
        }
        if collection != demand.collection || prefix != demand.prefix {
            return Err("receipt selection differs");
        }
        if base != self.base {
            return Err("receipt base differs");
        }
        if next != expected_next {
            return Err("receipt revision differs");
        }
        let rows = match changes {
            Changes::Reset(rows) => rows,
            Changes::Edit(edits) => {
                let mut rows = self
                    .answer
                    .as_ref()
                    .ok_or("receipt needs a base run")?
                    .rows
                    .clone();
                for edit in edits {
                    apply_edit(&mut rows, edit)?;
                }
                rows
            }
        };
        self.answer = Some(Answer {
            head,
            anchor,
            low,
            high,
            rows,
        });
        self.base = next;
        Ok(())
    }
}

fn apply_edit(rows: &mut Run, edit: Edit) -> Result<(), &'static str> {
    match edit {
        Edit::Insert(Insert { index, row }) => {
            if index as usize > rows.len() || rows.iter().any(|r| r.at.identity == row.at.identity)
            {
                return Err("invalid insert");
            }
            rows.insert(index as usize, row);
        }
        Edit::Delete(Delete { index, identity }) => {
            at(rows, index, &identity)?;
            rows.remove(index as usize);
        }
        Edit::Move(Move {
            from,
            to,
            at: location,
        }) => {
            at(rows, from, &location.identity)?;
            if to as usize >= rows.len() {
                return Err("invalid move destination");
            }
            let mut row = rows.remove(from as usize);
            row.at = location;
            rows.insert(to as usize, row);
        }
        Edit::Update(Update { index, row }) => {
            at(rows, index, &row.at.identity)?;
            rows[index as usize] = row;
        }
    }
    Ok(())
}

fn at(rows: &Run, index: u32, identity: &Identity) -> Result<(), &'static str> {
    if rows
        .get(index as usize)
        .is_some_and(|row| &row.at.identity == identity)
    {
        Ok(())
    } else {
        Err("receipt index names a different identity")
    }
}
