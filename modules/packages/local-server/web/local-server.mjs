// Explicit schema-declared Web refusal adapter for `@exact/local-server`
// (LLP 1172.008 E7/E12, LLP 1209.003 D1 row 5).
// Matches `HostSupportTable` DeclaredRefusal for `Target::Web`: browsers cannot open
// local listening TCP or Unix sockets, and the web target refuses cleanly with a remedy.

export const PACKAGE_ID = "@exact/local-server";
export const TARGET = "web";
export const WEB_DECLARED_REFUSAL_REASON = "local socket listening is unavailable on web";
export const WEB_DECLARED_REFUSAL_REMEDY =
  "Use browser redirect URIs (window.location.origin) for web OAuth flows, or run on iOS/Android/desktop.";

export class DeclaredRefusalError extends Error {
  constructor(operation) {
    super(
      `${PACKAGE_ID}.${operation} refused on ${TARGET}: ${WEB_DECLARED_REFUSAL_REASON}. Remedy: ${WEB_DECLARED_REFUSAL_REMEDY}`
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
 * The web implementation the host loads (`host/web-js/modules.js`): one session's adapter.
 * Every operation refuses with the schema's declared refusal for `web`.
 */
export function implementation(_context) {
  return createLocalServerSession();
}

/**
 * Creates a session-scoped web adapter that mirrors the schema's `DeclaredRefusal` for `web`.
 */
export function createLocalServerSession() {
  let destroyed = false;

  return {
    packageId: PACKAGE_ID,
    target: TARGET,

    availability(slice = "loopback") {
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

    async bindLoopback() {
      throw new DeclaredRefusalError("bindLoopback");
    },

    async bindUnixSocket() {
      throw new DeclaredRefusalError("bindUnixSocket");
    },

    async closeListener() {
      throw new DeclaredRefusalError("closeListener");
    },

    destroy() {
      destroyed = true;
    },

    isDestroyed() {
      return destroyed;
    },
  };
}
