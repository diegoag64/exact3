use exact_game_core::{Data, Identity, InputEvent, InputKind, Player, Tick};
use exact_game_data::{decode, encode};

/// Maximum player slots supported in a rollback session (LLP 1183.008.006).
pub const MAX_PLAYERS: usize = 4;
/// Maximum encoded wire packet size in bytes before decode refusal.
pub const MAX_WIRE_BYTES: usize = 65_536;
/// Maximum input events accepted for one player on one tick.
pub const MAX_EVENTS_PER_TICK: usize = 32;

/// One buffered post-confirmed input frame carried inside a `JoinSnapshot`.
#[derive(Clone, Debug, PartialEq, Data)]
pub struct PostInput {
    pub player: Player,
    pub tick: Tick,
    #[data(owned)]
    pub events: Vec<InputEvent>,
}

/// Canonical wire packet exchanged across an opaque FIFO relay.
#[derive(Clone, Debug, PartialEq, Data)]
pub enum WireMessage {
    /// Player input frame at `tick` (empty `events` confirms a quiet tick).
    Input {
        player: Player,
        tick: Tick,
        #[data(owned)]
        events: Vec<InputEvent>,
    },
    /// Periodic confirmed world hash check.
    HashCheck {
        player: Player,
        tick: Tick,
        hash: u64,
    },
    /// Request to join as an active player or confirmed-only watcher.
    JoinRequest { identity: Identity, watcher: bool },
    /// Snapshot sent by the relay's designated host peer at `confirmed_tick`.
    JoinSnapshot {
        assigned: Option<Player>,
        confirmed_tick: Tick,
        #[data(owned)]
        save_bytes: Vec<u8>,
        #[data(owned)]
        post_inputs: Vec<PostInput>,
    },
    /// In-band FIFO cutover emitted by the relay when a peer disconnects.
    PeerDropped { player: Player },
}

impl WireMessage {
    /// Encodes this message canonically, refusing packets over [`MAX_WIRE_BYTES`]
    /// (except `JoinSnapshot` which may carry a full save up to 4 MiB).
    pub fn encode_bytes(&self) -> Result<Vec<u8>, String> {
        let bytes = encode(self);
        let limit = match self {
            Self::JoinSnapshot { .. } => 4 * 1024 * 1024,
            _ => MAX_WIRE_BYTES,
        };
        if bytes.len() > limit {
            return Err(format!(
                "wire packet exceeds limit ({} > {limit} bytes)",
                bytes.len()
            ));
        }
        Ok(bytes)
    }

    /// Decodes a canonical wire packet with bounded size and field validation.
    pub fn decode_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(format!(
                "wire packet exceeds 4 MiB cap ({} bytes)",
                bytes.len()
            ));
        }
        let msg: Self = decode(bytes).map_err(|e| format!("wire decode failed: {e:?}"))?;
        msg.validate(bytes.len())?;
        Ok(msg)
    }

    fn validate(&self, raw_len: usize) -> Result<(), String> {
        match self {
            Self::Input {
                player,
                tick,
                events,
            } => {
                if raw_len > MAX_WIRE_BYTES {
                    return Err("input packet exceeds MAX_WIRE_BYTES".into());
                }
                if usize::from(player.0) >= MAX_PLAYERS {
                    return Err(format!("player slot {} out of range", player.0));
                }
                if events.len() > MAX_EVENTS_PER_TICK {
                    return Err(format!(
                        "input event count {} exceeds MAX_EVENTS_PER_TICK",
                        events.len()
                    ));
                }
                for ev in events {
                    if ev.player != *player {
                        return Err(format!(
                            "spoofed event player {:?} in slot {:?}",
                            ev.player, player
                        ));
                    }
                    if ev.at != *tick {
                        return Err(format!(
                            "event tick {} does not match frame tick {}",
                            ev.at.0, tick.0
                        ));
                    }
                    if matches!(ev.kind, InputKind::Arguments(_) | InputKind::Message(_)) {
                        return Err("non-device input kind refused on player wire frame".into());
                    }
                }
                Ok(())
            }
            Self::HashCheck { player, .. } | Self::PeerDropped { player } => {
                if usize::from(player.0) >= MAX_PLAYERS {
                    return Err(format!("player slot {} out of range", player.0));
                }
                Ok(())
            }
            Self::JoinRequest { .. } | Self::JoinSnapshot { .. } => Ok(()),
        }
    }
}
