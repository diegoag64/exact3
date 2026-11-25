// The checked writes have their own packaged reading in session/web/tests/checked-writes.mjs.
// CARGO_INCREMENTAL=0 bun apps/forma-workload/tests/web-reading.mjs /tmp/forma-web-reading.json
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { cpSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { firstPaintAfter, rendererAt, rendererFrames } from '../../../web/tests/bar-frames.mjs';
import { bakeEnv, browserEnv, command, connect, passed, profile, root, trace } from './web-browser.mjs';

const fromRoot = path => readFileSync(join(root, path), 'utf8');
export const workload = Bun.TOML.parse(fromRoot('apps/forma-workload/session.toml'));
export const profiles = {
  unthrottled: { viewport: [1280, 900], cpu_slowdown: 1 },
  mobile_lab: Bun.TOML.parse(fromRoot('apps/web-fixture/bar.toml')).profiles.mobile_lab,
};
const step = id => workload.step.find(row => row.id === id);
const hash = bytes => createHash('sha256').update(bytes).digest('hex');
const text = (app, name) => readFileSync(join(app, name), 'utf8');
const source = app => text(app, 'app.contract');
const authoredFiles = app => readdirSync(app).sort()
  .filter(name => name.endsWith('.contract') || name === 'app.forma');
const snapshot = (app, files = authoredFiles(app)) =>
  Object.fromEntries(files.map(name => [name, hash(readFileSync(join(app, name)))]));
const ok = async (app, env, ...args) => passed(await command(app, env, ...args));

export const style = (page, id, property) => page((id, property) => {
  const el = document.querySelector(`[data-testid="${id}"]`);
  return el ? getComputedStyle(el).getPropertyValue(property) : null;
}, id, property);
const frame = page => page(() => document.body.sessionHost.frame().at);

function result(call) {
  return { ...call, ms: call.end - call.start };
}

function refusal(call, matches) {
  assert.notEqual(call.answer.verdict, 'pass', call.answer.verb);
  const finding = call.answer.findings.find(matches);
  assert(finding, JSON.stringify(call.answer.findings));
  return { ...result(call), refusal: finding.message };
}

export async function edit(app, env, page, id, property, value) {
  const before = await frame(page);
  // Arm in the page at the current revision. The host acknowledges after two animation frames.
  await page(presented => {
    window.formaFrame = new Promise(resolve => {
      const until = performance.now() + 4000;
      const tick = () => {
        const at = document.body.sessionHost.frame().at;
        if (at.presented > presented) {
          performance.mark('forma-presented');
          resolve({ at, stamp: performance.timeOrigin + performance.now() });
        } else if (performance.now() >= until) resolve(null);
        else requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    });
  }, before.presented);
  const call = await command(app, env, 'set-style', 'web', id, '--property', property, '--value', value);
  const answer = passed(call);
  const presented = await page(() => window.formaFrame);
  assert(presented, `${property} never reached a presented revision`);
  assert.equal(answer.applied, 'kept');
  assert.equal(presented.at.applied, before.applied + 1);
  assert.equal(presented.at.presented, presented.at.applied);
  assert(presented.stamp >= call.start, 'the frame precedes its input');
  const { why } = await ok(app, env, 'why', 'web', 'web/publication');
  assert.notEqual(why.build.key, why.build.previous_key);
  assert(why.build.steps.some(s => s.inputs.some(i => i.file === 'app.contract')), JSON.stringify(why));
  return {
    ...result(call), ms: presented.stamp - call.start, presented, before,
    source: snapshot(app), publication: why.build.key, checkpoint: answer.checkpoint,
  };
}

export function editedFrame(entries) {
  const { clock: start, renderer } = rendererAt(entries, 'forma-apply-start');
  const mark = name => {
    const matches = renderer.filter(event => event.name === name);
    assert.equal(matches.length, 1, name);
    return matches[0];
  };
  mark('forma-apply-start');
  const end = mark('forma-apply-end'), ack = mark('forma-presented');
  const frame = firstPaintAfter(rendererFrames(entries, renderer), end.ts);
  assert(frame?.paint <= ack.ts, 'the edited page did not paint before acknowledging');
  assert(frame.commit >= frame.paint, 'the edited renderer did not commit its paint');
  assert(frame.shown >= frame.commit && frame.shown <= ack.ts,
    'the edited renderer frame did not reach Chromium presentation feedback before acknowledging');
  const paint = renderer.find(event => event.name === 'Paint' && event.ts === frame.paint);
  return { start, end, frame, paint,
    renderer: renderer.filter(event => event.ts >= end.ts && event.ts <= ack.ts) };
}

export async function measuredEdit(app, env, browser, id, property, value) {
  const { page } = browser;
  await page(() => {
    const host = document.body.sessionHost, apply = host.setTokens;
    host.setTokens = function (...tables) {
      window.formaApplyStart = performance.timeOrigin + performance.now();
      performance.mark('forma-apply-start');
      try {
        return apply.call(this, ...tables);
      } finally {
        performance.mark('forma-apply-end');
      }
    };
  });
  const { sample, entries } = await trace(browser, () => edit(app, env, page, id, property, value));
  const { start, end, renderer, paint, frame } = editedFrame(entries);
  const startMs = await page(() => window.formaApplyStart);
  const frameMs = startMs + (frame.shown - start.ts) / 1000;
  assert(frameMs >= sample.start && frameMs <= sample.presented.stamp, 'the compositor timestamp must lie between input and acknowledgement');
  const phases = {
    'input to browser apply': startMs - sample.start,
    'apply styles and sites': (end.ts - start.ts) / 1000,
    'apply to compositor presentation': (frame.shown - end.ts) / 1000,
  };
  const browserWork = Object.fromEntries(['UpdateLayoutTree', 'Layout', 'PrePaint', 'Paint'].map(event => [
    event, renderer.filter(e => e.name === event && e.ph === 'X' && e.ts < frame.shown).reduce((ms, e) => ms + e.dur / 1000, 0),
  ]));
  return {
    sample: { ...sample, ms: frameMs - sample.start, acknowledgement_ms: sample.ms,
      compositor: { stamp: frameMs, frame: paint.args?.data?.frame, source_id: frame.source, sequence_number: frame.presented_sequence },
      phases, browserWork },
    entries,
  };
}

export async function inStarter(dir, env, definition, visit, prepare) {
  const app = join(dir, 'forma-starter');
  cpSync(join(root, 'apps/forma-starter'), app, { recursive: true });
  if (prepare) writeFileSync(join(app, 'app.contract'), prepare(source(app), app));
  let browser;
  try {
    passed(await command(app, env, 'open', 'web', '/'));
    browser = await connect(app);
    await profile(browser.cdp, definition);
    return await visit(app, browser);
  } finally {
    browser?.close();
    const closed = await command(app, env, 'close');
    if (browser) passed(closed);
    rmSync(app, { recursive: true, force: true });
  }
}

export async function measuredSelection(app, env, { page }) {
  const target = step('select-starter').node;
  assert.equal(await page(id => {
    const box = document.body.sessionHost.node(id).getBoundingClientRect();
    return document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2)
      ?.closest('[data-testid]')?.dataset.testid;
  }, target), target);
  const at = await frame(page);
  const call = await command(app, env, 'select', 'web', target);
  const { selection, checkpoint } = passed(call);
  assert.equal(selection.node.test_id, target);
  assert.equal(selection.presented_revision, at.presented);
  assert.match(selection.source_revision, /^[0-9a-f]{16}$/);
  const authored = readFileSync(join(app, selection.place.file));
  assert.match(authored.subarray(selection.place.start, selection.place.end).toString(), /button testId="starter-primary"/);
  return { ...result(call), checkpoint, source: snapshot(app), frame: at };
}

export async function starterObservations(app, env, carrier) {
  const rows = {}, initial = source(app), input = snapshot(app), initialFrame = await frame(carrier.page);
  const target = step('select-starter').node;
  rows['select-starter'] = await measuredSelection(app, env, carrier);

  const inspect = await command(app, env, 'inspect', 'web', step('inspect-starter').node);
  const inspected = passed(inspect);
  assert.equal(inspected.target, target);
  assert.equal(inspected.text, initial.slice(inspected.place.start, inspected.place.end));
  const { why } = await ok(app, env, 'why', 'web', 'web/publication');
  rows['inspect-starter'] = { ...result(inspect), source: input, frame: initialFrame, publication: why.build.key };

  const explain = await command(app, env, 'why', 'web', step('explain-accent').reader, 'text_color');
  const [trace] = passed(explain).why.style;
  const { record, kind, default: owner } = trace.origin;
  assert.equal(kind, 'omitted');
  assert.equal(owner.owner, 'css');
  assert.equal(record.token, step('explain-accent').token);
  assert.equal(record.dial, step('author-accent').token);
  assert.equal(record.value, 'inherit');
  for (const [key, expected] of Object.entries({
    applying: 'color="control.accent"', alias: 'control.accent = accent', declaration: 'accent: color = inherit',
  })) {
    const range = record[key];
    assert.equal(text(app, range.file).slice(range.start, range.end), expected);
  }
  rows['explain-accent'] = { ...result(explain), source: input, frame: initialFrame, publication: why.build.key };

  return rows;
}

async function starter(dir, env, definition) {
  return inStarter(dir, env, definition, async (app, carrier) => {
    const { browser, page } = carrier;
    const initial = source(app), input = snapshot(app);
    const rows = await starterObservations(app, env, carrier);
    const spacing = step('typed-spacing');
    assert.equal(await style(page, spacing.node, spacing.property), '12px');
    const { sample: layout, entries } = await measuredEdit(app, env, carrier, spacing.node, spacing.property, spacing.value);
    assert.equal(await style(page, spacing.node, spacing.property), '16px');
    assert.equal(source(app), initial.replace('testId="starter" padding=12', 'testId="starter" padding=16'));
    assert.equal(layout.source['app.forma'], input['app.forma']);
    rows[spacing.id] = layout;

    return { browser, rows, entries };
  });
}

const duoReading = workload.web_reading.duo_lab;
const duoOpenPrefix = `${duoReading.open_refusal} [Diagnostic { id: ${JSON.stringify(duoReading.diagnostic)}, class: Finding, severity: Error, message: ${JSON.stringify(duoReading.refusal)},`;

async function duo(dir, env) {
  const app = join(dir, 'duo-lab');
  cpSync(join(root, 'apps/duo-lab'), app, { recursive: true });
  try {
    const files = Object.keys(duoReading.inputs);
    const input = snapshot(app, files), opens = {};
    assert.deepEqual(input, duoReading.inputs);
    for (const url of new Set(workload.step.filter(s => s.app === 'duo-lab' && s.url).map(s => s.url))) {
      opens[url] = refusal(await command(app, env, 'open', 'web', url),
        finding => finding.id === 'cli.host-unsupported' && finding.message.startsWith(duoOpenPrefix));
    }
    assert.deepEqual(snapshot(app, files), input);
    assert(Object.keys(opens).length > 0, 'Duo Lab has no declared route to open');
    const release = await command(app, env, '--static-web', 'build', '.', '--out', join(dir, 'duo-release'));
    const { answer } = refusal(release, finding => finding.message === duoReading.refusal);
    const finding = answer.findings[0];
    const { file, line, column } = finding.range;
    assert.equal(finding.id, duoReading.diagnostic);
    assert.equal(`apps/${file}:${line}:${column}`, duoReading.source);
    return { input, opens, steps: workload.step.filter(s => s.app === 'duo-lab').map(s => s.id) };
  } finally {
    await command(app, env, 'close');
    rmSync(app, { recursive: true, force: true });
  }
}

if (import.meta.main) {
  const selectOnly = process.argv.includes('--select-only');
  const output = process.argv.slice(2).find(arg => arg !== '--select-only');
  assert(output, 'give a path outside the worktree for the reading JSON');
  const dir = mkdtempSync(join(tmpdir(), 'forma-web-'));
  const runs = [];
  let worst, duoEnvironment;
  try {
    const env = browserEnv(dir);
    for (const [name, definition] of Object.entries(profiles)) {
      for (let repeat = 1; repeat <= 5; repeat++) {
        if (selectOnly) {
          const sample = await inStarter(dir, env, definition, (app, browser) => measuredSelection(app, env, browser));
          runs.push({ profile: name, repeat, rows: { 'select-starter': sample } });
          console.log(name, repeat, 'select-starter', sample.ms.toFixed(2), 'ms');
          continue;
        }
        const { entries, ...starterRun } = await starter(dir, env, definition);
        duoEnvironment ??= bakeEnv(env);
        runs.push({ profile: name, repeat, ...starterRun, duo: await duo(dir, duoEnvironment) });
        const { ms } = starterRun.rows['typed-spacing'];
        if (!worst || ms > worst.ms) worst = { ms, traceEvents: entries };
        console.log(`${name} ${repeat}: typed spacing ${ms.toFixed(2)} ms`);
      }
    }
    writeFileSync(output, JSON.stringify({ profiles, runs }, null, 2));
    if (worst) writeFileSync(output + '.typed-spacing-trace.json', JSON.stringify(worst));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
