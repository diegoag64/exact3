use exact_engine_api::*;
use exact_engine_interim::{Interim, Links, DEFAULT_VIEWPORT};
use std::path::{Path, PathBuf};
struct Fixed;
impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}
fn construct(bytes: &[u8], links: Links) -> Result<Interim, String> {
    Interim::from_plan(bytes, 7, Box::new(Fixed), DEFAULT_VIEWPORT, links)
}
fn inputs(path: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            inputs(&path, out);
        } else if path.extension().is_some_and(|e| e == "contract") {
            out.push(path);
        }
    }
}
#[test]
fn requirements_refuse_seeded_router_omission() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plan = contract::compile_path(&root.join("apps/notes/app.contract")).unwrap();
    let bytes = plan.encode();
    let mut links = Interim::required_links(&bytes).unwrap();
    assert!(construct(&bytes, links).is_ok());
    links.router = None;
    assert!(construct(&bytes, links).err().unwrap().contains("router"));
}
#[test]
fn every_compiling_corpus_plan_admits_exactly_its_links_and_refuses_each_removal() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = vec![];
    for directory in ["apps", "contract/corpus"] {
        inputs(&root.join(directory), &mut files);
    }
    files.sort();
    let (mut compiled, mut refused, mut removals, mut opened, mut boot_refused) = (0, 0, 0, 0, 0);
    let mut failures = vec![];
    for path in &files {
        let plan = match contract::compile_path(path) {
            Ok(p) => p,
            Err(_) => {
                refused += 1;
                continue;
            }
        };
        let bytes = plan.encode();
        let links = Interim::required_links(&bytes).unwrap();
        compiled += 1;
        if let Err(error) = construct(&bytes, links) {
            failures.push(format!("{}: {error}", path.display()));
        }
        macro_rules! remove {
            ($($field:ident),* $(,)?) => {$(
                if links.$field.is_some() {
                    let mut subset = links;
                    subset.$field = None;
                    match construct(&bytes, subset) {
                        Err(error) if error.contains(stringify!($field)) => {},
                        _ => failures.push(format!("{}: removal of {} is not refused by name", path.display(), stringify!($field))),
                    }
                    removals += 1;
                }
            )*};
        }
        remove!(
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
        let url = plan
            .routes
            .iter()
            .map(|r| plan.str(r.pattern))
            .find(|r| !r.contains([':', '*']))
            .unwrap_or("/");
        // The runner's first turn avoids requiring the scene's wider role roster.
        let boot = exact_runner::Runner::boot_with_delivery_linked(
            links,
            plan.clone(),
            exact_engine_interim::Declared,
            exact_kernel::Kernel::with_monospace(),
            None,
            vec![],
            Default::default(),
            exact_runner::Viewport::sized(390., 844.),
            url,
        );
        match boot {
            Ok(_) => opened += 1,
            Err(error) => {
                let error = format!("{error:?}");
                if error.contains("not linked") || error.contains("missing links:") {
                    failures.push(format!("{}: {error}", path.display()));
                }
                boot_refused += 1;
            }
        }
    }
    println!("inputs {}, compiled {compiled}, compile refusals {refused}, removals {removals}, opened {opened}, boot refusals {boot_refused}", files.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!(compiled + refused, files.len());
    assert!(compiled > 0 && removals > 0);
}
