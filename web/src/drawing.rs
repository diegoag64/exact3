//! Standalone Canvas 2D selection and projection (LLP 1172.011 E10).
use crate::{census::Census, drawing_layout::Layout, expr::Scope, plan::Plan, resource::quote};
use exact_kernel::NodeType;
use exact_plan::{Code, NodesRow, SurfaceArgsMode};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(crate) const WRAPPER: &str = "position:relative;isolation:isolate;";
const STYLE: &str = "position:absolute;z-index:-1;pointer-events:none;border-radius:inherit;";

#[derive(Clone)]
struct Drawer {
    index: usize,
    arguments: usize,
    layout: String,
}

#[derive(Clone, Copy)]
pub(crate) enum Transport {
    Worker,
    PageTrial,
}

#[derive(Clone, Default)]
pub(crate) struct Drawings {
    by_name: BTreeMap<String, Drawer>,
    carrier: String,
}

impl Drawings {
    pub(crate) fn read(
        manifest: Option<&Value>,
        plan: &exact_plan::Plan,
        app: &Path,
        inputs: &mut BTreeMap<String, Vec<u8>>,
        assets: &mut BTreeMap<String, Vec<u8>>,
        transport: Transport,
    ) -> Result<Self, String> {
        let Some(manifest) = manifest else {
            return Ok(Self::default());
        };
        let rows = manifest
            .as_object()
            .ok_or("web_drawers needs an object keyed by surface name")?;
        let mut drawings = BTreeMap::new();
        let mut modules = BTreeMap::new();
        for (name, row) in rows {
            if !plan
                .surfaces
                .iter()
                .any(|surface| plan.str(surface.name) == name)
            {
                continue;
            }
            let path = row["wasm"]
                .as_str()
                .ok_or("web_drawers needs a wasm file")?;
            let path = PathBuf::from(path);
            let file = app
                .join(&path)
                .canonicalize()
                .map_err(|e| format!("Drawer {name}: {e}"))?;
            let relative = file
                .strip_prefix(app)
                .map_err(|_| "Keep the drawer inside the app")?;
            let args = row["args"]
                .as_array()
                .ok_or("web_drawers needs positional argument shapes")?;
            let layout = Layout::read(args).map_err(|error| format!("Drawer {name}: {error}"))?;
            let bytes = std::fs::read(&file).map_err(|e| format!("Drawer {name}: {e}"))?;
            if !bytes.starts_with(b"\0asm\x01\0\0\0") {
                return Err(format!("Drawer {name} needs a WebAssembly module"));
            }
            let pages = row["memory_pages"]
                .as_u64()
                .filter(|pages| (1..=65536).contains(pages))
                .ok_or_else(|| {
                    format!("Drawer {name}: declare the fixed memory in memory_pages")
                })?;
            fixed_memory(&bytes, pages).map_err(|error| format!("Drawer {name}: {error}"))?;
            inputs.insert(relative.to_string_lossy().into_owned(), bytes.clone());
            modules.insert(name.clone(), bytes);
            drawings.insert(
                name.clone(),
                Drawer {
                    index: 0,
                    arguments: layout.len(),
                    layout: layout.javascript(),
                },
            );
        }
        if drawings.is_empty() {
            return Ok(Self::default());
        }
        let mut carrier = match transport {
            Transport::Worker => format!(
                "const drawingWorker={},",
                quote(concat!(
                    include_str!("drawing-wasm.js"),
                    include_str!("drawing-worker.js")
                ))
            ),
            Transport::PageTrial => "const ".into(),
        };
        carrier.push_str(&format!("drawingStyle='{STYLE}',drawLayouts=["));
        for (index, (name, drawer)) in drawings.iter_mut().enumerate() {
            drawer.index = index;
            carrier.push_str(&format!("[{},{}],", quote(name), drawer.layout));
        }
        carrier.push_str("];");
        carrier.push_str(include_str!("drawing-pack.js"));
        carrier.push_str(match transport {
            Transport::Worker => include_str!("drawing-transport.js"),
            Transport::PageTrial => concat!(
                include_str!("drawing-wasm.js"),
                include_str!("../tests/caltrain-home/drawing-on-page.js")
            ),
        });
        carrier.push_str(include_str!("drawing.js"));
        let mut hash = Sha256::new();
        hash.update(Sha256::digest(carrier.as_bytes()));
        for module in modules.values() {
            hash.update(Sha256::digest(module));
        }
        let encoded = exact_runner::agent::base64(&hash.finalize()[..16]);
        let stem = encoded
            .trim_end_matches('=')
            .replace('+', "-")
            .replace('/', "_");
        let address = format!("drawers/{stem}");
        for (index, module) in modules.into_values().enumerate() {
            assets.insert(format!("{address}{index}.wasm"), module);
        }
        assets.insert(format!("{address}.js"), carrier.into_bytes());
        Ok(Self {
            by_name: drawings,
            carrier: format!("/{address}"),
        })
    }

    pub(crate) fn enabled(&self) -> bool {
        !self.by_name.is_empty()
    }

    pub(crate) fn on_route(&self, plan: &Plan, runner: &exact_runner::Runner<()>) -> bool {
        if !self.enabled() {
            return false;
        }
        let mut route = Plan::new(plan);
        route.facts.route_arms = Some(crate::regions::selection(plan, runner));
        route.nodes.iter().any(|node| {
            self.admits(plan, &node) && crate::regions::included(&route, node.parent, node.arm)
        })
    }

    pub(crate) fn admits(&self, plan: &Plan, node: &NodesRow) -> bool {
        node.node_type == NodeType::Canvas as u8
            && node.surface.is_some_and(|id| {
                let surface = &plan.surfaces[id.0 as usize];
                surface.mode == SurfaceArgsMode::Positional
                    && self
                        .by_name
                        .get(plan.str(surface.name))
                        .is_some_and(|d| d.arguments == surface.args.len as usize)
            })
    }
}

fn fixed_memory(bytes: &[u8], pages: u64) -> Result<(), String> {
    use wasmparser::{Parser, Payload, TypeRef};
    let expected = || format!("use one fixed memory of {pages} pages as declared in memory_pages");
    let parse_error = |error| format!("cannot read drawer memory: {error}");
    let mut found = false;
    for section in Parser::new(0).parse_all(bytes) {
        match section.map_err(parse_error)? {
            Payload::ImportSection(imports) => {
                for import in imports {
                    if matches!(import.map_err(parse_error)?.ty, TypeRef::Memory(_)) {
                        return Err(expected());
                    }
                }
            }
            Payload::MemorySection(memories) if !found && memories.count() == 1 => {
                let memory = memories.into_iter().next().unwrap().map_err(parse_error)?;
                if memory.memory64
                    || memory.shared
                    || memory.page_size_log2.is_some()
                    || memory.initial != pages
                    || memory.maximum != Some(pages)
                {
                    return Err(expected());
                }
                found = true;
            }
            Payload::MemorySection(_) => return Err(expected()),
            _ => {}
        }
    }
    if !found {
        return Err(expected());
    }
    Ok(())
}

pub(crate) fn codes<'a>(plan: &'a Plan<'_>, node: &NodesRow) -> impl Iterator<Item = Code> + 'a {
    node.surface
        .filter(|_| plan.facts.drawings.admits(plan, node))
        .into_iter()
        .flat_map(|id| plan.surfaces[id.0 as usize].args.iter())
        .map(|id| plan.surface_args[id.0 as usize].expr)
}

pub(crate) fn children(
    plan: &Plan,
    node: &NodesRow,
    site: usize,
    scope: &Scope,
    census: &mut Census,
    children: String,
) -> String {
    if !plan.facts.drawings.admits(plan, node) {
        return children;
    }
    let surface = &plan.surfaces[node.surface.unwrap().0 as usize];
    let name = plan.str(surface.name);
    let drawer = &plan.facts.drawings.by_name[name];
    let args = codes(plan, node)
        .map(|code| census.expression(plan, code, scope, &format!("node:{site}")))
        .collect::<Vec<_>>()
        .join(",");
    let index = drawer.index;
    format!("[{{tag:'canvas',key:'c{site}'+k,attrs:{{}},children:[],draw:[{index},[{args}]]}},...{children}]")
}

pub(crate) fn runtime(drawings: &Drawings) -> String {
    format!(
        "const drawURL={};{}",
        quote(&drawings.carrier),
        include_str!("drawing-stub.js")
            .lines()
            .map(str::trim)
            .collect::<String>(),
    )
}

const TURN_HOOKS: [(&str, &str); 2] = [
    (
        "/*draw.begin*/",
        "const drawStart=drawBatch.length;drawDepth++;",
    ),
    ("/*draw.abort*/", "drawBatch.length=drawStart;"),
];
const RUNTIME_HOOK: &str = "/*draw.runtime*/";
const END_HOOK: &str = "/*draw.end*/";

pub(crate) fn turn(source: &str, runtime: Option<(&str, bool)>) -> Result<String, String> {
    let (script, viewport) = runtime.unwrap_or_default();
    let end = match (runtime.is_some(), viewport) {
        (true, true) => "finally{viewportEnd();drawDepth--;finishDraw();}",
        (true, false) => "finally{drawDepth--;finishDraw();}",
        (false, _) => "",
    };
    let source = crate::events::replace_once(source, RUNTIME_HOOK, script)?;
    let source = crate::events::replace_once(&source, END_HOOK, end)?;
    TURN_HOOKS.iter().try_fold(source, |text, (at, code)| {
        crate::events::replace_once(&text, at, if runtime.is_some() { code } else { "" })
    })
}

#[test]
fn seeded_drawing_hooks_refuse_a_missing_or_duplicate_anchor() {
    let source = include_str!("mutation.js");
    assert!(turn(source, Some(("", true)))
        .unwrap()
        .contains("finally{viewportEnd();"));
    assert!(turn(source, Some(("", false))).is_ok());
    for anchor in [RUNTIME_HOOK, END_HOOK]
        .into_iter()
        .chain(TURN_HOOKS.map(|(at, _)| at))
    {
        for replacement in [String::new(), anchor.repeat(2)] {
            assert!(
                turn(&source.replace(anchor, &replacement), Some(("", false)))
                    .unwrap_err()
                    .contains(anchor)
            );
        }
    }
}
