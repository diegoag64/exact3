import { describe, expect, test } from "bun:test";
import { createOAuthSession, fetchGrantAdmits, parseGrants, pkceS256Challenge } from "./oauth.mjs";

const RFC7636_VERIFIER = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const RFC7636_CHALLENGE = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

describe("@exact/oauth web adapter", () => {
  test("generates CSPRNG verifier/state automatically, hands codeVerifier to redemption, coalesces refresh, and clears on signOut/destroy", async () => {
    expect(await pkceS256Challenge(RFC7636_VERIFIER)).toBe(RFC7636_CHALLENGE);

    let refreshCalls = 0;
    let revokedTokens = [];
    let releaseRefresh;
    let observedSignIn = null;
    const transport = {
      async signIn({ codeChallenge, codeVerifier, state }) {
        observedSignIn = { codeChallenge, codeVerifier, state };
        expect(codeVerifier.length).toBe(43);
        expect(state.length).toBe(43);
        expect(codeVerifier).not.toBe(state);
        expect(await pkceS256Challenge(codeVerifier)).toBe(codeChallenge);
        return {
          accessToken: "acc-1",
          refreshToken: "rt-1",
          expiresAtSecs: 1_700_003_600,
          returnedState: state,
        };
      },
      async refresh({ refreshToken }) {
        refreshCalls += 1;
        await new Promise((r) => {
          releaseRefresh = r;
        });
        return {
          accessToken: `acc-rot-${refreshCalls}`,
          refreshToken: `${refreshToken}-next`,
          expiresAtSecs: 1_700_007_200,
        };
      },
      async revoke({ token }) {
        revokedTokens.push(token);
      },
    };

    const session = createOAuthSession({ transport });
    // Caller only passes { issuer }; adapter generates CSPRNG codeVerifier & state automatically.
    const initial = await session.signIn({ issuer: "https://idp.exact.example" });
    expect(initial.accessToken).toBe("acc-1");
    expect(observedSignIn).not.toBeNull();
    expect(session.getRotationEpoch()).toBe(1);

    // Fire 3 concurrent refreshes: single-flight MUST invoke transport.refresh only ONCE.
    const p1 = session.refresh();
    const p2 = session.refresh();
    const p3 = session.refresh();
    releaseRefresh();
    const [r1, r2, r3] = await Promise.all([p1, p2, p3]);
    expect(refreshCalls).toBe(1);
    expect(r1).toEqual(r2);
    expect(r2).toEqual(r3);
    expect(r1.accessToken).toBe("acc-rot-1");
    expect(session.getRotationEpoch()).toBe(2);

    await session.signOut();
    expect(revokedTokens).toEqual(["rt-1-next"]);
    await expect(session.refresh()).rejects.toMatchObject({ code: "NoRefreshToken" });

    session.destroy();
    await expect(session.refresh()).rejects.toMatchObject({ code: "SESSION_DESTROYED" });
  });

  test("seeded: in-flight refresh completing after signOut CANNOT resurrect credentials (authEpoch fence)", async () => {
    let releaseSlowRefresh;
    const session = createOAuthSession({
      transport: {
        async signIn({ state }) {
          return {
            accessToken: "acc-init",
            refreshToken: "rt-init",
            expiresAtSecs: 1_700_003_600,
            returnedState: state,
          };
        },
        async refresh() {
          await new Promise((r) => {
            releaseSlowRefresh = r;
          });
          return {
            accessToken: "acc-resurrected",
            refreshToken: "rt-resurrected",
            expiresAtSecs: 1_700_099_999,
          };
        },
        async revoke() {},
      },
    });

    await session.signIn({ issuer: "https://idp.exact.example" });
    const epochBefore = session.getRotationEpoch();

    // Start slow refresh, then signOut BEFORE it resolves.
    const inFlight = session.refresh();
    await session.signOut();
    releaseSlowRefresh();

    await expect(inFlight).rejects.toMatchObject({ code: "AuthEpochStale" });
    // Tokens MUST NOT be resurrected!
    expect(session.getRotationEpoch()).toBe(epochBefore);
    await expect(session.refresh()).rejects.toMatchObject({ code: "NoRefreshToken" });
    session.destroy();
  });

  test("seeded: missing or mismatched returnedState and invalid PKCE verifier are refused and two sessions stay isolated", async () => {
    await expect(pkceS256Challenge("too-short")).rejects.toMatchObject({ code: "InvalidPkce" });

    const sMissingState = createOAuthSession({
      transport: {
        async signIn() {
          // Omitting returnedState MUST fail closed with StateMismatch!
          return { accessToken: "a", refreshToken: "ra", expiresAtSecs: 100 };
        },
        async refresh() {
          throw new Error("unused");
        },
      },
    });
    await expect(
      sMissingState.signIn({ issuer: "https://idp.exact.example" })
    ).rejects.toMatchObject({ code: "StateMismatch" });

    const sA = createOAuthSession({
      transport: {
        async signIn() {
          return { accessToken: "a", refreshToken: "ra", expiresAtSecs: 100, returnedState: "wrong" };
        },
        async refresh() {
          throw new Error("unused");
        },
      },
    });
    const sB = createOAuthSession({
      transport: {
        async signIn({ state }) {
          return { accessToken: "b", refreshToken: "rb", expiresAtSecs: 200, returnedState: state };
        },
        async refresh() {
          return { accessToken: "b2", refreshToken: "rb2", expiresAtSecs: 300 };
        },
      },
    });

    await expect(
      sA.signIn({ issuer: "https://idp.exact.example", state: "expected" })
    ).rejects.toMatchObject({ code: "StateMismatch" });

    // A caller-supplied state or verifier is ignored: the adapter mints both.
    const b1 = await sB.signIn({
      issuer: "https://idp.exact.example",
      codeVerifier: RFC7636_VERIFIER,
      state: "",
    });
    expect(b1.accessToken).toBe("b");
    sA.destroy();
    expect((await sB.refresh()).accessToken).toBe("b2");
    sB.destroy();
  });

  test("caller-supplied state and verifier never reach the transport", async () => {
    let seen = null;
    const s = createOAuthSession({
      transport: {
        async signIn(req) {
          seen = req;
          return { accessToken: "a", refreshToken: "r", expiresAtSecs: 1, returnedState: req.state };
        },
        async refresh() {
          throw new Error("unused");
        },
      },
    });
    await s.signIn({ issuer: "https://idp.exact.example", state: "", codeVerifier: RFC7636_VERIFIER });
    expect(seen.state.length).toBe(43);
    expect(seen.codeVerifier).not.toBe(RFC7636_VERIFIER);
    s.destroy();
  });

  test("seeded: a delayed signIn resolving after signOut cannot commit (authEpoch advanced at signIn start)", async () => {
    let releaseSignIn;
    const session = createOAuthSession({
      transport: {
        async signIn({ state }) {
          await new Promise((r) => {
            releaseSignIn = r;
          });
          return { accessToken: "late", refreshToken: "rt-late", expiresAtSecs: 1, returnedState: state };
        },
        async refresh() {
          return { accessToken: "x", refreshToken: "y", expiresAtSecs: 2 };
        },
        async revoke() {},
      },
    });
    const epoch0 = session.getAuthEpoch();
    const pending = session.signIn({ issuer: "https://idp.exact.example" });
    expect(session.getAuthEpoch()).toBe(epoch0 + 1);
    while (!releaseSignIn) await new Promise((r) => setTimeout(r, 0));
    await session.signOut();
    releaseSignIn();
    await expect(pending).rejects.toMatchObject({ code: "AuthEpochStale" });
    await expect(session.refresh()).rejects.toMatchObject({ code: "NoRefreshToken" });
    session.destroy();
  });

  test("seeded: starting signIn supersedes an in-flight refresh", async () => {
    let releaseRefresh;
    let signIns = 0;
    const session = createOAuthSession({
      transport: {
        async signIn({ state }) {
          signIns += 1;
          return { accessToken: `a${signIns}`, refreshToken: `rt${signIns}`, expiresAtSecs: 1, returnedState: state };
        },
        async refresh() {
          await new Promise((r) => {
            releaseRefresh = r;
          });
          return { accessToken: "stale", refreshToken: "rt-stale", expiresAtSecs: 2 };
        },
      },
    });
    await session.signIn({ issuer: "https://idp.exact.example" });
    const inFlight = session.refresh();
    const second = session.signIn({ issuer: "https://idp.exact.example" });
    releaseRefresh();
    await expect(inFlight).rejects.toMatchObject({ code: "AuthEpochStale" });
    expect((await second).accessToken).toBe("a2");
    session.destroy();
  });

  test("grants parse from grant lines, arrays of lines, and structured objects", () => {
    const text = "net.fetch https://idp.test\nauth.callback https://app.test/cb\nsecret.keep k";
    expect(parseGrants(text)).toEqual({ fetch: ["https://idp.test"], callbacks: ["https://app.test/cb"] });
    expect(parseGrants(text.split("\n"))).toEqual(parseGrants(text));
    expect(parseGrants({ origins: ["https://idp.test"], callbacks: ["https://app.test/cb"] })).toEqual(
      parseGrants(text)
    );
  });
});

// A fake browser for the default transport: records every fetch and popup, and lets a test
// deliver the shipped callback page's `{ type: "exact-auth", url }` message from the popup, or
// on the same-origin channel. `fetchMode: "stall"` holds every fetch until its signal aborts.
function fakeBrowser({ reply = "callback", fetchMode = "ok" } = {}) {
  const calls = [];
  const opened = [];
  const popups = [];
  const listeners = new Set();
  const channels = [];
  class Channel {
    constructor(name) {
      this.name = name;
      this.listeners = new Set();
      this.closed = false;
      channels.push(this);
    }
    addEventListener(type, fn) {
      if (type === "message") this.listeners.add(fn);
    }
    removeEventListener(type, fn) {
      this.listeners.delete(fn);
    }
    close() {
      this.closed = true;
    }
  }
  const win = {
    open(url) {
      opened.push(url);
      const popup = { closed: false, close() { this.closed = true; } };
      popups.push(popup);
      const state = new URL(url).searchParams.get("state");
      if (reply === "callback") {
        queueMicrotask(() => win.deliver(`https://app.test/cb?code=c-1&state=${state}`));
      } else if (reply === "wrong-state") {
        queueMicrotask(() => win.deliver("https://app.test/cb?code=c-1&state=forged"));
      } else if (reply === "wrong-callback") {
        queueMicrotask(() => win.deliver(`https://app.test/other?code=c-1&state=${state}`));
      }
      return popup;
    },
    addEventListener(type, fn) {
      if (type === "message") listeners.add(fn);
    },
    removeEventListener(type, fn) {
      listeners.delete(fn);
    },
    deliver(url, { origin = "https://app.test", source = popups.at(-1) } = {}) {
      for (const fn of [...listeners]) fn({ origin, source, data: { type: "exact-auth", url } });
    },
    broadcast(url) {
      for (const ch of channels.filter((c) => !c.closed)) {
        for (const fn of [...ch.listeners]) fn({ data: { type: "exact-auth", url } });
      }
    },
    lastState: () => new URL(opened.at(-1)).searchParams.get("state"),
    listenerCount: () => listeners.size,
  };
  const fetch = (url, init) => {
    calls.push({ url: String(url), init });
    if (fetchMode === "stall") return new Promise(() => {});
    return Promise.resolve({
      ok: true,
      status: 200,
      async json() {
        return { access_token: "acc", refresh_token: "rt-1", expires_in: 60 };
      },
    });
  };
  return { win, fetch, calls, opened, popups, channels, Channel };
}

const tick = () => new Promise((r) => setTimeout(r, 0));

// Rejects with `NotSettled` if `promise` has not settled within `ms`.
function within(promise, ms = 1000) {
  let timer;
  const late = new Promise((_, reject) => {
    timer = setTimeout(() => reject(Object.assign(new Error("not settled"), { code: "NotSettled" })), ms);
  });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
}

const GRANTED = "net.fetch https://idp.test\nauth.callback https://app.test/cb";

function defaultSession(browser, config = {}, grants = GRANTED, extra = {}) {
  return createOAuthSession({
    window: browser.win,
    fetch: browser.fetch,
    BroadcastChannel: null,
    grants,
    ...extra,
    config: {
      clientId: "client",
      redirectUri: "https://app.test/cb",
      authorizationEndpoint: "https://idp.test/authorize",
      tokenEndpoint: "https://idp.test/token",
      revocationEndpoint: "https://idp.test/revoke",
      ...config,
    },
  });
}

describe("@exact/oauth default browser transport", () => {
  test("handles the shipped exact-auth callback message and posts with redirects refused", async () => {
    const b = fakeBrowser();
    const s = defaultSession(b, {}, GRANTED.split("\n"));
    const out = await s.signIn({ issuer: "https://idp.test" });
    expect(out.accessToken).toBe("acc");
    expect(b.calls.length).toBe(1);
    expect(b.calls[0].url).toBe("https://idp.test/token");
    expect(b.calls[0].init.redirect).toBe("error");
    const body = new URLSearchParams(b.calls[0].init.body);
    expect(body.get("code")).toBe("c-1");
    const challenge = new URL(b.opened[0]).searchParams.get("code_challenge");
    expect(await pkceS256Challenge(body.get("code_verifier"))).toBe(challenge);
    expect(b.win.listenerCount()).toBe(0);

    await s.refresh();
    await s.signOut();
    expect(b.calls.map((c) => c.url)).toEqual([
      "https://idp.test/token",
      "https://idp.test/token",
      "https://idp.test/revoke",
    ]);
    expect(b.calls.every((c) => c.init.redirect === "error")).toBe(true);
    s.destroy();
  });

  test("seeded: an ungranted token endpoint receives zero requests and no popup opens", async () => {
    const b = fakeBrowser();
    const s = defaultSession(b, { tokenEndpoint: "https://evil.test/token" });
    await expect(s.signIn({ issuer: "https://idp.test" })).rejects.toMatchObject({
      code: "UngrantedOrigin",
    });
    expect(b.calls.length).toBe(0);
    expect(b.opened.length).toBe(0);
    s.destroy();
  });

  test("seeded: userinfo spoofing and an ungranted callback are refused before any request", async () => {
    const b = fakeBrowser();
    const spoof = defaultSession(b, { tokenEndpoint: "https://idp.test@evil.test/token" });
    await expect(spoof.signIn({ issuer: "https://idp.test" })).rejects.toMatchObject({
      code: "InvalidUrl",
    });
    const noCallback = defaultSession(b, {}, "net.fetch https://idp.test");
    await expect(noCallback.signIn({ issuer: "https://idp.test" })).rejects.toMatchObject({
      code: "GrantDenied",
    });
    expect(b.calls.length).toBe(0);
    expect(b.opened.length).toBe(0);
  });

  test("seeded: a forged state or a foreign callback path sends no token POST", async () => {
    for (const [reply, code] of [
      ["wrong-state", "StateMismatch"],
      ["wrong-callback", "CallbackMismatch"],
    ]) {
      const b = fakeBrowser({ reply });
      const s = defaultSession(b);
      await expect(s.signIn({ issuer: "https://idp.test" })).rejects.toMatchObject({ code });
      expect(b.calls.length).toBe(0);
      s.destroy();
    }
  });

  test("seeded: ungranted refresh and revocation endpoints receive zero requests", async () => {
    const b = fakeBrowser();
    const s = defaultSession(b, { revocationEndpoint: "https://evil.test/revoke" });
    await s.signIn({ issuer: "https://idp.test" });
    await expect(s.signOut()).rejects.toMatchObject({ code: "UngrantedOrigin" });
    expect(b.calls.map((c) => c.url)).toEqual(["https://idp.test/token"]);

    // A stored refresh token never reaches a token endpoint that is no longer granted.
    const tokenUrl = new URL("https://idp.test/token");
    const b2 = fakeBrowser();
    const s2 = defaultSession(b2, { tokenEndpoint: tokenUrl }, {
      origins: ["https://idp.test"],
      callbacks: ["https://app.test/cb"],
    });
    await s2.signIn({ issuer: "https://idp.test" });
    tokenUrl.host = "evil.test";
    await expect(s2.refresh()).rejects.toMatchObject({ code: "UngrantedOrigin" });
    expect(b2.calls.map((c) => c.url)).toEqual(["https://idp.test/token"]);
    expect(b2.calls.some((c) => c.url.includes("evil.test"))).toBe(false);
    s.destroy();
    s2.destroy();
  });

  test("seeded: a grant carrying userinfo admits nothing", async () => {
    expect(fetchGrantAdmits("https://idp.test", new URL("https://idp.test/token"))).toBe(true);
    for (const grant of ["https://user@idp.test", "https://user:pw@idp.test", "https://*.idp@test"]) {
      expect(fetchGrantAdmits(grant, new URL("https://idp.test/token"))).toBe(false);
    }
    const b = fakeBrowser();
    const s = defaultSession(b, {}, "net.fetch https://user@idp.test\nauth.callback https://app.test/cb");
    await expect(s.signIn({ issuer: "https://idp.test" })).rejects.toMatchObject({
      code: "UngrantedOrigin",
    });
    expect(b.calls.length).toBe(0);
    expect(b.opened.length).toBe(0);
    s.destroy();
  });

  test("seeded: the token POST goes to the validated host even if the URL object changes", async () => {
    const tokenUrl = new URL("https://idp.test/token");
    const b = fakeBrowser({ reply: "none" });
    const s = defaultSession(b, { tokenEndpoint: tokenUrl });
    const pending = s.signIn({ issuer: "https://idp.test" });
    while (b.opened.length === 0) await tick();
    tokenUrl.host = "evil.test";
    b.win.deliver(`https://app.test/cb?code=c-1&state=${b.win.lastState()}`);
    expect((await pending).accessToken).toBe("acc");
    expect(b.calls.map((c) => c.url)).toEqual(["https://idp.test/token"]);
    s.destroy();
  });

  test("a pending sign-in settles on cancelActive, destroy and timeout", async () => {
    const b = fakeBrowser({ reply: "none" });
    const s = defaultSession(b);
    const p1 = s.signIn({ issuer: "https://idp.test" });
    await new Promise((r) => setTimeout(r, 0));
    expect(s.cancelActive()).toBe(true);
    await expect(p1).rejects.toMatchObject({ code: "Cancelled" });

    const p2 = s.signIn({ issuer: "https://idp.test" });
    await new Promise((r) => setTimeout(r, 0));
    s.destroy();
    await expect(p2).rejects.toMatchObject({ code: "SESSION_DESTROYED" });

    const t = defaultSession(fakeBrowser({ reply: "none" }), { timeoutMs: 5 });
    await expect(t.signIn({ issuer: "https://idp.test" })).rejects.toMatchObject({ code: "Cancelled" });
    expect(b.calls.length).toBe(0);
    expect(b.win.listenerCount()).toBe(0);
    t.destroy();
  });
});

describe("@exact/oauth sign-in lifecycle", () => {
  test("seeded: destroy, cancel or timeout during the PKCE digest opens no popup and frees the slot", async () => {
    for (const stop of ["destroy", "cancel", "timeout"]) {
      // The first digest stalls; later ones are real.
      let releaseDigest;
      let digests = 0;
      const subtle = {
        digest: (alg, data) =>
          digests++ === 0
            ? new Promise((r) => {
                releaseDigest = () => r(new Uint8Array(32).buffer);
              })
            : crypto.subtle.digest(alg, data),
      };
      const b = fakeBrowser();
      const s = defaultSession(b, stop === "timeout" ? { timeoutMs: 20 } : {}, GRANTED, { subtle });
      const pending = s.signIn({ issuer: "https://idp.test" });
      if (stop === "destroy") s.destroy();
      if (stop === "cancel") expect(s.cancelActive()).toBe(true);
      await expect(within(pending)).rejects.toMatchObject({
        code: stop === "destroy" ? "SESSION_DESTROYED" : "Cancelled",
      });
      releaseDigest();
      await tick();
      expect(b.opened.length).toBe(0);
      expect(b.calls.length).toBe(0);
      if (stop !== "destroy") {
        // A follow-up sign-in is admitted, not Busy, and completes.
        expect((await within(s.signIn({ issuer: "https://idp.test" }))).accessToken).toBe("acc");
        expect(b.opened.length).toBe(1);
        expect(b.calls.length).toBe(1);
      }
      s.destroy();
    }
  });

  test("seeded: cancelActive and timeout tell an injected transport to end its pending sign-in", async () => {
    for (const mode of ["cancel", "timeout"]) {
      let entered = 0;
      let inFlight = false;
      let finish = null;
      let transportSettled = false;
      const cancels = [];
      const transport = {
        signIn({ state }) {
          if (inFlight) {
            return Promise.reject(Object.assign(new Error("busy"), { code: "Busy" }));
          }
          entered += 1;
          if (entered > 1) {
            return Promise.resolve({ accessToken: "acc-2", refreshToken: "rt-2", returnedState: state });
          }
          inFlight = true;
          // The first sign-in ends only when the transport is cancelled.
          return new Promise((r) => {
            finish = r;
          }).then((v) => {
            inFlight = false;
            transportSettled = true;
            return v;
          });
        },
        cancel(err) {
          cancels.push(err?.code);
          const done = finish;
          finish = null;
          done?.({});
          return done !== null;
        },
      };
      const s = createOAuthSession({
        transport,
        ...(mode === "timeout" ? { timeoutMs: 20 } : {}),
      });
      const pending = s.signIn({ issuer: "https://idp.test" });
      while (entered === 0) await tick();
      expect(cancels).toEqual([]);
      if (mode === "cancel") {
        expect(s.cancelActive()).toBe(true);
      }
      await expect(within(pending)).rejects.toMatchObject({ code: "Cancelled" });
      await tick();
      expect(cancels).toEqual(["Cancelled"]);
      expect(transportSettled).toBe(true);
      expect((await s.signIn({ issuer: "https://idp.test" })).accessToken).toBe("acc-2");
      s.destroy();
    }
  });

  test("seeded: a cancel landing just after the transport resolves stores no token", async () => {
    let resolveSignIn = null;
    let sentState = null;
    const transport = {
      signIn({ state }) {
        sentState = state;
        return new Promise((r) => {
          resolveSignIn = r;
        });
      },
    };
    const s = createOAuthSession({ transport });
    const pending = s.signIn({ issuer: "https://idp.test" });
    while (resolveSignIn === null) await tick();
    resolveSignIn({ accessToken: "acc", refreshToken: "rt", expiresAtSecs: 1, returnedState: sentState });
    // One microtask: the resolution has passed the abort race, and the session has not resumed.
    await null;
    expect(s.cancelActive()).toBe(true);
    await expect(pending).rejects.toMatchObject({ code: "Cancelled" });
    expect(s.getRotationEpoch()).toBe(0);
    await expect(s.refresh()).rejects.toMatchObject({ code: "NoRefreshToken" });
    s.destroy();
  });

  test("seeded: cancel, destroy and timeout during a stalled token POST settle and abort it", async () => {
    for (const [stop, code] of [
      ["cancel", "Cancelled"],
      ["destroy", "SESSION_DESTROYED"],
      ["timeout", "Cancelled"],
    ]) {
      const b = fakeBrowser({ fetchMode: "stall" });
      const s = defaultSession(b, stop === "timeout" ? { timeoutMs: 20 } : {});
      const pending = s.signIn({ issuer: "https://idp.test" });
      while (b.calls.length === 0) await tick();
      if (stop === "cancel") expect(s.cancelActive()).toBe(true);
      if (stop === "destroy") s.destroy();
      await expect(within(pending)).rejects.toMatchObject({ code });
      expect(b.calls[0].init.signal.aborted).toBe(true);
      expect(b.calls.length).toBe(1);
      // The attempt released its slot.
      expect(s.cancelActive()).toBe(false);
      s.destroy();
    }
  });

  test("seeded: an overlapping signIn is Busy and the first still redeems its code", async () => {
    const b = fakeBrowser({ reply: "none" });
    const s = defaultSession(b);
    const first = s.signIn({ issuer: "https://idp.test" });
    while (b.opened.length === 0) await tick();
    const epoch = s.getAuthEpoch();
    await expect(s.signIn({ issuer: "https://idp.test" })).rejects.toMatchObject({ code: "Busy" });
    expect(s.getAuthEpoch()).toBe(epoch);
    expect(b.opened.length).toBe(1);
    b.win.deliver(`https://app.test/cb?code=c-1&state=${b.win.lastState()}`);
    expect((await first).accessToken).toBe("acc");
    expect(new URLSearchParams(b.calls[0].init.body).get("code")).toBe("c-1");
    // The tokens were stored: refresh uses them.
    await s.refresh();
    expect(new URLSearchParams(b.calls[1].init.body).get("refresh_token")).toBe("rt-1");
    s.destroy();
  });

  test("seeded: another tab's broadcast callback is ignored and this tab's own still lands", async () => {
    const b = fakeBrowser({ reply: "none" });
    const s = defaultSession(b, {}, GRANTED, { BroadcastChannel: b.Channel });
    const pending = s.signIn({ issuer: "https://idp.test" });
    while (b.opened.length === 0) await tick();
    // Another tab's sign-in completes first, with its own state.
    b.win.broadcast("https://app.test/cb?code=other-tab&state=another-tabs-state");
    // A message from a window that is not this attempt's popup is ignored too.
    b.win.deliver(`https://app.test/cb?code=stray&state=${b.win.lastState()}`, { source: {} });
    await tick();
    expect(b.popups[0].closed).toBe(false);
    expect(b.calls.length).toBe(0);
    b.win.broadcast(`https://app.test/cb?code=mine&state=${b.win.lastState()}`);
    expect((await pending).accessToken).toBe("acc");
    expect(new URLSearchParams(b.calls[0].init.body).get("code")).toBe("mine");
    expect(b.channels[0].closed).toBe(true);
    s.destroy();
  });
});
