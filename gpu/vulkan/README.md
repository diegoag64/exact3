# Vulkan executor

The executor implements the device interface over one Vulkan 1.1 or later graphics queue. The device profile selects dynamic rendering or cached render passes, second- or first-generation barriers and copies, sized bindings where available, and timeline semaphores or fences. The corpus and its development counters share one test executable. Cargo bakes and embeds the shaders when compiling the executable. Running it needs the system Vulkan loader, a driver and the platform runtime libraries.

## Linux software driver

On Ubuntu 24.04 x86-64, `bun gpu/scripts/vulkan-environment.mjs [--dir <directory>]` installs the loader, the Lavapipe software driver, the Khronos validation layer, `vulkaninfo` and the bake's `spirv-val` in user space, each pinned by version and SHA-256, and prints the environment; `--check` holds an installation to the pins without changing it.
The rows then need `VK_DRIVER_FILES`, `VK_LAYER_PATH`, `LD_LIBRARY_PATH`, `PATH`, `EXACT_SPIRV_VAL` and `MESA_SHADER_CACHE_DISABLE` as it prints them (`eval "$(bun gpu/scripts/vulkan-environment.mjs)"`).

## Qualification

Run from the repository root with that environment. On a hardware host the loader can discover its installed ICD. Set `EXACT_SPIRV_VAL` if the pinned validator is outside `PATH`.

```sh
VK_LAYER_PATH=/dev/null cargo test --manifest-path gpu/Cargo.toml -p exact-gpu-vulkan --features corpus --lib -- --include-ignored --skip validated_ --nocapture --test-threads=1
EXACT_VULKAN_VALIDATION=1 cargo test --release --manifest-path gpu/Cargo.toml -p exact-gpu-vulkan --features corpus --lib -- --include-ignored --nocapture --test-threads=1
```

The development run covers parity, a short generated set, injected driver failures and native call counts. Its layer override keeps the reference's development defaults from enabling the old layer during the unpacked-upload workloads, and it skips the `validated_` tests, which always open the Khronos layer. The release run enables core, synchronization and best-practice validation in the Vulkan executor and compares its readbacks with the reference on the same adapter, over the fixtures and 5,120 generated sequences. It requires the Khronos layer. Both runs print the adapter, driver and driver version each executor used, followed by the Vulkan executor’s effective API and selected profile. The hourly units check the driver and the tools before starting.

To carry the development test, run the first command with Cargo's `--no-run` option before `--` and take the executable Cargo prints under `gpu/target/debug/deps/`. Run that file with `--include-ignored --skip validated_ --nocapture --test-threads=1` and `VK_LAYER_PATH=/dev/null`; the release executable built the same way runs every test with `EXACT_VULKAN_VALIDATION=1` where the layer is installed. A host using the installed driver also needs `VK_DRIVER_FILES` and `LD_LIBRARY_PATH` from that environment. The validator and shader translator are build inputs for the embedded native fixtures. The reference executor in the test retains its WGSL path.

Every row that opens a validated device runs on one test thread. The Khronos layer (1.3.275) keeps a record of every instance and device of the process in one map. Its entry points read that map without a lock, and creating or destroying an instance or device changes it, so a call on one thread can read through a record another thread has just freed. On four test threads the development suite faults there, in the reference executor's pipeline-barrier call while another test opens a device for each sequence, with no call of this executor on any thread. `ffi::layer_fault` is the sequence with neither executor: two idle validated instances, three threads that each read their own adapter's properties, and a fourth that creates and destroys an instance 4,000 times. It ended in a fault inside the layer in 30 of 30 runs on the software driver and in 30 of 30 on Mesa RADV, so the fault does not depend on the driver.

```sh
EXACT_VULKAN_LAYER_FAULT=1 cargo test --manifest-path gpu/vulkan/Cargo.toml --lib -- --ignored --exact ffi::layer_fault::validated_instances_on_two_threads_fault_in_the_layer
```

Without the variable the test returns at once, so a row that includes ignored tests outlives it.

The late-completion row repeats release conformance and the counted development tests for every delayed schedule.

```sh
for late in 1 2 3 seed:1; do
  EXACT_VULKAN_LATE=$late EXACT_VULKAN_VALIDATION=1 cargo test --release --manifest-path gpu/Cargo.toml -p exact-gpu-vulkan --features corpus --lib -- --include-ignored --nocapture --test-threads=1 &&
  EXACT_VULKAN_LATE=$late EXACT_VULKAN_VALIDATION=1 cargo test --manifest-path gpu/Cargo.toml -p exact-gpu-vulkan --features corpus --lib -- --include-ignored --nocapture --test-threads=1 qualification:: lifetimes:: corpus::draw_work || exit 1
done
```

The hourly profile matrix is declared in [gpu-vulkan-profiles.toml](../../loop/tables/units/gpu-vulkan-profiles.toml). Set `EXACT_VULKAN_PROFILE=vulkan11` when running any of the three rows on the software driver to cap the API at Vulkan 1.1.128 and restrict the extension list to `VK_KHR_create_renderpass2`, `VK_KHR_maintenance1` and `VK_KHR_swapchain`. Core feature flags and format limits come from the executing adapter. The unrestricted selection runs when the variable is unset. `adreno620`, `minimum11`, `render_pass1` and `narrow_formats` name stated device models (`src/ffi/model.rs`), which narrow the API, extensions, optional core features, limits and format features the driver reports; `corpus::model_tests` runs the generated device frames on the unrestricted device and on every model in one process, and fails when a frame is refused after a Vulkan call, differs from the reference on the unrestricted device, or reaches the driver with anything the model does not support. The profile and completion environment variables affect test executables only.

## Native game screen

On Linux, `attach_window` borrows the Xlib or Wayland handles and retains their window owner through detach. It accepts the game’s RGBA8 target and, when only BGRA8 is advertised, blits between the two UNORM formats at the same extent. `read_surface` requests one read of the next presented image in its actual format. `resize_window` follows a window resize that races the native extent by skipping until the chain matches. For a held or offscreen game, `offscreen_target` attaches a view without a window system. Device recovery restores both sorts of view.

`register_manifest` accepts serialized records from the validated game shader ledger. The bundle check records their SHA-256 seals in `baked-shaders.txt`. A game with its own shaders can set `EXACT_VULKAN_MANIFEST_SHA256` when compiling the executor to the lowercase SHA-256 of the complete manifest output by its validated Vulkan bake. The digest covers the executor manifest following the game's shader selection table. Supply this build input from the bake, independently of the file loaded at run time.

## Surface qualification

Open `VulkanDevice::with_surfaces` for the selected window system. Attach an owned native window with `attach_native_surface`, or attach a headless surface with `attach_headless_surface`. The texture passed to `PresentTarget::Surface` has the attached extent and RGBA8 or BGRA8 format. `resize_surface` takes the new pixel extent. After an out-of-date result, the next frame queries and replaces the chain at the last extent. A changed extent waits for the host size event. Every refusal ends with a fix the host can make in the state it is in.

`SurfacePlatform::Android` opens a device whose instance enables `VK_KHR_surface` and `VK_KHR_android_surface`; the host's callback to `attach_native_surface` makes the surface on its `ANativeWindow`, and the target is RGBA8, the format such a window lists (LLP 1187.001 B1). The member exists on every host. Where the loader lists no extension a platform requires, the device does not open, and the reason names that extension and the platform: `Vulkan loader lists no VK_KHR_android_surface, which SurfacePlatform::Android requires`.

A chain declares no rotation and no mirror as its pre-transform: the present is a copy, and nothing would draw the turn (LLP 1187.001 B3). At the identity the chain declares the identity, and at `INHERIT`, where the platform owns the orientation, it declares `INHERIT`. At a rotation or a mirror, a surface that is not Android's and that supports the identity has a chain that declares the identity, and the presentation engine turns the picture. That chain is refused where it is suboptimal at every present, since it would be replaced at every frame: on Android, and on a surface that has answered it `VK_SUBOPTIMAL_KHR` at the same transform and extent, where the answered picture is shown and no second chain is made. A surface that does not support the identity is refused at a rotation or a mirror too. Where a chain's capabilities are asked for twice, the transform is the last query's, as the extent is.

Each refusal names the transform and ends `fix: hold the display's natural orientation`. A first attach attaches nothing. `resize_surface` returns the refusal and changes nothing. `resize_window` records the size, and the next frame names the transform. The frame after the `VK_SUBOPTIMAL_KHR` that met a turn is `PresentSkipped` with a fault, as is each frame after it, and the surface keeps the chain it had. A recovery keeps the surface attached and starts it with no chain. Presenting resumes when both the transform and the extent allow a chain, which after a quarter turn needs the host's new size.

A resize passes the current chain as `oldSwapchain`. Before replacing a second chain, the device finishes the retired one. Detach waits for the queue and every outstanding native acquire and present fence, then releases the chains, native surface and window owner. Keep the window and display handles valid until detach succeeds. A lost native surface stays attached through device recovery. Detach it and attach its replacement on the live generation.

A missed one-second bound or device loss stops the generation. Every window and frame gets the loss and a recovery action. Call `recover_device` to open a new device on the instance and rebuild each usable window. A window whose current extent differs from its requested extent stays attached without a chain. Resize it to the current extent. A failed recovery retains all attachments for a retry. Final closure retries transient allocation errors within its original deadline. If completion and native loss are both unconfirmed, the host receives a diagnostic on standard error naming the whole generation retained until process exit.

The blocking test `cargo test --offline --manifest-path gpu/vulkan/Cargo.toml --test presentation` exercises the production presentation and generation code with an in-memory queue. It samples the two-window machine and separately walks every three-present ordering of three images on the two windows. It also turns an Android window to each of the three other transforms: the frames after the turn are refused by name, a recovery keeps the surface attached, the identity resumes, and a driver that hides the turn from the capability query fails the check. Each ordering closes successfully and misses each outstanding fence in turn. The blocking sample cycles through all three image indices on each chain. The hourly walk replays each enabled prefix from a fresh device. It compares replies, both chain identities, fence obligations by image and the serial covered by queue idle. Destruction is checked through teardown. A subprocess owns each subtree so a deliberately abandoned generation ends with the process.

The walk starts with one accepted present on the first of two attached windows. Core WSI also starts with three outstanding rendering slots. One step is a host call with its native answer. A second non-default result that continues the same call costs the second step. Depth two includes every enabled prefix, both query passes, each allocation occurrence, both windows in recovery, transient final-close retries and faults after a successful suboptimal acquisition. A resize changes the host extent. On the Android window each window also has an extent of its own: a fresh window reports the size it is attached at, a resize changes the window's extent and then its host's, a resize refused before its chain is replaced leaves both where they were, and an extent that races its host is the recovery's own step. Rendering consumes the original acquisition semaphore only when submitted. The native walk reads the acquisition order from three presents on a probe chain. Longer paths carry surface loss and a changed window extent through a missed frame bound, replace a retired chain after an unqueued memory error, and close while an idle worker's return is withheld. On four-image headless chains the core walk visited 707 states in 64,571 sequences and the fenced walk visited 755 states in 80,457 sequences, with all replies and obligations agreeing. The core walk on the Android window of the table below visited 707 states in 64,571 sequences on either device profile, the core walk's counts, with all replies and obligations agreeing. Each total includes five directed paths beyond the depth-two enumeration. The held-front sweep also withholds the displayed image. Run the declared commands in `gpu-vulkan-surface-law.toml` and `gpu-vulkan-surfaces.toml` under the validation layer.

### Window-system doubles

| Boundary | Behavior supplied by the test |
| --- | --- |
| In-memory queue | Acquisition and rendering complete immediately. Acquisition returns the selected available image of a three-image chain. The ledger retains each queued present and its semaphore until a wait collects that image's fence. An explicit native loss ends the generation. |
| Immediate and persistent status | The underlying acquire and present run on real swapchains. A rejection can be one-shot or persist until recreation. Out-of-date status can persist on a chain. Surface loss and a window's current extent belong to the native surface and survive device replacement. |
| Held front image | A private native acquisition holds the displayed image. It finishes its acquire fence before issuing another native acquisition or handing its semaphore and fence to a caller. A failed wait retains the pair. Closure must finish the private acquire fence and propagates a failed wait. |
| Suboptimal and unchanged extent | One profile reports suboptimal on successful acquisitions. Another invalidates a selected chain at its existing extent. Tests can narrow the reported extent or present-mode list and refuse a second surface on a window or a second chain beside a retired one. |
| Fenced | Every queued present arms a fence. A simulated signal requires a successful native queue idle after the present and the driver fence too when one was passed. Scripted delays only withhold signals. An unqueued memory error leaves its fence unarmed. The native fenced walk passes and waits the driver fence directly. On a headless surface that offers no compatible modes, its fixture creates a fixed FIFO chain without the optional mode list. It accepts the best-practices advisory for that omission and checks every other warning and error. |
| Native failures and completion | Failures are dealt at a named call and occurrence. A queued scripted rejection still executes the physical present. A scripted memory failure leaves the image acquired. An unclassified scripted present enqueues nothing. Its fence cannot prove closure. Before returning synthetic device loss, the double finishes the real queue and outstanding native fences. A delayed completion read can withhold real completion. Coverage compares acquisition and presentation with the final return at the executor. |
| Android window | A headless surface stands in for the window's. What LLP 1187.001 cites of the platform: a current transform, and an extent as the user sees it; suboptimal from a present alone, while the chain's pre-transform is not the current one; no out-of-date result for a changed size; FIFO listed, with MAILBOX where a buffer is spare; the platform layer's minimum image count, and more images returned than asked for where a test arranges them; inherit alpha; RGBA8; and a timeout from an acquire while the window holds every buffer. The fixture's own choices, which are no facts of Android: RGBA8 as the only format and those two as the only modes; every call after the window's end answered surface lost; a consumer that keeps one buffer; a starved acquire answered at once; and a chain made on a still starved window answered as the test deals it, made or surface lost. A test can also say that the window supports no identity transform, turn it between two capability queries, and give a desktop window a turn. A turn, the window's extent, its buffers and its image counts outlive a recovered device. The double is no reading of a phone. |
| Real-frame reading | Uses native status, images, semaphores, fences and readbacks. It refuses an armed injection. The layer remains active through destruction. |

The surface sweep runs seven WSI profiles for each API profile. The tests of the Android window (`surfaces::android`) select that profile themselves and run in every row; the `android` row also runs every other surface test with an Android window. On hardware, select its ICD, check the adapter identity and run one suite at a time. The headless suite needs `VK_EXT_headless_surface`.

```sh
for profile in full vulkan11; do
  # The Vulkan 1.1 profile cannot draw the indirect fixture, which says so by failing.
  skip=
  [ "$profile" = vulkan11 ] && skip='--skip indirect_arguments_match_the_equivalent_direct_draw'
  EXACT_VULKAN_PROFILE=$profile EXACT_VULKAN_VALIDATION=1 cargo test --offline --release --manifest-path gpu/vulkan/Cargo.toml --features corpus --lib -- --include-ignored $skip --nocapture --test-threads=1 || exit 1
  for wsi in immediate persistent held-front suboptimal unchanged-extent fenced android; do
    LP_NUM_THREADS=2 EXACT_VULKAN_WSI=$wsi EXACT_VULKAN_PROFILE=$profile cargo test --offline --release --manifest-path gpu/vulkan/Cargo.toml --features corpus,surface-tests --lib -- --include-ignored surfaces:: surface_boundary:: --skip whole_presentation_walk --skip presentation_subtree --skip continuing_native_results_in_one_host_call --nocapture --test-threads=1 || exit 1
  done
done
```

A host with a driver and no compiler runs the two executables Cargo prints for `--no-run`. Where the Khronos layer is not installed, put its library and manifest in one directory and name that directory in both `VK_LAYER_PATH` and `LD_LIBRARY_PATH`, because the manifest names the library without a path. A run writes the driver's shader cache and the layer's validation cache under the user's cache directory. Set `XDG_CACHE_HOME` to keep both in a directory of the run.

On a Linux display host, select the hardware ICD, provide a live X display in `DISPLAY` and run the window test in its own process. It maps a 320 × 240 window, presents twelve frames, resizes to 400 × 300, reads the final picture where supported and detaches. Its validation log includes destruction. A missing display fails the test. The second command requires an ICD with VK_EXT_swapchain_maintenance1 and verifies a signalled present fence through resize and teardown. Headless qualification does not execute the display present-fence path.

```sh
cargo test --release --manifest-path gpu/vulkan/Cargo.toml --features xlib-test --lib surfaces::validated_xlib_window_and_resize -- --exact --ignored --nocapture
cargo test --release --manifest-path gpu/vulkan/Cargo.toml --features xlib-test --lib surfaces::validated_xlib_present_fences_and_resize -- --exact --ignored --nocapture
```

Where a present fence is passed, the executor reads the present-mode capability query and then the core query, and takes the chain's extent bounds from the core query. The layer holds a chain's extent to the core query it last saw. With only the present-mode query, the chain made after a window resize is reported under `VUID-VkSwapchainCreateInfoKHR-pNext-07781` against the earlier extent, which both display checks read in ten of ten runs.

Both checks passed ten times each on a Radeon 680M under Mesa RADV 25.2.8 with no monitor connected. The instance reported `VK_EXT_surface_maintenance1` and the device `VK_EXT_swapchain_maintenance1`, so the present-fence path ran, and the second check saw a signalled native present fence in every run. The surface reported IMMEDIATE, MAILBOX, FIFO and FIFO_RELAXED, a minimum of three images and no maximum, and a FIFO chain returned three images with transfer-source usage. Each run presented twelve frames, compared 307,200 bytes per frame, resized, compared the final picture and detached with an empty validation log. No frame reported out of date or suboptimal, so native invalidation has not been read on a display.

The display was a 1280 × 800 virtual monitor at 60 Hz of a headless compositor, reached through an X server running as that compositor's client:

```sh
dbus-run-session -- gnome-shell --headless --no-x11 --virtual-monitor 1280x800 --wayland-display <name> &
WAYLAND_DISPLAY=<name> Xwayland :<n> -geometry 1280x800 -noreset -auth <file> &
```

Started outside a desktop session, the compositor's own X server answers no client: the compositor's volume control opens that display from the compositor's main thread and waits there for a server that accepts no connection, so the compositor runs without it.

## Linux game-host admission

LLP 1187 §3 requires all six readings on the declared Intel or AMD GPU. The tested configuration includes the vendor ID, device ID, physical device type and Vulkan driver ID (`VkPhysicalDeviceDriverProperties::driverID`). Record these and the display. A different driver on the same GPU needs its own readings. Select its hardware ICD for both executors and verify their adapter IDs agree. Record the measured population only after every applicable bar passes. A virtual display exercises presentation. Physical scan-out remains a separate observation.

Build the existing corpus on a compatible Linux system with the pinned validator. Carry the executable Cargo reports for each command as `corpus-release` or `corpus-dev`. Its frame data and shaders are embedded. The display system supplies the loader, hardware ICD and matching validation layer.

```sh
cargo test --locked --offline --release --manifest-path gpu/Cargo.toml -p exact-gpu-vulkan --features corpus --lib --no-run
cargo test --locked --offline --manifest-path gpu/Cargo.toml -p exact-gpu-vulkan --features corpus --lib --no-run
```

The commands below distinguish runnable checks from the measurements that still need a Linux fixture. The proposed carried executables are named here to specify what a hardware run needs. The matched quad examples and ELF byte attribution are shared with the Android reading below. Linux still needs a paired frame timer, window command-buffer counts, cold and warm launch timings, and a transient-commitment fixture where that capability is granted.

| Bar | Reading on the declared GPU | Carried inputs and command |
|---|---|---|
| Bytes | In matched release builds, attribute text to the crate of the symbol's own path. Vulkan ≤350 KiB (358,400 B), zero translator or wgpu symbols. Including shader libraries, the Vulkan fixture must save at least the reference build's wgpu and translator text bytes minus 358,400 B. | Bake the quad with `bake_vulkan_reading`, pin the SHA-256 of `quad.exm` with `EXACT_VULKAN_MANIFEST_SHA256`, and build the `matched_wgpu` and `matched_vulkan` release examples. Carry both stripped and unstripped executables and the fixture directory. Run each example with that directory as its argument. Use `python3 gpu/measurements/bytes.py --elf llvm-nm <unstripped-executable>` for each example, and `wc -c` on the stripped binaries and `quad.exm`. |
| Frame CPU | Steady is one 4 KiB write, one pass and four draws. Heavy is one pass and 2,000 draws. In each of three fresh processes discard 200 warmups per executor and workload, then alternate 24 pairs of drained 100-submission blocks on one user-initiated thread. Measure thread CPU inside submit and poll, with waits separate. Report median and range, paired ratio, and load before and after each workload. Above one-minute load 40, recheck after five minutes and do not start if still high. Discard a reading ending above 40. In **each** process, steady Vulkan CPU ≤105% of wgpu and elapsed ≤100%, heavy CPU ≤85%. | Proposed release `linux-bars` with both executors and baked ring fixtures. Run `./linux-bars frame-cpu` three times, each as a new process. The game cube benchmark measures other workloads. |
| Command buffers | Count 600 frames **of each kind** on the window device. Each drawn, upload-only, readback-only and present-only frame uses one command buffer. Each empty frame uses zero. | Proposed development `linux-counts` with a display surface and the D6.3 counters. Run `./linux-counts command-buffers`. Partial checks available now are `./corpus-dev --exact qualification::upload_cost_depends_on_changed_bytes_and_empty_frames_do_no_gpu_work` and `./corpus-dev --exact qualification::render_readback_and_shared_presentation_use_one_submission_each`. |
| First frame | Bake 24 pipelines with a fresh constant folded into every function for each cold reading, with the same unseen source on wgpu. Time each launch over two spans in its one process, excluding bake and cache export: the submission, from the first pipeline-creating submit through all 24 ready replies and commit, and the whole, from just before the device is created to that commit. Cold Vulkan no longer than wgpu's cold launch on the whole, in each process and by the medians of the three (the Vulkan executor's bar for now, LLP 1187 §3), with the cold submissions recorded beside it. Export the committed descriptors, then launch the same variant in a fresh process with its saved cache, require all descriptors to hit and measure the warm submission ≤50% of the Vulkan cold submission. | Proposed release `linux-bars`, fresh variant sets prepared by the build-side bake, matching WGSL, validated SPIR-V and a writable cache directory. Run `./linux-bars first-frame fixtures cache` to launch the cold pair and the warm child. Pipeline-cache import, export and hit evidence are prerequisites. |
| Memory | Applies only if the device grants transient attachments. Run one completed 4× colour/depth pass at 1170 × 2532 with resolve, keep the attachments live and use dedicated allocations. Read `vkGetDeviceMemoryCommitment` for the transient attachments and the non-transient size, recording memory types. Median over five fresh processes must be ≤10% of non-transient size. | The executor currently leaves the capability ungranted, so record N/A. When granted, carry the proposed release `linux-bars` with the attachment fixture and run `./linux-bars memory` in five fresh processes. |
| Pixels | Drain both executors on the same GPU over the whole D6.2 corpus. Match reply identities and causal order, every exact-class readback byte and every numeric-class fixture's predeclared per-channel tolerance. | Run `EXACT_VULKAN_VALIDATION=1 ./corpus-release --include-ignored --nocapture --test-threads=1`. Its exact-class inventory is checked by `corpus::validated_corpus_matches_on_the_same_adapter`. Account for the numeric inventory and tolerances on the candidate GPU before recording this bar. |

For the display leg, carry the release libtest executable reported by `cargo test --offline --release --manifest-path gpu/vulkan/Cargo.toml --features xlib-test --lib --no-run` as `xlib`. With a live display, run `./xlib --ignored --exact surfaces::validated_xlib_window_and_resize --nocapture` and, with present fences, `./xlib --ignored --exact surfaces::validated_xlib_present_fences_and_resize --nocapture`. The window and loss readings alone grant no population row.

## Launch

Pipelines that follow one another in a frame compile in batches of at most eight, each in a native call of its own, and their replies keep command order (LLP 1187 §9). A thread's first native pipeline call costs several of its later ones on some drivers, so no pipeline of a product is a thread's first. As it opens, a device makes and destroys one small pipeline of its own on the thread that asks (two modules that write zeros, a layout with no set, one colour target, no pipeline cache: `src/resources/warm.rs`). A device lost while it warms the asking thread does not open, and a loss a kept thread's warming call meets is taken at the next frame or poll, once, as any loss is; any other failure of warming leaves the device usable and that thread cold. A batch's first pipeline is made on that asking thread and each other on a compile thread the device keeps (`src/kept.rs`): seven at most, which with the asking thread compile a batch of eight at once, each made once, warmed the same way as it starts, and parked between batches. The parked threads are woken only for a batch with a pipeline beyond its first: a lone pipeline is the asking thread's and wakes none, and a frame that makes no pipeline asks nothing of them. The asking thread makes whatever no kept thread has begun, so no batch waits for a thread that is starting or warming, and a thread that cannot start leaves its batch to the asking thread. Threads are kept whole or not at all: after one could not start, at registration or at a batch, no other is asked for, the next batch of two or more is made by the asking thread alone, the threads that did start are ended by then and given none of its pipelines, and the batch after it asks again. A compilation that panics is the frame's refusal at its command and its thread goes on to the next task. A device lost behind an earlier failure, in a compilation or in the preparation that ended the batch, still ends the generation: the frame's refusal is enqueued first and the loss is taken once, whichever compilation returns first. The threads are ended when the device is lost and when its generation is closed, in recovery or in drop: a task none has begun is dropped unrun and each thread is joined once it has returned, before anything is released. The wait is bounded (LLP 1187 R2): the closure's one-second deadline starts before the threads are asked to end, and a loss waits no longer than that before it is reported. A thread still inside a native call at the deadline is left, and nothing it can touch is released: recovery keeps the generation for a retry, and a dropped device gives the generation up whole, threads and warming kit included.

The rule of when the threads are made is one count, and a device below it makes none. All seven are made, ahead of any frame, when the shaders registered with the device come to hold sixteen vertex entries (`RUN`). That count is what a device knows of the pipelines to come: a baked manifest holds shaders, not pipelines, and each pipeline of the launch fixtures has a vertex entry of its own, 24 to a manifest. A device whose shaders hold fewer starts no thread for any batch: the asking thread, warmed as the device opened, makes every pipeline of every batch. A device whose saved cache loaded makes none either: a warm launch makes its 24 pipelines in 3.3 to 4.2 ms on the Adreno 722 and 5.9 to 13.1 ms on the Pixel 5 (below), where one kept thread's warming call takes 14.363 to 39.827 ms and 7.517 to 19.757 ms. The threshold is two batches. On the Adreno 722 a thread that has made a pipeline makes one of the fixture's in 3.083 ms, and a kept thread's first call takes 38.2795 to 68.170 ms on the small processors it starts on, so a thread made as a frame arrives is of use only past a dozen pipelines, and one made at registration has warmed beside whatever the product does before its first frame. Over four sittings (below) the 24-pipeline launch reads 60.002 ms there on eight kept, warmed threads, 90.203 ms on the asking thread alone, 98.4205 ms with a thread made for each pipeline and 71.6855 ms on the reference; on the Pixel 5, where the calls in flight decide and a first call costs little, 64.803, 100.127, 79.592 and 84.9375 ms. The phones have read one pipeline and 24 and nothing between, so no reading supports a thread for a batch of two or three, whose pipelines the asking thread has made before a thread started beside them has warmed: below sixteen entries a device pays for no thread.

`corpus::launch_tests` holds the order of replies and the first frame's pixels against the reference, a failing pipeline among others, a thread that cannot start, a compilation that panics on each kind of thread, a device lost behind an earlier failure in a compilation and in a preparation, the whole sequence of replies to a loss beside a failure in each order the two compilations can return, the whole-pipeline rule for a warm launch, a saved cache the driver refuses, the limit on what is saved, and each refused form of a saved cache. Each of the first five counts the pipelines the driver still holds. Its devices register a run of vertex entries, so each keeps its seven threads unless a saved cache loaded. `kept::tests` holds the threads alone, with tasks that touch no driver: seven at most, made once and joined at the end; a task that panics on a kept thread, after which both threads serve the next batch; the end, which drops what waits and joins what runs; an end by a deadline, which leaves a thread still inside its task for a later end to join and asks nothing of it meanwhile; the asking thread making what no kept thread has begun; and a thread that cannot start, at a batch or ahead of one, whose batch the asking thread runs alone, by the thread each task ran on and the count of tasks given to a kept thread. `corpus::pool_tests` holds the device: its asking thread warmed as it opens and no thread for a lone pipeline; no wake-up of a parked thread for a frame without a pipeline or with one, and one wake-up for a batch of three; below a run of vertex entries, no thread for a batch of three or for batches of eight and four, each native call on the asking thread; the seven threads a run makes once, and none with a loaded cache; the threads made ahead at sixteen registered vertex entries, not one entry sooner and not with a loaded cache; a device dropped with a task held running on each of its seven threads and one waiting, which is dropped unrun before each running one ends and each thread is joined; a device lost in that same state by a frame that makes no pipeline, which keeps no thread, and whose replacement warms anew and gives its threads its first batch; a kept thread held inside its task past the bound, beside which the loss is still published, recovery keeps the generation until the thread has returned, and a dropped device keeps its context and destroys nothing; a device lost as it warms its asking thread, which does not open; a device lost in a kept thread's warming call, reported once at the next poll; and a warming pipeline refused under the render-pass profile, in its render pass or in every native call, after which the device makes its threads cold and launches the same pixels. Each counts the threads made, returned and joined and the pipelines left with the driver once the device is gone: 0 or 7 threads made and as many joined, and no pipeline left.

`examples/reading` takes the §3 launch rows, one executor in each process: `reading cold 0`, `reading wgpu 0` and `reading warm 0`, in the directory `bake_vulkan_reading` wrote, with the runner built against that process's manifest. Every launch checks the fixture manifest before anything else. A cold launch keeps its saved cache in `saved-caches`, a directory the reading makes there for itself with owner-only permissions, and the warm launch opens the cache through that directory: a directory that belongs to another user or is open to others is refused by name, and no symbolic link is followed for the directory or the file (`tests/reading.rs`). The Linux software driver leaves a pipeline's code to its first draw, keeps only a header in its cache (a 104-byte envelope) and reports no pipeline as served from it, so its times are the executor's own work and say nothing of a phone's compiler, and the warm launch exits 78 unread. The warm row and both bars are read on a phone.

**A launch's two clocks.** A launch row holds three times. The submission is the first frame's on a device already made, from its pipeline-creating submit to the commit after all 24 `PipelineReady` replies. The whole is that same frame from just before the executor is asked for anything: before `VulkanDevice::new` on this executor (before `with_trusted_pipeline_cache` for a warm launch, whose saved bytes are already read) and before `WgpuDevice::new_native_comparison` on the reference. Each of those calls asks for the instance, chooses the adapter and creates the device, so the clock starts before the instance and the adapter are asked for. That is the earliest point both executors have, and it is where the cold launch's bar is read from (LLP 1187 §3). The third time is the part of the whole that ends as the device is returned. On this executor the whole therefore holds the Vulkan loader and the driver being loaded, the instance, the adapter's choice, the device with its command pool, its pipeline cache, its allocator and the warming pipeline, then the shaders' registration, at which a cold launch's seven threads start and warm ([Launch](#launch)), then the submission. On the reference it holds the instance, the adapter, the device with the two compute pipelines of its indirect-call validation, then the submission, inside which it translates and makes its shaders. Nothing of the reading's own is in the whole: the fixture's files are read and decoded, the saved cache is read and the load is taken before the clock starts, and nothing is printed or saved until the frame has committed.

A clock started before the device alone would leave out the instance and the adapter. The reference has no point of its own to start that clock at, since its one call makes all three, so two more readings take what it would leave out: `reading adapter 0` and `reading wgpu-adapter 0` each ask one executor for its instance and its adapter, alone in a process, and drop them with no device made. The reference gives its adapter's name only once both are dropped, so both are read to the drop, and this executor's row also holds the time before it. [reading-software.txt](reading-software.txt) holds what the reading printed on the Linux software driver in the release build, each fixture baked afresh and each row a process of its own; the admission test holds the table to it. A cell is the ms of each of the three processes:

| On the software driver | This executor, cold | The reference |
| --- | --- | --- |
| The submission | 4.757, 4.539 and 3.973 | 10.099, 11.558 and 9.084 |
| The whole, from just before the instance is asked for | 78.910, 65.812 and 68.059 | 80.779, 64.485 and 76.294 |
| Of the whole, until the device is returned | 72.760, 59.684 and 62.996 | 70.679, 52.926 and 67.210 |
| The instance and the adapter, alone in a process and dropped | 30.104, 32.412 and 28.603 | 29.172, 40.917 and 34.862 |

So on that driver the instance and the adapter are 28.603 to 40.917 ms of a device creation of 52.926 to 72.760 ms on either executor, and a clock started before the device alone would read about that much less on both. This executor's adapter was chosen 0.101 to 0.168 ms before its drop returned. The three warm launches there are unread, and print their times beside the reason: submissions of 7.878, 7.926 and 5.978 ms inside wholes of 81.131, 72.357 and 63.677 ms. Read by the judge as a phone's rows would be, the cold launch there is no longer than the reference's on the whole in two processes and by the medians, and longer in the second, `process 2: cold launch from before its device (ms) 65.81237 exceeds 64.48500`, where its submission is under half the reference's in every process. On this driver a device's creation is most of the whole and varies by more than the launch's pipelines take, so the whole says little of them there; the software driver is no population, and that finding admits or refuses nothing. The host's one-minute load was 39.11 through these rows, so they are compared with each other and with no other sitting, and a phone decides what a device's creation costs.

## Android offscreen reading

Two phones have been read, each from its shell, offscreen, with both executors on the same adapter: at head `595a46795`, and again at head `f3e52ed29` on 2026-12-01, where the executor keeps and warms its compile threads ([Launch](#launch)). The later sitting took `launch` and `bars` and nothing else. Each phone was watched through it and was at thermal status 0 before and after, the A069P's battery at 30 °C throughout and the Pixel 5's at 24.5 to 24.8 °C.

- The A069P (Android 16): Adreno 722, Qualcomm's driver 0x80320038 (compiler E031.47.18.42), Vulkan 1.3.284. The profile selected all six core paths (rendering, render_pass2, barriers, copies, completion, vertex_binding) and reported maintenance5, robustness2, independent blend, indirect first instance, two samples and full 32-bit indices: the unrestricted Linux qualification's profile, with no phone fallback. The later sitting is the phone's third reading of the bars, and replaces the second as that replaced the first.
- The Pixel 5 (Android 14): Adreno 620, Vulkan 1.1.128. The profile is the legacy one: render passes (render_pass2 by extension), first-generation barriers and copies, fences, and neither maintenance5 nor robustness2. Since the phone's first reading it enables `VK_EXT_pipeline_creation_feedback`, which the later sitting's profile printed as granted. That sitting is the phone's second reading of the bars and replaces the first.

[admission.tsv](admission.tsv) and [admission-pixel-5.tsv](admission-pixel-5.tsv) hold the later sitting's `frame` and `launch` rows in the form of the Metal record, each launch one executor alone in a process, and before each launch row of this executor the `# registration` and `# cache` rows its process printed. A launch row of that sitting holds its submission's time alone. A row the reading prints now holds two times more, the whole's and the device creation's own ([A launch's two clocks](#launch)); the judge reads them where a row has them, and a row without them, as every row of the Metal record is, is read as it was. `cargo test --manifest-path gpu/vulkan/Cargo.toml --test admission` judges the two records with the judge of the Metal record (`gpu/measurements/admission.rs`), which holds one executor's median to the other's and each process by itself, under the Vulkan executor's bars (LLP 1187 §3). Its cold launch may take as long as the reference's, where every other executor's may take half, and is held on the whole, in each process and by the medians of the three processes. The judge prints each cold submission beside the reference's as a reading and finds nothing in it. Its warm launch is held on the submission, to half its cold launch's. The test states each record's findings whole, and holds the table below to the two records, cell for cell. A cell is the judge's verdict over the record's three processes, then each process's reading and the most its bar allows that process, in the order the processes ran:

| §3 bar | A069P, Adreno 722 | Pixel 5, Adreno 620 |
| --- | --- | --- |
| Steady frame, CPU: at most 105 % of the reference's | met in each process: 155.64635, 153.69948 and 148.52814 µs against 489.46816, 421.91819 and 399.84901 | met in each process: 70.57191, 69.73667 and 72.01613 µs against 264.46604, 266.50173 and 272.25320 |
| Steady frame, elapsed time: no greater than the reference's | met in each process: 158.43703, 157.19214 and 151.63774 µs against 476.99070, 408.95413 and 387.71957 | met in each process: 72.73772, 72.56589 and 73.90757 µs against 254.39634, 256.27147 and 261.99847 |
| 2,000-draw frame, CPU: at most 85 % of the reference's | met in each process: 566.15756, 571.85945 and 571.36326 µs against 592.79688, 596.38766 and 598.95401 | missed in each process: 1070.14763, 1075.90391 and 1077.88287 µs against 1003.97449, 1017.52147 and 1008.75987 |
| Cold launch of 24 pipelines, from just before the device's creation: no longer than the reference's | unread on this clock; the submission, which no bar holds, read 84.84880, 69.72990 and 65.73969 ms against the reference's 73.17005, 70.73005 and 71.67234 | unread on this clock; the submission, which no bar holds, read 75.31204, 74.02949 and 75.05881 ms against the reference's 83.41126, 84.76209 and 86.77699 |
| Warm launch, by its submission: at most half its cold launch's | met in each process: 4.22552, 3.26370 and 3.42620 ms against 42.42440, 34.86495 and 32.86984 | met in each process: 6.18979, 13.13651 and 5.86214 ms against 37.65602, 37.01474 and 37.52940 |

**Both phones are unread on the cold launch's bar.** Their launches were read on the submission, before the reading printed the whole, so the judge finds that bar unread in each process and by the medians: four findings for each phone, the first `process 1: cold launch from before its device (ms) unread`. A bar unread is not a bar met. What the submissions were found to be under the bar as it was first written is not carried over: they are readings now. On the A069P the judge prints `process 1: cold pipelines (ms) 84.84880 against the reference's 73.17005, longer: a reading, held to no bar`, and no longer than the reference's in the other two processes and by the medians (69.72990 ms against 71.67234). On the Pixel 5 it prints no longer in every process, and 75.05881 ms against 84.76209 by the medians. The launch probe's rows that hold both spans ([The executor as it ships, on both phones](#android-offscreen-reading)) made the same fixtures in every process and are not cold launches, so they are no rows of a record and the judge reads none of them. The next sitting of `gpu/vulkan/android-reading bars` reads both records again, each launch with its whole.

The judge's other findings are three, the Pixel 5's 2,000-draw frame in each process. On that frame the judge reads the two executors' medians and not the paired ratio. On the A069P the median of each process's paired CPU ratios is 0.81492, 0.81322 and 0.81634, under 0.85, and the largest paired ratio of each process is over it (1.22745, 1.19503 and 1.26175); on the Pixel 5 the medians are 0.92155, 0.90221 and 0.90601 and the largest 0.96779, 0.97057 and 0.97852.

**The warm launches are readings.** Each warm launch loaded the cache its process's cold launch had saved (132,111 to 132,206 B on the A069P, 114,228 to 114,245 B on the Pixel 5), and its `# cache` row is what the driver's creation feedback said of the 24 pipelines it then made: all 24 reported on, and all 24 served from the cache by the pipeline's own record, in every warm launch of both phones. That record alone makes a launch warm (LLP 1187 §3), a launch with fewer prints no row, and the admission test refuses a record whose warm launch lacks the row or reads fewer in it. The row's last column counts the pipelines whose every stage's record is also valid and marked as a cache hit: 24 of 24 in each warm launch of the Pixel 5 and 0 of 24 in each of the A069P. So the Adreno 722's driver marks the hit on the pipeline's record and on no pipeline marks it on every stage's. The reading prints the counts and not the stage records, so it does not say whether that driver leaves a stage's record unwritten, which Vulkan allows, or writes it without the hit. The column is a diagnostic beside the pipeline's record and decides nothing. Each cold launch reads 24 reported on and 0 from the cache in both columns, on both phones.

**What the sitting changed.** At head `595a46795`, before the device kept or warmed a thread, the A069P's cold submission read 121.595157, 118.050573 and 82.411302 ms against the reference's 70.927604, 70.623073 and 70.602448 ms, longer in every process, where it now reads 84.848802, 69.729896 and 65.739687 ms against 73.170052, 70.730052 and 71.672343 ms. There its warm launch read 11.8 to 17.3 ms, and its 2,000-draw frame was met in two processes and missed in the first (694.1 µs against 608.1). The Pixel 5's cold submission read 94.488864, 70.931361 and 75.496310 ms against 84.555529, 86.212874 and 85.750738 ms there, longer in the first process, and its warm launch was unread, because at that head the profile asked a device below Vulkan 1.3 for no creation feedback. The A069P's first reading, at a head before that, gave a 2,000-draw paired ratio of 1.074 to 1.085 and a cold launch of 82.4 to 84.9 ms against 75.2 to 76.8 ms, from a harness that ran both executors in one process, so those rows stand beside none above.

The indirect fixture is no bar of the judge and the later sitting did not run it. At head `595a46795` the reference's indirect draws were wrong on the A069P (below), and the fixture did not run on the Pixel 5, whose profile has no sized robust index fetch.

**Where the cold launch went.** On the A069P, before the device warmed a thread, one pipeline of the launch fixture, `p0`, took 12.4 to 13.1 ms on this executor from its baked modules, 12.7 to 15.7 ms on this executor from the modules the reference generated for the same source, and 5.1 to 5.5 ms on the reference. The baked shaders were not the cost: the same pipeline cost that driver about 2.5 times as much through this executor, and a batch of eight threads recovered about a factor of three. As it ships, with the asking thread warmed, `p0` reads 9.272 ms there against 5.184 ms on the reference (The executor as it ships, on both phones, below). [What the driver is handed](#what-the-driver-is-handed) lists every difference between the two executors for `p0` and the knob that removes each. Both phones have read every knob.

**The Pixel 5's launch reading.** `gpu/vulkan/android-reading launch` at head `3041601f8`, each cell a process of its own, at thermal status 0 before and after. The probe made the same `p0` shader in every round and the same three fixture variants under every knob. A fresh process empties the application's cache, but nothing here establishes that the system's shader cache had never seen that source, which a cold launch requires (LLP 1187 §3). So each reading below is of pipelines made in a fresh process, not of a cold launch in that sense. One pipeline, `p0`, was made as shipped, under each knob and on the reference, in three rounds: a cell is the time to make it in ms and, in brackets, the part of that inside the native pipeline call. The 24-pipeline launch fixture's first frame was read in three processes under four knobs: a cell is the time to make the 24 pipelines, the time inside their native pipeline calls summed over their threads, and the time to register the modules before the interval, in ms. Each median is of the first number of its three cells.

| Knob | `p0` round 1 | `p0` round 2 | `p0` round 3 | `p0` median | Fixture process 1 | Fixture process 2 | Fixture process 3 | Fixture median |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `shipped` | 7.783 (7.694) | 6.505 (6.419) | 6.812 (6.699) | 6.812 | 84.423, 502.436, 0.585 | 69.620, 452.423, 0.554 | 74.774, 469.235, 0.536 | 74.774 |
| `engine` | 6.753 (6.654) | 7.088 (6.983) | 6.550 (6.464) | 6.753 | | | | |
| `maintenance5` | 6.991 (6.875) | 6.551 (6.464) | 6.929 (6.782) | 6.929 | | | | |
| `rendering` | 6.887 (6.778) | 6.822 (6.720) | 6.803 (6.709) | 6.822 | 82.969, 490.548, 0.532 | 96.126, 514.463, 0.547 | 71.849, 450.485, 1.406 | 82.969 |
| `barriers` | 7.057 (6.946) | 6.602 (6.513) | 6.467 (6.386) | 6.602 | | | | |
| `features` | 6.484 (6.395) | 7.286 (7.183) | 7.476 (7.360) | 7.286 | | | | |
| `feedback` | 6.554 (6.468) | 7.740 (7.634) | 16.252 (16.019) | 7.740 | | | | |
| `states` | 6.607 (6.514) | 6.696 (6.609) | 7.176 (7.071) | 6.696 | | | | |
| `cache` | 6.546 (6.441) | 5.546 (5.459) | 5.435 (5.347) | 5.546 | 82.928, 490.344, 0.553 | 63.368, 397.200, 1.352 | 63.038, 403.287, 1.421 | 63.368 |
| `all` | 6.376 (6.262) | 6.000 (5.898) | 16.101 (15.834) | 6.376 | 72.644, 447.122, 0.584 | 62.764, 396.722, 0.568 | 79.552, 485.124, 0.560 | 72.644 |
| `reference` | 4.880 | 4.956 | 4.803 | 4.880 | | | | |

Each of the twelve launches printed the legacy profile above and `PipelineCacheReport { loaded: false, refusal: None, created: 24, reported: 0, hits: 0, stage_hits: 0 }`.

By the medians one pipeline takes 6.812 ms as shipped, 5.546 ms made without the device's pipeline cache, 4.880 ms on the reference, and 6.376 to 7.740 ms under every other knob. Two single readings, 16.252 ms under `feedback` and 16.101 ms under `all`, are in the table as they were read. The fixture takes 74.774 ms as shipped, 63.368 ms without the cache, 82.969 ms under `rendering` and 72.644 ms under `all`, and its 24 native pipeline calls take 396.722 to 514.463 ms summed over their threads. On this profile `rendering` changes nothing: the legacy profile uses render passes already, the knob only selects that path, and its launches printed the profile the launches as shipped printed, so its three launches are three more as shipped. `barriers`, `maintenance5` and `feedback` change nothing there either: the profile has first-generation barriers and no maintenance5, and at that head asked a device below Vulkan 1.3 for no creation feedback.

Of the settings tried, only making pipelines without the device's pipeline cache moved the median (6.812 to 5.546 ms). A launch's wall time was under a fifth of the time inside its native pipeline calls summed over their threads in each of the twelve launches (from 69.620 ms of 452.423 to 96.126 ms of 514.463; 74.774 ms of 469.235 for the median launch as shipped), and at most eight of those calls run at once. These are observations of pipelines made in fresh processes. They do not show what makes a cold launch differ from the reference's.

**Both phones under every setting.** A later sitting of `gpu/vulkan/android-reading launch` read both phones under every knob and under every thread setting of [Where the native call runs](#where-the-native-call-runs), 87 processes a phone, the reference's among them. [launch-adreno-722.txt](launch-adreno-722.txt) and [launch-pixel-5.txt](launch-pixel-5.txt) hold what each sitting printed, whole: every `submit` and `call` row and every summary line. `shipped` in these rows, and in the statements after the tables, is the executor as it then shipped, with a thread made for each pipeline of a batch but its first and no thread warmed, which the probe now calls `made`. As above, the probe makes the same `p0` and the same three fixture variants in every process and bakes none afresh for a launch, so these are readings of pipelines made in fresh processes and not of cold launches. In the first two tables of a phone a cell is the elapsed time in ms and, in brackets, the time inside the native pipeline calls summed over their threads. A setting's three processes are the three fixture variants for `launch` and three rounds for `p0`, and `shipped` was read twice, beside the knobs and beside the thread settings. The third table is over every launch under a setting: the median ms of each kind of call and, in brackets, how many there were (a thread's first call on the asking thread, its first on a compile thread, and its later calls), then the calls by the capacity of the processor each began on, of 1024, and the most calls in flight as one began, with the calls that began so. `cargo test --manifest-path gpu/vulkan/Cargo.toml --test admission the_launch_tables` holds every table to its file cell for cell, and to the files each number of the three statements after them.

The A069P (Adreno 722):

| `launch` under | 1 | 2 | 3 | Median |
| --- | --- | --- | --- | --- |
| `shipped` | 88.475 (552.114) | 91.852 (524.757) | 96.586 (517.949) | 91.852 |
| `shipped`, beside the thread settings | 97.481 (603.420) | 106.688 (600.254) | 126.356 (784.177) | 106.688 |
| `cache` | 95.198 (507.519) | 80.299 (452.424) | 86.195 (530.967) | 86.195 |
| `rendering` | 108.318 (622.172) | 97.654 (582.708) | 92.646 (595.139) | 97.654 |
| `all` | 97.255 (592.960) | 83.458 (531.602) | 103.099 (622.254) | 97.255 |
| `inline` | 83.089 (82.765) | 85.074 (84.679) | 101.694 (101.270) | 85.074 |
| `1` | 522.331 (494.508) | 503.066 (475.047) | 580.268 (549.071) | 522.331 |
| `2` | 246.559 (449.134) | 281.102 (493.373) | 281.968 (511.114) | 281.102 |
| `4` | 168.877 (577.819) | 195.128 (666.318) | 192.915 (645.827) | 192.915 |
| `8` | 84.031 (503.104) | 146.408 (971.053) | 157.754 (1051.982) | 146.408 |
| `1,kept` | 96.226 (94.915) | 164.148 (162.778) | 162.373 (161.088) | 162.373 |
| `2,kept` | 86.982 (152.159) | 126.754 (251.252) | 129.401 (255.967) | 126.754 |
| `4,kept` | 64.118 (239.774) | 115.367 (418.753) | 100.904 (368.160) | 100.904 |
| `8,kept` | 76.085 (540.521) | 100.339 (738.996) | 121.481 (908.804) | 100.339 |
| `reference` | 70.987 | 72.980 | 71.858 | 71.858 |

| `p0` under | 1 | 2 | 3 | Median |
| --- | --- | --- | --- | --- |
| `shipped` | 18.103 (18.028) | 13.796 (13.736) | 21.067 (21.001) | 18.103 |
| `shipped`, beside the thread settings | 16.477 (16.414) | 13.940 (13.882) | 14.423 (14.367) | 14.423 |
| `engine` | 15.927 (15.867) | 15.615 (15.552) | 14.475 (14.422) | 15.615 |
| `maintenance5` | 12.776 (12.720) | 15.824 (15.767) | 12.769 (12.717) | 12.776 |
| `rendering` | 12.657 (12.570) | 12.448 (12.388) | 14.109 (14.038) | 12.657 |
| `barriers` | 12.136 (12.075) | 17.115 (17.048) | 12.421 (12.374) | 12.421 |
| `features` | 12.836 (12.779) | 16.849 (16.770) | 13.618 (13.563) | 13.618 |
| `feedback` | 11.259 (11.211) | 15.413 (15.363) | 17.186 (17.121) | 15.413 |
| `states` | 14.401 (14.270) | 15.405 (15.346) | 15.354 (15.293) | 15.354 |
| `cache` | 14.942 (14.871) | 19.420 (19.353) | 13.115 (13.060) | 14.942 |
| `all` | 16.163 (16.082) | 15.868 (15.792) | 19.708 (19.644) | 16.163 |
| `reference` | 7.040 | 6.557 | 5.494 | 6.557 |
| `inline` | 11.026 (10.976) | 17.447 (17.383) | 14.332 (14.278) | 14.332 |
| `1` | 27.750 (26.770) | 26.839 (25.731) | 31.138 (29.970) | 27.750 |

| `launch` under | Calls | First on the asking thread | First on a compile thread | Later on its thread | By capacity | Most in flight |
| --- | --- | --- | --- | --- | --- | --- |
| `shipped` | 144 | 27.298 (6) | 20.8755 (126) | 13.378 (12) | 429: 103, 854: 28, 1024: 13 | 8 (17) |
| `cache` | 72 | 19.659 (3) | 21.274 (63) | 6.4085 (6) | 429: 59, 854: 7, 1024: 6 | 8 (8) |
| `rendering` | 72 | 40.648 (3) | 17.081 (63) | 13.7905 (6) | 429: 49, 854: 15, 1024: 8 | 8 (9) |
| `all` | 72 | 37.689 (3) | 15.833 (63) | 16.2035 (6) | 429: 52, 854: 9, 1024: 11 | 8 (9) |
| `inline` | 72 | 13.235 (3) |  | 3.083 (69) | 854: 16, 1024: 56 | 1 (72) |
| `1` | 72 |  | 21.344 (72) |  | 429: 61, 854: 8, 1024: 3 | 1 (72) |
| `2` | 72 |  | 19.1265 (72) |  | 429: 57, 854: 11, 1024: 4 | 2 (36) |
| `4` | 72 |  | 21.5485 (72) |  | 429: 47, 854: 24, 1024: 1 | 4 (18) |
| `8` | 72 |  | 26.539 (72) |  | 429: 57, 854: 12, 1024: 3 | 8 (8) |
| `1,kept` | 72 |  | 55.844 (3) | 3.662 (69) | 429: 7, 854: 27, 1024: 38 | 1 (72) |
| `2,kept` | 72 |  | 57.3015 (6) | 5.0315 (66) | 429: 15, 854: 41, 1024: 16 | 2 (46) |
| `4,kept` | 72 |  | 38.2795 (12) | 5.950 (60) | 429: 22, 854: 45, 1024: 5 | 4 (47) |
| `8,kept` | 72 |  | 68.170 (24) | 10.172 (48) | 429: 31, 854: 38, 1024: 3 | 8 (43) |

The Pixel 5 (Adreno 620):

| `launch` under | 1 | 2 | 3 | Median |
| --- | --- | --- | --- | --- |
| `shipped` | 74.746 (469.248) | 84.558 (522.176) | 78.561 (491.142) | 78.561 |
| `shipped`, beside the thread settings | 81.562 (485.365) | 67.839 (418.077) | 71.160 (438.597) | 71.160 |
| `cache` | 71.891 (448.418) | 77.657 (453.751) | 74.160 (440.675) | 74.160 |
| `rendering` | 72.697 (438.828) | 70.008 (461.736) | 79.860 (491.764) | 72.697 |
| `all` | 73.323 (426.940) | 68.868 (427.876) | 77.878 (445.834) | 73.323 |
| `inline` | 97.504 (96.963) | 98.443 (97.947) | 268.098 (266.600) | 98.443 |
| `1` | 179.839 (153.556) | 167.557 (147.270) | 188.273 (165.229) | 179.839 |
| `2` | 152.947 (224.270) | 104.242 (181.225) | 146.066 (219.363) | 146.066 |
| `4` | 105.688 (313.075) | 96.859 (298.617) | 105.875 (300.094) | 105.688 |
| `8` | 83.917 (504.243) | 74.375 (470.284) | 87.987 (514.100) | 83.917 |
| `1,kept` | 150.882 (149.635) | 95.766 (94.414) | 152.205 (150.950) | 150.882 |
| `2,kept` | 103.307 (162.636) | 138.663 (195.670) | 82.881 (140.720) | 103.307 |
| `4,kept` | 90.509 (279.872) | 86.583 (283.989) | 116.352 (457.964) | 90.509 |
| `8,kept` | 63.232 (444.570) | 63.272 (413.247) | 79.073 (470.232) | 63.272 |
| `reference` | 83.052 | 85.029 | 145.504 | 85.029 |

| `p0` under | 1 | 2 | 3 | Median |
| --- | --- | --- | --- | --- |
| `shipped` | 6.752 (6.663) | 6.141 (6.063) | 6.681 (6.574) | 6.681 |
| `shipped`, beside the thread settings | 6.706 (6.612) | 6.519 (6.434) | 6.697 (6.593) | 6.697 |
| `engine` | 6.391 (6.299) | 6.506 (6.407) | 6.387 (6.300) | 6.391 |
| `maintenance5` | 6.727 (6.624) | 16.837 (16.590) | 7.032 (6.927) | 7.032 |
| `rendering` | 6.619 (6.526) | 7.649 (7.532) | 6.387 (6.304) | 6.619 |
| `barriers` | 7.076 (6.972) | 6.388 (6.299) | 6.409 (6.319) | 6.409 |
| `features` | 6.843 (6.740) | 8.313 (8.182) | 6.423 (6.335) | 6.843 |
| `feedback` | 8.034 (7.919) | 6.805 (6.710) | 7.464 (7.349) | 7.464 |
| `states` | 7.381 (7.270) | 6.483 (6.392) | 6.200 (6.117) | 6.483 |
| `cache` | 5.429 (5.342) | 5.684 (5.554) | 5.913 (5.821) | 5.684 |
| `all` | 5.569 (5.492) | 5.600 (5.509) | 5.375 (5.287) | 5.569 |
| `reference` | 4.957 | 4.812 | 4.916 | 4.916 |
| `inline` | 16.615 (16.385) | 6.951 (6.842) | 6.284 (6.199) | 6.951 |
| `1` | 10.023 (8.846) | 9.115 (8.104) | 7.747 (6.789) | 9.115 |

| `launch` under | Calls | First on the asking thread | First on a compile thread | Later on its thread | By capacity | Most in flight |
| --- | --- | --- | --- | --- | --- | --- |
| `shipped` | 144 | 14.3145 (6) | 21.490 (126) | 10.927 (12) | 452: 94, 942: 23, 1024: 27 | 8 (18) |
| `cache` | 72 | 11.718 (3) | 20.996 (63) | 9.5075 (6) | 452: 35, 942: 16, 1024: 21 | 8 (9) |
| `rendering` | 72 | 14.072 (3) | 21.215 (63) | 12.7185 (6) | 452: 44, 942: 13, 1024: 15 | 8 (9) |
| `all` | 72 | 10.780 (3) | 19.800 (63) | 13.283 (6) | 452: 44, 942: 14, 1024: 14 | 8 (9) |
| `inline` | 72 | 5.740 (3) |  | 4.007 (69) | 452: 24, 942: 48 | 1 (72) |
| `1` | 72 |  | 5.273 (72) |  | 452: 7, 1024: 65 | 1 (72) |
| `2` | 72 |  | 6.965 (72) |  | 452: 17, 942: 22, 1024: 33 | 2 (36) |
| `4` | 72 |  | 14.3835 (72) |  | 452: 36, 942: 18, 1024: 18 | 4 (18) |
| `8` | 72 |  | 21.0985 (72) |  | 452: 44, 942: 12, 1024: 16 | 8 (9) |
| `1,kept` | 72 |  | 17.761 (3) | 3.984 (69) | 452: 14, 942: 34, 1024: 24 | 1 (72) |
| `2,kept` | 72 |  | 11.960 (6) | 4.854 (66) | 452: 22, 942: 14, 1024: 36 | 2 (51) |
| `4,kept` | 72 |  | 19.912 (12) | 13.720 (60) | 452: 53, 942: 7, 1024: 12 | 4 (28) |
| `8,kept` | 72 |  | 23.2205 (24) | 17.546 (48) | 452: 52, 942: 7, 1024: 13 | 8 (21) |

On the Adreno 722 the launch takes 71.858 ms on the reference by the median of three and 97.0335 ms as shipped by the median of its six launches: 85.074 ms with every call on the asking thread (`inline`), 100.904 ms on four kept threads, 100.339 ms on eight kept, and 146.408 ms on eight threads each made for its call. A native call there takes 3.083 ms on a thread that has made a pipeline (the 69 later calls under `inline`) and 13.235 ms the first time on the asking thread. The first time on a thread made for it as shipped it takes 20.8755 ms, and 103 of the 144 shipped calls began on the smallest processors, capacity 429 of 1024. The first time on a kept thread it takes 38.2795 ms under `4,kept` and 68.170 ms under `8,kept` (55.844 and 57.3015 under `1,kept` and `2,kept`). One pipeline alone, which the asking thread makes, on the largest processor in five rounds of six, takes 15.450 ms as shipped by the median of six, against 5.494 to 7.040 ms on the reference (median 6.557).

On the Pixel 5 the launch takes 85.029 ms on the reference and 76.6535 ms as shipped: 98.443 ms under `inline`, 63.272 ms on eight kept threads and 83.917 ms on eight made. A thread's first call costs little there, 5.740 ms against 4.007 ms for a later one under `inline`, and the calls in flight decide: a call takes 4.007 ms alone, 6.965 ms with two in flight (`2`), 14.3835 ms with four (`4`), and 17.546 to 21.0985 ms with eight (the later calls under `8,kept`, and every call under `8`).

So no one placement is shortest on both phones. `inline` is the shortest launch read on the Adreno 722 and longer than the shipped one on the Pixel 5, and eight kept threads are the shortest read on the Pixel 5 and no shorter than the shipped launch on the Adreno 722. On the Adreno 722 what is left of one pipeline's distance from the reference is the first call on the asking thread: a later call there takes 3.083 ms, less than the reference's whole first pipeline, and the first takes 13.235 ms in the launch and 12.421 to 16.163 ms for `p0` by the median under each knob. [What a first call pays for](#what-a-first-call-pays-for) holds the settings that ask why.

**Four sittings of each phone.** Three later sittings of `gpu/vulkan/android-reading launch` read each phone again, in the 87 processes above and the 33 of [What a first call pays for](#what-a-first-call-pays-for): [launch-adreno-722-2.txt](launch-adreno-722-2.txt), [-3](launch-adreno-722-3.txt) and [-4](launch-adreno-722-4.txt), and [launch-pixel-5-2.txt](launch-pixel-5-2.txt), [-3](launch-pixel-5-3.txt) and [-4](launch-pixel-5-4.txt), each whole as the first sitting's file is. All four sittings were read before the device kept its threads: `shipped` in their rows is a thread made for each pipeline of a batch but its first, on a device that warmed nothing, which the probe now calls `made`, and `warm` is a word of the probe. The tables below are over every process of the four sittings under a setting: how many read it (three a sitting, six for `shipped`, and three sittings for the words of the last 33 processes), the median, the least and the most elapsed ms, the median over the reference's, and each sitting's median. Every process made the same `p0` or one of the same three fixtures, so these are readings of pipelines made in fresh processes and not of cold launches (LLP 1187 §3). The same test holds each table to the files cell for cell, and to them each number stated after.

The A069P (Adreno 722):

| `launch` under | Read | Median | Least | Most | Of the reference | Sitting 1 | 2 | 3 | 4 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `shipped` | 24 | 98.4205 | 79.734 | 150.089 | 1.37 | 97.0335 | 101.3675 | 104.1425 | 92.6095 |
| `cache` | 12 | 98.948 | 77.211 | 145.614 | 1.38 | 86.195 | 98.163 | 142.248 | 99.175 |
| `rendering` | 12 | 99.7015 | 80.614 | 162.811 | 1.39 | 97.654 | 88.914 | 159.418 | 96.718 |
| `all` | 12 | 100.2485 | 82.912 | 150.026 | 1.40 | 97.255 | 83.299 | 143.158 | 106.527 |
| `inline` | 12 | 90.203 | 81.676 | 104.938 | 1.26 | 85.074 | 92.522 | 102.778 | 87.884 |
| `1` | 12 | 513.6665 | 403.818 | 640.996 | 7.17 | 522.331 | 522.776 | 471.938 | 483.182 |
| `2` | 12 | 273.5545 | 101.168 | 302.581 | 3.82 | 281.102 | 271.596 | 253.404 | 275.513 |
| `4` | 12 | 158.071 | 99.986 | 196.697 | 2.21 | 192.915 | 149.055 | 159.492 | 156.650 |
| `8` | 12 | 101.4865 | 83.451 | 157.754 | 1.42 | 146.408 | 101.234 | 87.272 | 103.965 |
| `1,kept` | 12 | 106.8405 | 94.175 | 247.074 | 1.49 | 162.373 | 97.324 | 137.095 | 113.742 |
| `2,kept` | 12 | 87.6345 | 74.214 | 157.877 | 1.22 | 126.754 | 85.670 | 88.187 | 141.887 |
| `4,kept` | 12 | 70.881 | 64.118 | 142.084 | 0.99 | 100.904 | 70.168 | 71.594 | 65.408 |
| `8,kept` | 12 | 78.963 | 56.363 | 130.658 | 1.10 | 100.339 | 67.333 | 60.870 | 84.080 |
| `reference` | 12 | 71.6855 | 69.555 | 75.770 | 1.00 | 71.858 | 71.513 | 71.870 | 69.584 |
| `modules inline` | 9 | 102.600 | 84.601 | 105.016 | 1.43 | - | 102.600 | 102.484 | 103.409 |
| `layout inline` | 9 | 103.910 | 80.514 | 118.491 | 1.45 | - | 103.190 | 113.052 | 85.285 |
| `inline,warm` | 9 | 92.193 | 73.717 | 98.614 | 1.29 | - | 93.436 | 94.653 | 76.342 |
| `8,kept,warm` | 9 | 60.002 | 38.924 | 73.790 | 0.84 | - | 66.790 | 68.539 | 40.937 |
| `4,kept,warm` | 9 | 81.560 | 40.026 | 100.117 | 1.14 | - | 82.818 | 72.218 | 40.701 |

| `p0` under | Read | Median | Least | Most | Of the reference | Sitting 1 | 2 | 3 | 4 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `shipped` | 24 | 15.0915 | 11.150 | 21.067 | 2.84 | 15.450 | 14.249 | 15.1105 | 13.8995 |
| `engine` | 12 | 15.1335 | 12.646 | 16.745 | 2.85 | 15.615 | 13.118 | 16.487 | 14.758 |
| `maintenance5` | 12 | 15.476 | 12.330 | 19.130 | 2.91 | 12.776 | 15.128 | 17.689 | 15.925 |
| `rendering` | 12 | 14.283 | 12.448 | 17.650 | 2.69 | 12.657 | 12.720 | 17.394 | 15.021 |
| `barriers` | 12 | 12.495 | 11.196 | 17.943 | 2.35 | 12.421 | 12.391 | 17.742 | 11.591 |
| `features` | 12 | 14.8675 | 12.047 | 19.793 | 2.80 | 13.618 | 15.323 | 16.253 | 14.072 |
| `feedback` | 12 | 15.6635 | 11.259 | 20.444 | 2.95 | 15.413 | 15.914 | 13.439 | 16.640 |
| `states` | 12 | 15.2405 | 11.691 | 18.149 | 2.87 | 15.354 | 16.581 | 15.127 | 12.272 |
| `cache` | 12 | 14.7265 | 11.572 | 19.420 | 2.77 | 14.942 | 11.622 | 14.265 | 15.710 |
| `all` | 12 | 14.5295 | 10.547 | 19.708 | 2.73 | 16.163 | 11.774 | 14.132 | 14.927 |
| `reference` | 12 | 5.3135 | 5.111 | 7.040 | 1.00 | 6.557 | 5.231 | 5.312 | 5.285 |
| `inline` | 12 | 13.471 | 11.026 | 18.111 | 2.54 | 14.332 | 14.727 | 12.473 | 12.677 |
| `1` | 12 | 62.7675 | 26.839 | 76.726 | 11.81 | 27.750 | 73.397 | 63.778 | 69.788 |
| `modules` | 9 | 15.210 | 12.195 | 19.377 | 2.86 | - | 15.646 | 13.844 | 12.492 |
| `layout` | 9 | 16.191 | 12.030 | 18.844 | 3.05 | - | 16.932 | 16.404 | 16.001 |
| `warm` | 9 | 6.675 | 5.486 | 7.634 | 1.26 | - | 6.675 | 6.380 | 7.374 |
| `modules,layout warm` | 9 | 7.340 | 6.071 | 9.555 | 1.38 | - | 6.535 | 6.448 | 7.563 |
| `reference first` | 9 | 5.216 | 5.096 | 5.294 | 0.98 | - | 5.216 | 5.214 | 5.265 |
| `shipped first` | 9 | 13.162 | 11.124 | 18.943 | 2.48 | - | 16.151 | 15.361 | 12.196 |

The Pixel 5:

| `launch` under | Read | Median | Least | Most | Of the reference | Sitting 1 | 2 | 3 | 4 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `shipped` | 24 | 79.592 | 67.839 | 93.648 | 0.94 | 76.6535 | 81.963 | 78.7685 | 78.118 |
| `cache` | 12 | 72.609 | 61.231 | 81.980 | 0.85 | 74.160 | 72.337 | 72.881 | 69.754 |
| `rendering` | 12 | 78.2075 | 70.008 | 92.229 | 0.92 | 72.697 | 84.066 | 76.555 | 84.882 |
| `all` | 12 | 70.8255 | 63.202 | 85.487 | 0.83 | 73.323 | 71.173 | 74.684 | 68.313 |
| `inline` | 12 | 100.127 | 97.504 | 268.098 | 1.18 | 98.443 | 100.809 | 100.062 | 138.785 |
| `1` | 12 | 175.055 | 161.332 | 188.273 | 2.06 | 179.839 | 174.369 | 177.829 | 166.057 |
| `2` | 12 | 140.823 | 104.242 | 154.365 | 1.66 | 146.066 | 125.092 | 150.762 | 140.631 |
| `4` | 12 | 106.272 | 96.859 | 113.288 | 1.25 | 105.688 | 101.675 | 107.773 | 108.399 |
| `8` | 12 | 84.6995 | 65.457 | 95.006 | 1.00 | 83.917 | 82.612 | 78.980 | 89.249 |
| `1,kept` | 12 | 150.9705 | 95.766 | 156.062 | 1.78 | 150.882 | 151.315 | 97.963 | 151.059 |
| `2,kept` | 12 | 105.797 | 75.749 | 140.006 | 1.25 | 103.307 | 86.794 | 138.056 | 102.196 |
| `4,kept` | 12 | 97.9975 | 86.583 | 116.352 | 1.15 | 90.509 | 101.904 | 98.918 | 97.077 |
| `8,kept` | 12 | 70.3665 | 63.232 | 81.870 | 0.83 | 63.272 | 69.204 | 76.728 | 69.289 |
| `reference` | 12 | 84.9375 | 78.461 | 145.504 | 1.00 | 85.029 | 84.406 | 85.194 | 86.096 |
| `modules inline` | 9 | 99.460 | 91.360 | 270.781 | 1.17 | - | 149.000 | 99.037 | 99.460 |
| `layout inline` | 9 | 101.121 | 93.390 | 216.007 | 1.19 | - | 105.918 | 101.121 | 99.817 |
| `inline,warm` | 9 | 97.283 | 89.945 | 178.097 | 1.15 | - | 97.283 | 97.343 | 90.062 |
| `8,kept,warm` | 9 | 64.803 | 52.750 | 81.555 | 0.76 | - | 71.125 | 63.198 | 64.803 |
| `4,kept,warm` | 9 | 91.737 | 78.699 | 97.607 | 1.08 | - | 92.497 | 90.258 | 91.737 |

| `p0` under | Read | Median | Least | Most | Of the reference | Sitting 1 | 2 | 3 | 4 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `shipped` | 24 | 6.7015 | 6.081 | 7.605 | 1.39 | 6.689 | 7.005 | 6.7405 | 6.6625 |
| `engine` | 12 | 6.592 | 6.348 | 7.226 | 1.37 | 6.391 | 6.941 | 6.626 | 6.596 |
| `maintenance5` | 12 | 6.7485 | 6.428 | 20.396 | 1.40 | 7.032 | 6.703 | 6.643 | 6.880 |
| `rendering` | 12 | 6.784 | 5.999 | 16.240 | 1.41 | 6.619 | 6.526 | 7.252 | 6.949 |
| `barriers` | 12 | 6.665 | 6.381 | 7.359 | 1.38 | 6.409 | 6.928 | 6.690 | 6.453 |
| `features` | 12 | 7.036 | 6.341 | 8.313 | 1.46 | 6.843 | 7.393 | 6.651 | 6.596 |
| `feedback` | 12 | 6.633 | 6.238 | 18.599 | 1.38 | 7.464 | 6.403 | 6.930 | 6.450 |
| `states` | 12 | 6.6625 | 6.200 | 7.381 | 1.38 | 6.483 | 6.739 | 6.574 | 6.897 |
| `cache` | 12 | 5.7965 | 5.381 | 15.364 | 1.20 | 5.684 | 5.889 | 5.646 | 5.935 |
| `all` | 12 | 5.663 | 5.178 | 6.587 | 1.17 | 5.569 | 5.810 | 5.750 | 5.652 |
| `reference` | 12 | 4.820 | 4.635 | 4.960 | 1.00 | 4.916 | 4.728 | 4.828 | 4.696 |
| `inline` | 12 | 6.6355 | 6.284 | 16.615 | 1.38 | 6.951 | 6.500 | 6.628 | 6.643 |
| `1` | 12 | 8.6925 | 7.257 | 10.023 | 1.80 | 9.115 | 7.433 | 8.838 | 8.547 |
| `modules` | 9 | 6.699 | 6.367 | 18.582 | 1.39 | - | 6.662 | 7.028 | 6.699 |
| `layout` | 9 | 6.731 | 6.350 | 7.352 | 1.40 | - | 6.688 | 6.731 | 7.091 |
| `warm` | 9 | 5.482 | 5.237 | 15.095 | 1.14 | - | 5.998 | 5.362 | 5.482 |
| `modules,layout warm` | 9 | 5.629 | 5.386 | 5.788 | 1.17 | - | 5.656 | 5.555 | 5.629 |
| `reference first` | 9 | 4.593 | 4.396 | 4.719 | 0.95 | - | 4.420 | 4.593 | 4.674 |
| `shipped first` | 9 | 6.451 | 6.139 | 7.343 | 1.34 | - | 6.451 | 6.618 | 6.261 |

On the Adreno 722 the launch takes 71.6855 ms on the reference and 98.4205 ms with a thread made for each pipeline (1.37 of the reference): 90.203 ms with every call on the asking thread (1.26), 70.881 ms on four kept threads (0.99), 78.963 ms on eight kept (1.10), and 60.002 ms on eight kept threads that each warmed before the frame's pipelines, their warming outside the time (0.84, nine launches). Warming the asking thread alone does not shorten the launch, 92.193 ms under `inline,warm`, and it is what one pipeline alone needs: 15.0915 ms unwarmed, 6.675 ms on a warmed asking thread and 5.3135 ms on the reference. The sittings differ by more than some settings do: eight kept threads read 100.339, 67.333, 60.870 and 84.080 ms by sitting, and the third sitting read each knob at 142 to 160 ms where the others read 83 to 107.

On the Pixel 5 the launch takes 84.9375 ms on the reference and 79.592 ms with a thread made for each pipeline (0.94): 100.127 ms on the asking thread (1.18) and 97.283 ms there warmed, 97.9975 ms on four kept threads (1.15), 70.3665 ms on eight kept (0.83) and 64.803 ms on eight kept and warmed (0.76). One pipeline alone takes 6.7015 ms unwarmed, 5.482 ms warmed and 4.820 ms on the reference.

So the executor keeps its threads and warms each ([Launch](#launch)). Kept threads are what the Pixel 5's launch needs, and a warmed thread what the Adreno 722's needs, where a thread made for each pipeline pays a first call 21 times a launch. The reference's device creation makes two compute pipelines of its own, for its validation of indirect calls, so the thread that makes its first pipeline is warm before any clock above starts. Every reading above times a submission on a device already made, which leaves that out on the reference as it leaves out this executor's warming. Nothing above is a reading of the executor as it ships: the fifth sitting, below, is.

**Read from the device's creation.** The probe reads each launch and each pipeline over two spans in its one process. The `submit` row is the submission that makes the pipelines, on a device already made: the span of every table above, and the one the two phones' admission records hold. The `whole` row is the same first frame from just before its device is created to its commit, the span the cold launch's bar is read on, with the device creation's own time beside it and nothing between taken out: the device's creation, which makes the warming pipeline on this executor and two compute pipelines on the reference, the shaders' registration, and a setting's own warming. On this executor the threads made at registration warm beside the submission, and both spans include what that costs the asking thread. [launch-software.txt](launch-software.txt) holds what the probes of `android-reading launch` print on the Linux software driver in the release build, four rounds of each setting, the launch over the three fixtures. A cell is the median ms and, in brackets, the least and the most; the same test holds both tables to the file:

| `launch` under | Read | The submission | From the device's creation | The device's creation |
| --- | --- | --- | --- | --- |
| `shipped` | 12 | 6.5105 (5.797 to 7.262) | 114.462 (91.410 to 163.528) | 106.126 |
| `made` | 12 | 7.647 (6.903 to 8.960) | 110.1825 (92.679 to 137.584) | 102.2635 |
| `inline,warm` | 12 | 12.303 (10.524 to 13.956) | 109.196 (78.139 to 139.748) | 94.6265 |
| `8,kept,warm` | 12 | 5.4055 (5.096 to 8.333) | 109.1565 (87.260 to 131.232) | 99.9855 |
| `reference` | 12 | 16.510 (15.593 to 21.671) | 128.306 (108.717 to 144.048) | 109.1285 |

| `p0` under | Read | The submission | From the device's creation | The device's creation |
| --- | --- | --- | --- | --- |
| `shipped` | 4 | 0.391 (0.297 to 0.452) | 97.550 (93.888 to 113.018) | 96.0115 |
| `made` | 4 | 0.5705 (0.551 to 0.669) | 89.7775 (77.345 to 103.680) | 88.963 |
| `reference` | 4 | 1.066 (0.773 to 1.486) | 107.225 (92.187 to 120.477) | 105.0135 |

On the software driver the submission reads 6.5105 ms as shipped and 16.510 ms on the reference, and from the device's creation 114.462 and 128.306 ms, of which the device's creation is 106.126 and 109.1285 ms. There the device is most of the span and its creation varies by more than a launch's pipelines take. The host was busy with other work while these rows were read, so they are compared with each other and with no other sitting. That driver compiles a pipeline's code at its first draw, and a thread's first call is dearer there by a fraction of a millisecond: one pipeline's native call reads 0.5105 ms (0.494 to 0.608) as the asking thread's first under `made` and 0.3295 ms (0.250 to 0.369) behind the warming call as shipped, four calls each, and in the launch, where calls run side by side, a call reads 1.4325 ms as a made thread's first and 1.2855 ms on a kept thread that has warmed. A phone's first call costs tens of milliseconds, so this says that both spans are read on both executors, not what a phone pays.

**The executor as it ships, on both phones.** A fifth sitting of `gpu/vulkan/android-reading launch` read each phone at head `f3e52ed29` on 2026-12-01, in the mode's 24 processes, each with both spans: [launch-adreno-722-5.txt](launch-adreno-722-5.txt) and [launch-pixel-5-5.txt](launch-pixel-5-5.txt), each whole as the other sittings' files are. `shipped` in these rows is the executor as it ships, its asking thread warmed as the device opened and, for the launch, its seven threads made at registration, and `made` is what the four sittings above called `shipped`. Every process made the same `p0` or one of the same three fixtures, so these too are readings of pipelines made in fresh processes and not of cold launches (LLP 1187 §3). A row is three processes, the three fixtures for `launch` and three rounds for `p0`, and a cell is their median ms and, in brackets, the least and the most. Under `8,kept,warm` the submission leaves out making and warming its threads, which the span from the device's creation includes; as shipped nothing is taken out of either. The same test holds each table to its file, and to the files each number stated after.

The A069P (Adreno 722):

| `launch` under | Read | The submission | From the device's creation | The device's creation |
| --- | --- | --- | --- | --- |
| `shipped` | 3 | 76.390 (73.870 to 83.082) | 190.263 (185.935 to 200.530) | 114.883 |
| `made` | 3 | 121.028 (109.653 to 122.610) | 205.104 (198.046 to 210.134) | 87.640 |
| `inline,warm` | 3 | 83.061 (78.805 to 86.231) | 184.789 (176.627 to 200.482) | 88.374 |
| `8,kept,warm` | 3 | 49.833 (38.797 to 64.569) | 180.033 (179.013 to 200.496) | 91.088 |
| `reference` | 3 | 70.310 (68.645 to 71.760) | 231.970 (228.492 to 236.359) | 160.209 |

| `p0` under | Read | The submission | From the device's creation | The device's creation |
| --- | --- | --- | --- | --- |
| `shipped` | 3 | 9.272 (7.104 to 9.336) | 84.698 (72.556 to 91.581) | 75.179 |
| `made` | 3 | 18.749 (18.609 to 21.386) | 78.588 (75.061 to 88.657) | 59.554 |
| `reference` | 3 | 5.184 (5.092 to 5.594) | 147.716 (132.932 to 155.765) | 142.547 |

The Pixel 5 (Adreno 620):

| `launch` under | Read | The submission | From the device's creation | The device's creation |
| --- | --- | --- | --- | --- |
| `shipped` | 3 | 77.184 (76.594 to 81.383) | 148.216 (147.722 to 150.785) | 68.877 |
| `made` | 3 | 82.646 (78.901 to 83.389) | 140.270 (113.935 to 153.767) | 59.919 |
| `inline,warm` | 3 | 96.397 (94.576 to 99.048) | 166.675 (166.497 to 170.060) | 65.690 |
| `8,kept,warm` | 3 | 59.871 (59.126 to 77.437) | 149.920 (128.849 to 153.580) | 61.632 |
| `reference` | 3 | 87.880 (84.752 to 182.879) | 181.793 (170.469 to 311.989) | 93.911 |

| `p0` under | Read | The submission | From the device's creation | The device's creation |
| --- | --- | --- | --- | --- |
| `shipped` | 3 | 5.547 (5.342 to 6.237) | 72.700 (36.563 to 73.870) | 65.519 |
| `made` | 3 | 6.448 (5.727 to 7.461) | 66.547 (31.113 to 68.086) | 59.612 |
| `reference` | 3 | 4.757 (4.666 to 4.906) | 90.713 (56.954 to 107.677) | 85.938 |

As it ships against the reference, the 24-pipeline launch reads, by the median ms of its three launches:

| Phone | The submission, as shipped | On the reference | From the device's creation, as shipped | On the reference | The device's creation, as shipped | On the reference |
| --- | --- | --- | --- | --- | --- | --- |
| A069P, Adreno 722 | 76.390 | 70.310 | 190.263 | 231.970 | 114.883 | 160.209 |
| Pixel 5, Adreno 620 | 77.184 | 87.880 | 148.216 | 181.793 | 68.877 | 93.911 |

On the Adreno 722 the submission as shipped reads 73.870 to 83.082 ms in its three launches and the reference's 68.645 to 71.760 ms, and from the device's creation the same frames read 185.935 to 200.530 ms as shipped and 228.492 to 236.359 ms on the reference. On the Pixel 5 the submission reads 76.594 to 81.383 ms as shipped and 84.752 to 182.879 ms on the reference, and from the device's creation 147.722 to 150.785 ms and 170.469 to 311.989 ms. The reference's third launch on the Pixel 5 read 182.879 ms and is in the rows as it was read. Under `made` the submission reads 121.028 ms on the Adreno 722 and 82.646 ms on the Pixel 5, and from the device's creation 205.104 and 140.270 ms, of which the device's creation is 87.640 and 59.919 ms. One pipeline alone reads 9.272 ms as shipped and 5.184 ms on the reference on the Adreno 722 (84.698 and 147.716 ms from the device's creation, of which the device's creation is 75.179 and 142.547 ms), and 5.547 and 4.757 ms on the Pixel 5 (72.700 and 90.713 ms, of which 65.519 and 85.938 ms).

**The cold launch's bar is read from the device's creation.** LLP 1187 §3 holds the bar on the whole: its clock starts just before the device is created and stops at the commit after all 24 `PipelineReady` replies, for this executor and for the reference alike, each alone in a fresh process. Either executor makes pipelines as it creates its device, the reference its two compute pipelines and this executor its warming pipeline, so work can cross the submission's edge in either direction, and the rows above show it crossing. Between `made`, which warms nothing, and the executor as it ships, the Adreno 722's submission reads 121.028 and 76.390 ms by the median, 44.638 ms less, its device's creation 87.640 and 114.883 ms, 27.243 ms more, and the whole 205.104 and 190.263 ms, 14.841 ms less. A bar on the submission would count the 44.638 ms; the whole counts either placement. The reading against that clock is kept: the reference's device creation is slower for reasons that are not pipelines, 158.182 to 167.713 ms in its three launches on the Adreno 722 against 107.443 to 115.100 ms as shipped, so the bar has slack that a regression in pipeline creation could hide in. The submission is therefore still read on the same processes and recorded beside the whole, held to no bar, and a later change may hold it to its own last record. The warm launch's bar stays on the submission. The rows above are not the bar's reading: their fixtures are reused, and no cold launch, on a variant baked afresh, has been read from its device's creation. `android-reading bars` reads it.

**The Pixel 5's wait.** On the Pixel 5 the 2,000-draw frame is off the processor 327 to 333 µs of every frame, with an elapsed time of 1,403 to 1,406 µs whose minimum is 1,400.2, where the A069P shows 32 to 37 µs and the reference 7.6 to 8.7 µs on both. Neither completion path waits for a frame: `poll` asks the oldest submission's fence or the timeline's counter with no timeout. The one wait is the rule of §9, in `submit`, on both paths: a fourth frame waits for the oldest of three in flight, by its fence on the legacy path and by the timeline on the core path. On the Pixel 5 the GPU takes 1,405 µs for the frame and recording it takes 1,076 µs, so three frames are always in flight and every submission waits the difference. On the A069P the GPU keeps ahead of the recording (601 µs elapsed against 571 µs of CPU). The reference does not wait because it queues without bound inside a block of 100 submissions (its `poll` never waits and its `submit` only queues): if its frame costs the GPU the same 1,405 µs, at 1,187 µs of CPU it ends a block about 22 ms behind the GPU, and the block's drain, which is outside the timed interval, takes that up. The wait is the back-pressure §9 asks for, the same on both completion paths, and is not repaired. A phone pass confirms it on the Pixel 5 by two readings: the drain after each of the reference's blocks (it should take about 100 times the difference between the GPU's frame time and the reference's CPU time, some 22 ms), and this executor's elapsed time with half the draws (it should follow the GPU's time down, with the time off the processor still the difference).

**Where the 2,000-draw frame's time goes.** `corpus::probe::frame::probe_frame_phases` reads it, in the release test executable, over the blocks of the frame rows (200 frames discarded, then 24 rounds of drained 100-frame blocks): each round is this executor with its record off (`unsplit`), with it on (`split`) and the reference. On, a device's test record (`tests/support/laps.rs`) takes a lap at the end of each phase of a frame, which gives the phase the thread's CPU and elapsed time since the lap before, counts every native call by its kind, and times one call in 64 of a kind by the elapsed clock, less the empty bracket it prints. `EXACT_VULKAN_FRAME=<draws>[,<process>]` names the frame; `EXACT_VULKAN_PROFILE` restricts the device as in every test, so the legacy path is read on the software driver, though its times are that driver's. The reading's device makes the one check of a draw a product makes: the tests' second, whole check of each draw and of each frame and their per-draw model check are off for it, and with them off the test build's frame reads within a block's spread of the frame rows' (765.5 µs of CPU from `reading cpu`, 736.8 and 805.8 µs unsplit here). `the_phases_hold_the_frame_s_time_and_its_native_calls` holds a block's record to the frame on any driver (each kind's count, the phases' sum within 5 % under the frame and never over it, each timed call inside its phase) and four seeds are refused: a kind left uncounted, a second submission a frame, a lap not taken after the wait, and a phase given no time.

On the Linux software driver, one process under the unrestricted profile and one under the `adreno620` model (render passes, first-generation barriers and copies, fences), microseconds a frame by the median of 24 blocks, CPU then elapsed:

| Phase | Newest profile | `adreno620` |
| --- | --- | --- |
| Check the commands against the table and the device | 418.7, 419.0 | 417.8, 418.2 |
| Make the objects the frame creates (none) | 13.0, 12.8 | 13.0, 12.7 |
| Read completion before recording | 13.9, 62.5 | 2.6, 2.6 |
| Wait for the oldest of three frames in flight | 108.1, 1900.5 | 191.2, 1895.0 |
| Begin the command buffer and record up to the pass | 2.7, 2.5 | 2.7, 2.5 |
| Pass: attachments, buffer scopes and barriers | 72.4, 72.5 | 75.1, 75.3 |
| Pass: begin, viewport and scissor | 2.6, 2.5 | 5.2, 5.1 |
| Pass: its binds and draws | 111.5, 111.6 | 112.6, 112.7 |
| Pass: end | 2.2, 2.1 | 2.9, 2.7 |
| End the command buffer | 3.2, 3.2 | 3.1, 3.0 |
| Submit to the queue | 3.5, 3.6 | 3.5, 3.5 |
| Commit the tables and enqueue the replies | 20.0, 20.1 | 20.1, 20.2 |
| Poll: read completion and release finished frames | 13.8, 63.1 | 2.6, 2.5 |
| The phases summed | 789.4, 2668.9 | 799.8, 2497.8 |
| The frame, record on | 793.1, 2674.4 | 803.5, 2503.1 |
| The frame, record off | 805.8, 3018.3 | 736.8, 2934.1 |
| The reference | 973.9, 3415.0 | 943.7, 3037.7 |

The phases sum to 0.995 to 0.997 of the split frame's CPU in every block. The record's own cost is 13 laps a frame at 1.82 µs of CPU each on this host (a lap reads the thread's CPU clock, a system call), 23.7 µs or 3.0 % of the frame, about 32 timed brackets of 59 ns and 2,018 counts; a phase of 2 to 3 µs above is mostly its lap. By block medians the split frame read 0.98 and 1.09 of the unsplit one in the two readings, on a shared host whose blocks range from 537 to 937 µs, so the medians of unlike blocks differ by more than the record costs, and the `lap` row is the cost to trust.

Native calls a frame, with the elapsed time of one where it matters:

| Call | Newest profile | `adreno620` |
| --- | --- | --- |
| `vkAllocateCommandBuffers`, `vkBeginCommandBuffer`, `vkEndCommandBuffer`, `vkQueueSubmit` | 1 each (submit 1.4 µs) | 1 each (submit 1.0 µs) |
| Barrier | 1 `vkCmdPipelineBarrier2` | 2 `vkCmdPipelineBarrier` |
| Pass begin and end | `vkCmdBeginRendering` (0.27 µs), `vkCmdEndRendering` | `vkCmdBeginRenderPass` (1.68 µs), `vkCmdEndRenderPass` |
| `vkCmdSetViewport`, `vkCmdSetScissor`, `vkCmdBindPipeline`, `vkCmdBindDescriptorSets` | 1 each | 1 each |
| Vertex buffers | 2 `vkCmdBindVertexBuffers2` | 2 `vkCmdBindVertexBuffers` |
| `vkCmdDraw` | 2,000 (30.5 ns each, 61.0 µs) | 2,000 (25.0 ns each, 50.1 µs) |
| `vkResetFences` | 0 | 1 (0.83 µs) |
| Completion read, no timeout | 3.93 `vkWaitSemaphores` (59.2 µs each) | 3.93 `vkWaitForFences` (0.53 µs each) |
| Wait for the oldest, one-second bound | 0.97 `vkWaitSemaphores` (1,716 µs each) | 0.97 `vkWaitForFences` (1,770 µs each) |
| `vkFreeCommandBuffers` | 0.97 (129 µs each) | 0.97 (152 µs each) |

A draw is one native call on both paths, and the frame's 2,000 `SetBindGroup` commands make one `vkCmdBindDescriptorSets`. A frame of the legacy path makes two calls more than the newest: a second barrier call, because the frame's one batch of barriers is lowered by stage pair, and `vkResetFences`; its other differences are a call of another name in the same place (the pass's begin and end, the vertex binding, the completion read and wait), and neither path copies anything. Inside the pass's commands the native calls take 62.1 and 50.6 µs and the executor's own work 49.5 and 62.1 µs.

**The wait, named.** It is `submit`'s wait for the oldest of three frames in flight (LLP 1187 §9), `vkWaitForFences` on the legacy path and `vkWaitSemaphores` on the core path, each with the one-second bound: 0.97 calls a frame here, 1,895 of the legacy frame's 2,498 µs and all of its time off the processor (1,748.6 µs of 1,748.3). It is the executor's and not the reading's: a block reads its clocks around `submit` and `poll` alone, with the same code for both executors, and the drain's wait is outside it (7.8 to 8.1 ms after this executor's blocks here and 3.1 to 3.3 ms after the reference's). So the record's elapsed number is the executor's, and nothing in the reading is to be repaired. On this driver the reference is off the processor too (2,064 to 2,445 µs a frame), so the software driver does not show the Pixel 5's difference between the two; it shows which row holds this executor's waiting. The Pixel 5's 333 µs is this row if the phone's `frame` sitting reads about one wait a frame there, and if the row follows the GPU's time down in the 1,000-draw process. Two other rows wait on this driver and may on a phone: the core path's completion read blocks about 49 µs a call here, where the fence's does not, and the wait's phase holds 108 to 191 µs of CPU, most of it the `vkFreeCommandBuffers` of the frame that finished.

**Candidates, read from the counts.** The check of a run of draws is made (the last row, and the reading after the table); the other three are not. A change to the recording path needs its own reading on the phone before and after.

| Candidate | Calls saved a frame on this fixture | The reference (wgpu-core and wgpu-hal 30.0.2) |
| --- | --- | --- |
| A bind repeated with the same handle, a dynamic state set again, a constant rewritten | none: the recording already makes 1 set bind for 2,000 `SetBindGroup` commands (1,999 skipped), 1 pipeline bind, 2 vertex binds, 1 viewport and 1 scissor, and no blend constant | drops a `set_bind_group` of the group its slot holds, and a pipeline set again, before it is recorded (`set_and_check_redundant`, `command/render.rs`) |
| Read completion once where nothing was submitted between two reads: the read as `submit` begins follows the last frame's `poll`, and the read after the wait asks of the serial the wait returned | up to 2 of the 3.93 reads | reads each active fence's status in `maintain`, and waits in no submission |
| Keep three command buffers and reset them, in place of an allocation and a free a frame | 2 (`vkAllocateCommandBuffers`, `vkFreeCommandBuffers`), for one reset | allocates 16 at a time and returns them to a free list through `vkResetCommandPool` (`vulkan/command.rs`) |
| Check a run of draws with equal state once: 1,999 of the 2,000 `SetBindGroup` commands set the group their slot holds, and each draw is still visited by the check, the pass's scope walk, the recording and the replies | no native call; the check is 418 µs of the frame's 789 µs of CPU here, 209 ns a draw, and the scope walk 72 µs | not read in its source here |

The last row's saving is taken from the reference's frame too, which makes the same shared check before its own (`gpu/wgpu/src/submit.rs`): a saving of s from both frames moves this executor's against the CPU bar by 0.15 s. The native draws are 50 to 61 µs here and may be most of the frame on the phone, which only its sitting says.

**The check of a run of draws.** The shared validator (`gpu/device/src/validate.rs`) answers what the bound state allows once for a run of draws: until the pass binds another pipeline, another group in a slot or an index buffer of another format, or ends, a later draw is checked for its own spans alone, and a group or a pipeline bound again where it is bound is not looked up (LLP 1187 §4 W10). The preflight answers a bind and a draw inside the validator's loop. The scope walk, the recording and the replies still visit each draw. The phase table above was read before that. On the same host, at a load of 132 to 160, `probe_frame_phases` reads the check at 92.314, 88.665 and 94.647 µs of CPU a frame by the median of 24 blocks in three processes of the unrestricted profile and 82.920 µs in one of `adreno620`; the executable built before the change, in processes alternated with those, read 381.947, 371.962 and 384.861 µs and 393.699 µs. Both frames fall: in those four processes this executor's read 604.437, 541.827, 651.220 and 501.938 µs where it had read 862.685, 924.030, 856.708 and 824.588, and the reference's 879.021, 785.420, 844.503 and 735.852 µs where it had read 1,110.079, 1,069.263, 1,072.195 and 1,043.391. The host is shared, so each reading stands beside its neighbour and no other sitting, and a phone's `frame` sitting says what the check costs there.

The A069P's other readings. A row is marked with the reading that took it, and an unmarked row is the first reading's:

| Subject | Reading |
| --- | --- |
| Matched 100-quad release executables (third) | this executor: 155,084 B of its own text, 1,202,160 B stripped, no reference or translator symbol. The reference: 5,142,728 B stripped |
| Exact corpus | 36 of 37 recordings (41 of 42 frames) equal in 6,697,430 bytes; the indexed indirect strip differs in 64 of 64 pixels |
| Matched 100 quads | the same 52,736 black, 9,600 red and 3,200 green pixels from each |
| Painter gallery | 114 frames, 622,630 equal bytes |
| Generated sequences, 24 seeds | 87 frames, 7,296 equal bytes on each completion path |
| Generated device frames (second) | 100 of 103 served; the reference's bytes differ on 13 indirect vertex frames, the set `corpus::model_tests` holds by name |
| Shader registration, 48 modules (third) | 2.51 to 3.01 ms before a cold launch and 1.39 to 1.81 ms before a warm one, outside the launch interval |
| Saved pipeline cache (third) | 132,111 to 132,206 B |
| Isolated pipeline probes | 36 of 36 made on each executor |
| Submissions, 600 frames of each kind | this executor: 600 drawn, 0 empty, 600 upload, 600 readback. The reference: 600 commits of each kind |
| The reference's native command buffers, 600 frames (second) | 1,800 for draws, 1,200 for uploads, 1,200 for readbacks |
| Thermal status | light (38.0 to 40.0 °C) through the paired readings, severe (47.0 °C) after them |
| Thermal status (third) | 0 before and after each reading, the battery at 30 °C |

In the first reading each test ran in a process of its own, in the development and the release build. They passed, with these exceptions. Eleven tests need the validation layer, and instance creation returned `ERROR_LAYER_NOT_PRESENT`, also with the arm64 Khronos 1.4.328.1 layer in the shell directory. The adapter identity test failed: this executor reported backend tag 3 on Android where the reference reports 1. The corpus parity test and the model sweep failed on the reference's indirect readback, and so did the indirect fixture, which found where: this executor's indirect draws equal its direct draws and the reference's direct draws, and the reference's indirect draws differ from the reference's own direct draws, in every pixel of the strip and of the twelve vertex cases. Three fresh runs gave the same differences, and so did the second reading. The 23 records baked from the corpus share no seal with the 15 game records in `baked-shaders.txt`, so no game shader has reached this driver.

Not read on either phone, and so given no outcome here: the adapter identity test since the tag became 1 on every platform; attachment memory, which these profiles' ungranted transient attachments leave undefined; any surface. On the Pixel 5 only the bars, the launch probe, the generated frames (103 frames, 90 served, each served frame's bytes the reference's) and the command-buffer count were read.

### The reference's indirect draws

The reference passes each indirect draw's arguments through a compute pass of its own, which copies them to another buffer or writes zeros when they exceed what the bound vertex slices hold, and draws from the copy. On the Linux driver every fixture draws. On the phone the corpus's instanced indirect quads draw and the strip and the twelve vertex cases do not. The quads bind an instance-step slot, which bounds the instance count that pass computes. The others bind none, so the pass is given an unbounded limit, which it carries as `0xFFFFFFFE` with a flag in bit 31 of the destination offset.

The second reading separated the limit from the arguments (`indirect_arguments_match_the_equivalent_direct_draw`, in which this executor's indirect draw differs from its direct draw in 0 pixels of every case):

| The reference's indirect draw | Pixels unlike its own direct draw |
| --- | --- |
| The indexed strip, and its one-pixel reduction | 64 of 64, 1 of 1 |
| The twelve vertex frames, no instance slot | 16 of 16 each |
| `vertex Float32 indexed indirect u32, instance slot` | 16 of 16 |
| `vertex Float32 indirect, instance slot` | 0 |
| The instanced quads with one instance from zero | 0 |

So on this driver the reference draws nothing for an unbounded limit, and nothing for an indexed indirect draw even under a bounded one. `every_generated_frame_is_served_or_refused_before_the_driver_on_every_model` therefore holds each indirect frame to the same draw with its arguments inline, on every driver, and holds the reference's bytes to differ on exactly the thirteen generated frames above on this driver (by device name and driver version): a frame that differs outside that set fails, and so does a frame of the set that matches. The corpus's strip still fails `exact_corpus_on_the_same_adapter` there, and is left failing. The fixture fails with `NOT RUN:` on a device that cannot draw it. The `vulkan11`, `render_pass1` and `robustness2` profiles are such devices, and so is the Pixel 5.

### Commands

From the repository root on macOS, with Android SDK platform tools, NDK 27.1 and the host SPIRV-Tools 2025.1 validator installed:

```sh
rustup target add aarch64-linux-android
export EXACT_SPIRV_VAL=/path/to/spirv-val
gpu/vulkan/android-reading corpus
gpu/vulkan/android-reading bars
gpu/vulkan/android-reading launch
gpu/vulkan/android-reading frame
gpu/vulkan/android-reading models
gpu/vulkan/android-reading buffers
```

NDK 27.1 bundles a 2022.4 validator. To build the required host validator from the release and its pinned headers:

```sh
tools="$PWD/gpu/target/spirv-tools-2025.1"
mkdir -p "$tools"
curl -fsSL https://codeload.github.com/KhronosGroup/SPIRV-Tools/tar.gz/refs/tags/v2025.1 | tar -xz -C "$tools" --strip-components=1
mkdir -p "$tools/external/spirv-headers"
curl -fsSL https://codeload.github.com/KhronosGroup/SPIRV-Headers/tar.gz/09913f088a1197aba4aefd300a876b2ebbaa3391 | tar -xz -C "$tools/external/spirv-headers" --strip-components=1
cmake -G Ninja -S "$tools" -B "$tools/build" -DCMAKE_BUILD_TYPE=Release -DSPIRV_SKIP_TESTS=ON
cmake --build "$tools/build" --target spirv-val -j4
export EXACT_SPIRV_VAL="$tools/build/tools/spirv-val"
```

Each command reads the one connected phone, or the one `ANDROID_SERIAL` names, and prints its model, Android release and GPU library. It builds with the NDK API 26 compiler and four jobs, and creates and removes its own directory on the phone. Set `ANDROID_NDK_HOME` for a different NDK installation.

`corpus` runs each test in its own process, including the source confinement check, and returns failure if any test fails. A second word keeps only the tests whose names contain it. A phone runs only tests that drive its real driver unmodified: [injected-tests](injected-tests) names each library test that is dealt a loss, a failure or a refusal in place of the driver's own answer, and `corpus` drops those from each executable's tests before the name filter. The seams that deal such results refuse a test the list does not name, so a new one fails on any host until it is listed. `gpu/vulkan/android-reading list [test]` prints, on any host, what `corpus [test]` would run from an executable's `--list` on standard input, and the admission test fails if that gives a phone a test of the list. The `launch`, `models`, `bars` and `buffers` modes run none of them. A build with only the executable can run every embedded fixture. Confinement also needs the crate’s `src`, `tests` and `build.rs` in its working directory.

`bars` bakes fresh 24-pipeline variants and pins each manifest into its matching executable, `examples/reading`. It checks the recorded quad counts on both executors, reads unstripped ELF symbols with the NDK tools, and then takes each reading in a process of its own: `cold`, `wgpu` and `warm` launches, each executor's instance and adapter alone, the submission counts, and the paired frames. Which executor launches first alternates. A launch row is the load before and after and three times in ms ([A launch's two clocks](#launch)): the submission's, to 24 `PipelineReady` replies and the commit; the whole's, from just before the executor is asked for its instance to that commit, on which the cold launch's bar is read; and of the whole, the time until the device was returned. The time this executor spends registering its shader modules, which is inside the whole and outside the submission, is printed beside it. After the launches, `adapter` and `wgpu-adapter` each run three times and print an `# adapter` row, the ms one executor takes to ask for its instance and its adapter and drop them, which is what a clock started before the device alone would leave out; no bar reads it. A cold launch saves the pipeline cache, and the warm launch after it loads that file. A warm launch whose pipelines did not all come from the cache whole is no reading: the process says why (the driver's count, or a device below Vulkan 1.3 that offers no `VK_EXT_pipeline_creation_feedback`) and exits 78, and the row stays unread. Frame times use the submitting thread’s CPU clock and elapsed clock. Load and thermal-service checks run outside the timed blocks. A sample reaching moderate thermal status is discarded with exit 77 and taken again after the phone cools. A launch's load is read before the driver is given any of the fixture's shaders, so a launch that is not started is taken again as it is. A cold or reference launch discarded after its pipelines compiled exits 79: the system's shader cache has seen that variant. The script therefore holds a variant's launch rows until its three launches have all been taken and prints them only then; on 79 it drops the rows the variant gave, bakes the variant afresh (a bake folds the nanosecond it starts and the pipeline's number into the function every entry calls), carries it with its pinned executable and takes its three launches again, so the record has one row for each launch. A warm launch that exits 78 is no discard: its variant's other rows are printed and the script returns failure. Both repeats are bounded, and the script stops by the limit's name: a launch discarded for load or temperature more than five times is `its retake limit` (exit 75), and a variant baked afresh three times and discarded again is `its rebake limit` (exit 76). A fresh bake removes no saved cache: the variant's cold launch writes it whole, through the directory the reading checks, before its warm launch reads it. Before each reading the script waits for the phone to cool to thermal status 0 or 1, 30 seconds at a time and for at most ten minutes; a phone still hot then is `its cooling limit` (exit 74), met between readings, with nothing of the run left on the phone. `gpu/vulkan/android-reading dry [status...] [thermal status...]` walks the launches on any host with nothing built or run, each reading exiting with the next status given, and each thermal check reading the next status given after the word `thermal`: `dry 0 79` shows the dropped rows, `dry 79 79 79 79` the rebake limit, `dry 77 77 77 77 77 77` the retake limit, and `dry thermal` with 21 words `2` the cooling limit.

`launch` is the cold launch's probe, and needs nothing but the script. It makes the same pipeline in every round and the same fixture variants under every knob, so it reads pipelines made in a fresh process, not a cold launch (LLP 1187 §3), whose source the system's shader cache has never seen. With one phone connected, `gpu/vulkan/android-reading launch` takes about a minute of the phone, in 24 processes, each of which prints a `submit` row for its pipeline-creating submission and a `whole` row for the same first frame read from its device's creation (above). It makes the pipeline `EXACT_VULKAN_PROBE` names (`p0` unless set) in three rounds: as the executor ships (`p0 shipped`), under `made`, which is the executor before it kept its threads, and on the reference (`p0 reference`). It then times the first frame of each of the three launch fixtures as the executor ships, under `made`, on the warmed asking thread alone (`inline,warm`), on eight kept threads that warm inside the submission (`8,kept,warm`, whose `submit` row leaves the warming out and whose `whole` row does not) and on the reference. This executor's processes also print the time inside the native pipeline calls, summed over their threads, and a `call` row for each. Four sittings of each phone answered what the mode no longer reads, and the probe still takes each by hand: the knobs on one pipeline and on the launch, the thread counts made and kept and `inline` unwarmed, the words `modules`, `layout` and `warm` on one pipeline and on the launch, a first and a second pipeline in one process, and `4,kept,warm`. With `EXACT_VULKAN_REFERENCE_WORDS` set it also makes the probe pipeline from the modules the reference generated for the same source:

```sh
# On Linux with the pinned driver, which writes each module it is handed:
mkdir -p "$TMPDIR/reference-words"
MESA_SPIRV_DUMP_PATH="$TMPDIR/reference-words" EXACT_VULKAN_PROBE=p0 cargo test --manifest-path gpu/Cargo.toml -p exact-gpu-vulkan --features corpus --lib -- --exact corpus::probe::probe_pipelines_on_the_reference --nocapture
# The last two files are the probe's vertex and fragment modules. On macOS, with them copied:
EXACT_VULKAN_PROBE=p0 EXACT_VULKAN_REFERENCE_WORDS=spirv-2.spirv,spirv-3.spirv gpu/vulkan/android-reading launch
```

#### What the driver is handed

Every difference between the two executors in what the driver is handed for `p0` on a Vulkan 1.3 device. This executor's side is its own structures as `EXACT_VULKAN_PROBE_LOG=1` prints them on the Linux software driver; the reference's is its source (wgpu-hal 30.0.2). A knob is a word of `EXACT_VULKAN_PROBE_MATCH` (comma-separated; `all` is the first eight, the creation settings the phones read under that name, and `modules` and `layout` are named beside it), which only `corpus::probe` reads: it makes this executor match the reference in that one respect, on a device the probe opens for itself. No product path reads it.

| Field | This executor | The reference | Knob |
| --- | --- | --- | --- |
| `VkApplicationInfo` | no application or engine name; the loader's version, at most 1.3 | application `wgpu` 1, engine `wgpu-hal` 2, version 1.3.0 | `engine` |
| Device extensions | `VK_KHR_maintenance5`, `VK_EXT_robustness2` | `VK_EXT_robustness2` and, where present, the swapchain, memory and other extensions its features need; never maintenance5 or dynamic rendering | `maintenance5` |
| Core features | `robustBufferAccess`, `independentBlend`, `drawIndirectFirstInstance`, `fullDrawIndexUint32` | `robustBufferAccess`, `independentBlend`, `drawIndirectFirstInstance`, and `sampleRateShading`, `imageCubeArray`, `multiDrawIndirect`, `samplerAnisotropy`, `fragmentStoresAndAtomics`; not `fullDrawIndexUint32` | `features` |
| Chained features | `dynamicRendering`, `synchronization2`, `timelineSemaphore`, `maintenance5`, `robustBufferAccess2` | `timelineSemaphore`, `robustBufferAccess2`, `robustImageAccess`, `robustImageAccess2`, `subgroupSizeControl`, `shaderZeroInitializeWorkgroupMemory`, `shaderIntegerDotProduct`; neither executor asks for `nullDescriptor` or pipeline robustness | `rendering`, `barriers`, `maintenance5`, `features` |
| Shader modules | one for each baked entry, made at registration and kept (318 and 130 words) | one for each stage of each pipeline, generated and made at pipeline creation and destroyed after it; flags and chain empty in both | `modules`, and the probe's reference-words reading |
| Set layout | the shader's binding numbers, nothing chained, after `vkGetDescriptorSetLayoutSupport` | bindings renumbered densely, binding flags chained and all zero, no support query | `layout` |
| Pipeline layout | one set layout, no push-constant range | the same | |
| Pipeline `pNext` and pass | `VkPipelineRenderingCreateInfo`, no render pass; `VkPipelineCreationFeedbackCreateInfo` | nothing chained; a compatible render pass | `rendering`, `feedback` |
| Dynamic state | viewport and scissor, and the blend constants only when a target reads them | viewport, scissor, blend constants and stencil reference, always | `states` |
| Sample mask | null | all ones | `states` |
| Pipeline cache argument | the device's cache | none | `cache` |
| Flags, stages, vertex input, assembly, raster, depth, blend | flags zero; equal for `p0` | the same; one pipeline for each native call in both | |

Below Vulkan 1.3 this executor also enables `VK_EXT_pipeline_creation_feedback` where the device offers it, which the reference does not, and chains the same feedback record; `feedback` removes both. Nothing in the table is work requested that nothing uses: creation feedback is how a warm launch is read, `fullDrawIndexUint32` is what serves 32-bit indices over their whole range, `maintenance5` with robustness2 is the sized robust index fetch an indexed indirect draw needs, and the cache argument is the launch's cache. On the software driver `p0` reads 0.6 to 1.3 ms under every knob and 1.7 to 3.2 ms on the reference, and the launch fixture 5.9 to 7.3 ms under each of its four, which says only that each knob runs; a phone decides which matters. On the Pixel 5 (above) only `cache` moved the pipeline's median, in a fresh process and not in a cold launch, and the cache argument is the launch's cache, so that reading changes nothing of the product's pipeline creation. The A069P's profile has what the four knobs that change nothing on the Pixel 5 remove, and it has read every knob since (the tables above): `p0` takes 12.421 to 16.163 ms by the median under each, 15.450 ms as shipped and 6.557 ms on the reference, so no knob closes that distance.

#### Where the native call runs

As it ships, the executor makes the first pipeline of each batch of eight on the thread that asked for it and each other on a kept thread, or on the asking thread where no kept thread has begun it (`finish_pipelines` in `src/resources.rs`, [Launch](#launch)). A lone pipeline such as `p0` is made on the asking thread, as the reference makes every pipeline, and a launch of 24 makes seven threads once and has up to eight calls in flight. `EXACT_VULKAN_PROBE_THREADS`, which only `corpus::probe` reads, has the calls run elsewhere and changes nothing else, on a device opened cold: under any word the device warms no thread as it opens, so a setting reads what it names. No product path reads it.

| Setting | Where each native call runs | Threads made for 24 pipelines |
| --- | --- | --- |
| unset | as shipped: the asking thread warmed as the device opened; batches of eight, the first on the asking thread and each other on one of seven kept threads, each warmed as it was made, or on the asking thread | 7 |
| `made` | the executor before it kept its threads: batches of eight, the first on the asking thread and seven on threads made for them and ended with them, none warmed | 21 |
| `inline` | on the asking thread, one after another | 0 |
| `1`, `2`, `4`, `8` | each batch of eight in waves of that many, every call on a thread made for it | 24 |
| `1,kept` to `8,kept` | that many threads made once for the frame's run of pipelines, which is then one batch; each thread makes every pipeline that falls to it | the number |
| `warm`, last after any of those | the same place; the asking thread, and each kept thread, first makes and destroys the executor's warming pipeline. Alone it is the executor as it ships | the same |

Under `8` a batch differs from the shipped one only in its first call, which is on a made thread too. Each native call prints one tab-separated `call` row and each timed submission one `submit` row for its own thread, on the reference as well:

| `call` | reading | place in the order they returned | ms | thread | thread had made a pipeline | processor at start | at return | capacity at start | at return | device's largest | in flight at start |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `call` | `launch 2,kept` | 1 | 0.459 | `t1` | `first` | 91 | 91 | - | - | - | 1 |
| `call` | `launch 2,kept` | 2 | 0.356 | `t1` | `again` | 91 | 91 | - | - | - | 2 |
| `call` | `p0 shipped` | 1 | 0.402 | `caller` | `first` | 95 | 95 | - | - | - | 1 |
| `submit` | `launch reference` | | 40.055 | | | 95 | 95 | - | - | - | |

`caller` is the asking thread and `t1` on are made threads in the order they first returned. The processor is `sched_getcpu` just outside the timed call, and a capacity is `/sys/devices/system/cpu/cpuN/cpu_capacity`, `-` where the system gives none, as on the x86-64 host of the rows above. `corpus::probe::threads` holds the settings to this on any driver: under each of the ten a 24-pipeline frame's replies and pixels are the shipped launch's and its cache report equal, the shipped launch makes seven threads and `made` 21, `inline` makes no thread, a number never has one call more in flight than it says though each call waits 5 ms for one, and six seeds are refused, among them the shipped launch as `made` and `made` as the shipped one. On the software driver the launch fixture reads, over two runs of three fixtures in the development build (elapsed, then summed over the calls): 5.7 to 9.5 and 22.1 to 37.6 ms under `made`, 8.6 to 13.9 and 7.9 to 12.5 under `inline`, 12.4 to 27.7 and 9.3 to 20.4 under `1`, 6.0 to 10.0 and 24.7 to 38.9 under `8`, 4.5 to 9.6 and 13.2 to 28.4 under `4,kept`, and 40.1 to 73.0 ms on the reference, with 24 pipelines made and none reported from the cache in all 60 launches. The second run, on a busier host, read about half as long again. That says each setting runs, on a shared host; a phone decides what the settings mean.

#### What a first call pays for

On the Adreno 722 the reference makes its first pipeline in 5.494 to 7.040 ms where this executor's first call on the same kind of thread takes 13.235 ms, and no knob of the eight closes that. Three more words each take away one thing that is still unlike, and two readings make the reference's own first call a number. Every one is read by `corpus::probe` alone, is unset by default, and is named in the `call` and `submit` rows of its reading (`p0 modules`, `launch inline,warm`).

| Word | In | What it changes |
| --- | --- | --- |
| `modules` | `EXACT_VULKAN_PROBE_MATCH` | each stage's shader module is made afresh at its pipeline's creation, on the thread that makes the pipeline, and destroyed after it, in place of the module made once at registration, which is still made. The executor makes a module on the thread that owns the device and on no other, so the word is refused where a pipeline falls to another thread: it is read with `inline`, or for one pipeline alone |
| `layout` | `EXACT_VULKAN_PROBE_MATCH` | a set layout is made with `VkDescriptorSetLayoutBindingFlagsCreateInfo` chained, every flag zero (from Vulkan 1.2, where the structure is core), and with no `vkGetDescriptorSetLayoutSupport` before it. It renumbers nothing: a baked shader keeps its binding numbers, `p0` has binding 0 alone and the launch fixture has no set, so their bindings are dense already, and a layout whose bindings are not is refused. For the launch fixture the word therefore changes nothing |
| `warm` | `EXACT_VULKAN_PROBE_THREADS`, last | before the timed submission the asking thread makes and destroys the executor's warming pipeline, which is none of the fixture's (two modules of its own, no set, one colour target, no pipeline cache), so no call of the frame is the thread's first: what a device now does of itself as it opens, done to one the setting opened cold. With `N,kept` each kept thread does the same before it makes any of the frame's pipelines, and none begins them until all have. Threads made for one call each cannot be warmed, so with a number alone only the asking thread warms. Alone, the word is the executor as it ships |

A warming call is a `call` row of the kind `warm`, numbered apart, and the frame's calls on that thread then read `again`. It is outside the time summed over the frame's calls, and the warming calls' own sum is printed beside it. The probe's kept threads are made inside the submission, so their starting and warming is inside it too: the time from the batch's start until the last has warmed is taken out of the submission's time and printed beside it. Under `N,kept,warm` the `submit` row therefore leaves out making the threads, which `N,kept` includes and the `whole` row never leaves out. As shipped nothing is taken out: the asking thread warmed as the device opened, before the submission, and the executor's kept threads warm beside it while the asking thread works.

`corpus::probe::probe_first_and_second_on_the_reference` makes two unlike pipelines on one reference device, each in a timed submission of its own: the probe `EXACT_VULKAN_PROBE` names, then the first probe of another shader (`p1` after `p0`). Its `submit` rows are `p0 reference first` and `p1 reference second`. `probe_first_and_second_on_this_executor` makes the same two here, with a `call` row for each under `p0+p1`.

What the reference's source shows it does before its first render pipeline that this executor does not (wgpu-core and wgpu-hal 30.0.2):

- **It has already made two pipelines on that thread.** Its device creation makes the two compute pipelines of its indirect-call validation, each from a module made there (`indirect_validation::Dispatch::new` and `Draw::new`, from `Device::new`), wherever the adapter has indirect execution, compute shaders and two storage buffers a stage, in every build (`InstanceFlags::from_build_config` keeps `VALIDATION_INDIRECT_CALL` in release). These are the compute passes of [the reference's indirect draws](#the-references-indirect-draws). So the reference's first render pipeline is its thread's third pipeline, made outside any timed interval of the probe, and this executor's is its thread's first. `warm` is the word for this difference, and the executor's own warming as a device opens is its answer; it warms with a render pipeline, because the executor has no compute pipeline to make.
- It translates each stage to SPIR-V and makes the stage's module inside its pipeline creation, and destroys the module after the native call (`compile_stage`, `create_render_pipeline`): `modules`.
- It makes its compatible render pass inside the first pipeline creation that needs it (`make_render_pass`), where this executor's legacy profile makes the pass while it prepares the pipeline, on the same thread, and its core profile makes none: `rendering` covers the pass itself, and no word moves when it is made.
- It makes each set layout as `layout` does, and at device creation an empty set layout, a 512 KiB zero buffer and a small uniform buffer, none of which touches a shader. No word is added for those.

Each phone has read every word in three sittings (Four sittings of each phone, above). On the software driver every word runs and changes nothing but what it says: `corpus::probe::threads::a_word_changes_only_what_it_says` holds each word, and all of them, to the shipped launch's replies, pixels and cache report (24 made, as shipped), to the 48 modules `modules` makes afresh for 24 pipelines of two stages and none without it, to the 2 set layouts `layout` makes unqueried and none without it, and to one warming call for each warmed thread, before any of the frame's on that thread, with 24 pipelines left on the device: 8 as shipped and under `warm` alone, 1 under `inline,warm`, 5 under `4,kept,warm`, 9 under `8,kept,warm`, and none under any other thread word. Six seeds are refused: a launch from its registered modules, one with queried layouts, a cold asking thread, cold kept threads, a device opened cold as the shipped one, and `modules` with a pipeline off the asking thread. There, in the development build over three rounds, `p0` reads 0.589 to 0.746 ms unwarmed, 0.576 to 0.782 under `modules`, 0.568 to 0.584 under `layout`, 0.410 to 0.546 under `warm` and 0.424 to 0.599 under all three; the reference's first pipeline 1.587 to 2.127 ms and its second 1.083 to 1.424, and this executor's 0.548 to 0.686 and 0.299 to 0.395; and the launch fixture 8.660 to 11.166 ms under `inline`, 8.761 to 9.225 with `modules`, 8.458 to 12.432 with `layout`, 8.246 to 8.501 with `warm`, 4.869 to 5.733 under `8,kept`, 3.850 to 4.571 under `8,kept,warm` and 4.286 to 4.696 under `4,kept,warm`, with 24 pipelines made in all 21 launches. That says each word runs; a phone decides what a first call pays for.

`frame` is the frame reading (Where the 2,000-draw frame's time goes, above), and needs nothing but the script. It builds and carries the release test executable and runs `corpus::probe::frame::probe_frame_phases` in four processes, each after the phone has cooled: the 2,000-draw frame three times (`EXACT_VULKAN_FRAME=2000,0` to `2000,2`) and the 1,000-draw frame once. A process takes the frame rows' blocks three times over, 7,800 frames and 75 drains, and prints its `time`, `cost`, `drain`, `phase`, `native`, `inside` and `bracket` rows: about a quarter of a minute of a phone whose frame takes 1.4 ms, and a sitting about two minutes when no reading waits for it to cool. It runs no test that is dealt a result: the probe is no test of `injected-tests` and no seed, and `android-reading dry` lists its four processes after the launches (`tests/admission.rs`).

`models` is the model reading: what a game's lit model pipelines cost a phone to create and to draw the first time, beside ordinary ones, on this executor and on the reference. It is a reading and not a property: no judge reads it and it is held to no bar. `gpu/vulkan/android-reading models` reads the modules [`../census/reading.tsv`](../census/reading.tsv) records, two rules' choice in one sitting ([the census](../census/README.md)). The first rule chooses four: the two the software driver takes longest to create of those with a fragment that reaches `model_texel`, and the two at the middle of the others. The second chooses every module the launch of a game the record names creates, which is every module the census names the game for: the record names `native-plant-life`, the garden's window, whose launch creates three (its solids, its post and its sprites), and no module the first rule chose is one a game creates. Each module is read on each executor alone in a process with no saved pipeline cache: fourteen processes in one round and 354 pipelines on this tree (177 an executor, 69 of them the garden's), each made alone and timed to its `PipelineReady` reply, then one entry pair drawn twice, and no further pipeline in a process past 12 s of creation. Its rows begin `model` and are set out in `tests/support/probe_models.rs`. A game's module's rows end with the game's name, and an executor's `sum` rows that name a game add up to what that game's launch pays for its pipelines, each made alone. `gpu/vulkan/android-reading models host` takes the same reading on the host's own driver and has the census hold its rows: each module's pipelines are the census's by count and place, every create was accepted, and every row parses.

`buffers` requires the pinned Rust toolchain’s LLVM tools. It uses a separate coverage build to count calls to the Vulkan command encoder in wgpu-hal. Each of three fresh pairs runs the same setup, one frame of the chosen kind and the same drains, first with zero extra frames and then with 600. Subtracting the control removes the setup, drain and teardown calls. This build supplies no timing samples. On both phones and on the Linux software driver the build and subtraction give the reference three native command buffers for each draw frame, two for each upload or readback frame and none for an empty or shared-presentation frame, where this executor records one for each frame of every kind but the empty one:

```sh
cd "$fixtures"  # the directory `bake_vulkan_reading` wrote, with the runner built against quad.exm
LLVM_PROFILE_FILE=calls.profraw "$runner" counts 0 draw 600
llvm-profdata merge -sparse calls.profraw -o calls.profdata
llvm-cov export "$runner" -instr-profile=calls.profdata
```

For an individual pipeline, `corpus::probe::probe_names` lists the descriptors and `EXACT_VULKAN_PROBE=p0` selects one for `corpus::probe::probe_pipelines_on_this_executor` or `corpus::probe::probe_pipelines_on_the_reference`. Each can run alone with `--exact --nocapture`.

A Linux x86-64 build host can still prepare the carried corpus with a 27.x NDK and the pinned host validator. Set `TMPDIR` to a directory on a volume with room for the build, and use a target directory of its own under it. Carry the two executables Cargo names for this command and the confinement sources listed above.

```sh
export CARGO_TARGET_DIR=$(mktemp -d "$TMPDIR/vulkan-android.XXXXXXXX")
export CARGO_BUILD_JOBS=4
ndk_bin="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$ndk_bin/aarch64-linux-android26-clang"
export CC_aarch64_linux_android="$CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER"
export AR_aarch64_linux_android="$ndk_bin/llvm-ar"
cargo test --locked --manifest-path gpu/Cargo.toml -p exact-gpu-vulkan --features corpus --target aarch64-linux-android --lib --test confinement --no-run
```

Remove that target directory after copying the executables.
