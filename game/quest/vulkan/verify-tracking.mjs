// Only accept the process started by the fresh -S launch. Installation and
// loader discovery alone do not demonstrate successful stereo submission.
import { spawnSync } from "node:child_process";
import { join } from "node:path";

// A busy Android log can rotate the first projection record out of the buffer
// before the last poll. Completion plus positive submitted counts also proves it.
export function trackingStatus(log) {
  const failed = log.match(/^Standalone Vulkan tracking (failed|panicked).*$/m);
  if (failed) throw Error(failed[0]);
  const counts = log.match(/^[1-9]\d* stereo pairs,.*$/m)?.[0];
  return {
    submitted: log.includes("Vulkan stereo projection submitted"),
    complete: log.includes("Standalone Vulkan tracking complete") && counts,
  };
}

export async function verifyTracking(id) {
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
      const log = read("logcat", "-d", "--pid=" + pid, "-v", "raw", "-s", "exact-xr:I");
      const status = trackingStatus(log);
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
