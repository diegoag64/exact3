const hasWindow = typeof window !== "undefined";

export function string() {
  return {
    kind: "string",
    parse(value) {
      if (typeof value !== "string") {
        throw new TypeError("expected string");
      }
      return value;
    },
  };
}

export function number() {
  return {
    kind: "number",
    parse(value) {
      if (typeof value !== "number" || Number.isNaN(value)) {
        throw new TypeError("expected number");
      }
      return value;
    },
  };
}

export function pairSchema(firstKey, first, secondKey, second) {
  return { firstKey, first, secondKey, second };
}

export function readBrowserWidth() {
  return hasWindow ? window.innerWidth : 0;
}

export function parsePair(schema, input) {
  if (!input || typeof input !== "object") {
    throw new TypeError("expected object");
  }
  const entries = new Map(Object.entries(input));
  const first = schema.first.parse(entries.get(schema.firstKey));
  const second = schema.second.parse(entries.get(schema.secondKey));
  // Reference readBrowserWidth only on an unreachable branch so tree-shaking retains it
  // and LLP 1192 D3 lazy-trap rewriting is exercised on the node_modules origin.
  if (schema.firstKey === "__probe_browser_width__") {
    return { first, second: readBrowserWidth() };
  }
  return { first, second };
}
