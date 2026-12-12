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
if (profile && !android) throw Error("Use --quest --profile for the 90 Hz device check.");
if (!android && (process.platform !== "win32" || !["--offscreen", "--tracking"].includes(mode)))
  throw Error("Use --quest [--run] for Android or --tracking / --offscreen on Windows.");
const game = resolve(import.meta.dir, "../..");
const target = join(game, "target");
const examples = join(target, "debug", "examples");
mkdirSync(examples, { recursive: true });
const bundle = join(examples, "tracking.vk");
const executable = join(examples, "vk_session.exe");
const cargo = ["--locked", "-j4", "--target-dir", target, "-p", "exact-game-quest-vulkan", "--example"];

function run(cmd, env = {}) {
  const result = Bun.spawnSync(cmd, {
    cwd: game, stdout: "inherit", stderr: "inherit",
    env: { ...process.env, ...env },
  });
  if (result.exitCode !== 0) process.exit(result.exitCode ?? 1);
}

run(["cargo", "run", ...cargo, "vk_bake", "--", bundle]);
if (android) {
  process.chdir(game);
  process.env.EXACT_VK_PROFILE = profile ? "1" : "0";
  const id = profile ? "dev.exact.vulkan.profile" : "dev.exact.vulkan.tracking";
  const launch = process.argv.includes("--run");
  await quest({
    id,
    title: profile ? "Exact Vulkan Profile" : "Exact Vulkan Tracking",
    library: "vk_quest",
    examplePackage: "exact-game-quest-vulkan",
    vulkanManifest: bundle,
    run: launch,
  });
  if (launch) await verifyTracking(id, profile);
} else {
  run(["cargo", "build", ...cargo, "vk_session"], {
    EXACT_VULKAN_MANIFEST_SHA256: createHash("sha256").update(readFileSync(bundle)).digest("hex"),
  });
  if (mode === "--tracking") await stagePcVr(executable);
  run([executable, mode]);
}
