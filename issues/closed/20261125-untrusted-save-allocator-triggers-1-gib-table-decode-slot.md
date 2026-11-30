# Untrusted save allocator triggers 1 GiB Table::decode slot allocation from 20 bytes before checking generations.len() == len

**Status:** Closed
**Systems:** game/store, game/core (save loading)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Checked that four bytes per declared entity fit in the remaining allocator bytes in `Store::decode_allocator` before decoding tables, with regression tests in `game/store/tests/sound.rs` and `game/core/tests/edges.rs`.
**Severity:** P1
**Related:** LLP 1184 (Boundaries)

Verification: verified by running.

At `9166f412`, `Store::decode_allocator` (`game/store/src/lib.rs:812-833`) reads `len = r.u32()?` without checking that `4 * len` generation bytes fit in `r.rest().len()`, and passes `len` directly to `Table::decode(&self.generations.table.kind, r, len, None, work)?`. Inside `Table::decode` (`game/store/src/page.rs:525-546`), each run is checked only against `start + rows <= len` and `within` (which is `None` for `generations`). When decoding the first row, `Table::decode` resizes `table.slots` (`Vec<Cell<Slot>>`, 16 bytes per entry on 64-bit, 8 bytes on `wasm32`, per `page.rs:30-33`) to `index as usize / kind.rows + 1` before `Store::decode_allocator` ever checks `if generations.len() as u32 != len` at `game/store/src/lib.rs:818`.

### Trigger
Pass a crafted save (e.g. ~100–468 bytes total) to `Sim::load`, `Sim::load_with`, `Session::load`, or `Replay::open` (all reaching `Sim::load_world` at `game/core/src/save.rs:554-556`) whose `allocator` section is 20 bytes:
- `len = u32::MAX` (`0xffff_ffff`)
- `run_count = 1`
- `start = u32::MAX - 1` (`0xffff_fffe`)
- `rows = 1`
- `generation = 0u32`

(Even 16 bytes omitting `generation` triggers the allocation before `kind.decode_row` hits `DecodeError::End`; 24 bytes adding `alive` `run_count = 0` triggers it before `generations.len() as u32 != len`; 32 bytes repeating the same single run for `alive` triggers a second matching allocation in `alive`.)

### Actual vs. Expected
- **Actual:** `Table::decode` computes `page = (u32::MAX - 1) / kind.rows` and executes `table.slots.resize(page + 1, Cell::new(Slot::NONE))` from a 20-byte allocator section:
  - With `Registration::page_rows(64)`: `page + 1 = 67_108_864`, allocating **1,073,741,824 bytes (1 GiB)** on 64-bit targets (**512 MiB** on `wasm32`).
  - With default `page_rows = 512`: `page + 1 = 8_388_608`, allocating **134,217,728 bytes (128 MiB)** on 64-bit targets (**64 MiB** on `wasm32`).
  This causes OOM aborts or `wasm32` memory traps on untrusted saves.
- **Expected:** Per `game/data/src/codec.rs:310-311` ("a corrupt length cannot ask for an allocation the bytes do not justify"), `game/core/src/save.rs:172-178` (entry counts must fit in remaining bytes before allocation), and `game/store/src/lib.rs:810-811` (every index `0..len` must hold a 4-byte `u32` generation), `Store::decode_allocator` must refuse any `len` whose required `4 * len` bytes exceed `r.rest().len()` before `Table::decode` allocates `table.slots`.

### Verification & Siblings Checked
- **Verified by running** a standalone probe with a counting `#[global_allocator]` against both `Store::decode_allocator` and full `Sim::load` on crafted 464-byte (20-byte allocator) and 468-byte (24-byte allocator) saves:
  - `page_rows = 64`: `max_alloc = 1_073_741_824` bytes (1,024 MiB) before returning `End { at: 20 }` / `Invalid { at: 24, what: "a generation for every entity ever made" }`.
  - `page_rows = 512`: `max_alloc = 134_217_728` bytes (128 MiB) before returning the same error.
- **Siblings checked:**
  - `Store::decode_allocator` (`alive`, `game/store/src/lib.rs:817`) and `Store::decode_column` (`lib.rs:851`): both pass `within = Some((&generations | &into.alive, ...))`, so once `generations` is bounded by `4 * len <= remaining`, neither can allocate beyond `len / kind.rows + 1` slots.
  - `game/core/src/hier.rs:989-996` (`relation`): only called from `save.rs:574` after `Store::decode_column` validated the exact same bytes against `into.alive`.
  - `game/core/src/save.rs:169-193` (`Parsed::read_entries`): already checks `count > r.rest().len() / 9` before `Vec::with_capacity`.
  - `game/core/src/save.rs:249-251`, `game/data/src/lib.rs:231-239`, `game/core/src/paged.rs:279-295`, `game/store/src/paged.rs:568-575`: push one decoded item at a time without pre-allocating from `r.count()`.
  - `game/core/src/registry.rs:581-619` (`Schema::read_rows`): builds its own dense `made` buffer of `n` zero `u32`s from a caller-supplied `n`.

### Suggested Fix & Regression Test
- In `Store::decode_allocator` (`game/store/src/lib.rs:814`), immediately after reading `len`, reject any `len` whose generation rows cannot fit in the remaining bytes (using `u64` arithmetic to avoid `u32` overflow):
  ```rust
  let at = r.position();
  let (len, work) = (r.u32()?, &self.shared.work);
  if u64::from(len) * 4 > r.rest().len() as u64 {
      return Err(DecodeError::Invalid {
          at,
          what: "a generation for every entity ever made",
      });
  }
  ```
  (Because existing refusal tests in `game/store/tests/sound.rs:482-516` and `game/core/tests/edges.rs:171-180` use `len = 2` with 28 remaining bytes, this check preserves all existing refusal messages while bounding `table.slots` strictly by `allocator.len()`.)
- Add a regression test in `game/store/tests/sound.rs` (and `game/core/tests/edges.rs`) decoding the 20-byte allocator `[u32::MAX, 1, u32::MAX - 1, 1, 0]` at both `page_rows = 64` and `page_rows = 512` and asserting immediate `DecodeError::Invalid` with zero page allocations (`work.get(Count::PagesAllocated) == 0`).

### Siblings checked

Checked Store::decode_allocator (alive, within=&generations), Store::decode_column (within=&into.alive), game/core/src/hier.rs:989-996 (relation, called after decode_column), game/core/src/save.rs:169-193 (read_entries checks count > r.rest().len()/9), save.rs:249-251, game/data/src/lib.rs:231-239, game/core/src/paged.rs:279-295, game/store/src/paged.rs:568-575, and game/core/src/registry.rs:581-619. Only Store::decode_allocator's generations decode passes an unbounded len with within=None to Table::decode.
