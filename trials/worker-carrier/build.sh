#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export CARGO_INCREMENTAL=0
trial="$PWD/trials/worker-carrier/Cargo.toml"
out="$PWD/target/worker-carrier"
mkdir -p "$out"

CARGO_TARGET_DIR="$out/full" cargo build --locked -p caltrain-logic --target wasm32-unknown-unknown --release
cp "$out/full/wasm32-unknown-unknown/release/caltrain_logic.wasm" "$out/full.wasm"
CARGO_TARGET_DIR="$out/size" cargo build --locked -p caltrain-logic --target wasm32-unknown-unknown --profile web
cp "$out/size/wasm32-unknown-unknown/web/caltrain_logic.wasm" "$out/size.wasm"

export CARGO_TARGET_DIR="$out/home"
export RUSTFLAGS="-C link-arg=--max-memory=67108864"
cargo build --locked --manifest-path "$trial" --target wasm32-unknown-unknown --release
cp "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/caltrain_worker_trial.wasm" "$out/home.wasm"
cargo build --locked --manifest-path "$trial" --target wasm32-unknown-unknown --release --features probes
cp "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/caltrain_worker_trial.wasm" "$out/probes.wasm"
unset RUSTFLAGS

export CARGO_TARGET_DIR="$out/host"
for features in answers native bake inspect; do
  cargo build --locked --manifest-path "$trial" --release --bin answers --features "$features"
  cp "$CARGO_TARGET_DIR/release/answers" "$out/$features-tool"
done
