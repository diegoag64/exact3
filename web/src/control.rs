//! Publication of control reads and writes (LLP 1172.011.000).
use crate::control_emission::{event_ended, owned, platform_ended, VALUE};
use crate::plan::Plan;
use crate::projection::{
    nodes::{bound_value, needs_control, reads_control},
    props,
};
use exact_kernel::{NodeType, PropId};
use exact_plan::{ArmsId, EventKind::Change, NodesId};
use std::collections::BTreeSet;

#[derive(Default, serde::Serialize)]
pub(crate) struct Needs {
    controls: Vec<(usize, Vec<&'static str>)>,
    pub(crate) union: BTreeSet<&'static str>,
}

/// Model parts selected by each managed control and their per-document union.
pub(crate) fn needs(plan: &Plan) -> Needs {
    let turns = !plan.handlers.is_empty()
        || !plan.resources.is_empty()
        || !plan.timers.is_empty()
        || !plan.mutations.is_empty()
        || (crate::routes::enabled(plan) && crate::routes::stateful(plan));
    let mut needs = Needs::default();
    for (site, node) in plan.nodes.iter().enumerate() {
        let (text, kind) = match NodeType::from_wire(node.node_type) {
            Some(NodeType::TextInput) => (true, None),
            Some(NodeType::Control) => (false, props::literal(plan, site, PropId::Type)),
            _ => continue,
        };
        const DISCRETE: &[&str] = &["checkbox", "range", "select", "switch"];
        let discrete = kind.as_deref().is_some_and(|name| DISCRETE.contains(&name));
        if !text && !discrete {
            continue;
        }
        let bound = bound_value(plan, &node);
        let reader = reads_control(plan, &node);
        let is_change = |id| plan.handler(id).event == Change;
        let change = node.handlers.iter().any(is_change);
        let gesture = matches!(kind.as_deref(), Some("range" | "select"));
        let parts: Vec<_> = [
            ("cancel", gesture && change),
            ("composition", text && reader && turns),
            ("early", reader),
            ("hold", text && reader && turns),
            ("offer", change),
            ("readonly", bound && text && !reader),
            ("reset", bound && inside_form(plan, node.parent, node.arm)),
            ("settle", !node.handlers.is_empty()),
            ("unread", bound && discrete && !reader),
            ("writer", bound && turns),
        ]
        .into_iter()
        .filter_map(|(name, selected)| selected.then_some(name))
        .collect();
        if !parts.is_empty() {
            needs.union.extend(parts.iter().copied());
            needs.controls.push((site, parts));
        }
    }
    needs
}

fn inside_form(plan: &Plan, parent: Option<NodesId>, arm: Option<ArmsId>) -> bool {
    if let Some(id) = parent {
        let node = plan.node(id);
        props::literal(plan, id.0 as usize, PropId::SemanticTag).as_deref() == Some("form")
            || inside_form(plan, node.parent, node.arm)
    } else if let Some(id) = arm {
        let region = plan.region(plan.arm(id).region);
        inside_form(plan, region.parent, region.arm)
    } else {
        false
    }
}

#[derive(Default)]
pub(crate) struct Hooks {
    selected: bool,
    pub(crate) unread: bool,
    checked: bool,
    range: bool,
    select: bool,
    readers: bool,
    text: bool,
    numeric: bool,
}

pub(crate) fn activate(plan: &Plan, page: &mut crate::projection::Page) -> Result<(), String> {
    let Some(hooks) = &page.control_hooks else {
        return Hooks::for_plan(plan).require_row();
    };
    page.activation
        .insert_str(crate::expr::SCRIPT_START.len(), &hooks.activation()?);
    Ok(())
}

impl Hooks {
    pub(crate) fn for_plan(plan: &Plan) -> Self {
        let mut hooks = Self::default();
        for (site, node) in plan.nodes.iter().enumerate() {
            hooks.text |= node.node_type == NodeType::TextInput as u8;
            if !needs_control(plan, site, &node) {
                continue;
            }
            let reads = reads_control(plan, &node);
            hooks.selected = true;
            hooks.unread |= !reads;
            hooks.readers |= !node.handlers.is_empty();
            match props::literal(plan, site, PropId::Type).as_deref() {
                Some("checkbox") => hooks.checked = true,
                Some("range") => {
                    hooks.range = true;
                    hooks.numeric |= reads;
                }
                Some("select") => hooks.select = true,
                _ => {}
            }
        }
        hooks
    }

    fn activation(&self) -> Result<String, String> {
        if !self.selected {
            return Ok(String::new());
        }
        const TEXT_RUN: &str =
            "function controlRun(n,e,run){try{return run(e)}finally{controlRepair(n)}}";
        const CHOOSE: &str = "if(n.localName==='select'){if(n._control)controlSelect(n);return;}";
        const CHECKED: &str =
            "if(n.checkedModel!==undefined&&n.checked!==n.checkedModel)n.checked=n.checkedModel;";
        const PAINTED: &str = "(n.type==='range'?(n._painted??n.model):n.model)";
        let numeric = include(self.numeric, include_str!("range-number.js"));
        let mut observation = if self.readers {
            owned(include_str!("controls.js")).into_owned()
        } else {
            include(self.text, TEXT_RUN).into()
        };
        if self.numeric {
            hook(&mut observation, RANGE_BOUNDS)?;
        }
        let select = owned(include(self.select, include_str!("select.js")));
        let choose = include(self.select, CHOOSE);
        let checked = owned(include(self.checked, CHECKED));
        let value = if self.range { PAINTED } else { "n.model" };
        Ok(format!("{numeric}{observation}{select}function controlRepair(n){{if(n._clickReading)return;{choose}{checked}if(n.model!==undefined&&!n.composing&&!n._eventComposing&&n.{VALUE}!=={value})n.{VALUE}={value};}}"))
    }

    pub(crate) fn mount(&self) -> &'static str {
        include(self.unread, include_str!("control-dirty.js"))
    }

    pub(crate) fn flush(&self) -> &'static str {
        include(self.unread, "controlFlush();")
    }

    pub(crate) fn platform_ended(&self, mut runtime: String) -> Result<String, String> {
        if self.unread {
            hook(&mut runtime, FLUSH)?;
        }
        if self.selected {
            hook(&mut runtime, SNAPSHOT)?;
        }
        Ok(runtime)
    }

    fn require_row(&self) -> Result<(), String> {
        let name = if self.checked {
            CHECKED_MODEL.2
        } else {
            COMPOSITION
        };
        self.selected.then(|| missing(name)).map_or(Ok(()), Err)
    }

    pub(crate) fn binding_changed(&self, mut dom: String, retire: &str) -> Result<String, String> {
        if self.selected {
            row_controls(&mut dom, self)?;
        }
        if self.select {
            hook(&mut dom, DEFER_SELECT)?;
            hook(&mut dom, INVALIDATE_OPTION)?;
        }
        if self.select || !retire.is_empty() {
            let removal = if self.readers { RETIRE.1 } else { RETIRE.0 };
            let drop = include(self.readers, "controlDrop(node);");
            let clear = include(
                self.select,
                "if(parent.localName==='select')parent._choices=null;",
            );
            let invalidation =
                format!("for(const node of old.values()){{{clear}{drop}{retire}node.remove();}}");
            let name = if self.select {
                "option removal invalidation"
            } else {
                "mode pin retirement"
            };
            hook(&mut dom, (removal, &invalidation, name))?;
        }
        Ok(dom)
    }
}

type Hook<'a> = (&'a str, &'a str, &'a str);
const COMPOSITION: &str = "control composition ownership";

#[rustfmt::skip]
const RANGE_BOUNDS: Hook<'_> = ("step:n.step", "step:n.step,min:n.min,max:n.max", "range observation bounds");
#[rustfmt::skip]
const FLUSH: Hook<'_> = ("patch(r,prepared);", "patch(r,prepared);controlFlush();", "dirty controlled input publication");
#[rustfmt::skip]
const SNAPSHOT: Hook<'_> = ("addEventListener('pagehide',event=>{", concat!("addEventListener('pagehide',event=>{", include_str!("control-snapshot.js")), "controlled document snapshot");
#[rustfmt::skip]
const DEFER_SELECT: Hook<'_> = ("node.model=String(value);", "node.model=String(value);if(row.tag==='select')continue;", "select value after options");
#[rustfmt::skip]
const INVALIDATE_OPTION: Hook<'_> = ("let node=old.get(row.key);", "let node=old.get(row.key);const select=parent.localName==='select'?parent:node?.parentElement?.localName==='select'?node.parentElement:null;if(select&&(!node||node._row?.attrs.value!==row.attrs.value||node._row?.text!==row.text||node._row?.attrs.disabled!==row.attrs.disabled||node!==cursor))select._choices=null;", "option value invalidation");
#[rustfmt::skip]
const CHECKED_MODEL: Hook<'_> = ("if(name==='value'){", "if(name==='checked'&&row.control){node.checkedModel=value!==null;if(!node._clickReading&&node.checked!==node.checkedModel)node.checked=node.checkedModel;}else if(name==='value'){", "controlled checked property");
#[rustfmt::skip]
const RETIRE: Hook<'_> = ("for(const node of old.values())node.remove();", "for(const node of old.values()){controlDrop(node);node.remove();}", "control observation retirement");
#[rustfmt::skip]
const ATTACHMENTS: &[Hook<'_>] = &[
    ("if(row.tag==='input'", "if((row.tag==='input'||row.tag==='select')&&!row.event&&!row.events", "control input attachment"),
    ("if(row.tag!=='input')", "if(row.tag!=='input'&&row.tag!=='select'||row.event?.[0]==='click')", "control click attachment"),
];
#[rustfmt::skip]
const DOOR: Hook<'_> = ("node._press(e)", "controlRun(node,e,e=>node._press(e))", "control activation door");

fn include(needed: bool, script: &'static str) -> &'static str {
    needed.then_some(script).unwrap_or_default()
}

fn missing(name: &str) -> String {
    format!("{name} needs exactly one hook; restore its runtime anchor")
}

fn hook(text: &mut String, (from, to, name): Hook<'_>) -> Result<(), String> {
    *text = crate::active::events::replace_once(text, from, to).map_err(|_| missing(name))?;
    Ok(())
}

// The row patcher paints all of its accepted properties before settling the origin.
fn row_controls(html: &mut String, controls: &Hooks) -> Result<(), String> {
    use crate::active::events::{replace_once, INPUT_RUNTIME};
    if controls.checked {
        let (from, to, name) = CHECKED_MODEL;
        hook(html, (from, &owned(to), name))?;
    }
    let previous =
        format!("if(!node.composing&&node.{VALUE}!==node.model)node.{VALUE}=node.model;");
    let range = format!("if(node.type==='range')node._painted=node.{VALUE};");
    let painted = if controls.range { range.as_str() } else { "" };
    let update = format!("if(!node.composing&&!node._eventComposing&&node.{VALUE}!==node.model)node.{VALUE}=node.model;{painted}");
    hook(html, (&previous, &update, COMPOSITION))?;

    if html.contains("repair(node);") || html.contains("&&repair(n)") {
        const REPAIR: &str = "function repair(node){if(!node._control)controlRepair(node)}";
        hook(html, (&event_ended(), REPAIR, "cached control repair"))?;
    }
    let has_editor = html.contains("function input(node){");
    if has_editor || html.contains("input(node);") {
        let listener = if controls.text {
            "if(row.control){if(row.press)node.oninput=e=>{node._door(e)};}else input(node);"
        } else {
            "if(row.control&&row.press)node.oninput=e=>{node._door(e)};"
        };
        hook(html, ("input(node);", listener, "native input listener"))?;
    }
    if has_editor && !controls.text {
        hook(html, (&platform_ended(), "", "unused editor input"))?;
    }
    if html.contains(INPUT_RUNTIME) {
        const NATIVE: &str = "if(row.event[0]==='input'){n.addEventListener('input',run);return;}";
        let input = if controls.text {
            replace_once(INPUT_RUNTIME, "if(row.event[0]==='input'){", "if(row.event[0]==='input'){if(n._control){n.addEventListener('input',run);return;}")?
        } else {
            NATIVE.into()
        };
        hook(html, (INPUT_RUNTIME, &input, "native event listener"))?;
    }
    for &attachment in ATTACHMENTS {
        hook(html, attachment)?;
    }
    if controls.readers {
        hook(html, RETIRE)?;
    }
    let repair_origin = controls.readers || controls.text;
    if repair_origin {
        hook(html, DOOR)?;
    }
    let listen = include(controls.readers, "controlListen(node,row);");
    let children =
        format!("node._control=row.control;controlRepair(node);{listen}node._press=row.press;");
    hook(
        html,
        ("node._press=row.press;", &children, "control children"),
    )?;
    if repair_origin && html.contains("function attachEvent(") {
        let call = if html.contains("n._events[id](e)") {
            "n._events[id](e)"
        } else {
            "n._eventRun(e)"
        };
        let callback = format!("controlRun(n,e,e=>{call})");
        hook(html, (call, &callback, "control event"))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "control_hooks_tests.rs"]
mod tests;
