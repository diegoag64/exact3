use crate::{place, Failed, HostTime, Refusal};
use std::num::NonZeroU32;

/// Ordinary input places shared by device, focus and posts.
pub const MAX_INPUTS: usize = 64;
/// One additional place holds a focus loss when all ordinary places are occupied.
pub const MAX_INPUTS_WITH_LOSS: usize = MAX_INPUTS + 1;
/// Aggregate queued UTF-8 post bytes, including every origin mark.
pub const MAX_POST_BYTES: usize = 65_536;

/// Device samples and verbatim posts carry their causing event's stamp. Focus loss
/// releases earlier holds and ignores later physical input until gain. Posts still run.
#[derive(Debug)]
pub enum Input<'a, E> {
    Device { at: HostTime, event: E },
    Post { at: HostTime, text: &'a str },
    Focus { at: HostTime, focused: bool },
}

/// Owned input for one tick. Record the post with its mark before reading its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message<E> {
    Device { event: E, released: bool },
    Post(Box<str>),
    Focus(bool),
}

/// One-based tick offset. A stamp at or before the first interval's left edge is clamped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub offset: u8,
    pub clamped: bool,
}

/// Number removed from the host's FIFO of accepted stamps, and its late subset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub admitted: usize,
    pub clamped: usize,
}

/// Occupied input slots and aggregate post bytes, including saved input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Occupancy {
    pub entries: usize,
    pub post_bytes: usize,
}

/// Inputs awaiting a tick. Check both bounds before copying text or accepting a stamp.
pub struct InputQueue<E> {
    waiting: Vec<(HostTime, Message<E>)>,
    bytes: usize,
    carried: usize,
    failed: bool,
    #[cfg(all(test, debug_assertions))]
    pub(super) fault: crate::mutations::QueueFault,
}

impl<E> Default for InputQueue<E> {
    fn default() -> Self {
        Self {
            waiting: Vec::new(),
            bytes: 0,
            carried: 0,
            failed: false,
            #[cfg(all(test, debug_assertions))]
            fault: Default::default(),
        }
    }
}

impl<E> InputQueue<E> {
    /// The capacity in use when a host mounts or receives a frame answer.
    pub fn occupancy(&self) -> Occupancy {
        Occupancy {
            entries: self.waiting.len(),
            post_bytes: self.bytes,
        }
    }

    /// Whether there is no input waiting to wake a resting world.
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Mark physical samples released, retaining their tape entries and acknowledgements.
    pub fn release_devices(&mut self, physical: impl Fn(&E) -> bool) {
        for (_, message) in &mut self.waiting {
            if let Message::Device { event, released } = message {
                *released |= physical(event);
            }
        }
    }

    /// Save waiting posts and focus in delivery order. At a new mount they precede live input
    /// on its first tick and consume capacity, but owe no stamps to its new host.
    pub fn snapshot(&mut self) -> Result<Vec<u8>, Refusal> {
        self.live()?;
        self.waiting[self.carried..].sort_by_key(|(at, _)| *at);
        // The high bit distinguishes these entries from the original post-only format.
        let mut out = vec![0x80];
        for (_, message) in &self.waiting {
            let length = match message {
                Message::Post(text) => text.len() as u32,
                Message::Focus(focused) => u32::MAX - u32::from(*focused),
                Message::Device { .. } => continue,
            };
            out[0] += 1;
            out.extend(length.to_le_bytes());
            if let Message::Post(text) = message {
                out.extend(text.as_bytes());
            }
        }
        Ok(out)
    }

    /// Restore only complete, bounded UTF-8 snapshots. Set an unreadable envelope aside.
    pub fn restore(bytes: &[u8]) -> Result<Self, Refusal> {
        let invalid = || Refusal("invalid pending input; set the envelope aside".into());
        let (&header, mut rest) = bytes.split_first().ok_or_else(invalid)?;
        let count = usize::from(header & 0x7f);
        if count > MAX_INPUTS_WITH_LOSS || rest.len() > 4 * count + MAX_POST_BYTES {
            return Err(invalid());
        }
        let mut queue = Self::default();
        let at = HostTime(0);
        let mut has_loss = false;
        for _ in 0..count {
            let (len, after) = rest.split_first_chunk::<4>().ok_or_else(invalid)?;
            let length = u32::from_le_bytes(*len);
            rest = after;
            let input = if header >= 0x80 && length >= u32::MAX - 1 {
                let focused = length != u32::MAX;
                Input::Focus { at, focused }
            } else {
                let text = rest.split_off(..length as usize).ok_or_else(invalid)?;
                let text = std::str::from_utf8(text).map_err(|_| invalid())?;
                Input::Post { at, text }
            };
            // A snapshot is in tick order. Its reserved loss can precede an older admission.
            has_loss |= matches!(input, Input::Focus { focused: false, .. });
            queue
                .take(input, false, MAX_INPUTS + usize::from(has_loss))
                .map_err(|_| invalid())?;
        }
        if !rest.is_empty() {
            return Err(invalid());
        }
        queue.carried = count;
        Ok(queue)
    }

    fn live(&self) -> Result<(), Refusal> {
        if self.failed {
            Err(Refusal("tick failed; retire the world".into()))
        } else {
            Ok(())
        }
    }

    /// Take an input or refuse the shared count or post-byte bound.
    pub fn admit(&mut self, input: Input<'_, E>) -> Result<(), Refusal> {
        let loss = matches!(input, Input::Focus { focused: false, .. });
        self.take(input, false, MAX_INPUTS + usize::from(loss))
    }

    /// Acknowledge a physical sample received during hide or interruption without arming it.
    pub fn admit_released(&mut self, at: HostTime, event: E) -> Result<(), Refusal> {
        self.take(Input::Device { at, event }, true, MAX_INPUTS)
    }

    fn take(&mut self, input: Input<'_, E>, released: bool, limit: usize) -> Result<(), Refusal> {
        self.live()?;
        let full = self.waiting.len() >= limit;
        #[cfg(all(test, debug_assertions))]
        let full = full && !self.fault.allows_extra(&input);
        if full {
            let why = if released {
                "input queue full; discard the stale physical sample"
            } else {
                "input queue full; retry after a tick"
            };
            return Err(Refusal(why.into()));
        }
        let pair = match input {
            Input::Device { at, event } => (at, Message::Device { event, released }),
            Input::Focus { at, focused } => (at, Message::Focus(focused)),
            Input::Post { at, text } => {
                if text.len() > MAX_POST_BYTES - self.bytes {
                    return Err(Refusal(
                        "post bytes full; shorten or retry after a tick".into(),
                    ));
                }
                self.bytes += text.len();
                (at, Message::Post(text.into()))
            }
        };
        self.waiting.push(pair);
        Ok(())
    }

    /// Run all k ticks in stable stamp order, consuming the queue when k is positive.
    /// Refuse a tick before mutation. A refusal ends delivery with earlier counts.
    pub fn run(
        &mut self,
        began: HostTime,
        hz: NonZeroU32,
        k: u8,
        tick: impl FnMut(u8, &[(HostTime, Message<E>)]) -> Result<(), Refusal>,
    ) -> Result<Counts, Failed> {
        self.run_until(began, hz, k, tick, || false)
    }

    /// Run as [`run`](Self::run), ending the reading after the first tick at which
    /// `stop` holds (a pause that began): the inputs of the ticks it does not run
    /// keep waiting in order and are not counted, as a reading that runs no tick.
    pub fn run_until(
        &mut self,
        began: HostTime,
        hz: NonZeroU32,
        k: u8,
        mut tick: impl FnMut(u8, &[(HostTime, Message<E>)]) -> Result<(), Refusal>,
        mut stop: impl FnMut() -> bool,
    ) -> Result<Counts, Failed> {
        self.live()?;
        let mut inputs = Counts::default();
        #[cfg(all(test, debug_assertions))]
        self.fault
            .prepare(k, &mut self.waiting[self.carried..], &mut inputs);
        if k == 0 {
            return Ok(inputs);
        }
        self.waiting[self.carried..].sort_by_key(|(at, _)| *at);
        let mut end = self.carried;
        let mut start = 0;
        for offset in 1..=k {
            let mut next = inputs;
            while let Some((at, _)) = self.waiting.get(end) {
                let position = place(began, hz, k, *at).expect("a tick is running");
                if position.offset != offset {
                    break;
                }
                end += 1;
                next.admitted += 1;
                next.clamped += usize::from(position.clamped);
            }
            let batch = &self.waiting[start..end];
            #[cfg(all(test, debug_assertions))]
            self.fault.repeat(offset, batch, &mut tick)?;
            if let Err(why) = tick(offset, batch) {
                self.failed = true;
                return Err(Failed { inputs, why });
            }
            inputs = next;
            start = end;
            if stop() {
                break;
            }
        }
        for (_, message) in self.waiting.drain(..end) {
            if let Message::Post(text) = message {
                self.bytes -= text.len();
            }
        }
        self.carried = 0;
        Ok(inputs)
    }
}
