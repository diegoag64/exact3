#!/bin/sh
# Seed forbidden result shapes and reversed string order through the proof check.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
source="$root/semantics/Contract/Eval.lean"
model="$here/lean/VmExtract/Model.lean"
mkdir -p "$root/target"
work=$(mktemp -d "$root/target/formatting-test.XXXXXX")
cp "$source" "$work/Eval.lean"
cp "$model" "$work/Model.lean"
restore() {
  cp "$work/Eval.lean" "$source"
  cp "$work/Model.lean" "$model"
  rm -rf "$work"
}
trap restore EXIT
trap 'exit 1' HUP INT TERM

# A passing control prevents an unrelated broken proof from accepting a seed.
sh "$here/check.sh" >"$work/control.log" 2>&1 || {
  cat "$work/control.log"; exit 1;
}
for seed in value error order; do
  cp "$work/Eval.lean" "$source"
  cp "$work/Model.lean" "$model"
  changed="$source"
  unit=Contract.Eval
  case "$seed" in
    value) sed 's/=> .ok (.str (Format.formatTime e o))/=> .ok (.num e)/' \
      "$work/Eval.lean" >"$source" ;;
    error) sed 's/| f, _ => .error (.unsupported s!"roster entry `{f}` of arguments it does not take")/| f, _ => .error .pending/' \
      "$work/Eval.lean" >"$source" ;;
    order) sed 's/| .Lt => Contract.Str.lt x y/| .Lt => !(Contract.Str.lt x y)/' \
      "$work/Model.lean" >"$model"
      changed="$model"; unit=VmExtract.ExecArith ;;
  esac
  if cmp -s "$changed" "$work/$(basename "$changed")"; then
    echo "FAIL: $seed seed no longer matches its definition"; exit 1
  fi
  if sh "$here/check.sh" >"$work/$seed.log" 2>&1; then
    echo "FAIL: $seed seed passed the proof check"; exit 1
  fi
  grep -q "Building $unit" "$work/$seed.log"
  grep -q 'error: vm-extract: the proofs do not check' "$work/$seed.log"
  echo "PASS: $seed seed is refused by the extraction proof check"
done
