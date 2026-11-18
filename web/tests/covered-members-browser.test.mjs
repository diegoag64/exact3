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

function instrument(source, eager) {
  if (eager) {
    const check = 'if(shapeSameInputs(inputs,old.memberInputs.slice(old.memberInputs.length-inputs.length))){old.memberInputs=inputs;return old;}';
    source = once(source, check, '');
  }
  const visit = 'const id=JSON.stringify(key(v,site)),ordinal=';
  source = once(source, visit, 'if(covered)coveredVisits++;' + visit);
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
  return readings.flatMap(({ mode, size, fixture, draft, counter }) =>
    Object.entries({ draft, counter }).filter(([, count]) => count !== 0)
      .map(([action, count]) => ({ mode, size, fixture, action, count })));
}

describe('covered collection membership', () => {
  let temp, browser, server, served, rows, requests, delayed;
  beforeAll(async () => {
    temp = mkdtempSync(join(tmpdir(), 'exact-covered-'));
    const build = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'turn-correctness', 'covered_members_fixture_publishes'], {
      env: { ...process.env, CARGO_INCREMENTAL: '0', EXACT_TURN_CASES: temp },
      stdout: 'inherit', stderr: 'inherit',
    });
    expect(await build.exited).toBe(0);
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
    const hasResource = !fixture.startsWith('member-gates');
    served = readFileSync(join(temp, name + '.html'), 'utf8');
    if (hasResource) served = once(served, 'https://covered.example/rows/', new URL('/rows/', server.url).href);
    if (counted) served = instrument(served, eager);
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
          let covered=false,coveredVisits=0,payloadReads=0,gateReads=0,comparingMembers=false;
          function compareMembers(read){comparingMembers=true;try{return read()}finally{comparingMembers=false}}
          globalThis.get=id=>document.querySelector('[data-testid="'+id+'"]');
          globalThis.click=id=>get(id).click();`,
      });
      if (fixture.endsWith('window')) await resize(send, 700);
      await send('Page.navigate', { url: server.url.href });
      const loaded = hasResource ? `get('loaded')?.textContent==='${size}'` : 'true';
      await fixtureReady({ evaluate }, name, `${loaded} && !!get('row-${first}')?.onclick`);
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

  async function equalReplyReadings(seed = s => s) {
    const readings = [];
    for (const mode of modes) for (const size of sizes) {
      readings.push(await page(mode, size, async evaluate => {
        const held = delayed = { requested: Promise.withResolvers(), reply: Promise.withResolvers() };
        await evaluate(`click('search');payloadReads=0;click('reload');`);
        await held.requested.promise;
        expect(await evaluate(`[get('status').textContent,!!get('rows').closest('[inert]')]`)).toEqual(['pending', true]);
        held.reply.resolve(rows);
        await fixtureReady({ evaluate }, 'equal resource reply', `get('status')?.textContent==='ready'`);
        expect(requests).toBe(2);
        const replyReads = await evaluate('payloadReads');
        expect(replyReads).toBeGreaterThanOrEqual(size);
        const turns = [];
        for (let turn = 1; turn <= 10; turn++) {
          const ms = await evaluate(`(()=>{payloadReads=0;const start=performance.now();click('increment');return performance.now()-start})()`);
          await evaluate(frames);
          expect(await evaluate(`get('count').textContent`)).toBe(String(turn));
          turns.push({ reads: await evaluate('payloadReads'), ms });
        }
        return { mode, size, replyReads, turns };
      }, { fixture: 'member-equal', mutate: source => countPayloadReads(seed(source)) }));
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
    return { mode, size, fixture, draft, counter, draftMs, counterMs };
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
  }, 60000);

  test('performing covered enumeration on every publication exceeds the same zero bound', async () => {
    const rows = await readings(true);
    const violations = selections.flatMap(({ fixture, mounted }) => modes.flatMap(mode =>
      sizes.flatMap(size => ['draft', 'counter'].map(action => ({ mode, size, fixture, action, count: mounted(size) })))));
    console.info('COVERED_MEMBERS_SEED=' + JSON.stringify(excessVisits(rows)));
    expect(excessVisits(rows)).toEqual(violations);
  }, 60000);

  for (const mode of modes) {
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
