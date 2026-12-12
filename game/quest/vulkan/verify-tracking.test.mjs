import { expect, test } from "bun:test";
import { trackingStatus } from "./verify-tracking.mjs";

test("startup, projection and completion are distinct", () => {
  const startup = "Android Vulkan runtime Oculus";
  expect(trackingStatus(startup).submitted).toBe(false);
  const projection = trackingStatus(startup + "\nVulkan stereo projection submitted");
  expect(projection.submitted).toBe(true);
  expect(projection.complete).toBeFalsy();
});

test("the final counts survive rotation of earlier log lines", () => {
  const end = "Standalone Vulkan tracking complete";
  const counts = "1442 stereo pairs, 1441 focused";
  expect(trackingStatus(counts + "\n" + end).complete).toBe(counts);
  expect(trackingStatus("0 stereo pairs, 0 focused\n" + end).complete).toBeFalsy();
  expect(trackingStatus(counts).complete).toBeFalsy();
});

test("submission never masks a failed exercise or panic", () => {
  for (const reason of ["failed: no triggers", "panicked"])
    expect(() => trackingStatus("Vulkan stereo projection submitted\nStandalone Vulkan tracking " + reason)).toThrow(reason);
});
