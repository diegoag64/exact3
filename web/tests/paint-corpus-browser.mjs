// bun web/tests/paint-corpus-browser.mjs /tmp/paint-corpus
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { cdpBrowser } from '../../tools/browser/launch.mjs';
import { fixtureReady } from './support/browser.mjs';

const root = process.argv[2];
assert(root, 'give the directory of published corpus edits');
const json = file => JSON.parse(readFileSync(file, 'utf8'));
const fixtures = json(join(root, 'corpus.json'));
const kinds = new Map();
for (const row of fixtures) kinds.set(row.kind, (kinds.get(row.kind) ?? 0) + 1);
assert.equal(kinds.size, 5);
for (const count of kinds.values()) assert(count >= 51, 'each kind covers the publishing corpus');

let directory, documents;
const server = Bun.serve({
  hostname: '127.0.0.1', port: 0,
  fetch(request) {
    const url = new URL(request.url);
    const path = documents.get(url.pathname + url.search) ?? url.pathname.slice(1);
    const file = Bun.file(join(directory, path));
    return file.exists().then(exists => exists ? new Response(file) : new Response(null, { status: 404 }));
  },
});
const browser = await cdpBrowser();

function readPage(target, property, development, omittedStyle) {
  const excluded = new Set(['SCRIPT','STYLE','TEMPLATE','LINK']);
  const nodes = [...document.querySelectorAll('body,body *')].filter(node => !excluded.has(node.tagName));
  const text = node => [...node.childNodes].filter(child => child.nodeType === Node.TEXT_NODE).map(child => child.data);
  const owner = node => node.parentElement && nodes.indexOf(node.parentElement);
  const contents = nodes.map(node => [
    node.tagName, owner(node), node.dataset.testid ?? '', text(node),
    node.getAttribute('aria-label'), node.getAttribute('href'),
    node instanceof HTMLInputElement ? [node.value, node.checked] : null,
  ]);
  const styles = nodes.map(node => {
    const computed = getComputedStyle(node);
    return [...computed].map(name => computed.getPropertyValue(name));
  });
  const targetPaint = nodes.filter(node => node.dataset.testid === target)
    .map(node => getComputedStyle(node).getPropertyValue(property));
  const provenance = [];
  const host = document.body.sessionHost;
  if (development) {
    assertHost(host);
    const trace = { color: 'text_color', 'box-shadow': 'box_shadow' }[property] ?? property;
    for (const [i, node] of [...document.querySelectorAll('body [data-site]')].entries()) {
      const id = node.dataset.testid;
      provenance.push([id, host.styleTrace(String(i), trace), id ? host.inspect(id) : null]);
    }
    if (omittedStyle) {
      const ink = host.styleTrace(target, 'text_color');
      if (!ink.some(row => row.value === '#123456ff')) throw Error('the omitted colour does not inherit from its parent');
      provenance.push(ink);
    }
  }
  return { contents, styles, targetPaint, provenance, frame: host?.frame().at };
  function assertHost(actual) {
    if (!actual) throw new Error('development document has no session host');
  }
}

async function snapshot(fixture, name, url, { cold = false, edit, full = false, later } = {}) {
  directory = join(root, fixture.id, name);
  const development = name === 'live' || name === 'fresh';
  documents = new Map(development ? fixture.development : fixture.release);
  const { targetId, sessionId } = await browser.page();
  const send = (method, params) => browser.cdp.send(method, params, sessionId);
  const evaluate = async expression => {
    const answer = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    assert(!answer.exceptionDetails, JSON.stringify(answer.exceptionDetails));
    return answer.result.value;
  };
  const settle = () => evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');
  try {
    await send('Network.enable', {});
    await send('Network.setBlockedURLs', { urls: ['https://*'] });
    if (cold) await send('Emulation.setScriptExecutionDisabled', { value: true });
    const address = new URL(url, server.url).href;
    const navigation = await send('Page.navigate', { url: address });
    assert.equal(navigation.errorText, undefined);
    await fixtureReady({ evaluate }, `${fixture.app} ${fixture.kind} ${name} ${url}`,
      `location.href===${JSON.stringify(address)}&&document.readyState==='complete'`);
    if (!cold) await settle();
    if (edit) {
      const styles = full ? edit.fullStyles : edit.styles;
      const sites = full ? edit.fullSites : edit.sites;
      await evaluate(`document.body.sessionHost.setTokens(${JSON.stringify(styles)},${JSON.stringify(sites)})`);
    }
    if (later) {
      const result = await evaluate(`document.body.sessionHost.open(${JSON.stringify(later)})`);
      if (result.Err?.reason === 'UnknownRoute') return { standalone: true };
      assert.equal(result.Ok, later, `late route ${later}`);
      await settle();
    }
    const values = await evaluate(`(${readPage})(${JSON.stringify(fixture.target)},${JSON.stringify(fixture.property)},${development},${fixture.id === 'omitted-style'})`);
    assert(values.contents.length > 1, `${name} ${url} renders elements`);
    return values;
  } finally {
    await browser.cdp.send('Target.closeTarget', { targetId });
  }
}

function samePage(kept, rebuilt, reason) {
  for (const field of ['contents', 'styles', 'targetPaint', 'provenance']) {
    assert.deepEqual(kept[field], rebuilt[field], `${reason} ${field}`);
  }
}

let compared = 0, releasePhases = 0, laterRoutes = 0, standalone = 0, changedRelease = 0;
const failures = [];
try {
  for (const fixture of fixtures) {
    const edit = json(join(root, fixture.id, 'edit.json'));
    for (const [url] of fixture.development) {
      try {
        const kept = await snapshot(fixture, 'live', url, { edit });
        const full = await snapshot(fixture, 'live', url, { edit, full: true });
        const fresh = await snapshot(fixture, 'fresh', url);
        samePage(kept, full, 'short and full');
        samePage(kept, fresh, 'kept and rebuilt');
        assert.deepEqual(kept.frame, full.frame, 'browser accepted render revisions');
        compared++;

        const initial = fixture.development[0][0];
        if (url !== initial) {
          const moved = await snapshot(fixture, 'live', initial, { edit, later: url });
          const rebuilt = await snapshot(fixture, 'fresh', initial, { later: url });
          assert.equal(moved.standalone, rebuilt.standalone, 'same live route selection');
          if (moved.standalone) standalone++;
          else {
            samePage(moved, rebuilt, 'edit before mounting the route');
            laterRoutes++;
          }
        }
      } catch (error) {
        failures.push([fixture.app, fixture.kind, url, error.message.split('\n')[0]]);
      }
    }

    const affected = [0, 0];
    for (const [url] of fixture.release) {
      try {
        const targets = [];
        for (const [phase, cold] of [true, false].entries()) {
          const before = await snapshot(fixture, 'release-before', url, { cold });
          const edited = await snapshot(fixture, 'release', url, { cold });
          assert.deepEqual(edited.contents, before.contents, 'release paint edit preserves rendered markup and text');
          assert.equal(edited.targetPaint.length, before.targetPaint.length);
          affected[phase] += edited.targetPaint.filter((value, i) => value !== before.targetPaint[i]).length;
          targets.push(edited.targetPaint);
          releasePhases++;
        }
        assert.deepEqual(targets[0], targets[1], 'cold and activated release paint');
      } catch (error) {
        failures.push([fixture.app, fixture.kind, url, error.message.split('\n')[0]]);
      }
    }
    if (affected.every(count => count > 0)) changedRelease++;
    else failures.push([fixture.app, fixture.kind, 'no visible release change in one or both phases', affected]);
  }
  console.log(JSON.stringify({ offered: fixtures.length, compared, laterRoutes, standalone, releasePhases, changedRelease, failures }));
  assert.deepEqual(failures, []);
} finally {
  await browser.close();
  server.stop(true);
}
