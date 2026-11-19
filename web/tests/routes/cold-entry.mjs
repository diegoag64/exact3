import assert from 'node:assert/strict';

const text = (page, id) => page.evaluate(`matrix.text(${JSON.stringify(id)})`);
const click = (page, id) => page.evaluate(`void matrix.node(${JSON.stringify(id)}).click()`);

async function computedRoute({page, wait}) {
  assert.equal(await text(page, 'computed'), 'detail', 'the computed route is visible before navigation');
  assert.equal(await page.evaluate('location.pathname'), '/', 'computing the route has no navigation effect');
  assert.deepEqual(await page.evaluate('matrix.errors'), [], 'the computed route can run before the first navigation');
  await click(page, 'detail');
  assert.equal(await wait(page, "matrix.text('ordinary')==='declared public'"), true, 'the link reaches the computed route');
  assert.deepEqual(page.errors(), []);
}

async function rootValidation({page, wait}) {
  assert.equal(await text(page, 'divisor'), '1', 'the cold document agrees with activation');
  await click(page, 'refuse');
  assert.equal(await text(page, 'divisor'), '1', 'the unread root derive refuses zero');
  await click(page, 'accept');
  assert.equal(await text(page, 'divisor'), '2', 'a valid write after the refusal succeeds');
  await click(page, 'detail');
  assert.equal(await wait(page, "matrix.text('arrived')==='Detail'"), true);
  assert.equal(await text(page, 'divisor'), '2', 'the continuation receives the accepted divisor');
  assert.deepEqual(page.errors(), []);
}

async function timerHandoff({page, wait}) {
  assert.equal(await text(page, 'answer'), null, 'the answer is read only on the child route');
  await click(page, 'arm');
  await page.evaluate('new Promise(resolve=>setTimeout(resolve, 160))');
  await click(page, 'detail');
  assert.equal(await wait(page, "matrix.text('answer')!==null"), true, 'the child view mounts');
  assert.equal(await text(page, 'answer'), 'fired', 'a timer enabled after cold entry hands over its write');
  const cold = await page.evaluate("fetch('/detail').then(response=>response.text())");
  assert.equal(cold.includes('const T='), false, 'a cold child with no way to enable the timer ships no clock');
  const parsed = await page.evaluate(`new DOMParser().parseFromString(${JSON.stringify(cold)},'text/html').querySelector('[data-testid=answer]').textContent`);
  assert.equal(parsed, 'waiting', 'a separate cold child starts from the declaration');
  assert.deepEqual(page.errors(), []);
}

async function hrefFragment({page}, kind) {
  const href = () => page.evaluate("matrix.node('link').getAttribute('href')");
  const script = await page.evaluate(`fetch(location.href).then(response=>response.text()).then(html=>
    [...new DOMParser().parseFromString(html,'text/html').scripts].map(script=>script.textContent).join(''))`);
  assert.ok(script.includes('function routeHref('), 'the page activates a dynamic href');
  await click(page, 'update');
  assert.equal(await text(page, 'label'), '#heading', 'the other slot receives its authored fragment');
  const expected = {encoded:'/docs?q=%23heading', raw:'/docs#heading', unrelated:'/docs', local:'/docs'};
  assert.equal(await href(), expected[kind], 'the browser gets the settled href');
  assert.equal(script.includes('function routeHrefBase('), kind === 'raw', 'only raw fragment values select the wrapper');
  assert.deepEqual(page.errors(), []);
}

export function coldEntryTests(test, run, deadline) {
  for (const kind of ['encoded','unrelated','raw','local']) {
    test(`cold entry selects href fragment helpers/${kind}`, () =>
      run(context=>hrefFragment(context, kind), 'release', {
        fixture:'cold-fragment-'+kind, path:kind==='encoded' ? '/?q=%23heading' : '/',
      }), deadline);
  }
  test('cold entry detects an unneeded href wrapper seed', async () => {
    const seed = html => {
      const base = "function routeHref(raw){return raw.startsWith('/')&&!raw.startsWith('//')?routeURL(raw).url:raw;}";
      const parts = html.split(base);
      assert.equal(parts.length, 2, 'the wrapper seed needs one plain href helper');
      return parts.join(base.replace('routeHref(', 'routeHrefBase(') +
        'function routeHref(raw){return routeHrefBase(raw);}');
    };
    await assert.rejects(() => run(context=>hrefFragment(context, 'unrelated'), 'release', {
      fixture:'cold-fragment-unrelated', seed,
    }), error => error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]==='only raw fragment values select the wrapper');
  }, deadline);
  test('cold entry keeps a timer whose gate can become true', () =>
    run(timerHandoff, 'release', {fixture:'split-cold-timer'}), deadline);
  test('cold entry detects an inert timer gate seed', async () => {
    const seed = html => {
      const parts = html.split('const timing=[(s0)?(true):null];');
      assert.equal(parts.length, 2, 'the timer seed needs one gate read');
      return parts.join('const timing=[null];');
    };
    await assert.rejects(() => run(timerHandoff, 'release', {fixture:'split-cold-timer', seed}),
      error => error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]==='a timer enabled after cold entry hands over its write');
  }, deadline);
  for (const fixture of ['split-cold-validation','cold-whole-validation'])
    test(`cold entry checks root validation/${fixture}`, () => run(rootValidation, 'release', {fixture}), deadline);
  test('cold entry detects a skipped root validation seed', async () => {
    const seed = html => {
      const parts = html.split("d0('');prepared=view();");
      assert.equal(parts.length, 2, 'the seed needs one validation call before view preparation');
      return parts.join('prepared=view();');
    };
    await assert.rejects(() => run(rootValidation, 'release', {fixture:'split-cold-validation', seed}),
      error => error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]==='the unread root derive refuses zero');
  }, deadline);
  test('cold entry computes a route before navigation', () =>
    run(computedRoute, 'release', {fixture:'cold-computed-route'}), deadline);
  test('cold entry detects a missing router operation seed', async () => {
    const seed = html => {
      const call = 'routeMove("push", nav, "/detail")';
      const parts = html.split(call);
      assert.equal(parts.length, 2, 'the seed needs one computed route call');
      return parts.join('omitted'+call);
    };
    await assert.rejects(() => run(computedRoute, 'release', {fixture:'cold-computed-route', seed}),
      error => error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]==='the computed route can run before the first navigation' &&
        error.actual.join().includes('omittedrouteMove is not defined'));
  }, deadline);
}
