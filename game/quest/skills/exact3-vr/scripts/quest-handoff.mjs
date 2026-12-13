// Both a forced FAR and a real, uncovered sensor report set_proximity_close=false.
// Only the power service reports which detector actually controls the display.
import { execFileSync } from "node:child_process";
import { join } from "node:path";

const guardian = "debug.oculus.guardian_pause";
const release = "com.oculus.vrpowermanager.automation_disable";

export function checkHandoff(shell, expected) {
  const state = shell("dumpsys", "vrpowermanager").split("Event log:")[0];
  if (!/^Virtual proximity state: DISABLED\s*$/m.test(state) ||
      !/^ProxDonDetector:\s+Enabled: true\s*$/m.test(state))
    throw Error("Quest wear detection is still overridden or could not be verified");
  const pause = shell("getprop", guardian);
  if (!["", "0"].includes(pause) || (expected !== undefined && pause !== expected))
    throw Error("Guardian is paused or its original setting has not been restored");
  const rc = shell("content", "call", "--uri", "content://com.oculus.rc", "--method", "GET_PROPERTY");
  for (const key of ["disable_guardian", "set_proximity_close", "disable_dialogs", "disable_autosleep"]) {
    if (!new RegExp("\\b" + key + "=false\\b").test(rc))
      throw Error("Quest developer override still active or unavailable: " + key);
  }
  return pause;
}

export function restoreHandoff(shell, original) {
  if (!["", "0"].includes(original)) throw Error("Expected original Guardian value empty or 0");
  try {
    shell("setprop", guardian, original || "''");
  } finally {
    shell("am", "broadcast", "-a", release);
  }
  for (let attempt = 0; ; attempt++) {
    try {
      return checkHandoff(shell, original);
    } catch (error) {
      if (attempt === 9) throw error;
      Bun.sleepSync(300);
    }
  }
}

if (import.meta.main) {
  const [serial, action, before, ...extra] = process.argv.slice(2);
  if (!serial || extra.length || !(action === "check" && before === undefined ||
      action === "restore" && ["empty", "0"].includes(before)))
    throw Error("Expected SERIAL check or SERIAL restore empty|0");
  const home = process.env.ANDROID_HOME || process.env.ANDROID_SDK_ROOT;
  const adb = home ? join(home, "platform-tools", process.platform === "win32" ? "adb.exe" : "adb") : "adb";
  const shell = (...args) => execFileSync(adb, ["-s", serial, "shell", ...args],
    { encoding: "utf8", timeout: 10000, windowsHide: true }).trim();
  if (shell("getprop", "ro.product.model") !== "Quest 3") throw Error("Expected a Quest 3");
  const pause = action === "check" ? checkHandoff(shell) : restoreHandoff(shell, before === "0" ? "0" : "");
  console.log("Quest 3 physical wear detector enabled, virtual proximity disabled, Guardian pause " + (pause || "empty"));
}
