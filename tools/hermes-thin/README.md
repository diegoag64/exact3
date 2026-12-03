# Thin Hermes archive builder

Deterministic CMake recipe that checks out the pinned Hermes commit recorded in
`checksums.toml`, verifies the clean source tree digest, applies
`js/hermes-sys/patches/external-memory-cap.patch`, and builds the static
archives (`libhermesvmlean_a.a`, `libjsi.a`, `libboost_context.a`) and paired
host `hermesc` with `HERMES_ENABLE_INTL=OFF` and `HERMESVM_EXCEPTION_ON_OOM=ON`.

## Usage

```sh
tools/hermes-thin/build.sh --target linux-x86_64 --profile os-nointl
```

Options:

- `--target <linux-x86_64|linux-aarch64|macos-arm64|ios-arm64|ios-sim-arm64>`:
  target archive layout (defaults to the current host).
- `--profile <os-nointl|o3-nointl>`: optimization profile (`os-nointl` builds
  `MinSizeRel` with `-Os -DNDEBUG`; `o3-nointl` builds `Release` with
  `-O3 -DNDEBUG`).
- `--out <dir>`: cache root read by `js/hermes-sys/build.rs` (defaults to
  `${EXACT_HERMES_THIN_DIR:-$HOME/.cache/exact/hermes-thin/6badada76-exact-cap1}`).
  Variants without recorded digests in `checksums.toml` must pass `--out`
  pointing outside the shared default cache.
- `--work <dir>`: scratch root for per-invocation build directories. Defaults to
  a fresh directory under the worktree's `target/`. An existing directory not
  created by this recipe is refused without deleting anything; only the
  invocation's own scratch directory is removed on exit.
- `--source <dir>`: existing clean checkout of the pinned Hermes commit; still
  verified against `source_tree_sha256` before patching.
- `--jobs <N>`: parallel Ninja jobs (default `8`).

Outputs are staged privately, verified against all four recorded digests when
the variant is recorded in `checksums.toml`, and published atomically; a failed
verification leaves any existing cache unchanged.

## Output layout

```text
<out>/
  include/
    hermes/
    hermes/Public/
    jsi/
  <target>-<profile>/
    libhermesvmlean_a.a
    libjsi.a
    libboost_context.a
    hermesc
    SHA256SUMS
```

All paths in `SHA256SUMS` are relative to `<target>-<profile>/`, so
`sha256sum -c SHA256SUMS` (or `shasum -a 256 -c SHA256SUMS`) verifies the
variant in place.
