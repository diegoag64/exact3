//! Window setters publish at the same commit point as retained pin boundaries.
use crate::{active::events::replace_once as hook, mode, plan::Plan, resource::quote};
use exact_plan::{
    EventKind, HandlersId,
    Opcode::{Command, Return, Str},
    StrId,
};
use exact_runner::{bridge, Runner};

pub(crate) fn enabled(plan: &Plan) -> bool {
    crate::commands::selected(plan).window
}

pub(crate) fn initial(plan: &Plan, runner: &Runner<()>) -> String {
    if !enabled(plan) {
        return String::new();
    }
    let modes = runner.modes();
    let words = modes.iter().map(|(axis, value)| format!("{axis}={value}"));
    words.collect::<Vec<_>>().join(" ")
}

pub(crate) fn attribute(words: &str) -> String {
    if words.is_empty() {
        return String::new();
    }
    format!(" data-exact-mode=\"{}\"", crate::projection::escape(words))
}

// A pin on the only axis covers the entire window tuple.
pub(crate) fn floating_pins(plan: &Plan) -> bool {
    enabled(plan) && plan.axes.len() > 1
}

pub(crate) fn varies<T>(plan: &Plan, pins: &[T]) -> bool {
    enabled(plan) && (pins.is_empty() || floating_pins(plan))
}

pub(crate) fn setter(plan: &Plan, axis: &str, value: &str) -> String {
    let text = |js| serde_json::from_str::<String>(js).ok();
    if let Some(tuple) = text(axis)
        .zip(text(value))
        .and_then(|(a, v)| literal_tuple(plan, &a, &v))
    {
        return format!("modeDraft={};", quote(&mode::words(plan, tuple).join(" ")));
    }
    plan.facts.dynamic_setter.set(true);
    format!("setMode({axis},{value});")
}

fn literal_tuple(plan: &Plan, axis: &str, value: &str) -> Option<u32> {
    (plan.axes.len() == 1)
        .then(|| exact_runner::runner::window_with(plan, 0, &[(axis, value)]))
        .flatten()
}

pub(crate) fn runtime(plan: &Plan, initial: &str, fragment: bool, pins: bool) -> String {
    if !enabled(plan) {
        return String::new();
    }
    let validate = plan.facts.dynamic_setter.get();
    let mut js = format!("let modeTuple={},modeDraft=modeTuple;", quote(initial));
    if validate || pins || fragment {
        let words: Vec<_> = (0..bridge::tuples(plan))
            .map(|id| mode::words(plan, id).join(" "))
            .collect();
        let table = serde_json::to_string(&words)
            .unwrap()
            .replace('<', "\\u003c");
        js.push_str(&format!("const modeWords={table};"));
    }
    let selected = |yes, code| if yes { code } else { "" };
    js.push_str(selected(fragment, "const storedMode=r.dataset.exactMode;if(modeWords.includes(storedMode))modeTuple=modeDraft=storedMode;else r.dataset.exactMode=modeTuple;"));
    js.push_str(selected(validate, include_str!("window-mode.js")));
    let paint = if pins {
        js.push_str(&format!(
            "function paintMode(node,word){{{}}}\n",
            mode::paint("node", "word", "")
        ));
        js.push_str(include_str!("window-pins.js"));
        "paintMode(r,modeTuple=modeDraft);paintModePins();"
    } else {
        "r.setAttribute('data-exact-mode',modeTuple=modeDraft);"
    };
    js + &format!("function publishMode(){{if(modeDraft!==modeTuple){{{paint}}}}}")
}

pub(crate) fn turn(plan: &Plan, source: String, route: &str) -> Result<String, String> {
    if !enabled(plan) {
        return Ok(source);
    }
    let undo = "function putBack(saved){";
    let source = hook(&source, undo, &format!("{undo}modeDraft=modeTuple;"))?;
    let commit = format!("function commitView(){{patch(r,prepared);{route}");
    let original = format!("{commit}}}");
    let publish = format!("{commit}publishMode();}}");
    hook(&source, &original, &publish)
}

#[rustfmt::skip]
pub(crate) fn dom(plan: &Plan, mut source: String) -> Result<String, String> {
    for (selected, anchor, replacement) in [
        (crate::resource::sources::platforms(plan), "node.remove();old.delete(key);", "dropPins(node);node.remove();old.delete(key);"),
        (crate::viewport_list::enabled(plan), "viewportNodes(this,node=>node.remove());", "viewportNodes(this,node=>{dropPins(node);node.remove();});"),
    ] {
        if selected {
            source = hook(&source, anchor, replacement)?;
        }
    }
    Ok(source)
}

/// A press with only one whole-tuple assignment needs no view transaction.
pub(crate) fn bare(plan: &Plan) -> Option<u32> {
    if plan.axes.len() != 1
        || plan.router.is_some()
        || plan.handlers.len() != 1
        || !plan.regions.is_empty()
        || crate::resource::ordinary_live(plan)
        || plan.bindings.iter().any(|b| mode::pin(&b))
    {
        return None;
    }
    let h = plan.handler(HandlersId(0));
    if h.event != EventKind::Press || h.args.len != 0 {
        return None;
    }
    let ops: Vec<_> = exact_runner::vm::instructions(plan.code(plan.action(h.action).body))
        .map(Result::unwrap)
        .filter(|i| i.op != Return)
        .map(|i| (i.op, i.args))
        .collect();
    let text = |id| plan.str(StrId(id as u32));
    match ops.as_slice() {
        [(Str, [axis, ..]), (Str, [value, ..]), (Command, [name, 2, ..])]
            if text(*name) == "setMode" =>
        {
            literal_tuple(plan, text(*axis), text(*value))
        }
        _ => None,
    }
}

pub(crate) fn bare_script(plan: &Plan, tuple: u32, initial: &str) -> String {
    let word = mode::words(plan, tuple).join(" ");
    if word == initial {
        return String::new();
    }
    format!(
        r#"<script>(r=>r.querySelector("[data-m]").addEventListener("click",()=>r.setAttribute("data-exact-mode",{}),{{once:true}}))(document.body)</script>"#,
        quote(&word)
    )
}
