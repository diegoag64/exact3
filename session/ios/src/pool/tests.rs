use super::*;
use serde_json::json;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    io::Write,
    rc::Rc,
    time::{Duration, Instant},
};

pub(super) fn take_with_hourly_wait<T>(
    mut take: impl FnMut() -> Result<T, TakeError>,
) -> Result<T, TakeError> {
    const UNAVAILABLE: i32 = 77;
    let Some(seconds) = std::env::var_os("EXACT_IOS_POOL_WAIT_SECONDS") else {
        return take();
    };
    let seconds = seconds
        .to_str()
        .and_then(|seconds| seconds.parse::<u64>().ok())
        .filter(|seconds| *seconds > 0)
        .ok_or("EXACT_IOS_POOL_WAIT_SECONDS must be a positive integer")?;
    let result = wait_for_slot(Duration::from_secs(seconds), take);
    if let Err(TakeError::Occupied(message)) = &result {
        let _ = writeln!(
            std::io::stderr().lock(),
            "simulator unavailable after {seconds} s (exit {UNAVAILABLE}): {message}"
        );
        std::process::exit(UNAVAILABLE);
    }
    result
}

fn wait_for_slot<T>(
    wait: Duration,
    mut take: impl FnMut() -> Result<T, TakeError>,
) -> Result<T, TakeError> {
    let started = Instant::now();
    loop {
        let result = take();
        let remaining = wait.saturating_sub(started.elapsed());
        if !matches!(result, Err(TakeError::Occupied(_))) || remaining.is_zero() {
            return result;
        }
        std::thread::sleep(remaining.min(Duration::from_secs(1)));
    }
}

#[derive(Default)]
struct World {
    devices: BTreeMap<String, Value>,
    effects: Vec<Vec<String>>,
    containers: BTreeMap<String, PathBuf>,
    clipboards: BTreeMap<String, String>,
}
#[derive(Clone)]
struct Fake(Rc<RefCell<World>>);
impl Simctl for Fake {
    fn run(&self, a: &[&str]) -> Result<String, String> {
        let mut w = self.0.borrow_mut();
        if a[0] == "list" {
            let devices: Vec<_> = w
                .devices
                .values()
                .filter(|d| !a.contains(&"available") || d["isAvailable"] != false)
                .collect();
            return Ok(json!({"devices":{"iOS":devices}}).to_string());
        }
        w.effects.push(a.iter().map(|a| a.to_string()).collect());
        match a[0] {
            "create" => {
                let id = format!("device-{}", w.effects.len());
                w.devices.insert(
                    id.clone(),
                    json!({"name":a[1],"udid":id,
                    "deviceTypeIdentifier":"model","state":"Shutdown"}),
                );
                return Ok(id);
            }
            "get_app_container" => {
                return w
                    .containers
                    .get(a[1])
                    .map(|p| p.display().to_string())
                    .ok_or("No such file or directory".into())
            }
            "delete" => {
                w.devices.remove(a[1]);
            }
            "boot" => {
                w.devices.get_mut(a[1]).unwrap()["state"] = json!("Booted");
            }
            "shutdown" => {
                w.devices.get_mut(a[1]).unwrap()["state"] = json!("Shutdown");
            }
            "pbcopy" => {
                w.clipboards.remove(a[1]);
            }
            "bootstatus" | "erase" | "uninstall" | "keychain" => {}
            _ => panic!("undeclared fake command {a:?}"),
        }
        Ok(String::new())
    }
}
struct Fixture {
    pool: Pool<Fake>,
    root: PathBuf,
}
impl Fixture {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!("exact-pool-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let sim = Fake(Rc::new(RefCell::new(World::default())));
        sim.0.borrow_mut().devices.insert(
            "foreign".into(),
            json!({"udid":"foreign",
            "name":"another-simulator","state":"Booted","deviceTypeIdentifier":"model"}),
        );
        let pool = Pool {
            root: root.join("pool"),
            registry: Registry::at(root.join("registry")),
            sim,
        };
        Self { pool, root }
    }
    fn take(&self, name: &str, now: u64) -> (Row, Claim) {
        self.pool
            .take(
                Holder::current(name, Path::new("fixture")).unwrap(),
                "host.app",
                now,
                false,
                |_| Ok(()),
            )
            .unwrap()
    }
    fn effects(&self, command: &str) -> usize {
        self.pool
            .sim
            .0
            .borrow()
            .effects
            .iter()
            .filter(|a| a[0] == command)
            .count()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn pool_stage_acceptance_and_kept_boot_seed() {
    let f = Fixture::new("stages");
    let (mut keeper, mut kc) = f.take("keeper", 1);
    let (mut row, mut claim) = f.take("first", 2);
    let id = row.id.clone();
    f.pool.release(&mut row, &mut claim, 3).unwrap();
    keeper.app = None; // A dead creator leaves a boot in progress beside the clean device.
    f.pool.save(&keeper).unwrap();
    kc.release().unwrap();
    let mut stages = vec![];
    let (mut next, mut nc) = f
        .pool
        .take(
            Holder::current("next", Path::new("app")).unwrap(),
            "next.app",
            4,
            false,
            |s| {
                stages.push(s.to_owned());
                Ok(())
            },
        )
        .unwrap();
    let accepts = |id: &str, stages: &[String]| id == row.id && stages.is_empty();
    assert!(accepts(&next.id, &stages));
    stages.push("simulator boot".into());
    assert!(!accepts(&id, &stages), "a seeded boot stage is refused");
    f.pool.release(&mut next, &mut nc, 5).unwrap();
    assert_eq!(f.effects("create"), 2);
    assert_eq!(f.effects("boot"), 2);
    assert_eq!(f.effects("delete"), 2);
    assert!(f.pool.sim.0.borrow().devices.contains_key("foreign"));
    assert!(f.pool.registry.list().unwrap().is_empty());
}

#[test]
fn seeded_previous_holder_data_is_removed_before_reuse() {
    let f = Fixture::new("data");
    let (_keeper, _kc) = f.take("keeper", 1);
    let (row, claim) = f.take("previous", 2);
    let container = f.root.join(format!(
        "{}/data/Containers/Data/Application/container",
        row.id
    ));
    fs::create_dir_all(&container).unwrap();
    let marker = container.join("private-data");
    fs::write(&marker, "previous holder").unwrap();
    f.pool
        .sim
        .0
        .borrow_mut()
        .containers
        .insert(row.id.clone(), container);
    f.pool
        .sim
        .0
        .borrow_mut()
        .clipboards
        .insert(row.id.clone(), "previous holder".into());
    drop(claim); // The dead holder leaves a dirty, durable row.
    assert!(marker.exists(), "the retained seed starts readable");
    let (next, _claim) = f.take("next", 3);
    assert_eq!(row.id, next.id);
    assert!(
        !marker.exists(),
        "cleanup must refuse readable previous data"
    );
    assert_eq!(f.effects("uninstall"), 1);
    assert!(!f.pool.sim.0.borrow().clipboards.contains_key(&row.id));
    assert_eq!(f.effects("keychain"), 1);
}

#[test]
fn seeded_duplicate_session_and_unbounded_pool_are_refused() {
    let f = Fixture::new("bound");
    let (first, _a) = f.take("first", 1);
    let (second, b) = f.take("second", 2);
    assert_ne!(
        first.id, second.id,
        "two live sessions cannot share a device"
    );
    let take = || {
        f.pool.take(
            Holder::current("third", Path::new("app")).unwrap(),
            "app",
            3,
            false,
            |_| Ok(()),
        )
    };
    let error = wait_for_slot(Duration::ZERO, &take).err().unwrap();
    let TakeError::Occupied(error) = error else {
        panic!("live holders must be reported as unavailable: {error:?}");
    };
    assert!(
        error.contains("limit 2") && error.contains("first") && error.contains("second"),
        "{error}"
    );
    drop(b);
    let (reused, _claim) = wait_for_slot(Duration::ZERO, take).unwrap();
    assert_eq!(reused.id, second.id);
    assert_eq!(f.effects("create"), LIMIT);
}

#[test]
fn seeded_dead_holder_is_reclaimed_by_process_identity() {
    let f = Fixture::new("dead");
    let (mut row, mut claim) = f.take("old", 1);
    row.app = None; // The creation record survives, but bootstatus has not completed.
    f.pool.save(&row).unwrap();
    claim.release().unwrap();
    let mut dead = Holder::current("dead", Path::new("app")).unwrap();
    dead.process.push_str("-stale");
    let stale = f.pool.registry.claim(&row.resource(), dead, None).unwrap();
    let (next, claim) = f.take("new", 2);
    assert_eq!(next.id, row.id);
    assert!(claim.reclaimed);
    assert_eq!(f.effects("boot"), 1);
    assert_eq!(f.effects("bootstatus"), 2);
    drop(stale); // An old token must not release the replacement.
    assert!(f
        .pool
        .registry
        .list()
        .unwrap()
        .iter()
        .any(|l| l.holder.session == "new" && l.alive));
}

#[test]
fn seeded_foreign_device_and_forged_container_are_never_touched() {
    let f = Fixture::new("foreign");
    let (mut row, _claim) = f.take("holder", 1);
    row.id = "foreign".into();
    f.pool.save(&row).unwrap();
    let error = f
        .pool
        .take(
            Holder::current("new", Path::new("app")).unwrap(),
            "app",
            IDLE_MS + 2,
            false,
            |_| Ok(()),
        )
        .err()
        .unwrap();
    assert!(String::from(error).contains("ownership differs"));
    assert!(!f
        .pool
        .sim
        .0
        .borrow()
        .effects
        .iter()
        .any(|a| a.iter().any(|a| a == "foreign")));
    assert!(f
        .pool
        .container(&row, Path::new("/outside/private"))
        .is_err());
}

#[test]
fn seeded_idle_device_is_deleted_on_the_next_pool_operation() {
    let f = Fixture::new("idle");
    let (_keeper, _kc) = f.take("keeper", 1);
    let (mut idle, mut ic) = f.take("idle", 2);
    f.pool.release(&mut idle, &mut ic, 3).unwrap();
    let (next, _nc) = f.take("next", IDLE_MS + 3);
    assert_ne!(next.id, idle.id);
    assert_eq!(f.effects("delete"), 1);
    assert!(!f.pool.sim.0.borrow().devices.contains_key(&idle.id));
}

#[test]
fn a_booted_free_device_precedes_a_shutdown_device() {
    let f = Fixture::new("booted-first");
    let (first, a) = f.take("first", 1);
    let (second, b) = f.take("second", 2);
    drop((a, b));
    f.pool
        .sim
        .0
        .borrow_mut()
        .devices
        .get_mut(&first.id)
        .unwrap()["state"] = json!("Shutdown");
    let (next, _claim) = f.take("next", 3);
    assert_eq!(next.id, second.id);
    assert_eq!(f.effects("boot"), 2);
}

#[test]
fn an_unavailable_device_still_counts_toward_the_bound() {
    let f = Fixture::new("unavailable");
    let (first, _a) = f.take("first", 1);
    let (_second, _b) = f.take("second", 2);
    f.pool
        .sim
        .0
        .borrow_mut()
        .devices
        .get_mut(&first.id)
        .unwrap()["isAvailable"] = json!(false);
    assert!(f
        .pool
        .take(
            Holder::current("third", Path::new("app")).unwrap(),
            "app",
            3,
            false,
            |_| Ok(())
        )
        .is_err());
    assert_eq!(f.effects("create"), 2);
    assert_eq!(f.pool.rows().unwrap().len(), 2);
}

#[test]
fn last_close_recovers_an_interrupted_device_id_record() {
    let f = Fixture::new("intent");
    let (mut keeper, mut kc) = f.take("keeper", 1);
    let (mut row, claim) = f.take("interrupted", 2);
    drop(claim);
    row.id.clear();
    f.pool.save(&row).unwrap();
    f.pool.release(&mut keeper, &mut kc, 3).unwrap();
    assert_eq!(f.effects("delete"), 2);
    assert!(f.pool.rows().unwrap().is_empty());
    assert!(f.pool.registry.list().unwrap().is_empty());
}

#[test]
fn a_test_creation_intent_without_an_id_cannot_adopt_a_same_name_device() {
    let f = Fixture::new("test-intent");
    let (mut row, claim) = f.take("previous", 1);
    drop(claim);
    let outside = std::mem::take(&mut row.id);
    row.disposable = true;
    f.pool.save(&row).unwrap();
    let (mut next, mut claim) = f.take("next", 2);
    assert_ne!(next.id, outside);
    f.pool.release(&mut next, &mut claim, 3).unwrap();
    assert!(f.pool.sim.0.borrow().devices.contains_key(&outside));
    assert_eq!(f.effects("delete"), 1);
}

#[path = "../../tests/support/shard_list.rs"]
mod shard_list;

#[test]
fn ignored_ios_library_shards_cover_the_harness() {
    if !module_path!().starts_with("exact_session_ios::") {
        return; // A UIKit fixture can borrow the pool without owning the iOS library's shards.
    }
    shard_list::assert_ignored_shards(
        &exact_apple_tool::root(),
        "cargo test -p exact-session-ios --lib",
        &["resident_tests::crash_holder_child"],
    );
}
