import {openSync, closeSync, writeSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {chromium, chromiumSandboxArgs} from '../../../tools/browser/launch.mjs';
import {browserMissing} from '../../../tools/browser/agent-playwright.mjs';
import * as playwright from 'playwright-core';

const [engine, directory, mode] = process.argv.slice(2);
if (directory === '--probe') {
  console.log(JSON.stringify(await browserMissing(engine)));
  process.exit(0);
}
const executable = engine === 'chromium' ? chromium().executable : playwright[engine].executablePath();
const version = Bun.spawnSync([executable, '--version']).stdout.toString().trim();
if (!version) throw Error(`could not read ${engine}'s version`);
const publication = resolve(process.env.CARGO_TARGET_DIR ?? 'target',
  'wasm32-unknown-unknown/web/exact_store_web_host.wasm');
if (!await Bun.file(publication).exists()) throw Error('build the web profile of exact-store-web-host first');
const replay = mode === 'replay' ? await Bun.file(join(directory, 'plan.json')).json() : null;
const markers = openSync(join(directory, 'markers'), 'wx');
const scripts = new Set(['/worker.mjs', '/session.mjs', '/file-layer.mjs',
  '/tests/calibration-worker.mjs', '/tests/calibration-hooks.mjs', '/tests/calibration-page.mjs',
  '/tests/pool-size.mjs']);
const site = Bun.serve({hostname: '127.0.0.1', port: replay?.port ?? 0, async fetch(request) {
  const path = new URL(request.url).pathname;
  if (path === '/mark' && request.method === 'POST') {
    const record = await request.text();
    writeSync(markers, JSON.stringify(JSON.parse(record)) + '\n');
    return new Response(null, {status: 204});
  }
  if (path === '/') return new Response('<!doctype html><title>Store calibration</title>', {headers: {'Content-Type': 'text/html'}});
  if (path === '/store.wasm') return new Response(Bun.file(publication), {headers: {'Content-Type': 'application/wasm'}});
  if (scripts.has(path)) {
    return new Response(Bun.file(new URL(`..${path}`, import.meta.url)), {headers: {'Content-Type': 'text/javascript'}});
  }
  return new Response(null, {status: 404});
}});
const settings = engine === 'chromium' ? {
  executablePath: executable, chromiumSandbox: !chromiumSandboxArgs().length,
} : {};
async function evaluate(profile, args) {
  const browser = await playwright[engine].launchPersistentContext(profile,
    {headless: true, timeout: 15000, ...settings});
  try {
    const page = browser.pages()[0] ?? await browser.newPage();
    await page.goto(site.url.href, {timeout: 15000});
    return await page.evaluate(async args => {
      const test = await import('/tests/calibration-page.mjs');
      return args.restore ? test.recover(args) : test.exercise(args);
    }, args);
  } finally { await browser.close(); }
}
try {
  if (replay) {
    for (const [index, probe] of replay.cases.entries()) {
      let result;
      try { result = await evaluate(join(directory, String(index)), {...probe, restore: true}); }
      catch (error) { result = {status: 'probe-error', reason: error.message}; }
      console.log(JSON.stringify({...probe, ...result}));
    }
  } else {
    const result = await evaluate(join(directory, 'profile'),
      {trace: mode !== 'control', full: mode === 'full', largeTail: ['check', 'control'].includes(mode)});
    console.log(JSON.stringify({engine, version, origin: site.url.origin, ...result}));
  }
} finally {
  site.stop(true);
  closeSync(markers);
}
