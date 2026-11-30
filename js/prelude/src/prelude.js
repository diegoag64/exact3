// Stateless v1 prelude installed into every fresh per-call context (LLP 1198 D3).
// Runs before user module code and before prototype hardening.
(function initExactV1Prelude(freezeIntrinsics) {
  "use strict";

  // Capture host callbacks in closure scope before removing them from globalThis.
  const hostConsole = globalThis.__exact_console;
  const hostRandomBytes = globalThis.__exact_random_bytes;
  const hostRandomUuid = globalThis.__exact_random_uuid;
  const hostShaDigest = globalThis.__exact_sha_digest;
  const hostUrlParse = globalThis.__exact_url_parse;
  delete globalThis.__exact_console;
  delete globalThis.__exact_random_bytes;
  delete globalThis.__exact_random_uuid;
  delete globalThis.__exact_sha_digest;
  delete globalThis.__exact_url_parse;

  const formatConsoleArg = (v) => {
    if (typeof v === "string") return v;
    if (v === null) return "null";
    if (v === undefined) return "undefined";
    if (typeof v === "object") {
      try {
        return JSON.stringify(v);
      } catch (_) {
        return String(v);
      }
    }
    return String(v);
  };

  const emitConsole = (level, args) => {
    const parts = [];
    for (let i = 0; i < args.length; i++) parts.push(formatConsoleArg(args[i]));
    hostConsole(level, parts.join(" "));
  };

  globalThis.console = {
    log(...args) { emitConsole("log", args); },
    info(...args) { emitConsole("info", args); },
    warn(...args) { emitConsole("warn", args); },
    error(...args) { emitConsole("error", args); },
  };

  if (typeof globalThis.DOMException !== "function") {
    class DOMException extends Error {
      constructor(message = "", name = "Error") {
        super(String(message));
        this.name = String(name);
      }
    }
    globalThis.DOMException = DOMException;
  }

  if (typeof globalThis.queueMicrotask !== "function") {
    globalThis.queueMicrotask = function queueMicrotask(callback) {
      if (typeof callback !== "function") {
        throw new TypeError("queueMicrotask requires a function");
      }
      Promise.resolve().then(callback);
    };
  }

  // ES2023 Array/TypedArray.prototype.toSorted shims (LLP 1198 D5)
  if (typeof Array.prototype.toSorted !== "function") {
    Object.defineProperty(Array.prototype, "toSorted", {
      value: function toSorted(compareFn) {
        if (compareFn !== undefined && typeof compareFn !== "function") {
          throw new TypeError("toSorted comparator must be a function");
        }
        const copy = Array.prototype.slice.call(this);
        return compareFn === undefined ? copy.sort() : copy.sort(compareFn);
      },
      writable: true,
      enumerable: false,
      configurable: true,
    });
  }
  const __typedArrayProto = Object.getPrototypeOf(Uint8Array.prototype);
  if (__typedArrayProto && typeof __typedArrayProto.toSorted !== "function") {
    Object.defineProperty(__typedArrayProto, "toSorted", {
      value: function toSorted(compareFn) {
        if (compareFn !== undefined && typeof compareFn !== "function") {
          throw new TypeError("toSorted comparator must be a function");
        }
        const copy = new this.constructor(this);
        return compareFn === undefined ? copy.sort() : copy.sort(compareFn);
      },
      writable: true,
      enumerable: false,
      configurable: true,
    });
  }

  // UTF-8 TextEncoder / TextDecoder
  class TextEncoder {
    get encoding() { return "utf-8"; }
    encode(input = "") {
      const str = String(input);
      const out = [];
      for (let i = 0; i < str.length; i++) {
        let cp = str.charCodeAt(i);
        if (cp >= 0xd800 && cp <= 0xdbff && i + 1 < str.length) {
          const lo = str.charCodeAt(i + 1);
          if (lo >= 0xdc00 && lo <= 0xdfff) {
            cp = 0x10000 + ((cp - 0xd800) << 10) + (lo - 0xdc00);
            i++;
          } else {
            cp = 0xfffd;
          }
        } else if (cp >= 0xd800 && cp <= 0xdfff) {
          cp = 0xfffd;
        }
        if (cp <= 0x7f) {
          out.push(cp);
        } else if (cp <= 0x7ff) {
          out.push(0xc0 | (cp >> 6), 0x80 | (cp & 0x3f));
        } else if (cp <= 0xffff) {
          out.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
        } else {
          out.push(
            0xf0 | (cp >> 18),
            0x80 | ((cp >> 12) & 0x3f),
            0x80 | ((cp >> 6) & 0x3f),
            0x80 | (cp & 0x3f),
          );
        }
      }
      return new Uint8Array(out);
    }
  }

  class TextDecoder {
    constructor(label = "utf-8", options = {}) {
      const norm = String(label).trim().toLowerCase();
      if (norm !== "utf-8" && norm !== "utf8") {
        throw new RangeError(`unsupported encoding: ${label}`);
      }
      this._fatal = Boolean(options && options.fatal);
      this._ignoreBOM = Boolean(options && options.ignoreBOM);
    }
    get encoding() { return "utf-8"; }
    get fatal() { return this._fatal; }
    get ignoreBOM() { return this._ignoreBOM; }
    decode(input) {
      if (input === undefined || input === null) return "";
      let bytes;
      if (input instanceof ArrayBuffer) {
        bytes = new Uint8Array(input);
      } else if (ArrayBuffer.isView(input)) {
        bytes = new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
      } else {
        throw new TypeError("TextDecoder.decode requires an ArrayBuffer or view");
      }
      let i = 0;
      if (!this._ignoreBOM && bytes.length >= 3 && bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) {
        i = 3;
      }
      let out = "";
      while (i < bytes.length) {
        const b0 = bytes[i++];
        if (b0 <= 0x7f) {
          out += String.fromCharCode(b0);
        } else if (b0 >= 0xc2 && b0 <= 0xdf && i < bytes.length && (bytes[i] & 0xc0) === 0x80) {
          out += String.fromCharCode(((b0 & 0x1f) << 6) | (bytes[i++] & 0x3f));
        } else if (b0 >= 0xe0 && b0 <= 0xef && i + 1 < bytes.length && (bytes[i] & 0xc0) === 0x80 && (bytes[i + 1] & 0xc0) === 0x80) {
          const cp = ((b0 & 0x0f) << 12) | ((bytes[i] & 0x3f) << 6) | (bytes[i + 1] & 0x3f);
          if (cp < 0x800 || (cp >= 0xd800 && cp <= 0xdfff)) {
            if (this._fatal) throw new TypeError("invalid UTF-8 sequence");
            out += "\ufffd";
          } else {
            out += String.fromCharCode(cp);
          }
          i += 2;
        } else if (b0 >= 0xf0 && b0 <= 0xf4 && i + 2 < bytes.length && (bytes[i] & 0xc0) === 0x80 && (bytes[i + 1] & 0xc0) === 0x80 && (bytes[i + 2] & 0xc0) === 0x80) {
          const cp = ((b0 & 0x07) << 18) | ((bytes[i] & 0x3f) << 12) | ((bytes[i + 1] & 0x3f) << 6) | (bytes[i + 2] & 0x3f);
          if (cp < 0x10000 || cp > 0x10ffff) {
            if (this._fatal) throw new TypeError("invalid UTF-8 sequence");
            out += "\ufffd";
          } else {
            const u = cp - 0x10000;
            out += String.fromCharCode(0xd800 | (u >> 10), 0xdc00 | (u & 0x3ff));
          }
          i += 3;
        } else {
          if (this._fatal) throw new TypeError("invalid UTF-8 sequence");
          out += "\ufffd";
        }
      }
      return out;
    }
  }
  globalThis.TextEncoder = TextEncoder;
  globalThis.TextDecoder = TextDecoder;

  // structuredClone
  function cloneValue(val, seen) {
    if (val === null || typeof val !== "object") {
      if (typeof val === "function" || typeof val === "symbol") {
        throw new DOMException("value cannot be cloned", "DataCloneError");
      }
      return val;
    }
    if (seen.has(val)) return seen.get(val);
    if (val instanceof Date) return new Date(val.getTime());
    if (val instanceof RegExp) return new RegExp(val.source, val.flags);
    if (val instanceof ArrayBuffer) return val.slice(0);
    if (ArrayBuffer.isView(val)) {
      const copyBuf = val.buffer.slice(val.byteOffset, val.byteOffset + val.byteLength);
      if (val instanceof DataView) return new DataView(copyBuf);
      return new val.constructor(copyBuf);
    }
    if (Array.isArray(val)) {
      const out = new Array(val.length);
      seen.set(val, out);
      for (let i = 0; i < val.length; i++) {
        if (i in val) out[i] = cloneValue(val[i], seen);
      }
      return out;
    }
    if (val instanceof Map) {
      const out = new Map();
      seen.set(val, out);
      for (const [k, v] of val.entries()) out.set(cloneValue(k, seen), cloneValue(v, seen));
      return out;
    }
    if (val instanceof Set) {
      const out = new Set();
      seen.set(val, out);
      for (const item of val.values()) out.add(cloneValue(item, seen));
      return out;
    }
    const out = {};
    seen.set(val, out);
    for (const key of Object.keys(val)) {
      out[key] = cloneValue(val[key], seen);
    }
    return out;
  }
  globalThis.structuredClone = function structuredClone(value) {
    return cloneValue(value, new Map());
  };

  // EventTarget / AbortSignal / AbortController
  class Event {
    constructor(type) {
      this.type = String(type);
      this.target = null;
    }
  }
  class EventTarget {
    constructor() { this._listeners = new Map(); }
    addEventListener(type, listener, options) {
      if (typeof listener !== "function") return;
      let list = this._listeners.get(type);
      if (!list) {
        list = [];
        this._listeners.set(type, list);
      }
      const once = Boolean(options && typeof options === "object" && options.once);
      if (!list.some((entry) => entry.listener === listener)) {
        list.push({ listener, once });
      }
    }
    removeEventListener(type, listener) {
      const list = this._listeners.get(type);
      if (!list) return;
      const idx = list.findIndex((entry) => entry.listener === listener);
      if (idx >= 0) list.splice(idx, 1);
    }
    dispatchEvent(event) {
      event.target = this;
      const list = this._listeners.get(event.type);
      if (!list) return true;
      for (const entry of list.slice()) {
        if (entry.once) this.removeEventListener(event.type, entry.listener);
        entry.listener.call(this, event);
      }
      return true;
    }
  }
  class AbortSignal extends EventTarget {
    constructor() {
      super();
      this.aborted = false;
      this.reason = undefined;
    }
    throwIfAborted() {
      if (this.aborted) throw this.reason;
    }
    static abort(reason) {
      const sig = new AbortSignal();
      sig.aborted = true;
      sig.reason = reason === undefined ? new DOMException("aborted", "AbortError") : reason;
      return sig;
    }
  }
  class AbortController {
    constructor() { this.signal = new AbortSignal(); }
    abort(reason) {
      if (this.signal.aborted) return;
      this.signal.aborted = true;
      this.signal.reason = reason === undefined ? new DOMException("aborted", "AbortError") : reason;
      this.signal.dispatchEvent(new Event("abort"));
    }
  }
  globalThis.Event = Event;
  globalThis.EventTarget = EventTarget;
  globalThis.AbortSignal = AbortSignal;
  globalThis.AbortController = AbortController;

  // URLSearchParams & URL (backed by Rust WHATWG url::Url)
  class URLSearchParams {
    constructor(init = "") {
      this._entries = [];
      if (typeof init === "string") {
        const s = init.startsWith("?") ? init.slice(1) : init;
        if (s.length > 0) {
          for (const part of s.split("&")) {
            if (!part) continue;
            const eq = part.indexOf("=");
            const rawK = eq >= 0 ? part.slice(0, eq) : part;
            const rawV = eq >= 0 ? part.slice(eq + 1) : "";
            this._entries.push([
              decodeURIComponent(rawK.replace(/\+/g, " ")),
              decodeURIComponent(rawV.replace(/\+/g, " ")),
            ]);
          }
        }
      } else if (Array.isArray(init)) {
        for (const pair of init) this._entries.push([String(pair[0]), String(pair[1])]);
      } else if (init && typeof init === "object") {
        for (const k of Object.keys(init)) this._entries.push([String(k), String(init[k])]);
      }
    }
    append(k, v) { this._entries.push([String(k), String(v)]); }
    get(k) {
      const key = String(k);
      for (const [ek, ev] of this._entries) if (ek === key) return ev;
      return null;
    }
    getAll(k) {
      const key = String(k);
      return this._entries.filter(([ek]) => ek === key).map(([, ev]) => ev);
    }
    has(k) { return this.get(k) !== null; }
    set(k, v) {
      const key = String(k);
      const val = String(v);
      let replaced = false;
      this._entries = this._entries.filter(([ek]) => {
        if (ek !== key) return true;
        if (!replaced) { replaced = true; return true; }
        return false;
      }).map(([ek, ev]) => (ek === key ? [ek, val] : [ek, ev]));
      if (!replaced) this._entries.push([key, val]);
    }
    delete(k) {
      const key = String(k);
      this._entries = this._entries.filter(([ek]) => ek !== key);
    }
    entries() { return this._entries[Symbol.iterator](); }
    [Symbol.iterator]() { return this.entries(); }
    toString() {
      return this._entries
        .map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`)
        .join("&");
    }
  }

  class URL {
    constructor(input, base) {
      const parsed = hostUrlParse(
        String(input),
        base === undefined ? null : String(base),
      );
      this.href = parsed[0];
      this.protocol = parsed[1];
      this.host = parsed[2];
      this.hostname = parsed[3];
      this.port = parsed[4];
      this.pathname = parsed[5];
      this.search = parsed[6];
      this.hash = parsed[7];
      this.origin = parsed[8];
      this.searchParams = new URLSearchParams(this.search);
    }
    toString() { return this.href; }
    toJSON() { return this.href; }
  }
  globalThis.URLSearchParams = URLSearchParams;
  globalThis.URL = URL;

  // Session-owned crypto (LLP 1198 D3; LLP 1069.005)
  globalThis.crypto = {
    getRandomValues(typedArray) {
      if (!ArrayBuffer.isView(typedArray) || typedArray instanceof DataView) {
        throw new TypeError("getRandomValues requires an integer TypedArray");
      }
      if (typedArray.byteLength > 65536) {
        throw new DOMException("getRandomValues byteLength exceeds 65536", "QuotaExceededError");
      }
      const bytes = new Uint8Array(typedArray.buffer, typedArray.byteOffset, typedArray.byteLength);
      hostRandomBytes(bytes);
      return typedArray;
    },
    randomUUID() {
      return hostRandomUuid();
    },
    subtle: {
      async digest(algorithm, data) {
        const name = typeof algorithm === "string" ? algorithm : algorithm && algorithm.name;
        let bytes;
        if (data instanceof ArrayBuffer) {
          bytes = new Uint8Array(data);
        } else if (ArrayBuffer.isView(data)) {
          bytes = new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
        } else {
          throw new TypeError("crypto.subtle.digest requires BufferSource");
        }
        return hostShaDigest(String(name || ""), bytes);
      },
    },
  };

  // Freeze shared intrinsic prototypes while keeping globalThis extensible within each call
  // (LLP 1198 D3; LLP 1172.005 E17). Apply the override-mistake accessor shim first so
  // strict-mode Error subclasses (`this.name = "E"`) and libraries like zod 4 / effect work.
  if (freezeIntrinsics) {
    const overrideSafeProps = ["constructor", "name", "message", "toString", "valueOf", "toJSON"];
    const enableOverride = (proto) => {
      if (!proto || (typeof proto !== "object" && typeof proto !== "function")) return;
      for (const prop of overrideSafeProps) {
        const desc = Object.getOwnPropertyDescriptor(proto, prop);
        if (!desc || !desc.configurable || !("value" in desc)) continue;
        const original = desc.value;
        Object.defineProperty(proto, prop, {
          enumerable: desc.enumerable,
          configurable: false,
          get() { return original; },
          set(next) {
            if (this === proto) {
              throw new TypeError(`Cannot assign to read only property '${prop}' of frozen prototype`);
            }
            Object.defineProperty(this, prop, {
              value: next,
              writable: true,
              enumerable: true,
              configurable: true,
            });
          },
        });
      }
    };

    const typedArrayProto = Object.getPrototypeOf(Uint8Array.prototype);
    const intrinsics = [
      Object.prototype,
      Array.prototype,
      Function.prototype,
      String.prototype,
      Number.prototype,
      Boolean.prototype,
      Symbol.prototype,
      Error.prototype,
      TypeError.prototype,
      RangeError.prototype,
      SyntaxError.prototype,
      ReferenceError.prototype,
      URIError.prototype,
      EvalError.prototype,
      DOMException.prototype,
      Map.prototype,
      Set.prototype,
      WeakMap.prototype,
      WeakSet.prototype,
      Promise.prototype,
      RegExp.prototype,
      Date.prototype,
      ArrayBuffer.prototype,
      DataView.prototype,
      typedArrayProto,
      Uint8Array.prototype,
      Int8Array.prototype,
      Uint16Array.prototype,
      Int16Array.prototype,
      Uint32Array.prototype,
      Int32Array.prototype,
      Float32Array.prototype,
      Float64Array.prototype,
      JSON,
      Math,
      Reflect,
    ];
    for (const target of intrinsics) {
      enableOverride(target);
      Object.freeze(target);
    }
  }
})
