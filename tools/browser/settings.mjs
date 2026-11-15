import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { parseEnv } from 'node:util';
import { dlopen, FFIType } from 'bun:ffi';

/** The files a value is read from after the environment, in order. */
export const ENV_FILES = ['.env.local', '.env'];
const NAME = /^[A-Z][A-Z0-9_]*$/;

// An entry of app.json's `env`: a name, or `{ "name": "API_BASE_URL", "launch": true }`, a name a launch may give
// (LLP 1153.002 D1). `"launch": false`, or an object with only its name, is the bare name.
const entryName = entry => entry !== null && typeof entry === 'object' && !Array.isArray(entry) && typeof entry.name === 'string'
  && Object.keys(entry).every(key => key === 'name' || key === 'launch') && ['boolean', 'undefined'].includes(typeof entry.launch) ? entry.name : entry;
const manifestOf = app => {
  let manifest = {};
  try { manifest = JSON.parse(readFileSync(resolve(app, existsSync(resolve(app, '.shells/app.json')) ? '.shells/app.json' : 'app.json'), 'utf8')); } catch { /* no manifest: none declared */ }
  return manifest;
};

const manifestEnv = app => { const manifest = manifestOf(app); return Array.isArray(manifest?.env) ? manifest.env : []; };

/** The names app.json's `env` declares in the app directory `app` (none without one); an entry of no shape it takes
 * is kept as written. */
export function declaredSettings(app) {
  return settingNames(manifestEnv(app));
}
/** The names of `env`, a manifest's list. */
export const settingNames = env => [...new Set((env ?? []).map(entryName))];
/** The names of `env`, a manifest's list, that a launch may give (`"launch": true`, LLP 1153.002 D1). */
export const launchNames = env => new Set((env ?? []).filter(entry => entry?.launch === true && typeof entryName(entry) === 'string').map(entryName));

// A file's assignments in Node's dotenv grammar (`util.parseEnv`: `NAME=value`, `#` comments, quoted values, taken as
// written, with no `$` expansion; https://nodejs.org/api/util.html#utilparseenvcontent). An absent file assigns none.
const assignments = (app, file) => { const path = resolve(app, file); return existsSync(path) ? parseEnv(readFileSync(path, 'utf8')) : {}; };

// Bun loads `.env` files from its working directory into `process.env` before a script's first line runs
// (https://bun.sh/docs/runtime/env): `.env.local` (except when NODE_ENV is `test`), then `.env.<NODE_ENV, else
// development>`, then `.env`, never over a variable already set. Every process a script starts inherits them as its
// own environment, and `--no-env-file` on a child cannot take them out. The environment a process was started with is
// still there to read, untouched by that loading: the C library's (getenv(3); on Linux /proc/self/environ, proc(5)),
// and on Windows the process's environment block (GetEnvironmentVariableW, which a script's own assignment to
// `process.env` does reach, so only names in Bun's files are asked of it). So the first exact2 script of a command
// (tools/browser/app.mjs and the app's launcher call `noteBunLoaded`) notes in EXACT_BUN_LOADED each name Bun loaded, one set
// in `process.env` but not in the environment it was given, and every process below inherits the note: those names'
// values are Bun's, never the environment's, whatever the files say later (a dev loop builds long after it started).
// A variable the command was given is the environment's whether or not a file holds the same value. On any other
// system nothing is noted, and a value Bun loaded counts as the environment's.
const bunLoaded = (dir, env) => {
  const mode = env.NODE_ENV || 'development';
  return Object.assign({}, ...['.env', `.env.${mode}`, ...mode === 'test' ? [] : ['.env.local']].map(file => assignments(dir, file)));
};
// Whether the environment this process was started with holds a name; null where it cannot be read.
let startedWith;
const given = () => {
  if (startedWith !== undefined) return startedWith;
  startedWith = null;
  try {
    if (process.platform === 'linux') {
      const names = new Set(readFileSync('/proc/self/environ', 'latin1').split('\0').map(pair => pair.slice(0, pair.indexOf('='))));
      startedWith = name => names.has(name);
    } else if (process.platform === 'darwin') {
      const { symbols } = dlopen('/usr/lib/libSystem.B.dylib', { getenv: { args: [FFIType.cstring], returns: FFIType.cstring } });
      startedWith = name => symbols.getenv(Buffer.from(`${name}\0`)) !== null;
    } else if (process.platform === 'win32') {
      // With no buffer, the length a value needs: 0 for a name the block lacks, and for one whose value is empty, which
      // only the last error tells apart (ERROR_ENVVAR_NOT_FOUND, 203); a success leaves the last error as it was.
      const { symbols } = dlopen('kernel32.dll', {
        GetEnvironmentVariableW: { args: [FFIType.ptr, FFIType.ptr, FFIType.u32], returns: FFIType.u32 },
        GetLastError: { args: [], returns: FFIType.u32 }, SetLastError: { args: [FFIType.u32], returns: FFIType.void },
      });
      startedWith = name => { symbols.SetLastError(0); return symbols.GetEnvironmentVariableW(Buffer.from(`${name}\0`, 'utf16le'), null, 0) > 0 || symbols.GetLastError() !== 203; };
    }
  } catch { /* unreadable: nothing is noted */ }
  return startedWith;
};
// The names Bun loaded into this process from its working directory's `.env` files.
const loadedHere = () => {
  const candidates = Object.keys(bunLoaded(process.cwd(), process.env)).filter(name => process.env[name] !== undefined);
  const has = candidates.length ? given() : null;
  return has ? candidates.filter(name => !has(name)) : [];
};
// The names whose values in `env` are Bun's: those noted above, and, in `process.env`, those this process loaded.
const bunNames = env => new Set([...(env.EXACT_BUN_LOADED ?? '').split(',').filter(Boolean), ...env === process.env ? loadedHere() : []]);

/** Adds to EXACT_BUN_LOADED, which every process this one starts inherits, the names Bun loaded into this process from
 * `.env` files. Each build helper calls it before it starts a process (tools/browser/app.mjs on import), so the first
 * one's note reaches every process below it. */
export function noteBunLoaded() {
  process.env.EXACT_BUN_LOADED = [...bunNames(process.env)].sort().join(',');
}

/** Each of `names` with its value and source (`environment`, `.env.local` or `.env`), or null where none sets it. */
export function settingValues(app, names, env = process.env) {
  const files = Object.fromEntries(ENV_FILES.map(file => [file, assignments(app, file)])), bun = bunNames(env);
  return Object.fromEntries(names.map(name => {
    if (env[name] !== undefined && !bun.has(name)) return [name, { value: env[name], source: 'environment' }];
    const file = ENV_FILES.find(f => Object.hasOwn(files[f], name));
    return [name, file ? { value: files[file][name], source: file } : null];
  }));
}

/** Declared environment inputs and their source, for build freshness. */
export function settingInputs(app, env = process.env) {
  const names = settingNames(app.manifest?.env), values = settingValues(app.dir, names, env);
  return Object.fromEntries(names.map(name => [`import.meta.env.${name}`, values[name] ? JSON.stringify(values[name]) : null]));
}

export function settingChanges(record, env = process.env, app = null, { launch = null, windows = false } = {}) {
  const read = app ? settingValues(app, Object.keys(record), env) : {}, bun = bunNames(env);
  return Object.entries(record).flatMap(([name, was]) => {
    if (launch && was?.launch && childValue(launch, name, windows) !== undefined) return [];
    const now = app ? read[name] ?? (was?.source === 'default' ? was : null)
      : env[name] !== undefined && !bun.has(name) ? { value: env[name], source: 'environment' } : was;
    return now?.value === was?.value ? [] : [{ name, built: was, now }];
  });
}

/** `env`'s value for `name` in a process started with it. Windows reads a name without regard to case, and of
 * entries that differ only in case the child gets the first in sort order, which is the one Node's `child_process`
 * passes (https://nodejs.org/api/child_process.html#child_processspawncommand-args-options, `options.env`). */
const childValue = (env, name, windows) => windows ? env[Object.keys(env).filter(key => key.toUpperCase() === name.toUpperCase()).sort()[0]] : env[name];

export const settingLines = (record) => Object.entries(record ?? {}).map(([name, { value, source }]) => `import.meta.env.${name} = ${JSON.stringify(value)} (${source})`);
