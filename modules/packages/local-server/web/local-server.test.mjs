import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import {
  createLocalServerSession,
  DeclaredRefusalError,
  implementation,
  PACKAGE_ID,
} from "./local-server.mjs";

// The schema's declared web refusal, as the registry exports it from `schema()`.
const declaration = JSON.parse(
  readFileSync(new URL("../../../registry/declarations/local-server.json", import.meta.url), "utf8"),
);
const DECLARED_WEB_REFUSAL = declaration.targetRefusals.web;

async function refusalOf(promise) {
  try {
    await promise;
  } catch (err) {
    return err;
  }
  return null;
}

/** The check: every operation and the availability answer refuse with the declared reason. */
async function refusalMismatches(session) {
  const wrong = [];
  const avail = session.availability("loopback");
  if (avail.reason !== DECLARED_WEB_REFUSAL || avail.callable !== false) {
    wrong.push(`availability ${JSON.stringify(avail)}`);
  }
  for (const [operation, call] of [
    ["bindLoopback", () => session.bindLoopback("127.0.0.1", 0)],
    ["bindUnixSocket", () => session.bindUnixSocket("/tmp/x.sock")],
    ["closeListener", () => session.closeListener(1)],
  ]) {
    const err = await refusalOf(call());
    if (
      !(err instanceof DeclaredRefusalError) ||
      err.code !== "DECLARED_REFUSAL" ||
      err.operation !== operation ||
      err.reason !== DECLARED_WEB_REFUSAL
    ) {
      wrong.push(`${operation}: ${err?.reason ?? "resolved"}`);
    }
  }
  return wrong;
}

describe("@exact/local-server web declared refusal", () => {
  test("the loaded implementation refuses every operation with the declared reason", async () => {
    expect(typeof DECLARED_WEB_REFUSAL).toBe("string");
    expect(DECLARED_WEB_REFUSAL.length).toBeGreaterThan(0);
    const session = implementation({ foreground: () => true, grants: "" });
    expect(session.packageId).toBe(PACKAGE_ID);
    expect(session.availability("loopback").remedy.length).toBeGreaterThan(10);
    expect(await refusalMismatches(session)).toEqual([]);
    session.destroy();
    expect(session.isDestroyed()).toBe(true);
  });

  test("two sessions are isolated and neither claims callable support", () => {
    const a = implementation({});
    const b = createLocalServerSession();
    a.destroy();
    expect(a.isDestroyed()).toBe(true);
    expect(b.isDestroyed()).toBe(false);
    expect(b.availability("ipc").callable).toBe(false);
    b.destroy();
  });

  // Seed: an adapter whose bind refuses with a reason that drifted from the schema's.
  test("seeded: a drifted refusal reason fails the declared-reason check", async () => {
    const drifted = {
      ...createLocalServerSession(),
      async bindLoopback() {
        const err = new DeclaredRefusalError("bindLoopback");
        err.reason = "listening is unavailable";
        throw err;
      },
    };
    expect(await refusalMismatches(drifted)).toEqual(["bindLoopback: listening is unavailable"]);
  });
});
