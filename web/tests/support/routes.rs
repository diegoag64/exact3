use super::generate::{self, Case};
use exact_kernel::{Kernel, PropId};
use exact_runner::{Runner, Value as Vm};
use serde_json::{json, Value};
use std::collections::BTreeSet;
pub fn admission(plan: &exact_plan::Plan, raw: &str) -> Value {
    match exact_engine_host::web_entry_url(plan, raw) {
        Ok(url) => json!({"status":200,"url":url}),
        Err(r) => {
            json!({"status":if r.reason == exact_location::Reason::UnknownRoute {404}else{400},
            "refusal":{"reason":format!("{:?}",r.reason),"detail":r.detail,"fix":r.fix}})
        }
    }
}
struct Trace {
    runner: Runner<()>,
    url: String,
    visits: Value,
    selected: Vec<(u64, String)>,
    top: u64,
    requests: Vec<Value>,
    spent: BTreeSet<u64>,
    retired: BTreeSet<u64>,
    deliveries: Vec<Value>,
    frames: Vec<Value>,
    entry: Value,
    title: String,
    history_position: i64,
    history_entries: usize,
    browser_urls: Vec<String>,
    browser_visits: Vec<u64>,
    browser_tabs: Vec<String>,
    selected_tab: String,
    traversal: bool,
}
impl Trace {
    fn frame(&mut self) {
        let mut removed = vec![];
        if let Some(c) = self.runner.take_router_change() {
            self.url = c.location();
            self.top = c.top;
            let tab = match self.runner.slot("nav").unwrap() {
                Vm::Record(r) => r[0].as_str().unwrap().to_owned(),
                _ => panic!(),
            };
            let tab_changed = tab != self.selected_tab;
            let old = &self.selected;
            let selected = match self.runner.slot("nav").unwrap() {
                Vm::Record(r) => match &r[1] {
                    Vm::List(tabs) => tabs
                        .iter()
                        .find_map(|t| match t {
                            Vm::Record(t) if t[0] == r[0] => match &t[1] {
                                Vm::List(entries) => Some(
                                    entries
                                        .iter()
                                        .map(|e| match e {
                                            Vm::Record(e) => (
                                                if let Vm::Number(id) = e[0] {
                                                    id as u64
                                                } else {
                                                    panic!()
                                                },
                                                e[2].as_str().unwrap().to_owned(),
                                            ),
                                            _ => panic!(),
                                        })
                                        .collect::<Vec<_>>(),
                                ),
                                _ => None,
                            },
                            _ => None,
                        })
                        .unwrap(),
                    _ => panic!(),
                },
                _ => panic!(),
            };
            let new = &selected;
            let same = |a: &[(u64, String)], b: &[(u64, String)]| {
                a.iter().map(|e| e.0).eq(b.iter().map(|e| e.0))
            };
            let top = c.visits.iter().find(|(id, _)| *id == c.top).unwrap();
            if !self.traversal {
                let prefix = same(old, &new[..old.len().min(new.len())]);
                let target = (!tab_changed && new.len() < old.len())
                    .then(|| {
                        self.browser_visits
                            .iter()
                            .zip(&self.browser_urls)
                            .enumerate()
                            .rev()
                            .find(|(i, (id, url))| {
                                *i < self.history_position as usize
                                    && **id == top.0
                                    && *url == &top.1
                            })
                            .map(|(i, _)| i)
                    })
                    .flatten();
                if let Some(index) = target {
                    self.history_position = index as i64;
                } else if !old.is_empty() && (tab_changed || prefix && new.len() > old.len()) {
                    self.history_position += 1;
                    self.browser_urls.truncate(self.history_position as usize);
                    self.browser_visits.truncate(self.history_position as usize);
                    self.browser_tabs.truncate(self.history_position as usize);
                }
            }
            let index = self.history_position as usize;
            self.browser_urls
                .resize((index + 1).max(self.browser_urls.len()), String::new());
            self.browser_visits.resize(self.browser_urls.len(), 0);
            self.browser_urls[index] = top.1.clone();
            self.browser_visits[index] = top.0;
            self.browser_tabs
                .resize(self.browser_urls.len(), String::new());
            self.browser_tabs[index] = tab.clone();
            self.selected_tab = tab;
            self.history_entries = self.browser_urls.len();
            self.selected = selected;
            self.visits = json!(c.visits);
            removed = c.removed;
        }
        self.requests.extend(self.runner.take_requests().into_iter().map(|w|json!({"ticket":w.ticket,"method":w.request.method,"url":w.request.url,"headers":w.request.headers,"body":String::from_utf8(w.request.body).unwrap(),"forced":w.forced})));
        // A retired request's abort is a completion: the host delivers it and the door answers Cancelled.
        let tickets: Vec<u64> = self
            .requests
            .iter()
            .map(|w| w["ticket"].as_u64().unwrap())
            .collect();
        for ticket in tickets {
            if !self.spent.contains(&ticket)
                && !self.runner.holds(ticket)
                && self.retired.insert(ticket)
            {
                let aborted = exact_runner::Outcome::Failed {
                    kind: exact_runner::FailureKind::Refused,
                    message: "aborted".into(),
                };
                self.runner
                    .fulfill(ticket, aborted)
                    .expect("a retired ticket's abort is dropped");
                self.deliveries
                    .push(json!({"ticket":ticket,"verdict":"Cancelled"}));
            }
        }
        let read = |id: &str, prop| {
            self.runner
                .kernel()
                .find_by_test_id(id)
                .into_iter()
                .filter_map(|key| self.runner.kernel().node_by_key(key))
                .find(|n| !self.runner.inactive(n.id))
                .and_then(|n| n.props.str(prop))
                .unwrap_or("")
                .to_owned()
        };
        let visible = if self.url.starts_with("/items/") {
            "item"
        } else if self.url.starts_with("/notes/") {
            "note"
        } else if self.url.starts_with("/about") {
            "about"
        } else {
            "home"
        };
        let tables = exact_scene::walk(
            self.runner.kernel(),
            &exact_scene::Facts {
                visits: &serde_json::from_value::<Vec<(u64, String)>>(self.visits.clone()).unwrap(),
                ..Default::default()
            },
        )
        .unwrap();
        let mut scene = exact_scene::Snapshot::default();
        scene
            .apply(
                &exact_scene::Producer::new(1, 1)
                    .unwrap()
                    .next(tables)
                    .unwrap()
                    .unwrap(),
            )
            .unwrap();
        let nodes:Vec<Value>=scene.reading_order().into_iter().map(|id|{let n=self.runner.kernel().node(id).unwrap();
            json!({"id":n.props.str(PropId::TestId).unwrap_or(""),"text":n.props.str(PropId::Text).unwrap_or(""),"input":scene.item(id).is_some_and(|n|n.node.flags & exact_scene::flag::FOCUSABLE !=0),"press":scene.item(id).is_some_and(|n|n.node.flags & exact_scene::flag::PRESSABLE !=0)})}).collect();
        let notes =
            self.runner.plan().resources.len() > 1 && self.runner.plan().mutations.len() == 1;
        self.frames.push(json!({"entry":self.entry,"url":self.url,"visits":self.visits,"visit":self.top,"removed":removed,
            "painted":nodes.iter().filter_map(|n|n["text"].as_str().filter(|s|!s.is_empty())).collect::<BTreeSet<_>>(),"plain":nodes,"heading":read("heading",PropId::Text),"pending":read("pending",PropId::Text),"failed":read("failed",PropId::Text),"title":self.title,"count":read("count",PropId::Text),"value":read("title",PropId::Value),"visible":visible,
            "historyPosition":self.history_position,"historyEntries":self.history_entries,"requests":self.requests,"cancelled":self.retired,"deliveries":self.deliveries}));
        if self.runner.plan().slots.iter().any(|s| s.owner.is_some()) {
            self.frames.last_mut().unwrap()["detail"] = self
                .runner
                .resource("product")
                .map(|v| {
                    if let Vm::Record(f) = v {
                        json!([f[0].as_str().unwrap(), f[1].as_str().unwrap()])
                    } else {
                        json!(["", ""])
                    }
                })
                .unwrap();
        }
        if notes {
            let f = self.frames.last_mut().unwrap();
            f["list"] = json!([read("title-1", PropId::Text), read("title-2", PropId::Text)]);
            f["error"] = json!(read("error", PropId::Text));
            f["detail"] = self
                .runner
                .resource("detail")
                .map(|v| {
                    if let Vm::Record(f) = v {
                        json!([
                            if let Vm::Number(n) = f[0] { n } else { 0. },
                            f[1].as_str().unwrap()
                        ])
                    } else {
                        json!([0, ""])
                    }
                })
                .unwrap_or(json!([0, ""]));
        }
    }
    fn step(&mut self, step: &Value, notes: bool) -> Result<(), String> {
        let op = step["op"].as_str().unwrap();
        self.traversal = false;
        let raw = step["url"].as_str().unwrap_or("");
        match op {
            "reply" => {
                let ticket = step["ticket"].as_u64().unwrap();
                let verdict = if self.spent.contains(&ticket) {
                    "Consumed"
                } else if !self.runner.holds(ticket) {
                    "Cancelled"
                } else {
                    self.spent.insert(ticket);
                    let w = self
                        .requests
                        .iter()
                        .find(|w| w["ticket"] == ticket)
                        .ok_or("reply names no released ticket")?;
                    let id = w["url"].as_str().unwrap().rsplit('/').next().unwrap();
                    let body = if !step["body"].is_null() {
                        step["body"].clone()
                    } else if id == "notes" {
                        json!([{"id":1,"title":"One"},{"id":2,"title":"Two"}])
                    } else {
                        json!({"id":if id=="1"{json!(1)}else if id=="2"{json!(2)}else{json!(id)},"title":format!("Answer {ticket}")})
                    };
                    self.runner
                        .fulfill(
                            ticket,
                            if step["status"] == 0 {
                                exact_runner::Outcome::Failed {
                                    kind: exact_runner::FailureKind::Network,
                                    message: "scheduled failure".into(),
                                }
                            } else {
                                exact_runner::Outcome::Response(exact_runner::Response {
                                    status: step["status"].as_u64().unwrap_or(200) as u16,
                                    headers: vec![],
                                    body: body.to_string().into_bytes(),
                                })
                            },
                        )
                        .map_err(|e| format!("{e:?}"))?;
                    "Accepted"
                };
                self.deliveries
                    .push(json!({"ticket":ticket,"verdict":verdict}));
            }
            "quiet" => {}
            "reload" => {
                let carried = exact_runner::Carried {
                    router: self.runner.carry().router,
                    ..Default::default()
                };
                let plan = self.runner.plan().clone();
                self.entry = admission(&plan, &self.url);
                self.runner = Runner::boot_carrying(
                    plan,
                    (),
                    Kernel::with_monospace(),
                    &carried,
                    Default::default(),
                    &self.url,
                )
                .map_err(|e| format!("{e:?}"))?;
                if !self.runner.route_matches(&self.url) {
                    self.entry["status"] = json!(404);
                }
                self.requests.clear();
                self.spent.clear();
                self.retired.clear();
                self.deliveries.clear();
            }
            "press" => {
                let key = self
                    .runner
                    .kernel()
                    .find_first_by_test_id(step["id"].as_str().unwrap())
                    .ok_or("missing notes control")?;
                let node = self.runner.kernel().node_by_key(key).unwrap().id;
                self.runner
                    .dispatch(node, exact_runner::Event::Press)
                    .map_err(|e| format!("{e:?}"))?;
            }
            "back" | "forward"
                if (op == "back" && self.history_position > 0)
                    || (op == "forward"
                        && (self.history_position as usize) + 1 < self.history_entries) =>
            {
                self.traversal = true;
                self.history_position += if op == "back" { -1 } else { 1 };
                let index = self.history_position as usize;
                let target = self.browser_visits[index];
                let url = &self.browser_urls[index];
                if self.browser_tabs[index] != self.selected_tab {
                    let key = self
                        .runner
                        .kernel()
                        .find_first_by_test_id(&format!("tab-{}", self.browser_tabs[index]))
                        .ok_or("missing tab control")?;
                    let node = self.runner.kernel().node_by_key(key).unwrap().id;
                    self.runner
                        .dispatch(node, exact_runner::Event::Press)
                        .map_err(|e| format!("{e:?}"))?;
                }
                if self
                    .selected
                    .iter()
                    .any(|(id, u)| *id == target && u == url)
                    && self.browser_tabs[index] == self.selected_tab
                {
                    self.runner
                        .host_back_to(self.top, target)
                        .map_err(|e| format!("{e:?}"))?;
                } else {
                    self.runner.host_go(url).map_err(|e| format!("{e:?}"))?;
                }
            }
            "back" | "forward" => {}
            "land" => {
                self.runner.land_then();
            }
            "edit" if self.runner.plan().slots.iter().any(|s| s.owner.is_some()) => {
                if let Some(key) = self.runner.kernel().find_first_by_test_id("title") {
                    let id = self.runner.kernel().node_by_key(key).unwrap().id;
                    self.runner
                        .dispatch(
                            id,
                            exact_runner::Event::Input(step["value"].as_str().unwrap().into()),
                        )
                        .map_err(|e| format!("{e:?}"))?;
                }
            }
            "edit" => {
                self.runner
                    .act("edit", vec![Vm::str(step["value"].as_str().unwrap())])
                    .map_err(|e| format!("{e:?}"))?;
            }
            "increment" | "save" | "refresh" | "cancelPrerequisite" => {
                self.runner
                    .act(if op == "refresh" { "refreshItem" } else { op }, vec![])
                    .map_err(|e| format!("{e:?}"))?;
            }
            "push" | "replace" | "go" | "open" => {
                let plan = self.runner.plan();
                if let Ok(url) = exact_engine_host::canonical_url(plan, Some(raw)) {
                    if notes {
                        if op == "push" {
                            let id = url
                                .rsplit('/')
                                .next()
                                .unwrap()
                                .parse::<f64>()
                                .map_err(|_| "notes has no push action for this URL")?;
                            self.runner
                                .act("open", vec![Vm::Number(id)])
                                .map_err(|e| format!("{e:?}"))?;
                        } else if op == "open" {
                            self.runner.host_go(&url).map_err(|e| format!("{e:?}"))?;
                        } else if op == "go" {
                            self.runner.host_go(&url).map_err(|e| format!("{e:?}"))?;
                        } else {
                            return Err(format!("notes has no {op} action"));
                        }
                    } else {
                        self.runner
                            .act("choose", vec![Vm::str(&url)])
                            .map_err(|e| format!("{e:?}"))?;
                        let key = self
                            .runner
                            .kernel()
                            .find_first_by_test_id(if op == "replace" { "replaceTo" } else { op })
                            .ok_or("missing action control")?;
                        let view = self.runner.kernel().node_by_key(key).unwrap().id;
                        self.runner
                            .dispatch(view, exact_runner::Event::Press)
                            .map_err(|e| format!("{e:?}"))?;
                    }
                }
            }
            _ => return Err(format!("unimplemented product operation {op}")),
        }
        self.frame();
        Ok(())
    }
}
pub fn subject(subject: &str) -> (exact_plan::Plan, String) {
    let plan =
        contract::compile_path(&generate::root().join(subject).join("app.contract")).unwrap();
    let manifest: Value = serde_json::from_slice(
        &std::fs::read(generate::root().join(subject).join("app.json")).unwrap(),
    )
    .unwrap();
    (
        plan,
        manifest["name"].as_str().expect("fixture title").to_owned(),
    )
}
pub fn trace(c: &Case) -> Value {
    let (plan, title) = subject(&c.subject);
    trace_plan(c, plan, title)
}
pub fn trace_plan(c: &Case, plan: exact_plan::Plan, title: String) -> Value {
    let mut entry = admission(&plan, &c.entry);
    if entry.get("refusal").is_some() {
        return json!({"name":c.name,"scenario":c,"entry":entry,"expected":[{"entry":entry,"url":c.entry}],"steps":[],"observe":c.observe});
    }
    let url = entry["url"].as_str().unwrap().to_owned();
    let runner =
        Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), &url).unwrap();
    // LLP 1172.011 E3: every URL no pattern matches is answered 404, an authored not-found page included.
    if !runner.route_matches(&url) {
        entry["status"] = json!(404);
    }
    let mut t = Trace {
        runner,
        url,
        top: 0,
        visits: json!([]),
        selected: vec![],
        requests: vec![],
        spent: BTreeSet::new(),
        retired: BTreeSet::new(),
        deliveries: vec![],
        frames: vec![],
        entry,
        title,
        history_position: 0,
        history_entries: 0,
        browser_urls: vec![],
        browser_visits: vec![],
        browser_tabs: vec![],
        selected_tab: String::new(),
        traversal: false,
    };
    t.frame();
    let initial_entry = t.entry.clone();
    let mut refusal = None;
    for step in &c.steps {
        if let Err(reason) = t.step(step, c.subject == generate::NOTES) {
            refusal = Some(reason);
            break;
        }
    }
    json!({"name":c.name,"scenario":c,"entry":initial_entry,"expected":t.frames,"steps":c.steps,"observe":c.observe,"unavailable":refusal})
}
