import { test, expect, mock, spyOn } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, symlinkSync, writeFileSync, statSync } from "node:fs";

import { tmpdir } from 'node:os';

import { dirname, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { bakedRustSource, buildModule, moduleGrants, webCompiler } from './module.mjs';


import { suiteBrowser } from '../../tools/browser/launch.mjs';

import { pinned } from '../../tools/browser/test-workspace.mjs';

test('a media-only page applies its audio policy while activation waits and preserves a claim when the agent loads', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/audio-session-'));
  const dist = resolve(dir, 'dist');
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Media', app: { id: 'test.media', name: 'Media' }, audio_session: 'ambient', host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), 'routes nav\n  home "/" render=build activate=interaction\n\ncomponent App\n  view\n    column\n      audio controls=true\n');
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'media', '--out', dist, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8',
    });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    browser = await suiteBrowser();
    const p = await browser.newPage(), errors = [], scripts = [];
    p.on('pageerror', e => errors.push(e.message));
    p.on('request', r => { if (r.url().endsWith('.js')) scripts.push(new URL(r.url()).pathname); });
    await p.addInitScript(() => {
      let type = 'auto';
      window.sessionWrites = [];
      Object.defineProperty(navigator, 'audioSession', { value: { get type() { return type; }, set type(value) { sessionWrites.push(value); type = value; } } });
      window.contexts = 0;
      window.AudioContext = class { constructor() { contexts++; throw new Error('unexpected sound output'); } };
    });
    await p.goto(server.url.href);
    await p.locator('audio').click();
    expect(await p.evaluate(() => ({ type: navigator.audioSession.type, ready: !!globalThis.exact?.ready, contexts }))).toEqual({ type: 'ambient', ready: false, contexts: 0 });
    expect(scripts).toEqual(['/audio-session.js']);
    await p.goto(new URL('shell.html', server.url).href);
    await p.waitForFunction(() => globalThis.exact?.ready);
    const agent = readdirSync(dist).find(name => /^agent-.*\.js$/.test(name));
    expect(agent).toBeDefined();
    expect(await p.evaluate(async agent => {
      navigator.audioSession.type = 'play-and-record';
      await import('./' + agent);
      return { type: navigator.audioSession.type, writes: sessionWrites, contexts };
    }, agent)).toEqual({ type: 'play-and-record', writes: ['ambient', 'play-and-record'], contexts: 0 });
    expect(errors).toEqual([]);
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 60000);

test.each([[false, false], [true, false], [true, true]])('a list first opened offline uses prepared chunks without evaluating them at boot (production: %s, interaction: %s)', async (production, interaction) => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/offline-list-')), dist = resolve(dir, 'dist');
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Offline List', app: { id: 'test.offline-list', name: 'Offline List' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), (interaction ? 'routes nav\n  home "/" render=build activate=interaction\n\n' : '') + `component OfflineList
  state wakes = 0
  state shown = false
  state items = [${Array.from({ length: 100 }, (_, i) => i).join(', ')}]
  action boot
    wakes = wakes + 1
  action reveal
    shown = true
  view
    column
      button \`Wake \${wakes}\` press=boot testId="boot"
      button "Show list" press=reveal testId="reveal"
      if shown
        list virtualized=true estimated-item-height=40 height=120 width=320 testId="rows"
          for item in items key=item
            text \`Row \${item}\` height=40 testId=\`row-\${item}\`\n`);
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'offline-list', '--out', dist, '--render', interaction ? 'js' : 'none',
      ...(production ? ['--production'] : [])], { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8' });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    expect(built.stdout).toMatch(/own plan code by component \(shared bodies counted per use\)[\s\S]*OfflineList: \d+ B \(1 instance\)/);
    expect(built.stdout).toContain(`${dist}: app.js ${statSync(resolve(dist, 'app.js')).size} B, built`);
    const collection = readdirSync(dist).find(name => /^collection-glue-.*\.js$/.test(name));
    expect(collection).toBeDefined();
    // A probe in the deferred chunk distinguishes preparation from evaluation.
    writeFileSync(resolve(dist, collection), 'globalThis.collectionEvaluated = true;\n' + readFileSync(resolve(dist, collection), 'utf8'));
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))), { headers: { 'cache-control': 'no-store' } });
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage(), errors = [], failed = [];
    page.on('pageerror', error => errors.push(error.message));
    page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
    page.on('requestfailed', request => failed.push(request.url()));
    await page.addInitScript(() => {
      globalThis.preparedModules = [];
      document.addEventListener('load', event => {
        if (event.target instanceof HTMLLinkElement && event.target.rel === 'modulepreload') preparedModules.push(event.target.href);
      }, true);
    });
    await page.goto(server.url.href);
    await page.getByTestId('reveal').waitFor();
    if (interaction) {
      await page.getByTestId('boot').dispatchEvent('click');
      await page.waitForFunction(() => document.querySelector('[data-testid=boot]')?.textContent === 'Wake 1');
    }
    await page.waitForFunction(() => [...document.querySelectorAll('link[rel=modulepreload]')].every(link => preparedModules.includes(link.href)));
    expect(await page.evaluate(() => globalThis.collectionEvaluated)).toBeUndefined();
    expect(await page.getByTestId('rows').count()).toBe(0);
    await page.context().setOffline(true);
    await page.getByTestId('reveal').dispatchEvent('click');
    await page.evaluate(() => exact.lists.pending());
    expect(errors).toEqual([]);
    expect(failed).toEqual([]);
    expect(await page.evaluate(() => globalThis.collectionEvaluated)).toBe(true);
    await page.getByTestId('rows').evaluate(el => { el.scrollTop = 3600; });
    await page.getByTestId('row-90').waitFor();
    expect(await page.getByTestId('row-0').count()).toBe(0);
  } finally {
    await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
  }
}, 60000);

test.each([false, true])('named focus, blur, scheme, clipboard and haptic commands work (production: %s)', async production => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/linked-commands-'));
  const dist = resolve(dir, 'dist');
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Commands', app: { id: 'test.linked-commands', name: 'Commands' } }));
    writeFileSync(resolve(dir, 'app.contract'), `component Commands
  action apply
    focus("field")
    blur("other")
    setScheme("dark")
    copyText("copied")
    haptic("selection")
  action clear
    blur("field")
    setScheme("system")
  action windowFocus
    focus()
    blur()
    haptic("success")
  view
    column
      input id="field" aria-label="Field" testId="field"
      input id="other" aria-label="Other field"
      button "Apply" press=apply testId="apply"
      button "Clear" press=clear testId="clear"
      button "Window" press=windowFocus testId="window"
`);
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'commands', '--out', dist, '--render', 'none',
      ...(production ? ['--production'] : [])], { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8' });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.addInitScript(() => {
      globalThis.calls = [];
      window.focus = () => calls.push('window');
      Object.defineProperty(navigator, 'clipboard', { value: { writeText: text => calls.push(text) } });
      Object.defineProperty(navigator, 'vibrate', { value: ms => calls.push(ms) });
    });
    // Production refuses agent mode even when the URL asks for it.
    await page.goto(server.url.href + '?agent');
    await page.getByTestId('apply').waitFor();
    await page.getByTestId('apply').dispatchEvent('click');
    expect(await page.evaluate(() => [document.activeElement.id, document.documentElement.style.colorScheme, calls]))
      .toEqual(['field', 'dark', production ? ['copied', 5] : [5]]);
    await page.getByTestId('clear').dispatchEvent('click');
    expect(await page.evaluate(() => [document.activeElement === document.body, document.documentElement.style.colorScheme]))
      .toEqual([true, '']);
    await page.getByTestId('field').focus();
    await page.getByTestId('window').dispatchEvent('click');
    expect(await page.evaluate(() => [document.activeElement === document.body, calls]))
      .toEqual([true, production ? ['copied', 5, 'window', 12] : [5, 12]]);
    if (!production) expect(await page.evaluate(() => exact.journal.some(line => line.endsWith(' focus window')))).toBe(true);
    await page.evaluate(() => { exact.held = { scheme: true }; });
    await page.getByTestId('apply').dispatchEvent('click');
    expect(await page.evaluate(() => [document.documentElement.style.colorScheme, exact.asked.scheme.value])).toEqual(['', 'dark']);
    await page.evaluate(() => exact.asked.scheme.apply());
    expect(await page.evaluate(() => document.documentElement.style.colorScheme)).toBe('dark');
    expect(errors).toEqual([]);
  } finally {
    await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
  }
}, 60000);

test.each([
  ['empty', ''],
  ['network', 'net.fetch https://api.example'],
  ['storage', 'fs.read app:/data\nsqlite.open app:/data/notes.db'],
])('module metadata preserves grants: %s', async (_label, grants) => {
  const root = resolve(import.meta.dir, '../..');
  mkdirSync(resolve(root, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(root, 'target/module-grants-')), path = resolve(dir, 'app.module.wasm');
  writeFileSync(path, new Uint8Array());
  const memory = new WebAssembly.Memory({ initial: 1 }), out = 1024, bytes = [];
  const u32 = n => bytes.push(n & 255, n >>> 8 & 255, n >>> 16 & 255, n >>> 24 & 255);
  const string = s => { const b = new TextEncoder().encode(s); u32(b.length); bytes.push(...b); };
  u32(12); bytes.push(0); string('test.grants'); string(grants);
  new Uint8Array(memory.buffer, out, bytes.length).set(bytes);
  const output = mock(() => out);
  let abi = 12;
  const instantiate = spyOn(WebAssembly, 'instantiate').mockResolvedValue({ instance: { exports: {
    memory, exact_logic_abi: () => abi, exact_logic_create: () => 1, exact_logic_alloc: () => 0,
    exact_logic_call(_session, pointer, length) {
      const request = new DataView(memory.buffer, pointer, length);
      return length === 5 && request.getUint32(0, true) === 12 && request.getUint8(4) === 0 ? 0 : 1;
    },
    exact_logic_output: output, exact_logic_output_len: () => bytes.length,
  } } });
  try {
    const actual = await moduleGrants(path);
    expect(output).toHaveBeenCalledTimes(1);
    expect(actual).toBe(grants);
    abi = 9;
    await expect(moduleGrants(path)).rejects.toThrow('Rust module ABI 9 is not 12');
  } finally {
    instantiate.mockRestore();
    rmSync(dir, { recursive: true, force: true });
  }
});

test('production pages and lazy host modules ignore agent facts, storage and entropy parameters', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
  mkdirSync(resolve(root, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(root, 'target/web-js-agent-'));
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Agent gate', id: 'test.agent-gate', app: { id: 'test.agent-gate', name: 'Agent gate' } }));
    writeFileSync(resolve(dir, 'app.contract'), `shape Time
  epochAtZero: number
  locale: string
component App
  resource time = exactTime() as shape Time
  view
    column
      input type="file" aria-label="Files"
      text time.epochAtZero.toString() testId="epoch"
      text time.locale testId="locale"
`);
    const build = (out, args = []) => {
      const result = spawnSync(process.execPath, ['host/web-js/build.mjs', 'agent-gate', '--out', out, '--render', 'none', ...args], {
        cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8',
      });
      expect(result.status, result.stdout + result.stderr).toBe(0);
    };
    // A release over a bake's plan, and one with no bake (an app that names no native platform, LLP 1153 D3.6).
    const dev = resolve(dir, 'dev'), prod = resolve(dir, 'prod'), webOnly = resolve(dir, 'web-only');
    build(dev);
    build(prod, ['--production', '--plan', resolve(dev, 'app.plan')]);
    build(webOnly, ['--production']);
    const browser = await suiteBrowser();
    try {
      for (const dist of [dev, prod, webOnly]) {
        const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
          const path = new URL(request.url).pathname;
          return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
        } });
        const page = await browser.newPage();
        try {
          await page.goto(server.url.href + '?agent&epoch=1&seed=3&locale=zz');
          await page.waitForFunction(() => globalThis.exact?.ready);
          const epoch = Number(await page.getByTestId('epoch').textContent());
          const locale = await page.getByTestId('locale').textContent();
          if (dist === dev) {
            expect([epoch, locale]).toEqual([1, 'zz']);
          } else {
            expect(epoch).toBeGreaterThan(1e12);
            expect(locale).toBe(await page.evaluate(() => navigator.language));
          }
        } finally {
          await page.close();
          server.stop(true);
        }
      }
    } finally {
      await browser.close();
    }
    const development = await import(pathToFileURL(resolve(dev, 'storage-environment.js')).href);
    const appId = 'test.agent-gate', own = development.storageKey(appId, 'https://example.test/');
    expect(own).toMatch(/^test\.agent-gate@[a-f0-9]{12}$/);
    expect(development.storageKey(appId, 'https://example.test/?agent&storage=x')).toBe(`${own}/agent/x`);
    expect(development.storageKey(appId, 'https://example.test/?agent')).toBeNull();
    expect(development.agentSeed('http://localhost/?agent&seed=7')).toBe(7);
    for (const release of [prod, webOnly]) {
      const production = await import(pathToFileURL(resolve(release, 'storage-environment.js')).href);
      for (const origin of ['https://example.test', 'http://localhost']) {
        for (const query of ['', '?agent', '?agent&storage=x', '?agent&storage=../invalid']) {
          expect(production.storageKey(appId, origin + '/' + query)).toBe(appId);
        }
        expect(production.agentSeed(origin + '/?agent&seed=7')).toBeNull();
      }
      const shipped = readdirSync(release, { recursive: true }).filter(name => /\.m?js$/.test(name));
      expect(shipped).toContain('picker-glue.js');
      expect(shipped).toContain('storage-environment.js');
      expect(shipped).toContain('.gen/navigation.js');
      for (const name of shipped) {
        expect(readFileSync(resolve(release, name), 'utf8'), name).not.toContain('const AGENT_ADMITTED = true;');
      }
    }
    // With no bake, the page links its web manifest and no envelope, and the install pages name a release.
    const page = readFileSync(resolve(webOnly, 'index.html'), 'utf8');
    expect(page).toContain('<link rel="manifest" href="./manifest.json">');
    expect(page).not.toContain('application/vnd.exact.envelope+json');
    expect(readdirSync(webOnly)).not.toContain('exact.json');
    expect(existsSync(resolve(webOnly, '.exact/install.json'))).toBe(false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 30000);


// `web-build --out` replaces the directory it names whole, so it refuses, before building, one that is or holds the
// app or this checkout (through a link too), one inside the app where a source scan would read it, and one already
// holding what is not a web build; each leaves the app as it was.
test('web-build --out refuses a directory it would destroy', () => {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-site-out-'))), app = resolve(dir, 'site');
  try {
    mkdirSync(app);
    writeFileSync(resolve(app, 'app.json'), JSON.stringify({ name: 'Site', app: { id: 'test.site', name: 'Site' } }));
    writeFileSync(resolve(app, 'app.contract'), 'component App\n  view\n    text "Site"\n');
    symlinkSync(app, resolve(dir, 'link'));
    mkdirSync(resolve(dir, 'notes'));
    writeFileSync(resolve(dir, 'notes/todo.txt'), 'keep');
    writeFileSync(resolve(dir, 'file'), 'keep');
    // What a build keeps beside its directory (host/web/beside.mjs), each there and someone else's.
    const foreign = { 'export.previous': 'notes/todo.txt', 'export.gen': 'notes/todo.txt', 'export.leases': 'notes/todo.txt', 'export.gen.reaped': null, 'export.lock': null };
    for (const [name, inside] of Object.entries(foreign)) {
      if (inside) { mkdirSync(resolve(dir, name, 'notes'), { recursive: true }); writeFileSync(resolve(dir, name, inside), 'keep'); } else writeFileSync(resolve(dir, name), 'keep');
    }
    for (const [out, why] of [[app, /it is or holds the app/], [dir, /it is or holds the app/], [resolve(dir, 'link'), /it is or holds the app/],
      [root, /it is or holds this checkout/], [resolve(root, '..'), /it is or holds this checkout/], [resolve(app, 'site'), /inside the app, the build goes in dist/], [resolve(app, '.site'), /inside the app/],
      [resolve(dir, 'notes'), /holds files that are not a web build/], [resolve(dir, 'file'), /is not a directory/], [resolve(dir, 'export'), /export\.gen is there and is not builds kept by generation/]]) {
      const r = spawnSync(process.execPath, ['host/web/build.mjs', app, '--out', out], { cwd: root, env: { ...process.env, EXACT_APP_DIR: app }, encoding: 'utf8' });
      expect([out, r.status, why.test(r.stderr)], r.stderr).toEqual([out, 2, true]);
    }
    // Each such name refused alone, and left as it was.
    for (const name of Object.keys(foreign)) {
      const out = resolve(dir, `alone-${name.split('.')[0]}`), moved = resolve(dir, name.replace(/^export/, `alone-${name.split('.')[0]}`));
      renameSync(resolve(dir, name), moved);
      const r = spawnSync(process.execPath, ['host/web/build.mjs', app, '--out', out], { cwd: root, env: { ...process.env, EXACT_APP_DIR: app }, encoding: 'utf8' });
      expect([name, r.status, r.stderr.includes(`${moved} is there and is not`)], r.stderr).toEqual([name, 2, true]);
      expect(existsSync(out)).toBe(false);
      renameSync(moved, resolve(dir, name));
    }
    expect(readdirSync(app).sort()).toEqual(['app.contract', 'app.json']);
    for (const path of ['notes/todo.txt', 'export.previous/notes/todo.txt', 'export.gen/notes/todo.txt', 'export.leases/notes/todo.txt', 'export.lock', 'export.gen.reaped']) {
      expect(readFileSync(resolve(dir, path), 'utf8'), path).toBe('keep');
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 30000);

// A canvas whose surface no GPU module registers is a Canvas 2D surface, which a data source draws; with none that can,
// the build refuses, naming the surface, rather than ship a canvas that stays blank.
test('the web build refuses, by name, a canvas surface that nothing draws', () => {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
  const dir = pinned(realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-undrawn-'))));
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Spark', app: { id: 'test.exact.spark', name: 'Spark' }, rust: false }));
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    canvas surface=spark(1) width=10 height=10\n');
    const build = () => spawnSync(process.execPath, ['host/web/build.mjs', 'spark', '--render', 'none'], { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, EXACT_WEB_DIST: resolve(dir, 'dist') }, encoding: 'utf8' });
    let r = build();
    expect([r.status, r.stderr.includes('spark: nothing draws the canvas surface spark: the app has no GPU module, and it has no data source to draw on Canvas 2D')], r.stderr).toEqual([1, true]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 60000);

// `web-build --json` names the build it made. The JS target is a release under `--out` alone, so the trust
// it reports is that, never an inherited EXACT_UPDATE_TRUST the page did not build under.
test('web-build --json reports the trust the JS target built under, not the environment\'s', () => {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-json-trust-')));
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Trust', app: { id: 'test.exact.trust', name: 'Trust' }, rust: false }));
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "hello"\n');
    const build = (...args) => {
      const r = spawnSync(process.execPath, ['host/web/build.mjs', 'trust', '--render', 'none', '--json', ...args], { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, EXACT_WEB_DIST: resolve(dir, 'target/web-dist'), EXACT_UPDATE_TRUST: 'production' }, encoding: 'utf8' });
      expect(r.status, r.stderr).toBe(0);
      // Run alone, the object is stdout's last line, after the build's own.
      return JSON.parse(r.stdout.trim().split('\n').at(-1));
    };
    const development = build();
    expect(development).toEqual({ path: resolve(dir, 'target/web-dist'), target: 'web', trust: 'development' });
    expect(readdirSync(development.path).some((name) => name.startsWith('agent-')), 'a development page carries agent support').toBe(true);
    expect(build('--out', resolve(dir, 'dist'))).toEqual({ path: resolve(dir, 'dist'), target: 'web', trust: 'production' });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 120000);

// LLP 1153 D3: `web-build --out` writes a site any static host serves (its pages, the shell, the route table and
// 404.html, none of the build's intermediates but the server bundle), ends saying how a host serves it, and serve.mjs
// serves it so; `serve` (serve.mjs as the verb runs it) renders a `render=request` route's page for each request and
// keeps a `cached` one's.


// LLP 1153 D3.4: a home route rendered on a server is rendered by `serve`, though every build writes an index.html
// (the shell, which a static host serves), and so is a notfound route declared so, with 404.

/** The test app `site` in `app` with `source` as its app.contract and a data source `note`. */


// An `--inline` shell holds the bundle in its entry's place, after the root, and the bundle carries the app's text: a
// text and a head script that spell the root are both outside the shell's own places (render.mjs `blanked`).


// A title holds text, not tags: an app named "Learn <script> tags" is written `&lt;script>` in the shell's title, and a
// head entry's attribute value holding `<script>` is escaped too; the renderers find the shell's own root and entry.


// The build puts its compiled Markdown before the shell's own entry: not before a head entry that is a module script,
// nor inside a head script's text that spells one (render.mjs `markdownAt`).
test("compiled Markdown goes before the shell's own entry, whatever the head's scripts are or spell", async () => {
  const { markdownAt } = await import('./render.mjs');
  const entry = '<script type="module" src="./app.js"></script>', inline = '<script type="module">const a = "<script type=\\"module\\">";</script>';
  const head = '<script type="module" src="https://cdn.example/x.js"></script>\n<script>const s = \'<script type="module" src="./app.js">\';</script>\n';
  for (const tail of [entry, inline]) {
    const shell = `<!doctype html>\n<html lang="en">\n<title>T</title>\n<meta name="viewport" content="x">\n<style>p{}</style>\n${head}<div id="exact-root"></div>\n${tail}\n`;
    expect(markdownAt(shell)).toBe(shell.lastIndexOf(tail));
  }
});

// The render realm runs no code from a string by any route: the module's `Function` and `eval` throw Hermes's
// error, and a function's own `constructor` throws the realm's EvalError, as under the render server's CSP.

const generationIn = (body) => /<base href="\/\.exact\/gen\/([0-9a-f]{32})\/">/.exec(body)?.[1];

/** serve.mjs on `out` as the `serve` verb runs it (`--loopback`), on a free port: `get(path)` a navigation's answer,
 * `renders(path)` how many pages of it serve said it rendered, `heard(done)` once what it said satisfies `done`. */

test('a web build.rs bake copies its source as written: across lines, with rustfmt\'s comma, with literal arguments', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-module-copies-'));
  const script = (text) => writeFileSync(resolve(dir, 'web/build.rs'), `fn main() {\n${text}\n}\n`);
  try {
    mkdirSync(resolve(dir, 'web'));
    for (const [text, ty, expr] of [
      ['    let baked = contract::bake(plan, mail_data::Mail).unwrap();', 'mail_data::Mail', 'mail_data::Mail'],
      ['    let baked = contract::bake(plan, mail_data::Mail::new()).unwrap();', 'mail_data::Mail', 'mail_data::Mail::new()'],
      ['    let baked = contract::bake(plan, mail_data::Mail::new(true)).unwrap();', 'mail_data::Mail', 'mail_data::Mail::new(true)'],
      ['    let baked = contract::bake(plan, mail_data::Mail::new(3, "a, b")).unwrap();', 'mail_data::Mail', 'mail_data::Mail::new(3, "a, b")'],
      ['    let baked = contract::bake(compiled, mail_data::Mail(7)).unwrap();', 'mail_data::Mail', 'mail_data::Mail(7)'],
      // Literals whose characters would split or end a call, and numbers as Rust writes them.
      ["    let baked = contract::bake(plan, mail_data::Mail::new(',', ')')).unwrap();", 'mail_data::Mail', "mail_data::Mail::new(',', ')')"],
      // A character's quote opens no string, so a comment-like string after it is kept.
      ['    let baked = contract::bake(plan, mail_data::Mail::new(\'"\', "/*keep*/")).unwrap(); // a ) here', 'mail_data::Mail', 'mail_data::Mail::new(\'"\', "/*keep*/")'],
      ['    let baked = contract::bake(plan, mail_data::Mail::new(1e-3, 2_000u32, -4.5f64)).unwrap();', 'mail_data::Mail', 'mail_data::Mail::new(1e-3, 2_000u32, -4.5f64)'],
      // rustfmt's form: the call across lines, a comma after the source.
      ['    let baked = contract::bake(\n        plan,\n        mail_data::Mail::default(),\n    )\n    .unwrap();', 'mail_data::Mail', 'mail_data::Mail::default()'],
      ['    let baked = contract::bake(\n        plan, // the plan\n        mail_data::Mail::new(\n            false,\n        ),\n    );', 'mail_data::Mail', 'mail_data::Mail::new(false)'],
      // A path too long for its line: rustfmt breaks the empty call itself.
      ['    let baked = match contract::bake(\n        plan,\n        mail_data::Mail::default(\n        ),\n    ) {', 'mail_data::Mail', 'mail_data::Mail::default()'],
    ]) {
      script(text);
      expect(bakedRustSource(dir)).toEqual({ call: 'contract::bake', ty, expr });
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('a web build.rs whose data source the module cannot copy is named, with the forms it copies and the way for any other', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-module-source-'));
  const script = (text) => writeFileSync(resolve(dir, 'web/build.rs'), `fn main() {\n${text}\n}\n`);
  const fails = () => { try { buildModule('mail', resolve(dir, 'out'), false, dir); } catch (e) { return e.message; } return null; };
  try {
    mkdirSync(resolve(dir, 'web'));
    writeFileSync(resolve(dir, 'app.json'), '{}');
    // A local, a reference and a nested call: the generated module has none of build.rs's names.
    for (const source of [
      'mail_data::Mail::new(path)', 'source', 'mail_data::Mail::from(&config)', 'mail_data::Mail::new(mail_data::Mode::Fast)',
      // A range over a local, a builder chain (the module would copy only its first call), a free function and a
      // constant, which name no type for export!.
      'mail_data::Mail::new(0..end)', 'mail_data::Mail::new(false).with_auth(true)', 'mail_data::Mail::new(1)(2)',
      'mail_data::make(true)', 'mail_data::DEFAULT',
      // A bake's own constructor, which may answer nothing at run time.
      'mail_data::Mail::for_bake()',
    ]) {
      const text = `    let baked = contract::bake(plan, ${source}).unwrap();`;
      script(text);
      const said = fails();
      expect(said).toContain(`${resolve(dir, 'web/build.rs')} passes contract::bake a source the web build does not copy`);
      expect(said).toContain("or its `::default()` or `::new(…)` whose arguments are literals");
      expect(said).toContain("name it in app.json's rust.module.package");
    }
    // A call only in a comment is no call: the build has no Rust source to copy and says that.
    for (const text of ['    // let baked = contract::bake(plan, mail_data::Mail::new(true));', '    /* contract::bake(plan, mail_data::Mail::new(true)) */', '']) {
      script(text);
      expect(fails()).toContain('its web build bakes with no Rust data source');
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('a mixed bake selects its Rust source without copying the TypeScript composer', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-mixed-module-source-'));
  try {
    mkdirSync(resolve(dir, 'web'));
    writeFileSync(resolve(dir, 'app.json'), '{}');
    for (const expr of ['notes_data::Backup', 'notes_data::Backup::default()', 'notes_data::Backup::new()']) {
      writeFileSync(resolve(dir, 'web/build.rs'), `fn main() {
        // exact_js_bake::build_mixed_with(app, "web", &wrong::Source, names, compose);
        exact_js_bake::build_mixed_with(
          std::path::Path::new("../a,b"), "web", &${expr}, notes_data::RUST_SOURCES,
          |javascript| Box::new(notes_data::mixed(javascript, notes_data::Placement::Main)),
        ).unwrap();
      }`);
      expect(bakedRustSource(dir)).toEqual({ call: 'exact_js_bake::build_mixed_with', ty: 'notes_data::Backup', expr });
    }
    writeFileSync(resolve(dir, 'web/build.rs'), 'fn main() { exact_js_bake::build_mixed_with(app, "web", &notes_data::Backup::new(true), names, compose); }');
    expect(bakedRustSource(dir)).toEqual({ call: 'exact_js_bake::build_mixed_with', ty: 'notes_data::Backup', expr: 'notes_data::Backup::new(true)' });
    writeFileSync(resolve(dir, 'web/build.rs'), 'fn main() { exact_js_bake::build_mixed_with(app, "web", &notes_data::Backup::new(dir), names, compose); }');
    expect(() => buildModule('notes', resolve(dir, 'out'), false, dir)).toThrow('passes exact_js_bake::build_mixed_with a Rust source the web build cannot copy');
    writeFileSync(resolve(dir, 'web/build.rs'), 'fn main() { let example = "exact_js_bake::build_mixed_with("; }');
    expect(bakedRustSource(dir)).toBeNull();
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('web --check and --out --check leave published builds intact and remove their stages', () => {
  const root = resolve(import.meta.dir, '../..'), dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-web-check-')));
  const dist = resolve(dir, 'target/web-dist'), release = resolve(dir, 'dist');
  const snapshot = path => readdirSync(path, { recursive: true }).filter(name => statSync(resolve(path, name)).isFile())
    .sort().map(name => [name, readFileSync(resolve(path, name)).toString('base64')]);
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Check', app: { id: 'test.exact.check', name: 'Check' }, rust: false }));
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "hello"\n');
    const build = (...args) => spawnSync(process.execPath, ['host/web/build.mjs', 'check', '--render', 'none', ...args], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, EXACT_WEB_DIST: dist }, encoding: 'utf8',
    });
    for (const flags of [[], ['--out', release]]) {
      const path = flags.length ? release : dist;
      let result = build(...flags, '--check');
      expect(result.status, result.stdout + result.stderr).toBe(0);
      expect(existsSync(path)).toBe(false);
      result = build(...flags);
      expect(result.status, result.stdout + result.stderr).toBe(0);
      const before = snapshot(path);
      writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "checked change"\n');
      result = build(...flags, '--check');
      expect(result.status, result.stdout + result.stderr).toBe(0);
      expect(result.stdout).toContain('web build prerequisites ready');
      expect(snapshot(path)).toEqual(before);
      expect(readdirSync(dirname(path)).filter(name => name.startsWith('web-dist.stage-') || name.startsWith('dist.stage-'))).toEqual([]);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 120000);
