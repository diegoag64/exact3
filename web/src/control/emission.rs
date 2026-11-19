use std::borrow::Cow;

const AUDIT: bool = option_env!("EXACT_CONTROL_AUDIT").is_some();
pub(crate) const VALUE: &str = if AUDIT { "/*control*/value" } else { "value" };
pub(crate) const PAYLOAD: &str = if AUDIT {
    "e.target./*control*/value"
} else {
    "e.target.value"
};
pub(crate) const CHECKED: &str = if AUDIT {
    "e.target./*control*/checked"
} else {
    "e.target.checked"
};
pub(crate) const NUMBER: &str = if AUDIT {
    "controlNumber(e.target./*control*/value,e.target.step,e.target.min,e.target.max)"
} else {
    "controlNumber(e.target.value,e.target.step,e.target.min,e.target.max)"
};
pub(crate) const CONTROL: &str = if AUDIT {
    "e.target.type==='checkbox'?e.target./*control*/checked:e.target.type==='range'?Number(e.target./*control*/value):e.target./*control*/value"
} else {
    "e.target.type==='checkbox'?e.target.checked:e.target.type==='range'?Number(e.target.value):e.target.value"
};

pub(crate) fn owned(template: &'static str) -> Cow<'static, str> {
    if !AUDIT {
        return template.into();
    }
    let mut chunks = template.split('.');
    let mut out = chunks.next().unwrap_or_default().to_owned();
    for chunk in chunks {
        let property = chunk
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next();
        out.push('.');
        if matches!(property, Some("value" | "checked" | "selectedIndex")) {
            out.push_str("/*control*/");
        }
        out.push_str(chunk);
    }
    out.into()
}

pub(crate) fn routed_payload(index: u32, body: &str) -> String {
    format!("{{const p{index}={PAYLOAD};{body}}}")
}

pub(crate) fn binding_changed(node: u32, value: &str) -> String {
    format!("if(!n{node}.composing&&n{node}.{VALUE}!=={value})n{node}.{VALUE}={value};")
}

pub(crate) fn event_ended() -> Cow<'static, str> {
    owned("function repair(node){if(node.model!==undefined&&!node.composing&&!node._eventComposing&&node.value!==node.model)node.value=node.model;}")
}

pub(crate) fn platform_ended() -> Cow<'static, str> {
    owned(include_str!("row-input.js"))
}

pub(crate) fn row_runtime() -> String {
    let binding = format!("if(name==='value'){{node.model=String(value);if(!node.composing&&node.{VALUE}!==node.model)node.{VALUE}=node.model;}}else ");
    [
        platform_ended().as_ref(),
        include_str!("../mutation-dom.js").trim_end(),
        &binding,
        include_str!("../mutation-dom-tail.js"),
    ]
    .concat()
}

pub(crate) fn activate_direct(node: Option<u32>) -> Cow<'static, str> {
    match node {
        Some(node) => format!("n{node}.onbeforeinput=()=>{{n{node}.ending=false}};n{node}.addEventListener('compositionstart',()=>{{n{node}.ending=false;n{node}.composing=true}});n{node}.addEventListener('compositionend',e=>{{n{node}.composing=false;n{node}.oninput(e);n{node}.ending=true}});n{node}.oninput=e=>{{if(e.isComposing||n{node}.composing)return;e.stopPropagation();").into(),
        None => "function input(n,run){n.onbeforeinput=()=>{n.ending=false};n.addEventListener('compositionstart',()=>{n.ending=false;n.composing=true});n.addEventListener('compositionend',e=>{n.composing=false;n.oninput(e);n.ending=true});n.oninput=e=>{if(e.isComposing||n.composing)return;e.stopPropagation();run(e)}}".into(),
    }
}
