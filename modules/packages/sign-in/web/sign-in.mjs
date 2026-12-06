// Combined Web entrypoint for `@exact/sign-in` composing the standalone P9 `apple.mjs`
// and `google.mjs` slices (LLP 1209.003 D1 row 3, LLP 1172.008 E2/E3/E7/E12).
// Single-slice apps import `./apple.mjs` or `./google.mjs` directly so unused provider
// code is never loaded (P9).

import { createAppleSignInSession, hashNonceSha256Hex, decodeJwtPayload } from "./apple.mjs";
import { createGoogleSignInSession } from "./google.mjs";

export const PACKAGE_ID = "@exact/sign-in";
export { hashNonceSha256Hex, decodeJwtPayload, createAppleSignInSession, createGoogleSignInSession };

function makeError(code, message) {
  const err = new Error(message);
  err.code = code;
  return err;
}

/**
 * Creates a combined session-scoped `@exact/sign-in` web host adapter delegating to
 * both `apple` and `google` slices with shared single-sheet concurrency exclusion.
 */
export function createSignInSession(context = {}) {
  const apple = createAppleSignInSession(context);
  const google = createGoogleSignInSession(context);
  let destroyed = false;
  let activeProvider = null;

  function ensureAlive() {
    if (destroyed) {
      throw makeError("SESSION_DESTROYED", `${PACKAGE_ID} session is destroyed`);
    }
  }

  return {
    packageId: PACKAGE_ID,

    async signInWithApple(opts) {
      ensureAlive();
      if (activeProvider !== null) {
        throw makeError("Busy", `${activeProvider} sign-in sheet already active`);
      }
      activeProvider = "apple";
      try {
        return await apple.signInWithApple(opts);
      } finally {
        activeProvider = null;
      }
    },

    async signInWithGoogle(opts) {
      ensureAlive();
      if (activeProvider !== null) {
        throw makeError("Busy", `${activeProvider} sign-in sheet already active`);
      }
      activeProvider = "google";
      try {
        return await google.signInWithGoogle(opts);
      } finally {
        activeProvider = null;
      }
    },

    async getAppleCredentialState(args) {
      ensureAlive();
      return apple.getAppleCredentialState(args);
    },

    revokeCredential(userId) {
      ensureAlive();
      apple.revokeCredential(userId);
    },

    destroy() {
      destroyed = true;
      activeProvider = null;
      apple.destroy();
      google.destroy();
    },

    dispose() {
      this.destroy();
    },

    isDestroyed() {
      return destroyed;
    },
  };
}

/** Web host module-loader entrypoint (`host/web-js/modules.js`). */
export function implementation(context = {}) {
  return createSignInSession(context);
}
