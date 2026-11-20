// CARGO_INCREMENTAL=0 cargo build --locked -p exact-cli
// bun apps/forma-workload/tests/web-reading.mjs /tmp/forma-web-reading.json
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { cpSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { browserEnv, command, connect, passed, profile, root, trace } from './web-browser.mjs';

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
const snapshot = app => Object.fromEntries(readdirSync(app).sort()
  .filter(name => name.endsWith('.contract') || name === 'app.forma')
  .map(name => [name, hash(text(app, name))]));
const ok = async (app, env, ...args) => passed(await command(app, env, ...args));

export const style = (page, id, property) => page((id, property) => {
  const el = document.querySelector(`[data-testid="${id}"]`);
  return el ? getComputedStyle(el).getPropertyValue(property) : null;
}, id, property);
const frame = page => page(() => document.body.sessionHost.frame().at);

function result(call) {
  return { ...call, ms: call.end - call.start };
}

function refusal(call, pattern) {
  assert.notEqual(call.answer.verdict, 'pass', call.answer.verb);
  const finding = call.answer.findings.find(f => pattern.test(f.message));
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
  const mark = name => {
    const matches = entries.filter(e => e.name === name);
    assert.equal(matches.length, 1, name);
    return matches[0];
  };
  const start = mark('forma-apply-start'), end = mark('forma-apply-end'), ack = mark('forma-presented');
  const renderer = entries.filter(e => e.pid === start.pid && e.tid === start.tid && e.ts >= end.ts && e.ts <= ack.ts);
  const paint = renderer.filter(e => e.name === 'Paint').sort((a, b) => a.ts - b.ts)[0];
  assert(paint, 'the edited page did not paint before acknowledging');
  const display = renderer.filter(e => e.name === 'AnimationFrame::Presentation' && e.ts >= paint.ts
    && e.args?.begin_frame_id?.sequence_number > 0
    && entries.some(frame => frame.name === 'FramePresented' && frame.ts === e.ts))
    .sort((a, b) => a.ts - b.ts)[0];
  assert(display, 'the edited renderer frame did not reach Chromium presentation feedback');
  const startMs = await page(() => window.formaApplyStart);
  const frameMs = startMs + (display.ts - start.ts) / 1000;
  assert(frameMs >= sample.start && frameMs <= sample.presented.stamp, 'the compositor timestamp must lie between input and acknowledgement');
  const phases = {
    'input to browser apply': startMs - sample.start,
    'apply styles and sites': (end.ts - start.ts) / 1000,
    'apply to compositor presentation': (display.ts - end.ts) / 1000,
  };
  const browserWork = Object.fromEntries(['UpdateLayoutTree', 'Layout', 'PrePaint', 'Paint'].map(event => [
    event, renderer.filter(e => e.name === event && e.ph === 'X' && e.ts < display.ts).reduce((ms, e) => ms + e.dur / 1000, 0),
  ]));
  return {
    sample: { ...sample, ms: frameMs - sample.start, acknowledgement_ms: sample.ms,
      compositor: { stamp: frameMs, frame: paint.args?.data?.frame, ...display.args.begin_frame_id },
      phases, browserWork },
    entries,
  };
}

export async function inStarter(dir, env, definition, visit, prepare) {
  const app = join(dir, 'forma-starter');
  cpSync(join(root, 'apps/forma-starter'), app, { recursive: true });
  if (prepare) writeFileSync(join(app, 'app.contract'), prepare(source(app)));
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

async function starter(dir, env, definition) {
  return inStarter(dir, env, definition, async (app, carrier) => {
    const { browser, page } = carrier;
    const rows = {}, initial = source(app), input = snapshot(app), initialFrame = await frame(page);
    const target = step('select-starter').node;
    assert.equal(await page(id => {
      const box = document.body.sessionHost.node(id).getBoundingClientRect();
      return document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2)
        ?.closest('[data-testid]')?.dataset.testid;
    }, target), target);
    rows['select-starter'] = refusal(await command(app, env, 'select', 'web', target), /^`select` is not a verb$/);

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

    const accent = step('author-accent');
    rows[accent.id] = refusal(await command(app, env, 'set-token', 'web', accent.token, '--value', accent.value), /no token `accent`/);
    assert.deepEqual(snapshot(app), input);
    assert.deepEqual(await frame(page), initialFrame);

    const spacing = step('typed-spacing');
    assert.equal(await style(page, spacing.node, spacing.property), '12px');
    const { sample: layout, entries } = await measuredEdit(app, env, carrier, spacing.node, spacing.property, spacing.value);
    assert.equal(await style(page, spacing.node, spacing.property), '16px');
    assert.equal(source(app), initial.replace('testId="starter" padding=12', 'testId="starter" padding=16'));
    assert.equal(layout.source['app.forma'], input['app.forma']);
    rows[spacing.id] = layout;

    for (const [id, pattern] of [
      ['drag-roundness', /no token `roundness`/], ['drag-opacity', /does not author `opacity`/],
      ['add-shadow', /takes no number/], ['type-size', /takes a number/],
    ]) {
      const row = step(id), samples = [];
      const prop = row.property ?? 'border-radius', reader = row.node ?? row.reader;
      const before = await style(page, reader, prop);
      assert.notEqual(before, null, reader);
      for (const value of row.values ?? [row.value]) {
        const args = row.token ? ['set-token', 'web', row.token] : ['set-style', 'web', row.node, '--property', row.property];
        samples.push({ value, ...refusal(await command(app, env, ...args, '--value', value), pattern) });
        assert.deepEqual(snapshot(app), layout.source);
        assert.deepEqual(await frame(page), layout.presented.at);
        assert.equal(await style(page, reader, prop), before);
      }
      rows[id] = { samples, final: before, refusal: samples.at(-1).refusal };
      if (row.values) {
        rows[id].gesture = refusal(await command(app, env, 'scrub', 'web', reader), /^`scrub` is not a verb$/);
      }
    }
    return { browser, rows, entries };
  });
}

const duoReason = /App source arrangementSupport needs a carrier: no specialisable app\.ts for this resource/;

async function duo(dir, env) {
  const app = join(dir, 'duo-lab');
  cpSync(join(root, 'apps/duo-lab'), app, { recursive: true });
  try {
    const input = snapshot(app), opens = {};
    for (const url of new Set(workload.step.filter(s => s.app === 'duo-lab' && s.url).map(s => s.url))) {
      opens[url] = refusal(await command(app, env, 'open', 'web', url), duoReason);
    }
    assert.deepEqual(snapshot(app), input);
    assert(Object.keys(opens).length > 0, 'Duo Lab has no declared route to open');
    const release = await command(app, env, '--static-web', 'build', '.', '--out', join(dir, 'duo-release'));
    const { answer } = refusal(release, duoReason);
    assert.equal(answer.findings[0].range.line, 103);
    return { input, opens, steps: workload.step.filter(s => s.app === 'duo-lab').map(s => s.id) };
  } finally {
    await command(app, env, 'close');
    rmSync(app, { recursive: true, force: true });
  }
}

if (import.meta.main) {
  assert(process.argv[2], 'give a path outside the worktree for the reading JSON');
  const dir = mkdtempSync(join(tmpdir(), 'forma-web-'));
  const runs = [];
  let worst;
  try {
    const env = browserEnv(dir);
    for (const [name, definition] of Object.entries(profiles)) {
      for (let repeat = 1; repeat <= 5; repeat++) {
        const { entries, ...starterRun } = await starter(dir, env, definition);
        runs.push({ profile: name, repeat, ...starterRun, duo: await duo(dir, env) });
        const { ms } = starterRun.rows['typed-spacing'];
        if (!worst || ms > worst.ms) worst = { ms, traceEvents: entries };
        console.log(`${name} ${repeat}: typed spacing ${ms.toFixed(2)} ms`);
      }
    }
    writeFileSync(process.argv[2], JSON.stringify({ profiles, runs }, null, 2));
    writeFileSync(process.argv[2] + '.typed-spacing-trace.json', JSON.stringify(worst));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
