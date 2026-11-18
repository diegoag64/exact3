/// Every generation hook has exactly one declared location, including release removal.
pub fn script(source: &str, counted: bool) -> Result<String, String> {
    let mut out = source.to_string();
    for (anchor, code, release) in [
        (
            "/*primitives*/",
            include_str!("src/counting.js"),
            "export const Entries=Storage;",
        ),
        (
            "/*read-view*/",
            "if(type==='bytes')part=tracked(part,work,'payload_read');",
            "",
        ),
        ("/*read-result*/", "for(const f of spec.fields){const [n,t]=f.split(':');if(t==='bytes')m[n]=m[n][copied]??m[n];}", ""),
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
        out = attach(&out, anchor, if counted { code } else { release })?;
    }
    Ok(out)
}

pub fn attach(source: &str, anchor: &str, code: &str) -> Result<String, String> {
    let count = source.matches(anchor).count();
    if count != 1 {
        return Err(format!(
            "{anchor}: expected one hook, found {count}; restore its declared location"
        ));
    }
    Ok(source.replace(anchor, code))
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
        .find(|r| super::policy::evaluate(t, c, &r["test"]) != 0)
        .unwrap();
    (
        row["verdict"].as_str().unwrap().into(),
        super::policy::flag(row, "spend"),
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
                || super::policy::flag(&c, "malformed"))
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
