use super::*;
use exact_apple_tool::calls_wire::{AppCallExchange, AppCallRequest, AppCalls};
use exact_engine_api::{Call, Reply, Verdict};
use exact_session::{CarrierChannel, CarrierStarts, Starts};
use std::collections::VecDeque;

pub(super) struct Carrier {
    channel: CarrierChannel,
    waiting: BTreeMap<Ticket, Call<CapabilityInfo>>,
    replies: VecDeque<(CapabilityInfo, Reply)>,
}

impl Carrier {
    pub fn new(starts: Starts, starts_seen: CarrierStarts) -> Self {
        Self {
            channel: CarrierChannel::with_starts(starts, starts_seen),
            waiting: BTreeMap::new(),
            replies: VecDeque::new(),
        }
    }

    pub fn retire(&mut self) {
        self.channel.retire();
        self.waiting.clear();
        self.replies.clear();
    }

    fn accept(&mut self, batch: AppCallExchange) {
        for ticket in batch.cancelled {
            self.channel.cancel(ticket);
            self.waiting.remove(&ticket);
        }
        for call in batch.released {
            self.release(call);
        }
    }

    fn release(&mut self, call: Call<CapabilityInfo>) {
        self.waiting.insert(call.capability.ticket, call.clone());
        self.replies.extend(self.channel.ask(call));
    }
}

#[derive(Default)]
pub(super) struct Exchange {
    seq: u64,
    pending: Option<AppCallRequest>,
}

#[derive(serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum CallResponse {
    Batch {
        seq: u64,
        at: Revisions,
        #[serde(rename = "appCalls")]
        batch: AppCallExchange,
    },
    Rejected {
        error: String,
        #[serde(rename = "at")]
        _at: Option<Revisions>,
    },
}

impl Ios {
    pub(super) fn adopt_calls(&mut self, pending: replay::PendingCalls) {
        if let Some(carrier) = &mut self.carrier {
            carrier.retire();
            for call in pending.into_values() {
                carrier.release(call);
            }
        }
    }

    pub(super) fn call_exchange(
        &mut self,
        request: AppCallRequest,
    ) -> Result<AppCallExchange, Box<Diagnostic>> {
        if self.stream.is_none() {
            return Err(refused("iOS host is closed; launch a new host"));
        }
        if self
            .call_cursor
            .pending
            .as_ref()
            .is_some_and(|pending| pending != &request)
        {
            return Err(refused("retry the outstanding app-call exchange first"));
        }
        let seq = self.call_cursor.seq + 1;
        let mut wire = serde_json::to_vec(&AppCalls {
            seq,
            app_calls: request.clone(),
        })
        .map_err(refused)?;
        wire.push(b'\n');
        let deliver = matches!(request, AppCallRequest::Deliver { .. });
        let inspect = matches!(request, AppCallRequest::Inspect);
        self.call_cursor.pending = Some(request);
        let answer = self.read_call(&wire, seq).or_else(|error| {
            if self.stream.is_some() {
                self.read_call(&wire, seq)
            } else {
                Err(error)
            }
        })?;
        let (received, at, batch) = match answer {
            CallResponse::Batch { seq, at, batch } => (seq, at, batch),
            CallResponse::Rejected { error, .. } => {
                self.call_cursor.pending = None;
                return Err(refused(error));
            }
        };
        if received != seq
            || batch.verdict.is_some() != deliver
            || batch.inspection.is_some() != inspect
        {
            return Err(refused(
                "invalid app-call response: it does not answer the pending exchange",
            ));
        }
        self.at = at;
        self.call_cursor.seq = seq;
        self.call_cursor.pending = None;
        Ok(batch)
    }

    fn read_call(&mut self, wire: &[u8], seq: u64) -> Result<CallResponse, Box<Diagnostic>> {
        use std::io::{self, ErrorKind};
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| refused("iOS host is closed; launch a new host"))?;
        let result = (|| {
            stream.get_mut().write_all(wire)?;
            let mut line = Vec::new();
            loop {
                exact_session_host::read_reply(stream, &mut line)?;
                if line.last() != Some(&b'\n') {
                    return Err(io::Error::new(
                        ErrorKind::UnexpectedEof,
                        "app-call response was cut off",
                    ));
                }
                let response = serde_json::from_slice(&line).map_err(|error| {
                    io::Error::new(
                        ErrorKind::InvalidData,
                        format!("invalid app-call response: {error}"),
                    )
                })?;
                if !matches!(&response, CallResponse::Batch { seq: received, .. } if *received < seq)
                {
                    return Ok(response);
                }
                line.clear();
            }
        })();
        if let Err(error) = &result {
            if listener_disconnected(error.kind())
                || matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
            {
                self.stream = None;
                let stream = UnixStream::connect(&self.socket).map_err(refused)?;
                stream
                    .set_read_timeout(Some(Duration::from_secs(15)))
                    .map_err(refused)?;
                stream
                    .set_write_timeout(Some(Duration::from_secs(15)))
                    .map_err(refused)?;
                self.stream = Some(BufReader::new(stream));
            }
        }
        result.map_err(refused)
    }

    fn settle_calls(&mut self) -> Result<(), Box<Diagnostic>> {
        self.settle_calls_until(|_| false)
    }

    #[cfg(test)]
    pub(super) fn settle_through_release(&mut self, source: &str) -> Result<(), Box<Diagnostic>> {
        let released =
            |carrier: &Carrier| carrier.waiting.values().any(|call| call.source == source);
        self.settle_calls_until(released)?;
        if self.carrier.as_ref().is_some_and(released) {
            Ok(())
        } else {
            Err(refused(format!("the carrier did not release {source}")))
        }
    }

    fn settle_calls_until(
        &mut self,
        reached: impl Fn(&Carrier) -> bool,
    ) -> Result<(), Box<Diagnostic>> {
        let Some(mut carrier) = self.carrier.take() else {
            return Ok(());
        };
        let result = self.pump_calls(&mut carrier, reached);
        self.carrier = Some(carrier);
        result
    }

    fn pump_calls(
        &mut self,
        carrier: &mut Carrier,
        reached: impl Fn(&Carrier) -> bool,
    ) -> Result<(), Box<Diagnostic>> {
        // The Mac session takes released calls after the listener answers the input.
        // Replies return in separate listener requests.
        let until = Instant::now() + Duration::from_secs(2);
        if !matches!(
            self.call_cursor.pending,
            Some(AppCallRequest::Deliver { .. })
        ) {
            carrier.accept(self.call_exchange(AppCallRequest::Take)?);
        }
        while !reached(carrier) {
            if carrier.replies.is_empty() && carrier.channel.is_pending() {
                carrier.replies.extend(
                    carrier
                        .channel
                        .receive(until.saturating_duration_since(Instant::now())),
                );
            }
            let Some((capability, reply)) = carrier.replies.front() else {
                return Ok(());
            };
            let Some(call) = carrier.waiting.get(&capability.ticket) else {
                carrier.replies.pop_front();
                continue;
            };
            let batch = self.call_exchange(AppCallRequest::Deliver {
                capability: capability.clone(),
                reply: reply.clone(),
            })?;
            let verdict = batch
                .verdict
                .ok_or_else(|| refused("the listener did not record a delivery verdict"))?;
            if matches!(verdict, Verdict::Accepted | Verdict::CommitRefused) {
                self.journal
                    .push(replay::Entry::AppCall(call.clone(), reply.clone(), verdict));
            }
            carrier.waiting.remove(&capability.ticket);
            carrier.replies.pop_front();
            carrier.accept(batch);
            if Instant::now() >= until {
                return Ok(());
            }
        }
        Ok(())
    }

    pub(super) fn record_with_calls(
        &mut self,
        record: Record,
    ) -> Result<Answered, Box<Diagnostic>> {
        if self.carrier.is_none() {
            return self.record_event(record);
        }
        let mutating = matches!(
            record,
            Record::Open(_)
                | Record::Press(_)
                | Record::Type { .. }
                | Record::Back
                | Record::Reply { .. }
                | Record::Scroll { .. }
                | Record::Clock { .. }
        );
        if !mutating {
            self.settle_calls()?;
        }
        let answer = self.record_event(record)?;
        let accepted = match &answer {
            Answered::Input { verdict, .. } => *verdict == Verdict::Accepted,
            other => other.admits_event(),
        };
        if mutating && accepted {
            self.settle_calls()?;
        }
        Ok(answer)
    }
}
