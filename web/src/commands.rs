//! Browser commands validate their declared target before a turn commits.
use crate::plan::Plan;
use exact_plan::{Code, Opcode};

const ROWS: &[(&str, &str)] = &[("showModal", "dialog")];
const HELPER: &str = "let dialogCommands=[],dialogEffects=[];function prepareDialogs(){dialogEffects=dialogCommands.map(id=>{const e=[...r.querySelectorAll('[id]')].find(e=>e.id===id);if(!e||typeof e.showModal!=='function')throw Error('showModal target '+id+' needs a live dialog');return e;});}function releaseDialogs(){for(const e of dialogEffects)if(!e.open)e.showModal();}";

#[derive(Default)]
pub(crate) struct Selection {
    browser: bool,
    dialog: bool,
    pub(crate) focus: bool,
    blur: bool,
    pub(crate) scheme: bool,
    pub window: bool,
}

pub(crate) fn enabled(plan: &Plan) -> bool {
    let selection = selected(plan);
    selection.browser || selection.scheme
}
pub(crate) fn browser(plan: &Plan) -> bool {
    selected(plan).browser
}
pub(crate) fn selected<'a>(plan: &'a Plan) -> &'a Selection {
    plan.facts.commands.get_or_init(|| {
        let mut seen = Selection::default();
        let codes = if plan.facts.cold_region.is_some() {
            crate::regions::codes(plan)
        } else {
            plan.view_handlers()
                .map(|h| plan.action(h.action).body)
                .chain(
                    plan.mutations
                        .iter()
                        .filter_map(|m| m.then.map(|a| plan.action(a).body)),
                )
                .chain(plan.timers.iter().map(|t| plan.action(t.action).body))
                .collect()
        };
        for name in reached(plan, codes) {
            match name {
                "setMode" => seen.window = true,
                "setScheme" => seen.scheme = true,
                _ => {
                    seen.browser = true;
                    seen.dialog |= name == "showModal";
                    seen.focus |= name == "focus";
                    seen.blur |= name == "blur";
                }
            }
        }
        seen
    })
}
fn reached<'a>(plan: &'a Plan, codes: Vec<Code>) -> impl Iterator<Item = &'a str> {
    crate::active::walk(plan, codes)
        .into_iter()
        .filter(|i| i.op == Opcode::Command)
        .map(|i| plan.str(exact_plan::StrId(i.args[0] as u32)))
}
pub(crate) fn lower(
    plan: &Plan,
    name: &str,
    args: &[String],
    site: Option<usize>,
) -> Result<String, String> {
    if name == "setScheme" {
        let [value] = args else {
            return Err("setScheme needs light, dark or system".into());
        };
        return Ok(format!("chooseScheme({value});"));
    }
    if name == "setMode" {
        let [axis, value] = args else {
            return Err("setMode needs an axis and a value".into());
        };
        return Ok(crate::window_mode::setter(plan, axis, value));
    }
    match (name, args) {
        ("focus", [id]) => {
            if let Ok(name) = serde_json::from_str::<String>(id) {
                crate::focus::validate(plan, site, &name)?;
            }
            return Ok(format!("browserCommands.push([focusById,{id},k]);"));
        }
        ("blur", []) => return Ok("browserCommands.push([blurActive]);".into()),
        ("blur", [id]) => return Ok(format!("browserCommands.push([blurActive,{id}]);")),
        ("focus", _) => return Err("browser Command focus needs one element id".into()),
        ("blur", _) => return Err("browser Command blur takes at most one element id".into()),
        _ => {}
    }
    let Some((_, tag)) = ROWS.iter().find(|(command, _)| *command == name) else {
        return Err(format!("browser Command {name} needs its declared web lowering; use a supported browser command"));
    };
    let [argument] = args else {
        return Err(format!("browser Command {name} needs one target id"));
    };
    let target: String = serde_json::from_str(argument)
        .map_err(|_| format!("browser Command {name} needs a constant target id"))?;
    let site = crate::projection::props::target_site(plan, None, &target)?;
    let node = plan.node(exact_plan::NodesId(site as u32));
    let (element, _) = crate::projection::nodes::plan_element(plan, &node)?;
    if element != *tag
        || node.arm.is_some()
        || crate::admission::repeated(plan, node.parent, node.arm)
    {
        return Err(format!(
            "browser Command {name} target {target:?} needs one unconditional {tag} element"
        ));
    }
    Ok(if selected(plan).ordered() {
        format!("browserCommands.push([openBrowserDialog,{argument}]);")
    } else {
        format!("dialogCommands.push({argument});")
    })
}

impl Selection {
    fn ordered(&self) -> bool {
        self.focus || self.blur
    }
}

pub(crate) fn turn_template(plan: &Plan, template: &str) -> Result<String, String> {
    let selection = selected(plan);
    let (begin, prepare, effects) = match (selection.dialog, selection.ordered()) {
        (true, true) => ("", "prepareBrowserDialogs();", ""),
        (true, false) => (
            "dialogCommands=[];",
            "prepareDialogs();",
            "releaseDialogs();",
        ),
        (false, _) => ("", "", ""),
    };
    let mut template = template.to_owned();
    for (marker, code) in [
        ("/*turn.command-begin*/", begin),
        ("/*turn.commands*/", prepare),
        ("/*turn.effects*/", effects),
    ] {
        template = crate::active::events::replace_once(&template, marker, code)?;
    }
    Ok(template)
}

pub(crate) fn wire(plan: &Plan, runtime: String, development: bool) -> Result<String, String> {
    let selection = selected(plan);
    if selection.dialog && plan.facts.cold_region.is_some() {
        return Err("browser Command showModal needs the live dialog transaction".into());
    }
    let mut script = String::new();
    if selection.dialog {
        script.push_str(if selection.ordered() {
            include_str!("focus-dialog.js")
        } else {
            HELPER
        });
    }
    if selection.focus {
        script.push_str(&crate::focus::runtime(development)?);
    }
    if selection.blur {
        script.push_str(include_str!("blur-target.js"));
    }
    if selection.ordered() {
        script.push_str(include_str!("focus-turn.js"));
    }
    script.push_str(&runtime);
    Ok(script)
}

#[derive(Clone)]
pub(crate) struct SchemeCookie {
    pub name: String,
    pub path: Option<String>,
}

pub(crate) fn scheme_path(plan: &Plan) -> Result<Option<String>, String> {
    let mut patterns = plan
        .routes
        .iter()
        .filter(|row| !row.notfound)
        .map(|row| plan.str(row.pattern).split('/').skip(1));
    let Some(first) = patterns.next() else {
        return Ok(None);
    };
    let mut prefix = first
        .take_while(|segment| !segment.is_empty() && !segment.starts_with(':'))
        .collect::<Vec<_>>();
    for pattern in patterns {
        let shared = prefix
            .iter()
            .copied()
            .zip(pattern)
            .take_while(|(left, right)| left == right)
            .count();
        prefix.truncate(shared);
    }
    let path = exact_route::canonical(&format!("/{}", prefix.join("/")));
    if path.contains(';') {
        return Err("setScheme needs an app base path without a cookie attribute delimiter".into());
    }
    Ok(Some(path))
}

pub(crate) fn scheme_head(cookie: Option<&SchemeCookie>) -> String {
    cookie.map_or_else(String::new, |cookie| {
        let name = &cookie.name;
        format!(
            "<style>html{{color-scheme:light dark}}</style><script>(()=>{{try{{const v=document.cookie.match(/(?:^|; ){name}=(light|dark|system)(?:;|$)/)?.[1];if(v&&v!=='system')document.documentElement.style.colorScheme=v;}}catch(error){{console.error('Cannot read the kept scheme',error);}}}})();</script>"
        )
    })
}

pub(crate) fn scheme_turn(
    plan: &Plan,
    mut template: String,
    cookie: Option<&SchemeCookie>,
) -> Result<String, String> {
    let enabled = selected(plan).scheme;
    let cold = plan.facts.cold_region.is_some();
    if cold && enabled {
        template = crate::active::events::replace_once(
            &template,
            "/*scheme.release*/return verdict='Accepted';",
            "verdict='Accepted';/*scheme.release*/return verdict;",
        )?;
    }
    for (marker, code) in [
        (
            "/*scheme.begin*/",
            "const previousScheme=schemeNext;schemeNext=undefined;",
        ),
        ("/*scheme.release*/", "releaseScheme(previousScheme);"),
        ("/*scheme.abort*/", "schemeNext=previousScheme;"),
    ] {
        template = crate::active::events::replace_once(
            &template,
            marker,
            if enabled { code } else { "" },
        )?;
    }
    if !enabled {
        return Ok(template);
    }
    let cookie = cookie.ok_or("setScheme needs the app's document and its scheme cookie")?;
    let key = crate::resource::quote(&format!("{}=", cookie.name));
    let path = cookie.path.as_deref().map_or_else(
        || r"(location.pathname.replace(/(?:\/index\.html|\/)$/,'')||'/')".into(),
        crate::resource::quote,
    );
    Ok(format!(
        "const schemeCookie={key},schemePath={path};{}{template}",
        include_str!("scheme.js")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeded_dialog_command_hooks_refuse_missing_and_duplicate_anchors() {
        let plan=contract::compile("component App\n  action reveal\n    showModal(\"confirm\")\n  view\n    button press=reveal\n      text \"Reveal\"\n").unwrap();
        let plan = crate::plan::Plan::new(&plan);
        let runtime = include_str!("mutation.js");
        assert!(turn_template(&plan, runtime).is_ok());
        for from in [
            "/*turn.command-begin*/",
            "/*turn.commands*/",
            "/*turn.effects*/",
        ] {
            for changed in [
                runtime.replace(from, ""),
                runtime.replace(from, &from.repeat(2)),
            ] {
                assert!(turn_template(&plan, &changed).unwrap_err().contains(from));
            }
        }
    }
    #[test]
    fn dialog_command_helper_stays_under_its_byte_row() {
        fn compressed(source: &str) -> usize {
            let mut output = Vec::new();
            {
                let mut w = brotli::CompressorWriter::new(&mut output, 4096, 11, 22);
                std::io::Write::write_all(&mut w, source.as_bytes()).unwrap();
            }
            output.len()
        }
        let limits: toml::Value = crate::recorded::ratchets();
        let accepts = |source: &str| {
            source.len() <= limits["browser_commands"]["raw"].as_integer().unwrap() as usize
                && compressed(source)
                    <= limits["browser_commands"]["brotli"].as_integer().unwrap() as usize
        };
        println!(
            "browser command helper: raw={} Brotli={}",
            HELPER.len(),
            compressed(HELPER)
        );
        assert!(accepts(HELPER));
        let seed = format!(
            "{HELPER}{}",
            "x".repeat(
                limits["browser_commands"]["raw"].as_integer().unwrap() as usize + 1 - HELPER.len()
            )
        );
        assert!(!accepts(&seed));
    }
    mod acceptance {
        use crate as exact_static_web;
        include!("../tests/dialog_commands.rs");
        include!("../tests/modal_derive.rs");
    }
}
