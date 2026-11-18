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
const press = id => `document.querySelector('[data-testid=${id}]').click()`;
const settled = 'new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))';
const marker = '/*}tabs*/';
const awaitedForward = 'Forward falls back to the live ancestor at the pushed parent URL, dropping the cold leaf from the app stack before app Back.';
function countBindings(html, excess = '') {
  const start = 'function routeAncestor(row,leaf){';
  const counted = once(html, start + '\n  const params=Object.create(null);', start + `
  const work=(self.coldWork??={bindings:[],segments:0});
  const params=new Proxy(Object.create(null),{
    set(target,name,value){work.bindings.push([row.name,name]);target[name]=value;return true;}
  });${excess}`);
  return once(counted, "(row.spell||row.parts).map(p=>{", "(row.spell||row.parts).map(p=>{work.segments++;");
}

export function coldStackTests({ test, tab, afterAll }) {
  let root, host, ready;
  async function fixture() {
    return ready ??= publish();
  }
  async function publish() {
    root = await mkdtemp(join(tmpdir(), 'exact-cold-stack-'));
    const served = site(root);
    try {
      const generated = (await fixtures()).filter(f => f.rows && !f.retired && f.tabs !== 3);
      const histories = generated.map(f => {
        const marked = once(contract(f, served.origin), 'text total testId="state-cart-label"',
          `text "${marker}" testId="marker"
      text total testId="state-cart-label"`);
        const withPush = once(marked, '  action place', `  action visitParent(url: string)
    nav = push(nav, url)
  action place`);
        const source = once(withPush, '      button press=back',
          `      button press=visitParent(top(nav).name == "otherMore" ? "/other/detail/b" : "/detail/a") testId="push-parent"
        text "Push parent"
      button press=visitParent("/detail/z") testId="push-new"
        text "Push another item"
      button press=back`);
        return {...f, source};
      });
      const laws = histories.map(f => {
        const depth = f.rows === 8 ? 1 : 8;
        const chain = Array.from({length:depth - 1}, (_, i) => ({
          name:`middle${i}`, path:'/detail/:id' + '/next'.repeat(i + 1),
        }));
        const leaf = '/detail/:id' + '/next'.repeat(depth - 1) + '/more';
        const unrelated = Array.from({length:f.rows / 2}, (_, i) =>
          `    unrelated${i} "/unrelated-${i}/:extra${i}"`);
        const route = '      homeMore "/detail/:id/more"';
        const source = once(f.source, route, [
          ...chain.map(({name,path}, i) => `${' '.repeat(6 + 2*i)}${name} "${path}"`),
          `${' '.repeat(6 + 2*chain.length)}homeMore "${leaf}"`,
          ...unrelated,
        ].join('\n'));
        const entry = leaf.replace(':id','a');
        return {...f, id:f.id+'-law', source, entries:[...f.entries.filter(p=>p!=='/detail/a/more'),entry]};
      });
      const noScroll = laws.map(f => ({...f, id:f.id+'-no-scroll', source:once(f.source,
        'list virtualized=false appearance="none" testId="list-stock"', 'column testId="list-stock"')}));
      await runner(root, [...histories, ...laws, ...noScroll]);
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
      const work = await page.evaluate('self.coldWork');
      return {outcome:{before, activated, back}, work, ms};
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
  }, 'return {row,params,url};',
  "return {row,params,url:'/'+row.parts.join('/')};",
  ['/detail/:id', 'Visit homeDetail a: 0', true]);

  for (const mode of modes) for (const [name, tabs, reload, twice] of [
    ['one push', 0, false, false],
    ['reload after Forward', 0, true, false],
    ['two pushes', 0, false, true],
    ['second tab', 2, false, false],
  ]) {
    test(`cold stack Forward with ${name} (${mode})`, async () => {
      const root = tabs ? '/other' : '/';
      const detail = (tabs ? root : '') + '/detail/' + (tabs ? 'b' : 'a');
      const leaf = detail + '/more';
      const newer = '/detail/z';
      const rootLabel = `Visit ${tabs ? 'other' : 'home'} : 0`;
      const leafLabel = `Visit ${tabs ? 'otherMore b' : 'homeMore a'}: 0`;
      const detailLabel = `Visit ${tabs ? 'otherDetail b' : 'homeDetail a'}: 0`;
      const page = await tab();
      const active = (await fixture()).open({fixture:`tabs-${tabs}-rows-8-covered`, mode, entry:leaf});
      const snapshot = async () => {
        await page.evaluate(settled);
        assert.deepEqual(page.errors(), []);
        return page.evaluate(`(() => {
          const entry = navigation.currentEntry;
          return {url:location.pathname, label:${visibleLabel},
            stack:entry.getState().router.stack.map(visit=>visit[2]), index:entry.index,
            entries:navigation.entries().map(row=>new URL(row.url).pathname), length:history.length};
        })()`);
      };
      const history = twice ? [leaf,detail,newer] : [leaf,detail];
      try {
        await page.navigate(active.url);
        await page.call('Page.resetNavigationHistory');
        assert.deepEqual(await snapshot(), {url:leaf, label:leafLabel,
          stack:[root,detail,leaf], index:0, entries:[leaf], length:1});
        await page.evaluate(press('push-parent'));
        if (twice) {
          await page.evaluate(press('push-new'));
          await page.evaluate('navigation.back().finished');
        }
        await page.evaluate('navigation.back().finished');
        assert.deepEqual(await snapshot(), {url:leaf, label:leafLabel,
          stack:[root,detail,leaf], index:0, entries:history, length:history.length});
        await page.evaluate('navigation.forward().finished');
        const parent = {url:detail, label:detailLabel, stack:[root,detail],
          index:1, entries:history, length:history.length};
        assert.deepEqual(await snapshot(), parent);
        if (twice) {
          await page.evaluate('navigation.forward().finished');
          assert.deepEqual(await snapshot(), {...parent, url:newer, label:'Visit homeDetail z: 0',
            stack:[root,detail,newer], index:2});
        }
        if (reload) {
          await page.reload();
          assert.deepEqual(await snapshot(), parent);
        }
        if (twice) {
          await page.evaluate(press('back'));
          assert.deepEqual(await snapshot(), parent);
        }
        await page.evaluate(press('back'));
        const actual = await snapshot();
        assert.deepEqual(actual, {...parent, url:root, label:rootLabel, stack:[root],
          entries:[leaf, root, ...history.slice(2)]});
        if (name === 'one push') {
          const restored = {...parent, url:leaf, label:leafLabel, stack:[root,detail,leaf], index:0};
          assert.throws(() => assert.deepEqual(actual, restored, awaitedForward), error =>
            error.code === 'ERR_ASSERTION' && error.message.startsWith(awaitedForward));
        }
      } finally {
        await page.close();
        active.close();
      }
    }, 180_000);
  }

  test('cold stack binds only declared ancestor captures through activation and Back', async () => {
    for (const tabs of [0,2]) for (const rows of [8,64]) for (const scroller of [true,false]) {
      const depth = rows === 8 ? 1 : 8;
      const expected = [...Array.from({length:depth-1},(_,i)=>[`middle${i}`,'id']).reverse(),
        ['homeDetail','id']];
      const parent = '/detail/a' + '/next'.repeat(depth - 1);
      const job = {fixture:`tabs-${tabs}-rows-${rows}-covered-law${scroller?'':'-no-scroll'}`,
        mode:'development', entry:parent + '/more'};
      const ancestors = ['homeDetail', ...Array.from({length:depth-1},(_,i)=>`middle${i}`)];
      const label = name => `Visit ${name} a: 0`;
      const want = {before:['Visit home : 0', ...ancestors.map(label),label('homeMore'),
        ...(tabs ? ['Visit other : 0'] : [])], activated:label('homeMore'),
        back:[parent,label(ancestors.at(-1)),true]};
      assert.deepEqual((await observe({...job, mode:'release'})).outcome, want);
      const observed = await observe({...job, fault:'bind count', mutate:countBindings});
      assert.deepEqual(observed.outcome, want);
      const segments = depth * (depth + 3) / 2;
      assert.deepEqual(observed.work, {bindings:expected,segments});
      console.info('COLD_STACK_BINDINGS', JSON.stringify({tabs, rows, scroller, ancestors:depth+1,
        bindings:observed.work.bindings.length, segments:observed.work.segments, ms:observed.ms}));
      const seeded = await observe({...job, fault:'extra bind',
        mutate:html=>countBindings(html, "for(const name of paramNames)params[name]='';")});
      assert.throws(() => assert.deepEqual(seeded.work, {bindings:expected,segments}), error => {
        assert.equal(error.actual.segments, segments);
        assert.equal(error.actual.bindings.length, (rows / 2 + 1) * (depth+1) + depth);
        return true;
      });
      assert.deepEqual(seeded.outcome, observed.outcome);
    }
  }, 180_000);
}
