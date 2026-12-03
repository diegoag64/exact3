#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd -P)"
CHECKSUMS="$SCRIPT_DIR/checksums.toml"

die() { echo "hermes-thin: $*" >&2; exit 1; }

pin() {
  awk -F= -v s="[$1]" -v k="$2" '
    /^\[/ {
      sec = $0
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", sec)
      next
    }
    sec == s {
      key = $1
      gsub(/^[[:space:]]*"?|"?[[:space:]]*$/, "", key)
      if (key == k) {
        v = substr($0, index($0, "=") + 1)
        gsub(/^[[:space:]]*"?|"?[[:space:]]*(#.*)?$/, "", v)
        print v
        exit
      }
    }
  ' "$CHECKSUMS"
}

has_section() {
  awk -v s="[$1]" '
    {
      line = $0
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", line)
      if (line == s) { found = 1; exit }
    }
    END { exit !found }
  ' "$CHECKSUMS"
}

sha256_file() {
  (sha256sum "$1" 2>/dev/null || shasum -a 256 "$1") | awk '{print $1}'
}

real_path() {
  python3 -c 'import os, sys; print(os.path.realpath(sys.argv[1]))' "$1"
}

quote_cmake_arg() {
  local s="$1"
  s="${s//\\/\\\\}"
  s="${s//\"/\\\"}"
  printf '"%s"' "$s"
}

need_arg() {
  [ "$2" -ge 2 ] || die "$1 requires a value"
  [ -n "$3" ] || die "$1 requires a non-empty value"
}

HOST_OS="$(uname -s)"
HOST_ARCH="$(uname -m)"
case "$HOST_OS:$HOST_ARCH" in
  Linux:x86_64) HOST_TARGET="linux-x86_64" ;;
  Linux:aarch64|Linux:arm64) HOST_TARGET="linux-aarch64" ;;
  Darwin:arm64) HOST_TARGET="macos-arm64" ;;
  *) die "unsupported host $HOST_OS/$HOST_ARCH" ;;
esac

RELEASE_DIR="$(pin source release_dir)"
DEFAULT_CACHE="${HOME:+${HOME}/.cache/exact/hermes-thin/$RELEASE_DIR}"
TARGET="$HOST_TARGET"
PROFILE="os-nointl"
OUT_DIR="${EXACT_HERMES_THIN_DIR:-$DEFAULT_CACHE}"
WORK_ARG=""
SOURCE_DIR=""
JOBS="8"

while [ $# -gt 0 ]; do
  case "$1" in
    --target) need_arg "$1" $# "${2:-}"; TARGET="$2"; shift 2 ;;
    --profile) need_arg "$1" $# "${2:-}"; PROFILE="$2"; shift 2 ;;
    --out) need_arg "$1" $# "${2:-}"; OUT_DIR="$2"; shift 2 ;;
    --work) need_arg "$1" $# "${2:-}"; WORK_ARG="$2"; shift 2 ;;
    --source) need_arg "$1" $# "${2:-}"; SOURCE_DIR="$2"; shift 2 ;;
    --jobs|-j) need_arg "$1" $# "${2:-}"; JOBS="$2"; shift 2 ;;
    -h|--help)
      echo "usage: $0 [--target linux-x86_64|linux-aarch64|macos-arm64|ios-arm64|ios-sim-arm64] [--profile os-nointl|o3-nointl] [--out DIR] [--work DIR] [--source DIR] [--jobs N]"
      exit 0 ;;
    *) die "unknown argument: $1" ;;
  esac
done

case "$JOBS" in
  ''|*[!0-9]*|0) die "invalid --jobs '$JOBS'" ;;
esac

[ -n "$OUT_DIR" ] || die "set --out, EXACT_HERMES_THIN_DIR, or HOME"

case "$TARGET" in
  linux-x86_64) [ "$HOST_TARGET" = "linux-x86_64" ] || die "target $TARGET requires a linux-x86_64 host" ;;
  linux-aarch64) [ "$HOST_OS" = "Linux" ] || die "target $TARGET requires a Linux host" ;;
  macos-arm64|ios-arm64|ios-sim-arm64)
    [ "$HOST_OS" = "Darwin" ] || die "target $TARGET requires a macOS host with Xcode SDKs" ;;
  *) die "unsupported target '$TARGET'" ;;
esac

case "$PROFILE" in
  os-nointl) BUILD_TYPE="MinSizeRel"; OPT_FLAGS="-Os -DNDEBUG"; FLAG_SUFFIX="MINSIZEREL" ;;
  o3-nointl) BUILD_TYPE="Release"; OPT_FLAGS="-O3 -DNDEBUG"; FLAG_SUFFIX="RELEASE" ;;
  *) die "unsupported profile '$PROFILE' (expected os-nointl or o3-nointl)" ;;
esac

VARIANT="$TARGET-$PROFILE"
VARIANT_SECTION="targets.\"$VARIANT\""
ARTIFACTS=(libhermesvmlean_a.a libjsi.a libboost_context.a hermesc)
RECORDED="0"
if has_section "$VARIANT_SECTION"; then
  RECORDED="1"
  for name in "${ARTIFACTS[@]}"; do
    want="$(pin "$VARIANT_SECTION" "$name")"
    [ -n "$want" ] || die "missing recorded digest for $VARIANT $name in $CHECKSUMS"
  done
elif [ -n "$DEFAULT_CACHE" ] && [ "$(real_path "$OUT_DIR")" = "$(real_path "$DEFAULT_CACHE")" ]; then
  die "no recorded digests for $VARIANT in $CHECKSUMS; pass --out <dir> outside the shared cache"
fi

if [ -n "$SOURCE_DIR" ] && [ ! -d "$SOURCE_DIR" ]; then
  die "--source directory does not exist: $SOURCE_DIR"
fi

if [ -n "$WORK_ARG" ]; then
  while [ "${#WORK_ARG}" -gt 1 ] && [ "${WORK_ARG%/}" != "$WORK_ARG" ]; do
    WORK_ARG="${WORK_ARG%/}"
  done
  if [ -L "$WORK_ARG" ]; then
    die "refusing symlink --work path: $WORK_ARG"
  elif [ -e "$WORK_ARG" ]; then
    if [ ! -d "$WORK_ARG" ] || [ ! -f "$WORK_ARG/.hermes-thin-work" ]; then
      die "refusing existing --work path not created by this recipe: $WORK_ARG"
    fi
  fi
fi

unset CFLAGS CXXFLAGS CPPFLAGS LDFLAGS CMAKE_C_FLAGS CMAKE_CXX_FLAGS CMAKE_ASM_FLAGS \
      CMAKE_GENERATOR CMAKE_TOOLCHAIN_FILE CMAKE_BUILD_TYPE \
      CMAKE_C_COMPILER_LAUNCHER CMAKE_CXX_COMPILER_LAUNCHER
export LC_ALL=C TZ=UTC SOURCE_DATE_EPOCH="$(pin source source_date_epoch)" ZERO_AR_DATE=1
PATCH_FILE="$REPO_ROOT/$(pin source patch_path)"
[ -f "$PATCH_FILE" ] || die "missing patch file: $PATCH_FILE"
[ "$(sha256_file "$PATCH_FILE")" = "$(pin source patch_sha256)" ] || die "patch digest mismatch for $PATCH_FILE"

RUN_DIR=""
PUB_TMP=""
cleanup() {
  if [ -n "$PUB_TMP" ] && [ -d "$PUB_TMP" ]; then
    rm -rf "$PUB_TMP"
  fi
  if [ -n "$RUN_DIR" ] && [ -d "$RUN_DIR" ]; then
    rm -rf "$RUN_DIR"
  fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

if [ -n "$WORK_ARG" ]; then
  if [ ! -e "$WORK_ARG" ]; then
    mkdir -p "$(dirname "$WORK_ARG")"
    mkdir "$WORK_ARG"
    printf 'hermes-thin\n' > "$WORK_ARG/.hermes-thin-work"
  fi
  WORK_BASE="$(cd -- "$WORK_ARG" && pwd -P)"
  RUN_DIR="$(mktemp -d "$WORK_BASE/run.XXXXXX")"
else
  mkdir -p "$REPO_ROOT/target"
  RUN_DIR="$(mktemp -d "$REPO_ROOT/target/hermes-thin-work.XXXXXX")"
fi

SRC_DIR="$RUN_DIR/src"
BUILD_DIR="$RUN_DIR/build-$VARIANT"
STAGE_DIR="$RUN_DIR/stage"
mkdir -p "$SRC_DIR"

if [ -n "$SOURCE_DIR" ]; then
  tar -cf - --exclude=.git -C "$(cd -- "$SOURCE_DIR" && pwd -P)" . | tar -xf - -C "$SRC_DIR"
else
  REPO_DIR="$RUN_DIR/repo"
  REPO_URL="$(pin source repo)"
  COMMIT="$(pin source commit)"
  git init -q "$REPO_DIR"
  git -C "$REPO_DIR" fetch --depth 1 "$REPO_URL" "$COMMIT"
  git -C "$REPO_DIR" archive "$COMMIT" | tar -xf - -C "$SRC_DIR"
fi

python3 - "$SRC_DIR" "$(pin source source_tree_sha256)" <<'PY'
import hashlib, os, sys
from pathlib import Path
src, want = Path(sys.argv[1]), sys.argv[2]
h = hashlib.sha256()
for p in sorted(src.rglob("*")):
    rel = str(p.relative_to(src)).encode()
    if p.is_symlink():
        h.update(b"L" + rel + b"\0" + os.readlink(p).encode() + b"\0")
    elif p.is_file():
        h.update(b"F" + rel + b"\0" + hashlib.sha256(p.read_bytes()).digest())
if h.hexdigest() != want:
    raise SystemExit(f"source tree digest mismatch: got {h.hexdigest()}, expected {want}")
PY

patch -d "$SRC_DIR" -p1 --forward --batch --quiet -i "$PATCH_FILE"

configure_cmake() {
  local bdir="$1" btype="$2" suffix="$3" oflags="$4"
  shift 4
  local pf
  pf="$(quote_cmake_arg "-ffile-prefix-map=$SRC_DIR=/hermes-src") $(quote_cmake_arg "-ffile-prefix-map=$bdir=/hermes-build")"
  local args=(
    -S "$SRC_DIR" -B "$bdir" -G Ninja
    -DHERMES_ENABLE_INTL=OFF
    -DHERMESVM_EXCEPTION_ON_OOM=ON
    -DHERMES_ENABLE_DEBUGGER=OFF
    -DHERMES_ENABLE_CORE_EXTENSIONS=OFF
    -DHERMES_ENABLE_TEST_SUITE=OFF
    -DHERMES_SLOW_DEBUG=OFF
    -DHERMES_BUILD_SHARED_JSI=OFF
    -DFETCHCONTENT_FULLY_DISCONNECTED=ON
    -DCMAKE_SKIP_BUILD_RPATH=ON
    -DCMAKE_BUILD_TYPE="$btype"
    -DCMAKE_C_FLAGS="$pf"
    -DCMAKE_CXX_FLAGS="$pf"
    -DCMAKE_ASM_FLAGS="$pf"
    "-DCMAKE_C_FLAGS_${suffix}=$oflags"
    "-DCMAKE_CXX_FLAGS_${suffix}=$oflags"
  )
  if [ "$HOST_OS" = "Linux" ]; then
    for lang in C CXX ASM; do
      args+=(
        "-DCMAKE_${lang}_ARCHIVE_CREATE=<CMAKE_AR> qcD <TARGET> <LINK_FLAGS> <OBJECTS>"
        "-DCMAKE_${lang}_ARCHIVE_FINISH=<CMAKE_RANLIB> -D <TARGET>"
      )
    done
  fi
  if [ $# -gt 0 ]; then
    args+=("$@")
  fi
  (cd -P "$RUN_DIR" && cmake "${args[@]}")
}

HOST_HERMESC=""
HAS_TARGET_CMAKE="0"
BUILD_TARGETS=(hermesc hermesvmlean_a jsi boost_context)

add_target_cmake() {
  if [ "$HAS_TARGET_CMAKE" = "0" ]; then
    TARGET_CMAKE=("$@")
    HAS_TARGET_CMAKE="1"
  else
    TARGET_CMAKE+=("$@")
  fi
}

build_host_hermesc() {
  local hdir="$RUN_DIR/build-host-hermesc"
  configure_cmake "$hdir" Release RELEASE "-O3 -DNDEBUG"
  cmake --build "$hdir" -j "$JOBS" --target hermesc
  HOST_HERMESC="$hdir/bin/hermesc"
  add_target_cmake -DHERMES_ENABLE_TOOLS=OFF "-DIMPORT_HOST_COMPILERS=$hdir/ImportHostCompilers.cmake"
  BUILD_TARGETS=(hermesvmlean_a jsi boost_context)
}

case "$TARGET" in
  linux-aarch64)
    if [ "$HOST_TARGET" != "linux-aarch64" ]; then
      add_target_cmake -DCMAKE_SYSTEM_NAME=Linux -DCMAKE_SYSTEM_PROCESSOR=aarch64 \
        "-DCMAKE_C_COMPILER=${AARCH64_CC:-aarch64-linux-gnu-gcc}" \
        "-DCMAKE_CXX_COMPILER=${AARCH64_CXX:-aarch64-linux-gnu-g++}"
      build_host_hermesc
    fi ;;
  macos-arm64)
    add_target_cmake -DHERMES_APPLE_TARGET_PLATFORM=macosx -DCMAKE_OSX_ARCHITECTURES=arm64 \
      "-DCMAKE_OSX_DEPLOYMENT_TARGET=${MAC_DEPLOYMENT_TARGET:-13.0}" ;;
  ios-arm64|ios-sim-arm64)
    APPLE_PLATFORM="iphoneos"
    [ "$TARGET" = "ios-sim-arm64" ] && APPLE_PLATFORM="iphonesimulator"
    add_target_cmake -DHERMES_APPLE_TARGET_PLATFORM="$APPLE_PLATFORM" -DCMAKE_OSX_ARCHITECTURES=arm64 \
      "-DCMAKE_OSX_DEPLOYMENT_TARGET=${IOS_DEPLOYMENT_TARGET:-15.0}" -DHERMES_IS_MOBILE_BUILD=ON
    build_host_hermesc ;;
esac

if [ "$HAS_TARGET_CMAKE" = "1" ]; then
  configure_cmake "$BUILD_DIR" "$BUILD_TYPE" "$FLAG_SUFFIX" "$OPT_FLAGS" "${TARGET_CMAKE[@]}"
else
  configure_cmake "$BUILD_DIR" "$BUILD_TYPE" "$FLAG_SUFFIX" "$OPT_FLAGS"
fi
cmake --build "$BUILD_DIR" -j "$JOBS" --target "${BUILD_TARGETS[@]}"

STAGE_INC="$STAGE_DIR/include"
STAGE_VAR="$STAGE_DIR/$VARIANT"
mkdir -p "$STAGE_INC/hermes/Public" "$STAGE_INC/jsi" "$STAGE_VAR"
for h in API/hermes:hermes public/hermes/Public:hermes/Public API/jsi/jsi:jsi; do
  cp "$SRC_DIR/${h%%:*}"/*.h "$STAGE_INC/${h#*:}/"
done
cp "$BUILD_DIR/lib/libhermesvmlean_a.a" \
   "$BUILD_DIR/jsi/libjsi.a" \
   "$BUILD_DIR/external/boost/boost_1_86_0/libs/context/libboost_context.a" \
   "$STAGE_VAR/"
cp "${HOST_HERMESC:-$BUILD_DIR/bin/hermesc}" "$STAGE_VAR/hermesc"

: > "$STAGE_VAR/SHA256SUMS"
for name in "${ARTIFACTS[@]}"; do
  got="$(sha256_file "$STAGE_VAR/$name")"
  if [ "$RECORDED" = "1" ]; then
    want="$(pin "$VARIANT_SECTION" "$name")"
    [ -n "$want" ] || die "missing recorded digest for $VARIANT $name in $CHECKSUMS"
    [ "$got" = "$want" ] || die "digest mismatch for $VARIANT $name: got $got, expected $want"
  fi
  printf '%s  %s\n' "$got" "$name" >> "$STAGE_VAR/SHA256SUMS"
done

publish_dir() {
  local src="$1" dst="$2" backup="$3"
  if [ -e "$dst" ] || [ -L "$dst" ]; then
    mv "$dst" "$backup"
    if ! mv "$src" "$dst"; then
      mv "$backup" "$dst" || true
      die "failed to publish $dst"
    fi
  else
    mv "$src" "$dst"
  fi
}

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd -- "$OUT_DIR" && pwd -P)"
PUB_TMP="$(mktemp -d "$OUT_DIR/.stage-$VARIANT.XXXXXX")"
cp -pR "$STAGE_INC" "$PUB_TMP/include"
cp -pR "$STAGE_VAR" "$PUB_TMP/$VARIANT"
publish_dir "$PUB_TMP/include" "$OUT_DIR/include" "$PUB_TMP/old-include"
publish_dir "$PUB_TMP/$VARIANT" "$OUT_DIR/$VARIANT" "$PUB_TMP/old-$VARIANT"

echo "staged $VARIANT -> $OUT_DIR/$VARIANT"
cat "$OUT_DIR/$VARIANT/SHA256SUMS"
