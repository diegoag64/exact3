# M0 iOS skeleton

This slice renders `apps/hello/app.contract` through the copied compiler, the
runner, kernel layout, a Rust scene snapshot and a UIKit label. The
qualification result lists under `unqualified` what no check here reaches,
each with its reason: the presented first frame, an open of the URL scheme
from outside the app (below), and a cold launch by URL through
`connectionOptions.urlContexts`.

## Build

Run from the workspace root. Build output stays under `target/skelios/`.

```sh
cargo run -p exact-apple-tool -- prebuild simulator
cargo run -p exact-apple-tool -- build simulator development
cargo run -p exact-apple-tool -- prebuild device
cargo run -p exact-apple-tool -- build device
cargo run -p exact-apple-tool -- build device reference
```

Prebuild makes one optimized Rust archive. The build step runs the Contract
compiler and SDK tools, links with dead stripping, and assembles the bundle.
Simulator bundles retain UUIDs and are signed ad hoc. Device size specimens
have no UUID or signature and are fully stripped. Both reference and Exact
use the same SDK, deployment target, Swift optimization and strip settings.

Each command writes the `exact-op` envelope with artifact bytes and content
digests. `build_request` and `test_request` are handlers for the CLI lane's
operation table; this lane does not change that table. A failure keeps its
class to the envelope: a wrong command is usage (exit 2, the CLI's usage
ids), a missing SDK, simulator runtime or tool is the environment (exit 3,
`apple.environment`), a failed check is a finding (exit 1,
`apple.check-failed`), and anything else is internal (exit 4,
`cli.internal`). The two `apple.` ids await rows in the diagnostic table.

## Check

```sh
cargo test -p exact-scene -p exact-apple-session -p exact-apple-tool
cargo test -p exact-apple-tool --test simulator -- --ignored --nocapture
```

The second command creates and deletes its own simulator. It installs hello,
captures its tree and screenshot, exercises URLs and two sessions, compares
the UIKit reference, changes the text size under both apps, and measures ten
process-cold launches of each app. The PNG decoder is a Rust test dependency.

Two sessions are judged by their pixels. The app writes its tree with both
sessions and holds them until the check has taken a screenshot, then frees
the first. Before, each label's region must hold ink and nothing else may;
after, the survivor's must and the freed one's must not.

Geometry follows the platform after the first layout. Every later layout
resizes each session to its slot of the safe area, with UIKit's body size;
a text size change asks for a layout. Resize is in the closed synchronous set
(LLP 1172.005 E4), so the revision it publishes is applied in that layout
pass. The check changes the content size category with `simctl ui` while each
app runs and requires hello's label to take the hand-built reference's frame
and font size. Bounds and safe-area changes take the same path; no check here
rotates the simulator.

The URL entry is qualified by the app opening its own URL. In a development
build, `--open-own-url <url>` makes the app call `UIApplication.open(_:)` once
its scene is active, and the system routes the URL to
`scene(_:openURLContexts:)` as it routes an outside open. Four checks wait
for the app's logged events (subsystem `org.exact.skeleton`, simulator builds
only): a running app showing a refusal opens the root and shows hello; a
running app at the root opens an unknown URL and refuses it by name, on
screen and in the log; and cold launches with the root or an unknown location
as a launch argument show hello or the refusal. Each self-open check requires
the entry to be `openURLContexts`, after the app logged sending the URL.
Release builds contain neither the argument, its handler nor the event log;
the build checks the device executable for their strings.

An outside open is not a qualifying check. On iOS 26.5 and 27.0 simulators,
`simctl openurl` presents "Open in “Hello”?" and calls the app only after a
person confirms it. Tapping a system alert belongs to the driver a later
milestone builds. The four `simctl` cases run as recorded platform limits
named `<case>_blocked_by_system_open_confirmation`: each keeps the alert line
and a screenshot under `platformLimits`, and does not fail the suite. A
delivery without the alert is reported there as a platform change, and its
handling is then checked. Evidence and the result envelope are under
`target/skelios/evidence/` and `target/skelios/qualification-envelope.json`.

To recheck current device links against captured launch evidence:

```sh
cargo test -p exact-apple-tool --test ratchets -- --ignored --nocapture
```

Device executable and bundle sizes must stay at or below `ratchets.toml`'s
ceilings. `ledger.toml` attributes every measured byte by group; its measured
groups must sum exactly to the measured executable and bundle. A recorded
group may grow by the larger of 1% and 256 bytes. New groups fail; smaller or
missing groups pass. Totals more than 1% below their ceilings produce advice
and replacement tables in `result.ratchets.advice`, without a finding.

To re-record, run `prebuild device` and both `build device` commands above.
Copy each build result's `ledger` to its app table in `ledger.toml`, and its
`executable_bytes` and `bundle_bytes` to `[device.<app>]` in `ratchets.toml`,
then run the ratchet recheck. Size failures print the groups that grew and the
tables to write after attribution. The applier is also held below 500 lines.

`launchProxy` reads process start to the first post-commit display-link target time.
Ten interleaved hello/reference pairs report medians, max-minus-min spreads and paired differences.
Shared simulator load affects this reading; a launch ratchet needs a device, so the presented first frame remains unqualified.

## Boundary

`scene/tables/scene.json` generates the Rust C-layout records, C declarations,
Swift getters and Rust JSON debug rendering during the Cargo build. Generated
files are build outputs. Swift retains an immutable Rust-owned revision and
keeps only platform objects by node id. Releasing a session does not invalidate
a taken revision; the consumer releases each revision separately.

Boot is synchronous in the closed boot set. M0 requests only `RunnerLinks::CORE`,
settles the plan, sets the platform body size, lays out the safe-area viewport,
and walks the settled kernel. Resize sets the runner's viewport and root font
size, lays out again and walks again; each revision is a whole snapshot that
follows the last one the host took, so an untaken one is replaced. M1 replaces
the walk with change receipts and adds deltas, acknowledgement and coalescing. The only admitted node is text;
the table also declares the three tier predicates the wider reader will use.

UIKit supplies the body font, colour and background. Its label measurement is
injected into the kernel; Swift applies the resulting frame without Auto
Layout. The viewport comes from UIKit's safe area. Development provenance is
generated from the compiler's mapped tag and the end of hello's single source
line. M1 needs complete compiler expression ranges. Release omits this source
table; the build checks the executable for its symbol and source filename.

Owned sources contain no mutable globals. The copied kernel's colour-role
implementation still has process-wide tables and thread state; moving those
under the kernel/session is work for its owning lane. The two-session smoke
test does not establish isolation for those colour operations.
