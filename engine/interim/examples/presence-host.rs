use exact_kernel::Kernel;
use exact_plan::{Plan, Value};
use exact_runner::presence::{Backend, MemoryVault, Vault};
use exact_runner::{DataError, DataSource, Dispatch, Event, Outcome, Reply, Request, Runner, Work};
use std::sync::{Arc, Mutex};

const GRANTS: &str = "secret.keep token user-presence optional";

struct Source;

impl DataSource for Source {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }

    fn grants(&self) -> &str {
        GRANTS
    }
}

fn main() {
    let plan = std::fs::read(std::env::args_os().nth(1).expect("supply a counter plan")).unwrap();
    let vault = MemoryVault::default();
    vault.clone().put_plain("token", Some(b"secret")).unwrap();
    let grants = exact_runner::grants::parse(GRANTS).unwrap();
    let backend = Backend::new(
        Box::new(vault.clone()),
        grants
            .presence()
            .map(|(name, policy)| (name.to_owned(), Some(policy)))
            .collect(),
    );
    let mut snapshot = backend.snapshot_entries(true);
    snapshot.extend(vault.memory().plain);
    let mut runner = Runner::boot_stored(
        Plan::decode(&plan).unwrap(),
        Source,
        Kernel::with_monospace(),
        snapshot,
        Default::default(),
        "/",
    )
    .unwrap();
    runner.install_presence(backend, None);
    let request = Request::native(br#"{"presence":"protect","name":"token"}"#.to_vec());
    let Dispatch::Run(Work::Later(work)) = runner.native_work(&request) else {
        panic!("the backend handles the protect call");
    };
    let reply = Arc::new(Mutex::new(None));
    let received = reply.clone();
    work(Reply::new(move |outcome| {
        *received.lock().unwrap() = Some(outcome);
    }));
    let Some(Outcome::Response(response)) = reply.lock().unwrap().take() else {
        panic!("the protect call completes");
    };
    assert_eq!(response.body, b"{}");
    let button = runner.kernel().find_first_by_test_id("add").unwrap();
    let id = runner.kernel().node_by_key(button).unwrap().id;
    runner.dispatch(id, Event::Press).unwrap();
    assert_eq!(runner.slot("count"), Some(&Value::Number(1.)));
    assert!(runner.store().locked("token"));
    assert!(vault.memory().plain.is_empty());
}
