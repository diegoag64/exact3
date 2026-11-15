# exact3

**Exact** is a framework for building apps for the web, iOS, macOS, Android, Linux, Windows and watchOS from one source. An app's logic and views are written in Contract, Exact's language, with layout and styling in the vocabulary of CSS. A Rust engine shared by every host runs the app, and each host presents it through the platform's own views and controls: the DOM on the web, UIKit on iOS, AppKit on the Mac. What the author writes is the web's; what the author leaves unsaid (controls, colour, type, motion, gestures, accessibility) comes out as a hand-built app on that platform would have it.

**exact3** rebuilds Exact's core in a new repository. It keeps the same product: the same hosts, the same Contract, the same scope. What changes is the core, so that the properties of [LLP 1172](llp/1172-exact-at-full-speed.rfc.md) hold from the first commit:

- one retained scene in Rust as every presenter's model, applied by the native hosts, rendered by the painted hosts and compiled away on the web;
- a main thread that never waits on the engine, and a runner with one typed door for every completion and one record per turn;
- an app built from what it uses, so a feature an app does not use costs it no bytes, launch time or runtime work;
- every navigable state a URL;
- source provenance for every fact, and tools designed for agents from the start.

The current Exact, exact2, is the oracle of behaviour: its Lean semantics, its differential tests, Chrome layout parity and its apps' captured plans judge what exact3 copies or replaces. The plan is [LLP 1177](llp/1177-exact3.rfc.md).

Platforms arrive in this order: the web, iOS, macOS, Android, Linux, Windows, then watchOS and the others.

## Building

To be written at M0, when the first crates build. M0 brings the gate, as one command. M1 brings a toolchain published for each green commit, so that a new machine does not compile Exact to build an app.

## Status

Design only. This first commit holds the design record and the repository's rules; no code yet.

| Milestone | What it holds | State |
|---|---|---|
| M0 | The repository and its loop: the 30 s gate, the merge queue with its privacy check, the operation table, the diagnostic record, ratchets on hello's size, launch and web bytes, the web fixture and the Forma workload defined, the hostless explorer, the copied crates building, M3's budget | Not started |
| M1 | The core on hello, Caltrain, the web fixture and the Forma workload; the agent's tools and a toolchain per green commit | Not started |
| M2 | The decision point: the shop benchmark's app on the web and iOS, on a phone and in the field, measured against exact2's head on the same day | Not started |
| M3 | The other platforms, in the order above, with packages, delivery and signing | Not started |
| M4 | exact2's apps move to exact3, and exact2 goes into maintenance | Not started |

## Where things are

- [`llp/`](llp/): the design record. [`llp/0000-exact3.explainer.md`](llp/0000-exact3.explainer.md) is the map.
- [`rules/RULES.md`](rules/RULES.md): the rules that bind every change.
- [`AGENTS.md`](AGENTS.md): instructions for agents working here.
