import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { browserEnv, command, connect, passed } from '../../../apps/forma-workload/tests/web-browser.mjs';

const temp = mkdtempSync(join(tmpdir(), 'exact-token-declarations-'));
const source = 'component App\n  view\n    column\n      text "Dial" color="ink" testId="dial"\n      text "Role" color="-exact-secondary-label" testId="role"\n';
const collision = 'forma declarations\n\ndials\n  secondary-label: color = #111111\n\ntheme\n  -exact-secondary-label = #222222  scheme=fixed\n  ink = secondary-label  scheme=fixed\n';
const design = collision.replace('secondary-label: color', 'ink-dial: color')
  .replace('ink = secondary-label', 'ink = ink-dial');
const read = app => readFileSync(join(app, 'app.forma'), 'utf8');

async function observe(host, env, malformed = false) {
  const app = join(temp, (host ?? 'engine') + (malformed ? '-collision' : ''));
  mkdirSync(app);
  writeFileSync(join(app, 'app.json'), JSON.stringify({
    name: 'Token declarations', app: { id: 'org.exact.fixture.tokens', name: 'Token declarations' },
  }));
  writeFileSync(join(app, 'app.contract'), source);
  writeFileSync(join(app, 'app.forma'), malformed ? collision : design);
  const args = host ? [host] : [];
  let opened, browser;
  try {
    const boot = await command(app, env, 'open', ...args, '/');
    if (malformed) {
      assert.notEqual(boot.answer.verdict, 'pass');
      assert.match(boot.answer.findings.map(finding => finding.message).join('\n'), /forma-dial-inert/);
      assert.equal(read(app), collision);
      return;
    }
    opened = passed(boot);
    if (host) browser = await connect(app);
    const set = (name, value) => command(app, env, 'set-token', ...args, name, '--value', value);
    const absent = await set('missing-declaration', '#335577');
    assert.notEqual(absent.answer.verdict, 'pass');
    assert.match(absent.answer.findings.map(finding => finding.message).join('\n'), /no token or dial .*missing-declaration/);
    assert.equal(absent.answer.result.checkpoint, opened.checkpoint);
    assert.equal(read(app), design);
    const dial = passed(await set('dial:ink-dial', '#335577'));
    const afterDial = design.replace('#111111', '#335577');
    assert.match(read(app), /ink-dial: color = #335577/);
    assert.equal(read(app), afterDial);
    const token = passed(await set('token:-exact-secondary-label', '#557799'));
    const afterBoth = afterDial.replace('#222222', '#557799');
    assert.equal(read(app), afterBoth);
    if (browser) {
      const colors = await browser.page(() => Array.from(document.querySelectorAll('[data-testid]'),
        node => getComputedStyle(node).color));
      assert.deepEqual(colors, ['rgb(51, 85, 119)', 'rgb(85, 119, 153)']);
    }
    return { diffs: [dial.diff, token.diff], afterBoth };
  } finally {
    browser?.close();
    if (opened) passed(await command(app, env, 'close'));
  }
}

async function observeSelected(host, env) {
  const app = join(temp, host ? 'selected-web' : 'selected-engine');
  mkdirSync(app);
  writeFileSync(join(app, 'app.json'), JSON.stringify({
    name: 'Selected design', forma: 'active.forma',
    app: { id: 'org.exact.fixture.selected-design', name: 'Selected design' },
  }));
  writeFileSync(join(app, 'app.contract'), source);
  writeFileSync(join(app, 'active.forma'), design);
  writeFileSync(join(app, 'app.forma'), collision);
  const args = host ? [host] : [];
  let browser;
  try {
    passed(await command(app, env, 'open', ...args, '/'));
    if (host) browser = await connect(app);
    const edited = await command(app, env, 'set-token', ...args, 'dial:ink-dial', '--value', '#335577');
    if (host && edited.answer.verdict === 'pass') {
      passed(await command(app, env, 'select', 'web', 'dial'));
      const inspected = passed(await command(app, env, 'inspect', 'web'));
      assert.equal(inspected.target, 'dial');
      const receipt = passed(await command(app, env, 'why', 'web/publication'));
      assert.match(JSON.stringify(receipt), /"file":"active\.forma"/);
    }
    return {
      verdict: edited.answer.verdict,
      findings: edited.answer.findings,
      selected: readFileSync(join(app, 'active.forma'), 'utf8'),
      inactive: read(app),
      color: await browser?.page(() => getComputedStyle(document.querySelector('[data-testid="dial"]')).color),
    };
  } finally {
    browser?.close();
    passed(await command(app, env, 'close'));
  }
}

try {
  const env = browserEnv(temp);
  const selected = [];
  for (const host of [null, 'web']) selected.push(await observeSelected(host, env));
  for (const [i, observation] of selected.entries()) {
    assert.deepEqual(observation, {
      verdict: 'pass', findings: [], selected: design.replace('#111111', '#335577'),
      inactive: collision, color: i ? 'rgb(51, 85, 119)' : undefined,
    }, JSON.stringify(selected));
  }
  for (const host of [null, 'web']) await observe(host, env, true);
  const engine = await observe(null, env);
  const web = await observe('web', env);
  assert(engine.diffs && web.diffs, JSON.stringify({ engine, web }));
  assert.deepEqual(engine, web);
  console.log('Token declarations: both hosts refuse the inert collision, agree on qualified edits, and write identical bytes.');
} finally {
  rmSync(temp, { recursive: true, force: true });
}
