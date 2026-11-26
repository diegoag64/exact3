use crate::schema::SCHEMA;
use exact_collection::Engine;
use exact_collection_api::{decode, encode, Demand, Receipt, Refusal, Wire};
use exact_store_api::Store;

pub(crate) const OPEN_VIEW: u8 = 7;
pub(crate) const MOVE_VIEW: u8 = 8;
pub(crate) const CLOSE_VIEW: u8 = 9;
pub(crate) const RETURN_CREDIT: u8 = 10;

pub(crate) type Answer = Result<Option<Vec<u8>>, &'static str>;

#[derive(Default)]
pub(crate) struct ViewPort {
    lease: Option<u64>,
}

impl ViewPort {
    pub(crate) fn read(
        &mut self,
        engine: &mut Engine<'_, impl Store>,
        grant: u64,
        op: u8,
        mut bytes: &[u8],
    ) -> Answer {
        let demand = |bytes| decode::<Demand>(&SCHEMA, bytes).map_err(|_| "supply a window demand");
        if op == OPEN_VIEW {
            let opened = engine.open_for(grant, demand(bytes)?);
            if let Ok(receipt) = &opened {
                self.lease = Some(receipt.lease);
            }
            return packet(opened.map(Some));
        }

        let lease = u64::read(&mut bytes).map_err(|_| "supply a view lease")?;
        match op {
            MOVE_VIEW => packet(engine.move_to(lease, demand(bytes)?)),
            CLOSE_VIEW if bytes.is_empty() => {
                engine.close(lease).map_err(|error| error.remedy())?;
                self.lease = None;
                Ok(None)
            }
            RETURN_CREDIT => {
                let base = u64::read(&mut bytes).map_err(|_| "supply the presented revision")?;
                if !bytes.is_empty() {
                    return Err("remove trailing frame credit bytes");
                }
                packet(engine.return_credit(lease, base))
            }
            _ => Err("supply a view request"),
        }
    }

    pub(crate) fn take(&self, engine: &mut Engine<'_, impl Store>) -> Answer {
        let Some(lease) = self.lease else {
            return Ok(None);
        };
        packet(engine.take_receipt(lease))
    }
}

fn packet(outcome: Result<Option<Receipt>, Refusal>) -> Answer {
    match outcome {
        Ok(Some(receipt)) => encode(&SCHEMA, &receipt)
            .map(Some)
            .map_err(|_| "encode the view receipt"),
        Ok(None) => Ok(None),
        Err(error @ Refusal::OversizeDemand(_)) => encode(&SCHEMA, &error)
            .map(Some)
            .map_err(|_| "encode the view size refusal"),
        Err(error) => Err(error.remedy()),
    }
}
