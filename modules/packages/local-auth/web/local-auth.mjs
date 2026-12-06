// Explicit schema-declared Web refusal adapter for `@exact/local-auth`
// (LLP 1209.003 D1 row 4, LLP 1172.008 E7/E12).
// Mirrors `HostSupportTable` DeclaredRefusal for `Target::Web`: browsers do not expose
// OS local biometric/passcode unlock; use `@exact/passkeys` for browser user verification.

export const PACKAGE_ID = "@exact/local-auth";
export const TARGET = "web";
export const WEB_DECLARED_REFUSAL_REASON = "Use @exact/passkeys for browser user verification.";
export const WEB_DECLARED_REFUSAL_REMEDY =
  "Use @exact/passkeys (WebAuthn userVerification: 'required') on web, or run on iOS/macOS/Android/Windows.";

export class DeclaredRefusalError extends Error {
  constructor(operation) {
    super(
      `${PACKAGE_ID}.${operation} refused on ${TARGET}: ${WEB_DECLARED_REFUSAL_REASON} Remedy: ${WEB_DECLARED_REFUSAL_REMEDY}`
    );
    this.name = "DeclaredRefusalError";
    this.code = "DECLARED_REFUSAL";
    this.packageId = PACKAGE_ID;
    this.target = TARGET;
    this.operation = operation;
    this.reason = WEB_DECLARED_REFUSAL_REASON;
    this.remedy = WEB_DECLARED_REFUSAL_REMEDY;
  }
}

/**
 * Creates a session-scoped web adapter that mirrors the schema's `DeclaredRefusal` for `web`.
 */
export function createLocalAuthSession() {
  let destroyed = false;

  return {
    packageId: PACKAGE_ID,
    target: TARGET,

    availability(slice = "core") {
      return {
        packageId: PACKAGE_ID,
        slice,
        target: TARGET,
        declaredSupport: "declared-refusal",
        reason: WEB_DECLARED_REFUSAL_REASON,
        remedy: WEB_DECLARED_REFUSAL_REMEDY,
        callable: false,
      };
    },

    async canAuthenticate() {
      throw new DeclaredRefusalError("canAuthenticate");
    },

    async authenticate() {
      throw new DeclaredRefusalError("authenticate");
    },

    destroy() {
      destroyed = true;
    },

    dispose() {
      this.destroy();
    },

    isDestroyed() {
      return destroyed;
    },
  };
}

/** Web host module-loader entrypoint (`host/web-js/build.mjs`). */
export function implementation() {
  return createLocalAuthSession();
}
