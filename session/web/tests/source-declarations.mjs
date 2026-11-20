import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { browserEnv, command, connect, passed } from '../../../apps/forma-workload/tests/web-browser.mjs';

const temp = mkdtempSync(join(tmpdir(), 'exact-source-declarations-'));
const entry = 'use Badge from "./badge.contract"\ncomponent App\n  view\n    column\n      Badge()\n      Badge()\n';
const badge = 'component Badge\n  view\n    text "Imported" testId="badge"\n';
const collision = 'use Badge from "./badge.contract"\ncomponent App\n  view\n    Badge()\ncomponent Local\n  view\n    text "Local" testId="badge"\n';

async function check(app, source, visit) {
  mkdirSync(app);
  writeFileSync(join(app, 'app.json'), JSON.stringify({ name: 'Source declarations', app: { id: 'org.exact.fixture.declarations', name: 'Source declarations' } }));
  writeFileSync(join(app, 'app.contract'), source);
  writeFileSync(join(app, 'badge.contract'), badge);
  let browser;
  try {
    const opened = passed(await command(app, env, 'open', 'web', '/'));
    browser = await connect(app);
    const opacity = () => browser.page(() => Array.from(document.querySelectorAll('[data-testid="badge"]'),
      element => getComputedStyle(element).opacity));
    const set = value => command(app, env, 'set-style', 'web', 'badge', '--property', 'opacity', '--value', value);
    await visit(app, opened, browser, opacity, set);
  } finally {
    browser?.close();
    const closed = await command(app, env, 'close');
    if (browser) passed(closed);
  }
}

async function seededPropertyRemoval(host, env) {
  const app = join(temp, host ? 'remove-web' : 'remove-engine');
  mkdirSync(app);
  writeFileSync(join(app, 'app.json'), JSON.stringify({
    name: 'Property removal', app: { id: 'org.exact.fixture.removal', name: 'Property removal' },
  }));
  const before = `component App
  view
    column
      text "Last" testId="last" opacity=0.5
      text "Middle" testId="middle" opacity=0.5 color="#123456"
      text "Continued" testId="continued"
        opacity=0.5
        color="#123456"
      text "Comment" testId="comment" opacity=0.5 // keep this comment
      text "Insert" testId="insert" // keep original spacing
      text "Bound" testId="bound" color="ink"
`.replaceAll('\n', '\r\n');
  const file = join(app, 'app.contract');
  writeFileSync(file, before);
  writeFileSync(join(app, 'app.forma'), 'forma remove\ntheme\n  ink = #123456  scheme=fixed\n');
  const args = host ? [host] : [];
  let browser;
  try {
    passed(await command(app, env, 'open', ...args, '/'));
    if (host) browser = await connect(app);
    const point = async () => passed(await command(app, env, 'style', ...args, 'middle', '--property', 'opacity')).checkpoint;
    const opened = await point();
    const set = (id, property, ...change) => command(app, env, 'set-style', ...args, id, '--property', property, ...change);
    const read = () => readFileSync(file, 'utf8');
    const refused = async (id, property, pattern, ...change) => {
      const result = await set(id, property, ...change);
      assert.notEqual(result.answer.verdict, 'pass', JSON.stringify(result.answer));
      assert.match(result.answer.findings.map(finding => finding.message).join('\n'), pattern);
      assert.equal(await point(), opened, `${host ?? 'engine'} ${id} ${change.join(' ')}`);
      assert.equal(read(), before);
    };
    await refused('middle', 'color', /--remove/, '--value', 'unset');
    await refused('bound', 'color', /binds .*color.*ink/, '--remove');
    await refused('insert', 'opacity', /does not author/, '--remove');
    await refused('last', 'opacity', /exactly one/, '--remove', '--value', '0.8');
    await refused('last', 'opacity', /exactly one/);
    let expected = before;
    const remove = async (id, from, to) => {
      assert.equal(expected.split(from).length, 2);
      expected = expected.replace(from, to);
      const edited = passed(await set(id, 'opacity', '--remove'));
      assert.equal(edited.applied, host ? 'kept' : 'replayed');
      assert.equal(read(), expected);
    };
    if (host) passed(await command(app, env, 'select', 'web', 'continued'));
    await remove('last', 'testId="last" opacity=0.5', 'testId="last"');
    await remove('middle', 'testId="middle" opacity=0.5', 'testId="middle"');
    await remove('continued', '        opacity=0.5\r\n', '');
    if (host) {
      const selected = passed(await command(app, env, 'show', 'web')).selection;
      assert.equal(selected.node.test_id, 'continued');
      const inspected = passed(await command(app, env, 'inspect', 'web'));
      assert.equal(inspected.target, 'continued');
    }
    await remove('comment', 'testId="comment" opacity=0.5', 'testId="comment"');
    const unchanged = expected;
    passed(await set('insert', 'opacity', '--value', '0.6'));
    expected = expected.replace('testId="insert"', 'testId="insert" opacity=0.6');
    assert.equal(read(), expected);
    await remove('insert', 'testId="insert" opacity=0.6', 'testId="insert"');
    assert.equal(read(), unchanged);
    if (browser) {
      const ids = ['last', 'middle', 'continued', 'comment', 'insert'];
      const live = await browser.page(ids => ids.map(id => getComputedStyle(document.querySelector(`[data-testid="${id}"]`)).opacity), ids);
      assert.deepEqual(live, ids.map(() => '1'));
      const out = join(app, 'release');
      passed(await command(app, env, '--static-web', 'build', '.', '--out', out));
      const html = readFileSync(join(out, 'index.html'), 'utf8');
      for (const inactive of [true, false]) {
        const fresh = await browser.page(async (html, inactive, ids) => {
          const frame = document.createElement('iframe');
          frame.srcdoc = inactive ? html.replace('<head>', '<head><meta http-equiv="Content-Security-Policy" content="script-src \'none\'">') : html;
          const ready = new Promise(resolve => { frame.onload = resolve; });
          document.body.append(frame);
          await ready;
          const values = ids.map(id => frame.contentWindow.getComputedStyle(frame.contentDocument.querySelector(`[data-testid="${id}"]`)).opacity);
          frame.remove();
          return values;
        }, html, inactive, ids);
        assert.deepEqual(fresh, live);
      }
    }
  } finally {
    browser?.close();
    passed(await command(app, env, 'close'));
  }
}

let env;
try {
  env = browserEnv(temp);
  for (const host of [null, 'web']) await seededPropertyRemoval(host, env);
  await check(join(temp, 'collision'), collision, async (app, opened, browser, opacity, set) => {
    const refused = await set('0.5');
    assert.notEqual(refused.answer.verdict, 'pass');
    const reasons = refused.answer.findings.map(finding => finding.message).join('\n');
    assert.match(reasons, /ambiguous.*app\.contract:7.*badge\.contract:3/);
    assert.equal(refused.answer.result.checkpoint, opened.checkpoint);
    assert.deepEqual(await opacity(), ['1']);
    assert.equal(readFileSync(join(app, 'app.contract'), 'utf8'), collision);
    assert.equal(readFileSync(join(app, 'badge.contract'), 'utf8'), badge);
  });
  await check(join(temp, 'import'), entry, async (app, _opened, browser, opacity, set) => {
    assert.deepEqual(await opacity(), ['1', '1']);
    const changed = passed(await set('0.5'));
    assert.equal(changed.applied, 'kept');
    assert.equal(readFileSync(join(app, 'app.contract'), 'utf8'), entry);
    assert.equal(readFileSync(join(app, 'badge.contract'), 'utf8'),
      badge.replace('testId="badge"', 'testId="badge" opacity=0.5'));
    assert.deepEqual(await opacity(), ['0.5', '0.5']);
    const receipt = passed(await command(app, env, 'why', 'web/publication'));
    assert.match(JSON.stringify(receipt), /"file":"badge\.contract"/);
    const out = join(app, 'release');
    passed(await command(app, env, '--static-web', 'build', '.', '--out', out));
    const html = readFileSync(join(out, 'index.html'), 'utf8');
    for (const inert of [true, false]) {
      const cold = await browser.page(async (html, inert) => {
        const frame = document.createElement('iframe');
        frame.srcdoc = inert ? html.replace('<head>', '<head><meta http-equiv="Content-Security-Policy" content="script-src \'none\'">') : html;
        const ready = new Promise(resolve => { frame.onload = resolve; });
        document.body.append(frame);
        await ready;
        const result = Array.from(frame.contentDocument.querySelectorAll('[data-testid="badge"]'),
          element => frame.contentWindow.getComputedStyle(element).opacity);
        frame.remove();
        return result;
      }, html, inert);
      assert.deepEqual(cold, await opacity());
    }
  });
  console.log('Source declarations: ambiguous import refused, one declaration updates two mounted nodes, both release reads agree.');
} finally {
  rmSync(temp, { recursive: true, force: true });
}
