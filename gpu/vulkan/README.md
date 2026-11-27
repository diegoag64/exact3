# Offscreen Vulkan executor

The executor implements the device interface over one Vulkan 1.1 or later graphics queue. The device profile selects dynamic rendering or cached render passes, second- or first-generation barriers and copies, sized bindings where available, and timeline semaphores or fences. The corpus and its development counters share one test executable. Cargo bakes and embeds the shaders when compiling the executable. Running it needs the system Vulkan loader, a driver and the platform runtime libraries.

## Ubuntu 24.04 x86-64 software driver

Use a writable directory under the build temporary directory. Lavapipe is the Vulkan driver. It reports its CPU renderer as llvmpipe.

```sh
mkdir -p "$TMPDIR/vulkan"
cd "$TMPDIR/vulkan"
apt-get download \
  mesa-vulkan-drivers=25.2.8-0ubuntu0.24.04.5 \
  vulkan-validationlayers=1.3.275.0-1 \
  spirv-tools=2025.1~rc1-1~ubuntu0.24.04.2 \
  vulkan-tools=1.3.275.0+dfsg1-1
for package in ./*.deb; do dpkg -x "$package" root; done
LD_LIBRARY_PATH="$PWD/root/usr/lib/x86_64-linux-gnu" ldd \
  root/usr/lib/x86_64-linux-gnu/libvulkan_lvp.so \
  root/usr/lib/x86_64-linux-gnu/libVkLayer_khronos_validation.so \
  root/usr/bin/spirv-val root/usr/bin/vulkaninfo
python3 - <<'PY'
import json
from pathlib import Path
root = Path.cwd() / "root"
manifest = next((root / "usr/share/vulkan/icd.d").glob("lvp_icd*.json"))
driver = json.loads(manifest.read_text())
driver["ICD"]["library_path"] = str(root / "usr/lib/x86_64-linux-gnu/libvulkan_lvp.so")
Path("lvp.json").write_text(json.dumps(driver) + "\n")
PY
cat > env.sh <<'SH'
vulkan_root=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
export VK_DRIVER_FILES="$vulkan_root/lvp.json"
export VK_LAYER_PATH="$vulkan_root/root/usr/share/vulkan/explicit_layer.d"
export LD_LIBRARY_PATH="$vulkan_root/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export PATH="$vulkan_root/root/usr/bin:$PATH"
export XDG_RUNTIME_DIR="$vulkan_root/run"
unset vulkan_root
SH
mkdir -m 700 -p run
source ./env.sh
vulkaninfo --summary
spirv-val --version
```

Resolve any `ldd` entry marked `not found` with `apt-get download` and `dpkg -x` in the same directory. The driver, layer and tools on the qualification host needed no additional packages.

## Qualification

Run from the repository root after sourcing the environment file. On a hardware host the loader can discover its installed ICD. Set `EXACT_SPIRV_VAL` if the pinned validator is outside `PATH`.

```sh
VK_LAYER_PATH=/dev/null cargo test --manifest-path gpu/Cargo.toml -p exact-gpu-vulkan --features corpus --lib -- --include-ignored --skip validated_ --nocapture --test-threads=1
EXACT_VULKAN_VALIDATION=1 cargo test --release --manifest-path gpu/Cargo.toml -p exact-gpu-vulkan --features corpus --lib -- --include-ignored --nocapture --test-threads=1
```

The development run covers parity, a short generated set, injected driver failures and native call counts. Its layer override keeps the reference's development defaults from enabling the old layer during the unpacked-upload workloads, and it skips the `validated_` tests, which always open the Khronos layer. The release run enables core, synchronization and best-practice validation in the Vulkan executor and compares its readbacks with the reference on the same adapter, over the fixtures and 5,120 generated sequences. It requires the Khronos layer. Both runs print the adapter, driver and driver version each executor used, followed by the Vulkan executor’s effective API and selected profile. The hourly units check the driver and the tools before starting.

To carry the development test, run the first command with Cargo's `--no-run` option before `--` and take the executable Cargo prints under `gpu/target/debug/deps/`. Run that file with `--include-ignored --skip validated_ --nocapture --test-threads=1` and `VK_LAYER_PATH=/dev/null`; the release executable built the same way runs every test with `EXACT_VULKAN_VALIDATION=1` where the layer is installed. A host using the extracted driver also needs `VK_DRIVER_FILES` and `LD_LIBRARY_PATH` from the environment file. The validator and shader translator are build inputs for the embedded native fixtures. The reference executor in the test retains its WGSL path.

The late-completion row repeats release conformance and the counted development tests for every delayed schedule.

```sh
for late in 1 2 3 seed:1; do
  EXACT_VULKAN_LATE=$late EXACT_VULKAN_VALIDATION=1 cargo test --release --manifest-path gpu/Cargo.toml -p exact-gpu-vulkan --features corpus --lib -- --include-ignored --nocapture --test-threads=1 &&
  EXACT_VULKAN_LATE=$late EXACT_VULKAN_VALIDATION=1 cargo test --manifest-path gpu/Cargo.toml -p exact-gpu-vulkan --features corpus --lib -- --include-ignored --nocapture --test-threads=1 qualification:: lifetimes:: corpus::draw_work || exit 1
done
```

The hourly profile matrix is declared in [gpu-vulkan-profiles.toml](../../loop/tables/units/gpu-vulkan-profiles.toml). Set `EXACT_VULKAN_PROFILE=vulkan11` when running any of the three rows on the software driver to cap the API at Vulkan 1.1.128 and restrict the extension list to `VK_KHR_create_renderpass2`, `VK_KHR_maintenance1` and `VK_KHR_swapchain`. Core feature flags and format limits come from the executing adapter. The unrestricted selection runs when the variable is unset. `adreno620`, `minimum11`, `render_pass1` and `narrow_formats` name stated device models (`tests/support/model.rs`), which narrow the API, extensions, optional core features, limits and format features the driver reports; `corpus::model_tests` runs the generated device frames on the unrestricted device and on every model in one process, and fails when a frame is refused after a Vulkan call, differs from the reference on the unrestricted device, or reaches the driver with anything the model does not support. The profile and completion environment variables affect test executables only.

## Android development executable

From the repository root on a Linux x86-64 build host, set `ANDROID_NDK_HOME` to an installed NDK. Install the Rust `aarch64-linux-android` target and make the pinned host `spirv-val` available before running Cargo.

```sh
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android26-clang"
cargo test --locked --manifest-path gpu/Cargo.toml -p exact-gpu-vulkan --features corpus --target aarch64-linux-android --lib --no-run
```

Set `binary` to the executable Cargo prints under `gpu/target/aarch64-linux-android/debug/deps/`. Use a device with a system Vulkan 1.1 driver.

```sh
adb shell 'mkdir -p /data/local/tmp/exact-vulkan'
adb push "$binary" /data/local/tmp/exact-vulkan/corpus
adb shell 'cd /data/local/tmp/exact-vulkan && chmod 755 corpus && ./corpus --include-ignored --skip validated_ --nocapture --test-threads=1'
```

The development row uses the device’s loader, driver and Android runtime. It needs no files beside the executable because the shader artifacts and fixture data are embedded. The validated and late-completion rows require a device-visible Khronos validation layer. Leave the profile variable unset on hardware so the adapter line records the API, driver and profile the phone actually selects. The `--nocapture` switch prints that line and the parity counts over `adb`.

A driver that fails while compiling a pipeline can take the process with it. The probe tests make each distinct corpus pipeline alone, so each can run in a process of its own: `corpus::probe::probe_names` prints the probe names, and `EXACT_VULKAN_PROBE=<name>` selects one for `corpus::probe::probe_pipelines_on_this_executor` or `corpus::probe::probe_pipelines_on_the_reference`. Their source file names the variables that substitute variant SPIR-V and entry names.

```sh
adb shell 'cd /data/local/tmp/exact-vulkan && EXACT_VULKAN_PROBE=p0 timeout 120 ./corpus --exact corpus::probe::probe_pipelines_on_this_executor --nocapture'
```
