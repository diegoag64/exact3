//! Pattern documents and their URL projection (LLP 1172.011).
use crate::{
    census::Census,
    diagnostic::{refusal, STATIC},
    projection::Page,
};
use exact_plan::Plan;
use serde_json::json;

pub(crate) fn enabled(plan: &Plan) -> bool {
    plan.router.is_some()
        && (crate::admission::clock::enabled(plan)
            || plan
                .routes
                .iter()
                .any(|r| plan.str(r.pattern).contains(':'))
            || !plan.query_params.is_empty()
            || crate::url_inputs::needed(plan))
}
pub(crate) fn documents(
    plan: &Plan,
    exact_paths: bool,
) -> Result<(Vec<(String, String)>, Vec<u8>), Box<exact_diag::Diagnostic>> {
    let mut documents = vec![];
    let mut rows = vec![];
    for (i, r) in plan.routes.iter().enumerate() {
        let pattern = plan.str(r.pattern);
        if !plan.str(r.pages).is_empty() {
            return Err(refusal(
                STATIC,
                format!("Route {pattern} needs page enumeration"),
                "Use one shell document per route pattern",
            )
            .into());
        }
        if r.notfound {
            if r.render != exact_plan::RenderPolicy::Build && !joined(plan) {
                return Err(refusal(
                    STATIC,
                    "Authored notfound route needs build-time rendering",
                    "Declare notfound with render=build and a static view",
                )
                .into());
            }
            documents.push((format!("/{}",vec!["__exact_notfound";plan.routes.iter().map(|r|plan.str(r.pattern).split('/').count()).max().unwrap()+1].join("/")), "404.html".into()));
            continue;
        }
        let parameter = pattern.split('/').any(|s| s.starts_with(':'));
        if exact_paths && parameter {
            return Err(refusal(
                STATIC,
                format!("Route {pattern} needs a pattern-capable host"),
                "Deploy this publication to a host that reads routes.json",
            )
            .into());
        }
        let document = if parameter {
            format!("routes/{i}.html")
        } else if pattern == "/" {
            "index.html".into()
        } else {
            format!("{}/index.html", pattern.trim_matches('/'))
        };
        let sample = pattern
            .split('/')
            .map(|s| {
                if s.starts_with(':') {
                    "__exact_param"
                } else {
                    s
                }
            })
            .collect::<Vec<_>>()
            .join("/");
        if !parameter && pattern != "/" {
            let escaped = pattern
                .bytes()
                .map(|b| {
                    if b == b'/' {
                        "/".into()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect::<String>();
            rows.push(
                json!({"pattern":escaped,"document":document,"status":308,"redirect":pattern}),
            );
        }
        documents.push((sample, document.clone()));
        rows.push(json!({"pattern":pattern,"document":document}));
    }
    Ok((documents, serde_json::to_vec(&rows).unwrap()))
}
pub(crate) fn prelude(plan: &Plan) -> String {
    let mut names = vec![];
    for r in &plan.routes {
        for name in plan
            .str(r.pattern)
            .split('/')
            .filter_map(|p| p.strip_prefix(':'))
        {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    let rows=plan.routes.iter().map(|r|{
        let parts:Vec<&str>=if r.notfound || plan.str(r.pattern)=="/"{vec![]}else{plan.str(r.pattern).trim_start_matches('/').split('/').collect()};
        // A literal is printed in the engine's spelling, written only where it differs from the pattern.
        let spell:Vec<String>=parts.iter().map(|p|if p.starts_with(':'){(*p).into()}else{exact_route::canonical(&format!("/{p}"))[1..].into()}).collect();
        let mut row=json!({"name":plan.str(r.name),"parts":parts,"parent":r.parent.map(|p|p.0),"notfound":r.notfound});
        if spell.iter().zip(&parts).any(|(a,b)|a!=b){row["spell"]=json!(spell);}
        row}).collect::<Vec<_>>();
    let data = json!({"routeRows":rows,"paramNames":names,"queryNames":plan.query_params.iter().map(|q|plan.str(q.name)).collect::<Vec<_>>()});
    const COVERED: &str = "document.head.insertAdjacentHTML('beforeend','<style>[inert]{visibility:hidden}</style>');";
    format!(
        "{}const {{routeRows,paramNames,queryNames}}={};{}",
        ["", COVERED][joined(plan) as usize],
        data.to_string().replace('<', "\\u003c"),
        include_str!("route-url.js")
    )
}

/// Whether a document's URL can differ from the one the build settled: a pattern with a parameter,
/// the not-found page, a declared query or a location read. Any other stateless document ships no script.
pub(crate) fn varies(plan: &Plan, sample: &str) -> bool {
    stateful(plan) || sample.contains("__exact_") || !plan.query_params.is_empty() || crate::url_inputs::needed(plan)
}
pub(crate) fn stateful(plan: &Plan) -> bool {
    crate::admission::clock::enabled(plan)
        || joined(plan)
        || (!plan.handlers.is_empty()
            && plan.resources.len() == 1
            && plan.mutations.len() == 1
            && plan.type_(plan.resources[0].ty).kind == exact_plan::TypeKind::Record)
}
pub(crate) fn admit(plan: &Plan) -> Result<(), Box<exact_diag::Diagnostic>> {
    if !stateful(plan) && (!plan.resources.is_empty() || !plan.mutations.is_empty() || !plan.handlers.is_empty() || plan.slots.len() != 1) {
        return Err(refusal(
            STATIC,
            "Routed state needs visit-owned history and retirement lowering",
            "Keep this route awaited until the emitted movement and cancellation comparison passes",
        )
        .into());
    }
    if plan
        .routes
        .iter()
        .filter(|r| !r.notfound && r.parent.is_none())
        .count()
        != 1
    {
        return Err(refusal(
            STATIC,
            "URL shells need one route root",
            "Use one route root until tab projection is implemented",
        )
        .into());
    }
    Ok(())
}
pub(crate) fn script(plan: &Plan, page: &mut Page, census: &mut Census) -> Result<(), String> {
    admit(plan).map_err(|d| d.message.clone())?;
    if stateful(plan) { return crate::mutation::script(plan, page, census, census.development); }
    let mut js = format!(
        "<script>(()=>{{const r=document.currentScript.parentElement;{}",
        prelude(plan)
    );
    js.push_str("let nav;const routeTop=()=>nav;try{const d=routeURL(location.pathname+location.search,true);let depth=0,row=d.row;while(row.parent!==null){depth++;row=routeRows[row.parent];}nav=[d.row.notfound?1:depth,d.row.name,d.url,routeRows.find(r=>!r.notfound&&r.parent===null).name,paramNames.map(n=>d.params[n]),location.hash.slice(1)];if(location.pathname+location.search!==d.url)history.replaceState(history.state,'',d.url+location.hash);}catch(refusal){r.textContent=JSON.stringify(refusal);return;}const k='';");
    let helper=if plan.regions.iter().any(|r|r.kind==exact_plan::RegionKind::Each){"function each("}else{"function patch("};
    let runtime = include_str!("resource.js")
        .split_once(helper)
        .unwrap()
        .1
        .split_once("r.exact=")
        .unwrap()
        .0;
    js.push_str(helper);
    js.push_str(&runtime.replace("node.onclick=row.press||null;",""));
    js.push_str("const view=()=>");
    js.push_str(&crate::resource::children(plan, None, None, census)?);
    js.push_str(";patch(r,view());addEventListener('hashchange',()=>{nav[5]=location.hash.slice(1);patch(r,view());});})();</script>");
    page.html.push_str(&js);
    Ok(())
}
pub(crate) fn call(
    _plan: &Plan,
    f: exact_plan::Stdlib,
    stack: &mut Vec<String>,
) -> Result<String, String> {
    use exact_plan::Stdlib::*;
    let pop = |s: &mut Vec<String>| s.pop().ok_or("route argument".to_string());
    Ok(match f {
        EncodeRouteSegment => format!("((v)=>{{if(!v||v==='.'||v==='..'||/[\\/\\\\]/.test(v))throw Error('Use a non-empty path segment without separators');return urlEncode(v)}})({})",pop(stack)?),
        Stack => format!("{}.stack", pop(stack)?),
        Top => {
            pop(stack)?;
            "routeTop()".into()
        }
        SearchParam => {
            let name = pop(stack)?;
            let entry = pop(stack)?;
            format!("(new Map({entry}[2].split('?')[1]?.split('&').map(p=>p.split('=').map(decodeURIComponent))||[]).get({name})||'')")
        }
        Push | Replace | Go | Open => {
            let url = pop(stack)?;let nav = pop(stack)?;
            format!("routeMove({}, {nav}, {url})", crate::resource::quote(match f {Push=>"push",Replace=>"replace",Go=>"go",_=>"open"}))
        }
        Fragment => format!("{}[5]", pop(stack)?),
        _ => {
            return Err(format!("route {f:?} standard function"));
        }
    })
}

pub(crate) fn joined(plan: &Plan) -> bool {
    !plan.handlers.is_empty() && plan.resources.len()==2 && plan.mutations.len()==1
        && [exact_plan::TypeKind::List,exact_plan::TypeKind::Record].into_iter().all(|kind|plan.resources.iter().filter(|r|plan.type_(r.ty).kind==kind).count()==1)
}
