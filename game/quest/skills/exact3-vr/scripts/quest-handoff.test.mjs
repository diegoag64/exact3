import { expect, test } from "bun:test";
import { checkHandoff, restoreHandoff } from "./quest-handoff.mjs";

function device(mode, enabled, pause = "", mounted = false) {
  return (...args) => {
    if (args[0] === "dumpsys") return `Virtual proximity state: ${mode}
ProxDonDetector:
  Enabled: ${enabled}
Event log:
  Enabled: true`;
    if (args[0] === "getprop") return pause;
    if (args[0] === "content") return `Bundle[{disable_guardian=false, set_proximity_close=${mounted}, disable_dialogs=false, disable_autosleep=false}]`;
    throw Error("unexpected write");
  };
}

test("a forced FAR reads false in the developer bundle but blocks a player", () => {
  for (const mode of ["FAR", "CLOSE", "UNKNOWN"])
    expect(() => checkHandoff(device(mode, false))).toThrow();
  expect(() => checkHandoff(device("DISABLED", false))).toThrow();
  expect(() => checkHandoff(device("DISABLED", true, "1"))).toThrow();
  expect(checkHandoff(device("DISABLED", true))).toBe("");
  expect(checkHandoff(device("DISABLED", true, "", true))).toBe("");
});

test("restore the exact Guardian value and relinquish virtual proximity even after failure", () => {
  for (const original of ["", "0"]) {
    const writes = [];
    restoreHandoff((...args) => {
      if (["setprop","am"].includes(args[0])) return writes.push(args);
      return device("DISABLED", true, original)(...args);
    }, original);
    expect(writes).toEqual([
      ["setprop","debug.oculus.guardian_pause",original || "''"],
      ["am","broadcast","-a","com.oculus.vrpowermanager.automation_disable"],
    ]);
  }
  const writes = [];
  expect(() => restoreHandoff((...args) => {
    writes.push(args);
    if (args[0] === "setprop") throw Error("write failed");
  }, "")).toThrow("write failed");
  expect(writes.at(-1).at(-1)).toBe("com.oculus.vrpowermanager.automation_disable");
});
