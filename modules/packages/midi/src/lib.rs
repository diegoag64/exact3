//! `@exact/midi`: Extracted MIDI 1.0/2.0 byte-stream parser and router across
//! CoreMIDI, Android MIDI, Linux ALSA, Windows WinRT, Web MIDI, and BLE MIDI
//! (LLP 1172.008.000 §1.2, §2).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_door::streams::LosslessStream;
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/midi";
pub const MAX_SYSEX_BYTES: usize = 65_536;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum MidiMessage {
    NoteOff {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    ControlChange {
        channel: u8,
        controller: u8,
        value: u8,
    },
    ProgramChange {
        channel: u8,
        program: u8,
    },
    PitchBend {
        channel: u8,
        value: u16,
    },
    SysEx {
        payload: Vec<u8>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MidiError {
    EmptyPacket,
    TruncatedMessage,
    InvalidDataByte(u8),
    UnterminatedSysEx,
    SysExTooLarge(usize),
    ChannelOutOfRange(u8),
}

/// Parses a MIDI 1.0 byte packet (supporting running status and bounded SysEx).
pub fn parse_midi_bytes(bytes: &[u8]) -> Result<Vec<MidiMessage>, MidiError> {
    if bytes.is_empty() {
        return Err(MidiError::EmptyPacket);
    }
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut running_status: Option<u8> = None;

    while i < bytes.len() {
        let status = if bytes[i] & 0x80 != 0 {
            let s = bytes[i];
            i += 1;
            if s < 0xF0 {
                running_status = Some(s);
            } else if s < 0xF8 {
                running_status = None;
            }
            s
        } else if let Some(rs) = running_status {
            rs
        } else {
            return Err(MidiError::InvalidDataByte(bytes[i]));
        };

        if status == 0xF0 {
            let start = i;
            while i < bytes.len() && bytes[i] != 0xF7 {
                if bytes[i] & 0x80 != 0 {
                    return Err(MidiError::UnterminatedSysEx);
                }
                i += 1;
            }
            if i >= bytes.len() {
                return Err(MidiError::UnterminatedSysEx);
            }
            let payload = bytes[start..i].to_vec();
            if payload.len() > MAX_SYSEX_BYTES {
                return Err(MidiError::SysExTooLarge(payload.len()));
            }
            i += 1; // consume 0xF7
            out.push(MidiMessage::SysEx { payload });
            continue;
        }

        let kind = status & 0xF0;
        let channel = status & 0x0F;
        match kind {
            0x80 | 0x90 | 0xB0 | 0xE0 => {
                if i + 2 > bytes.len() {
                    return Err(MidiError::TruncatedMessage);
                }
                let d1 = bytes[i];
                let d2 = bytes[i + 1];
                if d1 > 0x7F {
                    return Err(MidiError::InvalidDataByte(d1));
                }
                if d2 > 0x7F {
                    return Err(MidiError::InvalidDataByte(d2));
                }
                i += 2;
                let msg = match kind {
                    0x80 => MidiMessage::NoteOff {
                        channel,
                        note: d1,
                        velocity: d2,
                    },
                    0x90 => MidiMessage::NoteOn {
                        channel,
                        note: d1,
                        velocity: d2,
                    },
                    0xB0 => MidiMessage::ControlChange {
                        channel,
                        controller: d1,
                        value: d2,
                    },
                    _ => MidiMessage::PitchBend {
                        channel,
                        value: u16::from(d1) | (u16::from(d2) << 7),
                    },
                };
                out.push(msg);
            }
            0xC0 => {
                if i >= bytes.len() {
                    return Err(MidiError::TruncatedMessage);
                }
                let program = bytes[i];
                if program > 0x7F {
                    return Err(MidiError::InvalidDataByte(program));
                }
                i += 1;
                out.push(MidiMessage::ProgramChange { channel, program });
            }
            _ => {}
        }
    }
    Ok(out)
}

pub fn encode_midi_message(msg: &MidiMessage) -> Result<Vec<u8>, MidiError> {
    match msg {
        MidiMessage::NoteOff {
            channel,
            note,
            velocity,
        } => {
            check_ch_7(*channel, *note, *velocity)?;
            Ok(vec![0x80 | channel, *note, *velocity])
        }
        MidiMessage::NoteOn {
            channel,
            note,
            velocity,
        } => {
            check_ch_7(*channel, *note, *velocity)?;
            Ok(vec![0x90 | channel, *note, *velocity])
        }
        MidiMessage::ControlChange {
            channel,
            controller,
            value,
        } => {
            check_ch_7(*channel, *controller, *value)?;
            Ok(vec![0xB0 | channel, *controller, *value])
        }
        MidiMessage::ProgramChange { channel, program } => {
            check_ch_7(*channel, *program, 0)?;
            Ok(vec![0xC0 | channel, *program])
        }
        MidiMessage::PitchBend { channel, value } => {
            if *channel > 15 {
                return Err(MidiError::ChannelOutOfRange(*channel));
            }
            let lsb = (*value & 0x7F) as u8;
            let msb = ((*value >> 7) & 0x7F) as u8;
            Ok(vec![0xE0 | channel, lsb, msb])
        }
        MidiMessage::SysEx { payload } => {
            if payload.len() > MAX_SYSEX_BYTES {
                return Err(MidiError::SysExTooLarge(payload.len()));
            }
            if let Some(&bad) = payload.iter().find(|&&b| b > 0x7F) {
                return Err(MidiError::InvalidDataByte(bad));
            }
            let mut out = Vec::with_capacity(payload.len() + 2);
            out.push(0xF0);
            out.extend_from_slice(payload);
            out.push(0xF7);
            Ok(out)
        }
    }
}

fn check_ch_7(ch: u8, d1: u8, d2: u8) -> Result<(), MidiError> {
    if ch > 15 {
        return Err(MidiError::ChannelOutOfRange(ch));
    }
    if d1 > 0x7F {
        return Err(MidiError::InvalidDataByte(d1));
    }
    if d2 > 0x7F {
        return Err(MidiError::InvalidDataByte(d2));
    }
    Ok(())
}

/// Lossless MIDI input event stream enforcing E4 backpressure and clean `destroy()`.
pub struct MidiInputSession {
    stream: LosslessStream<MidiMessage>,
}

impl MidiInputSession {
    pub fn new(capacity: u32) -> Self {
        Self {
            stream: LosslessStream::new(capacity),
        }
    }

    pub fn push_packet(&mut self, bytes: &[u8]) -> Result<(), String> {
        let msgs = parse_midi_bytes(bytes).map_err(|e| format!("{e:?}"))?;
        for m in msgs {
            self.stream.push(m).map_err(|e| format!("{e:?}"))?;
        }
        Ok(())
    }

    pub fn drain_batch(&mut self, max_items: usize) -> Vec<MidiMessage> {
        let mut out = Vec::new();
        let _ = self.stream.drain_batch(max_items, |batch| {
            out.extend_from_slice(batch);
            Ok(())
        });
        out
    }

    pub fn destroy(&mut self) {
        self.stream.end_clean();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "MIDI 1.0/2.0 and BLE MIDI device routing with lossless event streams.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "midi".into(),
            link_unit: "exact_pkg_midi_core".into(),
            shared_rust_core: Some("exact-pkg-midi".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "device.midi".into(),
            }],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "MIDI port enumeration, transmission, and lossless message streams.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![
                Target::Ios,
                Target::Macos,
                Target::Android,
                Target::Web,
                Target::Linux,
                Target::Windows,
            ],
            targets: vec![
                supported(Target::Ios, "CoreMidiProvider"),
                supported(Target::Macos, "CoreMidiProvider"),
                refused(Target::Tvos, "tvOS does not expose CoreMIDI."),
                supported(Target::Android, "AndroidMidiManagerProvider"),
                supported(Target::Web, "WebMidiAccessProvider"),
                supported(Target::Linux, "AlsaSeqMidiProvider"),
                supported(Target::Windows, "WinRtMidiProvider"),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op("listPorts", "List connected MIDI input and output ports."),
            op("send", "Send an encoded MIDI message to an output port."),
        ],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "messages".into(),
            slice: "midi".into(),
            item: TypeRef::Bytes {
                max_bytes: Some(MAX_SYSEX_BYTES as u32),
            },
            contract: StreamContract::Lossless { capacity: 256 },
            grants: vec![],
            doc: "Lossless incoming MIDI packet stream.".into(),
        }],
        views: vec![],
        activation_roots: vec![],
    }
}

fn supported(target: Target, binding: &str) -> TargetSupport {
    TargetSupport {
        target,
        supported: true,
        min_os: None,
        refusal_reason: None,
        binding: Some(binding.into()),
        predicates: vec![],
        receipt_class: ReceiptClass::PeripheralRig,
    }
}

fn refused(target: Target, reason: &str) -> TargetSupport {
    TargetSupport {
        target,
        supported: false,
        min_os: None,
        refusal_reason: Some(reason.into()),
        binding: None,
        predicates: vec![],
        receipt_class: ReceiptClass::PeripheralRig,
    }
}

fn op(name: &str, doc: &str) -> OperationDecl {
    OperationDecl {
        name: name.into(),
        slice: "midi".into(),
        affinity: ExecutionAffinity::Pool,
        sync_from_owner: false,
        args: vec![],
        result: TypeRef::Unit,
        errors: vec!["InvalidDataByte".into(), "TruncatedMessage".into()],
        resources: vec![],
        coordinators: vec![],
        contention: ContentionPolicy::Queue,
        retain_lease_across_callbacks: false,
        callbacks: vec![],
        durable: None,
        grants: vec![],
        requires_user_activation: false,
        requires_foreground: false,
        doc: doc.into(),
    }
}

#[derive(Default)]
pub struct MidiReducer;

impl L1Reducer for MidiReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "sent": 0 }),
            durable: Json::Null,
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        if let ReducerInput::Call {
            request_id,
            operation,
            ..
        } = input
        {
            if operation == "send" {
                let n = next.session["sent"].as_u64().unwrap_or(0) + 1;
                next.session["sent"] = json!(n);
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(Json::Null),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
