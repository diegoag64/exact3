import { expect, test } from "bun:test";
import { probePid, report, withHandoff } from "./qualify.mjs";

const ok = [
  ...Array.from({ length: 8 }, (_, i) => "XR_CHECK n=" + ((i + 1) * 180) + " hash=16660338146909040553"),
  "Vulkan stereo projection submitted",
  "Vulkan live validation complete",
  "XR_SCRIPTED complete pairs=1441 focused=1440 mode=TwoPass",
].join("\n");

test("require every checkpoint in order and the requested renderer through teardown", () => {
  expect(report(ok, false).hashes[0]).toBe("16660338146909040553");
  expect(report(ok.replace("TwoPass", "Multiview") + "\nVulkan direct projection submitted\nTracking output direct", true).pairs).toBe(1441);
  expect(() => report(ok, true)).toThrow();
  for (const log of [ok.replace("n=180 ", "n=360 "), ok.replace("focused=1440", "focused=1"),
    ok.replace("live validation", "skipped"), ok + "\nVUID-test", ok + "\npanicked"]) {
    expect(() => report(log, false)).toThrow();
  }
});

test("retry a missing PID without masking transport errors or multiple processes", () => {
  const pending = () => { throw { status: 1, stderr: "", stdout: "" }; };
  expect(probePid(pending, "probe")).toBeUndefined();
  expect(probePid(() => "123", "probe")).toBe("123");
  expect(() => probePid(() => "123 456", "probe")).toThrow();
  expect(() => probePid(() => { throw Object.assign(Error("offline"), { status: 1, stderr: "offline" }); }, "probe")).toThrow("offline");
});

function rig(original) {
  let pause = original, physical = true, saved;
  function shell(...args) {
    switch (args[0]) {
      case "dumpsys":
        if (args[1] === "power") return "mWakefulness=Awake";
        return physical ? "Virtual proximity state: DISABLED\nProxDonDetector: Enabled: true" : "forced";
      case "getprop": return pause;
      case "setprop": pause = args[2] === "''" ? "" : args[2]; break;
      case "am": physical = args.at(-1).endsWith(".automation_disable"); break;
      case "content": return "disable_guardian=false disable_dialogs=false disable_autosleep=false";
      default: throw Error(args[0]);
    }
  }
  const journal = { save: value => { saved = value; }, clear: () => { saved = undefined; } };
  return { shell, journal, state: () => [pause, physical, saved] };
}

test("restore the original Guardian and physical detector even when stopping the app fails", () => {
  for (const original of ["", "0"]) {
    const { shell, journal, state } = rig(original);
    expect(() => withHandoff(shell, journal, () => {
      expect(state()).toEqual(["1", false, original || "empty"]);
      throw Error("force-stop failed");
    }, () => {})).toThrow("force-stop failed");
    expect(state()).toEqual([original, true, undefined]);
  }
});

test("retain the recovery command on disconnect and still try to release proximity", () => {
  const { shell, journal, state } = rig("0");
  const fail = (...args) => {
    if (args[0] === "setprop" && args[2] === "0") throw Error("disconnected");
    return shell(...args);
  };
  expect(() => withHandoff(fail, journal, () => {}, () => {})).toThrow("disconnected");
  expect(state()).toEqual(["1", true, "0"]);
});
