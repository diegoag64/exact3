// Timing of the two responses and the frames they make visible, under the mobile lab profile.
import assert from 'node:assert/strict';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {documentFor} from './routes-publication.mjs';
import {fixtureReady} from './support/browser.mjs';
import {inspect} from './turns/script-scope.mjs';

const root = resolve(import.meta.dir, '../..');
const duration = {data: 120, region: 180};
const seed = process.env.EXACT_ROUTE_REQUESTS_SEED;
const expectEarly = process.env.EXACT_ROUTE_REQUESTS_EARLY === '1';
const mainSource = process.env.EXACT_ROUTE_REQUESTS_MAIN_SRC;
const frameGainMs = 50;
const median = values => values.slice().sort((a, b) => a - b)[Math.floor(values.length / 2)];
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
const selector = id => `[data-testid="${id}"]`;
const json = path => JSON.parse(readFileSync(path, 'utf8'));
const observation = `(() => {
  const reading = self.reading = {click:null, first:null, withData:null, withFreshData:null, wave:1, error:[]};
  const element = id => document.querySelector('[data-testid="' + id + '"]');
  let queued = false;
  function observe() {
    if (queued) return;
    queued = true;
    requestAnimationFrame(time => {
      queued = false;
      const detail = element('detail');
      if (detail?.textContent !== '7' || !detail.getClientRects().length ||
          getComputedStyle(detail).visibility === 'hidden') return;
      reading.first ??= time;
      const wave = element('first')?.textContent.match(/^item\\/7#(\\d+)$/)?.[1];
      const query = new URL(location.href).searchParams.get('q') ?? '';
      if (!wave || element('second')?.textContent !== 'extra/7:' + query + '#' + wave) return;
      reading.withData ??= time;
      if (+wave === reading.wave) reading.withFreshData ??= time;
    });
  }
  new MutationObserver(observe).observe(document, {subtree:true, childList:true, characterData:true, attributes:true});
  addEventListener('pointerdown', event => {
    if (event.target.closest('[data-testid="item-link"]')) reading.pointer = event.timeStamp;
  }, true);
  addEventListener('click', event => {
    if (event.target.closest('[data-testid="item-link"]')) {
      if (!event.isTrusted) throw Error('The reading needs a trusted click');
      reading.click = event.timeStamp;
    }
  }, true);
  addEventListener('error', event => reading.error.push(event.message));
  addEventListener('unhandledrejection', event => reading.error.push(String(event.reason)));
})();`;

async function pageFor(browser, profile) {
  const {targetId, sessionId} = await browser.page();
  const send = (method, params) => browser.cdp.send(method, params, sessionId);
  const requests = [], failed = new Map();
  const network = ({method, params, sessionId:at}) => {
    if (at !== sessionId) return;
    if (method === 'Network.requestWillBeSent') requests.push(params);
    if (method === 'Network.loadingFailed') failed.set(params.requestId, params);
  };
  browser.cdp.listeners.push(network);
  const page = {
    send, requests, failed,
    async close() {
      browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(network), 1);
      await browser.cdp.send('Target.closeTarget', {targetId});
    },
    async evaluate(expression) {
      const {result, exceptionDetails} = await send('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
      if (exceptionDetails) throw Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
      return result.value;
    },
  };
  await send('Page.enable');
  await send('Network.enable');
  await send('Emulation.setCPUThrottlingRate', {rate:profile.cpu_slowdown});
  await send('Emulation.setDeviceMetricsOverride', {
    width:profile.viewport[0], height:profile.viewport[1], deviceScaleFactor:1, mobile:true,
  });
  await send('Network.emulateNetworkConditions', {
    offline:false, latency:profile.rtt_ms, connectionType:'cellular3g',
    downloadThroughput:profile.down_kbps * 125, uploadThroughput:profile.up_kbps * 125,
  });
  await send('Page.addScriptToEvaluateOnNewDocument', {source:observation});
  return page;
}

async function click(page, id) {
  const point = await page.evaluate(`(() => {
    const rect = document.querySelector(${JSON.stringify(selector(id))}).getBoundingClientRect();
    return {x:rect.left+rect.width/2, y:rect.top+rect.height/2};
  })()`);
  for (const type of ['mousePressed', 'mouseReleased']) {
    await page.send('Input.dispatchMouseEvent', {type, button:'left', clickCount:1, ...point});
  }
}

async function presented(page, condition) {
  await fixtureReady(page, 'route request timing', condition);
  // The timestamp is the first opportunity to paint. Read after two more frame callbacks.
  await page.evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');
}

async function read(page, browser, origin, site, leg, template, early = expectEarly) {
  const requests = site === 'requests';
  const ready = `Number.isFinite(reading.${requests ? 'withData' : 'first'})`;
  if (leg === 'launch') {
    await page.send('Page.navigate', {url:origin + "/items/7"});
  } else {
    await page.send('Page.navigate', {url:origin});
    await presented(page, `document.readyState === 'complete' && !!document.querySelector('${selector('item-link')}')`);
    if (leg === 'warm') {
      await click(page, 'item-link');
      await presented(page, ready);
      await click(page, 'list-link');
      await presented(page, `!!document.querySelector('${selector('item-link')}')`);
      await page.evaluate(`Object.assign(reading,{click:null,first:null,withData:null,withFreshData:null,wave:2});performance.clearResourceTimings()`);
    }
    await click(page, 'item-link');
  }
  await presented(page, requests ? 'Number.isFinite(reading.withFreshData)' : ready);
  const sample = await page.evaluate(`(() => {
    const timings = performance.getEntriesByType('resource');
    const start = ${leg === 'launch' ? '0' : 'reading.click'};
    const began = ${leg === 'launch' ? '0' : 'reading.pointer ?? start'};
    const path = entry => new URL(entry.name).pathname;
    function one(match) {
      const rows = timings.filter(row => row.startTime >= began && match(path(row)));
      if (!rows.length) return null;
      return {start:rows[0].startTime-start, end:rows[0].responseEnd-start, count:rows.length};
    }
    return {click:reading.click, first:reading.first-start,
      withData:reading.withData === null ? null : reading.withData-start,
      withFreshData:reading.withFreshData === null ? null : reading.withFreshData-start,
      head:performance.getEntriesByName('head-entry')[0]?.startTime ?? null,
      render:performance.getEntriesByName('render-entry')[0]?.startTime ?? null,
      template:one(pathname => pathname === ${JSON.stringify(template)}),
      chunks:timings.filter(row => row.startTime >= began && path(row).startsWith('/regions/')).length,
      item:one(pathname => pathname === '/api/item/7'),
      extra:one(pathname => pathname === '/api/extra/7'),
      excluded:one(pathname => pathname.startsWith('/api/closed/')), errors:reading.error};
  })()`);
  assert.deepEqual(sample.errors, [], browser.lines.join('\n'));
  assert.equal(sample.excluded, null);
  assert.ok(sample.first >= 0);
  if (leg !== 'launch') assert.ok(Number.isFinite(sample.click));
  if (requests) {
    assert.equal(sample.item?.count, 1, 'one no-store item response');
    assert.equal(sample.extra?.count, 1, 'one no-store extra response');
    assert.ok(sample.withData >= sample.first);
    if (leg === 'launch' && early) {
      for (const request of [sample.item, sample.extra]) {
        assert.ok(Number.isFinite(sample.render) && request.start < sample.render,
          `route request starts before the render script (${request.start} >= ${sample.render})`);
      }
    } else if (leg !== 'launch') {
      assert.ok(sample.item.start >= 0 && sample.extra.start >= 0, 'requests wait for the click');
    }
  }
  return sample;
}

async function until(check, reason) {
  const end = Date.now() + 4000;
  while (!check()) {
    if (Date.now() >= end) throw Error(reason);
    await delay(5);
  }
}

const field = id => `document.querySelector('${selector(id)}')?.textContent`;
function dataRequests(page) {
  return page.requests.filter(row => new URL(row.request.url).pathname.startsWith('/api/'));
}
function assertStarts(paths, expected) {
  assert.deepEqual(paths.slice().sort(), expected.slice().sort(), 'one transport per declared source and owner');
}

async function ownership(browser, origin, profile, routeCount, mode) {
  const page = await pageFor(browser, profile);
  const time = performance.now();
  try {
    received = [];
    responseCounts.clear();
    scenario = 'completed';
    await page.send('Page.navigate', {url:origin + '/items/7?q=blue'});
    await presented(page, `${field('followup')}?.startsWith('followup/') && !!${field('late')}`);
    const reading = await page.evaluate(`(() => {
      const render = performance.getEntriesByName('render-entry')[0].startTime;
      return Object.fromEntries(performance.getEntriesByType('resource')
        .filter(e=>new URL(e.name).pathname.startsWith('/api/'))
        .map(e=>[new URL(e.name).pathname,{start:e.startTime-render,end:e.responseEnd-render}]));
    })()`);
    assertStarts(received, [
      '/api/item/7', '/api/extra/7?q=blue', '/api/late/7?suffix=local',
      '/api/followup/item%2F7%231',
    ]);
    assert.equal(dataRequests(page).length, 4, 'two early sources and two late sources');
    assert.ok(reading['/api/item/7'].end < 0 && reading['/api/extra/7'].end < 0,
      'one completed reply per derived source waits for the turn');
    assert.ok(reading['/api/late/7'].start > 0 && reading['/api/followup/item%2F7%231'].start > 0,
      'state and answer inputs stay on the ordinary path');
    assert.equal(await page.evaluate(field('marker')), '/*request.transport*/');
    assert.deepEqual(await page.evaluate('reading.error'), []);
    const work = await page.evaluate('document.body.routeRequestWork ?? null');
    assert.deepEqual(work, mode === 'development' ? {starts:2, probes:3, promoted:2, retired:0} : null);
    return {routeCount, mode, early:2, late:2, elapsedMs:performance.now()-time, reading, work};
  } finally { await page.close(); }
}

async function rejection(browser, origin, profile, kind, mode) {
  const page = await pageFor(browser, profile);
  scenario = kind;
  received = [];
  responseCounts.clear();
  try {
    if (['timeout','abort','abort-reply'].includes(kind)) {
      await page.send('Page.addScriptToEvaluateOnNewDocument', {source:`{
        const fetchNative = fetch;
        if (${kind === 'abort'}) addEventListener('pagehide', event => {
          sessionStorage.exit = event.persisted ? 'persisted' : 'discarded';
        }, {once:true});
        self.fetch = (url, options) => {
          const path = new URL(url, location.href).pathname;
          if (${kind === 'timeout'} && ['/api/item/7','/api/late/7'].includes(path)) {
            options = {...options, signal:AbortSignal.any([options.signal,AbortSignal.timeout(40)])};
          }
          if (${kind === 'abort-reply'} && path === '/api/item/7') {
            const injected = new AbortController();
            options = {...options, signal:AbortSignal.any([options.signal,injected.signal])};
            setTimeout(() => injected.abort(), 50);
          }
          if (${kind === 'abort'} && ['/api/item/7','/api/extra/7'].includes(path)) {
            options.signal.addEventListener('abort', () => {
              sessionStorage.ended = Number(sessionStorage.ended || 0) + 1;
            }, {once:true});
          }
          return fetchNative(url, options);
        };
      }`});
    }
    const query = kind === 'mute' ? 'mute' : 'blue';
    await page.send('Page.navigate', {url:origin + '/items/7?q=' + query});
    const early = () => dataRequests(page).filter(row => /\/api\/(?:item|extra)\/7(?:\?|$)/.test(row.request.url));
    await until(() => early().length === (kind === 'mute' ? 1 : 2), 'Derived sources started their actual transports');
    if (kind === 'abort') {
      await until(() => received.length === 2, 'The origin received both active GETs');
      assert.equal(await page.evaluate("performance.getEntriesByName('render-entry').length"), 0);
      await page.send('Page.navigate', {url:origin});
    }
    if (kind === 'abort' || kind === 'closed') {
      await presented(page, `!!document.querySelector('${selector('item-link')}')`);
      if (kind === 'abort') {
        assert.deepEqual(await page.evaluate('[sessionStorage.exit, Number(sessionStorage.ended || 0)]'),
          ['discarded', 2], 'A nonpersisted page exit aborts both pending controllers');
      } else {
        await until(() => early().every(row=>page.failed.get(row.requestId)?.canceled), 'Closed request gates cancel both pending transports');
        assertStarts(received, ['/api/item/7', '/api/extra/7?q=blue']);
      }
      assert.equal(dataRequests(page).length, 2);
      assert.deepEqual(await page.evaluate('reading.error'), []);
    } else if (kind === 'mute') {
      await presented(page, `${field('first')} === 'item/7#1' && ${field('followup')}?.startsWith('followup/')`);
      assert.equal(early().length, 1, 'a false URL gate sends nothing');
      assert.equal(await page.evaluate(field('second')), '');
    } else if (kind === 'mismatch') {
      await presented(page, `${field('first')} === 'item/8#1' && ${field('second')} === 'extra/8:green#1' &&
        ${field('followup')}?.startsWith('followup/') && !!${field('late')}`);
      await until(() => early().every(row=>page.failed.has(row.requestId)), 'Old argument requests are cancelled');
      assert.equal(dataRequests(page).filter(row=>new URL(row.request.url).pathname === '/api/item/8').length, 1);
      assert.equal(dataRequests(page).filter(row=>new URL(row.request.url).pathname === '/api/extra/8').length, 1);
      assert.deepEqual(await page.evaluate('reading.error'), []);
    } else if (kind === 'refusal') {
      await presented(page, "document.body.textContent.includes('\"reason\":\"Duplicate\"')");
      await until(() => early().every(row=>page.failed.get(row.requestId)?.canceled), 'A refused URL cancels both requests');
      assert.equal(dataRequests(page).length, 2);
      assert.equal(await page.evaluate(field('first')), undefined);
    } else {
      const failure = {timeout:'timeout', 'abort-reply':'refused'}[kind] ?? 'error';
      const late = kind === 'abort-reply' ? `${field('late')} === 'late/7#1'` : `${field('late-failure')} === '${failure}'`;
      await presented(page, `${field('failure')} === '${failure}' && (${late}) && ${field('second')} === 'extra/7:blue#1'`);
      if (kind === 'abort-reply' && mode === 'development') {
        const deliveries = await page.evaluate("document.body.exact.deliveries.filter(reply=>reply.kind==='Refused')");
        assert.equal(deliveries.length, 1, 'one typed completion for the aborted request');
        assert.equal(deliveries[0].verdict, 'Accepted');
      }
      assert.equal(early().length, 2);
      assert.equal(dataRequests(page).filter(row=>row.request.url.includes('/api/followup/')).length, 0);
      assert.deepEqual(await page.evaluate('reading.error'), []);
    }
  } finally { await page.close(); }
}

const regressions = ['controls', 'scope', 'missing-fetch', 'throwing-fetch', 'new-entry',
  'persisted', 'referer', 'kept-router', 'visit-field', 'router-field', 'formatter', 'carrier'];
const launchPath = '/items/7?q=blue';

async function regression(browser, origin, profile, mode, kind) {
  scenario = kind;
  const site = {
    controls:'controls', scope:'controls', 'visit-field':'visit', 'router-field':'router-visit',
  }[kind] ?? 'owners8';
  current = `${site}/${mode}`;
  const html = readFileSync(join(scratch, current, 'routes/1.html'), 'utf8');
  if (kind === 'scope') {
    assert.ok(html.includes('function controlOffer('), 'the selected document has managed change controls');
    assert.deepEqual(inspect(html).errors, [], 'selected script has no unbound names');
    return;
  }
  if (kind.endsWith('-field')) {
    assert.ok(!html.includes('data-exact-route-requests'), 'a visit field excludes startup code');
  }
  if (kind === 'formatter' || kind === 'carrier') {
    const mark = kind === 'formatter' ? origin + '/api/item/{id}' : "credentials:'omit'";
    assert.equal(html.split(mark).length - 1, 1, `${kind} is emitted once`);
    return;
  }

  const page = await pageFor(browser, profile);
  try {
    let previousDocument;
    if (kind === 'kept-router') {
      current = `legacy/${mode}`;
      await page.send('Page.navigate', {url:origin + launchPath});
      await presented(page, `${field('followup')}?.startsWith('followup/')`);
      previousDocument = await page.evaluate('performance.timeOrigin');
      assert.equal(await page.evaluate('navigation.currentEntry.getState().router.stack.at(-1)[1]'), 'legacy');
      current = `owners8/${mode}`;
    }
    received = [];
    requestHeaders = [];
    responseCounts.clear();
    const before = dataRequests(page).length;
    if (kind.endsWith('-fetch') || kind === 'persisted') {
      const transport = {
        'missing-fetch': 'undefined',
        'throwing-fetch': "() => { throw Error('transport not installed'); }",
        persisted: `(url, options) => {
          if (['/api/item/7','/api/extra/7'].includes(new URL(url).pathname))
            options.signal.addEventListener('abort', () => self.aborts++);
          return self.nativeFetch(url, options);
        }`,
      }[kind];
      await page.send('Page.addScriptToEvaluateOnNewDocument', {source:
        `self.nativeFetch = self.fetch; self.aborts = 0; self.fetch = ${transport};`});
    }
    if (kind === 'kept-router') await page.send('Page.reload');
    else await page.send('Page.navigate', {url:origin + launchPath + (kind === 'referer' ? '&discarded=opaque' : '')});
    if (kind.endsWith('-field')) {
      await presented(page, `${field('first')} === 'item/7#1'`);
      assert.equal(received.filter(path => path === '/api/item/7?tab=list').length, 1);
    } else if (kind === 'controls') {
      await presented(page, `${field('first')} === 'item/7#1' || reading.error.length`);
      assert.deepEqual(await page.evaluate('reading.error'), []);
      await click(page, 'draft');
      await page.evaluate(`document.querySelector('${selector('draft')}').select()`);
      await page.send('Input.insertText', {text:'typed edit'});
      for (const type of ['keyDown', 'keyUp'])
        await page.send('Input.dispatchKeyEvent', {type, key:'Tab', code:'Tab', windowsVirtualKeyCode:9});
      assert.equal(await page.evaluate(field('draft-result')), 'typed edit', 'trusted input and change update the model');
    } else if (kind === 'kept-router') {
      await presented(page, `performance.timeOrigin !== ${previousDocument} && document.readyState === 'complete'`);
      assert.equal(await page.evaluate('navigation.currentEntry.getState().router.stack.at(-1)[1]'), 'legacy');
      assert.equal(dataRequests(page).length - before, 0, 'a restored route closes both early gates');
    } else if (kind === 'missing-fetch' || kind === 'throwing-fetch') {
      await presented(page, `${field('second')} === 'extra/7:blue#1' || reading.error.length`);
      assert.deepEqual(await page.evaluate('reading.error'), []);
      const outcome = kind === 'throwing-fetch' ? 'error' : 'none';
      assert.equal(await page.evaluate(field('failure')), outcome, 'the ordinary turn delivers the resource outcome');
      assert.equal(await page.evaluate(field('first')), outcome === 'none' ? 'item/7#1' : '');
      assert.equal(dataRequests(page).filter(row => row.request.url === origin + '/api/item/7').length, 1);
      if (mode === 'development') assert.equal(await page.evaluate(`(() => {
        const {work, deliveries} = document.body.exact;
        const ticket = work.find(event => new URL(event.url).pathname === '/api/item/7').ticket;
        return deliveries.filter(event => event.ticket === ticket).length;
      })()`), 1, 'the ordinary retry delivers once');
    } else {
      await presented(page, `${field('second')}?.startsWith('extra/7:blue#') && ${field('first')}?.startsWith('item/7#')`);
      const wave = kind === 'new-entry' ? 2 : 1;
      assert.equal(await page.evaluate(field('first')), 'item/7#' + wave);
      assert.equal(received.filter(path => path === '/api/item/7').length, wave);
      if (kind === 'new-entry') assert.ok(await page.evaluate(`performance.getEntriesByName(location.origin + '/api/item/7')[0].responseEnd <
        performance.getEntriesByName('render-entry')[0].startTime`), 'the old entry already had a completed reply');
      if (kind === 'persisted') assert.equal(await page.evaluate('self.aborts'), 0, 'a persisted hide keeps both leases');
      if (kind === 'referer') {
        assert.equal(await page.evaluate('location.pathname + location.search'), launchPath);
        assert.ok(await page.evaluate(`performance.getEntriesByType('resource').filter(e=>e.name.includes('/api/item/7'))[0].startTime <
          performance.getEntriesByName('render-entry')[0].startTime`), 'canonical referrer still sends early');
        assert.deepEqual(requestHeaders.filter(([path]) => /^\/api\/(item|extra)\//.test(path)).map(([, ref]) => ref),
          [origin + launchPath, origin + launchPath], 'the server receives the canonical Referer');
      }
    }
    assert.deepEqual(await page.evaluate('reading.error'), []);
  } catch (error) {
    const state = await page.evaluate(`({url:location.href, body:document.body?.innerText, errors:reading.error})`);
    throw new Error(`${mode}/${kind}: ${JSON.stringify({state, received})}`, {cause:error});
  } finally { await page.close(); }
}

const scratch = mkdtempSync(join(tmpdir(), 'exact-route-requests-'));
const routes = new Map();
let current, scenario, received = [], requestHeaders = [];
const responseCounts = new Map();
const server = Bun.serve({
  hostname:'127.0.0.1', port:0,
  async fetch(request) {
    const url = new URL(request.url);
    const path = url.pathname;
    if (path.startsWith('/api/')) {
      const key = path + url.search;
      received.push(key);
      requestHeaders.push([path, request.headers.get('referer')]);
      const wave = (responseCounts.get(key) ?? 0) + 1;
      responseCounts.set(key, wave);
      if ((scenario === 'http-error' || scenario === 'throwing-fetch') && ['/api/item/7','/api/late/7'].includes(path)) return new Response('', {status:503});
      const hold = ['abort','closed','mismatch','refusal','persisted'].includes(scenario) && /\/api\/(?:item|extra)\/7$/.test(path);
      // Delay only the answer. Both fetches must still pass the early-start bound.
      const lostLead = seed === 'frame' && !scenario && current === 'requests/release';
      await delay(hold ? 1000 : duration.data + (lostLead ? 200 : 0));
      const name = path.slice('/api/'.length);
      return Response.json({value:name + (url.searchParams.has('q') ? ':' + url.searchParams.get('q') : '') + '#' + wave, ok:true},
        {headers:{'Cache-Control':'no-store'}});
    }
    if (path === '/__delay-render.js') {
      await delay(350);
      return new Response('', {headers:{'Content-Type':'text/javascript','Cache-Control':'no-store'}});
    }
    const site = join(scratch, current);
    if (path.startsWith('/regions/')) {
      await delay(duration.region);
      return new Response(Bun.file(join(site, path.slice(1))));
    }
    const route = documentFor(routes.get(current) ?? json(join(site, 'routes.json')), path + url.search);
    if (route.redirect) return Response.redirect(new URL(route.redirect, url), route.status);
    // Mark entry into the published activation script without adding a DOM child.
    let tagged = false;
    const html = readFileSync(join(site, route.document), 'utf8');
    const body = new HTMLRewriter().on('head', {element(element) {
      element.prepend("<script>performance.mark('head-entry')</script>", {html:true});
    }}).on('body script', {element(element) {
      if (tagged || element.getAttribute('type') || element.getAttribute('src')) return;
      tagged = true;
      if (['completed','abort','closed','mismatch','refusal','new-entry','persisted','referer','missing-fetch','throwing-fetch'].includes(scenario)) {
        element.before('<script src="/__delay-render.js"></script>', {html:true});
      }
      const seedCode = seed === 'duplicate' && current === 'requests/release' ? "fetch('/api/item/7');" : "";
      const replace = {
        mismatch:'/items/8?q=green', closed:'/', refusal:'/items/7?q=blue&q=red',
      }[scenario];
      const address = replace ? `history.replaceState(null,'',${JSON.stringify(replace)});` : "";
      const action = {
        'new-entry': "history.pushState(null,'',location.href);",
        persisted: "dispatchEvent(new PageTransitionEvent('pagehide',{persisted:true}));",
        'missing-fetch': 'self.fetch=self.nativeFetch;',
        'throwing-fetch': 'self.fetch=self.nativeFetch;',
      }[scenario] ?? '';
      element.prepend(`performance.mark('render-entry');${address}${action}${seedCode}`, {html:true});
    }}).transform(html);
    return new Response(body, {status:route.status ?? 200, headers:{'Content-Type':'text/html; charset=utf-8'}});
  },
});
const origin = server.url.origin;
function publishFixtures(source, out) {
  const publish = Bun.spawnSync([
    'cargo', 'test', '-p', 'exact-static-web', '--test', 'route_requests', 'publish_route_requests',
  ], {cwd:source, stderr:'inherit', env:{
    ...process.env, CARGO_INCREMENTAL:'0', EXACT_ROUTE_REQUESTS_OUT:out, EXACT_ROUTE_REQUESTS_ORIGIN:origin,
    ...(source !== root ? {CARGO_TARGET_DIR:join(root, 'target/wreq1-main-build')} : {}),
  }});
  console.error(publish.stdout.toString().trim());
  assert.equal(publish.exitCode, 0, 'fixture publication');
}

try {
  publishFixtures(root, scratch);
  const mainLaunch = 'main/requests/release';
  if (mainSource) {
    publishFixtures(mainSource, join(scratch, 'main'));
    routes.set(mainLaunch, json(join(scratch, mainLaunch, 'routes.json')));
  }
  const profile = Bun.TOML.parse(readFileSync(join(root, 'apps/web-fixture/bar.toml'), 'utf8')).profiles.mobile_lab;
  const browser = await cdpBrowser({needs:['perf']});
  const reading = {browser:await browser.cdp.send('Browser.getVersion'), profile, duration, cells:{}};
  try {
    if (!process.argv[2] || process.argv[2] === 'regressions') {
      const failures = [];
      for (const mode of ['release','development']) for (const kind of regressions) {
        if (process.argv[3] && process.argv[2] === 'regressions' && !process.argv[3].split(',').includes(kind)) continue;
        try { await regression(browser, origin, profile, mode, kind); console.error(`PASS ${mode}/${kind}`); }
        catch (error) { console.error(error); failures.push(`${mode}/${kind}`); }
      }
      assert.deepEqual(failures, [], 'route request regressions');
    }
    for (const [site, mode] of [['control','release'], ['requests','release'], ['requests','development']]) {
      scenario = undefined;
      current = `${site}/${mode}`;
      if (process.argv[2] && process.argv[2] !== current) continue;
      const receipt = json(join(scratch, site, mode + '.json'));
      routes.set(current, json(join(scratch, current, 'routes.json')));
      const cell = reading.cells[current] = {bytes:receipt.files, regions:receipt.regions ?? null, legs:{}};
      const repetitions = mode === 'release' ? 5 : 1;
      for (const leg of ['cold', 'warm', 'launch']) {
        if (process.argv[3] && process.argv[3] !== leg) continue;
        console.error(`${current}/${leg} (${repetitions} samples)`);
        cell.legs[leg] = [];
        const compare = expectEarly && current === 'requests/release' && leg === 'launch';
        if (compare) assert.ok(mainSource, 'Set EXACT_ROUTE_REQUESTS_MAIN_SRC to the main source snapshot with the same fixture');
        const ordinary = [];
        const candidate = current;
        for (let i = 0; i < repetitions; i++) {
          if (compare) {
            current = mainLaunch;
            const baseline = await pageFor(browser, profile);
            try {
              received = [];
              responseCounts.clear();
              ordinary.push(await read(baseline, browser, origin, site, leg, null, false));
            } finally { await baseline.close(); }
          }
          current = candidate;
          const page = await pageFor(browser, profile);
          try {
            received = [];
            responseCounts.clear();
            const sample = await read(page, browser, origin, site, leg, receipt.regions?.templates?.detail ?? null);
            if (site === 'requests') {
              const expected = [leg === 'launch' ? '/api/extra/7?q=' : '/api/extra/7?q=blue', '/api/item/7'];
              assert.deepEqual(received.slice().sort(), Array.from({length:leg === 'warm' ? 2 : 1}, () => expected).flat().sort());
            }
            cell.legs[leg].push(sample);
          } catch (error) {
            const pageState = await page.evaluate(`({url:location.href, body:document.body?.innerText, reading:self.reading,
              resources:performance.getEntriesByType('resource').map(e=>e.name)})`);
            throw new Error(`${current}/${leg}/${i + 1}: ${JSON.stringify({pageState, received})}`, {cause:error});
          } finally { await page.close(); }
        }
        if (compare) {
          const withAnswers = median(cell.legs.launch.map(sample => sample.withFreshData));
          const ordinaryWithAnswers = median(ordinary.map(sample => sample.withFreshData));
          reading.launch = {ordinary, withAnswers, ordinaryWithAnswers, gain:ordinaryWithAnswers - withAnswers};
          assert.ok(reading.launch.gain >= frameGainMs,
            `first frame with both answers must gain at least ${frameGainMs} ms: ${ordinaryWithAnswers} → ${withAnswers} ms`);
        }
      }
      if (site === 'requests') {
        const page = await pageFor(browser, profile);
        try {
          received = [];
          await page.send('Page.navigate', {url:origin});
          await presented(page, `document.readyState === 'complete' && !!document.querySelector('${selector('protected-link')}')`);
          await click(page, 'protected-link');
          await presented(page, `location.pathname === '/' && location.search === '?q=guarded' &&
            !!document.querySelector('${selector('item-link')}')`);
          assert.deepEqual(received, [], 'authored navigation redirects before sending protected data');
          assert.deepEqual(await page.evaluate('reading.error'), []);
          responseCounts.clear();
          await page.send('Page.navigate', {url:origin + '/protected'});
          await presented(page, `${field('protected')} === 'secret#1'`);
          assert.deepEqual(received, ['/api/secret'], 'a direct open takes its ordinary resource path');
          assert.deepEqual(await page.evaluate('reading.error'), []);
        } catch (error) {
          const address = await page.evaluate('location.pathname + location.search');
          throw new Error(`${current} redirect settled at ${address}`, {cause:error});
        } finally { await page.close(); }
      }
    }
    if (expectEarly && (!process.argv[2] || process.argv[2] === 'ownership')) {
      reading.ownership = [];
      const leaving = await cdpBrowser({needs:['perf'], args:['--disable-back-forward-cache']});
      try {
        for (const routeCount of [8,64]) for (const mode of ['release','development']) {
          current = `owners${routeCount}/${mode}`;
          routes.set(current, json(join(scratch, current, 'routes.json')));
          if (routeCount === 8) for (const kind of ['closed','mismatch','abort','refusal','mute','http-error','timeout','abort-reply']) {
            if (process.env.EXACT_ROUTE_REQUESTS_CASE && process.env.EXACT_ROUTE_REQUESTS_CASE !== kind) continue;
            console.error(`${current}/${kind}`);
            await rejection(kind === 'abort' ? leaving : browser, origin, profile, kind, mode);
          }
          if (!process.env.EXACT_ROUTE_REQUESTS_CASE) {
            console.error(`${current}/completed`);
            reading.ownership.push(await ownership(browser, origin, profile, routeCount, mode));
          }
        }
      } finally { await leaving.close(); }
    }
  } finally { await browser.close(); }
  console.log(JSON.stringify(reading, null, 2));
} finally {
  await server.stop(true);
  rmSync(scratch, {recursive:true, force:true});
}
