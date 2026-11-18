#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub envelope: Envelope,
    pub message: Message,
}
impl Frame {
    fn retiring_reply(&self) -> bool {
        matches!(self.message, Message::Reply{failure,..} if failure.retires())
    }
    fn success(&self) -> bool {
        matches!(self.message, Message::Reply{failure,..} if failure == Failure::None)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub verdict: Verdict,
    pub spend: bool,
}
/// Implement with one keyed lookup; the reference implementation never scans.
pub trait Outstanding {
    fn lookup(&mut self, correlation: u64) -> Option<Entry>;
}
pub struct Table<'a> {
    pub entries: &'a Entries,
}
impl Outstanding for Table<'_> {
    fn lookup(&mut self, correlation: u64) -> Option<Entry> {
        self.entries.get(&correlation).copied()
    }
}
/// Counts live at the access and copy primitives; a release has no counter storage.
#[derive(Clone, Default, Debug)]
pub struct Work {
    #[cfg(debug_assertions)]
    pub lookups: std::rc::Rc<std::cell::Cell<usize>>,
    #[cfg(debug_assertions)]
    pub payload_read: std::rc::Rc<std::cell::Cell<usize>>,
    #[cfg(debug_assertions)]
    pub payload_written: std::rc::Rc<std::cell::Cell<usize>>,
}
impl Work {
    fn charge(&self, n: usize) {
        #[cfg(debug_assertions)]
        self.lookups.set(self.lookups.get() + n);
        let _ = n;
    }
    fn copy(&self, n: usize, write: bool) {
        #[cfg(debug_assertions)]
        {
            let counter = [&self.payload_read, &self.payload_written][usize::from(write)];
            counter.set(counter.get() + n);
        }
        let _ = (n, write);
    }
    pub fn reset(&self) {
        #[cfg(debug_assertions)]
        {
            self.lookups.set(0);
            self.payload_read.set(0);
            self.payload_written.set(0);
        }
    }
}
/// Every exposed keyed access and iterator visit touches the same development counter.
#[derive(Debug)]
pub struct Entries<T = Entry> {
    raw: std::collections::HashMap<u64, T>,
    work: Work,
}
pub struct EntryIter<'a, T> {
    raw: std::collections::hash_map::Iter<'a, u64, T>,
    work: &'a Work,
}
impl<'a, T> Iterator for EntryIter<'a, T> {
    type Item = (&'a u64, &'a T);
    fn next(&mut self) -> Option<Self::Item> {
        let item = self.raw.next();
        if item.is_some() {
            self.work.charge(1);
        }
        item
    }
}
impl<'a, T> IntoIterator for &'a Entries<T> {
    type Item = (&'a u64, &'a T);
    type IntoIter = EntryIter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<V> FromIterator<(u64, V)> for Entries<V> {
    fn from_iter<T: IntoIterator<Item = (u64, V)>>(iter: T) -> Self {
        Self {
            raw: iter.into_iter().collect(),
            work: Work::default(),
        }
    }
}
impl<T, const N: usize> From<[(u64, T); N]> for Entries<T> {
    fn from(entries: [(u64, T); N]) -> Self {
        entries.into_iter().collect()
    }
}
impl<T> Default for Entries<T> {
    fn default() -> Self {
        Self {
            raw: Default::default(),
            work: Work::default(),
        }
    }
}
impl<T> Entries<T> {
    fn with_work(work: &Work) -> Self {
        Self {
            raw: Default::default(),
            work: work.clone(),
        }
    }
    pub fn work(&self) -> &Work {
        &self.work
    }
    pub fn len(&self) -> usize {
        self.raw.len()
    }
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }
    pub fn iter(&self) -> EntryIter<'_, T> {
        self.work.charge(2 * self.raw.capacity());
        EntryIter {
            raw: self.raw.iter(),
            work: &self.work,
        }
    }
    pub fn get(&self, key: &u64) -> Option<&T> {
        self.work.charge(1);
        self.raw.get(key)
    }
    pub fn get_mut(&mut self, key: &u64) -> Option<&mut T> {
        self.work.charge(1);
        self.raw.get_mut(key)
    }
    pub fn insert(&mut self, key: u64, entry: T) -> Option<T> {
        self.work.charge(1);
        self.raw.insert(key, entry)
    }
    pub fn remove(&mut self, key: &u64) -> Option<T> {
        self.work.charge(1);
        let removed = self.raw.remove(key);
        self.release_empty();
        removed
    }
    fn retain(&mut self, mut keep: impl FnMut(&u64, &mut T) -> bool) {
        self.work.charge(2 * self.raw.capacity());
        self.raw.retain(|k, v| {
            self.work.charge(1);
            keep(k, v)
        });
        self.release_empty();
    }
    fn release_empty(&mut self) {
        if self.raw.capacity() > 4 * self.raw.len() {
            self.work.charge(2 * self.raw.capacity() + self.raw.len());
            self.raw.shrink_to_fit();
        }
    }
}
impl<T> std::ops::Index<&u64> for Entries<T> {
    type Output = T;
    fn index(&self, key: &u64) -> &T {
        self.get(key).expect("use an issued correlation")
    }
}
struct Blob<'a> {
    bytes: std::borrow::Cow<'a, [u8]>,
    work: &'a Work,
    payload: bool,
    write: bool,
}
impl Clone for Blob<'_> {
    fn clone(&self) -> Self {
        self.to_vec()
    }
}
impl Blob<'_> {
    fn len(&self) -> usize {
        self.bytes.len()
    }
    fn copy_into(&self, out: &mut Vec<u8>) {
        if self.payload {
            self.work.copy(self.len(), self.write);
        }
        out.extend_from_slice(&self.bytes);
    }
    fn to_vec(&self) -> Self {
        let mut out = Vec::with_capacity(self.len());
        self.copy_into(&mut out);
        Self {
            bytes: std::borrow::Cow::Owned(out),
            ..*self
        }
    }
}
struct Writer<'a> {
    out: Vec<u8>,
    work: &'a Work,
}
impl Writer<'_> {
    fn u8(&mut self, n: u8) {
        self.out.push(n);
    }
    fn u16(&mut self, n: u16) {
        self.out.extend_from_slice(&n.to_le_bytes());
    }
    fn u64(&mut self, n: u64) {
        self.out.extend_from_slice(&n.to_le_bytes());
    }
    fn blob(&mut self, bytes: Blob<'_>, max: usize) -> Result<(), Failure> {
        if bytes.len() > max {
            return Err(Failure::PayloadTooLarge);
        }
        self.out
            .extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        bytes.copy_into(&mut self.out);
        Ok(())
    }
    fn text(&mut self, text: &str) -> Result<(), Failure> {
        self.blob(
            Blob {
                bytes: std::borrow::Cow::Borrowed(text.as_bytes()),
                work: self.work,
                payload: false,
                write: true,
            },
            MAX_TEXT,
        )
    }
    fn bytes(&mut self, bytes: &[u8]) -> Result<(), Failure> {
        self.blob(
            Blob {
                bytes: std::borrow::Cow::Borrowed(bytes),
                work: self.work,
                payload: true,
                write: true,
            },
            MAX_PAYLOAD,
        )
    }
}
struct Reader<'a, 'b> {
    input: &'a [u8],
    at: usize,
    work: &'b Work,
}
impl Reader<'_, '_> {
    fn take(&mut self, n: usize) -> Result<&[u8], Failure> {
        let end = self.at.checked_add(n).ok_or(Failure::Malformed)?;
        let bytes = self.input.get(self.at..end).ok_or(Failure::Malformed)?;
        self.at = end;
        Ok(bytes)
    }
    fn u8(&mut self) -> Result<u8, Failure> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, Failure> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, Failure> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn blob(&mut self, max: usize, payload: bool) -> Result<Vec<u8>, Failure> {
        let n = u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize;
        if n > max {
            return Err(Failure::PayloadTooLarge);
        }
        let work = self.work;
        let bytes = Blob {
            bytes: std::borrow::Cow::Borrowed(self.take(n)?),
            work,
            payload,
            write: false,
        };
        Ok(bytes.to_vec().bytes.into_owned())
    }
    fn text(&mut self) -> Result<String, Failure> {
        String::from_utf8(self.blob(MAX_TEXT, false)?).map_err(|_| Failure::Malformed)
    }
    fn bytes(&mut self) -> Result<Vec<u8>, Failure> {
        self.blob(MAX_PAYLOAD, true)
    }
}

/// Read and classify raw input through the same door; the checker uses the plan codec.
pub fn receive(
    table: &mut impl Outstanding,
    context: Context,
    bytes: &[u8],
    check: impl FnOnce(&Entry, &Frame) -> bool,
    work: &mut Work,
) -> (Option<Frame>, Decision) {
    match read(bytes, work) {
        Ok(frame) => {
            let (mut decision, entry) = admitted(table, context, &frame, true);
            if decision.verdict == Verdict::Accepted && frame.success() {
                let typed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    check(&entry.unwrap(), &frame)
                }))
                .unwrap_or(false);
                decision = value_decision(typed);
            }
            (Some(frame), decision)
        }
        Err(failure) => (None, framing(failure)),
    }
}

impl Entry {
    /// Apply the owner's transition before another delivery can be admitted.
    pub fn set_owner(&mut self, owner: Owner) -> bool {
        Reference::owner_transition(self, owner)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Ended {
    pub correlation: u64,
    pub source: String,
    pub failure: Failure,
}
/// Session-local reference lifecycle. The page still owns the actual capabilities.
pub struct Reference {
    session: u64,
    suspended: bool,
    generations: Entries<()>,
    last_generation: u64,
    last_correlation: Option<u64>,
    entries: Entries,
    sources: Entries<String>,
}
impl Reference {
    pub fn new(session: u64) -> Self {
        let work = Work::default();
        Self {
            session,
            suspended: false,
            generations: Entries::with_work(&work),
            last_generation: 0,
            last_correlation: None,
            entries: Entries::with_work(&work),
            sources: Entries::with_work(&work),
        }
    }
    pub fn work(&self) -> &Work {
        self.entries.work()
    }
    pub fn retained_slots(&self) -> usize {
        self.entries.raw.capacity() + self.sources.raw.capacity() + self.generations.raw.capacity()
    }
    pub fn remembered(&self) -> usize {
        2 + self.generations.len() + self.entries.len() + self.sources.len()
    }
    pub fn outstanding(&self) -> usize {
        self.entries.len()
    }
    pub fn receive(
        &mut self,
        carrier_generation: u64,
        generation: u64,
        bytes: &[u8],
        check: impl FnOnce(&Entry, &Frame) -> bool,
        work: &mut Work,
    ) -> (Option<Frame>, Decision, Vec<Ended>) {
        let c = Context {
            session: self.session,
            generation,
            carrier_generation,
            suspended: self.suspended,
            highest_correlation: self.last_correlation.unwrap_or(0),
            retired_generation: if self.generations.get(&carrier_generation).is_some() {
                0
            } else {
                carrier_generation
            },
        };
        let (frame, decision) = receive(
            &mut Table {
                entries: &self.entries,
            },
            c,
            bytes,
            check,
            work,
        );
        let failure = match (decision.verdict, frame.as_ref().map(|f| &f.message)) {
            (Verdict::VersionDisagreement, _) => Some(Failure::VersionDisagreement),
            (Verdict::Control, Some(Message::Control { failure, .. })) if failure.retires() => {
                Some(*failure)
            }
            _ => None,
        };
        let ended = if let Some(failure) = failure {
            self.retire(carrier_generation, failure)
        } else {
            if decision.spend {
                let key = frame.as_ref().unwrap().envelope.correlation;
                self.spend(key);
            }
            Vec::new()
        };
        (frame, decision, ended)
    }
}
