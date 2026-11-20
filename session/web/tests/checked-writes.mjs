// EXACT_TEST_TOOLS names the packaged exact binary for the workload readings.
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { browserEnv, command, passed, trace } from '../../../apps/forma-workload/tests/web-browser.mjs';
import { inStarter, profiles, style, workload } from '../../../apps/forma-workload/tests/web-reading.mjs';

const ids = ['author-accent', 'drag-roundness', 'drag-opacity', 'add-shadow', 'type-size'];
const steps = ids.map(id => workload.step.find(step => step.id === id));
const temp = mkdtempSync(join(tmpdir(), 'exact-checked-writes-'));
const timing = join(temp, 'stages.jsonl');
const output = process.argv[2];
const readings = [];
const failures = [];
const pending = {
  'drag-roundness': /roundness.*closed range/,
  'add-shadow': /box-shadow changes the document color scheme/,
};
const source = (app, file) => readFileSync(join(app, file), 'utf8');
const frame = page => page(() => document.body.sessionHost.frame().at);
const readStages = () => readFileSync(timing, 'utf8').trim().split('\n').filter(Boolean).map(JSON.parse);
const entries = {
  'author-accent': ['accent: color = inherit', 'accent: color = light-dark(#245f93, #8ec8fa)'],
  'drag-roundness': ['roundness: length = inherit', 'roundness: length = 12px  in 0px..24px  step=1px'],
  'drag-opacity': ['border-radius="control.radius"', 'border-radius="control.radius" opacity=0.8'],
  'add-shadow': ['border-radius="control.radius"', 'border-radius="control.radius" box-shadow="0px 2px 4px light-dark(#555555, #aaaaaa)"'],
  'type-size': ['font-variant-numeric="tabular-nums"', 'font-variant-numeric="tabular-nums" font-size="20px"'],
};
const readers = {
  'author-accent': ['color', 'rgb(36, 95, 147)', 'rgb(142, 200, 250)'],
  'drag-roundness': ['border-top-left-radius', '12px', '12px'],
  'drag-opacity': ['opacity', '0.8', '0.8'],
  'add-shadow': ['box-shadow', 'rgb(85, 85, 85) 0px 2px 4px 0px', 'rgb(170, 170, 170) 0px 2px 4px 0px'],
  'type-size': ['font-size', '20px', '20px'],
};

function request(app, env, row, value) {
  const args = row.token ? ['set-token', 'web', row.token] :
    ['set-style', 'web', row.node, '--property', row.property];
  return command(app, env, ...args, '--value', value);
}

async function presented(app, env, browser, row, value) {
  const { page } = browser;
  await page(() => {
    const host = document.body.sessionHost;
    const apply = host.setTokens;
    host.setTokens = function (...args) {
      window.exactWriteAt = performance.timeOrigin + performance.now();
      performance.mark('checked-write');
      return apply.apply(this, args);
    };
    window.resetExactWrite = () => { host.setTokens = apply; };
  });
  writeFileSync(timing, '');
  try {
    const { sample, entries: events } = await trace(browser, async () => {
      const call = await request(app, env, row, value);
      if (call.answer.verdict === 'pass')
        await page(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      return call;
    });
    if (sample.answer.verdict !== 'pass') return { sample };
    const marks = events.filter(event => event.name === 'checked-write');
    assert.equal(marks.length, 1, 'one application to the live page');
    const [mark] = marks;
    const renderer = events.filter(event => event.pid === mark.pid && event.tid === mark.tid && event.ts >= mark.ts);
    const commit = renderer.find(event => event.name === 'ProxyMain::BeginMainFrame::commit' && event.ph === 'X');
    const display = commit && renderer.find(event => event.name === 'AnimationFrame::Presentation' &&
      event.ts >= commit.ts + commit.dur && event.args?.begin_frame_id?.sequence_number > 0);
    assert(display, 'the renderer reported the edited frame as presented');
    const ms = await page(() => window.exactWriteAt) - sample.start + (display.ts - mark.ts) / 1000;
    assert(ms > 0, 'presentation follows input');
    const stages = readStages();
    return { sample, ms, stages };
  } finally {
    await page(() => window.resetExactWrite());
  }
}

async function sameSourceAfterRefusal(app, env, browser, row, bad, reason) {
  const { page } = browser;
  const before = [source(app, row.file), await frame(page), await style(page, row.node ?? row.reader, readers[row.id][0])];
  const { answer, start, end } = await request(app, env, row, bad);
  assert.equal(answer.verdict, 'findings', JSON.stringify(answer));
  assert.match(answer.findings.map(f => f.message).join('\n'), reason);
  assert.deepEqual([source(app, row.file), await frame(page), await style(page, row.node ?? row.reader, readers[row.id][0])], before);
  return { reason: answer.findings[0].message, checkpoint: answer.result.checkpoint, ms: end - start };
}

// A real route is needed for activation to adopt the startup DOM.
async function compareRelease(browser, html, nodes, property, light, dark) {
  const { page, cdp } = browser;
  const server = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch(request) {
      const headers = { 'content-type': 'text/html; charset=utf-8' };
      if (new URL(request.url).searchParams.has('inert')) headers['content-security-policy'] = "script-src 'none'";
      return new Response(html, { headers });
    },
  });
  const observed = (scheme, nodes, property) => {
    document.documentElement.style.colorScheme = scheme;
    return nodes.map(id => {
      const element = document.querySelector(`[data-testid="${id}"]`);
      return element && getComputedStyle(element).getPropertyValue(property);
    });
  };
  try {
    for (const inert of [true, false]) {
      const url = server.url + (inert ? '?inert=1' : '');
      await page(async url => {
        const cold = document.createElement('iframe');
        cold.id = 'cold-checked-write';
        const loaded = new Promise(resolve => { cold.onload = resolve; });
        cold.src = url;
        document.documentElement.append(cold);
        await loaded;
      }, url);
      try {
        const { frameTree } = await cdp('Page.getFrameTree');
        const child = frameTree.childFrames.find(({ frame }) => frame.url === url).frame;
        const { executionContextId: contextId } = await cdp('Page.createIsolatedWorld', { frameId: child.id });
        for (const [scheme, expected] of [['light', light], ['dark', dark]]) {
          const live = await page(observed, scheme, nodes, property);
          assert.deepEqual(live, nodes.map(() => expected), `${property} ${scheme}`);
          const expression = `(${observed})(...${JSON.stringify([scheme, nodes, property])})`;
          const answer = await cdp('Runtime.evaluate', { contextId, expression, returnByValue: true });
          assert(!answer.exceptionDetails, JSON.stringify(answer.exceptionDetails));
          assert.deepEqual(answer.result.value, live, 'release and live readers agree');
        }
      } finally {
        await page(() => document.getElementById('cold-checked-write').remove());
      }
    }
  } finally {
    server.stop(true);
  }
}

async function run(app, env, browser, row) {
  const { page } = browser;
  const file = row.file;
  const before = source(app, file);
  const unchanged = file === 'app.forma' ? 'app.contract' : 'app.forma';
  const other = source(app, unchanged);
  const oldFrame = await frame(page);
  const values = row.values ?? [row.value];
  const samples = [];
  for (const value of values) {
    const unchangedOpacity = row.id === 'drag-opacity' && value === '1';
    writeFileSync(timing, '');
    const result = unchangedOpacity
      ? { sample: await request(app, env, row, value), stages: readStages() }
      : await presented(app, env, browser, row, value);
    if (result.sample.answer.verdict !== 'pass') {
      assert.equal(source(app, file), before);
      assert.equal(source(app, unchanged), other);
      assert.deepEqual(await frame(page), oldFrame);
      throw Error(result.sample.answer.findings.map(f => f.message).join('\n'));
    }
    assert.equal(passed(result.sample).applied, 'kept');
    const full = result.stages.some(stage => stage.stage === 'boot route');
    assert.equal(full, row.id !== 'drag-opacity' || value === '1', `${row.id} ${value} preparation`);
    if (!full) {
      const lowered = result.stages.filter(stage => stage.stage === 'lower paint declarations');
      assert.equal(lowered.length, 1);
      assert.equal(lowered[0].work.style_records, 1);
    }
    samples.push({ value, ms: result.ms, stages: result.stages, path: full ? 'full' : 'short' });
  }
  const [from, to] = entries[row.id];
  const oldLine = before.split('\n').find(line => line.includes(from) && (!row.node || line.includes(`testId="${row.node}"`)));
  assert(oldLine, from);
  assert.equal(before.split(oldLine).length, 2, 'one source line is edited');
  const replaced = row.token ? oldLine.replace(from, to) : oldLine + to.slice(from.length);
  assert.equal(source(app, file), before.replace(oldLine, replaced));
  assert.equal(source(app, unchanged), other);
  const [property, light, dark] = readers[row.id];
  const nodes = row.token ? ['starter-primary', 'starter-secondary', 'starter-tertiary'] : [row.node];
  const releaseDir = join(app, row.id + '-release');
  passed(await command(app, env, '--static-web', 'build', '.', '--out', releaseDir));
  await compareRelease(browser, source(releaseDir, 'index.html'), nodes, property, light, dark);
  if (row.id === 'drag-opacity')
    await sameSourceAfterRefusal(app, env, browser, row, '20px', /opacity.*number/i);
  return samples;
}

async function controls(env) {
  const [accent, radius, opacity, shadow, size] = steps;
  await inStarter(temp, env, profiles.unthrottled, async (app, browser) => {
    const { page } = browser;
    await sameSourceAfterRefusal(app, env, browser, {
      id: 'author-accent', node: 'starter-primary', property: 'color', file: 'app.contract',
    }, '#335577', /binds .*color.*control\.accent/);
    const design = source(app, 'app.forma');
    const at = await frame(page);
    const staged = join(app, 'app.forma.edit');
    writeFileSync(staged, 'another writer');
    try {
      await sameSourceAfterRefusal(app, env, browser, accent, accent.value, /Restore write access/);
      assert.equal(source(app, 'app.forma.edit'), 'another writer');
      assert.equal(source(app, 'app.forma'), design);
      assert.deepEqual(await frame(page), at);
    } finally {
      rmSync(staged);
    }
    await sameSourceAfterRefusal(app, env, browser, radius, '12px', /beyond its style table/);
    const refused = await sameSourceAfterRefusal(app, env, browser, radius, '25px', /outside.*roundness.*range/);
    assert(refused.checkpoint, 'ranged refusal names the retained checkpoint');

    await sameSourceAfterRefusal(app, env, browser, shadow, '0px 2px 4px #555555', /differs beyond its styles/);
    const stagedSource = join(app, 'app.contract.edit');
    writeFileSync(stagedSource, 'another writer');
    try {
      await sameSourceAfterRefusal(app, env, browser, opacity, '0.9', /Restore write access/);
      assert.equal(source(app, 'app.contract.edit'), 'another writer');
    } finally {
      rmSync(stagedSource);
    }
    passed(await command(app, env, 'press', 'web', 'starter-primary'));

    passed(await request(app, env, size, size.value));
    assert.equal(await style(page, size.node, 'font-size'), '20px');
    passed(await request(app, env, opacity, '0.70'));
    assert.equal(await style(page, opacity.node, 'opacity'), '0.7');
    assert(source(app, 'app.contract').includes('opacity=0.70'));
    assert.equal(await page(() => document.querySelector('[data-testid="starter-count"]').textContent), '1 action');
  }, contract => {
    const designPath = join(temp, 'forma-starter', 'app.forma');
    const design = readFileSync(designPath, 'utf8');
    const declaration = 'roundness: length = inherit';
    assert.equal(design.split(declaration).length, 2);
    writeFileSync(designPath, design.replace(declaration, declaration + '  in 0px..24px  step=1px'));
    return contract;
  });
}

try {
  const env = { ...browserEnv(temp), EXACT_WEB_EDIT_TIMING: timing };
  const profilesToRun = output ? Object.entries(profiles) : [['unthrottled', profiles.unthrottled]];
  for (const [profile, definition] of profilesToRun) {
    for (let repeat = 0; repeat < (output ? 5 : 1); repeat++) {
      await inStarter(temp, env, definition, async (app, browser) => {
        for (const row of steps) {
          try {
            if (pending[row.id]) {
              const values = row.values ?? [row.value];
              const expected = row.id === 'drag-roundness' ? '0px' : 'none';
              assert.equal(await style(browser.page, row.node ?? row.reader, readers[row.id][0]), expected);
              const refusals = [];
              for (const value of values) {
                const refusal = await sameSourceAfterRefusal(app, env, browser, row, value, pending[row.id]);
                refusals.push({ value, ...refusal });
              }
              if (row.id === 'add-shadow')
                await sameSourceAfterRefusal(app, env, browser, row, '2px malformed', /box-shadow.*shadow/i);
              readings.push({ profile, repeat, id: row.id, browser: browser.browser, refusals });
            } else {
              const samples = await run(app, env, browser, row);
              readings.push({ profile, repeat, id: row.id, browser: browser.browser, samples });
            }
          } catch (error) {
            failures.push({ profile, repeat, id: row.id, reason: error.message });
            console.error(`${profile}/${row.id}: ${error.message}`);
          }
        }
      });
    }
  }
  if (output) writeFileSync(output, JSON.stringify({ readings, failures }, null, 2) + '\n');
  assert.equal(failures.length, 0, JSON.stringify(failures));
  const accepted = readings.filter(row => row.samples).length;
  console.log(`${accepted} workload edits presented and compiled, ${readings.length - accepted} refused before publication`);
  if (!output) await controls(env);
} finally {
  rmSync(temp, { recursive: true, force: true });
}
