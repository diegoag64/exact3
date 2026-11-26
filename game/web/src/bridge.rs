//! Optional publication and event exports; each page links the readers it uses.
use crate::{core::data, Entry, Reader, Session};
use exact_game_core::Outbound;
use exact_game_session::PublicationReader;

/// A host row: 0 states a value, 1 carries an event, 2 reports lost deliveries
/// as a canonical u64, and 3 withdraws a publication with an empty payload.
#[derive(Clone, exact_game_core::Data)]
pub struct HostRecord {
    pub kind: u8,
    #[data(owned)]
    pub name: String,
    #[data(owned)]
    pub payload: Vec<u8>,
}
impl HostRecord {
    fn new(kind: u8, name: &str, payload: &[u8]) -> Self {
        Self {
            kind,
            name: name.into(),
            payload: payload.into(),
        }
    }
}
fn write(s: &mut Session, rows: Vec<HostRecord>) -> u32 {
    if rows.is_empty() {
        s.output.clear();
    } else {
        s.output = data::encode(&rows);
    }
    0
}
type TakeMessages = fn(&mut Session, &Reader, &mut Vec<HostRecord>) -> u32;
/// One page's publication cursor and its separately attached event reader.
pub struct Bridge {
    publications: Option<PublicationReader>,
    messages: Option<(Reader, TakeMessages)>,
}
impl Bridge {
    /// Attaches publications only when the page supplied that callback.
    pub fn new(s: &mut Session, publications: bool) -> Self {
        Self {
            publications: publications.then(|| s.shared().publications()),
            messages: None,
        }
    }
    /// Encodes changed publications, withdrawals and attached events; an unchanged take is empty.
    pub fn take(&mut self, s: &mut Session) -> u32 {
        let mut rows = Vec::new();
        if let Some(reader) = &mut self.publications {
            let done = s.shared().take_publications(reader, &mut |p| {
                rows.push(HostRecord::new(
                    if p.bytes().is_some() { 0 } else { 3 },
                    p.name(),
                    p.bytes().unwrap_or_default(),
                ));
            });
            if done.is_err() {
                return s.done(done);
            }
        }
        if let Some((reader, take)) = &self.messages {
            let code = take(s, reader, &mut rows);
            if code != 0 {
                return code;
            }
        }
        write(s, rows)
    }
}
/// Attaches confirmed events. A publication-only export never links this function.
pub fn bridge_messages(s: &mut Session, bridge: &mut Bridge) -> u32 {
    bridge.messages = Some((s.reader(), take_messages));
    0
}
fn take_messages(s: &mut Session, reader: &Reader, rows: &mut Vec<HostRecord>) -> u32 {
    s.take(reader, &mut |_, unread| {
        if unread.lost != 0 {
            rows.push(HostRecord::new(2, "", &unread.lost.to_le_bytes()));
        }
        for entry in unread.entries {
            if let Entry::Out {
                out: Outbound::Message(m),
                ..
            } = entry
            {
                rows.push(HostRecord::new(1, &m.topic, &m.payload));
            }
        }
    })
}
/// Exports publications and control reconciliation, without event delivery.
#[macro_export]
macro_rules! export_bridge {
    () => {
        $crate::calls! {
            bridge_new(s, publications: bool) -> *mut $crate::Bridge = Box::into_raw(Box::new($crate::Bridge::new(s, publications)));
            bridge_holding(s) -> u32 = $crate::bridge_holding(s);
            bridge_take(s, reader: &mut $crate::Bridge) -> u32 = reader.take(s);
        }
    };
}
/// Exports confirmed messages separately from publications.
#[macro_export]
macro_rules! export_messages {
    () => {
        $crate::calls! {
            messages_attach(s, reader: &mut $crate::Bridge) -> u32 = $crate::bridge_messages(s, reader);
        }
    };
}
/// Returns the world's held and pending inputs for reconciliation after a reset.
pub fn bridge_holding(s: &mut Session) -> u32 {
    let done = s.shared().read(|sim| sim.holding());
    match done {
        Ok(held) => {
            s.output = data::encode(&held);
            0
        }
        Err(error) => s.done(Err(error)),
    }
}
