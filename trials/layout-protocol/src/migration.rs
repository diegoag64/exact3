//! Unchanged app boot trees, then authored restoration of reset rows.
use crate::{apply, platform::frames, Arm};
use exact_kernel::{Frame, Kernel, MonospaceMeasurer, StyleId};
use exact_plan::{builder::PlanBuilder, BindingKind, NodesId, Plan, Value};
use serde_json::{json, Value as Json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

struct FixtureData;
impl exact_runner::DataSource for FixtureData {
    fn query(&mut self, name: &str, args: &[Value]) -> Result<Value, exact_runner::DataError> {
        // The same boot answers as apps/forma-workload/tests/support.
        match name {
            "arrangementSupport" => Ok(Value::record(vec![Value::Bool(false)])),
            "items" => Ok(Value::list(vec![Value::record(vec![
                Value::Number(1.),
                Value::str("Sample item"),
                Value::str("Sample summary"),
                Value::list(vec![Value::str("Sample body")]),
            ])])),
            "imageRows" | "feed" | "keyboardRows" => Ok(Value::list(vec![])),
            "document" => Ok(Value::record(vec![Value::list(vec![])])),
            "countLetters" if matches!(args, [text] if text.as_str() == Some("aaaaaabc")) => {
                Ok(Value::Number(6.))
            }
            "countLetters" => Err(exact_runner::DataError::BadArguments(
                "expected the letter-count fixture input".into(),
            )),
            _ => exact_runner::DataSource::query(&mut caltrain_data::Caltrain, name, args),
        }
    }
}

type Seen = (Kernel, BTreeMap<u32, NodesId>, Vec<(u32, Frame)>);

pub(crate) fn seen(plan: Plan, url: &str, width: f32) -> Result<Seen, String> {
    let viewport = exact_runner::Viewport {
        width: width.into(),
        height: 844.,
        ..Default::default()
    };
    let r = exact_runner::runner::Runner::boot(
        plan,
        FixtureData,
        Kernel::with_monospace(),
        viewport,
        url,
    )
    .map_err(|e| format!("{e:?}"))?;
    let sites = r
        .sites_all()
        .into_iter()
        .map(|(id, site, _)| (id, site))
        .collect();
    let mut k = r.kernel().rehydrate(Box::new(MonospaceMeasurer::default()));
    let mut f = frames(&mut k, width)?;
    f.retain(|(id, _)| {
        let slot = k.arena().slot_of(*id).unwrap();
        k.arena().taffy(slot).is_some()
            && !k.arena().flags(slot).has(exact_kernel::NodeFlags::HIDDEN)
    });
    Ok((k, sites, f))
}

pub(crate) fn moved(c: &[(u32, Frame)], d: &[(u32, Frame)]) -> Result<Vec<u32>, String> {
    if c.len() != d.len() || c.iter().zip(d).any(|(c, d)| c.0 != d.0) {
        return Err("the two default sets mount different node identities".into());
    }
    Ok(c.iter()
        .zip(d)
        .filter_map(|(c, d)| (c.1 != d.1).then_some(c.0))
        .collect())
}

/// Restore the prior CSS default with an authored row, only at affected
/// sites and ancestors. Repeated instances share their authored source site.
pub fn rewrite(c: &Plan, d: Plan, sites: &BTreeSet<NodesId>) -> Result<(Plan, usize), String> {
    let mut changes = Vec::new();
    for site in sites {
        let before = c.node(*site);
        let after = d.node(*site);
        for index in after.bindings.iter() {
            let row = d.bindings.get(index.0 as usize).unwrap();
            if row.kind != BindingKind::Style
                || before.bindings.iter().any(|i| {
                    let old = c.bindings.get(i.0 as usize).unwrap();
                    old.kind == row.kind && old.id == row.id
                })
            {
                continue;
            }
            let value = match StyleId::from_bit(row.id as u32) {
                Some(StyleId::MinWidth | StyleId::MinHeight) => Value::str("auto"),
                Some(StyleId::BoxSizing) => Value::str("content-box"),
                _ => continue,
            };
            changes.push((index.0 as usize, value));
        }
    }
    let count = changes.len();
    let mut b = PlanBuilder::from_plan(d);
    let updates: Vec<_> = changes
        .into_iter()
        .map(|(i, v)| (i, b.constant(&v)))
        .collect();
    let mut d = b.finish().map_err(|e| format!("{e:?}"))?;
    for (i, code) in updates {
        let row = &mut d.bindings.to_mut()[i];
        row.expr = code;
        row.written = true;
    }
    d.validate().map_err(|e| format!("{e:?}"))?;
    Ok((d, count))
}

pub fn measure(plan: Plan, urls: &[String]) -> Result<Json, String> {
    let d = apply(plan.clone(), Arm::D)?;
    let mut total = 0;
    let mut before = 0;
    let mut affected = BTreeSet::new();
    let mut cases = Vec::new();
    for url in urls {
        for width in [320., 390., 768., 1280.] {
            let (k, sites, cframes) = seen(plan.clone(), url, width)?;
            let (_, _, dframes) = seen(d.clone(), url, width)?;
            let moved = moved(&cframes, &dframes)?;
            before += moved.len();
            total += cframes.len();
            for id in moved {
                let mut at = k.arena().slot_of(id);
                while let Some(slot) = at {
                    if let Some(site) = sites.get(&k.arena().local_id(slot)) {
                        affected.insert(*site);
                    }
                    at = k.arena().parent(slot);
                }
            }
            cases.push((url.clone(), width, cframes));
        }
    }
    let (rewritten, rows) = rewrite(&plan, d, &affected)?;
    let mut after = 0;
    for (url, width, cframes) in cases {
        let (_, _, rframes) = seen(rewritten.clone(), &url, width)?;
        after += moved(&cframes, &rframes)?.len();
    }
    Ok(
        json!({"boxes":total,"moved":before,"moved_percent":100. * before as f64 / total.max(1) as f64,
        "after_rewrite":after,"authored_rows":rows,"affected_sites":affected.iter().map(|s|s.0).collect::<Vec<_>>(),"routes":urls,"widths":[320,390,768,1280]}),
    )
}

pub fn apps(root: &Path) -> Result<Vec<PathBuf>, String> {
    fn walk(p: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
        if p.join("app.contract").is_file() && p.join("app.json").is_file() {
            out.push(p.to_path_buf());
        }
        let mut children: Vec<_> = std::fs::read_dir(p)
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        children.sort_by_key(|c| c.file_name());
        for c in children {
            if c.file_type().map_err(|e| e.to_string())?.is_dir()
                && !["target", "node_modules", "assets"]
                    .contains(&c.file_name().to_str().unwrap_or(""))
            {
                walk(&c.path(), out)?;
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    walk(root, &mut found)?;
    Ok(found)
}

/// The app's plan; for an app with an origin collection, which the ordinary compile
/// refuses for want of the collection port, the plan its ported envelope carries.
fn plan(path: &Path) -> Result<Plan, String> {
    match contract::compile_path(path) {
        Err(e) if e.id == "lower-collection-port" => match contract::compile_path_ported(path) {
            Ok(contract::PortCompiled::Collection(app)) => Ok(app.plan.plan().clone()),
            other => Err(format!("ported: {:?}", other.map(|_| "an ordinary plan"))),
        },
        other => other.map_err(|e| format!("{e:?}")),
    }
}

pub fn reading(root: &Path) -> Result<Json, String> {
    let mut rows = Vec::new();
    let (mut boxes, mut before, mut after, mut refused) = (0, 0, 0, 0);
    for app in apps(&root.join("apps"))? {
        let name = app
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .to_string();
        let measured = plan(&app.join("app.contract")).and_then(|p| {
            let mut urls = Vec::new();
            for r in p.routes.iter().filter(|r| !r.notfound) {
                let pattern = p.str(r.pattern);
                // Parameterized routes need real fixture data; never invent an id.
                if !pattern.contains(':') && !pattern.contains('*') {
                    urls.push(pattern.to_string());
                }
            }
            if urls.is_empty() {
                urls.push("/".into());
            }
            let mut reading = measure(p.clone(), &urls)?;
            if reading["moved"].as_u64().unwrap() > 0 {
                reading["source_rewrite"] = crate::rewrite::source(&app, &p, &reading, false)?;
            } else {
                reading["source_rewrite"] = json!({"boxes":reading["boxes"],"moved":0,"edits":[]});
            }
            Ok(reading)
        });
        match measured {
            Ok(mut row) => {
                boxes += row["boxes"].as_u64().unwrap();
                before += row["moved"].as_u64().unwrap();
                after += row["after_rewrite"].as_u64().unwrap();
                row["app"] = json!(name);
                row["status"] = json!("measured");
                rows.push(row);
            }
            Err(error) => {
                refused += 1;
                rows.push(json!({"app":name,"status":"refused","error":error}));
            }
        }
    }
    Ok(
        json!({"scope":"boot content; literal routes; four web widths; monospace text; visible solver boxes; authored plan rows and recompiled source",
        "apps":rows,"boxes":boxes,"moved":before,"moved_percent":100. * before as f64 / boxes.max(1) as f64,
        "after_rewrite":after,"refused_apps":refused,"complete":refused==0}),
    )
}
