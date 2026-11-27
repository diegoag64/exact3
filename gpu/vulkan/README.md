# Offscreen Vulkan executor

The executor implements the device interface over one Vulkan 1.3 graphics queue with dynamic rendering and synchronization2. The corpus and its development counters share one Linux test executable. Cargo runs the shader bake when compiling that executable. Running the executable needs the system Vulkan loader, an ICD and the standard Linux runtime libraries.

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

The development run covers parity, a short generated set, injected driver failures and native call counts. Its layer override keeps the reference's development defaults from enabling the old layer during the unpacked-upload workloads, and it skips the `validated_` tests, which always open the Khronos layer. The release run enables core, synchronization and best-practice validation in the Vulkan executor and compares its readbacks with the reference on the same adapter, over the fixtures and 5,120 generated sequences. It requires the Khronos layer. Both runs print the adapter, driver and driver version each executor used. The hourly units check the driver and the tools before starting.

To carry the development test, run the first command with Cargo's `--no-run` option before `--` and take the executable Cargo prints under `gpu/target/debug/deps/`. Run that file with `--include-ignored --skip validated_ --nocapture --test-threads=1` and `VK_LAYER_PATH=/dev/null`; the release executable built the same way runs every test with `EXACT_VULKAN_VALIDATION=1` where the layer is installed. A host using the extracted driver also needs `VK_DRIVER_FILES` and `LD_LIBRARY_PATH` from the environment file. The validator and shader translator are build inputs for the embedded native fixtures. The reference executor in the test retains its WGSL path.
