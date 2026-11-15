#!/bin/sh
# Exercise output failures with stub extraction tools, without invoking Lean.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$here/../../target"
test_dir=$(mktemp -d "$here/../../target/vm-extract-test.XXXXXX")
trap 'rm -rf "$test_dir"' EXIT
fixture="$test_dir/semantics/vm-extract"
mkdir -p "$fixture/lean/VmExtract" "$test_dir/bin" \
  "$test_dir/aeneas/bin" "$test_dir/aeneas/backends/lean/.lake/build"
cp "$here/check.sh" "$fixture/check.sh"
: >"$fixture/lean/VmExtract/FunsExternal.lean"
cat >"$test_dir/bin/rustup" <<'SH'
#!/bin/sh
exit 0
SH
cp "$test_dir/bin/rustup" "$test_dir/bin/charon"
cat >"$test_dir/aeneas/bin/aeneas" <<'SH'
#!/bin/sh
set -eu
while [ "$1" != -dest ]; do shift; done
out="$2/VmExtract"
mkdir -p "$out"
: >"$out/FunsExternal_Template.lean"
echo 'import Aeneas' >"$out/Types.lean"
echo 'def fresh := true' >"$out/Funs.lean"
SH
cat >"$test_dir/bin/lake" <<'SH'
#!/bin/sh
touch "$LAKE_MARKER"
for n in 1 2 3; do
  echo 'theorem depends on axioms [propext, Classical.choice, Quot.sound]'
done
SH
chmod +x "$test_dir/bin/"* "$test_dir/aeneas/bin/aeneas"
export PATH="$test_dir/bin:$PATH"
export CHARON="$test_dir/bin/charon" CHARON_TOOLCHAIN=fixture
export AENEAS_DIR="$test_dir/aeneas" LAKE_MARKER="$test_dir/lake-ran"

for file in Types Funs; do
  echo 'previous extraction' >"$fixture/lean/VmExtract/Types.lean"
  echo 'previous extraction' >"$fixture/lean/VmExtract/Funs.lean"
  destination="$fixture/lean/VmExtract/$file.lean"
  chmod 444 "$destination"
  if [ -w "$destination" ]; then
    echo 'test requires file permissions to deny writes; run without elevated privileges' >&2
    exit 1
  fi
  if sh "$fixture/check.sh" >"$test_dir/output" 2>&1; then
    echo "FAIL: read-only $file.lean reported success" >&2
    exit 1
  fi
  grep -q "cannot replace $file.lean" "$test_dir/output"
  [ ! -e "$LAKE_MARKER" ]
  [ "$(cat "$destination")" = 'previous extraction' ]
  chmod 644 "$destination"
  echo "PASS: read-only $file.lean refuses before Lake"
done

# A failed transformation must also refuse when its output is writable.
cat >"$test_dir/bin/awk" <<'SH'
#!/bin/sh
exit 1
SH
chmod +x "$test_dir/bin/awk"
if sh "$fixture/check.sh" >"$test_dir/output" 2>&1; then
  echo 'FAIL: failed awk reported success' >&2
  exit 1
fi
grep -q 'cannot replace Types.lean' "$test_dir/output"
[ ! -e "$LAKE_MARKER" ]
echo 'PASS: failed awk refuses before Lake'
