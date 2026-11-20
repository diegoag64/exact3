// bun apps/forma-workload/tests/web-findings.mjs /tmp/forma-web-reading.json /tmp/forma-findings
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { browserEnv, command, passed } from './web-browser.mjs';
import { edit, inStarter, measuredEdit, profiles, style } from './web-reading.mjs';

const target = 'starter-primary';
const appStyle = 'testId="starter-primary" press=increment';
const paint = source => {
  assert.equal(source.split(appStyle).length, 2, 'one starter control to prepare');
  return source.replace(appStyle, appStyle + ' opacity=1');
};

async function watch(page) {
  await page(() => {
    const host = document.body.sessionHost, apply = host.setTokens;
    const native = Element.prototype.getAttribute;
    host.setTokens = function (...tables) {
      const retained = new Set();
      let reads = 0;
      Element.prototype.getAttribute = function (name) {
        if (this.dataset.testid?.startsWith('retained-')) {
          retained.add(this.dataset.testid);
          reads++;
        }
        return native.call(this, name);
      };
      try {
        return apply.call(this, ...tables);
      } finally {
        Element.prototype.getAttribute = native;
        window.formaApply = { visits: retained.size, reads };
      }
    };
  });
}

async function coldRelease(app, env, { cdp, page }, edits) {
  const out = join(app, 'release');
  passed(await command(app, env, '--static-web', 'build', '.', '--out', out));
  const server = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch(request) {
      if (new URL(request.url).pathname !== '/') return new Response(null, { status: 404 });
      return new Response(Bun.file(join(out, 'index.html')), { headers: { 'Content-Type': 'text/html' } });
    },
  });
  const url = new URL('/', server.url).href;
  const check = async () => {
    for (const [id, property, value] of edits) assert.equal(await style(page, id, property), value, id + ' ' + property);
  };
  try {
    await cdp('Emulation.setScriptExecutionDisabled', { value: true });
    await cdp('Page.navigate', { url });
    await ready(page, url);
    await check();
    await cdp('Emulation.setScriptExecutionDisabled', { value: false });
    await cdp('Page.reload');
    await ready(page, url);
    const hit = await page(id => {
      const box = document.querySelector(`[data-testid="${id}"]`).getBoundingClientRect();
      return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    }, target);
    for (const type of ['mousePressed', 'mouseReleased']) await cdp('Input.dispatchMouseEvent', { type, ...hit, button: 'left', clickCount: 1 });
    assert.equal(await page(() => document.querySelector('[data-testid=starter-count]').textContent), '1 action');
    await check();
  } finally {
    server.stop(true);
  }
}

async function ready(page, url) {
  for (let n = 0; n < 200; n++) {
    if (await page(url => location.href === url && document.readyState === 'complete', url)) return;
    await Bun.sleep(15);
  }
  throw new Error('Release publication did not load');
}

const finalPaint = async page => {
  assert.equal(await style(page, target, 'opacity'), '0.8', 'final opacity was not delivered');
};

async function releaseSpacing(dir, env, definition) {
  return inStarter(dir, env, definition, async (app, browser) => {
    const { page } = browser;
    passed(await command(app, env, 'press', 'web', target));
    await page(() => { window.formaKept = document.body.sessionHost.node('starter-primary'); });
    await edit(app, env, page, 'starter', 'padding', '16');
    assert.equal(await style(page, 'starter', 'padding'), '16px');
    assert(await page(() => window.formaKept === document.body.sessionHost.node('starter-primary')));
    assert.equal(await page(() => document.body.sessionHost.node('starter-count').textContent), '1 action');
    await coldRelease(app, env, browser, [['starter', 'padding', '16px'], [target, 'opacity', '1'], [target, 'border-radius', '0px']]);
  });
}

async function tracePaint(dir, env) {
  return inStarter(dir, env, profiles.mobile_lab, async (app, browser) => {
    assert.equal(await style(browser.page, target, 'opacity'), '1');
    const result = await measuredEdit(app, env, browser, target, 'opacity', '0.8');
    await finalPaint(browser.page);
    await coldRelease(app, env, browser, [[target, 'opacity', '0.8']]);
    return result;
  }, paint);
}

async function cost(dir, env, definition, retained) {
  return inStarter(dir, env, definition, async (app, browser) => {
    const { page } = browser;
    const count = await page(() => document.querySelectorAll('[data-testid^=retained-]').length);
    assert.equal(count, retained, 'all generated retained rows must be published');
    assert.equal(await style(page, target, 'opacity'), '1');
    await watch(page);
    const sample = await edit(app, env, page, target, 'opacity', '0.8');
    await finalPaint(page);
    const work = await page(() => window.formaApply);
    assert.equal(await page(() => document.querySelectorAll('[data-testid^=retained-]').length), retained);
    return { retained, ...work, ms: sample.ms };
  }, source => paint(source) + Array.from({ length: retained }, (_, n) => `      text "Retained" testId="retained-${n}"\n`).join(''));
}

function proportional(counts) {
  for (const { retained, visits } of counts) assert.equal(visits, 0, `paint edit visited ${visits} of ${retained} unchanged rows`);
}

async function seed(dir, env) {
  await inStarter(dir, env, profiles.unthrottled, async (app, { page }) => {
    await edit(app, env, page, target, 'opacity', '0.7');
    await assert.rejects(finalPaint(page), /final opacity was not delivered/);
  }, paint);
}

const [readingPath, out] = process.argv.slice(2);
assert(readingPath && out, 'give the reading JSON and a directory outside the worktree for traces');
const reading = JSON.parse(readFileSync(readingPath, 'utf8'));
const slowest = reading.runs.reduce((a, b) => a.rows['typed-spacing'].ms > b.rows['typed-spacing'].ms ? a : b);
const dir = mkdtempSync(join(tmpdir(), 'forma-find-'));
mkdirSync(out, { recursive: true });
try {
  const env = browserEnv(dir);
  const { sample, entries } = await tracePaint(dir, env);
  writeFileSync(join(out, 'authored-opacity-control-trace.json'), JSON.stringify({ traceEvents: entries }));
  const layout = JSON.parse(readFileSync(readingPath + '.typed-spacing-trace.json', 'utf8'));
  assert.equal(layout.ms, slowest.rows['typed-spacing'].ms);
  writeFileSync(join(out, 'typed-spacing-trace.json'), JSON.stringify(layout));
  await releaseSpacing(dir, env, profiles[slowest.profile]);
  const costs = {};
  for (const [name, definition] of Object.entries(profiles)) {
    const counts = [];
    for (const size of [0, 8, 64, 512]) counts.push(await cost(dir, env, definition, size));
    proportional(counts.slice(0, 1));
    assert.throws(() => proportional(counts), /paint edit visited [1-9]\d* of 8 unchanged rows/, 'awaited constant-work paint edit passed');
    for (const { retained, visits } of counts.slice(1)) assert.equal(visits, retained, 'awaited full retained-row walk');
    costs[name] = counts;
  }
  await seed(dir, env);
  const traces = { 'typed-spacing': slowest.rows['typed-spacing'], 'authored-opacity-control': sample };
  writeFileSync(join(out, 'findings.json'), JSON.stringify({ slowest: slowest.profile, traces, costs }, null, 2));
  console.log('Two traces, eight count samples, two cold release comparisons, one final-value seed');
} finally {
  rmSync(dir, { recursive: true, force: true });
}
