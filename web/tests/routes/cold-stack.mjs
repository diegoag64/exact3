import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { site } from '../routed-turn-differential/browser.mjs';
import { contract, fixtures, modes } from '../routed-turn-differential/generate.mjs';
import { runner } from '../routed-turn-differential/run.mjs';
import { once } from '../support/differential.mjs';

const visitLabels = `[...document.querySelectorAll('[data-testid=visit-label]')].map(node => node.textContent)`;
const visibleLabel = `[...document.querySelectorAll('[data-testid=visit-label]')]
  .find(node => !node.closest('[inert],[hidden]'))?.textContent`;
const marker = '/*}tabs*/';
const ancestorBind = 'const params=routeParams(row,name=>d.params[name]);';
const countBindings = html => once(html, 'function routeParams(row,read){',
  'function routeParams(row,read){(self.coldBindings??=[]).push(row.name);');

export function coldStackTests({ test, tab, afterAll }) {
  let root, host;
  async function fixture() {
    if (host) return host;
    root = await mkdtemp(join(tmpdir(), 'exact-cold-stack-'));
    const served = site(root);
    try {
      const generated = (await fixtures()).filter(f => f.rows && !f.retired && f.tabs !== 3);
      await runner(root, generated.map(f => ({...f, source:once(contract(f, served.origin),
        'text total testId="state-cart-label"',
        `text "${marker}" testId="marker"\n      text total testId="state-cart-label"`)})));
    } catch (error) {
      served.close();
      throw error;
    }
    return host = served;
  }
  afterAll(async () => {
    host?.close();
    if (root) await rm(root, {recursive:true, force:true});
  });

  async function observe(job) {
    const server = await fixture();
    const page = await tab();
    const cold = server.open({...job, fault:undefined, mutate:undefined, cold:true});
    const active = server.open(job);
    try {
      await page.navigate(cold.url);
      const before = await page.evaluate(visitLabels);
      const start = performance.now();
      await page.navigate(active.url);
      const activated = await page.evaluate(visibleLabel);
      await page.evaluate(`window.sameDocument = true; document.querySelector('[data-testid=back]').click();`);
      await page.evaluate('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
      const back = await page.evaluate(`[location.pathname, ${visibleLabel}, !!window.sameDocument]`);
      const ms = performance.now() - start;
      assert.equal(await page.evaluate("document.querySelector('[data-testid=marker]').textContent"), marker);
      assert.deepEqual(page.errors(), []);
      const bindings = await page.evaluate('self.coldBindings');
      return {outcome:{before, activated, back}, bindings, ms};
    } finally {
      await page.close();
      active.close();
      cold.close();
    }
  }

  function acceptance(name, entry, want, anchor, replacement, seededBack) {
    for (const mode of modes) test(`cold stack ${name} (${mode})`, async () => {
      const job = {fixture:'tabs-2-rows-8-covered', mode, entry};
      assert.deepEqual((await observe(job)).outcome, want);
      await assert.rejects(async () => {
        const seeded = await observe({...job, fault:name, mutate:html => once(html, anchor, replacement)});
        assert.deepEqual(seeded.outcome, want);
      }, error => {
        assert.equal(error.code, 'ERR_ASSERTION');
        assert.deepEqual(error.actual, {...want, back:seededBack});
        return true;
      });
    }, 180_000);
  }
  acceptance('keeps a child parameter off its root visit', '/detail/a', {
    before:['Visit home : 0', 'Visit homeDetail a: 0', 'Visit other : 0'],
    activated:'Visit homeDetail a: 0', back:['/', 'Visit home : 0', true],
  }, 'selected?d.params:null,row.name', 'selected||row===root?d.params:null,row.name',
  ['/', 'Visit home a: 0', true]);
  acceptance('fills the parent path before Back', '/detail/a/more', {
    before:['Visit home : 0', 'Visit homeDetail a: 0', 'Visit homeMore a: 0', 'Visit other : 0'],
    activated:'Visit homeMore a: 0', back:['/detail/a', 'Visit homeDetail a: 0', true],
  }, 'chain.push({row,params,url:routePathname(row,params)});',
  "chain.push({row,params,url:'/'+row.parts.join('/')});",
  ['/detail/:id', 'Visit homeDetail a: 0', true]);

  test('cold stack binds once per visit through activation and Back', async () => {
    const expected = ['homeMore', 'homeDetail', 'home'];
    for (const tabs of [0,2]) for (const rows of [8,64]) {
      const job = {fixture:`tabs-${tabs}-rows-${rows}-covered`, mode:'development', entry:'/detail/a/more'};
      const observed = await observe({...job, fault:'bind count', mutate:countBindings});
      assert.deepEqual(observed.bindings, expected);
      console.info('COLD_STACK_BINDINGS', JSON.stringify({tabs, rows, bindings:observed.bindings.length, ms:observed.ms}));
      const extra = html => countBindings(once(html, ancestorBind, ancestorBind + 'routeParams(row,name=>d.params[name]);'));
      const seeded = await observe({...job, fault:'extra bind', mutate:extra});
      assert.throws(() => assert.deepEqual(seeded.bindings, expected), error => {
        assert.deepEqual(error.actual, ['homeMore', 'homeDetail', 'homeDetail', 'home', 'home']);
        return true;
      });
      assert.deepEqual(seeded.outcome, observed.outcome);
    }
  }, 180_000);
}
