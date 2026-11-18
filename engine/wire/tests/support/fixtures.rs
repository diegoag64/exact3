use exact_engine_wire::*;
use serde_json::Value;
fn number(v: &Value, key: &str, default: u64) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(default)
}
pub fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}
fn payload(case: &Value) -> Vec<u8> {
    if flag(case, "malformed") {
        vec![255]
    } else if case.get("typed") == Some(&Value::Bool(false)) {
        exact_plan::Value::Number(3.).to_bytes()
    } else {
        exact_plan::Value::str("answer").to_bytes()
    }
}
pub fn fixture(case: &Value) -> (Frame, Context, Entries) {
    let envelope = Envelope {
        version: VERSION,
        session: number(case, "session", 7),
        generation: number(case, "generation", 3),
        correlation: if case["message"] == "Control" {
            0
        } else {
            number(case, "correlation", 11)
        },
    };
    let message = match case
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("Reply")
    {
        "Reply" => Message::Reply {
            failure: match case
                .get("failure")
                .and_then(Value::as_str)
                .unwrap_or("None")
            {
                "None" => Failure::None,
                "Trap" => Failure::Trap,
                "Unavailable" => Failure::Unavailable,
                _ => panic!("unknown case failure"),
            },
            detail: String::new(),
            payload: payload(case),
        },
        "Control" => Message::Control {
            failure: match case
                .get("failure")
                .and_then(Value::as_str)
                .unwrap_or("Retired")
            {
                "Retired" => Failure::Retired,
                "Trap" => Failure::Trap,
                "Unavailable" => Failure::Unavailable,
                _ => panic!("unknown control failure"),
            },
            detail: "generation ended".into(),
        },
        "Cancelled" => Message::Cancelled {},
        "Delivery" => Message::Delivery {
            verdict: Verdict::Accepted,
        },
        "Call" => Message::Call {
            source: "query".into(),
            payload: exact_plan::Value::list(vec![]).to_bytes(),
        },
        other => panic!("missing generated case message {other}"),
    };
    let owner = match case
        .get("owner")
        .and_then(Value::as_str)
        .unwrap_or("Active")
    {
        "Active" => Owner::Active,
        "Paused" => Owner::Paused,
        "Inactive" => Owner::Inactive,
        "Gone" => Owner::Gone,
        other => panic!("owner {other}"),
    };
    let phase = match case.get("phase").and_then(Value::as_str).unwrap_or("Live") {
        "Live" => Phase::Live,
        "Cancelled" => Phase::Cancelled,
        "Spent" => Phase::Spent,
        other => panic!("phase {other}"),
    };
    let entry = Entry {
        session: number(case, "entry_session", 7),
        generation: number(case, "entry_generation", 3),
        carrier_generation: number(case, "entry_carrier_generation", 3),
        owner,
        phase,
        signature: number(case, "signature", 0),
    };
    let table = if flag(case, "unknown") {
        Entries::default()
    } else {
        Entries::from([(11, entry)])
    };
    (
        Frame { envelope, message },
        Context {
            session: 7,
            generation: number(case, "ui_generation", 3),
            carrier_generation: 3,
            suspended: flag(case, "suspended"),
            highest_correlation: number(case, "highest_correlation", 0),
            retired_generation: if flag(case, "retired") { 3 } else { 0 },
        },
        table,
    )
}
pub fn corrupt(bytes: &mut Vec<u8>, case: &Value) {
    let frame = fixture(case).0;
    let payload_at = match &frame.message {
        Message::Reply { detail, .. } => 32 + detail.len(),
        Message::Call { source, .. } => 31 + source.len(),
        _ => 0,
    };
    let faults: Vec<_> = case
        .get("corrupts")
        .and_then(Value::as_array)
        .map(|v| v.iter().filter_map(Value::as_str).collect())
        .unwrap_or_else(|| {
            case.get("corrupt")
                .and_then(Value::as_str)
                .into_iter()
                .collect()
        });
    for fault in faults {
        match fault {
            "version" => bytes[0] = VERSION as u8 + 1,
            "oversized" => bytes[payload_at..payload_at + 4]
                .copy_from_slice(&((MAX_PAYLOAD + 1) as u32).to_le_bytes()),
            "detail-limit" => {
                let at = if matches!(frame.message, Message::Call { .. }) {
                    27
                } else {
                    28
                };
                bytes[at..at + 4].copy_from_slice(&((MAX_TEXT + 1) as u32).to_le_bytes());
            }
            "truncated" => {
                bytes.pop();
            }
            "trailing" => bytes.push(0),
            "unknown-tag" => bytes[26] = 255,
            "enum-tag" => bytes[27] = 255,
            "control-correlation" => bytes[18] = 1,
            other => panic!("corruption {other}"),
        }
    }
}
