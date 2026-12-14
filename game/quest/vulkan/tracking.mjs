// Local development probe. Only the executable built against this bake's pin
// can load the resulting manifest. No shader source enters the headset loop.
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { stagePcVr } from "../pcvr.mjs";
import { quest } from "../build.mjs";
import { verifyTracking } from "./verify-tracking.mjs";

const mode = process.argv[2] ?? "--tracking";
const android = mode === "--quest";
const profile = process.argv.includes("--profile");
const multiview = process.argv.includes("--multiview");
const direct = process.argv.includes("--direct");
const msaa4 = process.argv.includes("--msaa4");
if (msaa4 && mode !== "--offscreen" && !direct)
  throw Error("Use --msaa4 with --offscreen or --direct.");
const foveated = process.argv.includes("--foveated");
// The upstream executor exposes only these two independent host operations.
const upstream = process.argv.includes("--upstream");
if (upstream && (profile || multiview || direct || foveated || msaa4))
  throw Error("--upstream supports separate eyes without profiling, direct rendering or MSAA.");
const scripted = process.argv.includes("--scripted");
const unworn = process.argv.includes("--unworn");
if (unworn && !scripted) throw Error("--unworn requires --scripted");
if (unworn && android && !process.env.EXACT_XR_VALIDATION_LAYER)
  throw Error("Set EXACT_XR_VALIDATION_LAYER to the Android validation library");
if (scripted && (process.argv.includes("--run") || mode === "--offscreen" ||
    profile || msaa4 || foveated || !(upstream || (direct && multiview))))
  throw Error("Build a scripted separate-eye or direct multiview probe without --run");
const samples = msaa4 ? ["--msaa4"] : [];
if (foveated && !(android && direct && multiview))
  throw Error("Fixed foveation needs --quest --multiview --direct.");
if (direct && mode === "--offscreen") throw Error("Direct rendering needs a live swapchain. Use --quest or --tracking.");
const views = multiview ? ["--multiview"] : [];
if (profile && !android) throw Error("Use --quest --profile for the 90 Hz device check.");
if (!android && (process.platform !== "win32" || !["--offscreen", "--tracking"].includes(mode)))
  throw Error("Use --quest [--run] for Android or --tracking / --offscreen on Windows.");
const game = resolve(import.meta.dir, "../..");
const target = join(game, "target");
const examples = join(target, "debug", "examples");
mkdirSync(examples, { recursive: true });
const bundle = join(examples, "tracking.vk");
const executable = join(examples, "vk_session.exe");
const cargo = [
  "--locked", "-j4", "--target-dir", target, "-p", "exact-game-quest-vulkan",
  ...(upstream ? ["--no-default-features"] : []),
  "--example",
];

function run(cmd, env = {}) {
  const result = Bun.spawnSync(cmd, {
    cwd: game, stdout: "inherit", stderr: "inherit",
    env: { ...process.env, ...env },
  });
  if (result.exitCode !== 0) process.exit(result.exitCode ?? 1);
}

function questVariant() {
  if (upstream) return ["upstream", "Upstream"];
  if (msaa4) return ["msaa4", "MSAA 4x"];
  if (foveated) return ["foveated", "Foveated"];
  if (direct) return ["direct", "Direct"];
  if (multiview) return ["multiview", "Multiview"];
  if (profile) return ["profile", "Profile"];
  return ["tracking", "Tracking"];
}

function desktop(options) {
  run(["cargo", "run", ...cargo, "vk_bake", "--", bundle, ...options]);
  run(["cargo", "build", ...cargo, "vk_session"], {
    EXACT_VK_SCRIPTED: scripted ? "1" : "0",
    EXACT_VULKAN_MANIFEST_SHA256: createHash("sha256").update(readFileSync(bundle)).digest("hex"),
  });
}

if (mode === "--offscreen" && multiview) {
  desktop([]);
  if (msaa4) run([executable, mode]);
  run([executable, mode, ...samples]);
}
if (android) {
  run(["cargo", "run", ...cargo, "vk_bake", "--", bundle, ...views]);
  process.chdir(game);
  process.env.EXACT_VK_PROFILE = profile ? "1" : "0";
  process.env.EXACT_VK_MULTIVIEW = multiview ? "1" : "0";
  process.env.EXACT_VK_DIRECT = direct ? "1" : "0";
  process.env.EXACT_VK_FOVEATED = foveated ? "1" : "0";
  process.env.EXACT_VK_MSAA4 = msaa4 ? "1" : "0";
  const [variant, label] = questVariant();
  const id = "dev.exact.vulkan." + (scripted ? "script." : "") + variant;
  const launch = process.argv.includes("--run");
  await quest({
    id,
    title: (scripted ? "Unworn test " : "Exact Vulkan ") + label,
    scripted,
    library: "vk_quest",
    examplePackage: "exact-game-quest-vulkan",
    vulkanManifest: bundle,
    defaultFeatures: !upstream,
    run: launch,
  });
  if (launch) await verifyTracking(id, { profile, multiview, direct, foveated, msaa4 });
} else {
  desktop(views);
  if (mode === "--tracking") await stagePcVr(executable);
  if (!scripted) run([executable, mode, ...views, ...samples, ...(direct ? ["--direct"] : [])]);
  if (mode === "--offscreen" && multiview) {
    for (const name of ["tracking-0", "tracking-1", "moved-0", "moved-1"]) {
      const image = prefix => readFileSync(join(examples, (msaa4 ? "msaa4-" : "") + prefix + name + ".png"));
      if (msaa4 && image("").equals(readFileSync(join(examples, name + ".png"))))
        throw Error("Expected resolved edges to differ from the single-sample scene for " + name);
      if (!image("").equals(image("multiview-"))) throw Error("Multiview mismatch for " + name);
    }
    console.log("Both poses match both two-pass reference eyes byte for byte.");
  }
}

if (unworn) {
  const { qualify } = await import("./qualify.mjs");
  qualify({ android, direct, target, executable, apk: join(target, "quest-vulkan", "game.apk") });
}
