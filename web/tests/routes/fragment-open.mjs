import assert from 'node:assert/strict';
import {copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {chromium, suiteBrowser} from '../../../tools/browser/launch.mjs';
import {documentFor} from '../routes-publication.mjs';
import {once} from '../support/differential.mjs';

function source(variant) {
  const tab = variant === 'tabs';
  const render = variant === 'cold' ? 'request' : 'build';
  return `routes nav
  ${tab ? 'tab ' : ''}home "/" render=build
    detail "/detail" render=${render}
      deep "/detail/deep" render=${render}
    side "/side" render=build
  ${tab ? 'tab other "/other" render=build\n  ' : ''}notfound render=build
component FragmentEntry
  state count = 0
  action increment
    count = count + 1
  action follow(url: string)
    nav = go(nav, url)
  action previous
    nav = back(nav)
  view
    main navigationKey=\`\${top(nav).id}\` navigate=follow
      text top(nav).name testId="screen"
      button press=increment testId="increment"
        text count.toString()
      if top(nav).name == "home"
        link href="/detail" testId="first"
          text "Detail"
      if top(nav).name == "detail"
        link href="/side#x" testId="second"
          text "Side"
        button press=previous testId="back"
          text "Back"
${variant === 'pane' ? `      scroll height=160 overflow="auto" testId="pane"
        text "Pane space" height=900 min-height=900
        text "Pane target" id="pane-target"
        text "Pane tail" height=500 min-height=500
` : ''}      text "Space" height=1800
      text "Target" id="x"
      text "Tail" height=1200
      text "/*continuation{*/" testId="authored-marker"
`;
}

function publish(root, variant, profile) {
  const app = join(root, variant), dir = join(root, variant + '-' + profile);
  mkdirSync(app, {recursive:true});
  copyFileSync(new URL('history-app.json', import.meta.url), join(app, 'app.json'));
  writeFileSync(join(app, 'app.contract'), source(variant));
  const result = Bun.spawnSync(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test',
    'cold-entries', 'route_loading_publication', '--', '--ignored', '--exact'], {
    env:{...Bun.env, CARGO_INCREMENTAL:'0',
      EXACT_ROUTE_LOADING_BUILD:JSON.stringify([app, dir, profile === 'development', false])},
  });
  assert.equal(result.exitCode, 0, result.stdout.toString() + result.stderr.toString());
  return dir;
}

function documentHost(dir, seed, cache) {
  const rows = JSON.parse(readFileSync(join(dir, 'routes.json'), 'utf8'));
  const home = readFileSync(join(dir, 'index.html'), 'utf8');
  const side = seed?.side && seed.side(readFileSync(join(dir, documentFor(rows, '/side').document), 'utf8'));
  const seeded = typeof seed === 'function' && seed(home);
  return Bun.serve({hostname:'127.0.0.1', port:0, fetch(request) {
    const url = new URL(request.url);
    const headers = {'content-type':'text/html', 'cache-control':cache ? 'max-age=60' : 'no-store'};
    if (url.pathname === '/outside') return new Response('<p>Outside</p>', {headers});
    const row = documentFor(rows, url.pathname + url.search);
    if (row.redirect) return Response.redirect(new URL(row.redirect, url), row.status);
    const html = row.document === 'index.html' ? seeded || home : side && url.pathname === '/side'
      ? side : readFileSync(join(dir, row.document), 'utf8');
    return new Response(html, {headers, status:row.status ?? 200});
  }});
}

async function snapshot(page) {
  return page.evaluate(async () => {
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const entry = navigation.currentEntry, target = document.getElementById('x');
    const pane = document.querySelector('[data-testid=pane]'), paneTarget = document.getElementById('pane-target');
    const state = entry.getState();
    return {
      persisted:window.fragmentPersisted, stack:state?.router?.stack.map(visit => visit.slice(0,3)), savedOffset:state?.scroll?.window?.[1],
      pane:pane?.scrollTop, paneVisible:pane && paneTarget.getBoundingClientRect().top >= pane.getBoundingClientRect().top &&
        paneTarget.getBoundingClientRect().bottom <= pane.getBoundingClientRect().bottom,
      screen:document.querySelector('[data-testid=screen]:not([inert] *)')?.textContent ?? document.body.innerText.trim(),
      address:location.pathname+location.search+location.hash,
      key:entry.key, startKey:window.startKey, status:document.body.routeCheck?.entry?.status,
      visit:state?.router?.stack.at(-1),
      offset:scrollY, target:target?.getBoundingClientRect().top,
      rewrites:window.addressRewrites,
    };
  });
}

function at(step, screen, address, key = step.startKey) {
  assert.equal(step.screen, screen, 'fragment open screen');
  assert.equal(step.address, address, 'fragment open address');
  assert.ok(key, 'the browser supplies an entry key');
  assert.equal(step.key, key, 'fragment open entry key');
}

async function blockScripts(page, origin, path) {
  await page.route(origin+path.split('#',1)[0], async route => {
    const response = await route.fetch();
    await route.fulfill({response, headers:{...response.headers(), 'content-security-policy':"script-src 'none'"}});
  });
}

async function noScripts(context, origin, path) {
  const page = await context.newPage();
  try {
    await blockScripts(page, origin, path);
    assert.equal((await page.goto(origin+path)).status(), 200);
    return await snapshot(page);
  } finally { await page.close(); }
}

const journeys = {
  async authoredBack({page, open}) {
    for (const address of ['/', '/#x']) {
      const home = await open(address);
      at(home, 'home', address);
      await page.getByTestId('first').click();
      const detail = await snapshot(page);
      at(detail, 'detail', '/detail', detail.key);
      assert.notEqual(detail.key, home.key);
      await page.getByTestId('back').click();
      at(await snapshot(page), 'home', address, home.key);
      await page.goForward();
      at(await snapshot(page), 'detail', '/detail', detail.key);
    }
  },
  async link({page, open, profile}) {
    const home = await open('/#x');
    at(home, 'home', '/#x');
    assert.equal(home.visit?.[5], '', 'the session visit leaves the fragment with the browser');
    assert.equal(home.rewrites, 0, 'an already canonical open makes no rewrite');
    assert.equal(await page.getByTestId('authored-marker').textContent(), '/*continuation{*/');
    if (profile === 'development') assert.equal(home.status, 200);
    await page.getByTestId('first').click();
    const detail = await snapshot(page);
    at(detail, 'detail', '/detail', detail.key);
    assert.notEqual(detail.key, home.key);
    await page.goBack();
    at(await snapshot(page), 'home', '/#x', home.key);
    await page.goForward();
    at(await snapshot(page), 'detail', '/detail', detail.key);
  },
  async canonical({open, profile}) {
    for (const fragment of ['x', 'abcdefghijklmnop']) {
      const home = await open('/?campaign=mail#'+fragment);
      at(home, 'home', '/#'+fragment);
      assert.equal(home.visit?.[2], '/');
      assert.equal(home.rewrites, 1, 'a canonicalizing open rewrites once');
      if (profile === 'development') assert.equal(home.status, 200);
    }
  },
  async deep({page, open, profile}) {
    const outside = await open('/outside');
    at(outside, 'Outside', '/outside');
    const deep = await open('/detail/deep#x');
    at(deep, 'deep', '/detail/deep#x');
    assert.notEqual(deep.key, outside.key);
    if (profile === 'development') assert.equal(deep.status, 200);
    await page.goBack();
    at(await snapshot(page), 'Outside', '/outside', outside.key);
  },
  async unknown({open, profile}) {
    const plain = await open('/missing', 404);
    at(plain, 'notfound', '/missing');
    const outside = await open('/outside');
    at(outside, 'Outside', '/outside');
    const fragment = await open('/missing#x', 404);
    at(fragment, plain.screen, '/missing#x');
    assert.notEqual(fragment.key, plain.key);
    if (profile === 'development') assert.deepEqual([plain.status, fragment.status], [404, 404]);
  },
  async reload({page, open}) {
    const initial = await open('/#x');
    at(initial, 'home', '/#x');
    assert.equal((await page.reload()).status(), 200);
    at(await snapshot(page), 'home', '/#x', initial.key);
  },
  async departure({page, open}) {
    const initial = await open('/#x');
    at(initial, 'home', '/#x');
    const outside = await open('/outside');
    at(outside, 'Outside', '/outside');
    assert.notEqual(outside.key, initial.key);
    await page.goBack();
    at(await snapshot(page), 'home', '/#x', initial.key);
  },
  async scroll({context, origin, open}) {
    const before = await noScripts(context, origin, '/#x'), after = await open('/#x');
    at(before, 'home', '/#x');
    at(after, before.screen, before.address);
    assert.equal(before.visit, undefined);
    assert.ok(after.visit, 'the live session stamps the entry');
    assert.ok(before.offset > 1500, 'the browser reaches the far target before activation');
    assert.deepEqual([after.offset, after.target], [before.offset, before.target], 'the session preserves the browser fragment placement');
  },
};

async function reloadStack({page, context, origin, open}) {
  const home = await open('/#x');
  at(home, 'home', '/#x');
  await page.getByTestId('first').click();
  const detail = await snapshot(page);
  at(detail, 'detail', '/detail', detail.key);
  assert.notEqual(detail.key, home.key);
  await page.getByTestId('second').click();
  const side = await snapshot(page);
  at(side, 'side', '/side#x', side.key);
  assert.notEqual(side.key, detail.key);
  assert.deepEqual(side.stack.map(visit => visit[1]), ['home','detail','side']);
  const offset = 412;
  await page.evaluate(y => scrollTo(0,y), offset);
  assert.equal((await snapshot(page)).offset, offset);
  const loaded = page.waitForEvent('load');
  await page.evaluate(() => setTimeout(() => navigation.reload(),0));
  await loaded;
  const reloaded = await snapshot(page);
  at(reloaded, 'side', '/side#x', side.key);
  assert.deepEqual(reloaded.stack, side.stack, 'reload adopts the visits of the non-declared stack');
  assert.equal(reloaded.savedOffset, offset, 'reload reads the captured window offset');
  assert.equal(reloaded.offset, offset, 'reloaded window returns to the saved offset');
  const cold = await noScripts(context, origin, '/side#x');
  assert.equal(cold.screen, 'side');
  assert.equal(cold.stack, undefined);
  assert.ok(cold.offset > 1500 && cold.target >= 0 && cold.target < 850,
    'the browser uses the fragment target when scripts are blocked on a fresh document');
  await blockScripts(page, origin, '/side#x');
  assert.equal((await page.reload()).status(), 200);
  const blocked = await snapshot(page);
  at(blocked, 'side', '/side#x', side.key);
  assert.equal(blocked.offset, offset, 'native reload retains its previous window offset with scripts blocked');
  console.info('FRAGMENT_RELOAD', JSON.stringify({saved:reloaded.savedOffset, active:reloaded.offset,
    blockedReload:blocked.offset, blockedCold:cold.offset, blockedColdTarget:cold.target}));
}

async function refusedOpen({page, open}) {
  const refused = await open('/#x');
  at(refused, 'home', '/#x');
  assert.equal(await page.evaluate(() => window.fragmentRefused), true);
  assert.equal(refused.visit, undefined, 'the refused opening turn writes no router');
  await page.evaluate(() => location.hash = 'late');
  await page.waitForURL('**/#late');
  const native = await snapshot(page);
  at(native, 'home', '/#late', native.key);
  assert.notEqual(native.key, refused.key);
  assert.equal(native.visit, undefined, 'the native fragment move writes no router');
  assert.equal(await page.evaluate(() => window.fragmentOpen('/side')), 'Accepted');
  at(await snapshot(page), 'side', '/side', native.key);
}

async function paneFragment({context, origin, open}) {
  const cold = await noScripts(context, origin, '/#pane-target');
  assert.ok(cold.pane > 0 && cold.paneVisible, 'cold HTML scrolls the pane to its target');
  const active = await open('/#pane-target');
  at(active, 'home', '/#pane-target');
  assert.deepEqual([active.pane,active.paneVisible], [cold.pane,cold.paneVisible],
    'the opening turn preserves the pane target and offset');
}

async function cacheReturn({page, open}) {
  const initial = await open('/#x');
  at(initial, 'home', '/#x');
  await page.getByTestId('increment').click();
  await open('/outside');
  await page.goBack({waitUntil:'commit'});
  const returned = await snapshot(page);
  at(returned, 'home', '/#x', initial.key);
  assert.equal(returned.persisted, true, 'pageshow reports a back-forward cache return');
  assert.equal(await page.getByTestId('increment').textContent(), '1');
}


export function fragmentOpenTests({test, afterAll}) {
  let root, browser, cacheBrowser;
  const sites = new Map();
  afterAll(async () => {
    try { await browser?.close(); await cacheBrowser?.close(); }
    finally { if (root) rmSync(root, {recursive:true, force:true}); }
  });

  async function run(variant, profile, journey, seed, cache = false) {
    root ??= mkdtempSync(join(tmpdir(), 'exact-fragment-open-'));
    const name = variant+'/'+profile;
    if (!sites.has(name)) sites.set(name, publish(root, variant, profile));
    const server = documentHost(sites.get(name), seed, cache);
    try {
      const launcher = cache
        ? cacheBrowser ??= await suiteBrowser('chromium', {needs:['bfcache'], ignoreDefaultArgs:['--disable-back-forward-cache']})
        : browser ??= await suiteBrowser('chromium');
      const context = await launcher.newContext({viewport:{width:1100, height:850}});
      try {
        await context.addInitScript(() => {
          addEventListener('pageshow', event => window.fragmentPersisted = event.persisted);
          window.startKey = navigation.currentEntry?.key;
          window.addressRewrites = 0;
          const replace = history.replaceState.bind(history);
          history.replaceState = (...args) => {
            window.addressRewrites++;
            return replace(...args);
          };
        });
        const page = await context.newPage(), errors = [], origin = server.url.origin;
        page.on('pageerror', error => errors.push(error.message));
        const open = async (path, status = 200) => {
          assert.equal((await page.goto(origin+path)).status(), status, 'document status for '+path);
          return snapshot(page);
        };
        await journey({page, context, origin, open, profile});
        assert.deepEqual(errors, [], 'no page exceptions');
      } finally { await context.close(); }
    } finally { server.stop(true); }
  }

  for (const variant of ['whole', 'tabs', 'cold'])
    for (const profile of ['release', 'development'])
      for (const [name, journey] of Object.entries(journeys))
        test(`fragment open ${variant}/${profile} ${name}`, () => run(variant, profile, journey), 60000);

  let cache = false;
  try { cache = !!chromium({needs:['bfcache']}); }
  catch (error) { console.info('FRAGMENT_CACHE_UNAVAILABLE', error.message); }
  for (const profile of ['release', 'development']) {
    if (cache) test(`fragment open returns from the cache/${profile}`, () => run('whole', profile, cacheReturn, undefined, true), 60000);
    test(`fragment open reload adopts stack and scroll/${profile}`, () => run('pane', profile, reloadStack), 60000);
    test(`fragment open awaited refused opening turn releases the fragment/${profile}`, async () => {
      const turn = 'function turn(body){';
      const refuse = html => once(html, turn,
        "window.fragmentOpen=raw=>turn(()=>{nav=routeMove('open',nav,raw);});"+turn+
        "if(!window.fragmentRefused){window.fragmentRefused=true;body=()=>{throw Error('first turn refused');};}");
      await assert.rejects(() => run('whole', profile, refusedOpen, refuse),
        error => error.code === 'ERR_ASSERTION' && error.message.startsWith('fragment open address') &&
          error.actual === '/side#late' && error.expected === '/side');
    }, 60000);
    test(`fragment open awaited pane target placement/${profile}`, async () => {
      await assert.rejects(() => run('pane', profile, paneFragment),
        error => error.code === 'ERR_ASSERTION' &&
          error.message.startsWith('the opening turn preserves the pane target and offset') &&
          error.actual[0] === 0 && error.actual[1] === false);
    }, 60000);
    test(`fragment open rejects comparing the full entry address/${profile}`, async () => {
      const seed = html => once(html, "e.url?.split('#',1)[0]===url", 'e.url===url');
      await assert.rejects(() => run('whole', profile, journeys.authoredBack, seed),
        error => error.code === 'ERR_ASSERTION' && error.message.startsWith('fragment open address') &&
          error.actual === '/' && error.expected === '/#x');
    }, 60000);
    test(`fragment open rejects losing the saved stack/${profile}`, async () => {
      const seed = {side:html => once(html, 'router=start.router;', 'router=null;')};
      await assert.rejects(() => run('pane', profile, reloadStack, seed),
        error => error.code === 'ERR_ASSERTION' && error.message.startsWith('reload adopts the visits of the non-declared stack') &&
          error.actual.map(visit => visit[1]).join() === 'home,side');
    }, 60000);
    test(`fragment open rejects parsing the hash as route syntax/${profile}`, async () => {
      const open = 'const d=routeURL(routeAddress()';
      const seed = html => once(html, open+',true),router=start.router;', open+'+location.hash,true),router=start.router;');
      await assert.rejects(() => run('whole', profile, journeys.link, seed),
        error => error.code === 'ERR_ASSERTION' && error.message.startsWith('fragment open screen') &&
          JSON.parse(error.actual).reason === 'Syntax' && JSON.parse(error.actual).detail === 'fragment');
    }, 60000);

    test(`fragment open rejects dropping the hash during the first stamp/${profile}`, async () => {
      const stamp = "](null,'',published?url:url+location.hash);record=null;";
      const seed = html => once(html, stamp, "](null,'',url);record=null;");
      await assert.rejects(() => run('whole', profile, journeys.canonical, seed),
        error => error.code === 'ERR_ASSERTION' && error.message.startsWith('fragment open address') &&
          error.expected === '/#x' && error.actual === '/');
    }, 60000);
  }
}
