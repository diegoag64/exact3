import { existsSync, readFileSync } from "node:fs";

import { resolve } from "node:path";

import { fileURLToPath } from "node:url";

import { chromium, netOptions } from "./launch.mjs";

const ROOT = resolve(fileURLToPath(new URL('../..', import.meta.url)));

const INSTALL = `bunx playwright@${JSON.parse(readFileSync(resolve(ROOT, 'package.json'), 'utf8')).devDependencies['playwright-core']} install firefox webkit`;

const FIREFOX_PREFS = {
  'general.smoothScroll': false,
  'general.smoothScroll.mouseWheel': false,
  'mousewheel.system_scroll_override.enabled': false,
  'mousewheel.default.delta_multiplier_x': 100,
  'mousewheel.default.delta_multiplier_y': 100,
  'widget.gtk.overlay-scrollbars.enabled': true,
  'ui.prefersReducedTransparency': 0,
};

function unavailable(name, error) {
  const message = String(error?.message ?? error);
  const libraries = [...new Set([...message.matchAll(/\b(lib[\w.+-]+\.so(?:\.\d+)*)/g)].map(m => m[1]))];
  if (libraries.length) return new Error(`web carrier unavailable: ${name} missing system libraries: ${libraries.join(', ')}`);
  if (/Executable doesn't exist|download new browsers/i.test(message)) return new Error(`web carrier unavailable: ${name} not installed: ${INSTALL}`);
  return new Error(`web carrier unavailable: ${name}: ${message.replace(/\s+/g, ' ').trim()}`);
}

/** Why the engine `name` (chromium, firefox, webkit) cannot be driven here, or null: Chromium as agent-launch.mjs
 * `chromium` finds it, Firefox and WebKit as Playwright installs them. For tests to choose themselves (tools/browser/coverage.mjs). */
export async function browserMissing(name) {
  if (name === 'chromium') return chromium().unavailable;
  const playwright = await import('playwright-core');
  return existsSync(playwright[name].executablePath()) ? null : `${name} not installed: ${INSTALL}`;
}

/** Launch once without an app so a conformance run reports an engine-level
 * installation or library failure once, before iterating its apps. */
export async function probePlaywrightBrowser(name) {
  if (!['firefox', 'webkit'].includes(name)) throw new Error(`browser: firefox or webkit, not ${name}`);
  let server;
  try {
    const playwright = await import('playwright-core');
    server = await playwright[name].launchServer({ headless: true, ...netOptions().launch, ...(name === 'firefox' ? { firefoxUserPrefs: FIREFOX_PREFS } : {}) });
  } catch (error) { throw unavailable(name, error); }
  await server.close();
}

/** Idle browsers that `poolBrowsers` keeps between drives, by engine and launch options; null when not pooling. */
let pool = null;

const shut = async ({ browser, server }) => { await browser?.close().catch(() => {}); await server?.close().catch(() => {}); };

/** Keep each engine's browser between this process's drives. Every drive still gets its own context (cookies,
 * storage, cache, permissions) and page, and a browser that disconnected is replaced. Conformance's targets share
 * browsers this way; every other drive launches its own. The returned function closes the kept browsers. */
export function poolBrowsers() {
  pool ??= new Map();
  return async () => {
    const idle = [...(pool?.values() ?? [])].flat();
    pool = null;
    await Promise.all(idle.map(shut));
  };
}
