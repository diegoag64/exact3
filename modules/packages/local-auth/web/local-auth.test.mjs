import { describe, expect, test } from "bun:test";
import {
  createLocalAuthSession,
  DeclaredRefusalError,
  PACKAGE_ID,
  WEB_DECLARED_REFUSAL_REASON,
} from "./local-auth.mjs";

describe("@exact/local-auth web declared refusal", () => {
  test("reports schema-declared refusal and refuses local-auth operations with remedy", async () => {
    const session = createLocalAuthSession();
    const avail = session.availability("core");
    expect(avail.packageId).toBe(PACKAGE_ID);
    expect(avail.declaredSupport).toBe("declared-refusal");
    expect(avail.reason).toBe(WEB_DECLARED_REFUSAL_REASON);
    expect(avail.callable).toBe(false);
    expect(avail.remedy).toContain("@exact/passkeys");

    await expect(session.canAuthenticate()).rejects.toBeInstanceOf(DeclaredRefusalError);
    await expect(session.authenticate("Unlock notes")).rejects.toMatchObject({
      code: "DECLARED_REFUSAL",
      reason: WEB_DECLARED_REFUSAL_REASON,
    });

    session.destroy();
    expect(session.isDestroyed()).toBe(true);
  });

  test("seeded: two sessions stay isolated and never claim callable web support", () => {
    const a = createLocalAuthSession();
    const b = createLocalAuthSession();
    a.destroy();
    expect(a.isDestroyed()).toBe(true);
    expect(b.isDestroyed()).toBe(false);
    expect(b.availability("core").callable).toBe(false);
    b.destroy();
  });
});
