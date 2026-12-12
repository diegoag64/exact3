// Only accept the process started by the fresh -S launch. Installation and
// loader discovery alone do not demonstrate successful stereo submission.
import { spawnSync } from "node:child_process";
import { join } from "node:path";

// VrApi emits one line per sampling interval. These are the samples still
// present in this process's log buffer, which may have rotated during the run.
function compositor(log) {
  let samples = 0, stale = 0, tears = 0;
  const levels = new Map();
  for (const line of log.split("\n")) {
    if (!line.startsWith("FPS=")) continue;
    const lost = line.match(/,Stale=(\d+)(?:,|$)/);
    const torn = line.match(/,Tear=(\d+)(?:,|$)/);
    if (!lost || !torn) continue;
    const level = line.match(/,Fov=(\d+)(?:,|$)/)?.[1];
    if (level !== undefined) levels.set(level, (levels.get(level) ?? 0) + 1);
    samples++;
    stale += Number(lost[1]);
    tears += Number(torn[1]);
  }
  const observed = [...levels].map(([level, count]) => 'Fov=' + level + ' in ' + count).join(', ');
  return samples
    ? `VrApi ${samples} retained samples, ${stale} stale frames, ${tears} tears` + (observed ? ", " + observed : "")
    : "VrApi samples unavailable";
}

// A busy Android log can rotate the first projection record out of the buffer
// before the last poll. Completion plus positive submitted counts also proves it.
export function trackingStatus(log, { profile, multiview, direct, foveated = false, msaa4 = false } = {}) {
  const report = log.match(/^Profile .*$/gm) ?? [];
  const failed = log.match(/^Standalone Vulkan tracking (failed|panicked).*$/m);
  if (failed) throw Error([...report, failed[0]].join("\n"));
  const counts = log.match(/^[1-9]\d* stereo pairs,.*$/m)?.[0];
  const done = log.includes("Standalone Vulkan tracking complete");
  if (done) {
    const lines = log.split(/\r?\n/);
    const resolve = "Tracking resolve 4x";
    if (msaa4 !== lines.includes(resolve) ||
        (msaa4 && profile && !report.some(line => /^Profile eyes \d+x\d+ \d+x\d+ 4x$/.test(line))))
      throw Error("Unexpected MSAA resolve or sample count. Check the installed APK.");
    if (msaa4) report.unshift(resolve);
    const fixed = "Vulkan fixed foveation medium complete";
    if (foveated !== lines.includes(fixed))
      throw Error("Unexpected fixed foveation mode. Check the installed APK.");
    if (foveated) report.unshift(fixed);
  }
  if (direct && done) {
    if (!log.includes("Tracking output direct") || report.some(line => line.startsWith("Profile presentation GPU")))
      throw Error("Expected direct swapchain output without a presentation pass.");
    report.unshift("Tracking output direct");
  }
  if (multiview && done && !log.includes("Tracking mode Multiview"))
    throw Error("Expected multiview submission from the launched app.");
  if (profile && done && !report.includes("Profile 90 Hz check passed"))
    throw Error("Missing 90 Hz measurement. Check the installed APK and logcat.");
  if (profile && done) report.push(compositor(log));
  return {
    submitted: log.includes("Vulkan stereo projection submitted"),
    complete: done && counts && [counts, ...report].join("\n"),
  };
}

export async function verifyTracking(id, options = {}) {
  const adb = join(process.env.ANDROID_HOME, "platform-tools", process.platform === "win32" ? "adb.exe" : "adb");
  function read(...args) {
    const r = spawnSync(adb, args, { encoding: "utf8", timeout: 5000, windowsHide: true });
    if (r.error || (r.status !== 0 && r.stderr.trim()))
      throw r.error ?? Error(r.stderr.trim());
    return r.stdout.trim();
  }

  const end = Date.now() + 60000;
  let pid, submitted = false;
  while (Date.now() < end) {
    const current = read("shell", "pidof", id);
    if (!pid && /^[0-9]+$/.test(current)) pid = current;
    if (pid) {
      const tags = options.profile ? ["exact-xr:I", "VrApi:I"] : ["exact-xr:I"];
      const log = read("logcat", "-d", "--pid=" + pid, "-v", "raw", "-s", ...tags);
      const status = trackingStatus(log, options);
      if (status.complete) {
        console.log(status.complete);
        return;
      }
      if (!submitted && status.submitted) {
        submitted = true;
        console.log("Stereo submitted. Wear the headset and press both triggers.");
      }
      if (pid !== current) throw Error("Tracking process exited before confirmation. Check adb logcat.");
    }
    await Bun.sleep(1000);
  }
  throw Error("Tracking unconfirmed after 60 seconds. Check headset focus, boundary and adb logcat.");
}
