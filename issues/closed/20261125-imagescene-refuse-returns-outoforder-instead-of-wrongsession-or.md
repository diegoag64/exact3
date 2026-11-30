# ImageScene::refuse returns OutOfOrder instead of WrongSession or StaleGeneration when dialogs are not selected

**Status:** Closed
**Systems:** exact-engine-images (ImageScene::refuse)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Checked session and generation unconditionally via a shared `check_identity` helper in `ImageScene::refuse` and `ImageScene::acknowledge_scene`.
**Severity:** P3
**Related:** LLP 1184 (Empty, absent, zero)

Verification: verified by running.

At `9166f412`, `ImageScene::refuse` (`engine/interim/src/images.rs:451-466`, crate `exact-engine-images`) guards its `Verdict::WrongSession` and `Verdict::StaleGeneration` checks inside `if let Some(scope) = &self.dialogs`:

```rust
pub fn refuse(&mut self, a: Acknowledgement) -> Verdict {
    if let Some(scope) = &self.dialogs {
        if a.session != self.session() {
            return Verdict::WrongSession;
        }
        if scope.retired() || a.generation != scope.generation() {
            return Verdict::StaleGeneration;
        }
    }
    if !self.producer.flight.taken()
        || a.session != self.session()
        || a.generation != self.producer.snapshot().header.generation
        || a.revision != self.producer.snapshot().header.revision
    {
        return Verdict::OutOfOrder;
    }
```

When `self.dialogs` is `None` (every image session for an app without dialog commands or back guards), both `a.session != self.session()` and `a.generation != self.producer.snapshot().header.generation` fall through into the second `if` and return `Verdict::OutOfOrder`.

### Triggering sequence
Create an `Interim` engine for any plan without dialog commands or back guards, open `/`, construct `ImageScene::new(7)` (or `Imaged::new(engine, 7)`), take a revision `r` (`h = r.header`), and call:
- `scene.refuse(Acknowledgement::new(h.session + 1, h.revision, h.generation))`
- `scene.refuse(Acknowledgement::new(h.session, h.revision, h.generation + 1))`

The same path is exposed through the C entry point `exact_images_refuse` (`apple/images/src/entries.rs:79-85`).

### Actual vs. expected
- **Actual:** Both calls return `Verdict::OutOfOrder`.
- **Expected:** Wrong session returns `Verdict::WrongSession` and wrong generation returns `Verdict::StaleGeneration`, matching:
  - `Engine::refuse` (`engine/api/src/lib.rs:335-342`: "Refusals as for `acknowledge`; a revision already settled is `OutOfOrder`"),
  - `ImageScene::acknowledge_scene` in the same file (`engine/interim/src/images.rs:382-393`), which checks session and generation unconditionally (using `1` when `self.dialogs` is `None`),
  - `Host::refuse` (`engine/host/src/lib.rs:609-642`) and `engine/interim/tests/presenter.rs:99-115`.

### Verification and siblings checked
Verified by running a standalone probe against `9166f412` on a non-dialog app (`session = 7`):
- `Interim::refuse` returned `WrongSession` / `StaleGeneration`.
- `ImageScene::acknowledge` returned `WrongSession` / `StaleGeneration`.
- `ImageScene::refuse` returned `OutOfOrder` for both wrong session (`8`) and wrong generation (`2`), and `Accepted` for the matching in-flight acknowledgement.

Sibling `refuse` and acknowledgement methods checked: `ImageScene::acknowledge_scene` (`engine/interim/src/images.rs:382-402`), `ImageScene::acknowledge_dialogs` (`engine/interim/src/images.rs:417-444`), `ImageScene::sizes` (`engine/interim/src/images.rs:556-558`), `ImageScene::dispatch_shown` (`engine/interim/src/images.rs:1103-1105`), `ImageScene::admit_navigation` (`engine/interim/src/images.rs:1220-1228`), `Host::refuse` (`engine/host/src/lib.rs:609-642`), `Interim::refuse` (`engine/interim/src/lib.rs:944-956`), `Drawing::refuse_canvas` (`engine/interim/src/drawing.rs:459-469, 844-867`), `Shell::refuse` (`engine/shell/src/lib.rs:964-966`), and `exact_scene_focus::Publisher::refuse` (`scene/focus/src/publication.rs:148-165`). All check session and generation unconditionally; `ImageScene::refuse` is the only outlier.

### Suggested fix and regression test
Extract or mirror `acknowledge_scene`'s unconditional identity check at the top of `ImageScene::refuse`: return `Verdict::WrongSession` when `a.session != self.session()`, compute `generation` via `match &self.dialogs { Some(scope) if scope.retired() => return Verdict::StaleGeneration, Some(scope) => scope.generation(), None => 1 }` (avoiding `snapshot().header.generation`, which is `0` before the first publication), return `Verdict::StaleGeneration` when `a.generation != generation`, and then return `Verdict::OutOfOrder` if `!self.producer.flight.taken() || a.revision != self.producer.snapshot().header.revision`. Extend `engine/interim/tests/scroll_publication.rs` (`a_refused_revision_forces_a_whole_snapshot`) to assert `WrongSession` and `StaleGeneration` on `ImageScene::refuse` without dialogs selected.

### Siblings checked

engine/interim/src/images.rs:382-444,556-558,1103-1105,1220-1228; engine/host/src/lib.rs:609-642 (Host::refuse); engine/interim/src/lib.rs:944-956 (Interim::refuse); engine/interim/src/drawing.rs:459-469,844-867 (Drawing::refuse_canvas); engine/shell/src/lib.rs:964-966; scene/focus/src/publication.rs:148-165
