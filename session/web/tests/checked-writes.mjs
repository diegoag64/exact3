// EXACT_TEST_TOOLS names the packaged exact binary for the workload readings.
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { browserEnv, command, passed, trace } from '../../../apps/forma-workload/tests/web-browser.mjs';
import { inStarter, profiles, starterObservations, style, workload } from '../../../apps/forma-workload/tests/web-reading.mjs';

const ids = ['author-accent', 'typed-spacing', 'drag-roundness', 'drag-opacity', 'add-shadow', 'type-size'];
const steps = ids.map(id => workload.step.find(step => step.id === id));
const only = process.env.EXACT_CHECKED_WRITE;
assert(!only || ids.includes(only), 'choose a checked-write step');
const temp = mkdtempSync(join(tmpdir(), 'exact-checked-writes-'));
const timing = join(temp, 'stages.jsonl');
const output = process.argv[2];
const readings = [];
const roundnessApplications = [];
const failures = [];
const source = (app, file) => readFileSync(join(app, file), 'utf8');
const frame = page => page(() => document.body.sessionHost.frame().at);
const readStages = () => readFileSync(timing, 'utf8').trim().split('\n').filter(Boolean).map(JSON.parse);
const entries = {
  'author-accent': ['accent: color = inherit', 'accent: color = light-dark(#245f93, #8ec8fa)'],
  'typed-spacing': ['padding=12', 'padding=16'],
  'drag-roundness': ['roundness: length = inherit', 'roundness: length = 12px  in 0px..24px  step=1px'],
  'drag-opacity': ['border-radius="control.radius"', 'border-radius="control.radius" opacity=0.8'],
  'add-shadow': ['border-radius="control.radius"', 'border-radius="control.radius" box-shadow="0px 2px 4px light-dark(#555555, #aaaaaa)"'],
  'type-size': ['font-variant-numeric="tabular-nums"', 'font-variant-numeric="tabular-nums" font-size="20px"'],
};
const readers = {
  'author-accent': ['color', 'rgb(36, 95, 147)', 'rgb(142, 200, 250)'],
  'typed-spacing': ['padding-top', '16px', '16px'],
  'drag-roundness': ['border-top-left-radius', '12px', '12px'],
  'drag-opacity': ['opacity', '0.8', '0.8'],
  'add-shadow': ['box-shadow', 'rgb(85, 85, 85) 0px 2px 4px 0px', 'rgb(170, 170, 170) 0px 2px 4px 0px'],
  'type-size': ['font-size', '20px', '20px'],
};

function request(app, env, row, value, options = []) {
  const args = row.token ? ['set-token', 'web', row.token] :
    ['set-style', 'web', row.node, '--property', row.property];
  return command(app, env, ...args, '--value', value, ...options);
}

async function presented(app, env, browser, row, value, options) {
  const { page } = browser;
  await page(() => {
    const host = document.body.sessionHost;
    const apply = host.setTokens;
    host.setTokens = function (...args) {
      window.exactWriteAt = performance.timeOrigin + performance.now();
      window.exactWriteSheet = typeof args[3] === 'string';
      performance.mark('checked-write');
      return apply.apply(this, args);
    };
    window.resetExactWrite = () => { host.setTokens = apply; };
  });
  writeFileSync(timing, '');
  try {
    const { sample, entries: events } = await trace(browser, async () => {
      const call = await request(app, env, row, value, options);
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
    assert(display, `${row.id} ${value}: the renderer reported the edited frame as presented (${commit ? 'commit present' : 'no commit'})`);
    const input_to_apply_ms = await page(() => window.exactWriteAt) - sample.start;
    const apply_to_feedback_ms = (display.ts - mark.ts) / 1000;
    if (row.id === 'author-accent') {
      const layouts = renderer.filter(event => event.name === 'Layout' && event.ts < display.ts);
      const installsScheme = await page(() => window.exactWriteSheet);
      assert(layouts.length <= Number(installsScheme), 'only a first paired accent can lay out the document');
    }
    const ms = input_to_apply_ms + apply_to_feedback_ms;
    assert(input_to_apply_ms >= 0 && apply_to_feedback_ms > 0, 'presentation follows input and application');
    const stages = readStages();
    return { sample, ms, stages, input_to_apply_ms, apply_to_feedback_ms };
  } finally {
    await page(() => window.resetExactWrite());
  }
}

async function sameSourceAfterRefusal(app, env, browser, row, bad, reason, options) {
  const { page } = browser;
  const snapshot = async () => {
    const { checkpoint } = passed(await command(app, env, 'show', 'web', 'starter-count'));
    const { why } = passed(await command(app, env, 'why', 'web', 'web/publication'));
    return {
      checkpoint, key: why.build.key, frame: await frame(page),
      contract: source(app, 'app.contract'), design: source(app, 'app.forma'),
      style: await style(page, row.node ?? row.reader, readers[row.id][0]),
    };
  };
  const before = await snapshot();
  const { answer, start, end } = await request(app, env, row, bad, options);
  assert.equal(answer.verdict, 'findings', JSON.stringify(answer));
  assert.match(answer.findings.map(f => f.message).join('\n'), reason);
  assert.equal(answer.result.checkpoint, before.checkpoint);
  assert.deepEqual(await snapshot(), before);
  return { reason: answer.findings[0].message, checkpoint: answer.result.checkpoint, ms: end - start };
}

function geometry() {
  return [...document.querySelectorAll('*')].flatMap(node => {
    if (node.id === 'cold-checked-write') return [];
    const { x, y, width, height } = node.getBoundingClientRect();
    if (node.closest('head') || node.matches('script,style,template,link')) {
      if (x || y || width || height) throw Error('An implementation element has a layout box');
      return [];
    }
    return [[node.localName, node.dataset?.testid ?? '', x, y, width, height]];
  });
}

// A real route is needed for activation to adopt the startup DOM.
async function compareRelease(browser, html, comparisons, radius) {
  const { page, cdp } = browser;
  const server = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch(request) {
      const headers = { 'content-type': 'text/html; charset=utf-8' };
      if (new URL(request.url).searchParams.has('inert')) headers['content-security-policy'] = "script-src 'none'";
      return new Response(html, { headers });
    },
  });
  const observed = (nodes, property) => {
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
        Object.assign(cold.style, {
          position: 'fixed', left: '0', top: '0', border: '0', visibility: 'hidden',
          width: document.documentElement.clientWidth + 'px', height: document.documentElement.clientHeight + 'px',
        });
        const loaded = new Promise(resolve => { cold.onload = resolve; });
        cold.src = url;
        document.documentElement.append(cold);
        await loaded;
      }, url);
      try {
        const { frameTree } = await cdp('Page.getFrameTree');
        const child = frameTree.childFrames.find(({ frame }) => frame.url === url).frame;
        const { executionContextId: contextId } = await cdp('Page.createIsolatedWorld', { frameId: child.id });
        if (radius) {
          const live = await page(geometry);
          const answer = await cdp('Runtime.evaluate', {
            contextId, expression: `(${geometry})()`, returnByValue: true,
          });
          assert(!answer.exceptionDetails, JSON.stringify(answer.exceptionDetails));
          assert.deepEqual(live, answer.result.value, `roundness ${radius} geometry (${inert ? 'before' : 'after'} activation)`);
        }
        for (const [nodes, property, ...expected] of comparisons) {
          for (const [index, scheme] of ['light', 'dark'].entries()) {
            await cdp('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: scheme }] });
            const args = [nodes, property];
            const live = await page(observed, ...args);
            if (expected[index] !== undefined)
              assert.deepEqual(live, nodes.map(() => expected[index]), `${property} ${scheme}`);
            const expression = `(${observed})(...${JSON.stringify(args)})`;
            const answer = await cdp('Runtime.evaluate', { contextId, expression, returnByValue: true });
            assert(!answer.exceptionDetails, JSON.stringify(answer.exceptionDetails));
            assert.deepEqual(answer.result.value, live, `${property} ${scheme}: release and live readers agree`);
          }
        }
        const action = await cdp('Runtime.evaluate', {
          contextId, returnByValue: true, awaitPromise: true,
          expression: `(async()=>{
            document.querySelector('[data-testid="starter-primary"]').click();
            await new Promise(resolve=>requestAnimationFrame(resolve));
            return document.querySelector('[data-testid="starter-count"]').textContent;
          })()`,
        });
        assert(!action.exceptionDetails, JSON.stringify(action.exceptionDetails));
        assert.equal(action.result.value, inert ? '0 actions' : '1 action', 'release activation');
      } finally {
        await page(() => document.getElementById('cold-checked-write').remove());
      }
    }
  } finally {
    await cdp('Emulation.setEmulatedMedia', { features: [] });
    server.stop(true);
  }
}

async function roundnessWitness(page) {
  await page(async () => {
    const witness = document.createElement('style');
    witness.id = 'roundness-paint-witness';
    witness.textContent = '[data-testid="starter-primary"]{background-color:#ddd!important}';
    document.head.append(witness);
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  });
}

async function roundnessApplication(app, env, { page }, row) {
  await page(() => {
    if (document.getElementById('roundness-paint-witness')) throw Error('Application must run without a paint witness');
    const host = document.body.sessionHost, apply = host.setTokens;
    host.setTokens = function (...args) {
      const result = apply.apply(this, args);
      const controls = ['starter-primary', 'starter-secondary', 'starter-tertiary'].map(id => {
        const node = host.node(id), style = getComputedStyle(node);
        return [node.getAttribute('data-exact-layout'), style.borderTopLeftRadius, style.boxSizing];
      });
      window.roundnessApplication = { controls, at: performance.timeOrigin + performance.now() };
      return result;
    };
  });
  const samples = [];
  for (const [index, value] of row.values.entries()) {
    const options = index === 0 ? ['--in', row.range, '--step', row.step] : [];
    const call = await request(app, env, row, value, options);
    assert.equal(passed(call).applied, 'kept');
    const { controls, at } = await page(() => window.roundnessApplication);
    assert.deepEqual(controls, Array.from({ length: 3 }, () => ['b', value, 'content-box']));
    assert(at >= call.start && at <= call.end, 'style readback occurred during the write');
    samples.push({ value, ms: at - call.start });
  }
  return samples;
}

async function run(app, env, browser, row) {
  const { page } = browser;
  const file = row.file;
  const before = source(app, file);
  const unchanged = file === 'app.forma' ? 'app.contract' : 'app.forma';
  const other = source(app, unchanged);
  const oldFrame = await frame(page);
  const radius = row.id === 'drag-roundness';
  if (radius && output) await roundnessWitness(page);
  const values = row.values ?? [row.value];
  const samples = [];
  let releaseDir = join(app, row.id + '-release');
  for (const value of values) {
    const unchangedOpacity = row.id === 'drag-opacity' && value === '1';
    writeFileSync(timing, '');
    const options = [];
    if (row.range && value === values[0]) {
      options.push('--in', row.range);
      if (row.step) options.push('--step', row.step);
    }
    const result = unchangedOpacity || (radius && !output)
      ? { sample: await request(app, env, row, value, options), stages: readStages() }
      : await presented(app, env, browser, row, value, options);
    if (result.sample.answer.verdict !== 'pass') {
      assert.equal(source(app, file), before);
      assert.equal(source(app, unchanged), other);
      assert.deepEqual(await frame(page), oldFrame);
      throw Error(result.sample.answer.findings.map(f => f.message).join('\n'));
    }
    assert.equal(passed(result.sample).applied, 'kept');
    const full = result.stages.some(stage => stage.stage === 'boot route');
    assert.equal(full, !['author-accent', 'drag-opacity'].includes(row.id) || value === '1', `${row.id} ${value} preparation`);
    if (!full) {
      const lowered = result.stages.filter(stage => stage.stage === 'lower paint declarations');
      assert.equal(lowered.length, 1);
      assert.equal(lowered[0].work.style_records, row.id === 'author-accent' ? 3 : 1);
    }
    if (radius) {
      assert.deepEqual(await Promise.all(['starter-primary', 'starter-secondary', 'starter-tertiary']
        .map(id => style(page, id, 'border-top-left-radius'))), [value, value, value]);
      releaseDir = join(app, row.id + '-' + value + '-release');
      passed(await command(app, env, '--static-web', 'build', '.', '--out', releaseDir));
      await compareRelease(browser, source(releaseDir, 'index.html'), [], value);
    }
    samples.push({ value, ms: result.ms, stages: result.stages, path: full ? 'full' : 'short',
      input_to_apply_ms: result.input_to_apply_ms, apply_to_feedback_ms: result.apply_to_feedback_ms });
  }
  if (radius && output) await page(() => document.getElementById('roundness-paint-witness').remove());
  const [from, to] = entries[row.id];
  const oldLine = before.split('\n').find(line => line.includes(from) && (!row.node || line.includes(`testId="${row.node}"`)));
  assert(oldLine, from);
  assert.equal(before.split(oldLine).length, 2, 'one source line is edited');
  assert.equal(oldLine.split(from).length, 2, 'one checked value on the edited line');
  const replaced = row.token || row.id === 'typed-spacing' ? oldLine.replace(from, to) : oldLine + to.slice(from.length);
  assert.equal(source(app, file), before.replace(oldLine, replaced));
  assert.equal(source(app, unchanged), other);
  const [property, light, dark] = readers[row.id];
  const nodes = row.token ? ['starter-primary', 'starter-secondary', 'starter-tertiary'] : [row.node];
  if (!radius) passed(await command(app, env, '--static-web', 'build', '.', '--out', releaseDir));
  const comparisons = [[nodes, property, light, dark]];
  if (radius) {
    for (const corner of ['top-right', 'bottom-right', 'bottom-left'])
      comparisons.push([nodes, `border-${corner}-radius`, light, dark]);
    comparisons.push([nodes, 'appearance', 'none', 'none'], [nodes, 'box-sizing', 'content-box', 'content-box']);
  }
  if (row.id === 'author-accent') comparisons.push([['starter'], 'color-scheme', 'light dark', 'light dark']);
  if (row.id === 'add-shadow') {
    const controls = ['starter-primary', 'starter-secondary', 'starter-tertiary'];
    const accent = source(app, 'app.forma').includes(entries['author-accent'][1]);
    comparisons.push([controls, 'color', ...(accent ? readers['author-accent'].slice(1) : [])]);
    comparisons.push([['starter'], 'color-scheme', 'light dark', 'light dark']);
  }
  await compareRelease(browser, source(releaseDir, 'index.html'), comparisons);
  if (row.id === 'author-accent') {
    for (const id of nodes) {
      const [trace] = passed(await command(app, env, 'why', 'web', id, 'text_color')).why.style;
      assert.equal(trace.origin.kind, 'token', id);
      assert.equal(trace.origin.name, 'control.accent', id);
      assert.deepEqual(trace.origin.links.map(range => source(app, range.file).slice(range.start, range.end)),
        ['control.accent = accent', entries['author-accent'][1]]);
    }
  }
  if (row.id === 'add-shadow') {
    const [trace] = passed(await command(app, env, 'why', 'web', row.node, 'box_shadow')).why.style;
    assert.equal(trace.value, await style(page, row.node, property));
    assert.equal(trace.origin.kind, 'authored');
  }
  if (row.id === 'add-shadow' && !output) {
    const next = '0px 3px 5px light-dark(#555555, #aaaaaa)';
    const inserted = source(app, file);
    const { sample, stages } = await presented(app, env, browser, row, next);
    assert.equal(passed(sample).applied, 'kept');
    assert.equal(source(app, file), inserted.replace(`box-shadow="${values.at(-1)}"`, `box-shadow="${next}"`));
    assert(!stages.some(stage => stage.stage === 'boot route'), 'paired shadow replacement uses short preparation');
    assert.deepEqual(stages.filter(stage => stage.stage === 'lower paint declarations')
      .map(stage => stage.work.style_records), [1]);
    const nextRelease = join(app, 'shadow-replacement-release');
    passed(await command(app, env, '--static-web', 'build', '.', '--out', nextRelease));
    comparisons[0] = [nodes, property, 'rgb(85, 85, 85) 0px 3px 5px 0px', 'rgb(170, 170, 170) 0px 3px 5px 0px'];
    await compareRelease(browser, source(nextRelease, 'index.html'), comparisons);
    console.log('shadow replacement lowered one paint record');
  }
  if (row.id === 'drag-opacity')
    await sameSourceAfterRefusal(app, env, browser, row, '20px', /opacity.*number/i);
  if (row.id === 'drag-roundness') {
    await sameSourceAfterRefusal(app, env, browser, row, '10px', /roundness.*differs from the declared range/,
      ['--in', '0px..16px']);
    await sameSourceAfterRefusal(app, env, browser, row, '10px', /roundness.*differs from the declared range/,
      ['--in', '0px..24px', '--step', '2px']);
    await sameSourceAfterRefusal(app, env, browser, row, '25px', /outside.*roundness.*range/);
  }
  return samples;
}

async function removalRefusesAnInterveningSave(env) {
  for (const seed of [false, true]) {
    await inStarter(temp, env, profiles.unthrottled, async (app, { page }) => {
      const target = 'starter-primary', property = 'opacity';
      const set = (...change) => command(app, env, 'set-style', 'web', target, '--property', property, ...change);
      const saved = passed(await set('--value', '0.7'));
      const original = source(app, 'app.contract');
      const external = original.replace('Start a task', 'External save');
      assert.notEqual(external, original);
      await page(seed => {
        const host = document.body.sessionHost, apply = host.setTokens;
        const raf = requestAnimationFrame, frames = [];
        host.setTokens = function (...args) {
          self.requestAnimationFrame = callback => frames.push(callback);
          const result = apply.apply(this, args);
          self.finishRemoval = () => {
            self.requestAnimationFrame = raf;
            for (const callback of frames) raf(callback);
          };
          return result;
        };
        if (seed) {
          const finish = host.finishEdit;
          host.finishEdit = (id, accepted) => finish(id, !accepted);
        }
      }, seed);
      const attempted = set('--remove');
      const deadline = performance.now() + 4000;
      while (!await page(() => typeof self.finishRemoval === 'function')) {
        assert(performance.now() < deadline, 'the removal must reach the browser offer');
        await Bun.sleep(2);
      }
      try {
        assert.equal(await style(page, target, property), '1', 'the candidate removes opacity');
        assert.equal(source(app, 'app.contract'), original, 'the offer leaves the file staged');
        writeFileSync(join(app, 'app.contract'), external);
      } finally {
        await page(() => self.finishRemoval());
      }
      const { answer } = await attempted;
      assert.equal(answer.verdict, 'findings', JSON.stringify(answer));
      assert.match(answer.findings.map(f => f.message).join('\n'), /app\.contract.*changed|source changed/i);
      assert.equal(answer.result.checkpoint, saved.checkpoint);
      assert.equal(source(app, 'app.contract'), external);
      const after = await style(page, target, property);
      if (seed) assert.equal(after, '1', 'accepting the refused removal leaks the candidate opacity');
      else assert.equal(after, '0.7', 'refusal restores the removed authored opacity');
    });
  }
  console.log('removalRefusesAnInterveningSave passed and detected the irreversible removal seed');
}

async function roundnessScrub(env) {
  const radius = steps.find(row => row.id === 'drag-roundness');
  const options = ['--in', radius.range, '--step', radius.step];
  await inStarter(temp, env, profiles.unthrottled, async (app, { page }) => {
    // A proposal that could become the first authored value carries the range.
    const qualified = { ...radius, token: `dial:${radius.token}` };
    const earlier = await Promise.all(radius.values.slice(0, -1)
      .map((value, i) => request(app, env, i % 2 ? qualified : radius, value, options)));
    for (const { answer } of earlier) {
      if (answer.verdict !== 'pass') {
        assert.match(answer.findings.map(f => f.message).join('\n'), /newer value superseded/);
      }
    }
    const last = radius.values.at(-1);
    assert.equal(passed(await request(app, env, qualified, last, options)).applied, 'kept');
    for (const id of ['starter-primary', 'starter-secondary', 'starter-tertiary'])
      assert.equal(await style(page, id, 'border-top-left-radius'), last);
    assert(source(app, radius.file).includes(entries[radius.id][1]));
    console.log('roundness scrub kept and saved its terminal 12px');
  });
}

async function roundnessSpellings(env) {
  const radius = steps.find(row => row.id === 'drag-roundness');
  const outcomes = [];
  for (const token of [radius.token, `dial:${radius.token}`]) {
    await inStarter(temp, env, profiles.unthrottled, async (app, { page }) => {
      const before = source(app, radius.file);
      const result = passed(await request(app, env, { ...radius, token }, '12px',
        ['--in', '0px..24px', '--step', '1px']));
      const design = source(app, radius.file);
      assert.equal(design, before.replace(...entries[radius.id]));
      assert.equal(await style(page, radius.reader, readers[radius.id][0]), '12px');
      assert.equal(result.applied, 'kept');
      assert.equal(result.diff.length, 2);
      outcomes.push({ design, diff: result.diff });
    });
  }
  assert.deepEqual(outcomes[0], outcomes[1]);
  console.log('Both roundness spellings authored the same declaration with the same diff.');
}

async function seededRoundness(env) {
  await inStarter(temp, env, profiles.unthrottled, async (app, browser) => {
    await browser.page(() => {
      const host = document.body.sessionHost, apply = host.setTokens;
      host.setTokens = function (styles, ...rest) {
        const reader = host.node('starter-tertiary');
        const key = reader.dataset.site;
        const prior = reader.getAttribute('style');
        const applied = apply.call(this, styles, ...rest);
        if (styles[key]?.includes('border-top-left-radius:12px')) reader.setAttribute('style', prior);
        return applied;
      };
    });
    const radius = steps.find(row => row.id === 'drag-roundness');
    await assert.rejects(run(app, env, browser, radius), error =>
      error.actual?.[2] === '10px' && error.expected?.[2] === '12px');
    console.log('roundness seed refused: tertiary reader kept 10px instead of 12px');
  });
}

async function seededRoundnessMarker(env) {
  await inStarter(temp, env, profiles.unthrottled, async (app, browser) => {
    await browser.page(() => {
      const host = document.body.sessionHost, apply = host.setTokens;
      let first = true;
      host.setTokens = function (...args) {
        const reader = host.node('starter-tertiary');
        if (!first) {
          reader.setAttribute('data-exact-layout', 'b');
          return apply.apply(this, args);
        }
        first = false;
        const set = reader.setAttribute;
        reader.setAttribute = function (name, value) {
          if (name !== 'data-exact-layout') set.call(this, name, value);
        };
        try {
          return apply.apply(this, args);
        } finally {
          delete reader.setAttribute;
        }
      };
    });
    const radius = steps.find(row => row.id === 'drag-roundness');
    await assert.rejects(run(app, env, browser, radius), error =>
      error.message.startsWith('roundness 2px geometry (before activation)')
        && error.actual?.find(row => row[1] === 'starter-tertiary')?.[5]
          !== error.expected?.find(row => row[1] === 'starter-tertiary')?.[5]);
    console.log('roundness marker seed refused: tertiary height differs from the saved 2px release');
  }, text => text.replace('testId="starter-tertiary"', 'testId="starter-tertiary" height=40 padding=6'));
}

async function seededShadow(env) {
  await inStarter(temp, env, profiles.unthrottled, async (app, browser) => {
    await browser.page(() => {
      const host = document.body.sessionHost, apply = host.setTokens;
      host.setTokens = function (styles, sites, edit, css) {
        if (typeof css !== 'string') throw Error('shadow seed received no candidate stylesheet');
        return apply.call(this, styles, sites, edit);
      };
    });
    const shadow = steps.find(row => row.id === 'add-shadow');
    await assert.rejects(run(app, env, browser, shadow), error =>
      error.message.startsWith('box-shadow dark') && error.actual?.[0].includes('rgb(85, 85, 85)'));
    console.log('shadow seed refused: dark preference kept the light shadow');
  });
}

async function countedEdits(env) {
  const radius = steps.find(row => row.id === 'drag-roundness');
  const shadow = steps.find(row => row.id === 'add-shadow');
  const marker = 'style[data-exact-edit-sheet]';
  for (const count of [8, 64]) {
    await inStarter(temp, env, profiles.unthrottled, async (app, { page }) => {
      assert.equal(await page(() => document.querySelector('[data-testid="marker"]').textContent), marker);
      await page(() => {
        window.writeObserver = new MutationObserver(records => window.editWrites.push(...records));
        window.editWrites = [];
        window.writeObserver.observe(document.body, {
          subtree: true, attributes: true, attributeFilter: ['style', 'data-exact-layout'],
        });
        window.writeObserver.observe(document.head, { subtree: true, childList: true });
      });
      const writes = () => page(() => {
        const records = window.editWrites.splice(0).concat(window.writeObserver.takeRecords());
        return {
          styles: records.filter(record => record.attributeName === 'style').map(record => record.target.dataset.testid).sort(),
          layouts: records.filter(record => record.attributeName === 'data-exact-layout').map(record => record.target.dataset.testid).sort(),
          sheets: records.filter(record => record.type === 'childList' && record.target.matches('style[data-exact-edit-sheet]')).length,
        };
      });
      const options = ['--in', radius.range, '--step', radius.step];
      passed(await request(app, env, radius, '12px', options));
      const readers = ['starter-primary', 'starter-secondary', 'starter-tertiary'];
      assert.deepEqual(await writes(), { styles: readers, layouts: readers, sheets: 0 });
      passed(await request(app, env, shadow, shadow.value));
      const acceptsShadow = writes => {
        assert.deepEqual(writes, { styles: ['starter-primary'], layouts: [], sheets: 1 });
      };
      acceptsShadow(await writes());
      await page(() => {
        const host = document.body.sessionHost, apply = host.setTokens;
        host.setTokens = function (...args) {
          const result = apply.call(this, ...args);
          host.node('marker').style.opacity = '0.5';
          return result;
        };
      });
      passed(await request(app, env, shadow, '0px 3px 5px #444444'));
      const excess = await writes();
      assert(excess.styles.includes('marker'));
      assert.throws(() => acceptsShadow(excess), error => error.actual?.styles.includes('marker'));
      console.log(`${count} retained rows: roundness wrote three styles and markers, shadow wrote one style and one sheet. Excess style write refused.`);
    }, source => source + `      text "${marker}" testId="marker"\n` + '      text "Unrelated"\n'.repeat(count - 1));
  }
}

async function controls(env) {
  const [accent, , radius, opacity, shadow, size] = steps;
  await inStarter(temp, env, profiles.unthrottled, async (app, browser) => {
    const { page } = browser;
    await sameSourceAfterRefusal(app, env, browser, {
      id: 'author-accent', node: 'starter-primary', property: 'color', file: 'app.contract',
    }, '#335577', /binds .*color.*control\.accent/);
    const design = source(app, 'app.forma');
    const at = await frame(page);
    const staged = join(app, 'app.forma.edit');
    mkdirSync(staged);
    try {
      await sameSourceAfterRefusal(app, env, browser, accent, accent.value, /Restore write access/);
      assert(statSync(staged).isDirectory());
      assert.equal(source(app, 'app.forma'), design);
      assert.deepEqual(await frame(page), at);
    } finally {
      rmSync(staged, { recursive: true });
    }
    await sameSourceAfterRefusal(app, env, browser, radius, '12px', /roundness.*closed range/);
    await sameSourceAfterRefusal(app, env, browser, shadow, '2px malformed', /box-shadow.*shadow/i);
    const stagedSource = join(app, 'app.contract.edit');
    mkdirSync(stagedSource);
    try {
      await sameSourceAfterRefusal(app, env, browser, opacity, '0.9', /Restore write access/);
      assert(statSync(stagedSource).isDirectory());
    } finally {
      rmSync(stagedSource, { recursive: true });
    }
    passed(await command(app, env, 'press', 'web', 'starter-primary'));

    passed(await request(app, env, size, size.value));
    assert.equal(await style(page, size.node, 'font-size'), '20px');
    passed(await request(app, env, opacity, '0.70'));
    assert.equal(await style(page, opacity.node, 'opacity'), '0.7');
    assert(source(app, 'app.contract').includes('opacity=0.70'));
    assert.equal(await page(() => document.querySelector('[data-testid="starter-count"]').textContent), '1 action');
  });
}

try {
  const env = { ...browserEnv(temp), EXACT_WEB_EDIT_TIMING: timing };
  const profilesToRun = output ? Object.entries(profiles) : [['unthrottled', profiles.unthrottled]];
  for (const [profile, definition] of profilesToRun) {
    for (let repeat = 0; repeat < (output ? 5 : 1); repeat++) {
      if (!only || only === 'drag-roundness') {
        const row = steps.find(row => row.id === 'drag-roundness');
        const samples = await inStarter(temp, env, definition,
          (app, browser) => roundnessApplication(app, env, browser, row));
        roundnessApplications.push({ profile, repeat, samples });
      }
      await inStarter(temp, env, definition, async (app, browser) => {
        if (!only) {
          for (const [id, sample] of Object.entries(await starterObservations(app, env, browser))) {
            readings.push({ profile, repeat, id, browser: browser.browser, samples: [{ ms: sample.ms }], observation: sample });
          }
        }
        for (const row of steps.filter(row => !only || row.id === only)) {
          try {
            const samples = await run(app, env, browser, row);
            readings.push({ profile, repeat, id: row.id, browser: browser.browser, samples });
          } catch (error) {
            failures.push({ profile, repeat, id: row.id, reason: error.message });
            console.error(`${profile}/${row.id}: ${error.message}`);
          }
        }
      });
    }
  }
  if (output) writeFileSync(output, JSON.stringify({ readings, roundnessApplications, failures }, null, 2) + '\n');
  assert.equal(failures.length, 0, JSON.stringify(failures));
  const accepted = readings.filter(row => row.samples).length;
  console.log(`${accepted} Starter steps passed across ${profilesToRun.length} profiles`);
  if (roundnessApplications.length)
    console.log(`${roundnessApplications.length} witness-free roundness scrubs applied all six values`);
  if (!output && !only) {
    await controls(env);
    await removalRefusesAnInterveningSave(env);
    await countedEdits(env);
    await roundnessSpellings(env);
    await roundnessScrub(env);
  }
  if (!output && (!only || only === 'drag-roundness')) {
    await seededRoundness(env);
    await seededRoundnessMarker(env);
  }
  if (!output && (!only || only === 'add-shadow')) await seededShadow(env);
} finally {
  rmSync(temp, { recursive: true, force: true });
}
