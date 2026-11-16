//! Read-only pipeline trial; counts plan sites, never repairs an app.
#![allow(dead_code)]
// Source-imported tests resolve their fixtures relative to the web crate.
#[cfg(test)]
macro_rules! env {
    ("CARGO_MANIFEST_DIR") => { concat!(std::env!("CARGO_MANIFEST_DIR"), "/../../web") };
    ($($t:tt)*) => { std::env!($($t)*) };
}
#[path = "../../../web/src/active.rs"]
mod active;
#[path = "../../../web/src/admission.rs"]
mod admission;
#[path = "../../../web/src/census.rs"]
mod census;
#[path = "../../../web/src/clock.rs"]
mod clock;
#[path = "../../../web/src/diagnostic.rs"]
mod diagnostic;
#[path = "../../../web/src/expr.rs"]
mod expr;
#[path = "../../../web/src/lowering.rs"]
mod lowering;
#[path = "../../../web/src/mutation.rs"]
mod mutation;
#[path = "../../../web/src/projection.rs"]
mod projection;
#[path = "../../../web/src/provenance.rs"]
mod provenance;
#[path = "../../../web/src/resource.rs"]
mod resource;
#[path = "../../../web/src/routes.rs"]
mod routes;
#[path = "../../../web/src/snapshot.rs"]
mod snapshot;
#[path = "../../../web/src/url_inputs.rs"]
mod url_inputs;
#[cfg(test)]
pub(crate) fn document(title: &str, lang: &str, content: &str) -> String {
    format!("<!doctype html><html lang=\"{}\"><head><meta charset=\"utf-8\"><title>{}</title><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><link rel=\"icon\" href=\"data:,\"><style>body{{margin:0;font:1rem system-ui,sans-serif}}</style></head><body>{content}</body></html>",
        projection::escape(lang), projection::escape(title))
}
use exact_engine_api::{Engine, Metrics, Platform};
use exact_engine_interim::{Interim, DEFAULT_VIEWPORT};
#[cfg(test)]
use exact_static_web::{build, Build};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
struct Fixed;
impl Platform for Fixed {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        let natural = text.chars().count() as f32 * size * 0.5;
        let lines = if width.is_finite() && width > 0. {
            (natural / width).ceil().max(1.)
        } else {
            1.
        };
        Metrics {
            width: natural.min(width),
            height: size * lines,
            baseline: size * 0.8,
        }
    }
}
fn root() -> PathBuf {
    Path::new(std::env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}
fn public(s: &str) -> String {
    s.replace(&format!("{}/", root().display()), "")
}
fn loc(path: &Path, line: u32, col: u32) -> String {
    format!("{}:{line}:{col}", public(&path.display().to_string()))
}
fn survey(app: &Path) -> Value {
    survey_mode(app, false)
}
fn survey_mode(app: &Path, apple: bool) -> Value {
    let mut out =
        json!({"app": public(&app.display().to_string()), "compiler": {}, "engine": {}, "web": {}});
    match contract::compile_path_all(&app.join("app.contract"), true) {
        Err(errors) => {
            let mut counts = BTreeMap::<String, usize>::new();
            let sites: Vec<_> = errors.iter().map(|e| {
                *counts.entry(e.id.clone()).or_default() += 1;
                json!({"class": e.id, "location": loc(e.file.as_deref().unwrap_or(&app.join("app.contract")), e.span.line, e.span.col), "message": public(&e.message)})
            }).collect();
            out["compiler"] = json!({"method":"compile_path_all", "counts":counts, "sites":sites});
        }
        Ok((plan, map)) => {
            let map = map.unwrap();
            out["audit"] = audit(&plan, &map, app);
            let bytes = plan.encode();
            out["compiler"] = json!({"method":"compile_path_all", "counts":{}, "nodes":plan.nodes.len(), "bytes":bytes.len()});
            if apple || cfg!(test) {
                let links = Interim::required_links(&bytes).unwrap();
                let mut names = vec![];
                let exact_engine_interim::Links {
                    router: _,
                    lists: _,
                    canvas: _,
                    format: _,
                    geometry: _,
                    keyframes: _,
                    surface_answer: _,
                    grants: _,
                    text_axes: _,
                } = links;
                macro_rules! fields { ($($f:ident),*) => { $(if links.$f.is_some() { names.push(stringify!($f)); })* }; }
                fields!(
                    router,
                    lists,
                    canvas,
                    format,
                    geometry,
                    keyframes,
                    surface_answer,
                    grants,
                    text_axes
                );
                let opened =
                    Interim::from_plan(&bytes, 1, Box::new(Fixed), DEFAULT_VIEWPORT, links)
                        .and_then(|mut e| {
                            e.open("/").map_err(|e| format!("{e:?}"))?;
                            if exact_apple_tool::selection::native(&plan, "Image") {
                                exact_engine_images::ImageScene::new(1)?
                                    .take(&mut e)
                                    .map(|r| r.map(|r| format!("{:?}", r.header)))
                            } else {
                                e.take_revision()
                                    .map(|r| r.map(|r| format!("{:?}", r.header)))
                            }
                        });
                out["engine"] = json!({"capabilities":names.iter().map(|n|json!({"name":n,"available":true,"implementation":"copied runner; selected by required_links"})).collect::<Vec<_>>(),"sources":plan.resources.iter().map(|r|json!({"resource":plan.str(r.name),"source":plan.str(r.source),"seeded_bytes":r.initial.len,"carrier":if ["exactActivities","exactDelivery","exactViewport","exactTime","exactPage","exactTransport"].contains(&plan.str(r.source)){"copied built-in"}else if plan.fetches.iter().any(|f|plan.str(plan.sources[f.source.0 as usize].name)==plan.str(r.source)){"declared fetch"}else{"no interim app-data carrier"}})).collect::<Vec<_>>(),"links":names,"first_scene": opened, "raw_boot": projection::boot(plan.clone(), "/").map(|_| "opened").map_err(|e|e.message)});
            }
        }
    }
    if let Ok(m) = contract::Manifest::read(app) {
        if let Ok(Some(entry)) = m.watch() {
            out["watch-compiler"] = match contract::compile_watch(app, &entry) {
                Ok(p) => json!({"nodes":p.nodes.len(),"bytes":p.encode().len(),"counts":{}}),
                Err(all) => {
                    let mut counts = BTreeMap::<String, usize>::new();
                    for e in all {
                        *counts.entry(e.id).or_default() += 1;
                    }
                    json!({"counts":counts})
                }
            };
        }
    }
    let scratch = root().join("target/app-census");
    std::fs::create_dir_all(&scratch).unwrap();
    let tmp = scratch.join(format!(
        "{}-{}",
        app.file_name().unwrap().to_string_lossy(),
        std::process::id()
    ));
    let built = exact_static_web::build(&exact_static_web::Build {
        app: app.into(),
        out: tmp.clone(),
        development: true,
        fragment: None,
    });
    out["web"] = json!({"exit":built.exit_code,"first_findings":built.findings, "session_surface": tmp.join("index.html").exists() && std::fs::read_to_string(tmp.join("index.html")).unwrap().contains("r.sessionHost=")});
    if tmp.exists() {
        std::fs::remove_dir_all(tmp).unwrap();
    }
    if out["web"]["exit"] != 0 {
        out["session-web"] = json!({"class":"development publication refused","location":line("session/web/src/lib.rs","if built.exit_code")});
    } else if out["web"]["session_surface"] == false {
        out["session-web"] = json!({"class":"no session development surface","location":line("session/web/src/lib.rs","if !page.contains")});
    }
    if !apple {
        return out;
    }
    if app == root().join("apps/caltrain") {
        out["copied-data-probe"] = match caltrain::build() {
            Ok(baked) => {
                let opened = Interim::from_plan(
                    &baked.encode(),
                    2,
                    Box::new(Fixed),
                    DEFAULT_VIEWPORT,
                    Interim::required_links(&baked.encode()).unwrap(),
                )
                .and_then(|mut e| {
                    e.open("/").map_err(|e| format!("{e:?}"))?;
                    e.take_revision().map(|r| r.is_some())
                });
                json!({"bake":"copied caltrain::build; not the host build path","bytes":baked.encode().len(),"first_scene":opened})
            }
            Err(e) => json!({"bake_refusal":public(&e.to_string())}),
        };
    }
    let mut builds = json!({});
    for development in [true, false] {
        let mode = if development {
            "development"
        } else {
            "release"
        };
        let apps_root = root().join("apps");
        let Some(name) = app.strip_prefix(&apps_root).ok().and_then(|n| n.to_str()) else {
            builds[mode] = json!({"built":false,"first_refusal":"Apple build_app accepts only repository apps; arbitrary source entry is resident notes only"});
            continue;
        };
        builds[mode] = match exact_apple_tool::build::build_app(
            exact_apple_tool::build::Options {
                simulator: true,
                development,
                reference: false,
            },
            name,
        ) {
            Ok(product) => {
                let mut result = json!({"built":true,"bytes":product.executable_bytes});
                if development && name == "caltrain" {
                    result["simulator"] = launch(&product);
                }
                result
            }
            Err(e) => json!({"built":false,"first_refusal":public(&e.to_string())}),
        };
    }
    out["apple-builds"] = builds;
    out["coverage"] = json!({
        "compiler":"compile_path_all, all diagnostics; blocked plans have no downstream table counts",
        "engine":"open and first scene; named link roster and resource carriers audited across the plan",
        "web":"real development publication, plus admission, opcode and projection tables across the plan; dynamic value guards remain first-per-expression",
        "apple":"real simulator development/release builds to first refusal; scene kinds and carried fields audited across the plan",
        "session":"launch prerequisites read from host implementations; no session or browser launched",
        "simulator":"Caltrain development product launches once if built; result and cleanup are recorded under apple-builds"
    });
    out["session-assumptions"] = json!([
        {"class":"resident identity comes from manifest","location":line("apple/tool/src/build/prebuilt.rs","let manifest = contract::Manifest::read")},
        {"class":"app sources are selected from the plan","location":line("engine/interim/src/lib.rs","pub fn app_sources")},
        {"class":"web needs index.html","location":line("session/web/src/lib.rs","publication.join(\"index.html\")")},
        {"class":"web needs sessionHost","location":line("session/web/src/lib.rs","if !page.contains")},
        {"class":"web fetches wait for session replies","location":line("session/web/helper.mjs","self.fetch=")}
    ]);
    out
}
fn discover(app: &Path, found: &mut Vec<PathBuf>) {
    if app.join("app.contract").is_file() {
        found.push(app.into());
    }
    let mut children: Vec<_> = std::fs::read_dir(app)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir() && p.file_name().unwrap() != "target")
        .collect();
    children.sort();
    for p in children {
        discover(&p, found);
    }
}
fn main() {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let web_only = args.first().is_some_and(|a| a == "--web-only");
    if web_only {
        args.remove(0);
    }
    let apps = if args.is_empty() {
        vec![
            "hello",
            "notes",
            "caltrain",
            "web-fixture",
            "forma-starter",
            "duo-lab",
        ]
        .into_iter()
        .map(|a| format!("apps/{a}"))
        .collect()
    } else {
        args
    };
    let mut found = vec![];
    for app in apps {
        let p = root().join(app);
        if p == root().join("apps/web-fixture") {
            discover(&p, &mut found);
        } else {
            found.push(p);
        }
    }
    let prebuild = if web_only {
        Ok(())
    } else {
        exact_apple_tool::build::prebuild(true).map_err(|e| public(&e.to_string()))
    };
    let mut reading = json!({"commit":git(&["rev-parse","HEAD"]),"entries":[]});
    for app in found {
        eprintln!("Census {}", public(&app.display().to_string()));
        let mut value = survey_mode(&app, !web_only);
        if !web_only {
            value["apple-prebuild"] = json!(prebuild);
        }
        let text = public(&serde_json::to_string_pretty(&value).unwrap());
        let name = value["app"]
            .as_str()
            .unwrap()
            .strip_prefix("apps/")
            .unwrap_or(app.file_name().unwrap().to_str().unwrap())
            .replace('/', "--");
        if web_only {
            let path = format!("trials/app-census/data/{name}.json");
            let stored: Value = std::fs::read(root().join(&path))
                .ok()
                .map(|b| serde_json::from_slice(&b).unwrap())
                .unwrap_or(Value::Null);
            reading["entries"].as_array_mut().unwrap().push(json!({"now":value,"stored":stored,"stored_commit":git(&["log","-1","--format=%H","--",&path])}));
        } else {
            std::fs::write(
                Path::new(std::env!("CARGO_MANIFEST_DIR")).join(format!("data/{name}.json")),
                text + "\n",
            )
            .unwrap();
        }
        println!("{}", serde_json::to_string(&value).unwrap());
    }
    if web_only {
        std::fs::write(
            Path::new(std::env!("CARGO_MANIFEST_DIR")).join("data/web-now.json"),
            public(&serde_json::to_string_pretty(&reading).unwrap()) + "\n",
        )
        .unwrap();
    }
}
fn git(args: &[&str]) -> String {
    let o = std::process::Command::new("git")
        .args(args)
        .current_dir(root())
        .output()
        .unwrap();
    assert!(o.status.success(), "git reading failed");
    String::from_utf8(o.stdout).unwrap().trim().into()
}
#[derive(Default)]
struct Findings(BTreeMap<String, BTreeMap<String, Vec<Value>>>);
impl Findings {
    fn add(
        &mut self,
        stage: &str,
        class: impl Into<String>,
        site: impl Into<String>,
        location: String,
        evidence: &str,
    ) {
        let sites = self
            .0
            .entry(stage.into())
            .or_default()
            .entry(class.into())
            .or_default();
        let value = json!({"site":site.into(),"location":location,"evidence":evidence});
        if !sites.contains(&value) {
            sites.push(value);
        }
    }
    fn value(self) -> Value {
        let mut value = json!({});
        for (stage, classes) in self.0 {
            for (class, sites) in classes {
                value[&stage][class] =
                    json!({"count":sites.len(),"example":sites[0]["location"],"sites":sites});
            }
        }
        value
    }
}
fn node_loc(map: &contract::SourceMap, id: usize) -> String {
    map.node(id)
        .map(|(p, s)| loc(p, s.line, s.col))
        .unwrap_or_else(|| format!("plan:node:{id}"))
}
fn decl_loc(map: &contract::SourceMap, name: &str) -> String {
    map.declared(name)
        .map(|(p, s)| loc(p, s.line, s.col))
        .unwrap_or_else(|| format!("plan:declaration:{name}"))
}
fn line(path: &str, needle: &str) -> String {
    let text = std::fs::read_to_string(root().join(path)).unwrap();
    let n = text
        .lines()
        .position(|l| l.contains(needle))
        .expect("source assumption moved; update census")
        + 1;
    format!("{path}:{n}")
}
fn audit(p: &exact_plan::Plan, map: &contract::SourceMap, app: &Path) -> Value {
    use exact_kernel::{NodeType as N, PropId as P};
    use exact_plan::BindingKind as B;
    let mut f = Findings::default();
    let schema: Value =
        serde_json::from_slice(&std::fs::read(root().join("kernel/tables/schema.json")).unwrap())
            .unwrap();
    let scene: Value =
        serde_json::from_slice(&std::fs::read(root().join("scene/tables/scene.json")).unwrap())
            .unwrap();
    let node_name = |id: u8| {
        schema["nodeTypes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap()["name"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let styles = schema["styles"].as_array().unwrap();
    let props = schema["props"].as_array().unwrap();
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(app.join("app.json")).unwrap()).unwrap();
    let snapshot = manifest.get("web").is_some();
    let live = resource::live(p, snapshot);
    let add = |f: &mut Findings, stage: &str, class: String, site: String, location: String| {
        f.add(
            stage,
            class,
            site,
            location,
            "refusal-table audit; all plan sites, including unmounted arms",
        )
    };
    for (i, n) in p.nodes.iter().enumerate() {
        let at = node_loc(map, i);
        let name = node_name(n.node_type);
        let control = n
            .bindings
            .iter()
            .map(|b| p.binding(b))
            .find(|b| b.kind == B::Prop && b.id == P::Type as u16)
            .and_then(|b| lowering::lower(p, b.expr).ok())
            .and_then(|b| {
                if let lowering::Expr::Text(t) = b.value {
                    Some(t)
                } else {
                    None
                }
            });
        let has_kind = scene["kinds"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|r| r["from"].as_array().unwrap())
            .any(|r| {
                let mut parts = r.as_str().unwrap().split(':');
                parts.next() == Some(&name)
                    && parts.next().is_none_or(|v| control.as_deref() == Some(v))
            });
        if !has_kind {
            add(
                &mut f,
                "apple",
                format!(
                    "scene.kind:{name}{}",
                    control.as_ref().map_or(String::new(), |c| format!(":{c}"))
                ),
                format!("node:{i}"),
                at.clone(),
            );
        }
        if !matches!(
            projection::nodes::disposition(N::from_wire(n.node_type).unwrap()),
            projection::nodes::Disposition::Element(..)
        ) || (n.node_type == N::Control as u8
            && !matches!(control.as_deref(), Some("button" | "progress")))
        {
            add(
                &mut f,
                "web",
                format!(
                    "{} node projection",
                    if live { "resource" } else { "static" }
                ),
                format!("node:{i}:{name}"),
                at.clone(),
            );
        }
        if n.handlers.len > 1 {
            add(
                &mut f,
                "web",
                "one handler per node is required".into(),
                format!("node:{i}"),
                at.clone(),
            );
        }
        if !live
            && admission::repeated(p, n.parent, n.arm)
            && (!n.handlers.is_empty()
                || n.bindings
                    .iter()
                    .any(|id| active::reads_state(p, p.binding(id).expr)))
        {
            add(
                &mut f,
                "web",
                "web.repeated-active-site".into(),
                format!("node:{i}"),
                at.clone(),
            );
        }
        let heading = n
            .bindings
            .iter()
            .map(|b| p.binding(b))
            .any(|b| b.kind == B::Prop && b.id == P::AccessibilityHeadingLevel as u16);
        for id in n.bindings.iter() {
            let b = p.binding(id);
            let site = format!("binding:{}", id.0);
            if b.kind == B::Style {
                let row = styles.iter().find(|r| r["bit"] == b.id).unwrap();
                let field = row["field"].as_str().unwrap();
                if !projection::STYLES.iter().any(|(s, ..)| *s as u16 == b.id) {
                    add(
                        &mut f,
                        "web",
                        format!("style {field} projection"),
                        site.clone(),
                        at.clone(),
                    );
                }
                if projection::STYLES.iter().any(|(s, ..)| *s as u16 == b.id) {
                    let value = lowering::lower(p, b.expr).ok().and_then(|b| match b.value {
                        lowering::Expr::Number(n) => Some(exact_plan::Value::Number(n)),
                        lowering::Expr::Text(t) => Some(exact_plan::Value::str(&t)),
                        _ => None,
                    });
                    let checked = value.map(|v| {
                        let mut style = exact_kernel::StyleProps::default();
                        exact_runner::bridge::set_binding_style(&mut style, &b, &v, p)
                            .map_err(|e| format!("{e:?}"))
                            .and_then(|id| projection::styles::declaration(&style, id, p))
                    });
                    if let Some(Err(e)) = checked {
                        add(&mut f, "web", e, site.clone(), at.clone());
                    } else if checked.is_none() && live {
                        add(
                            &mut f,
                            "web",
                            "resource style needs a constant number or string".into(),
                            site.clone(),
                            at.clone(),
                        );
                    }
                }
                let (_, carried, heading_only, _) =
                    exact_scene_images::uikit_style(b.id.into()).expect("plan style disposition");
                if !carried && !(heading && heading_only) {
                    add(
                        &mut f,
                        "apple",
                        format!("style not carried:{field}"),
                        site.clone(),
                        at.clone(),
                    );
                }
            } else if b.kind == B::Prop {
                let name = props.iter().find(|r| r["id"] == b.id).unwrap()["name"]
                    .as_str()
                    .unwrap();
                let accepted = (b.id == P::ListRows as u16 && n.node_type == N::List as u8)
                    || matches!(
                        projection::props::disposition(P::from_wire(b.id).unwrap()),
                        projection::props::Disposition::Attribute(..)
                            | projection::props::Disposition::List(..)
                            | projection::props::Disposition::Elsewhere(..)
                            | projection::props::Disposition::Inert(..)
                            | projection::props::Disposition::Text
                            | projection::props::Disposition::Element
                            | projection::props::Disposition::Route
                            | projection::props::Disposition::Typography
                    ) && !(b.id == P::Href as u16
                        && live
                        && routes::enabled(p)
                        && matches!(
                            projection::nodes::disposition(N::from_wire(n.node_type).unwrap()),
                            projection::nodes::Disposition::Element(_, projection::nodes::HTML)
                        ));
                if !accepted {
                    add(
                        &mut f,
                        "web",
                        format!(
                            "{} property {name} projection",
                            if live { "resource" } else { "static" }
                        ),
                        site.clone(),
                        at.clone(),
                    );
                }
                if b.id == P::ImageSource as u16 {
                    if let Some(source) = projection::props::literal(p, i, P::ImageSource)
                        .filter(|v| v.starts_with("symbol:"))
                    {
                        if projection::props::symbol(&source).is_err() {
                            add(
                                &mut f,
                                "web",
                                "image symbol has no licensed web asset".into(),
                                site.clone(),
                                at.clone(),
                            );
                        }
                    }
                }
                if name == "presentation" {
                    if let Ok(body) = lowering::lower(p, b.expr) {
                        if let lowering::Expr::Text(value) = body.value {
                            if !scene["presentations"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .flat_map(|r| r["from"].as_array().unwrap())
                                .any(|r| r == &value)
                            {
                                add(
                                    &mut f,
                                    "apple",
                                    format!("presentation:{value}"),
                                    site.clone(),
                                    at.clone(),
                                );
                            }
                        }
                    }
                }
            }
            if live {
                expressions(p, b.expr, &mut f, &site, &at);
            } else if active::reads_state(p, b.expr) {
                if b.kind != B::Prop || ![P::Text as u16, P::Value as u16].contains(&b.id) {
                    add(
                        &mut f,
                        "web",
                        "active binding beyond text or input value".into(),
                        site.clone(),
                        at.clone(),
                    );
                }
                if let Err(e) = lowering::lower(p, b.expr) {
                    add(&mut f, "web", e, site, at.clone());
                }
            }
        }
        for id in n.handlers.iter() {
            let h = p.handler(id);
            let action = p.action(h.action);
            let site = format!("handler:{}", id.0);
            let event = format!("{:?}", h.event);
            if !["Press", "Input"].contains(&event.as_str()) && !(event == "Navigate" && !live) {
                add(
                    &mut f,
                    "apple",
                    format!("gesture/event not carried:{event}"),
                    site.clone(),
                    at.clone(),
                );
            }
            if active::events::admit(h.event).is_err()
                && !(h.event == exact_plan::EventKind::Navigate && !live)
            {
                add(
                    &mut f,
                    "web",
                    format!("event:{event}"),
                    site.clone(),
                    at.clone(),
                );
            }
            if live {
                expressions(p, action.body, &mut f, &site, &at);
            }
        }
    }
    for (i, r) in p.resources.iter().enumerate() {
        let at = decl_loc(map, p.str(r.name));
        let site = format!("resource:{i}:{}", p.str(r.name));
        let fetch = p
            .fetches
            .iter()
            .find(|q| p.str(p.sources[q.source.0 as usize].name) == p.str(r.source));
        if fetch.is_none() {
            for stage in ["web", "apple", "engine"] {
                let builtin = [
                    "exactActivities",
                    "exactDelivery",
                    "exactViewport",
                    "exactTime",
                    "exactPage",
                    "exactTransport",
                ]
                .contains(&p.str(r.source));
                if stage == "web" || !builtin {
                    add(
                        &mut f,
                        stage,
                        "resource needs a declared source".into(),
                        site.clone(),
                        at.clone(),
                    );
                }
            }
        }
        if !snapshot {
            if let Err(e) = resource::sources::resource(p, r) {
                add(&mut f, "web", e, site.clone(), at.clone());
            }
            if let Err(e) = resource::sources::decode(p, r.ty, "v") {
                add(&mut f, "web", e, site.clone(), at.clone());
            }
            if let Some(q) = fetch {
                if let Err(e) = resource::sources::request(p, q) {
                    add(&mut f, "web", e, site.clone(), at.clone());
                }
            }
        }
        for code in active::resource_inputs(p, r) {
            expressions(p, code, &mut f, &site, &at);
        }
    }
    for (i, r) in p.regions.iter().enumerate() {
        let at = p
            .nodes
            .iter()
            .position(|n| {
                n.arm
                    .is_some_and(|a| p.arms[a.0 as usize].region.0 as usize == i)
            })
            .map(|n| node_loc(map, n))
            .unwrap_or_else(|| "plan:region".into());
        let site = format!("region:{i}");
        if live {
            for code in [r.subject, r.key] {
                expressions(p, code, &mut f, &site, &at);
            }
        } else if [r.subject, r.key]
            .iter()
            .any(|c| active::reads_state(p, *c))
        {
            add(
                &mut f,
                "web",
                "mutable region structure".into(),
                site.clone(),
                at.clone(),
            );
        }
        if live
            && !matches!(
                r.kind,
                exact_plan::RegionKind::Each
                    | exact_plan::RegionKind::Match
                    | exact_plan::RegionKind::When
            )
        {
            add(
                &mut f,
                "web",
                "resource region beyond keyed each and option match".into(),
                site,
                at,
            );
        }
    }
    for (i, t) in p.timers.iter().enumerate() {
        if let Some(why) = clock::requirement(p, snapshot) {
            add(
                &mut f,
                "web",
                why.into(),
                format!("timer:{i}"),
                decl_loc(map, p.str(p.action(t.action).name)),
            );
        }
    }
    for (i, r) in p.sequences.iter().enumerate() {
        for stage in ["web", "apple"] {
            add(
                &mut f,
                stage,
                "a sequence clock".into(),
                format!("sequence:{i}"),
                decl_loc(map, p.str(r.name)),
            );
        }
    }
    for (class, count) in [
        ("a module event", p.module_events.len()),
        ("a drawing surface", p.surfaces.len()),
        ("an interactive look", p.looks.len()),
        ("an external font", p.faces.len()),
        ("an animation", p.keyframes.len()),
    ] {
        for i in 0..count {
            add(
                &mut f,
                "web",
                class.into(),
                format!("{class}:{i}"),
                line("web/src/admission.rs", "let requirements"),
            );
        }
    }
    if routes::enabled(p) && !snapshot {
        if let Err(e) = routes::admit(p) {
            add(
                &mut f,
                "web",
                e.message,
                "routes".into(),
                "web/src/routes.rs".into(),
            );
        }
    }

    let links = Interim::required_links(&p.encode()).unwrap();
    for (name, missing) in [
        ("grants", links.grants.is_some()),
        ("text_axes", links.text_axes.is_some()),
    ] {
        if missing {
            add(
                &mut f,
                "apple",
                format!("registry missing:{name}"),
                name.into(),
                line("apple/link_table.rs", "router =>"),
            );
        }
    }
    if p.resources
        .iter()
        .any(|r| !p.str(r.source).starts_with("exact"))
        && app.join("data/Cargo.toml").exists()
    {
        for stage in ["web", "apple"] {
            add(
                &mut f,
                stage,
                "Rust data crate not linked".into(),
                "data/Cargo.toml".into(),
                public(&app.join("data/Cargo.toml").display().to_string()),
            );
        }
    }
    if app.join("logic/Cargo.toml").exists() {
        for stage in ["web", "apple"] {
            add(
                &mut f,
                stage,
                "Rust logic crate not linked".into(),
                "logic/Cargo.toml".into(),
                public(&app.join("logic/Cargo.toml").display().to_string()),
            );
        }
    }
    for key in ["widgets", "watch", "live_activities"] {
        if manifest.get(key).is_some() {
            add(
                &mut f,
                "apple",
                format!("manifest not carried:{key}"),
                key.into(),
                public(&app.join("app.json").display().to_string()),
            );
        }
    }
    f.value()
}
// The expression table's refusals (web/src/expr.rs) over every instruction, beside the translator's first error.
fn expressions(
    p: &exact_plan::Plan,
    code: exact_plan::Code,
    f: &mut Findings,
    site: &str,
    at: &str,
) {
    use exact_plan::{Opcode as O, Stdlib};
    use expr::Disposition as D;
    let mut classes = std::collections::BTreeSet::new();
    for i in active::walk(p, vec![code]) {
        if matches!(expr::opcode(i.op), D::Refused(_)) {
            classes.insert(format!("resource {:?} lowering", i.op));
        }
        if i.op == O::Call {
            let fun = Stdlib::from_wire(i.args[0] as u8).unwrap();
            let lowered = match expr::function(fun) {
                D::Lowered(_) => true,
                D::Elsewhere(_) => {
                    routes::enabled(p) && routes::call(p, fun, &mut vec!["v".into(); 16]).is_ok()
                }
                D::Refused(_) => false,
            };
            if !lowered {
                classes.insert(format!("resource standard function:{fun:?}"));
            }
        }
    }
    let scope = (0..16).fold(expr::Scope::default(), |s, depth| {
        s.with(Some(format!("v{depth}")), Some(format!("x{depth}")), false)
    });
    if let Err(e) = expr::lower(p, code, &scope) {
        f.add(
            "web-first-guard",
            e.clone(),
            format!("{site}:expr:{}:{}", code.offset, code.len),
            at.into(),
            "one diagnostic per expression; later guards unknown",
        );
        if !e.starts_with("route ") && (classes.is_empty() || !e.starts_with("resource ")) {
            classes.insert(e);
        }
    }
    for class in classes {
        f.add(
            "web",
            class,
            site,
            at.into(),
            "existing expr plus opcode refusal table; one site per expression owner",
        );
    }
}

fn launch(product: &exact_apple_tool::build::Product) -> Value {
    use exact_apple_tool::simulator::Simulator;
    let mut device = match Simulator::named(&format!("census-{}", std::process::id())) {
        Ok(d) => d,
        Err(e) => return json!({"refusal":public(&e.to_string())}),
    };
    let result = device
        .install(product)
        .and_then(|_| device.launch(product, "census-first", &[]))
        .map(|(tree, _)| tree)
        .map_err(|e| public(&e.to_string()));
    let screenshot = device
        .screenshot("census-first.png")
        .and_then(|p| {
            let destination =
                Path::new(std::env!("CARGO_MANIFEST_DIR")).join("data/caltrain-first.png");
            std::fs::copy(p, &destination).map_err(|e| e.to_string())?;
            Ok(public(&destination.display().to_string()))
        })
        .map_err(|e| public(&e.to_string()));
    let deleted = device.delete().map_err(|e| public(&e.to_string()));
    json!({"first_scene":result,"screenshot":screenshot,"deleted":deleted})
}
#[cfg(test)]
mod tests;
