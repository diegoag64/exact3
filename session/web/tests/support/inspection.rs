use super::*;
use exact_session_host_interim::Interim;

fn source_app() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes")
}
pub(super) fn loaded(host: &mut dyn Host) {
    assert!(host.send(Record::Open("/".into())).result.is_ok());
    let Answered::Requests(work) = host.send(Record::Requests).result.unwrap() else {
        panic!("requests")
    };
    assert!(host
        .send(Record::Reply {
            capability: work[0].capability.clone(),
            reply: Completion::Response {
                status: 200,
                headers: vec![],
                body:
                    br#"[{"id":1,"title":"One"},{"id":2,"title":"Two"},{"id":3,"title":"Three"}]"#
                        .to_vec()
            },
        })
        .result
        .is_ok());
}
fn inspect(host: &mut dyn Host, id: &str) -> Value {
    let Answered::Inspected {
        file,
        site: exact_session_host::Site { source, tokens },
    } = host.send(Record::Inspect(id.into())).result.unwrap()
    else {
        panic!("inspection")
    };
    // The interface carries source and tokens, with no list-key field.
    json!({"file":file,"site":{"source":source,"tokens":tokens}})
}
fn agrees(actual: &Value, expected: &Value) -> bool {
    actual["file"] == expected["file"]
        && actual["site"]["source"]["start"] == expected["site"]["source"]["start"]
        && actual["site"]["source"]["end"] == expected["site"]["source"]["end"]
        && actual["site"]["tokens"] == expected["site"]["tokens"]
}

struct EngineInspection<'a>(&'a mut Web, &'a mut Interim);
impl Host for EngineInspection<'_> {
    fn about(&self) -> &About {
        self.0.about()
    }
    fn send(&mut self, record: Record) -> Answer {
        if matches!(record, Record::Inspect(_)) {
            self.1.send(record)
        } else {
            self.0.send(record)
        }
    }
}

/// The oracle is the engine's answer; after a page-only edit, that answer plus the edit.
/// A second engine cannot see that edit, so substituting it is refused by this path.
#[test]
fn inspection_acceptance_follows_the_page_and_refuses_an_engine_lookup() {
    let mut running = Running::launch("");
    let mut engine =
        Interim::launch(&source_app(), &running.scratch.path().join("reference")).unwrap();
    loaded(&mut running.host);
    loaded(&mut engine);
    for id in ["row-1", "row-2", "row-3", "title-3"] {
        assert!(
            agrees(&inspect(&mut running.host, id), &inspect(&mut engine, id)),
            "{id}"
        );
    }
    let keys = running
        .probe("['row-1','row-2','row-3'].map(id=>document.body.sessionHost.node(id).dataset.k)");
    assert_eq!(
        keys.as_array()
            .unwrap()
            .iter()
            .map(Value::to_string)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3
    );
    let mut expected = inspect(&mut engine, "title-3");
    let changed = expected["site"]["source"]["start"].as_u64().unwrap() + 1;
    expected["site"]["source"]["start"] = json!(changed);
    running.probe("document.body.sessionHost.inspect('title-3').site.source.start+=1");
    assert!(agrees(&inspect(&mut running.host, "title-3"), &expected));
    assert!(!agrees(
        &inspect(
            &mut EngineInspection(&mut running.host, &mut engine),
            "title-3"
        ),
        &expected
    ));
    eprintln!("seed refused: engine lookup ignores the page's changed site");
    // An element, not a test-id-to-template lookup, selects the page's entry.
    let expected = inspect(&mut engine, "row-3");
    running.probe("document.body.sessionHost.node('row-3').dataset.site=document.body.sessionHost.node('title-3').dataset.site");
    assert!(!agrees(&inspect(&mut running.host, "row-3"), &expected));
    eprintln!("seed refused: list row uses another element's site");
    assert!(running
        .host
        .send(Record::Inspect("missing".into()))
        .result
        .is_err());
    assert!(engine.send(Record::Close).result.is_ok());
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        if entry.file_name() == ".exact" {
            continue;
        }
        let dest = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), dest).unwrap();
        }
    }
}
fn table(running: &mut Running) -> Value {
    running.probe("['row-3','title-3'].map(id=>document.body.sessionHost.inspect(id))")
}
fn rewrite(running: &Running, stale: &Value) {
    for name in ["index.html", "routes/1.html", "404.html"] {
        let path = running.host.dir.join("publication").join(name);
        let html = std::fs::read_to_string(&path).unwrap();
        let seed = format!("for(const [id,entry]of ['row-3','title-3'].map((id,i)=>[id,{}[i]])){{const row=hostFind(hostRows,id);if(row)hostSites[Number(row.attrs['data-site'])]=entry;}}", stale);
        // The seeded entries come from the previous build, installed after every commit.
        let seeded = html.replace(
            "hostRows=prepared;hostApplied++;",
            &format!("hostRows=prepared;{seed}hostApplied++;"),
        );
        assert_ne!(seeded, html);
        std::fs::write(path, seeded).unwrap();
    }
}
#[test]
fn inspection_acceptance_rebuilds_sites_and_refuses_the_previous_plan_table() {
    let scratch = tempfile::tempdir().unwrap();
    let app = scratch.path().join("app");
    copy(&source_app(), &app);
    let stale = {
        let mut old = Running::app("", &app);
        loaded(&mut old.host);
        table(&mut old)
    };
    let source = app.join("app.contract");
    std::fs::write(
        &source,
        format!("\n\n{}", std::fs::read_to_string(&source).unwrap()),
    )
    .unwrap();
    let mut fresh = Running::app("", &app);
    let mut engine = Interim::launch(&app, &fresh.scratch.path().join("reference")).unwrap();
    loaded(&mut fresh.host);
    loaded(&mut engine);
    for (i, id) in ["row-3", "title-3"].into_iter().enumerate() {
        let expected = inspect(&mut engine, id);
        assert!(agrees(&inspect(&mut fresh.host, id), &expected));
        assert!(!agrees(&stale[i], &expected));
    }
    let mut seeded = Running::app("", &app);
    rewrite(&seeded, &stale);
    loaded(&mut seeded.host);
    for id in ["row-3", "title-3"] {
        assert!(!agrees(
            &inspect(&mut seeded.host, id),
            &inspect(&mut engine, id)
        ));
    }
    eprintln!("seed refused: previous plan's sites after a source rebuild");
    assert!(engine.send(Record::Close).result.is_ok());
}

#[test]
fn inspection_development_bytes_and_printed_positions() {
    let scratch = tempfile::tempdir().unwrap();
    let out = scratch.path().join("publication");
    let result = exact_static_web::build(&exact_static_web::Build {
        app: source_app(),
        out: out.clone(),
        development: true,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let source = std::fs::read_to_string(source_app().join("app.contract")).unwrap();
    let mut total = 0;
    for name in ["index.html", "routes/1.html", "404.html"] {
        let html = std::fs::read_to_string(out.join(name)).unwrap();
        let start = html.find(",hostSites=").unwrap();
        let value = start + ",hostSites=".len();
        let mut reader = serde_json::Deserializer::from_str(&html[value..]).into_iter::<Value>();
        let sites = reader.next().unwrap().unwrap();
        let end = value + reader.byte_offset();
        for site in sites.as_array().unwrap() {
            let offset = site["site"]["source"]["start"].as_u64().unwrap() as usize;
            let prefix = &source[..offset];
            assert_eq!(
                site["position"][0],
                prefix.bytes().filter(|b| *b == b'\n').count() + 1
            );
            assert_eq!(
                site["position"][1],
                prefix.rsplit('\n').next().unwrap().len() + 1
            );
        }
        // Count precisely the new table, element attributes and lookup in this publication.
        let mut before = format!("{}{}", &html[..start], &html[end..]);
        let method = before.find("  inspect(id){").unwrap();
        let next = before[method..].find("  open:hostOpen,").unwrap() + method;
        before.replace_range(method..next, "");
        for id in (0..sites.as_array().unwrap().len()).rev() {
            before = before.replace(&format!(",'data-site':{id}"), "");
        }
        let added = html.len() - before.len();
        total += added;
        eprintln!(
            "inspection development bytes: {name}: +{added} raw ({} total)",
            html.len()
        );
    }
    eprintln!("inspection development bytes: notes total: +{total} raw");
}
