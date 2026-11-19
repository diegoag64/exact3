import { afterAll, beforeAll, describe, expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { cdpBrowser } from '../../tools/browser/launch.mjs';
import { fixtureReady } from './support/browser.mjs';

function once(source, from, to) {
  if (source.split(from).length !== 2) throw Error('Expected one covered-member probe anchor: ' + from);
  return source.replace(from, to);
}

function instrument(source, eager, detail) {
  if (eager === 'full-version') {
    source = once(source, 'const inputs=version(site,key,true);if(',
      'const inputs=version(site,key);if(');
  } else if (eager === 'no-members') {
    source = once(source, scopeCovered, scopeCovered + 'return old;');
  } else if (eager) {
    const check = 'if(shapeSameInputs(inputs,old.memberInputs.slice(old.memberInputs.length-inputs.length))){old.memberInputs=inputs;return old;}';
    source = once(source, check, '');
  }
  const visit = 'const id=JSON.stringify(key(v,site)),ordinal=';
  source = once(source, visit, 'if(covered)coveredVisits++;' + visit);
  if (detail) {
    const emit = "return emit(v,id+':'+ordinal";
    source = once(source, emit, "if(covered&&id==='-1')coveredDetail++;" + emit);
  }
  const collect = 'const next=members(site,key),live=';
  return once(source, collect,
    'const next=(()=>{covered=true;try{return members(site,key)}finally{covered=false}})(),live=');
}

const frames = 'new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))';
const modes = ['dev', 'release'];
const sizes = [8, 512];
const scopeCovered = 'function scopeCovered(identity,old,version,members,site,key){';
const selections = [
  { fixture: 'members', mounted: n => n },
  { fixture: 'member-scroller', mounted: n => n },
  { fixture: 'member-window', mounted: () => 8 },
];

function excessVisits(readings) {
  return readings.flatMap(({ mode, size, fixture, arm, draft, counter }) =>
    Object.entries({ draft, counter }).filter(([, count]) => count !== 0)
      .map(([action, count]) => ({ mode, size, fixture, ...(arm ? { arm } : {}), action, count })));
}

describe('covered collection membership', () => {
  let temp, browser, server, served, rows, requests, delayed;
  beforeAll(async () => {
    if (!process.env.EXACT_TURN_CASES) {
      temp = mkdtempSync(join(tmpdir(), 'exact-covered-'));
      const build = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'turn-correctness', 'covered_members_fixture_publishes'], {
        env: { ...process.env, CARGO_INCREMENTAL: '0', EXACT_TURN_CASES: temp },
        stdout: 'inherit', stderr: 'inherit',
      });
      expect(await build.exited).toBe(0);
    }
    server = Bun.serve({ port: 0, async fetch(req) {
      const path = new URL(req.url).pathname;
      if (path.startsWith('/rows/')) {
        requests++;
        if (delayed && path === '/rows/1') {
          delayed.requested.resolve();
          return Response.json((await delayed.reply.promise) ?? []);
        }
        return Response.json(rows);
      }
      return new Response(served, { headers: { 'content-type': 'text/html' } });
    } });
    browser = await cdpBrowser();
  }, 120000);
  afterAll(async () => {
    await browser?.close();
    server?.stop(true);
    if (temp) rmSync(temp, { recursive: true, force: true });
  });

  async function page(mode, size, run, { fixture = 'members', counted = false, eager = false, first = 0, mutate = s => s } = {}) {
    rows = Array.from({ length: size }, (_, id) => first + id);
    requests = 0;
    const name = fixture + '-' + mode;
    const selector = fixture.startsWith('member-selector-');
    const hasResource = !selector && !fixture.startsWith('member-gates');
    served = readFileSync(join(temp ?? process.env.EXACT_TURN_CASES, name + '.html'), 'utf8');
    if (hasResource) served = once(served, 'https://covered.example/rows/', new URL('/rows/', server.url).href);
    const shared = /^member-(shared|routed|deep-)/.test(fixture);
    if (counted) served = instrument(served, eager, shared);
    served = mutate(served);
    const { targetId, sessionId } = await browser.page();
    const send = (method, params = {}) => browser.cdp.send(method, params, sessionId);
    const started = new Map(), aborted = [];
    const observe = event => {
      if (event.sessionId !== sessionId) return;
      if (event.method === 'Network.requestWillBeSent') started.set(event.params.requestId, new URL(event.params.request.url).pathname);
      if (event.method === 'Network.loadingFailed' && event.params.canceled) aborted.push(started.get(event.params.requestId));
    };
    browser.cdp.listeners.push(observe);
    const evaluate = async expression => {
      const response = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (response.exceptionDetails) throw Error(JSON.stringify(response.exceptionDetails));
      return response.result.value;
    };
    try {
      await send('Page.enable');
      await send('Network.enable');
      await send('Page.addScriptToEvaluateOnNewDocument', {
        source: `globalThis.errors=[];addEventListener('error',event=>errors.push(event.message));
          let covered=false,coveredVisits=0,coveredDetail=0,payloadReads=0,gateReads=0,comparingMembers=false;
          let nameTests=0,selectingMembers=false;
          function compareNames(read){selectingMembers=true;try{return read()}finally{selectingMembers=false}}
          function compareMembers(read){comparingMembers=true;try{return read()}finally{comparingMembers=false}}
          globalThis.get=id=>document.querySelector('[data-testid="'+id+'"]');
          globalThis.click=id=>get(id).click();`,
      });
      if (fixture.endsWith('window') || fixture === 'member-deep-stack') await resize(send, 700);
      await send('Page.navigate', { url: server.url.href });
      const loaded = hasResource ? `get('loaded')?.textContent==='${size}'` : 'true';
      const ready = selector ? "get('increment')?.onclick" : shared ? "get('collection')?.onclick" : `get('row-${first}')?.onclick`;
      await fixtureReady({ evaluate }, name, `${loaded} && !!(${ready})`);
      if (shared) {
        const selector = '[data-testid="home-list"]';
        const coldHome = await evaluate(`new DOMParser().parseFromString(${JSON.stringify(served)},'text/html')
          .querySelector(${JSON.stringify(selector)}).textContent`);
        expect(await evaluate("get('home-list').textContent")).toBe(coldHome);
      }
      expect(requests).toBe(hasResource ? 1 : 0);
      const result = await run(evaluate, send, aborted);
      expect(await evaluate('errors')).toEqual([]);
      return result;
    } finally {
      delayed?.reply.resolve();
      delayed = undefined;
      browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(observe), 1);
      await browser.cdp.send('Target.closeTarget', { targetId });
    }
  }

  function resize(send, height) {
    return send('Emulation.setDeviceMetricsOverride', { width: 800, height, mobile: false, deviceScaleFactor: 1 });
  }

  function countPayloadReads(source) {
    const covered = 'scopeCovered(identity,old,version,members,site,key):old';
    source = once(source, covered, 'compareMembers(()=>scopeCovered(identity,old,version,members,site,key)):old');
    const read = 'for(let i=0;i<a.length;i++)if(!cacheEqual(a[i],b[i]))return false;';
    return once(source, read,
      'for(let i=0;i<a.length;i++){if(comparingMembers&&a===resources[0].value)payloadReads++;if(!cacheEqual(a[i],b[i]))return false;}');
  }

  async function equalReplyReadings(seed = s => s, fixture = 'member-equal') {
    const readings = [];
    for (const mode of modes) for (const size of sizes) {
      readings.push(await page(mode, size, async evaluate => {
        const cover = fixture.startsWith('member-shared') ? "click('collection');click('home')" : "click('search')";
        const held = delayed = { requested: Promise.withResolvers(), reply: Promise.withResolvers() };
        await evaluate(`${cover};payloadReads=0;click('reload');`);
        await held.requested.promise;
        expect(await evaluate(`[get('status').textContent,!!get('rows').closest('[inert]')]`)).toEqual(['pending', true]);
        held.reply.resolve(rows);
        await fixtureReady({ evaluate }, 'equal resource reply', `get('status')?.textContent==='ready'`);
        expect(requests).toBe(2);
        const replyReads = await evaluate('payloadReads');
        if (fixture === 'member-equal') expect(replyReads).toBeGreaterThanOrEqual(size);
        const turns = [];
        for (let turn = 1; turn <= 10; turn++) {
          const ms = await evaluate(`(()=>{payloadReads=0;const start=performance.now();click('increment');return performance.now()-start})()`);
          await evaluate(frames);
          expect(await evaluate(`get('count').textContent`)).toBe(String(turn));
          turns.push({ reads: await evaluate('payloadReads'), ms });
        }
        return { mode, size, replyReads, turns };
      }, { fixture, mutate: source => countPayloadReads(seed(source)) }));
    }
    return readings;
  }

  test('ten covered counter turns read zero elements after an equal reply', async () => {
    const readings = await equalReplyReadings();
    console.info('COVERED_EQUAL_REPLY=' + JSON.stringify(readings));
    expect(readings.map(({ turns }) => turns.map(({ reads }) => reads))).toEqual(
      modes.flatMap(() => sizes.map(() => Array(10).fill(0))));
  }, 30000);

  test('retaining the old equal payload fails the bound on every counter turn', async () => {
    const equal = '{old.memberInputs=inputs;return old;}';
    const readings = await equalReplyReadings(source => once(source, equal, 'return old;'));
    console.info('COVERED_EQUAL_REPLY_SEED=' + JSON.stringify(readings));
    expect(readings.map(({ size, turns }) => turns.filter(({ reads }) => reads >= size).length))
      .toEqual([10, 10, 10, 10]);
  }, 30000);

  function countGateReads(source) {
    const region = 'function region(id,key,visible,version,compute,members,site){';
    return once(source, region, region + `
      version=new Proxy(version,{apply(target,self,args){
        const values=Reflect.apply(target,self,args);
        if(visible)gateReads+=values.filter(value=>value===true).length;
        return values;
      }});`);
  }

  async function visibleReadings(seed = s => s) {
    const readings = [];
    for (const mode of modes) for (const gates of [1, 16]) {
      readings.push(await page(mode, 0, async evaluate => {
        expect(await evaluate(`get('rows').children.length`)).toBe(gates);
        const ms = await evaluate(`gateReads=0;const start=performance.now();click('row-0');performance.now()-start`);
        await evaluate(frames);
        expect(await evaluate(`[get('count').textContent,!!get('rows').closest('[inert]')]`)).toEqual(['1', false]);
        return { mode, gates, reads: await evaluate('gateReads'), ms };
      }, { fixture: 'member-gates-' + gates, mutate: source => countGateReads(seed(source)) }));
    }
    return readings;
  }

  test('a visible cache miss reads each membership gate once per publication attempt', async () => {
    const readings = await visibleReadings();
    console.info('VISIBLE_GATE_READS=' + JSON.stringify(readings));
    expect(readings.map(({ reads }) => reads)).toEqual([2, 32, 1, 16]);
  }, 30000);

  test('reading the narrow version separately exceeds the main visible gate counts', async () => {
    const readings = await visibleReadings(source => once(source, 'memberInputs:inputs,members:members?',
      'memberInputs:version(site,key,true),members:members?'));
    console.info('VISIBLE_GATE_READS_SEED=' + JSON.stringify(readings));
    expect(readings.map(({ reads }) => reads)).toEqual([4, 64, 2, 32]);
  }, 30000);

  async function retirementReadings(seed = s => s) {
    const readings = [];
    for (const mode of modes) for (const kind of ['window', 'resource']) {
      readings.push(await page(mode, 8, async (evaluate, send) => {
        for (const id of [0, 7]) {
          await evaluate(`get('draft-${id}').focus()`);
          await send('Input.insertText', { text: 'edited' + id });
        }
        const drafts = `[get('draft-0').value,get('draft-7').value]`;
        expect(await evaluate(drafts)).toEqual(['edited0', 'edited7']);
        await evaluate(`globalThis.lastRow=get('row-7');click('search')`);
        const states = kind === 'window' ? ['short', 'tall'] : ['7', '8'];
        for (const [i, state] of states.entries()) {
          if (kind === 'window') {
            await resize(send, i === 0 ? 500 : 700);
          } else {
            rows = i === 0 ? rows.slice(0, 7) : [...rows, 7];
            await evaluate(`click('reload')`);
          }
          const readout = kind === 'window' ? 'height' : 'loaded';
          await fixtureReady({ evaluate }, 'covered membership ' + state, `get('${readout}')?.textContent==='${state}'`);
          expect(await evaluate(`[location.pathname,lastRow.isConnected,!!lastRow.closest('[inert]')]`))
            .toEqual(['/search', true, true]);
        }
        if (kind === 'resource') expect(requests).toBe(3);
        await evaluate(`click('home')`);
        await fixtureReady({ evaluate }, 'uncovered drafts', `get('draft-7') && !get('draft-7').closest('[inert]')`);
        expect(await evaluate(`get('rows').children.length`)).toBe(8);
        return { mode, kind, drafts: await evaluate(drafts) };
      }, { fixture: 'member-retire-' + kind, mutate: source => seed(source, kind) }));
    }
    return readings;
  }

  test('shrinking and restoring under cover retires the removed draft before uncover', async () => {
    const readings = await retirementReadings();
    console.info('COVERED_RETIREMENT=' + JSON.stringify(readings));
    expect(readings.map(({ drafts }) => drafts)).toEqual(Array(4).fill(['edited0', '']));
  }, 30000);

  test('skipping covered retirement retains the removed draft in both journeys and modes', async () => {
    const readings = await retirementReadings(source => once(source, scopeCovered, scopeCovered + 'return old;'));
    console.info('COVERED_RETIREMENT_SEED=' + JSON.stringify(readings));
    expect(readings.map(({ drafts }) => drafts)).toEqual(Array(4).fill(['edited0', 'edited7']));
  }, 30000);

  test('retaining a pruned viewport cache restores the stale draft', async () => {
    const readings = await retirementReadings((source, kind) => kind === 'window'
      ? once(source, 'if(viewportRegions.has(id)){bindingCache.delete(id);viewportForget(id);}', '')
      : source);
    console.info('COVERED_VIEWPORT_CACHE_SEED=' + JSON.stringify(readings));
    expect(readings.map(({ drafts }) => drafts)).toEqual(modes.flatMap(() => [['edited0', 'edited7'], ['edited0', '']]));
  }, 30000);

  async function changedMembership(evaluate, action) {
    const ms = await evaluate(`(()=>{coveredVisits=0;const start=performance.now();
      click('${action}');
      return performance.now()-start})()`);
    await evaluate(frames);
    return { visits: await evaluate('coveredVisits'), ms };
  }

  function changeFailures(readings) {
    return readings.flatMap(({ mode, size, fixture, changes }) =>
      Object.entries(changes ?? {}).filter(([, { visits, expected }]) => visits !== expected)
        .map(([action, { visits, expected }]) => ({ mode, size, fixture, action, visits, expected })));
  }

  function expectChanges(readings, count) {
    expect(readings.flatMap(({ changes }) => Object.values(changes ?? {}))).toHaveLength(count);
    expect(changeFailures(readings)).toEqual([]);
  }

  async function law(evaluate, send, size, mode, { fixture, mounted }) {
    const shownRows = mounted(size);
    await evaluate(`globalThis.retained=[...get('rows').children];
      click('search');get('query').focus();
      globalThis.trusted=false;get('query').addEventListener('input',e=>trusted=e.isTrusted,{once:true});
      coveredVisits=0;`);
    expect(await evaluate(`[location.pathname, get('rows').closest('[inert]')?.inert, retained.length]`))
      .toEqual(['/search', true, shownRows]);
    expect(await evaluate(`get('literal').textContent`)).toBe('version(site,key)');
    await evaluate(`globalThis.inputStart=0;globalThis.inputMs=0;
      const query=get('query');
      query.addEventListener('input',()=>inputStart=performance.now(),{capture:true,once:true});
      query.addEventListener('input',()=>inputMs=performance.now()-inputStart,{once:true});`);
    await send('Input.insertText', { text: 'a' });
    await evaluate(frames);
    const draftMs = await evaluate('inputMs');
    expect(await evaluate(`[trusted,get('query').value]`)).toEqual([true, 'a']);
    const draft = await evaluate('coveredVisits');
    await evaluate('coveredVisits=0');
    const counterMs = await evaluate('(()=>{const start=performance.now();click("increment");return performance.now()-start;})()');
    await evaluate(frames);
    const counter = await evaluate('coveredVisits');
    expect(await evaluate(`get('count').textContent`)).toBe('1');
    await evaluate(`click('home')`);
    expect(await evaluate(`[location.pathname,!!get('rows').closest('[inert]'),retained.every((row,i)=>row===get('rows').children[i])]`))
      .toEqual(['/', false, true]);
    await evaluate("click('search')");
    const rekey = await changedMembership(evaluate, 'rekey');
    return { mode, size, fixture, draft, counter, draftMs, counterMs, changes: {
      rekey: { ...rekey, expected: shownRows },
    } };
  }

  async function readings(eager = false) {
    const rows = [];
    for (const selection of selections) for (const mode of modes) for (const size of sizes) {
      rows.push(await page(mode, size, (e, send) => law(e, send, size, mode, selection),
        { fixture: selection.fixture, counted: true, eager }));
    }
    return rows;
  }

  // Count every key callback reached through a covered collection during one
  // accepted input and the two frames in which it settles. Both input closures
  // contain zero membership reads, independently of retained row count.
  test('one draft write or counter input visits zero covered members at both sizes and modes', async () => {
    const rows = await readings();
    console.info('COVERED_MEMBERS=' + JSON.stringify(rows));
    expect(excessVisits(rows)).toEqual([]);
    expectChanges(rows, modes.length * sizes.length * selections.length);
  }, 60000);

  test('performing covered enumeration on every publication exceeds the same zero bound', async () => {
    const rows = await readings(true);
    const violations = selections.flatMap(({ fixture, mounted }) => modes.flatMap(mode =>
      sizes.flatMap(size => ['draft', 'counter'].map(action => ({ mode, size, fixture, action, count: mounted(size) })))));
    console.info('COVERED_MEMBERS_SEED=' + JSON.stringify(excessVisits(rows)));
    expect(excessVisits(rows)).toEqual(violations);
  }, 60000);

  async function sharedReadings(eager = false, fixtures = ['member-shared', 'member-shared-scroller', 'member-shared-window']) {
    const readings = [];
    for (const fixture of fixtures) for (const mode of modes) for (const size of sizes) {
      const window = fixture.endsWith('window');
      const mounted = window ? 8 : size;
      readings.push(...await page(mode, size, async (evaluate, send) => {
        await evaluate("click('collection')");
        await fixtureReady({ evaluate }, fixture, "!!get('row-0') && get('rows').children.length===" + mounted);
        await evaluate("globalThis.retained=get('row-0')");
        const turns = [];
        for (const arm of window ? ['detail', 'collection'] : ['home', 'detail', 'collection', 'home']) {
          await evaluate(`(()=>{click('${arm}');get('query').focus();
            globalThis.inputMs=0;let start;
            get('query').addEventListener('input',()=>start=performance.now(),{capture:true,once:true});
            get('query').addEventListener('input',()=>inputMs=performance.now()-start,{once:true});
            coveredVisits=coveredDetail=0})()`);
          expect(await evaluate(`[location.pathname,get('rows').children.length,get('row-0')===retained,
            !!get('rows').closest('[inert]'),get('literal').textContent]`))
            .toEqual([arm === 'home' ? '/' : '/' + arm, mounted, true, arm !== 'collection', 'version(site,key,true)']);
          if (fixture === 'member-routed-count') {
            expect(await evaluate("[get('home-list').children.length,!!get('home-list').closest('[inert]')]"))
              .toEqual([3, arm !== 'home']);
          }
          await send('Input.insertText', { text: 'a' });
          await evaluate(frames);
          const [draft, draftDetail, draftMs] = await evaluate('[coveredVisits-coveredDetail,coveredDetail,inputMs]');
          const detailCovered = await evaluate("!!get('detail-row')?.closest('[inert]')");
          const counterMs = await evaluate(`(()=>{coveredVisits=coveredDetail=0;
            const start=performance.now();click('increment');return performance.now()-start})()`);
          await evaluate(frames);
          const [counter, counterDetail] = await evaluate('[coveredVisits-coveredDetail,coveredDetail]');
          expect(await evaluate("[get('query').value,get('count').textContent]"))
            .toEqual(['a'.repeat(turns.length + 1), String(turns.length + 1)]);
          turns.push({ mode, size, arm, fixture, mounted, draft, counter, draftDetail, counterDetail, detailCovered, draftMs, counterMs });
        }
        await evaluate(`click('collection');click('${window ? 'detail' : 'home'}')`);
        const rekey = await changedMembership(evaluate, 'rekey');
        const changes = { rekey: { ...rekey, expected: mounted } };
        if (fixture === 'member-routed-count') {
          await evaluate("click('detail')");
          changes.home = { ...await changedMembership(evaluate, 'home-rekey'), expected: 3 };
          await evaluate("click('home');click('gate')");
          changes.detail = { ...await changedMembership(evaluate, 'gate'), expected: 1 };
        }
        turns.at(-1).changes = changes;
        return turns;
      }, { fixture, counted: true, eager }));
    }
    return readings;
  }

  test('shared visit template skips covered collection rows on draft and counter turns', async () => {
    const readings = await sharedReadings();
    console.info('SHARED_MEMBERS=' + JSON.stringify(readings));
    expect(excessVisits(readings)).toEqual([]);
    expectChanges(readings, modes.length * sizes.length * 3);
    expect(readings.filter(({ draftDetail, counterDetail, detailCovered }) =>
      Math.max(draftDetail, counterDetail) > Number(detailCovered))).toEqual([]);
  }, 60000);

  async function routedReadings(eager = false) {
    const readings = await sharedReadings(eager, ['member-routed-count']);
    return readings.map(({ draftDetail, counterDetail, ...row }) => ({
      ...row, draft: row.draft + draftDetail, counter: row.counter + counterDetail,
    }));
  }

  test('a proven routed arm skips unrelated inputs and enumerates its changed membership', async () => {
    const readings = await routedReadings();
    console.info('ROUTED_MEMBERS=' + JSON.stringify(readings));
    expect(excessVisits(readings)).toEqual([]);
    expectChanges(readings, modes.length * sizes.length * 3);
  }, 60000);

  test('disabling covered enumeration fails the changed-input count in every selection', async () => {
    const ordinary = await readings('no-members');
    const shared = await sharedReadings('no-members');
    const routed = await routedReadings('no-members');
    const failures = changeFailures([...ordinary, ...shared, ...routed]);
    console.info('COVERED_CHANGED_INPUT_SEED=' + JSON.stringify(failures));
    expect(failures).toHaveLength(modes.length * sizes.length * (selections.length + 3 + 3));
    expect(failures.every(({ visits, expected }) => visits === 0 && expected > 0)).toBe(true);
  }, 60000);

  test('a whole-view reader exceeds the routed bound for each covered arm', async () => {
    const readings = await routedReadings('full-version');
    const violations = excessVisits(readings);
    expect(violations).toHaveLength(2 * readings.length);
    expect(readings.map(({ arm, size, draft, counter, detailCovered }) => {
      const expected = (arm === 'collection' ? 0 : size)
        + (arm === 'home' ? 0 : 3) + Number(detailCovered);
      return [draft - expected, counter - expected];
    })).toEqual(readings.map(() => [0, 0]));
    console.info('ROUTED_FULL_VERSION_SEED=' + JSON.stringify(violations));
  }, 60000);

  test('the whole-view version seed enumerates the shared collection under cover', async () => {
    const readings = await sharedReadings('full-version');
    const covered = readings.filter(({ arm }) => arm !== 'collection');
    const violations = excessVisits(readings);
    expect(violations).toHaveLength(2 * covered.length);
    expect(covered.map(({ draft, counter, mounted }) => [draft - mounted, counter - mounted]))
      .toEqual(covered.map(() => [0, 0]));
    console.info('SHARED_FULL_VERSION_SEED=' + JSON.stringify(violations));
  }, 60000);

  function countNameTests(source, seed) {
    const calling = 'const inputs=version(site,key,true);if(';
    source = once(source, calling, 'const inputs=compareNames(()=>version(site,key,true));if(');
    const grouped = [...source.matchAll(/(items\[\d+\]\[1\]) in (j\d+)(?=\?m\?)/g)];
    if (grouped.length) {
      expect(grouped).toHaveLength(1);
      const [[guard, entry, table]] = grouped;
      const declared = new RegExp('const ' + table + '=\\{__proto__:null,(.*?)\\};').exec(source);
      const names = [...declared[1].matchAll(/\[("[^"]+")\]:0/g)].map(match => match[1]);
      expect(names.length).toBeGreaterThan(1);
      return once(source, guard, seed
        ? '(' + names.map(name => `(nameTests+=selectingMembers,${entry}===${name})`).join('||') + ')'
        : '(nameTests+=selectingMembers,' + guard + ')');
    }
    const separate = [...source.matchAll(/items\[\d+\]\[1\]==="(?:arm\d+|zhome)"(?=\?m\?)/g)];
    for (const [guard] of separate) source = once(source, guard + '?m?', '(nameTests+=selectingMembers,' + guard + ')?m?');
    return source;
  }

  async function selectorReadings(seed = false) {
    const readings = [];
    for (const mode of modes) for (const arms of [3, 12]) for (const visits of [1, 6, 8]) {
      readings.push(await page(mode, 0, async evaluate => {
        for (let i = 1; i < visits; i++) {
          const arm = arms - 1 - (i % 2);
          await evaluate(`click('go-${arm}')`);
          expect(await evaluate('location.pathname')).toBe('/arm' + String(arm).padStart(2, '0'));
        }
        await evaluate("click('away')");
        expect(await evaluate(`[...document.querySelectorAll('[data-testid^="visit-"]')].filter(node=>node.closest('[inert]')).length`))
          .toBe(visits);
        const reading = await evaluate(`(()=>{nameTests=0;const start=performance.now();click('increment');
          return {mode:${JSON.stringify(mode)},arms:${arms},visits:${visits},tests:nameTests,ms:performance.now()-start};})()`);
        expect(await evaluate("get('count').textContent")).toBe('1');
        return reading;
      }, { fixture: 'member-selector-' + arms, mutate: source => countNameTests(source, seed) }));
    }
    return readings;
  }

  function selectorViolations(readings) {
    // Count all covered tests caused by a press with one distinct input set.
    return readings.filter(({ tests, visits }) => tests !== visits);
  }

  test('route names with equal membership inputs share a selector test', async () => {
    const readings = await selectorReadings();
    console.info('MEMBER_SELECTOR=' + JSON.stringify(readings));
    expect(selectorViolations(readings)).toEqual([]);
  }, 30000);

  test('repeating the name test for each arm exceeds the selector bound', async () => {
    const readings = await selectorReadings(true);
    console.info('MEMBER_SELECTOR_SEED=' + JSON.stringify(readings));
    expect(selectorViolations(readings)).toEqual(readings);
    expect(readings.every(({ tests, visits }) => tests > visits)).toBe(true);
  }, 30000);

  test('a shared collection reads zero payload elements on ten turns after an equal reply', async () => {
    const readings = await equalReplyReadings(s => s, 'member-shared-equal');
    console.info('SHARED_EQUAL_REPLY=' + JSON.stringify(readings));
    expect(readings.map(({ turns }) => turns.map(({ reads }) => reads))).toEqual(
      modes.flatMap(() => sizes.map(() => Array(10).fill(0))));
  }, 30000);

  test('holding the old equal payload makes the shared collection reread it', async () => {
    const equal = '{old.memberInputs=inputs;return old;}';
    const readings = await equalReplyReadings(source => once(source, equal, 'return old;'), 'member-shared-equal');
    expect(readings.map(({ size, turns }) => turns.filter(({ reads }) => reads >= size).length))
      .toEqual([10, 10, 10, 10]);
  }, 30000);

  async function coveredReplies(evaluate, aborted) {
    const held = delayed = { requested: Promise.withResolvers(), reply: Promise.withResolvers() };
    await evaluate("globalThis.first=get('row-0');click('home');click('reload')");
    await held.requested.promise;
    rows = rows.slice(1);
    await evaluate("click('reload')");
    await fixtureReady({ evaluate }, 'shared resource reply', "get('loaded').textContent==='7'");
    expect(aborted).toEqual(['/rows/1']);
    held.reply.resolve([0]);
    await evaluate(frames);
    expect(await evaluate("[location.pathname,first.isConnected,!!first.closest('[inert]')]")).toEqual(['/', true, true]);
    rows = [0, ...rows];
    await evaluate("click('reload')");
    await fixtureReady({ evaluate }, 'restored shared resource reply', "get('loaded').textContent==='8'");
    expect(requests).toBe(4);
    expect(await evaluate("[location.pathname,first.isConnected,!!first.closest('[inert]')]")).toEqual(['/', true, true]);
    await evaluate("click('collection')");
    expect(await evaluate("get('row-1')===second")).toBe(true);
    return evaluate("get('draft-0').value");
  }

  test('omitting only the resource input keeps the draft through two replies under cover', async () => {
    const drafts = [];
    for (const mode of modes) for (const fixture of ['member-shared', 'member-routed']) {
      drafts.push(await page(mode, 8, async (evaluate, send, aborted) => {
        await evaluate("click('collection');globalThis.second=get('row-1');get('draft-0').focus()");
        await send('Input.insertText', { text: 'pending draft' });
        expect(await evaluate("get('draft-0').value")).toBe('pending draft');
        return coveredReplies(evaluate, aborted);
      }, { fixture, mutate: source => once(source, 'm?[resources[0].value,', 'm?[') }));
    }
    console.info('COVERED_RESOURCE_INPUT_SEED=' + JSON.stringify(drafts));
    expect(drafts).toEqual(Array(4).fill('pending draft'));
  }, 30000);

  for (const mode of modes) {
    test(mode + ' awaits draft retention across refusal and a later covered publication', async () => {
      await page(mode, 8, async (evaluate, send) => {
        await evaluate("click('detail');get('draft--1').focus()");
        await send('Input.insertText', { text: 'covered draft' });
        expect(await evaluate("get('draft--1').value")).toBe('covered draft');
        await evaluate("click('home');click('refuse')");
        if (mode === 'dev') expect(await evaluate('document.body.exact.verdict')).toBe('CommitRefused');
        expect(await evaluate("get('draft--1').value")).toBe('covered draft');
        await evaluate("click('increment')");
        expect(await evaluate("get('count').textContent")).toBe('1');
        const covered = await evaluate("get('draft--1')?.value ?? null");
        await evaluate("click('detail')");
        const reopened = await evaluate("[location.pathname,get('draft--1')?.value]");
        // cacheRefuse clears the region cache, so the next accepted covered
        // publication has no retained subtree to return.
        console.info('COVERED_REFUSAL_AWAITED=' + JSON.stringify({ mode, covered, reopened }));
        expect([covered, reopened]).toEqual(mode === 'dev'
          ? ['covered draft', ['/detail', 'covered draft']]
          : [null, ['/detail', '']]);
      }, { fixture: 'member-routed' });
    }, 30000);
    for (const shape of ['tab', 'stack', 'tabs-twice', 'second-test']) {
      test(mode + ' retires rows under a deeper route-name test (' + shape + ')', async () => {
        await page(mode, 8, async (evaluate, send) => {
          await evaluate("click('collection');get('draft-0').focus()");
          await send('Input.insertText', { text: 'covered draft' });
          expect(await evaluate("get('draft-0').value")).toBe('covered draft');
          const stack = shape === 'stack';
          await evaluate(`click('${stack ? 'detail' : 'home'}')`);
          expect(await evaluate("!!get('draft-0').closest('[inert]')")).toBe(true);
          await evaluate("click('remove');click('remove')");
          expect(await evaluate("[errors.length,!!get('draft-0').closest('[inert]')]")).toEqual([0, true]);
          await evaluate(`click('${stack ? 'home' : 'collection'}')`);
          expect(await evaluate("[location.pathname,get('draft-0').value,!!get('draft-0').closest('[inert]')]"))
            .toEqual(['/collection', '', false]);
        }, { fixture: 'member-deep-' + shape });
      }, 30000);
    }
    for (const fixture of ['member-shared', 'member-routed']) {
      test(mode + ' ' + fixture + ' reconciles filter, keys, guard, replies and aborts', async () => {
        const live = await page(mode, 8, async (evaluate, send, aborted) => {
          await evaluate("click('collection');globalThis.first=get('row-0');globalThis.second=get('row-1');get('draft-0').focus()");
          await send('Input.insertText', { text: 'edited' });
          expect(await evaluate("get('draft-0').value")).toBe('edited');
          await evaluate("click('home');click('remove');click('remove');click('collection')");
          expect(await evaluate("[get('draft-0').value,get('row-1')===second]")).toEqual(['', true]);
          await evaluate("first=get('row-0');click('home');click('rekey');click('collection')");
          expect(await evaluate("[get('row-0')!==first,get('row-1')===second]")).toEqual([true, true]);
          await evaluate("click('home');click('guard');click('collection')");
          expect(await evaluate("!!get('row-0')")).toBe(false);
          await evaluate("click('home');click('guard');click('collection');get('draft-0').focus()");
          await send('Input.insertText', { text: 'edited again' });
          expect(await evaluate("get('draft-0').value")).toBe('edited again');
          expect(await coveredReplies(evaluate, aborted)).toBe('');
          return evaluate("[...get('rows').children].map(row=>[row.dataset.testid,row.firstElementChild.value])");
        }, { fixture });
        const cold = await page(mode, 8, async evaluate => {
          await evaluate("click('collection')");
          return evaluate("[...get('rows').children].map(row=>[row.dataset.testid,row.firstElementChild.value])");
        }, { fixture });
        expect(live).toEqual(cold);
      }, 30000);
    }

    test(mode + ' shared collection retires drafts when its covered viewport window shrinks', async () => {
      await page(mode, 8, async (evaluate, send) => {
        await evaluate("click('collection')");
        await fixtureReady({ evaluate }, 'initial shared window', "!!get('draft-7')");
        await evaluate("globalThis.last=get('row-7');get('draft-7').focus()");
        await send('Input.insertText', { text: 'tall' });
        expect(await evaluate("get('draft-7').value")).toBe('tall');
        await evaluate("click('detail')");
        for (const [height, observation] of [[500, 'short'], [700, 'tall']]) {
          await resize(send, height);
          await fixtureReady({ evaluate }, 'covered shared window', `get('height').textContent==='${observation}'`);
          expect(await evaluate("last.isConnected&&!!last.closest('[inert]')")).toBe(true);
        }
        await evaluate("click('collection')");
        expect(await evaluate("[get('rows').children.length,get('draft-7').value]")).toEqual([8, '']);
      }, { fixture: 'member-shared-window' });
    }, 30000);

    for (const fixture of ['member-shared', 'member-routed']) {
      test(mode + ' ' + fixture + ' reads owned state under cover, refuses an invalid guard body and retires removed children', async () => {
        await page(mode, 8, async (evaluate, send) => {
          await evaluate("click('detail');click('toggle');click('home');coveredDetail=0;click('gate')");
          expect(await evaluate("[location.pathname,coveredDetail]")).toEqual(['/', 1]);
          await evaluate("click('detail')");
          expect(await evaluate("!!get('draft--1')")).toBe(true);
          await evaluate("get('draft--1').focus()");
          await send('Input.insertText', { text: 'retained' });
          expect(await evaluate("get('draft--1').value")).toBe('retained');
          await evaluate("click('home');click('refuse')");
          if (mode === 'dev') expect(await evaluate('document.body.exact.verdict')).toBe('CommitRefused');
          await evaluate("click('detail')");
          expect(await evaluate("[location.pathname,get('draft--1').value]")).toEqual(['/detail', 'retained']);
          await evaluate("click('home');click('gate');click('gate');click('detail')");
          expect(await evaluate("get('draft--1').value")).toBe('');
        }, { fixture, counted: true });
      }, 30000);
    }

    test(mode + ' reconciles filters, keys, guards and real resource replies on uncover', async () => {
      const live = await page(mode, 8, async evaluate => {
        await evaluate(`globalThis.firstRow=get('row-0');globalThis.secondRow=get('row-1');click('search');click('remove');click('home');`);
        expect(await evaluate(`[!!get('row-0'),get('row-1')===secondRow,firstRow.isConnected]`)).toEqual([false, true, false]);
        await evaluate(`firstRow.click();click('search');click('restore');click('home');`);
        expect(await evaluate(`[get('presses').textContent,!!get('row-0'),get('row-0')===firstRow]`)).toEqual(['0', true, false]);
        await evaluate(`firstRow=get('row-0');click('search');click('rekey');click('home');`);
        expect(await evaluate(`[!!get('row-0'),get('row-0')===firstRow,get('row-1')===secondRow]`)).toEqual([true, false, true]);
        await evaluate(`click('search');click('guard');click('home');`);
        expect(await evaluate(`!!get('row-0')`)).toBe(false);
        await evaluate(`click('search');click('guard');click('home');`);
        expect(await evaluate(`!!get('row-0')`)).toBe(true);
        rows = rows.slice(1);
        await evaluate(`firstRow=get('row-0');click('search');click('reload');`);
        await fixtureReady({ evaluate }, 'covered resource reply', `get('loaded')?.textContent==='7'`);
        expect(requests).toBe(2);
        expect(await evaluate(`[firstRow.isConnected,!!firstRow.closest('[inert]')]`)).toEqual([true, true]);
        await evaluate(`click('home');firstRow.click();`);
        expect(await evaluate(`[location.pathname,!!get('row-0'),firstRow.isConnected,get('presses').textContent,get('row-1')===secondRow]`))
          .toEqual(['/', false, false, '0', true]);
        await evaluate(`click('row-1')`);
        expect(await evaluate(`get('presses').textContent`)).toBe('1');
        return evaluate(`get('rows').textContent`);
      });
      const cold = await page(mode, 7, evaluate => evaluate(`get('rows').textContent`), { first: 1 });
      expect(live).toBe(cold);
    }, 30000);

    test(mode + ' leaves covered membership intact after refusal and abort', async () => {
      await page(mode, 8, async (evaluate, _send, aborted) => {
        await evaluate(`globalThis.firstRow=get('row-0');click('search');click('refuse');`);
        if (mode === 'dev') expect(await evaluate('document.body.exact.verdict')).toBe('CommitRefused');
        await evaluate(`click('home')`);
        expect(await evaluate(`[get('rows').children.length,get('row-0')===firstRow]`)).toEqual([8, true]);
        delayed = { requested: Promise.withResolvers(), reply: Promise.withResolvers() };
        await evaluate(`click('search');click('reload');`);
        await delayed.requested.promise;
        rows = rows.slice(0, 7);
        await evaluate(`click('reload')`);
        await fixtureReady({ evaluate }, 'settled replacement reply', `get('loaded')?.textContent==='7'`);
        expect(aborted).toEqual(['/rows/1']);
        expect(requests).toBe(3);
        delayed.reply.resolve();
        await evaluate(frames);
        await evaluate(`click('home')`);
        expect(await evaluate(`[get('rows').children.length,get('row-0')===firstRow,!!get('row-7')]`)).toEqual([7, true, false]);
      });
    }, 30000);

    test(mode + ' reconciles a covered height-dependent row window after native resize', async () => {
      await page(mode, 8, async (evaluate, send) => {
        expect(await evaluate(`get('rows').children.length`)).toBe(8);
        await evaluate(`globalThis.firstRow=get('row-0');click('search');`);
        await send('Emulation.setDeviceMetricsOverride', { width: 800, height: 500, mobile: false, deviceScaleFactor: 1 });
        await fixtureReady({ evaluate }, 'height observation', `get('height')?.textContent==='short' || errors.length>0`);
        expect(await evaluate('errors')).toEqual([]);
        await evaluate(`click('home')`);
        await fixtureReady({ evaluate }, 'uncovered window', `!get('rows')?.closest('[inert]')`);
        expect(await evaluate(`[get('rows').children.length,get('row-0')===firstRow,!!get('row-1')]`)).toEqual([1, true, false]);
      }, { fixture: 'member-window' });
    }, 30000);
  }
});
