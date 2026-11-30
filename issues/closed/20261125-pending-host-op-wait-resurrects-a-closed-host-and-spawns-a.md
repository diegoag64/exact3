# Pending host `Op::Wait` resurrects a closed host and spawns a duplicate host during `StartOpen`

**Status:** Closed
**Systems:** resident session server / host lifecycle / wait queue / open handles
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Stopped Running::holds and Running::reopen from launching absent hosts, gated parked host waits against active StartOpen handles, and closed any displaced host in Running::adopt.
**Severity:** P1
**Related:** LLP 1184 (Mid-flight cancellation and teardown)

Verification: verified by running.

At `9166f412`, `serve()` in `session/src/lib.rs:1040-1071` re-evaluates queued host waits by calling `hosts.holds(host, &w.until)` (`session/src/lib.rs:1052`), and `Running::holds` (`session/src/hosts.rs:1300-1307`) calls `self.get(name)` (`session/src/hosts.rs:1301`) rather than `self.held.get_mut(name)`. Because `self.get(name)` (`session/src/hosts.rs:916-985`) launches and inserts a fresh host whenever `name` is absent from `self.held`, and `waiting.retain_mut` neither cancels waits for closed hosts nor checks `handles.blocked_host(host)`, two host-lifecycle failures occur whenever a client has a pending `Op::Wait { host: Some(name), .. }`:

1. **Host close resurrection:** When another client sends `Op::Host { host: name, record: Record::Close }` (`session/src/lib.rs:998`), `Running::record` (`session/src/hosts.rs:1095-1102`) increments `self.sent += 1` and calls `self.end(name)`, removing `name` from `self.held`, closing the host, and deleting `<dir>/<name>`. At the bottom of the same `serve()` iteration (`session/src/lib.rs:1042-1053`), `moved` is `true` because `hosts.sent` changed, so `waiting.retain_mut` calls `hosts.holds(name, &w.until)` -> `hosts.get(name)`, immediately launching a brand-new host for `name` and re-inserting it into `self.held`.
2. **Duplicate concurrent host during `StartOpen`:** When another client sends `Op::StartOpen { host: name, url }` (`session/src/lib.rs:905-911`), `Handles::start` (`session/src/handles.rs:88`) calls `hosts.detach(&host)` (`session/src/hosts.rs:1377-1389`), removing `name` from `hosts.held` and handing it plus `<dir>/<name>` to the background open worker thread. `Handles::blocked` (`session/src/handles.rs:42-70`) is only checked on newly arriving requests (`session/src/lib.rs:898`), never in `waiting.retain_mut`. When the parked wait expires (`w.by <= now`) or any other session op increments `state.turns()` or `hosts.sent`, `waiting.retain_mut` calls `hosts.holds(name, &w.until)` -> `hosts.get(name)`, launching a second concurrent host for `name` into the same `<dir>/<name>` directory owned by the in-flight open worker. When the worker finishes, `hosts.adopt(*task)` (`session/src/hosts.rs:1400`) runs `self.held.append(&mut task.held)`, silently overwriting and dropping the duplicate host without sending `Record::Close`.

### Trigger
Connect two clients to a resident session (the accept loop at `session/src/lib.rs:687-698` spawns a thread per Unix socket client):
1. Open host `web` (or `ios` / `engine`), then on Client A send `Op::Wait { host: Some("web"), until: Until::Shows { .. }, within_ms: 10000 }` whose condition does not yet hold so it parks in `waiting`.
2. On Client B send either:
   - (a) `Op::Host { host: "web", record: Record::Close }` (`exact close web`), or
   - (b) `Op::StartOpen { host: "web", url: "/" }` (`exact open --handle web /`), then let Client A's wait reach `within_ms` (or run any op advancing `state.turns()` or `hosts.sent`) while the open worker is in flight.

### Actual vs. Expected
- **Actual:** In (a), `Record::Close` returns `Ok(Answer::Closed(_))` while immediately resurrecting `web` on the same turn. In (b), a second concurrent `web` host launches while the open handle is still running, sharing `<dir>/web`, and is later overwritten and leaked unclosed when `hosts.adopt(*task)` completes.
- **Expected:** Per `session/src/hosts.rs:14-15` ("A close ends a host and the session forgets it"), `session/src/hosts.rs:855` ("a read never launches a host"), `session/src/handles.rs:42-70` (operations targeting a host with a running open handle must be blocked with `Code::Busy`), and `rules/RULES.md` P12 ("One owner per state"), `Running::holds` must never launch an absent host; closing a host must cancel/fail pending waits for that host without relaunching it; and pending waits on a host detached by `StartOpen` must not touch or relaunch that host while the open handle owns it.

### Verification & Siblings
Verified by reading and by running a standalone probe against `exact_session` and `exact_session_host` at `9166f412` using a mock `"web"` carrier counting launches, closes, and live instances:
- **Scenario 1 (Close):** Initial open recorded `launches=1, closes=0`. With Client A parked in `Op::Wait`, Client B's `Record::Close` returned `Answer::Closed`, and immediately `launches=2, closes=1, live=1` (host resurrected on the closing turn).
- **Scenario 2 (`StartOpen`):** Initial open recorded `launches=1, live=1`. With Client A parked in `Op::Wait (within_ms: 200)` and Client B's `Op::StartOpen` paused inside the open worker, wait expiry caused `launches=2, live=2, max_live=2` while `StartOpen` was still running; after `StartOpen` completed and the session closed, `launches=2, closes=1` (the duplicate host was overwritten by `hosts.adopt` and never received `Record::Close`).

Sibling sites checked:
- `session/src/hosts.rs:856-862` (`why_build`), `session/src/hosts.rs:894-897` (`hear`), and `session/src/hosts.rs:992-1001` (`selection`): already use `self.held.get_mut(name)` and never launch an absent host.
- `session/src/lib.rs:982` (`Msg::Edit`): checks `handles.blocked_host(&host)` before touching `hosts`.
- `session/src/hosts.rs:1148-1155` (`Running::reopen`): calls `self.get(name)` before checking `held.journal`, so calling `Op::ReopenHost` on a closed/unopened host also launches a fresh host before returning `Code::UnknownCheckpoint` (worth fixing alongside `holds` by using `self.held.get_mut(name)`).
- `session/src/hosts.rs:1400` (`Running::adopt`): `self.held.append(&mut task.held)` blindly overwrites any existing key without closing it.

### Suggested Fix & Regression Test
1. Change `Running::holds` (`session/src/hosts.rs:1300-1307`) to look up `self.held.get_mut(name)` instead of `self.get(name)` and return a distinct closed/unheld error (never launching a host).
2. On `Record::Close` (`session/src/lib.rs:998` / `hosts.rs:1095-1102`), fail and remove any `Waiting` entries targeting that host (e.g., `Code::Closed` or `Code::NoHost`).
3. On `Op::StartOpen` (`session/src/lib.rs:905-911`), either refuse `StartOpen` while a host wait is active, cancel pending waits for that host with `Code::Busy`, or skip polling waits whose host is `handles.blocked_host(host)` in `waiting.retain_mut` (failing with `Code::Busy` or `Code::Missed` on expiry without calling `hosts.holds`). Also check `self.held.get_mut(name)` in `Running::reopen`.
4. Add regression tests in `session/src/hosts_tests.rs` or `session/tests/handles.rs` covering both scenarios with a launch/close-counting carrier, asserting `launches == 1` after `Record::Close` and `max_live == 1` / `launches == 1` during `Op::StartOpen` with a concurrent parked `Op::Wait`.

### Siblings checked

Checked session/src/hosts.rs:856-862 (why_build), 894-897 (hear), and 992-1001 (selection) — all safely use self.held.get_mut; session/src/lib.rs:982 (Msg::Edit) checks handles.blocked_host; session/src/hosts.rs:1148-1155 (reopen) also calls self.get(name) before checking checkpoints and can launch an unopened host before returning UnknownCheckpoint; session/src/hosts.rs:1400 (adopt) silently overwrites existing keys via BTreeMap::append without closing them.
