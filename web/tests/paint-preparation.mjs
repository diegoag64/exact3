// CARGO_INCREMENTAL=0 bun web/tests/paint-preparation.mjs /tmp/paint-preparation.json [baseline.json]
import assert from 'node:assert/strict';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createConnection } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { browserEnv, command, now, passed, trace } from '../../apps/forma-workload/tests/web-browser.mjs';
import { edit, inStarter, profiles, style } from '../../apps/forma-workload/tests/web-reading.mjs';

const [output, baseline] = process.argv.slice(2);
assert(output, 'give an output path for the edit readings');
const temp = mkdtempSync(join(tmpdir(), 'exact-paint-preparation-'));
const timing = join(temp, 'stages.jsonl');
const target = 'starter-primary';
const anchor = 'testId="starter-primary" press=increment';
function fixture(source, rows) {
  assert.equal(source.split(anchor).length, 2, 'one starter control to edit');
  return source.replace(anchor, anchor + ' opacity=1') +
    Array.from({ length: rows }, (_, n) => `      text "Retained" testId="retained-${n}"\n`).join('');
}
async function presentedEdit(app, env, browser) {
  const { page } = browser;
  await page(() => {
    const host = document.body.sessionHost, apply = host.setTokens;
    host.setTokens = function (...tables) {
      window.paintPrepStart = performance.timeOrigin + performance.now();
      performance.mark('paint-prep-start');
      try { return apply.call(this, ...tables); }
      finally { performance.mark('paint-prep-end'); }
    };
  });
  const { sample, entries } = await trace(browser, async () => {
    const sample = await edit(app, env, page, target, 'opacity', '0.8');
    await page(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    return sample;
  });
  const mark = name => {
    const found = entries.filter(e => e.name === name);
    assert.equal(found.length, 1, name);
    return found[0];
  };
  const start = mark('paint-prep-start'), end = mark('paint-prep-end');
  const renderer = entries.filter(e => e.pid === start.pid && e.tid === start.tid && e.ts >= end.ts);
  const paint = renderer.find(e => e.name === 'Paint');
  const display = paint && renderer.filter(e => e.name === 'AnimationFrame::Presentation' && e.ts >= paint.ts
    && e.args?.begin_frame_id?.sequence_number > 0)
    .sort((a, b) => a.ts - b.ts)[0];
  if (!display) {
    writeFileSync(output + '.missing-feedback.json', JSON.stringify({ traceEvents: entries }));
    throw new Error('the edited renderer frame did not reach Chromium presentation feedback');
  }
  const apply = await page(() => window.paintPrepStart);
  const frame = (display.ts - end.ts) / 1000, pageWrite = (end.ts - start.ts) / 1000;
  const viz = entries.some(feedback => feedback.name === 'FramePresented' && feedback.ts === display.ts);
  return { input: sample.start, apply, frame, pageWrite, viz, ms: apply - sample.start + pageWrite + frame };
}
function countCompilations(stages) {
  const count = stages.filter(row => row.stage === 'compile source' || row.stage === 'compile edit preflight').length;
  assert.equal(count, 1, 'one source compilation per accepted paint edit');
}

function countPreparation(stages) {
  const routeWork = stages.filter(row => row.stage === 'boot route' || row.stage === 'project route');
  assert.equal(routeWork.length, 0, 'a kept paint edit prepared a route');
  assert.equal(stages.filter(row => row.stage === 'select routes').length, 0);
  const compared = stages.filter(row => row.stage === 'compare paint plan');
  assert.equal(compared.length, 1, 'one plan comparison per accepted edit');
  assert.equal(compared[0].work.changes, 1, 'one changed paint binding');
  const lowered = stages.filter(row => row.stage === 'lower paint declarations');
  assert.equal(lowered.length, 1, 'one declaration preparation per accepted edit');
  assert.equal(lowered[0].work.style_records, 1, 'only the changed node-style record is lowered');
}

function countSiteShift(stages) {
  const shifted = stages.filter(row => row.stage === 'shift development ranges');
  assert.equal(shifted.length, 1, 'one development range shift per paint edit');
  assert.deepEqual(shifted[0].work, { shifts: 1, sites: 0 });
  assert.equal(stages.filter(row => row.stage === 'refresh development sites').length, 0);
  assert(stages.at(-1).work.bytes <= 512, 'paint edit wire is bounded independently of retained sites');
}

// All values come from one client clock. Separate connections let requests overlap
// while each connection still obeys the session's request/reply sequence.
function residentSocket(app) {
  const root = join(app, '.exact');
  const names = readdirSync(root).filter(name => /^[a-f0-9]{8}$/.test(name));
  assert.equal(names.length, 1, 'one resident session');
  let digest = 0xcbf29ce484222325n;
  for (const byte of Buffer.from(realpathSync(join(root, names[0])))) {
    digest = BigInt.asUintN(64, (digest ^ BigInt(byte)) * 0x100000001b3n);
  }
  return join(tmpdir(), 'exact-sock-' + digest.toString(16).padStart(16, '0'));
}
async function paintConnection(path) {
  const socket = createConnection(path);
  await new Promise((resolve, reject) => {
    socket.once('connect', resolve);
    socket.once('error', reject);
  });
  return socket;
}
function submitPaint(socket, value) {
  const start = now();
  const record = { set_style: { test_id: target, property: 'opacity', value } };
  return new Promise((resolve, reject) => {
    let text = '';
    socket.once('error', reject);
    socket.once('end', () => reject(new Error('session closed without answering the edit')));
    socket.setEncoding('utf8');
    socket.on('data', chunk => {
      text += chunk;
      if (!text.endsWith('\n')) return;
      socket.end();
      const reply = JSON.parse(text);
      const answer = reply.result.Ok;
      const edit = answer?.edited?.host ?? answer?.host;
      assert(edit, text);
      resolve({ start, end: now(), value, answer: edit.result });
    });
    socket.write(JSON.stringify({ seq: 1, op: { host: { host: 'web', record } } }) + '\n');
  });
}
async function scrub(app, env, browser, hold) {
  const { page } = browser;
  await page((id, hold) => {
    const host = document.body.sessionHost, apply = host.setTokens;
    window.paintScrubWrites = [];
    host.setTokens = function (...tables) {
      if (hold) {
        hold = false;
        const request = window.requestAnimationFrame;
        const waiting = [];
        window.requestAnimationFrame = callback => waiting.push(callback);
        window.releasePaintScrub = () => {
          window.requestAnimationFrame = request;
          for (const callback of waiting) request(callback);
        };
      }
      const started = performance.now();
      const result = apply.call(this, ...tables);
      const pageMs = performance.now() - started;
      const value = getComputedStyle(host.node(id)).opacity;
      window.paintScrubWrites.push({ value, pageMs, stamp: performance.timeOrigin + performance.now() });
      performance.mark('paint-scrub-' + value);
      return result;
    };
  }, target, hold);
  const values = Array.from({ length: 30 }, (_, i) => ((20 + i) / 100).toFixed(2));
  const sockets = await Promise.all(values.map(() => paintConnection(residentSocket(app))));
  const { sample, entries } = await trace(browser, async () => {
    const calls = [];
    if (hold) {
      calls.push(submitPaint(sockets[0], values[0]));
      const deadline = performance.now() + 4000;
      while (!await page(() => typeof window.releasePaintScrub === 'function')) {
        assert(performance.now() < deadline, 'the first edit must reach the browser hold before the scrub');
        await Bun.sleep(5);
      }
    }
    const start = performance.now();
    for (let i = hold ? 1 : 0; i < values.length; i++) {
      await Bun.sleep(Math.max(0, start + i * 1000 / 60 - performance.now()));
      calls.push(submitPaint(sockets[i], values[i]));
    }
    if (hold) {
      assert.equal(await page(() => {
        if (typeof window.releasePaintScrub !== 'function') return false;
        window.releasePaintScrub();
        return true;
      }), true, 'the first edit reached the browser hold');
    }
    const answers = await Promise.all(calls);
    const last = values.at(-1);
    const finalOnScreen = await style(page, target, 'opacity');
    assert.equal(finalOnScreen, last);
    assert(readFileSync(join(app, 'app.contract'), 'utf8').includes('opacity=' + last), 'the final value is saved');
    assert(answers.at(-1).answer.Ok, JSON.stringify(answers.at(-1).answer));
    await page(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(resolve)))));
    return { answers, finalOnScreen, writes: await page(() => window.paintScrubWrites) };
  });
  const compiles = readFileSync(env.EXACT_WEB_EDIT_TIMING, 'utf8').trim().split('\n')
    .map(JSON.parse).filter(row => row.stage === 'compile source').length;
  const kept = sample.answers.filter(row => row.answer.Ok).length;
  assert.equal(sample.writes.length, kept);
  if (hold) {
    assert.equal(Number(sample.writes[0].value), Number(values[0]), 'the hold captures the first offered value');
    assert.equal(compiles, 2, 'the held edit and latest queued value are the only compilations');
  }
  const superseded = sample.answers.length - kept;
  for (const row of sample.answers.filter(row => !row.answer.Ok)) {
    const error = row.answer.Err;
    assert(error.id === 'session.refused' && /superseded/.test(error.message), JSON.stringify(row.answer));
  }
  const marks = entries.filter(e => e.name.startsWith('paint-scrub-')).sort((a, b) => a.ts - b.ts);
  assert.equal(marks.length, sample.writes.length);
  const presented = [];
  for (let i = 0; i < marks.length; i++) {
    const mark = marks[i];
    const renderer = entries.filter(e => e.pid === mark.pid && e.tid === mark.tid
      && e.ts >= mark.ts && e.ts < (marks[i + 1]?.ts ?? Infinity));
    // An opacity update can commit a layer without issuing a Paint event.
    const commit = renderer.find(e => e.name === 'ProxyMain::BeginMainFrame::commit' && e.ph === 'X');
    const display = commit && renderer.find(e => e.name === 'AnimationFrame::Presentation'
      && e.ts >= commit.ts + commit.dur && e.args?.begin_frame_id?.sequence_number > 0);
    if (display) presented.push({
      value: sample.writes[i].value, stamp: sample.writes[i].stamp + (display.ts - mark.ts) / 1000,
      viz: entries.some(e => e.name === 'FramePresented' && e.ts === display.ts),
    });
  }
  if (presented.at(-1)?.value !== sample.finalOnScreen)
    writeFileSync(output + '.missing-feedback.json', JSON.stringify({ traceEvents: entries, writes: sample.writes }));
  assert.equal(presented.at(-1)?.value, sample.finalOnScreen, 'the last edit reaches Chromium presentation feedback');
  const percentile = samples => {
    const sorted = samples.sort((a,b) => a-b);
    const at = p => sorted[Math.ceil(sorted.length * p) - 1];
    return { p50: at(0.5), p95: at(0.95) };
  };
  const byValue = new Map(sample.answers.map(answer => [Number(answer.value), answer]));
  const shown = presented.map(frame => frame.stamp - byValue.get(Number(frame.value)).start);
  return { hold, offered: values.length, compiles, kept, superseded, presented,
    page: percentile(sample.writes.map(row => row.pageMs)),
    paint: percentile(shown),
    edit: percentile(sample.answers.filter(row => row.answer.Ok).map(row => row.end - row.start)),
    finalOnScreen: sample.finalOnScreen, finalInputToPresented: shown.at(-1) };
}

async function refusals(app, env, browser) {
  const { page } = browser;
  const imported = join(app, 'paint-note.contract');
  const sourcePath = join(app, 'app.contract');
  const temporary = join(app, 'app.contract.edit');
  const valid = readFileSync(imported, 'utf8');
  const saved = readFileSync(sourcePath, 'utf8');
  const submit = (value, id = target) => command(app, env, 'set-style', 'web', id, '--property', 'opacity', '--value', value);
  const snapshot = () => page(id => {
    const host = document.body.sessionHost;
    const omitted = host.styleTrace(id, 'text_color')[0].origin.record.applying;
    return { at: host.frame().at, value: host.style(id, 'opacity'),
      later: host.inspect('retained-0').site.source, omitted };
  }, target);
  const build = async (dir = app) => passed(await command(dir, env, 'why', 'web', 'web/publication')).why.build;
  const before = await snapshot(), beforeBuild = await build();

  const check = async (message, hasCompileError) => {
    writeFileSync(env.EXACT_WEB_EDIT_TIMING, '');
    const returned = (await submit('0.8', hasCompileError ? 'retained-0' : target)).answer;
    const diagnostic = returned.findings.find(f => f.id === 'session.refused');
    assert.match(diagnostic?.message ?? '', message, JSON.stringify(returned));
    const stages = readFileSync(env.EXACT_WEB_EDIT_TIMING, 'utf8').trim().split('\n').map(JSON.parse);
    countCompilations(stages);
    assert.equal(stages.find(s => s.stage === 'compile source').work.accepted, !hasCompileError);
    assert(!stages.some(s => s.stage === 'serialize edit'));
    assert.deepEqual(await snapshot(), before);
    assert.deepEqual(await build(), beforeBuild);
    assert.equal(readFileSync(sourcePath, 'utf8'), saved);
    return diagnostic;
  };

  writeFileSync(imported, 'component PaintNote\n  view\n    text (true + 1)\n');
  const diagnostic = await check(/the edited app does not compile/, true);
  assert.equal(diagnostic.range?.file, 'paint-note.contract');
  assert.equal(diagnostic.range?.line, 3);
  writeFileSync(imported, valid);

  mkdirSync(temporary);
  await check(/Restore write access/, false);
  assert(statSync(temporary).isDirectory());
  rmSync(temporary, { recursive: true });

  for (const [index, value] of ['0.8', '0.75'].entries()) {
    const answer = (await submit(value)).answer;
    assert.equal(answer.verdict, 'pass', JSON.stringify(answer));
    const actual = await snapshot(), bytes = index + 2;
    assert.equal(actual.value, value);
    assert.equal(actual.at.presented, before.at.presented + index + 1);
    for (const [observed, original] of [[actual.later, before.later], [actual.omitted, before.omitted]]) {
      assert.equal(observed.start, original.start + bytes);
      assert.equal(observed.end, original.end + bytes);
    }
    assert.equal(actual.omitted.col, before.omitted.col + bytes);
    assert.equal(actual.omitted.end_col, before.omitted.end_col + bytes);
    const fresh = mkdtempSync(join(tmpdir(), 'exact-paint-fresh-'));
    try {
      cpSync(app, fresh, { recursive: true, filter: path => path !== join(app, '.exact') });
      passed(await command(fresh, env, 'open', 'web', '/'));
      assert.equal((await build()).key, (await build(fresh)).key,
        'resident publication receipt uses the fresh accepted source key');
    } finally {
      try {
        passed(await command(fresh, env, 'close'));
      } finally {
        rmSync(fresh, { recursive: true, force: true });
      }
    }
  }
  console.log('Compiler refusal retained its imported range. A source-stage abort kept all accepted records. Two later values shifted both provenance readers.');
}

const samples = {};
const readRows = page => page(() => document.querySelectorAll('[data-testid^=retained-]').length);
try {
  const env = { ...browserEnv(temp), EXACT_WEB_EDIT_TIMING: timing };
  if (process.env.EXACT_PAINT_SCRUB) {
    writeFileSync(timing, '');
    const size = process.env.EXACT_PAINT_ROWS;
    const sizes = size ? [Number(size)] : [8, 64, 512];
    assert(sizes.every(rows => Number.isSafeInteger(rows) && rows >= 0));
    for (const rows of sizes) {
      writeFileSync(timing, '');
      const sample = await inStarter(temp, env, profiles.unthrottled,
        (app, browser) => scrub(app, env, browser, process.env.EXACT_PAINT_SCRUB === 'hold'),
        source => fixture(source, rows));
      samples[rows] = sample;
      writeFileSync(output, JSON.stringify(samples, null, 2) + '\n');
      console.log(JSON.stringify({rows, ...sample, presented: sample.presented.length}));
    }
  }
  const rows = process.env.EXACT_PAINT_ROWS ? [Number(process.env.EXACT_PAINT_ROWS)] : [8, 64, 512];
  const repeats = Number(process.env.EXACT_PAINT_SAMPLES ?? 5);
  assert(Number.isSafeInteger(repeats) && repeats > 0);
  for (const size of process.env.EXACT_PAINT_SCRUB || process.env.EXACT_PAINT_CHECK_REFUSALS === 'only' ? [] : rows) {
    assert(Number.isSafeInteger(size) && size >= 0);
    samples[size] = [];
    for (let attempt = 0; samples[size].length < repeats; attempt++) {
      assert(attempt < repeats + 3, `${repeats} compositor readings at ${size} rows`);
      writeFileSync(timing, '');
      const row = await inStarter(temp, env, profiles.unthrottled, async (app, browser) => {
        const { page } = browser;
        assert.equal(await readRows(page), size);
        assert.equal(await style(page, target, 'opacity'), '1');
        const sample = await presentedEdit(app, env, browser);
        assert.equal(await style(page, target, 'opacity'), '0.8');
        assert.equal(await readRows(page), size);
        const stages = readFileSync(timing, 'utf8').trim().split('\n').map(line => JSON.parse(line));
        const first = stages[0], last = stages.at(-1);
        if (process.env.EXACT_PAINT_CHECK_COMPILATIONS) {
          countCompilations(stages);
          const compile = stages.find(row => row.stage === 'compile source');
          assert.throws(() => countCompilations([...stages, { ...compile, stage: 'compile edit preflight' }]),
            /one source compilation per accepted paint edit/);
        }
        const located = stages.find(row => row.stage === 'locate source literal');
        assert(located, 'the edited literal was located');
        if (baseline) countPreparation(stages);
        assert.equal(last.stage, 'serialize edit');
        if (process.env.EXACT_PAINT_CHECK_SHIFT) countSiteShift(stages);
        const { apply, frame, input, pageWrite } = sample;
        const beforePage = first.end - first.ms;
        assert(input <= beforePage && last.end <= apply && frame >= 0);
        return {
          browser: browser.browser, ms: sample.ms, stages,
          inputAndSessionCheck: beforePage - input,
          preparation: last.end - beforePage,
          transport: apply - last.end,
          pageWrite, frame, viz: sample.viz,
        };
      }, source => fixture(source, size)).catch(error => {
        if (error.message !== 'the edited renderer frame did not reach Chromium presentation feedback') throw error;
        console.warn(`No compositor feedback at ${size} rows (attempt ${attempt + 1})`);
        return null;
      });
      if (row) {
        samples[size].push(row);
        writeFileSync(output, JSON.stringify(samples, null, 2) + '\n');
      }
    }
    const endToEnd = samples[size].map(s => s.ms).sort((a, b) => a - b);
    const prePage = samples[size].map(row => row.inputAndSessionCheck + row.preparation + row.transport).sort((a, b) => a - b);
    const p50 = endToEnd[Math.ceil(repeats * 0.5) - 1];
    const p95 = endToEnd[Math.ceil(repeats * 0.95) - 1];
    console.log(JSON.stringify({ size, p50, p95, prePage, withinBudget: p50 <= 33 && p95 <= 50 }));
  }
  if (process.env.EXACT_PAINT_CHECK_REFUSALS) {
    await inStarter(temp, env, profiles.unthrottled, (app, browser) => refusals(app, env, browser), source => {
      writeFileSync(join(temp, 'forma-starter', 'paint-note.contract'),
        'component PaintNote\n  view\n    text "Imported"\n');
      return 'use PaintNote from "./paint-note.contract"\n' + fixture(source, 8) + '      PaintNote()\n';
    });
  }
  if (baseline) {
    const old = JSON.parse(readFileSync(baseline));
    assert.throws(() => countPreparation(old[64][0].stages), /a kept paint edit prepared a route/);
    console.log('Full preparation seed refused because it prepared a route.');
  }
} finally {
  rmSync(temp, { recursive: true, force: true });
}
