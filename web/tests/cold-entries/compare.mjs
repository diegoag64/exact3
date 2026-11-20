import assert from 'node:assert/strict';
import {existsSync, readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {performance} from 'node:perf_hooks';
import {isDeepStrictEqual} from 'node:util';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';
import {siteFor} from '../routes-browser.mjs';
import {documentFor} from '../routes-publication.mjs';

const scripts = {
  press: ['press'],
  'press/reload': ['press', 'reload'],
  'type/reload': ['type', 'reload'],
  'press/link': ['press', 'link'],
  'link/back': ['link', 'back'],
  'link/detail-press/back/forward': ['link', 'detail-press', 'back', 'forward'],
  'scroll/link/back': ['focus-link', 'scroll', 'enter-link', 'back'],
  'arm/wait/link/wait': ['press', 'wait', 'link', 'wait'],
  'arm/link/wait': ['press', 'link', 'wait'],
};
const hasLink = axes => ['both', 'href', 'redirect'].includes(axes.link);
const hasTimer = axes => ['once', 'repeat'].includes(axes.home);
const hasPress = axes => axes.home !== 'quiet' || axes.derive !== 'none' || axes.write === 'home-push' || axes.read === 'action-top';
const applicable = (axes, steps) =>
  (!steps.includes('press') || hasPress(axes)) &&
  (!steps.includes('type') || axes.home === 'input') &&
  (!steps.includes('link') || hasLink(axes)) &&
  (steps.includes('scroll') === Boolean(axes.scroll)) &&
  (!steps.includes('wait') || hasTimer(axes));

function label(axes) {
  return ['home', 'read', 'write', 'link', 'derive', 'request', 'shallow', 'scroll'].filter(axis => axis in axes)
    .map(axis => axes[axis] === true ? axis : axes[axis]).join(' / ');
}

function serve(site, mutate = (_, bytes) => bytes) {
  const table = JSON.parse(readFileSync(join(site, 'routes.json')));
  return (req, res) => {
    const url = new URL(req.url, 'http://localhost');
    if (url.pathname.startsWith('/regions/') || url.pathname.startsWith('/assets/')) {
      const file = join(site, url.pathname);
      res.statusCode = existsSync(file) ? 200 : 404;
      res.end(res.statusCode === 200 ? mutate(url.pathname, readFileSync(file)) : 'Missing region');
      return;
    }
    const row = documentFor(table, req.url);
    res.writeHead(row.status ?? 200, row.redirect ? {'Location':row.redirect} : {'Content-Type':'text/html; charset=utf-8'});
    res.end(row.redirect ? undefined : mutate(url.pathname, readFileSync(join(site, row.document))));
  };
}

async function checkpoint(page, errors) {
  const state = await page.evaluate(async () => {
    const transition = navigation.transition;
    if (transition) await transition.finished.catch(() => {});
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const focus = document.activeElement;
    return {
      text: document.body.innerText,
      inputs: [...document.querySelectorAll('input:not([type=hidden]),textarea')]
        .filter(node => !node.closest('[inert]') && node.getClientRects().length)
        .map(node => [node.getAttribute('data-testid'), node.value]),
      address: location.pathname + location.search + location.hash,
      focus: focus?.getAttribute('data-testid') || focus?.id || focus?.localName || null,
      scroll: [scrollX, scrollY],
      entry: navigation.currentEntry?.getState() ?? null,
    };
  });
  return {...state, errors: [...errors]};
}

async function drive(browser, origin, address, steps) {
  const context = await browser.newContext();
  const page = await context.newPage();
  const errors = [];
  const scopes = new Map();
  const frame = async () => {
    const value = await checkpoint(page, errors);
    if (typeof value.entry?.scope === 'string') {
      const scope = value.entry.scope;
      if (!scopes.has(scope)) scopes.set(scope, scopes.size);
      value.entry.scope = scopes.get(scope);
    }
    return value;
  };
  page.on('pageerror', error => errors.push(['uncaught', error.message]));
  page.on('console', line => { if (line.type() === 'error') errors.push(['console', line.text()]); });
  try {
    await page.goto(origin + address, {waitUntil:'load'});
    const frames = [await frame()];
    for (const step of steps) {
      if (step === 'reload') await page.reload({waitUntil:'load'});
      else if (step === 'back') await page.goBack({waitUntil:'load'});
      else if (step === 'forward') await page.goForward({waitUntil:'load'});
      else if (step === 'wait') await page.waitForTimeout(680);
      else if (step === 'focus-link') await page.getByTestId('link').focus();
      else if (step === 'scroll') {
        await page.mouse.move(400, 400);
        await page.mouse.wheel(0, 700);
        await page.waitForFunction(() => scrollY === 700);
      }
      else if (step === 'enter-link') await page.keyboard.press('Enter');
      else {
        const [action, id] = step.split(':');
        const target = page.getByTestId(id ?? (action === 'type' ? 'draft' : action)).filter({visible:true});
        if (await target.count()) {
          await target.click({timeout:1500});
          if (action === 'type') {
            await page.keyboard.press('Home');
            await page.keyboard.press('Shift+End');
            await page.keyboard.type('edited');
          }
        }
      }
      frames.push(await frame());
    }
    return frames;
  } finally {
    await context.close();
  }
}

function differences(cold, full) {
  return Object.keys(full).filter(field => !isDeepStrictEqual(cold[field], full[field]))
    .map(field => ({field, cold:cold[field], full:full[field]}));
}

async function compare(browser, cold, full, address, walks, mutate) {
  if (!cold.ok || !full.ok) return cold.ok === full.ok ? [] : [
    {walk:'publish', step:'publish', fields:[{field:'publication', cold:cold.ok || cold.errors, full:full.ok || full.errors}]},
  ];
  return siteFor(serve(cold.site, mutate), coldOrigin => siteFor(serve(full.site), async fullOrigin => {
    const rows = [];
    for (const [walk, steps] of walks) {
      const outcomes = await Promise.allSettled([drive(browser, coldOrigin, address, steps), drive(browser, fullOrigin, address, steps)]);
      if (outcomes.some(result => result.status === 'rejected')) {
        const values = outcomes.map(result => result.reason?.message ?? null);
        rows.push({walk,step:'driver',fields:[{field:'driver',cold:values[0],full:values[1]}]});
        continue;
      }
      const [left, right] = outcomes.map(result => result.value);
      if (steps.includes('scroll')) {
        assert.deepEqual(right.slice(2).map(frame => frame.address), ['/', '/detail', '/']);
        assert.deepEqual(right[2].scroll, [0, 700]);
      }
      for (const [i, frame] of right.entries()) {
        const fields = differences(left[i], frame);
        const visible = fields.filter(({field}) => field !== 'entry');
        const entry = fields.find(({field}) => field === 'entry');
        if (visible.length || entry) rows.push({walk, step:steps[i-1] ?? 'open', fields:visible, entry});
      }
    }
    return rows;
  }));
}

const started = performance.now();
const {cases, accepted, stock, seed, deferred, shallow, subset} = JSON.parse(readFileSync(process.argv[2]));
const observed = [];
const covered = new Set();
const group = (axes, mode, walk) => JSON.stringify([label(axes), mode, walk]);
let walks = 0, checkpoints = 0;
const browser = await suiteBrowser();
try {
  const control = cases[0].publications[0].full;
  assert.ok(seed.ok && control.ok, 'Both legs of the press seed publish');
  const rejected = await compare(browser, seed, control, '/', [['press', ['press']]]);
  const changed = rejected.filter(row => row.fields.length);
  assert.equal(changed.length, 1, 'The wrong count diverges at one checkpoint');
  assert.equal(changed[0].step, 'press');
  assert.deepEqual(changed[0].fields.find(field => field.field === 'text'), {
    field:'text', cold:'Home\n3\nPress\nDetail link', full:'Home\n2\nPress\nDetail link',
  });
  console.log('Press seed refused at the trusted press: 3 instead of 2.');
  assert.ok(deferred.ok, 'The deferred entry seed publishes');
  const lostEdit = await compare(browser, deferred, cases[shallow].publications[0].full, '/',
    [['press/reload', ['press', 'reload']]]);
  assert.deepEqual(lostEdit.find(row => row.step === 'reload')?.fields.find(field => field.field === 'text'), {
    field:'text', cold:'Home\n1\nPress\nDetail link', full:'Home\n2\nPress\nDetail link',
  });
  console.log('Deferred entry seed refused at reload: the accepted count falls from 2 to 1.');
  const shallowPair = cases[shallow].publications[0];
  if (!process.env.EXACT_COLD_ENTRY_OBSERVE) {
    const focusWalk = [['link/back', scripts['link/back']]];
    const continuation = shallowPair.cold.regions.continuation;
    const parts = readFileSync(join(shallowPair.cold.site, continuation), 'utf8')
      .split('published=nav;routeCapture();');
    assert.equal(parts.length, 2, 'One continuation captures the departing entry');
    const losingFocus = (path, bytes) => path === continuation ? parts.join('published=nav;') : bytes;
    const focus = await compare(browser, shallowPair.cold, shallowPair.full, '/', focusWalk, losingFocus);
    assert.deepEqual(focus.find(row => row.step === 'back')?.fields, [
      {field:'focus', cold:'body', full:'link'},
    ]);
    console.log('Continuation seed refused after Back: focus falls to the body instead of the link.');
    if (!subset) {
      const document = cases.find(({axes}) => axes.scroll).publications[0].full;
      const parts = readFileSync(join(document.site, 'index.html'), 'utf8').split('</body>');
      assert.equal(parts.length, 2, 'One document receives the scroll seed');
      const script = '<script>navigation.addEventListener("currententrychange",event=>{if(event.navigationType==="traverse")requestAnimationFrame(()=>scrollTo(0,0))})</script>';
      const resetScroll = (path, bytes) => path === '/' ? parts.join(script + '</body>') : bytes;
      const frames = await compare(browser, document, document, '/', [['scroll/link/back', scripts['scroll/link/back']]], resetScroll);
      assert.deepEqual(frames.find(row => row.step === 'back')?.fields, [
        {field:'scroll', cold:[0, 0], full:[0, 700]},
      ]);
      console.log('Scroll seed refused after Back: the viewport returns to 0 instead of 700.');
    }
  }
  // Run a bounded number of cases together, with a fresh page for every walk.
  for (let i = 0; i < cases.length; i += 4) {
    const rows = await Promise.all(cases.slice(i, i+4).map(async ({axes, findings, publications}) => {
      const inputs = Object.entries(scripts).filter(([walk, steps]) => applicable(axes, steps) &&
        (!subset || ['press/reload', 'link/back', 'scroll/link/back'].includes(walk)));
      if (!inputs.length) inputs.push(['open', []]);
      const rows = [];
      for (const {mode, cold, full} of publications) {
        covered.add(group(axes, mode, 'publish'));
        for (const [walk] of inputs) covered.add(group(axes, mode, walk));
        if (cold.ok && full.ok) {
          walks += inputs.length;
          checkpoints += inputs.reduce((sum, [, steps]) => sum + steps.length + 1, 0);
        }
        try {
          const address = axes.read === 'search' ? '/?q=chosen' : axes.read === 'fragment' ? '/#chosen' : '/';
          const differences = await compare(browser, cold, full, address, inputs);
          if (differences.length) rows.push({axes, findings, mode, differences});
        } catch (error) {
          rows.push({axes, findings, mode, differences:[{walk:'driver',step:'driver',fields:[{field:'driver',cold:error.message}]}]});
        }
      }
      return rows;
    }));
    observed.push(...rows.flat());
  }
  for (const mode of subset ? [] : ['release', 'development']) for (const [address, walk, steps] of [
    ['/', 'link/back', ['shop-link', 'back']],
    ['/docs', 'link/back', ['nav-products', 'back']],
    ['/counter', 'press/link/back', ['counter-increment', 'nav-form', 'back']],
    ['/counter', 'press/reload', ['counter-increment', 'reload']],
    ['/form', 'type/link/back', ['type:reply-address', 'nav-counter', 'back']],
    ['/form', 'type/reload', ['type:reply-address', 'reload']],
    ['/live', 'press/link/back', ['live-mark', 'nav-counter', 'back']],
    ['/products', 'link/back', ['filter-storage', 'back']],
    ['/products?category=outside', 'link/back', ['filter-light', 'back']],
    ['/products/fold-box', 'press/link/back', ['cart-add', 'product-return', 'back']],
  ]) {
    const fixture = choice => stock.find(row => row.key === `web-fixture-${mode}-${choice}`).result;
    const axes = {home:'web-fixture',read:address};
    covered.add(group(axes, mode, walk));
    const differences = await compare(browser, fixture(true), fixture(false), address, [[walk, steps]]);
    walks++;
    checkpoints += steps.length + 1;
    if (differences.length) observed.push({axes, mode, findings:[], differences});
  }
} finally {
  await browser.close();
  await browser.browser.close();
}

if (!subset && process.env.EXACT_COLD_ENTRY_DIFFERENCES) {
  writeFileSync(process.env.EXACT_COLD_ENTRY_DIFFERENCES, JSON.stringify(observed, null, 2));
}
console.log('| Home / router read / router write / link / derive / request | Mode | Findings | Visible differences (walk: step.fields) | Entry differences (informational) |');
console.log('| --- | --- | --- | --- | --- |');
for (const {axes, mode, findings, differences} of observed) {
  const cells = differences.filter(row => row.fields.length).map(({walk, step, fields}) => `${walk}: ${step}.${fields.map(value => value.field).join('+')}`);
  const key = label(axes);
  const entries = differences.filter(row => row.entry).length;
  console.log(`| ${key} | ${mode} | ${findings.join(', ')} | ${cells.join('; ')} | ${entries} |`);
}
const visible = observed.filter(({differences}) => differences.some(row => row.fields.length));
console.log(`${cases.length} apps, ${accepted.join('/')} full publications accepted (release/development), ${walks} paired walks, ${checkpoints} paired checkpoints, ${visible.length} visibly differing cases/modes, ${Math.round(performance.now() - started)} ms in Chromium`);
const refused = cases.flatMap(({axes, publications}) => publications.filter(({full}) => !full.ok)
  .map(({mode, full}) => ({axes, mode, errors:full.errors})));
assert.deepEqual(accepted, [cases.length, cases.length], `The full session must accept every generated app\n${JSON.stringify(refused, null, 2)}`);
assert.equal(stock.filter(row => row.result.ok).length, subset ? 0 : 16, 'Both modes of each stock app publish');
if (!process.env.EXACT_COLD_ENTRY_OBSERVE) {
  const awaited = JSON.parse(readFileSync(new URL('./awaited.json', import.meta.url)));
  const keys = rows => rows.map(row => JSON.stringify(row)).sort();
  const expected = subset ? awaited.filter(([app, mode, walk]) => covered.has(JSON.stringify([app, mode, walk]))) : awaited;
  const actual = visible.flatMap(({axes, mode, differences}) =>
    differences.flatMap(({walk, step, fields}) => fields.map(({field}) => [label(axes), mode, walk, step, field])));
  assert.deepEqual(keys(actual), keys(expected), 'Update the ledger only after reading the visible result');
}
