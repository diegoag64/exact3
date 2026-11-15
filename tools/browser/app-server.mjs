import { readFileSync } from "node:fs";

import { resolve } from "node:path";

// The app's own server (LLP 1116.006 D3). A local origin the data module calls, with any path under it.
const LOCAL = /\bhttps?:\/\/(?:127\.0\.0\.1|localhost|\[::1\]):\d{2,5}(?:\/[\w\-./]*)?/;

const readIn = (dir, path) => { try { return readFileSync(resolve(dir, path), 'utf8'); } catch { return null; } };

/** The first local URL a Contract source declares, or null. */
export function serverUrl(dir, env = process.env) { return serverChoice(dir, env).url; }

/** `serverUrl`'s answer as `{ url, note }`: `note` says which origin it took and why when the code names more than one. */
export function serverChoice(dir, env = process.env) {
  const code = readIn(dir, 'app.contract') ?? '';
  const found = [...code.matchAll(new RegExp('^\\s*url [\"`]?(' + LOCAL.source + ')', 'gm'))].map(m => m[1]);
  const url = found[0] ?? null;
  const origins = [...new Set(found.map(u => new URL(u).origin))];
  return { url, note: origins.length > 1 ? `the declared sources name ${origins.join(', ')}: the first local origin is ${url}` : null };
}
