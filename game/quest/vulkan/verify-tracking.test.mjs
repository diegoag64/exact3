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

test("a tracking-only APK cannot pass the 90 Hz check", () => {
  const end = "1700 stereo pairs, 1699 focused\nStandalone Vulkan tracking complete";
  expect(() => trackingStatus(end, { profile: true })).toThrow("Missing 90 Hz");
  const metrics = "Profile presentation GPU per eye ms p95=0.41";
  const success = metrics + "\nProfile 90 Hz check passed\n" + end;
  expect(trackingStatus(success, { profile: true }).complete).toContain(metrics);
  expect(() => trackingStatus(metrics + "\nStandalone Vulkan tracking failed: samples", { profile: true }))
    .toThrow(metrics);
});

test("profile reports compositor samples separately and tolerates unavailable counters", () => {
  const end = "Profile 90 Hz check passed\n1700 stereo pairs, 1699 focused\nStandalone Vulkan tracking complete";
  expect(trackingStatus(end, { profile: true }).complete).toContain("VrApi samples unavailable");
  const log = [
    "FPS=87/90,Prd=12ms,Tear=2,Early=0,Stale=8,Stale2/5/10/max=2/0/0/2",
    "FPS=90/90,Tear=0,Stale=1,App=1.1ms",
    "FPS=90/90,Tear=9",
    end,
  ].join("\r\n");
  expect(trackingStatus(log, { profile: true }).complete).toContain("2 retained samples, 9 stale frames, 2 tears");
});

test("the multiview launcher rejects a completed two-pass run", () => {
  const log = "1700 stereo pairs, 1699 focused\nProfile 90 Hz check passed\nStandalone Vulkan tracking complete";
  expect(() => trackingStatus(log, { profile: true, multiview: true })).toThrow("Expected multiview");
  expect(trackingStatus("Tracking mode Multiview\n" + log, { profile: true, multiview: true }).complete).toBeTruthy();
});

test("direct mode refuses a copied frame or a stale presentation timing", () => {
  const done = "1700 stereo pairs, 1699 focused\nTracking mode Multiview\nProfile 90 Hz check passed\nStandalone Vulkan tracking complete";
  const check = log => trackingStatus(log, { profile: true, multiview: true, direct: true });
  expect(() => check(done)).toThrow("direct swapchain");
  const direct = "Tracking output direct\n" + done;
  expect(() => check("Profile presentation GPU per pair ms p95=0.3\n" + direct)).toThrow("direct swapchain");
  expect(check(direct).complete).toContain("Tracking output direct");
});

test("fixed foveation requires the completed density map path", () => {
  const done = "1700 stereo pairs, 1699 focused\nTracking mode Multiview\nTracking output direct\nStandalone Vulkan tracking complete";
  const fixed = "Vulkan fixed foveation medium complete\n" + done;
  const check = log => trackingStatus(log, { multiview: true, direct: true, foveated: true });
  expect(() => check("Vulkan fixed medium maps 3 at 60x64\n" + done)).toThrow("foveation");
  expect(check(fixed.replaceAll("\n", "\r\n")).complete).toContain("fixed foveation medium complete");
  expect(check(fixed).complete).toContain("fixed foveation medium complete");
  expect(() => trackingStatus(fixed, { multiview: true, direct: true })).toThrow("foveation");
});

test("the compositor reports observed levels separately from the requested profile", () => {
  const log = [
    "FPS=1/90,Tear=0,Stale=0,Fov=0",
    "FPS=90/90,Tear=0,Stale=0,Fov=2",
    "FPS=90/90,Tear=0,Stale=0,Fov=2",
    "1700 stereo pairs, 1699 focused",
    "Tracking mode Multiview",
    "Tracking output direct",
    "Vulkan fixed foveation medium complete",
    "Profile 90 Hz check passed",
    "Standalone Vulkan tracking complete",
  ].join("\n");
  expect(trackingStatus(log, { profile: true, multiview: true, direct: true, foveated: true }).complete).toContain("Fov=0 in 1, Fov=2 in 2");
});

test("a 4x resolve requires matching output and profile evidence", () => {
  const run = "1700 stereo pairs, 1699 focused\nTracking output direct\nProfile 90 Hz check passed\nStandalone Vulkan tracking complete";
  const resolve = "Tracking resolve 4x\n" + run;
  const check = log => trackingStatus(log, { profile: true, direct: true, msaa4: true });
  expect(() => check(run)).toThrow("MSAA");
  expect(() => check("Profile eyes 64x64 64x64 1x\n" + resolve)).toThrow("MSAA");
  expect(() => trackingStatus(resolve, { direct: true })).toThrow("MSAA");
  expect(check("Profile eyes 64x64 64x64 4x\n" + resolve).complete).toContain("Tracking resolve 4x");
});
