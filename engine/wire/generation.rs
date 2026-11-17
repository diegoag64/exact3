/// Every generation hook has exactly one declared location, including release removal.
pub fn script(source: &str, counted: bool) -> Result<String, String> {
    let mut out = source.to_string();
    for (anchor, code, release) in [
        (
            "/*primitives*/",
            include_str!("src/counting.js"),
            "export const Entries=Map;",
        ),
        (
            "/*read-view*/",
            "if(type==='bytes')part=tracked(part,work,'payload_read');",
            "",
        ),
        (
            "/*write-view*/",
            "if(type==='bytes')bytes=tracked(bytes,work,'payload_written');",
            "",
        ),
        (
            "/*entry-work*/",
            "this.entries.work=work;this.sources.work=work;this.generations.work=work;",
            "",
        ),
        (
            "/*reference-work*/",
            "this.entries.work=work;this.sources.work=work;this.generations.work=work;",
            "",
        ),
    ] {
        let count = out.matches(anchor).count();
        if count != 1 {
            return Err(format!(
                "{anchor}: expected one hook, found {count}; restore its declared location"
            ));
        }
        out = out.replace(anchor, if counted { code } else { release });
    }
    Ok(out)
}

/// Length admission precedes tag validation and allocates no blobs.
pub fn framing(t: &toml::Value) -> (String, String) {
    let mut rs=String::from("fn preflight(input:&[u8],work:&Work)->Result<(),Failure>{let mut r=Reader{input,at:0,work};");
    let mut js=String::from("function preflight(bytes){let at=0;const view=new DataView(bytes.buffer,bytes.byteOffset,bytes.byteLength);const take=n=>{if(n>bytes.length-at)throw Failure.Malformed;const p=at;at+=n;return p;};");
    for stage in t["framing"]["order"].as_array().unwrap() {
        match stage.as_str().unwrap() {
            "version" => {
                rs += "if r.u16()?!=VERSION{return Err(Failure::VersionDisagreement)}";
                js +=
                    "if(view.getUint16(take(2),true)!==VERSION)throw Failure.VersionDisagreement;";
            }
            "lengths" => {
                rs += "r.take(24)?;let tag=r.u8()?;let mut bad_tag=false;match tag {";
                js += "take(24);const tag=bytes[take(1)];let badTag=false;switch(tag){";
                for (_, m) in t["message"].as_table().unwrap() {
                    rs += &format!("{}=>{{", m["id"]);
                    js += &format!("case {}:", m["id"]);
                    for f in m["fields"].as_array().unwrap() {
                        let (_, ty) = f.as_str().unwrap().split_once(':').unwrap();
                        if matches!(ty, "text" | "bytes") {
                            let max = if ty == "text" {
                                "MAX_TEXT"
                            } else {
                                "MAX_PAYLOAD"
                            };
                            rs+=&format!("let n=u32::from_le_bytes(r.take(4)?.try_into().unwrap())as usize;if n>{max}{{return Err(Failure::PayloadTooLarge)}}r.take(n)?;");
                            js+=&format!("{{const n=view.getUint32(take(4),true);if(n>{max})throw Failure.PayloadTooLarge;take(n);}}");
                        } else {
                            rs += &format!("bad_tag|={ty}::decode(r.u8()?).is_err();");
                            js += &format!(
                                "badTag=(!Object.values({ty}).includes(bytes[take(1)]))||badTag;"
                            );
                        }
                    }
                    rs += "},";
                    js += "break;";
                }
                rs += "_=>bad_tag=true};";
                js += "default:badTag=true;}";
            }
            "tag" => {
                rs += "if bad_tag{return Err(Failure::Malformed)}";
                js += "if(badTag)throw Failure.Malformed;";
            }
            "exact" => {
                rs += "\nif r.at!=input.len(){return Err(Failure::Malformed)}";
                js += "if(at!==bytes.length)throw Failure.Malformed;";
            }
            other => panic!("unknown framing stage {other}; declare its implementation"),
        }
    }
    rs += "Ok(())}";
    js += "}\n";
    (rs, js)
}

fn number(c: &toml::Value, k: &str, d: i128) -> i128 {
    c.get(k)
        .and_then(toml::Value::as_integer)
        .map(i128::from)
        .unwrap_or(d)
}
fn flag(c: &toml::Value, k: &str) -> bool {
    c.get(k).and_then(toml::Value::as_bool).unwrap_or(false)
}
fn atom(t: &toml::Value, c: &toml::Value, s: &str) -> i128 {
    let text = |k: &str, d: &str| {
        c.get(k)
            .and_then(toml::Value::as_str)
            .unwrap_or(d)
            .to_string()
    };
    let absent = flag(c, "unknown") || text("message", "Reply") == "Control";
    let b = match s {
        "true" => true,
        "false" => false,
        "entry.is_none()" => absent,
        "entry.is_some()" => !absent,
        "c.suspended" => flag(c, "suspended"),
        "typed" => c
            .get("typed")
            .and_then(toml::Value::as_bool)
            .unwrap_or(true),
        "m.success()" => text("failure", "None") == "None" && text("message", "Reply") == "Reply",
        _ => {
            return match s {
                "m.envelope.session" => number(c, "session", 7),
                "c.session" => 7,
                "m.envelope.generation" => number(c, "generation", 3),
                "c.carrier_generation" => 3,
                "c.retired_generation" => {
                    if flag(c, "retired") {
                        3
                    } else {
                        0
                    }
                }
                "m.envelope.correlation" => {
                    if text("message", "Reply") == "Control" {
                        0
                    } else {
                        11
                    }
                }
                "c.highest_correlation" => number(c, "highest_correlation", 0),
                "e.session" => {
                    if absent {
                        0
                    } else {
                        number(c, "entry_session", 7)
                    }
                }
                "e.generation" => {
                    if absent {
                        0
                    } else {
                        number(c, "entry_generation", 3)
                    }
                }
                "e.carrier_generation" => {
                    if absent {
                        0
                    } else {
                        number(c, "entry_carrier_generation", 3)
                    }
                }
                "c.generation" => number(c, "ui_generation", 3),
                "kind" => t["message"][text("message", "Reply")]["id"]
                    .as_integer()
                    .unwrap()
                    .into(),
                "e.owner" => enum_code(t, "Owner", &text("owner", "Active")),
                "e.phase" => enum_code(t, "Phase", &text("phase", "Live")),
                _ if s.starts_with("${") => t["message"][&s[2..s.len() - 1]]["id"]
                    .as_integer()
                    .unwrap()
                    .into(),
                _ if s.contains("::") => {
                    let (kind, name) = s.split_once("::").unwrap();
                    enum_code(t, kind, name)
                }
                other => other
                    .parse()
                    .unwrap_or_else(|_| panic!("unknown rule operand {other}")),
            }
        }
    };
    i128::from(b)
}
fn enum_code(t: &toml::Value, kind: &str, name: &str) -> i128 {
    t["enum"][kind]
        .as_array()
        .unwrap()
        .iter()
        .position(|v| v.as_str() == Some(name))
        .unwrap() as i128
}
fn condition(t: &toml::Value, c: &toml::Value, s: &str) -> bool {
    if s.contains(" || ") {
        return s.split(" || ").any(|s| condition(t, c, s));
    }
    if s.contains(" && ") {
        return s.split(" && ").all(|s| condition(t, c, s));
    }
    for op in [" != ", " == ", " <= "] {
        if let Some((a, b)) = s.split_once(op) {
            let (a, b) = (atom(t, c, a), atom(t, c, b));
            return match op {
                " != " => a != b,
                " == " => a == b,
                _ => a <= b,
            };
        }
    }
    if let Some(s) = s.strip_prefix('!') {
        return !condition(t, c, s);
    }
    atom(t, c, s) != 0
}
fn expected(t: &toml::Value, c: &toml::Value) -> (String, bool, String) {
    let faults = c
        .get("corrupts")
        .and_then(toml::Value::as_array)
        .cloned()
        .unwrap_or_default();
    for stage in t["framing"]["faults"].as_array().unwrap() {
        if faults
            .iter()
            .any(|v| stage["names"].as_array().unwrap().contains(v))
        {
            return (
                stage["verdict"].as_str().unwrap().into(),
                false,
                stage["rule"].as_str().unwrap().into(),
            );
        }
    }
    let row = t["match"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| condition(t, c, r["condition"].as_str().unwrap()))
        .unwrap();
    (
        row["verdict"].as_str().unwrap().into(),
        flag(row, "spend"),
        row["rule"].as_str().unwrap().into(),
    )
}
/// Every pair whose assignments and wire shape can coexist is executed, never skipped by a reader.
pub fn cases(t: &toml::Value) -> toml::Value {
    let mut singles = t["case"].as_array().unwrap().clone();
    for c in &mut singles {
        if let Some(v) = c.as_table_mut().unwrap().remove("corrupt") {
            c.as_table_mut()
                .unwrap()
                .insert("corrupts".into(), toml::Value::Array(vec![v]));
        }
        let (verdict, spend, _) = expected(t, c);
        assert_eq!(
            c["verdict"].as_str(),
            Some(verdict.as_str()),
            "case {} disagrees with its declared policy",
            c["name"]
        );
        assert_eq!(c["spend"].as_bool(), Some(spend));
    }
    let mut all = singles.clone();
    for (i, a) in singles.iter().enumerate() {
        for b in &singles[i + 1..] {
            if [a, b]
                .iter()
                .any(|c| c["verdict"].as_str() == Some("Accepted") && c.get("failure").is_none())
            {
                continue;
            }
            let mut c = a.clone();
            let mut compatible = true;
            for (k, v) in b.as_table().unwrap() {
                if ["name", "verdict", "spend", "rule", "corrupts"].contains(&k.as_str()) {
                    continue;
                }
                if c.get(k).is_some_and(|old| old != v) {
                    compatible = false;
                    break;
                }
                c.as_table_mut().unwrap().insert(k.clone(), v.clone());
            }
            let mut faults = Vec::new();
            for case in [a, b] {
                if let Some(v) = case.get("corrupts").and_then(toml::Value::as_array) {
                    faults.extend(v.clone());
                }
            }
            faults.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
            faults.dedup();
            if faults.iter().any(|v| v.as_str() == Some("unknown-tag"))
                && faults
                    .iter()
                    .any(|v| matches!(v.as_str(), Some("oversized" | "detail-limit")))
            {
                compatible = false;
            }
            if faults.iter().any(|v| v.as_str() == Some("truncated"))
                && faults.iter().any(|v| v.as_str() == Some("trailing"))
            {
                compatible = false;
            }
            if faults.iter().any(|v| v.as_str() == Some("oversized"))
                && c.get("message").and_then(toml::Value::as_str) == Some("Control")
            {
                compatible = false;
            }
            let message = c
                .get("message")
                .and_then(toml::Value::as_str)
                .unwrap_or("Reply");
            let fields = t["message"][message]["fields"].as_array().unwrap();
            if faults.iter().any(|v| v.as_str() == Some("oversized"))
                && !fields
                    .iter()
                    .any(|f| f.as_str().unwrap().ends_with(":bytes"))
            {
                compatible = false;
            }
            if faults.iter().any(|v| v.as_str() == Some("detail-limit"))
                && !fields
                    .iter()
                    .any(|f| f.as_str().unwrap().ends_with(":text"))
            {
                compatible = false;
            }
            if (c.get("typed").and_then(toml::Value::as_bool) == Some(false)
                || flag(&c, "malformed"))
                && message != "Reply"
            {
                compatible = false;
            }
            if faults.iter().any(|v| v.as_str() == Some("enum-tag"))
                && !fields.iter().any(|f| {
                    matches!(
                        f.as_str().unwrap().split_once(':').unwrap().1,
                        "Failure" | "Verdict"
                    )
                })
            {
                compatible = false;
            }
            if c.get("failure").is_some()
                && (!fields.iter().any(|f| f.as_str() == Some("failure:Failure"))
                    || c.get("typed").and_then(toml::Value::as_bool) == Some(false)
                    || faults.iter().any(|v| v.as_str() == Some("enum-tag")))
            {
                compatible = false;
            }
            if !compatible {
                continue;
            }
            c.as_table_mut()
                .unwrap()
                .insert("corrupts".into(), toml::Value::Array(faults));
            c["name"] = format!(
                "{} + {}",
                a["name"].as_str().unwrap(),
                b["name"].as_str().unwrap()
            )
            .into();
            let (verdict, spend, rule) = expected(t, &c);
            c["verdict"] = verdict.into();
            c["spend"] = spend.into();
            c["rule"] = rule.into();
            c.as_table_mut().unwrap().insert("pair".into(), true.into());
            all.push(c);
        }
    }
    toml::Value::Array(all)
}
