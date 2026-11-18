mod adverse;
mod lifecycle;
mod policy;
use std::{env, fs, path::PathBuf};
use toml::Value;
fn strings(v: &Value) -> Vec<&str> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect()
}
fn fields(v: &Value) -> Vec<(&str, &str)> {
    strings(v)
        .into_iter()
        .map(|s| s.split_once(':').unwrap())
        .collect()
}
fn main() {
    for path in [
        "tables/call.toml",
        "src/runtime.rs",
        "src/runtime.js",
        "src/counting.js",
        "adverse.rs",
        "policy.rs",
        "lifecycle.rs",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    let t: Value = fs::read_to_string("tables/call.toml")
        .unwrap()
        .parse()
        .unwrap();
    let p = &t["protocol"];
    let mut rs = format!(
        "pub const VERSION:u16={}; pub const MAX_PAYLOAD:usize={}; pub const MAX_TEXT:usize={};",
        p["version"], p["max_payload"], p["max_text"]
    );
    let mut js = format!(
        "export const VERSION={}, MAX_PAYLOAD={}, MAX_TEXT={};\n",
        p["version"], p["max_payload"], p["max_text"]
    );
    for (name, values) in t["enum"].as_table().unwrap() {
        let names = strings(values);
        rs += &format!(
            "#[derive(Clone,Copy,Debug,PartialEq,Eq,Default)] #[repr(u8)] pub enum {name} {{ {} }}",
            names
                .iter()
                .enumerate()
                .map(|(i, n)| format!("{}{n}={i}", if i == 0 { "#[default]" } else { "" }))
                .collect::<Vec<_>>()
                .join(",")
        );
        rs += &format!("impl {name} {{ pub fn decode(n:u8)->Result<Self,Failure> {{ match n {{ {} _=>Err(Failure::Malformed) }} }} }}", names.iter().enumerate().map(|(i,n)|format!("{i}=>Ok(Self::{n}),")).collect::<String>());
        js += &format!(
            "export const {name}=Object.freeze({});\n",
            serde_json::to_string(
                &names
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (*n, i))
                    .collect::<std::collections::BTreeMap<_, _>>()
            )
            .unwrap()
        );
    }
    rs += "impl Failure {pub fn fix(self)->&'static str {match self {";
    let mut repairs = std::collections::BTreeMap::new();
    for (index, name) in strings(&t["enum"]["Failure"]).iter().enumerate() {
        let fix = t["repair"][name]
            .as_str()
            .expect("every failure names its repair");
        rs += &format!("Self::{name}=>{fix:?},");
        repairs.insert(index.to_string(), fix);
    }
    rs += "}}}";
    rs += &format!(
        "impl Failure {{fn retires(self)->bool {{matches!(self,{})}}}}",
        strings(&p["retiring_failures"])
            .iter()
            .map(|n| format!("Self::{n}"))
            .collect::<Vec<_>>()
            .join("|")
    );
    js += &format!(
        "const retiringFailures=[{}];\n",
        strings(&p["retiring_failures"])
            .iter()
            .map(|n| format!("Failure.{n}"))
            .collect::<Vec<_>>()
            .join(",")
    );

    js += &format!(
        "export const repairs=Object.freeze({});\n",
        serde_json::to_string(&repairs).unwrap()
    );
    rs += "fn framing(f:Failure)->Decision {let verdict=match f {";
    let mut refusals = std::collections::BTreeMap::new();
    for (failure, verdict) in t["read_refusal"].as_table().unwrap() {
        let verdict = verdict.as_str().unwrap();
        rs += &format!("Failure::{failure}=>Verdict::{verdict},");
        let code = strings(&t["enum"]["Failure"])
            .iter()
            .position(|n| n == failure)
            .unwrap();
        let answer = strings(&t["enum"]["Verdict"])
            .iter()
            .position(|n| *n == verdict)
            .unwrap();
        refusals.insert(code, answer);
    }
    rs +=
        "other=>panic!(\"unexpected framing failure: {other:?}\")};Decision{verdict,spend:false}}";
    js += &format!(
        "const readRefusals=Object.freeze({});\n",
        serde_json::to_string(&refusals).unwrap()
    );
    for (name, state) in t["state"].as_table().unwrap() {
        rs += &format!("#[derive(Clone,Copy,Debug,Default)] pub struct {name}{{");
        for (n, ty) in fields(&state["fields"]) {
            rs += &format!("pub {n}:{ty},");
        }
        rs += "}";
    }
    let envelope = fields(&t["envelope"]["fields"]);
    rs += "#[derive(Clone,Debug,PartialEq,Eq)] pub struct Envelope {";
    for (n, ty) in &envelope {
        rs += &format!("pub {n}:{ty},");
    }
    rs += "} #[derive(Clone,Debug,PartialEq,Eq)] pub enum Message {";
    let messages = t["message"].as_table().unwrap();
    let ty = |s| match s {
        "text" => "String",
        "bytes" => "Vec<u8>",
        s => s,
    };
    for (name, m) in messages {
        rs += &format!(
            "{name} {{ {} }},",
            fields(&m["fields"])
                .iter()
                .map(|(n, t)| format!("{n}:{},", ty(t)))
                .collect::<String>()
        );
    }
    rs += "} impl Message { pub fn kind(&self)->u8 { match self {";
    for (name, m) in messages {
        rs += &format!("Self::{name}{{..}}=>{},", m["id"]);
    }
    rs += "}}} pub fn write(frame:&Frame,work:&mut Work)->Result<Vec<u8>,Failure> { validate(frame)?; let mut w=Writer{out:Vec::new(),work}; let e=&frame.envelope;";
    for (n, t) in &envelope {
        rs += &format!("w.{t}(e.{n});");
    }
    rs += "w.u8(frame.message.kind()); match &frame.message {";
    for (name, m) in messages {
        let f = fields(&m["fields"]);
        rs += &format!(
            "Message::{name}{{ {} }}=>{{",
            f.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(",")
        );
        for (n, t) in f {
            rs += &match t {
                "text" => format!("w.text({n})?;"),
                "bytes" => format!("w.bytes({n})?;"),
                _ => format!("w.u8(*{n} as u8);"),
            };
        }
        rs += "},";
    }
    rs += "} Ok(w.out) } pub fn read(input:&[u8],work:&mut Work)->Result<Frame,Failure> { preflight(input,work)?; let mut r=Reader{input,at:0,work}; let envelope=Envelope {";
    for (n, t) in &envelope {
        rs += &format!("{n}:r.{t}()?,");
    }
    rs += "}; if envelope.version!=VERSION {return Err(Failure::VersionDisagreement)} let message=match r.u8()? {";
    for (name, m) in messages {
        rs += &format!("{}=>Message::{name}{{", m["id"]);
        for (n, t) in fields(&m["fields"]) {
            rs += &format!(
                "{n}:{},",
                match t {
                    "text" => "r.text()?".into(),
                    "bytes" => "r.bytes()?".into(),
                    _ => format!("{t}::decode(r.u8()?)?"),
                }
            );
        }
        rs += "},";
    }
    rs += "_=>return Err(Failure::Malformed)}; let frame=Frame{envelope,message}; validate(&frame)?; Ok(frame) }";
    rs += "fn validate(frame:&Frame)->Result<(),Failure>{";
    for (name, m) in messages {
        if m.get("zero_correlation").and_then(Value::as_bool) == Some(true) {
            rs += &format!("if matches!(frame.message,Message::{name}{{..}})&&frame.envelope.correlation!=0 {{return Err(Failure::Malformed)}}");
        }
    }
    rs += "Ok(())}";
    let layout = messages
        .iter()
        .map(|(n, m)| {
            (
                m["id"].to_string(),
                serde_json::json!({"name":n,"fields":strings(&m["fields"]),"zero_correlation":m.get("zero_correlation").and_then(Value::as_bool).unwrap_or(false)}),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    js += &format!(
        "export const layout=Object.freeze(Object.fromEntries(Object.entries({}).map(([key,row])=>[key,Object.freeze({{...row,fields:Object.freeze(row.fields)}})])));\n",
        serde_json::to_string(&layout).unwrap()
    );
    js += &format!(
        "const envelope={};\n",
        serde_json::to_string(&strings(&t["envelope"]["fields"])).unwrap()
    );
    rs += "/// Match a successfully read frame; typed is the page door plan-type check.\n#[allow(unused_parens)] fn admitted(table:&mut impl Outstanding,c:Context,m:&Frame,typed:bool)->(Decision,Option<Entry>) { let entry=table.lookup(m.envelope.correlation); let e=entry.unwrap_or_default(); let kind=m.message.kind();";
    js += "function admitted(table,c,m,typed,work) { const entry=table.get(m.envelope.correlation); const e=entry??{session:0n,generation:0n,carrier_generation:0n,owner:Owner.Active,phase:Phase.Live,signature:0n}; const kind=m.kind;\n";
    for rule in t["match"].as_array().unwrap() {
        let expr = policy::emit(&t, &rule["test"], false);
        let verdict = rule["verdict"].as_str().unwrap();
        let spend = rule.get("spend").and_then(Value::as_bool).unwrap_or(false);
        rs += &format!(
            "if {expr} {{return (Decision{{verdict:Verdict::{verdict},spend:{spend}}},entry)}}\n"
        );
        let expr = policy::emit(&t, &rule["test"], true);
        js += &format!(
            "if ({expr}) return {{decision:{{verdict:Verdict.{verdict},spend:{spend}}},entry}};\n"
        );
    }
    rs += "unreachable!() } pub fn matching(table:&mut impl Outstanding,c:Context,m:&Frame,typed:bool)->Decision {admitted(table,c,m,typed).0}";
    js += "throw Error('missing match rule'); }\nexport function matching(table,c,m,typed,work) {return admitted(table,c,m,typed,work).decision;}\n";
    rs += "fn value_decision(typed:bool)->Decision {if typed {";
    js += "function valueDecision(typed){if(typed){return ";
    for name in ["accept", "wrong_type"] {
        let row = t["match"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["when"].as_str() == Some(name))
            .unwrap();
        let verdict = row["verdict"].as_str().unwrap();
        let spend = row.get("spend").and_then(Value::as_bool).unwrap_or(false);
        rs += &format!("Decision{{verdict:Verdict::{verdict},spend:{spend}}}");
        js += &format!("{{verdict:Verdict.{verdict},spend:{spend}}}");
        rs += if name == "accept" { "}else{" } else { "}}" };
        js += if name == "accept" {
            ";}else{return "
        } else {
            ";}}\n"
        };
    }
    let (framing_rs, framing_js) = adverse::framing(&t);
    rs += &framing_rs;
    js += &framing_js;
    let (lifecycle_rs, lifecycle_js) = lifecycle::generate(&t);
    rs += &fs::read_to_string("src/runtime.rs").unwrap();
    rs += &lifecycle_rs;
    let runtime_js = fs::read_to_string("src/runtime.js").unwrap();
    js += &adverse::attach(&runtime_js, "/*lifecycle*/", &lifecycle_js).unwrap();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut samples = "fn specimens()->Vec<Frame> {vec![".to_string();
    for (name, m) in messages {
        let correlation = if m.get("zero_correlation").and_then(Value::as_bool) == Some(true) {
            0
        } else {
            17
        };
        samples += &format!("Frame{{envelope:Envelope{{version:VERSION,session:u64::MAX,generation:9,correlation:{correlation}}},message:Message::{name}{{");
        for (n, t) in fields(&m["fields"]) {
            samples += &format!(
                "{n}:{},",
                match t {
                    "text" => "\"query\\0π\\u{feff}\".into()".into(),
                    "bytes" => "vec![0,1,127,128,255]".into(),
                    _ => format!("{t}::decode(0).unwrap()"),
                }
            );
        }
        samples += "}},";
    }
    samples += "]}";
    fs::write(
        out.join("cases.json"),
        serde_json::to_string(&adverse::cases(&t)).unwrap(),
    )
    .unwrap();
    fs::write(
        out.join("lifecycle.json"),
        serde_json::to_string(&lifecycle::cases(&t)).unwrap(),
    )
    .unwrap();
    fs::write(out.join("samples.rs"), samples).unwrap();
    fs::write(out.join("wire.rs"), rs).unwrap();
    fs::write(out.join("wire.mjs"), adverse::script(&js, false).unwrap()).unwrap();
    fs::write(
        out.join("wire.dev.mjs"),
        adverse::script(&js, true).unwrap(),
    )
    .unwrap();
}
