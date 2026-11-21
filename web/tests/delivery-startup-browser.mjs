import {afterAll, beforeAll, describe, expect, test} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';

const modes = ['release', 'development'];
const read = id => `document.querySelector('[data-testid="${id}"]:not([inert] *)')`;

function once(text, anchor, replacement) {
  expect(text.split(anchor).length - 1, anchor).toBe(1);
  return text.replace(anchor, () => replacement);
}

function observe({hold, dropTap, throwPath, journal, historyGap}) {
  const stats = self.startup = {order: [], requests: [], replies: [], aborts: [], clicks: [], errors: [],
    decodes:0, tasks:0, scheduled:0, identity:crypto.randomUUID(), shown:[]};
  addEventListener('pageshow', event => stats.shown.push(event.persisted));
  addEventListener('pagehide', event => stats.exited = event.persisted);
  const find = id => document.querySelector(`[data-testid="${id}"]`);
  const nativeTimer = setTimeout.bind(self);
  self.beforeActivation = () => {
    if (historyGap) {
      history.replaceState(null, '', '/other');
      history.pushState(null, '', '/');
    }
    if (journal) {
      const stringify = JSON.stringify;
      JSON.stringify = (value, ...args) => {
        if (value?.url === 'https://delivery.example/inventory' && stats.inside === undefined) {
          const mark = find('mark');
          if (mark?.onclick) {
            stats.inside = null;
            mark.dispatchEvent(new MouseEvent('click', {bubbles:true}));
            stats.inside = find('marked').textContent;
          } else if (!stats.journalQueued) {
            stats.journalQueued = true;
            queueMicrotask(() => mark.click());
          }
        }
        return stringify(value, ...args);
      };
    }
    stats.cold = [find('marked')?.textContent, !!find('mark')?.onclick, !!find('row-0')];
    stats.coldPending = find('load-state')?.textContent;
    stats.activationState = [document.visibilityState, document.prerendering];
    stats.activationAt = performance.now();
    nativeTimer(() => stats.order.push(['between', !!find('mark')?.onclick]), 0);
    if (hold) self.setTimeout = (run, delay, ...args) => {
      if ((delay === undefined || delay === 0) && typeof run === 'function') stats.scheduled++;
      if (stats.scheduled === 1 && !stats.resume) {
        stats.resume = () => nativeTimer(() => {
          stats.tasks++;
          run(...args);
        }, 0);
        return;
      }
      return nativeTimer(run, delay, ...args);
    };
  };
  const parse = JSON.parse;
  JSON.parse = function (source, reviver) {
    const value = parse(source, reviver);
    if (Array.isArray(value?.rows) && value.rows[0]?.label === 'Item 0') stats.decodes++;
    return value;
  };
  addEventListener('click', event => {
    const id = event.target.closest('[data-testid]')?.dataset.testid;
    stats.clicks.push([id, event.isTrusted]);
    if (dropTap && id === 'mark') event.stopImmediatePropagation();
  }, true);
  addEventListener('error', event => stats.errors.push(event.message));
  addEventListener('unhandledrejection', event => stats.errors.push(String(event.reason)));
  const send = fetch;
  self.fetch = (url, options) => {
    if (new URL(url, location.href).hostname !== 'delivery.example') return send(url, options);
    const path = new URL(url).pathname;
    if (journal) stats.markAtDispatch = find('marked').textContent;
    stats.requests.push([path, !!document.currentScript?.hasAttribute('data-exact-route-requests')]);
    stats.order.push(['transport', !!find('mark')?.onclick]);
    options.signal.addEventListener('abort', () => stats.aborts.push(path), {once: true});
    if (path === throwPath) {
      throwPath = undefined;
      new Request('http://[');
    }
    return send('/reply' + path, options).then(response => {
      const text = response.text.bind(response);
      response.text = async () => {
        const body = await text();
        stats.replies.push(path);
        return body;
      };
      return response;
    }, error => {
      stats.networkError = path;
      throw error;
    });
  };
}

function checkOrSeed(check, seed, failure) {
  if (seed) {
    expect(check).toThrow(failure);
    console.log('COLD_SHELL_SEED ' + failure);
  } else {
    check();
  }
}

const pause = 'cold=startupBoundary();';
const current = "if(!startupAccepts(entry))return;";
const earlyTake = 'launch?.take(entry.resource,request,forced,routeTop()[2])';
const journalTurn = 'if(cacheUndo){queueMicrotask(()=>turn(body));return;}';
const badStatus = 'if(reply.status<200||reply.status>=300)';
const seeds = {
  statusOnly: html => once(html, current, "if(entry.status!=='Pending')return;"),
  lateJournal: html => once(html, journalTurn, journalTurn.replace('queueMicrotask', 'setTimeout')),
  wrongEntry: html => once(html, current,
    "if(held){held.reply.then(reply=>complete(resources[entry.resource].active.capability,reply));return;}" + current),
  inline: html => once(html, pause, ''),
  cancelled: html => once(html, current, ''),
  unclaimed: html => once(html, earlyTake, earlyTake.replace('request,forced,', 'request,true,')),
  swallowed: html => once(html, current, current + 'if(held)return;'),
  doubled: html => once(html, 'const result=turn(apply(decodeReply(entry,reply)));',
    'const result=turn(apply(decodeReply(entry,reply)));turn(apply(decodeReply(entry,reply)));'),
  perEntry: html => once(once(html, 'const timer=setTimeout(open);', 'const timer=0;'),
    'cold.then(()=>{', 'new Promise(done=>setTimeout(done)).then(()=>{'),
  http: html => once(html, badStatus, 'if(reply.status<200||reply.status>=600)'),
};

describe('cold shell', () => {
  let browser, output, temp;
  beforeAll(async () => {
    output = process.env.EXACT_DELIVERY_STARTUP_OUTPUT ??
      (temp = mkdtempSync(join(tmpdir(), 'exact-delivery-startup-')));
    if (temp) {
      const publish = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test',
        'turn-journey', 'delivery_startup_publications'], {
        env: {...process.env, CARGO_INCREMENTAL:'0', EXACT_DELIVERY_STARTUP_OUTPUT:output},
        stdout:'inherit', stderr:'inherit',
      });
      expect(await publish.exited).toBe(0);
    }
    browser = await cdpBrowser({needs:['bfcache']});
  }, 240000);
  afterAll(async () => {
    await browser?.close();
    if (temp) rmSync(temp, {recursive:true, force:true});
  });

  async function journey(mode, {
    hold = false, path = '/', seed, leave = false, variant = '', throwPath, networkFailure, journal, historyGap, background = false,
  }, run) {
    const received = [];
    const file = path.startsWith('/arrivals/') ? 'routes/1.html' : 'index.html';
    let html = readFileSync(join(output, variant, mode, file), 'utf8');
    if (seed && seeds[seed]) html = seeds[seed](html);
    html = once(html, '<script>(()=>{', '<script>beforeActivation()</script><script>(()=>{');
    const server = Bun.serve({hostname:'127.0.0.1', port:0, fetch(request) {
      const path = new URL(request.url).pathname;
      if (path.startsWith('/reply/')) {
        return new Promise(resolve => received.push({path, referrer:request.headers.get('referer'), reply(status = 200, size = 3) {
          resolve(Response.json({ok:true, rows:Array.from({length:size}, (_, id) => ({id, label:'Item ' + id}))},
            {status, headers:{'cache-control':'no-store'}}));
        }}));
      }
      return new Response(html, {headers:{'content-type':'text/html'}});
    }});
    const outside = leave && Bun.serve({hostname:'127.0.0.1', port:0, fetch() {
      return new Response('<!doctype html><title>Outside page</title><p>Outside page</p>',
        {headers:{'content-type':'text/html'}});
    }});
    let foreground;
    let target;
    if (background) {
      foreground = await browser.page();
      const {targetId} = await browser.cdp.send('Target.createTarget',
        {url:'about:blank', background:true, browserContextId:browser.browserContextId});
      const {sessionId} = await browser.cdp.send('Target.attachToTarget', {targetId, flatten:true});
      await browser.cdp.send('Page.bringToFront', {}, foreground.sessionId);
      target = {targetId, sessionId};
    } else {
      target = await browser.page();
    }
    const {targetId, sessionId} = target;
    const call = (method, params = {}) => browser.cdp.send(method, params, sessionId);
    const page = {async evaluate(expression) {
      const response = await call('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
      if (response.exceptionDetails) throw Error(response.exceptionDetails.exception?.description ?? response.exceptionDetails.text);
      return response.result.value;
    }};
    const wait = (name, signal) => fixtureReady(page, name, signal);
    const click = async id => {
      const point = await page.evaluate(`(() => {
        const rect = ${read(id)}.getBoundingClientRect();
        return {x:rect.x + rect.width / 2, y:rect.y + rect.height / 2};
      })()`);
      for (const type of ['mousePressed', 'mouseReleased']) {
        await call('Input.dispatchMouseEvent', {type, button:'left', clickCount:1, ...point});
      }
    };
    const receipt = async index => {
      await fixtureReady({evaluate:() => received.length > index}, 'HTTP request ' + index, '');
      return received[index];
    };
    const network = message => {
      if (message.sessionId !== sessionId || message.method !== 'Fetch.requestPaused') return;
      const {requestId} = message.params;
      const fail = networkFailure;
      networkFailure = false;
      return fail
        ? call('Fetch.failRequest', {requestId, errorReason:'ConnectionFailed'})
        : call('Fetch.continueRequest', {requestId});
    };
    browser.cdp.listeners.push(network);
    try {
      await call('Page.enable');
      if (networkFailure) await call('Fetch.enable', {patterns:[{urlPattern:'*/reply/arrival/7'}]});
      await call('Page.addScriptToEvaluateOnNewDocument', {
        source:`(${observe})(${JSON.stringify({hold, dropTap:seed === 'tap', throwPath, journal, historyGap})})`,
      });
      await call('Page.navigate', {url:new URL(path, server.url).href});
      await wait('shell click handler', `!!${read('mark')}?.onclick`);
      if (hold && !background) await wait('held transport task', '!!startup.resume');
      if (outside) await page.evaluate(`{
        const exit = document.createElement('a');
        exit.href = ${JSON.stringify(outside.url.href)};
        exit.dataset.testid = 'exit';
        exit.textContent = 'Outside page';
        exit.style.cssText = 'position:fixed;right:0;top:0;z-index:2147483647';
        document.documentElement.append(exit);
      }`);
      const settle = () => page.evaluate('new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))');
      const result = await run({page, received, wait, click, receipt, settle, call, address:server.url});
      expect(await page.evaluate('startup.errors')).toEqual([]);
      return result;
    } finally {
      browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(network), 1);
      for (const request of received) request.reply();
      await browser.cdp.send('Target.closeTarget', {targetId});
      if (foreground) await browser.cdp.send('Target.closeTarget', {targetId:foreground.targetId});
      server.stop(true);
      if (outside) outside.stop(true);
    }
  }

  for (const mode of modes) {
    test(`${mode} queues first transport after a page task with live shell controls`, async () => {
      for (const [seed, size] of [[undefined, 3], [undefined, 24], ['inline', 3]]) {
        await journey(mode, {seed}, async ({page, receipt, wait, received}) => {
          const request = await receipt(0);
          await wait('page task', "startup.order.some(([kind])=>kind==='between')");
          const order = await page.evaluate('startup.order');
          expect(await page.evaluate('startup.cold')).toEqual(['0', false, false]);
          expect(await page.evaluate(`${read('marked')}.textContent`)).toBe('0');
          checkOrSeed(() => expect(order, 'task order').toEqual([
            ['between', true], ['transport', true],
          ]), seed, 'task order');
          request.reply(200, size);
          await wait('first reply', `!!${read('row-' + (size - 1))}`);
          expect(await page.evaluate('document.querySelectorAll(\'[data-testid^="row-"]\').length')).toBe(size);
          expect(await page.evaluate('startup.decodes')).toBe(1);
          expect(received).toHaveLength(1);
          if (!seed) console.log(`COLD_SHELL_LAW ${mode} entries=1 starts=1 decodes=1 rows=${size} ms=${
            (await page.evaluate('performance.now()-startup.activationAt')).toFixed(1)}`);
        });
      }
    }, 25000);

    test(`${mode} answers a trusted press once while the transport task is held`, async () => {
      for (const seed of [undefined, 'tap']) {
        await journey(mode, {hold:true, seed, variant:'pending'}, async ({page, received, click, receipt, wait}) => {
          expect(await page.evaluate('startup.coldPending')).toBe('Pending 0');
          expect(await page.evaluate(`${read('load-state')}.textContent`)).toBe('Pending 0');
          await click('mark');
          expect(await page.evaluate('startup.clicks')).toEqual([['mark', true]]);
          const count = await page.evaluate(`${read('marked')}.textContent`);
          checkOrSeed(() => expect(count, 'trusted press committed once').toBe('1'), seed, 'trusted press committed once');
          if (!seed) {
            await click('refuse');
            expect(await page.evaluate(`${read('marked')}.textContent`)).toBe('1');
            expect(await page.evaluate(`${read('load-state')}.textContent`)).toBe('Pending 1');
            expect(await page.evaluate('startup.clicks')).toEqual([['mark', true], ['refuse', true]]);
          }
          expect(received).toHaveLength(0);
          await page.evaluate('startup.resume()');
          (await receipt(0)).reply();
          await wait('first reply', `!!${read('row-2')}`);
          expect(await page.evaluate(`${read('load-state')}.textContent`)).toBe(seed ? 'Settled 0' : 'Settled 1');
          expect(received).toHaveLength(1);
        });
      }
    }, 25000);

    test(`${mode} cancels the held transport while away and starts one after Back`, async () => {
      for (const seed of [undefined, 'cancelled']) {
        await journey(mode, {hold:true, seed}, async ({page, received, click, receipt, wait, settle}) => {
          await click('away');
          await wait('other pane', `location.pathname === '/other' && !!${read('other-pane')}`);
          expect(await page.evaluate('startup.clicks')).toEqual([['away', true]]);
          expect(await page.evaluate(`!!${read('collection')}`)).toBe(false);
          await page.evaluate('startup.resume()');
          if (seed) (await receipt(0)).reply();
          await settle();
          const away = await page.evaluate('startup.requests.length');
          checkOrSeed(() => expect(away, 'no transport while away').toBe(0), seed, 'no transport while away');
          await page.evaluate('history.back()');
          await wait('catalogue pane', `location.pathname === '/' && !!${read('collection')}`);
          (await receipt(away)).reply();
          await wait('back reply', `!!${read('row-2')}`);
          expect(received).toHaveLength(away + 1);
        });
      }
    }, 25000);

    test(`${mode} resumes original entries after a persisted Back`, async () => {
      await journey(mode, {hold:true, leave:true, variant:'pending'},
        async ({page, received, click, wait, receipt}) => {
          const identity = await page.evaluate('startup.identity');
          await click('mark');
          expect(await page.evaluate(`${read('load-state')}.textContent`)).toBe('Pending 1');
          await click('exit');
          await wait('outside document', 'document.title === "Outside page"');
          expect(received).toHaveLength(0);
          await page.evaluate('history.back()');
          await wait('returned shell', `!!${read('mark')}?.onclick && startup.shown.length > 0`);
          expect(await page.evaluate('startup.identity'), 'original document identity').toBe(identity);
          expect(await page.evaluate('startup.shown'), 'persisted pageshow').toEqual([false, true]);
          expect(await page.evaluate('startup.exited')).toBe(true);
          await wait('persisted page dispatches its held entry', 'startup.requests.length === 1');
          (await receipt(0)).reply();
          await wait('restored reply', `!!${read('row-2')}`);
          expect(await page.evaluate(`${read('load-state')}.textContent`)).toBe('Settled 1');
          expect(received).toHaveLength(1);
        });
    }, 25000);

    test(`${mode} a refused delivery closes an accepted startup gate`, async () => {
      for (const seed of [undefined, 'statusOnly']) {
        await journey(mode, {hold:true, variant:'gate', seed}, async ({page, received, click, receipt, wait, settle}) => {
          await click('mark');
          const blocker = await receipt(0);
          expect(blocker.path).toBe('/reply/arrival/blocker');
          blocker.reply();
          await wait('failed blocker after a refused view', `${read('gate-state')}?.textContent === 'Failed'`);
          await page.evaluate('startup.resume()');
          await settle();
          const requests = await page.evaluate('startup.requests.map(([path])=>path)');
          checkOrSeed(() => expect(requests, 'closed gate sends no inventory request').toEqual(['/arrival/blocker']),
            seed, 'closed gate sends no inventory request');
          if (seed) expect(requests).toEqual(['/arrival/blocker', '/inventory']);
          else expect(received.map(request => request.path)).toEqual(['/reply/arrival/blocker']);
        });
      }
    }, 25000);

    test(`${mode} a synchronous throw during deferred transport settles and retries once`, async () => {
      await journey(mode, {hold:true, variant:'pending', throwPath:'/inventory'},
        async ({page, received, click, receipt, wait, settle}) => {
          expect(await page.evaluate(`${read('load-state')}.textContent`)).toBe('Pending 0');
          await page.evaluate('startup.resume()');
          await settle();
          expect(await page.evaluate('startup.errors'), 'deferred exception has a delivery').toEqual([]);
          await wait('retry after synchronous throw', `!!${read('retry')}`);
          expect(await page.evaluate(`${read('load-state')}.textContent`)).toBe('Settled 0');
          expect(received).toHaveLength(0);
          await click('retry');
          (await receipt(0)).reply();
          await wait('settled retry', `!!${read('row-2')}`);
          expect(await page.evaluate('startup.requests.map(([path])=>path)')).toEqual(['/inventory', '/inventory']);
          expect(received).toHaveLength(1);
        });
    }, 25000);

    test(`${mode} a synchronous throw after activation refuses the press like the ordinary transport`, async () => {
      for (const [variant, hold] of [['gate-small', false], ['gate', true]]) {
        await journey(mode, {hold, variant, throwPath:'/arrival/blocker'},
          async ({page, received, click, receipt, settle}) => {
            if (hold) await page.evaluate('startup.resume()');
            const startup = await receipt(0);
            expect(startup.path).toBe('/reply/inventory');
            await click('mark');
            await settle();
            const attempts = await page.evaluate('startup.requests.length');
            expect(attempts).toBe(2);
            expect(received.map(request => request.path)).toEqual(['/reply/inventory']);
            await click('mark');
            await settle();
            expect(await page.evaluate(`${read('marked')}.textContent`), 'fresh press reads the restored value').toBe('1');
            expect(await page.evaluate('startup.errors')).toEqual([]);
            expect(await page.evaluate('startup.requests.length')).toBe(attempts + 1);
            expect((await receipt(1)).path).toBe('/reply/arrival/blocker');
          });
      }
    }, 25000);

    test(`${mode} starts in the activation turn in a hidden tab`, async () => {
      await journey(mode, {hold:true, background:true}, async ({page, receipt, wait}) => {
        await wait('page task', "startup.order.some(([kind])=>kind==='between')");
        expect(await page.evaluate('startup.activationState')).toEqual(['hidden', false]);
        expect(await page.evaluate('startup.order'), 'activation starts before the page task').toEqual([
          ['transport', true], ['between', true],
        ]);
        expect(await page.evaluate('startup.scheduled')).toBe(0);
        (await receipt(0)).reply();
      });
    }, 25000);

    test(`${mode} starts in the activation turn in a real prerender`, async () => {
      let html = readFileSync(join(output, mode, 'index.html'), 'utf8');
      html = once(html, '<script>(()=>{',
        `<script>(${observe})({hold:true});beforeActivation()</script><script>(()=>{`);
      html += '<script>fetch("/witness",{method:"POST",body:JSON.stringify(startup)})</script>';
      const attempts = [];
      let witness;
      const server = Bun.serve({hostname:'127.0.0.1', port:0, async fetch(request) {
        const path = new URL(request.url).pathname;
        if (path === '/witness') {
          witness = await request.json();
          return new Response();
        }
        if (path === '/reply/inventory') {
          attempts.push(path);
          return Response.json({rows:[{id:0, label:'Item 0'}]});
        }
        const body = path === '/trigger'
          ? '<script type="speculationrules">{"prerender":[{"source":"list","urls":["/"]}]}</script>'
          : html;
        return new Response(body, {headers:{'content-type':'text/html'}});
      }});
      // Attaching a page debugger causes Chromium to refuse prerendering.
      const {targetId} = await browser.cdp.send('Target.createTarget', {
        url:new URL('/trigger', server.url).href, browserContextId:browser.browserContextId,
      });
      try {
        await fixtureReady({evaluate:() => !!witness}, 'prerendered document witness', '');
        expect(witness.activationState).toEqual(['hidden', true]);
        expect(witness.requests, 'prerender sends during activation').toEqual([['/inventory', false]]);
        expect(witness.scheduled).toBe(0);
        expect(attempts).toEqual(['/reply/inventory']);
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
        server.stop(true);
      }
    }, 25000);

    test(`${mode} a hidden gap resumes when shown ahead of the held timer`, async () => {
      await journey(mode, {hold:true}, async ({page, receipt, received, wait, settle, call}) => {
        const cover = await browser.page();
        try {
          await browser.cdp.send('Page.bringToFront', {}, cover.sessionId);
          await wait('hidden document', "document.visibilityState === 'hidden'");
          expect(received).toHaveLength(0);
          await call('Page.bringToFront');
          await wait('shown dispatch', 'startup.requests.length === 1');
          (await receipt(0)).reply();
          await wait('reply after visibility', `!!${read('row-2')}`);
          await page.evaluate('startup.resume()');
          await settle();
          expect(received).toHaveLength(1);
        } finally {
          await browser.cdp.send('Target.closeTarget', {targetId:cover.targetId});
        }
      });
    }, 25000);

    test(`${mode} sends an ordinary held GET with its accepted referrer`, async () => {
      await journey(mode, {hold:true, variant:'referrer'}, async ({page, address, receipt, wait, settle}) => {
        await page.evaluate("history.pushState(history.state,'','/other')");
        expect(await page.evaluate('location.pathname')).toBe('/other');
        await page.evaluate('startup.resume()');
        await settle();
        expect(await page.evaluate('startup.requests'), 'ordinary request starts').toEqual([['/inventory', false]]);
        const request = await receipt(0);
        expect(request.referrer, 'HTTP Referer').toBe(address.href);
        request.reply();
        await wait('accepted reply', `${read('load-state')}.textContent === 'Settled 0'`);
      });
    }, 25000);

    for (const failure of ['http', 'network']) {
      test(`${mode} a ${failure} failure from the claimed launch GET waits and retries once`, async () => {
        await journey(mode, {hold:true, path:'/arrivals/7', variant:'pending', networkFailure:failure === 'network'},
          async ({page, received, click, receipt, wait, settle}) => {
            if (failure === 'http') (await receipt(0)).reply(503);
            await wait('launch failure buffered',
              failure === 'http' ? 'startup.replies.length === 1' : "startup.networkError === '/arrival/7'");
            expect(await page.evaluate(`${read('load-state')}.textContent`)).toBe('Pending 0');
            expect(await page.evaluate(`!!${read('retry')}`)).toBe(false);
            await page.evaluate('startup.resume()');
            await wait('launch retry available after resume', `!!${read('retry')}`);
            await click('retry');
            (await receipt(failure === 'http' ? 1 : 0)).reply();
            await wait('retried row', `!!${read('row-2')}`);
            await settle();
            expect(await page.evaluate('startup.requests')).toEqual([['/arrival/7', true], ['/arrival/7', false]]);
          });
      }, 25000);
    }

    test(`${mode} the replacement owns its reply when a claimed launch entry is superseded`, async () => {
      for (const seed of [undefined, 'wrongEntry']) {
        await journey(mode, {hold:true, path:'/arrivals/7', variant:'replace', seed},
          async ({page, received, click, wait, receipt, settle}) => {
            const original = await receipt(0);
            expect(original.path).toBe('/reply/arrival/7');
            original.reply(200, 24);
            await wait('launch body buffered', 'startup.replies.length === 1');
            await click('replace-request');
            expect(await page.evaluate('location.pathname')).toBe('/arrivals/8');
            const replacement = await receipt(1);
            expect(replacement.path).toBe('/reply/arrival/8');
            await page.evaluate('startup.resume()');
            await settle();
            const state = await page.evaluate(`[${read('load-state')}.textContent, !!${read('row-0')}]`);
            checkOrSeed(() => expect(state, 'buffered reply belongs to its entry').toEqual(['Pending 0', false]),
              seed, 'buffered reply belongs to its entry');
            if (seed) {
              expect(state).toEqual(['Settled 0', true]);
              return;
            }
            replacement.reply();
            await wait('replacement response', `!!${read('row-2')}`);
            expect(await page.evaluate(`!!${read('row-3')}`)).toBe(false);
            expect(received.map(request => request.path)).toEqual(['/reply/arrival/7', '/reply/arrival/8']);
          });
      }
    }, 25000);

    const replacements = [
      {kind:'arguments', variant:'arguments', path:'/reply/inventory/replacement', press:'mark'},
      {kind:'mutation refetch', variant:'mutation', path:'/reply/inventory', press:'save'},
      {kind:'Back then Forward', variant:'pending', path:'/reply/inventory', historyGap:true},
    ];
    for (const {kind, variant, path, press, historyGap} of replacements) {
      test(`${mode} the timer sends no superseded GET after ${kind}`, async () => {
        await journey(mode, {hold:true, variant, historyGap}, async ({page, received, click, wait, receipt, settle}) => {
          if (historyGap) {
            await page.evaluate('history.back()');
            await wait('Back to other', `location.pathname === '/other' && !!${read('other-pane')}`);
            await page.evaluate('history.forward()');
            await wait('Forward to catalogue', `location.pathname === '/' && !!${read('collection')}`);
          } else {
            await click(press);
          }
          let index = 0;
          if (kind === 'mutation refetch') {
            const mutation = await receipt(index++);
            expect(mutation.path).toBe('/reply/update');
            mutation.reply();
          }
          const replacement = await receipt(index);
          expect(replacement.path).toBe(path);
          expect(await page.evaluate(`${read('load-state')}.textContent.startsWith('Pending')`)).toBe(true);
          await page.evaluate('startup.resume()');
          replacement.reply();
          await wait('replacement settled', `!!${read('row-2')}`);
          await settle();
          expect(received.slice(index).map(request => request.path)).toEqual([path]);
        });
      }, 25000);
    }

    test(`${mode} the covered-pane journal drains a reentrant press before transport`, async () => {
      for (const seed of [undefined, 'lateJournal']) {
        await journey(mode, {variant:'pending', journal:true, seed}, async ({page, receipt, wait}) => {
          const request = await receipt(0);
          expect(await page.evaluate('startup.inside'), 'reentrant press waits for journal commit').toBe('0');
          const mark = await page.evaluate('startup.markAtDispatch');
          checkOrSeed(() => expect(mark, 'journal turn precedes transport').toBe('2'), seed, 'journal turn precedes transport');
          if (seed) expect(mark).toBe('1');
          request.reply();
          await wait('journal press settled', `${read('load-state')}.textContent === 'Settled 2'`);
        });
      }
    }, 25000);

    test(`${mode} schedules one task for eight accepted entries including keyed resources`, async () => {
      for (const seed of [undefined, 'perEntry']) {
        await journey(mode, {hold:true, variant:'keyed', seed}, async ({page, received, receipt, wait}) => {
          expect(await page.evaluate(`${read('authored-marker')}.textContent`)).toBe('/*resource.gates.end*/');
          const scheduled = await page.evaluate('startup.scheduled');
          checkOrSeed(() => expect(scheduled, 'one continuation task for eight entries').toBe(1),
            seed, 'one continuation task for eight entries');
          if (seed) expect(scheduled).toBe(8);
          if (!seed) expect(received).toHaveLength(0);
          await page.evaluate('startup.resume()');
          for (let index = 0; index < 8; index++) (await receipt(index)).reply();
          await wait('eight deliveries', 'startup.decodes === 8');
          if (!seed) console.log(`COLD_SHELL_LAW ${mode} entries=8 tasks=1 starts=8 decodes=8 ms=${
            (await page.evaluate('performance.now()-startup.activationAt')).toFixed(1)}`);
          await wait('catalogue rows', `!!${read('row-2')}`);
          expect(received.map(request => request.path).sort()).toEqual([
            '/reply/inventory',
            ...['five', 'four', 'one', 'seven', 'six', 'three', 'two'].map(key => '/reply/supplement/' + key),
          ]);
        });
      }
    }, 25000);

    test(`${mode} claims the request from the first script and applies an early reply once`, async () => {
      for (const seed of [undefined, 'unclaimed', 'swallowed', 'doubled']) {
        await journey(mode, {hold:true, path:'/arrivals/7', seed},
          async ({page, received, receipt, wait, settle}) => {
            const first = await receipt(0);
            expect(await page.evaluate('startup.requests')).toEqual([['/arrival/7', true]]);
            const aborts = await page.evaluate('startup.aborts');
            checkOrSeed(() => expect(aborts, 'first request was claimed').toEqual([]),
              seed === 'unclaimed', 'first request was claimed');
            if (!aborts.length) {
              first.reply();
              await wait('early body read', 'startup.replies.length === 1');
            }
            expect(await page.evaluate(`!!${read('row-0')}`)).toBe(false);
            await page.evaluate('startup.resume()');
            if (aborts.length) (await receipt(1)).reply();
            if (seed !== 'swallowed') await wait('claimed reply', `!!${read('row-2')}`);
            await settle();
            const rows = await page.evaluate('document.querySelectorAll(\'[data-testid^="row-"]\').length');
            checkOrSeed(() => expect(rows, 'buffered reply rendered once').toBe(3),
              seed === 'swallowed', 'buffered reply rendered once');
            if (seed !== 'swallowed') {
              const decodes = await page.evaluate('startup.decodes');
              checkOrSeed(() => expect(decodes, 'single reply preparation').toBe(1),
                seed === 'doubled', 'single reply preparation');
            }
            expect(await page.evaluate('startup.tasks')).toBe(1);
            expect(received).toHaveLength(aborts.length ? 2 : 1);
        });
      }
    }, 25000);

    test(`${mode} mounts retry on HTTP refusal and commits the retry once`, async () => {
      for (const seed of [undefined, 'http']) {
        await journey(mode, {seed}, async ({page, received, click, receipt, wait, settle}) => {
          (await receipt(0)).reply(503);
          await wait('HTTP refusal settled', `!!${read('retry')} || !!${read('row-0')}`);
          const refused = await page.evaluate(`[!!${read('retry')}, !!${read('row-0')}]`);
          checkOrSeed(() => expect(refused, 'HTTP refusal shows retry').toEqual([true, false]),
            seed, 'HTTP refusal shows retry');
          if (seed) return;
          await click('retry');
          expect(await page.evaluate('startup.clicks')).toEqual([['retry', true]]);
          (await receipt(1)).reply();
          await wait('retry result', `!!${read('row-2')}`);
          await settle();
          expect(await page.evaluate(`!!${read('retry')}`)).toBe(false);
          expect(received).toHaveLength(2);
        });
      }
    }, 25000);
  }
});
