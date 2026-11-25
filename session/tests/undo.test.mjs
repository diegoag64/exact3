import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync, unlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { test } from 'bun:test';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { tool } from '../../tools/browser/paths.mjs';
import { measureSelectionReads, boundedReads } from './support/edit-work.mjs';
import { browserEnv, command, connect, passed, root } from '../../apps/forma-workload/tests/web-browser.mjs';

const design = 'forma spacing\n\ntheme\n  space = 8px\n';
const source = siblings => [
  'component App',
  '  view',
  '    column',
  '      column gap=6 padding=12 testId="literal"',
  '        text "First"',
  '        text "Second"',
  '      column gap="space" testId="themed"',
  '        text "First"',
  '        text "Second"',
  '      text "[data-site] setTokens held_selection"',
  ...Array.from({ length: siblings }, (_, i) => `      text "Sibling ${i}"`),
  '',
].join('\n');

const boxes = () => ['literal', 'themed'].map(id => {
  const node = document.querySelector(`[data-testid="${id}"]`);
  return [node, node.lastElementChild].map(n => n.getBoundingClientRect().toJSON());
});

async function fixture(body, siblings = 8, input = {}) {
  const app = mkdtempSync(join(tmpdir(), 'undo-'));
  const env = browserEnv(app);
  const write = (file, data) => writeFileSync(join(app, file), data);
  const read = (file = 'app.contract') => readFileSync(join(app, file), 'utf8');
  const call = (verb, ...args) => command(app, env, verb, 'web', ...args);
  const ok = (...args) => call(...args).then(passed);
  const style = (property, value, ...args) => ok('set-style', ...args, '--property', property, '--value', value);
  write('app.contract', input.source ?? source(siblings));
  write('app.forma', input.design ?? design);
  for (const [file, bytes] of Object.entries(input.files ?? {})) write(file, bytes);
  write('app.json', '{"name":"Spacing","app":{"id":"dev.exact.spacing","name":"Spacing"}}');
  let browser;
  const reconnect = async () => {
    browser?.close();
    browser = await connect(app);
  };
  try {
    await ok('open', '/');
    await reconnect();
    const snapshot = async () => ({
      bytes: ['app.contract', 'app.forma'].map(file =>
        createHash('sha256').update(read(file)).digest('hex')),
      geometry: await browser.page(boxes),
    });
    await body({
      app, env, call, ok, read, write, style, reconnect, snapshot,
      crash: async () => {
        await new Promise((resolve, reject) => {
          const remove = () => browser.events.delete(receive);
          const timer = setTimeout(() => { remove(); reject(Error("Chromium did not report a renderer crash")); }, 5000);
          const receive = event => {
            if (event.method !== "Inspector.targetCrashed") return;
            clearTimeout(timer);
            remove();
            resolve();
          };
          browser.events.add(receive);
          browser.cdp("Page.crash").catch(() => {});
        });
      },
      page: (...args) => browser.page(...args),
    });
  } finally {
    browser?.close();
    try { await command(app, env, 'close'); }
    finally { rmSync(app, { recursive: true, force: true }); }
  }
}

const turns = checkpoint => Number(checkpoint.split('.')[0]);

async function reversed(call, edit, checkpoint = edit.checkpoint) {
  const result = passed(await call);
  assert.equal(result.undid, edit.edit, 'undo took back the wrong edit');
  assert.notEqual(result.edit, edit.edit, 'undo must have its own edit id');
  assert.equal(turns(result.checkpoint), turns(checkpoint) + 1, 'undo must advance the checkpoint once');
  assert(result.diff.length > 0, 'undo must print its changed lines');
  assert.equal(typeof result.place.was, 'string');
  return result;
}

function refused({ answer }, id, checkpoint) {
  assert.equal(answer.findings[0]?.id, id, JSON.stringify(answer));
  assert.equal(answer.result.checkpoint, checkpoint, 'refusal moved the checkpoint');
  return answer.findings[0];
}

async function releaseMatches(app, env, page, expected, serial) {
  const release = await suiteBrowser('chromium', { timeout: 10000 });
  try {
    const viewport = await page(() => ({ width: innerWidth, height: innerHeight }));
    const out = join(app, `release-${serial}`);
    passed(await command(app, env, '--static-web', 'build', '.', '--out', out));
    const url = pathToFileURL(join(out, 'index.html')).href;
    for (const javaScriptEnabled of [false, true]) {
      const cold = await release.newPage({ viewport, javaScriptEnabled });
      await cold.goto(url);
      assert.deepEqual(await cold.evaluate(boxes), expected, 'cold release and live undo geometry disagree');
      await cold.close();
    }
  } finally {
    await release.browser.close();
  }
}

test('undo restores the accepted style and token bytes and geometry', () =>
  fixture(async ({ app, env, call, ok, style, snapshot, reconnect, page }) => {
    const initial = await snapshot();
    await ok('select', 'literal');
    const styled = await style('gap', '16');
    assert.notDeepEqual((await snapshot()).geometry, initial.geometry);
    const restored = await reversed(call('undo', '--expect', styled.edit), styled);
    assert.deepEqual(restored.place, { ...styled.place, end: styled.place.start + 2, was: '16' });
    assert.deepEqual(await snapshot(), initial, 'style inverse changed bytes or presented geometry');
    await releaseMatches(app, env, page, initial.geometry, 1);
    const themed = await ok('set-token', 'space', '--value', '32px');
    if (themed.applied === 'reopen') await reconnect();
    assert.notDeepEqual((await snapshot()).geometry, initial.geometry);
    const undid = await reversed(call('undo'), themed);
    assert.equal(undid.applied, 'kept');
    assert.deepEqual(await snapshot(), initial, 'token inverse changed bytes or presented geometry');
    await releaseMatches(app, env, page, initial.geometry, 2);
    assert.equal((await ok('reopen', undid.checkpoint)).checkpoint, undid.checkpoint);
    await reconnect();
    assert.deepEqual(await snapshot(), initial, 'recovery lost the token inverse');
  }), 30_000);

test('undo restores three shifted splices in order and exhausts them', () =>
  fixture(async ({ call, style, snapshot }) => {
    const states = [await snapshot()];
    const edits = [];
    for (const args of [['gap', '16', 'literal'], ['padding', '1600', 'literal'], ['gap', '2', 'literal']]) {
      edits.push(await style(...args));
      states.push(await snapshot());
    }
    let checkpoint = edits.at(-1).checkpoint;
    for (const edit of edits.reverse()) {
      states.pop();
      const undid = await reversed(call('undo'), edit, checkpoint);
      checkpoint = undid.checkpoint;
      assert.deepEqual(await snapshot(), states.at(-1), 'undo did not restore the corresponding revision');
    }
    refused(await call('undo'), 'session.nothing-to-undo', checkpoint);
    assert.deepEqual(await snapshot(), states[0], 'an exhausted undo changed the app');
  }), 30_000);

test('undo restores the bytes before a dial acquired its range', () =>
  fixture(async ({ call, ok, style, snapshot, reconnect, read }) => {
    const initial = await snapshot();
    const styled = await style('padding', '160', 'literal');
    const beforeDial = await snapshot();
    const ranged = await ok('set-token', 'roundness', '--value', '10px', '--in', '0px..20px', '--step', '2px');
    if (ranged.applied === 'reopen') await reconnect();
    assert.match(read('app.forma'), /roundness: length = 10px.*0px\.\.20px/);
    const undid = await reversed(call('undo'), ranged);
    assert.equal(undid.applied, 'reopen');
    await reconnect();
    assert.deepEqual(await snapshot(), beforeDial);
    assert.equal((await ok('reopen', undid.checkpoint)).checkpoint, undid.checkpoint);
    await reconnect();
    assert.deepEqual(await snapshot(), beforeDial);
    await reversed(call('undo'), styled, undid.checkpoint);
    assert.deepEqual(await snapshot(), initial);
  }, 8, {
    design: 'forma spacing\n\ndials\n  roundness: length = inherit\n\ntheme\n  space = 8px\n  control.radius = roundness\n',
    source: source(8).replace('padding=12', 'padding=12 border-radius="control.radius"'),
  }), 30_000);

test('undo restores a removed property in the selected imported file', () => {
  const imported = 'component Pane\n  view\n    column gap=6 padding=12 testId="literal"\n      text "First"\n      text "Second"\n';
  const entry = 'use Pane from "./pane.contract"\n' +
    source(8).replace(/      column gap=6[^\n]*\n        text "First"\n        text "Second"\n/, '      Pane()\n');
  return fixture(async ({ call, ok, read, snapshot }) => {
    const initial = await snapshot();
    const { selection } = await ok('select', 'literal');
    const removed = await ok('set-style', '--property', 'padding', '--remove');
    assert.equal(removed.place.file, 'pane.contract');
    assert(!read('pane.contract').includes('padding=12'));
    assert.notDeepEqual((await snapshot()).geometry, initial.geometry);
    const restored = await reversed(call('undo'), removed);
    assert.equal(restored.place.file, 'pane.contract');
    assert.equal(restored.place.start, restored.place.end);
    assert.equal(restored.place.was, '');
    assert.equal(read('pane.contract'), imported);
    assert.deepEqual(await snapshot(), initial);
    assert.deepEqual((await ok('show')).selection.node, selection.node);
  }, 8, { source: entry, files: { 'pane.contract': imported } });
}, 30_000);

test('undo with an older expectation names the next edit and writes nothing', () =>
  fixture(async ({ call, style, snapshot }) => {
    const older = await style('gap', '16', 'literal');
    const next = await style('padding', '100', 'literal');
    const before = await snapshot();
    const finding = refused(await call('undo', '--expect', older.edit), 'session.expectation', next.checkpoint);
    assert(finding.message.includes(next.edit));
    assert(finding.message.includes(`${next.place.file}:${next.place.start}..`));
    assert.deepEqual(await snapshot(), before, 'a refused expectation changed the app');
    await reversed(call('undo', '--expect', next.edit), next);
  }), 30_000);

test('undo leaves an external save untouched and can retry after a revert', () =>
  fixture(async ({ app, env, call, read, write, style, snapshot }) => {
    const initial = await snapshot();
    const edited = await style('gap', '16', 'literal');
    const saved = read();
    const moved = saved + '\n';
    write('app.contract', moved);
    const finding = refused(await call('undo'), 'session.source-moved', edited.checkpoint);
    assert.match(finding.message, /app\.contract.*re-read or revert it/);
    assert.equal(read(), moved, 'undo overwrote a moved file');
    unlinkSync(join(app, 'app.contract'));
    refused(await command(app, env, 'undo'), 'session.source-moved', edited.checkpoint);
    write('app.contract', saved);
    await reversed(call('undo'), edited);
    assert.deepEqual(await snapshot(), initial);
  }), 30_000);

test('undo leaves an outside save in the companion design untouched', () =>
  fixture(async ({ call, read, write, style, snapshot }) => {
    const edited = await style('gap', '16', 'literal');
    const before = await snapshot();
    const savedDesign = read('app.forma');
    const movedDesign = savedDesign.replace('8px', '12px');
    write('app.forma', movedDesign);
    refused(await call('undo'), 'session.refused', edited.checkpoint);
    const moved = await snapshot();
    assert.equal(read('app.forma'), movedDesign, 'undo overwrote the companion file');
    assert.equal(moved.bytes[0], before.bytes[0], 'the refused inverse changed its edited source');
    assert.deepEqual(moved.geometry, before.geometry, 'the refused inverse changed the page');
    write('app.forma', savedDesign);
    await reversed(call('undo'), edited);
  }), 30_000);

test('undo keeps the held selection and replays after the renderer crashes', () =>
  fixture(async ({ call, ok, style, snapshot, reconnect, crash }) => {
    const initial = await snapshot();
    const { selection } = await ok('select', 'literal');
    const edited = await style('padding', '1000');
    const undid = await reversed(call('undo'), edited);
    assert.deepEqual((await ok('show')).selection.node, selection.node, 'undo lost the held node');
    await crash();
    const replayed = await ok('reopen', undid.checkpoint);
    assert.equal(replayed.checkpoint, undid.checkpoint);
    await reconnect();
    assert.deepEqual(await snapshot(), initial, 'recovery lost the inverse');
    assert.equal((await ok('show')).selection.node.test_id, 'literal');
    refused(await call('undo'), 'session.nothing-to-undo', undid.checkpoint);
  }), 30_000);

test('a refused browser offer leaves the source, frame, selection and next inverse intact', () =>
  fixture(async ({ call, ok, style, snapshot, page }) => {
    const initial = await snapshot();
    const { selection } = await ok('select', 'literal');
    const edited = await style('gap', '16');
    const before = await snapshot();
    await page(() => {
      const host = document.body.sessionHost;
      const set = host.setTokens;
      host.setTokens = function (...args) {
        host.setTokens = set;
        set.apply(this, args);
        throw Error('The page interrupted the undo offer');
      };
    });
    const failure = refused(await call('undo'), 'session.refused', edited.checkpoint);
    assert.match(failure.message, /The page interrupted the undo offer/);
    assert.deepEqual(await snapshot(), before, 'an aborted undo changed the frame or source');
    assert.deepEqual((await ok('show')).selection.node, selection.node);
    await reversed(call('undo', '--expect', edited.edit), edited);
    assert.deepEqual(await snapshot(), initial);
  }), 30_000);

test('a fresh session has no inverse for the source it launches with', () =>
  fixture(async ({ app, env, call, ok, style, snapshot, reconnect }) => {
    const edited = await style('gap', '16', 'literal');
    const saved = await snapshot();
    passed(await command(app, env, 'close'));
    const fresh = await ok('open', '/');
    await reconnect();
    refused(await command(app, env, 'undo', '--expect', edited.edit), 'session.nothing-to-undo', fresh.checkpoint);
    assert.deepEqual(await snapshot(), saved);
    const { answer } = await command(app, env, 'undo', 'ios');
    assert.equal(answer.findings[0]?.id, 'cli.host-unsupported');
    assert.equal(answer.findings[0]?.message, '`undo` does not run on `ios`');
    assert.equal((await ok('show')).checkpoint, fresh.checkpoint);
    refused(await call('undo'), 'session.nothing-to-undo', fresh.checkpoint);
  }), 30_000);

function undoWork({ reads, writes }) {
  boundedReads(reads, 1);
  assert.equal(writes.length, 2, 'one presentation write per operation');
  const undo = writes[1];
  assert.equal(undo.visited, 0, `undo visited ${undo.visited} authored nodes beyond its checked writer`);
  assert.equal(undo.candidates, 0, 'undo enumerated retained candidates');
  assert.equal(undo.xpath, 0, 'undo scanned the document by XPath');
}

test('the undo bound detects an extra scan of the retained nodes', () =>
  fixture(async ({ call, ok, page }) => {
    await ok('select', 'literal');
    await measureSelectionReads(page, false, true);
    const edited = passed(await call('set-style', '--property', 'gap', '--value', '16'));
    await reversed(call('undo'), edited);
    const work = await page(() => ({ reads: self.heldEditWork, writes: self.checkedWrites }));
    assert.throws(() => undoWork(work), error => {
      assert.match(error.message, /undo visited [1-9]\d* authored nodes beyond its checked writer/);
      console.log(error.message);
      return true;
    });
  }, 64), 30_000);

function wallCall(exact, cwd, env, ...args) {
  const start = performance.now();
  const result = Bun.spawnSync([exact, ...args, '--json'], { cwd, env, timeout: 10_000 });
  const end = performance.now();
  assert(result.stdout.length > 0, `${args.join(' ')}: ${result.stderr.toString()}`);
  const answer = JSON.parse(result.stdout.toString());
  assert.equal(result.exitCode, answer.exit_code);
  return { start, end, answer };
}

test('undo and style wall time at two retained sizes', async () => {
  const exact = tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
  for (const siblings of [8, 64]) {
    await fixture(async ({ app, env, ok, snapshot, page }) => {
      await ok('select', 'literal');
      const initial = await snapshot();
      await measureSelectionReads(page);
      const timings = { edit: [], undo: [] };
      for (let i = 0; i < 5; i++) {
        const edit = wallCall(exact, app, env, 'set-style', 'web', '--property', 'gap', '--value', `${16 + i}`);
        const undo = wallCall(exact, app, env, 'undo', 'web');
        await reversed(undo, passed(edit));
        assert.deepEqual(await snapshot(), initial);
        const work = await page(() => ({
          reads: self.heldEditWork.splice(0),
          writes: self.checkedWrites.splice(0),
        }));
        undoWork(work);
        if (i === 0) console.log(`undo work siblings=${siblings} ${JSON.stringify(work)}`);
        timings.edit.push(edit.end - edit.start);
        timings.undo.push(undo.end - undo.start);
      }
      const median = samples => samples.sort((a, b) => a - b)[2];
      console.log(`undo wall ms siblings=${siblings} edit=${median(timings.edit)} undo=${median(timings.undo)}`);
    }, siblings);
  }
}, 60_000);
