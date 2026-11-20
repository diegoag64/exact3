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

let env;
try {
  env = browserEnv(temp);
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
