import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';

const root = resolve(import.meta.dir, '../..');
const modes = ['development', 'release'];
const sites = new Map();
const readCorpus = name => readFileSync(resolve(root, 'semantics/corpus', name + '.contract'), 'utf8');
const fixtureNames = ['rows', 'answers', 'deferred', 'signed-zero', 'key-clock', 'keys-first', 'press-child', 'conditional'];
let browser, dir;
const rows = 'routes nav\n  home "/" render=build activate=interaction\n\n'
  + readFileSync(resolve(root, 'semantics/corpus/edge/row-refusal-keeps-siblings.contract'), 'utf8');

const answers = origin => `
routes nav
  home "/"

source readEntry(id: number) as shape Entry
  url "${origin}/entry?id={id}"

source readNumber(n: number) as shape number
  url "${origin}/number?n={n}"

component App
  mutation entry as shape Entry
  mutation fragmentEntry as shape Entry
  mutation sharedEntry as shape Entry
  mutation number as shape number
  derive query = match entry { case some(e) => searchParam(e, "q"), case none => "initial" }
  derive fragmentText = match fragmentEntry { case some(e) => fragment(e), case none => "initial" }
  derive sharedText = match sharedEntry { case some(e) => e.fragment + (sharedFiles(e, "q").files.length == 0 ? "" : " files"), case none => "initial" }
  derive failedFragment = match failure(fragmentEntry) { case some(f) => f.message, case none => "" }
  derive failedShared = match failure(sharedEntry) { case some(f) => f.message, case none => "" }
  derive failedEntry = match failure(entry) { case some(f) => f.message, case none => "" }
  derive numberText = match number { case some(n) => \`\${n}\`, case none => "" }
  derive pendingNumber = pending(number) ? "pending" : "settled"
  derive failedNumber = match failure(number) { case some(f) => f.message, case none => "" }
  derive rows = match number { case some(n) => [n], case none => [] }
  action entryAt(id: number)
    send entry = readEntry(id)
  action readFragment(id: number)
    send fragmentEntry = readEntry(id)
  action readShared(id: number)
    send sharedEntry = readEntry(id)
  action numberAt(n: number)
    send number = readNumber(n)
  view
    column
      button "Minimum" press=entryAt(0) testId="min"
      button "Maximum" press=entryAt(9007199254740991) testId="max"
      button "Negative" press=entryAt(-1) testId="negative"
      button "Fractional" press=entryAt(1.5) testId="fractional"
      button "Too large" press=entryAt(9007199254740992) testId="large"
      button "Plain" testId="plain"
      button "Valid number" press=numberAt(1) testId="valid"
      button "Invalid key" press=numberAt(2) testId="invalid"
      button "Read fragment" press=readFragment(0) testId="valid-fragment"
      button "Forged fragment" press=readFragment(-1) testId="forged-fragment"
      button "Read shared files" press=readShared(0) testId="valid-shared"
      button "Forged shared files" press=readShared(-1) testId="forged-shared"
      text query testId="query"
      text fragmentText testId="fragment"
      text sharedText testId="shared"
      text failedFragment testId="fragment-error"
      text failedShared testId="shared-error"
      text failedEntry testId="entry-error"
      text failedNumber testId="number-error"
      text numberText testId="number"
      text pendingNumber testId="number-pending"
      for n in rows key=(1 / (n - 2))
        text \`\${n}\` testId="row"
`;

const deferred = origin => `
routes nav
  home "/"

source readRows() as shape number[]
  url "${origin}/deferred-rows"

source readDivisor() as shape number
  url "${origin}/deferred-divisor"

component App
  mutation incoming as shape number[]
  mutation divisor as shape number
  derive rows = match divisor { case some(d) => [1], case none => match incoming { case some(xs) => xs, case none => [0] } }
  derive d = match divisor { case some(n) => n, case none => 1 }
  derive problem = match failure(divisor) { case some(f) => f.message, case none => "" }
  action ask
    send incoming = readRows()
    send divisor = readDivisor()
  view
    column
      button "Ask" press=ask testId="ask"
      text problem testId="problem"
      text \`\${d}\` testId="divisor"
      for n in rows key=n
        Label(n=n, d=d)

component Label
  props
    n: number
    d: number
  state value = 1 / d
  view
    text \`\${n}:\${value}\` testId=\`row-\${n}\` sharedElement=\`row-\${n}\` -exact-layout-transition="20ms linear"
`;

const fixture = (name, origin) => ({
  rows: () => rows,
  answers: () => answers(origin),
  deferred: () => deferred(origin),
  'signed-zero': () => readCorpus('edge/row-key-signed-zero'),
  'key-clock': () => readCorpus('edge/row-key-clock'),
  'keys-first': () => readCorpus('edge/row-keys-before-init'),
  'press-child': () => readCorpus('views/press-on-child'),
  conditional: () => readFileSync(resolve(import.meta.dir, 'testdata/row-in-conditional.contract'), 'utf8'),
})[name]();

function serve(out, replies) {
  return Bun.serve({
    hostname: '127.0.0.1', port: 0,
    async fetch(request) {
      const { pathname: path, searchParams } = new URL(request.url);
      if (path === '/count') return new Response('<div id="exact-root"></div>', { headers: { 'content-type': 'text/html' } });
      if (path === '/entry') {
        const id = Number(searchParams.get('id'));
        return Response.json({ id, name: 'home', url: `/?q=${id}`, tab: 'home', params: {}, fragment: id < 0 ? 'forged' : 'visible' });
      }
      if (path === '/number') return Response.json(Number(searchParams.get('n')));
      if (path.startsWith('/deferred-')) {
        const request = replies[path];
        request.arrived.resolve();
        return Response.json(await request.value.promise);
      }
      const file = Bun.file(resolve(out, path.slice(1) + (path.endsWith('/') ? 'index.html' : '')));
      return await file.exists() ? new Response(file) : new Response('Missing', { status: 404 });
    }
  });
}

beforeAll(async () => {
  mkdirSync(resolve(root, 'target'), { recursive: true });
  dir = mkdtempSync(resolve(root, 'target/row-admission-'));
  for (const name of fixtureNames) {
    for (const mode of modes) {
      const key = `${name}-${mode}`;
      const app = resolve(dir, key);
      const out = resolve(app, 'out');
      mkdirSync(app);
      const replies = Object.fromEntries(['/deferred-rows', '/deferred-divisor'].map(path =>
        [path, { arrived: Promise.withResolvers(), value: Promise.withResolvers() }]));
      const server = serve(out, replies);
      sites.set(key, Object.assign(server, { replies }));
      writeFileSync(resolve(app, 'app.json'), JSON.stringify({ name: 'Row admission', app: { id: 'test.row-admission', name: 'Row admission' } }));
      writeFileSync(resolve(app, 'app.contract'), fixture(name, server.url.origin));
      const child = Bun.spawn([process.execPath, 'host/web-js/build.mjs', app, '--out', out, '--render', 'js',
        ...(mode === 'release' ? ['--production'] : [])], { cwd: root, stdout: 'pipe', stderr: 'pipe' });
      const [code, stdout, stderr] = await Promise.all([child.exited, child.stdout.text(), child.stderr.text()]);
      expect(code, stdout + stderr).toBe(0);
    }
  }
  browser = await suiteBrowser();
}, 120_000);

afterAll(async () => {
  await browser?.close();
  for (const server of sites.values()) server.stop(true);
  if (dir) rmSync(dir, { recursive: true, force: true });
});

test.each(modes)('%s: a refused row update keeps the cold DOM and the next input can publish', async mode => {
  const cold = await browser.newPage({ javaScriptEnabled: false });
  const live = await browser.newPage();
  const read = async page => {
    const text = await page.getByTestId('message').textContent();
    const ids = await page.locator('[data-testid]').evaluateAll(nodes => nodes.map(n => n.dataset.testid));
    return [text, ids];
  };
  try {
    const url = sites.get(`rows-${mode}`).url.href;
    await cold.goto(url);
    await live.goto(url);
    expect(await cold.getByTestId('message').count()).toBe(1);
    const initial = await read(cold);
    expect(initial[0]).toBe('kept');
    expect(initial[1]).toContain('first-1');
    expect(initial[1]).not.toContain('counter-0');
    expect(await read(live)).toEqual(initial);
    await live.getByTestId('refuse').click();
    await live.waitForSelector('#exact-root[data-boot-ms]', { timeout: 10_000 });
    for (const bad of ['refuse', 'add-two']) {
      await live.getByTestId(bad).click();
      expect(await read(live)).toEqual(initial);
    }
    await live.getByTestId('retry').click();
    await live.getByTestId('add-one').click();
    expect(await live.getByTestId('message').textContent()).toBe('accepted');
    expect(await live.getByTestId('first-3').textContent()).toBe('3');
    expect(await live.getByTestId('first-1').count()).toBe(0);
    expect(await live.getByTestId('counter-0').textContent()).toBe('1');
    expect(await live.getByTestId('counter-1').count()).toBe(0);
    await live.getByTestId('retire').click();
    expect(await live.getByTestId('retiring-2').count()).toBe(0);
    expect(await live.getByTestId('first-2').textContent()).toBe('2');
  } finally {
    await cold.close();
    await live.close();
  }
}, 30_000);

test.each(modes)('%s: a refused real answer spends the reply and retains the last value', async mode => {
  const page = await browser.newPage();
  try {
    await page.goto(sites.get(`answers-${mode}`).url.href);
    const click = id => page.getByTestId(id).click();
    const text = id => page.getByTestId(id).textContent();
    const wait = (id, value, contains = false) => page.waitForFunction(([id, value, contains]) => {
      const text = document.querySelector(`[data-testid="${id}"]`)?.textContent;
      return contains ? text?.includes(value) : text === value;
    }, [id, value, contains], { timeout: 10_000 });
    await click('max');
    await wait('query', '9007199254740991');
    await click('plain');
    expect(await text('query')).toBe('9007199254740991');
    for (const bad of ['negative', 'fractional', 'large']) {
      await click(bad);
      await wait('entry-error', 'not an entry', true);
      expect(await text('query')).toBe('9007199254740991');
      await click('min');
      await wait('query', '0');
      expect(await text('query')).toBe('0');
      await click('max');
      await wait('query', '9007199254740991');
    }
    for (const reader of ['fragment', 'shared']) {
      await click(`valid-${reader}`);
      await wait(reader, 'visible');
      await click(`forged-${reader}`);
      await wait(`${reader}-error`, 'not an entry', true);
      expect(await text(reader)).toBe('visible');
    }
    await click('valid');
    await wait('row', '1');
    await click('invalid');
    await wait('number-error', 'row key', true);
    expect(await text('number-pending')).toBe('settled');
    expect(await text('number')).toBe('1');
    expect(await text('row')).toBe('1');
    await click('min');
    await wait('query', '0');
    expect(await text('query')).toBe('0');
  } finally {
    await page.close();
  }
}, 40_000);

test.each([[8, false], [64, false], [8, true], [64, true]])(
  'the executor checks only the new pure key with %i retained rows (owned state: %p)', async (size, owned) => {
  for (const seed of [false, true]) {
    const page = await browser.newPage();
    try {
      await page.goto(new URL('count', sites.get('rows-development').url).href);
      const result = await page.evaluate(async ({ size, owned, seed }) => {
        const { checkedEach, mount, sig, act, W, h, rowSignal } = await import('/.gen/rt.js');
        const items = sig(Array.from({ length: size }, (_, i) => i));
        let keys = 0, initializers = 0;
        const key = item => {
          keys++;
          return item() < 0 ? Infinity : item();
        };
        mount(parent => checkedEach(parent, items, item => {
          if (seed) key(item);
          return key(item);
        }, (p, item, _index, _id, value) => h(p, 'div', 0, null, String((value ?? item)())), true, undefined, owned ? item => {
          initializers++;
          return rowSignal(item(), 'n');
        } : undefined));
        const add = act(n => W(items, [...items(), n]));
        const read = () => [keys, initializers, document.querySelectorAll('#exact-root > div').length];
        keys = initializers = 0;
        const start = performance.now();
        add(size);
        const accepted = read();
        keys = initializers = 0;
        add(-1);
        return { accepted, refused: read(), ms: performance.now() - start };
      }, { size, owned, seed });
      const violations = [result.accepted[0] > 1, result.refused[0] > 1];
      expect(violations).toEqual([seed, seed]);
      expect(result.accepted.slice(1)).toEqual([Number(owned), size + 1]);
      expect(result.refused.slice(1)).toEqual([0, size + 1]);
      console.info('ROW_ADMISSION_WORK', size, owned, seed, result.accepted, result.refused, result.ms.toFixed(2));
    } finally {
      await page.close();
    }
  }
}, 30_000);

test.each(modes)('%s: a second reply retains the row accepted before its DOM update', async mode => {
  const page = await browser.newPage();
  const server = sites.get(`deferred-${mode}`);
  const rowsReply = server.replies['/deferred-rows'];
  const divisorReply = server.replies['/deferred-divisor'];
  try {
    await page.goto(server.url.href);
    await page.waitForFunction(() => !!globalThis.exact?.afterCommit);
    await page.evaluate(() => {
      const gate = Promise.withResolvers();
      const start = document.startViewTransition.bind(document);
      window.finishTransition = () => {
        gate.resolve();
        return window.heldTransition.updateCallbackDone;
      };
      document.startViewTransition = update => {
        const transition = start(async () => { await gate.promise; return update(); });
        transition.ready.catch(() => {});
        window.heldTransition ??= transition;
        return transition;
      };
      const text = Response.prototype.text;
      Response.prototype.text = async function () {
        const result = await text.call(this);
        if (new URL(this.url).pathname === '/deferred-divisor')
          setTimeout(() => { window.divisorDelivered = true; }, 0);
        return result;
      };
    });
    await page.getByTestId('ask').click();
    await Promise.all([rowsReply.arrived.promise, divisorReply.arrived.promise]);
    rowsReply.value.resolve([0, 1]);
    await page.waitForFunction(() => !!window.heldTransition, undefined, { polling: 10 });
    expect(await page.getByTestId('row-0').textContent()).toBe('0:1');
    expect(await page.getByTestId('row-1').count()).toBe(0);

    divisorReply.value.resolve(0);
    await page.waitForFunction(() => window.divisorDelivered, undefined, { polling: 10 });
    await page.evaluate(() => window.finishTransition());
    expect(await page.getByTestId('problem').textContent()).toBe('');
    expect(await page.getByTestId('divisor').textContent()).toBe('0');
    expect(await page.getByTestId('row-0').count()).toBe(0);
    expect(await page.getByTestId('row-1').textContent()).toBe('1:1');
  } finally {
    rowsReply.value.resolve([0, 1]);
    divisorReply.value.resolve(0);
    await page.close();
  }
}, 30_000);

test.each(modes)('%s: signed zero and a changed clock refuse the key, and keys precede initialization', async mode => {
  for (const name of ['signed-zero', 'key-clock', 'keys-first']) {
    const page = await browser.newPage();
    const clock = name === 'key-clock';
    try {
      if (clock) await page.addInitScript(() => {
        window.elapsed = 0;
        performance.now = () => 100 + window.elapsed;
      });
      await page.goto(sites.get(`${name}-${mode}`).url.href);
      const by = id => page.getByTestId(id);
      await page.waitForSelector('#exact-root[data-boot-ms]');
      if (clock) await page.evaluate(() => { window.elapsed = 1; });
      await by(clock ? 'bump' : 'more').click();
      expect(await by(clock ? 'hits' : 'count').textContent()).toBe(
        name === 'signed-zero' ? '1' : '0');
      if (name === 'signed-zero') {
        expect(await by('row-0').count()).toBe(1);
        expect(await by('row-2').count()).toBe(0);
      } else if (clock) {
        expect(await by('row').count()).toBe(1);
        await page.evaluate(() => { window.elapsed = 2; });
        await by('bump').click();
        expect(await by('hits').textContent()).toBe('1');
      } else {
        expect(await by('row').count()).toBe(0);
        await by('recover').click();
        expect(await by('count').textContent()).toBe('3');
      }
    } finally {
      await page.close();
    }
  }
}, 30_000);

test.each(modes)('%s: a real click on the label reaches the ancestor press handler', async mode => {
  const page = await browser.newPage();
  try {
    await page.goto(sites.get(`press-child-${mode}`).url.href);
    await page.getByTestId('label').click();
    expect(await page.getByTestId('hits').textContent()).toBe('1');
  } finally {
    await page.close();
  }
});

test.skip('an active conditional list awaits key validation before publishing any sibling', async () => {
  const page = await browser.newPage();
  try {
    await page.goto(sites.get('conditional-release').url.href);
    await page.getByTestId('more').click();
    expect(await page.getByTestId('count').textContent()).toBe('1');
    expect(await page.getByTestId('row-1').textContent()).toBe('1');
    expect(await page.getByTestId('row-0').count()).toBe(0);
    await page.getByTestId('recover').click();
    expect(await page.getByTestId('hits').textContent()).toBe('1');
  } finally {
    await page.close();
  }
});

test('a refused reply clears pending and a repeated delivery on its ticket changes nothing', async () => {
  for (const seed of [false, true]) {
    const page = await browser.newPage();
    try {
      await page.goto(new URL('count', sites.get('rows-development').url).href);
      const actual = await page.evaluate(async seed => {
        const rt = await import('/.gen/rt.js');
        const { mut, M } = await import('/.gen/resources.js');
        const number = rt.sig(null);
        const mutation = mut('number', number, [], 'n');
        let deliver;
        rt.data.answer = () => ({ promise: { then: resolve => { deliver = resolve; } } });
        rt.mount(root => rt.checkedEach(root, () => number() == null ? [] : [number()],
          n => 1 / (n() - 2), (p, n) => rt.h(p, 'div', 0, null, String(n())), true));
        const ask = () => rt.commit(() => M(mutation, 'number', []));
        ask();
        deliver(1);
        ask();
        const pendingBefore = mutation.p();
        const ticket = mutation.ticket;
        deliver(2);
        if (seed) {
          mutation.ticket = ticket;
          rt.write(mutation.pend.n, true);
        }
        const pendingAfter = mutation.p();
        const failure = mutation.e()?.[1];
        deliver(3);
        return { pendingBefore, pendingAfter, failure, value: number(),
          row: document.querySelector('#exact-root > div')?.textContent };
      }, seed);
      expect(actual.pendingBefore).toBe(true);
      expect(actual.failure).toContain('row key');
      expect([actual.pendingAfter, actual.value, actual.row]).toEqual(seed ? [true, 3, '3'] : [false, 1, '1']);
    } finally {
      await page.close();
    }
  }
});

test('a row removed during adoption keeps its original slots until the adoption ends', async () => {
  const page = await browser.newPage();
  try {
    await page.goto(new URL('count', sites.get('rows-development').url).href);
    const actual = await page.evaluate(async () => {
      const rt = await import('/.gen/rt.js');
      const root = document.getElementById('exact-root');
      root.innerHTML = '<div>1</div><div>2</div>';
      const first = root.firstChild, second = root.lastChild;
      const items = rt.sig([1, 2]), built = [];
      rt.checkpoint().kept = new Map();
      const now = performance.now.bind(performance);
      let elapsed = now();
      performance.now = () => elapsed += 100;
      try {
        rt.mount(p => rt.checkedEach(p, items, n => n(), (p, n, _index, _id, value) => {
          built.push(n());
          rt.h(p, 'div', 0, null, String(value()));
        }, true, undefined, n => rt.rowSignal(n(), 'n')));
      } finally {
        performance.now = now;
      }
      const atMount = built.slice();
      const accepted = rt.commit(() => rt.W(items, [1]));
      return { atMount, built, accepted, firstKept: root.firstElementChild === first,
        secondRemoved: !second.isConnected, text: root.textContent };
    });
    expect(actual).toEqual({ atMount: [1], built: [1, 2], accepted: true,
      firstKept: true, secondRemoved: true, text: '1' });
  } finally {
    await page.close();
  }
});

test.each([8, 64])('two deferred accepts publish one owned row after %i retained rows', async size => {
  for (const seed of [false, true]) {
    const page = await browser.newPage();
    try {
      await page.goto(new URL('count', sites.get('deferred-development').url).href);
      const actual = await page.evaluate(async ({ size, seed }) => {
        const rt = await import('/.gen/rt.js');
        const items = rt.sig(Array.from({ length: size }, (_, i) => i));
        const divisor = rt.sig(1);
        let keys = 0, initialized = 0, accepted = 0, visited = 0;
        rt.mount(parent => {
          rt.checkedEach(parent, items, n => {
            keys++;
            return n();
          }, (p, n, _index, _id, value) => {
            const row = rt.h(p, 'div', 0, null, `${n()}:${value()}`);
            row.dataset.sharedElement = `row-${n()}`;
            row.style.setProperty('--exact-layout-transition', '20ms linear');
            rt.pr(row);
          }, true, undefined, () => {
            initialized++;
            return rt.rowSignal(1 / divisor(), 'n');
          });
          for (let i = 0; i < size; i++) rt.effect(() => items());
        });
        await rt.pieces();
        const queue = rt.Queue, push = queue.push;
        queue.push = function (...nodes) {
          for (const node of nodes) {
            const accept = node.$acceptRows;
            Object.defineProperty(node, '$acceptRows', {
              get() {
                visited++;
                return accept && (() => {
                  accepted++;
                  accept();
                  if (seed) { accepted++; accept(); }
                });
              },
            });
          }
          return push.apply(this, nodes);
        };
        const gate = Promise.withResolvers(), start = document.startViewTransition.bind(document);
        let transition;
        document.startViewTransition = update => {
          transition = start(async () => { await gate.promise; return update(); });
          transition.ready.catch(() => {});
          return transition;
        };
        const read = () => [...document.querySelectorAll('#exact-root > div')].map(node => node.textContent);
        keys = initialized = 0;
        const begin = performance.now();
        const first = rt.commit(() => rt.W(items, [...items(), size]));
        const hidden = read().length;
        const second = rt.commit(() => { rt.W(items, [size]); rt.W(divisor, 0); });
        const work = [keys, initialized, accepted, visited];
        gate.resolve();
        await transition?.updateCallbackDone;
        return { first, second, hidden, work, final: read(), ms: performance.now() - begin };
      }, { size, seed });
      expect([actual.first, actual.second, actual.hidden, actual.final]).toEqual([true, true, size, [`${size}:1`]]);
      expect(actual.work.slice(0, 2)).toEqual([2, 1]);
      expect(actual.work[2] > 2).toBe(seed);
      expect(actual.work[2]).toBe(seed ? 4 : 2);
      expect(actual.work[3]).toBe(2 * (size + 1));
      console.info('DEFERRED_ROW_WORK', size, seed, actual.work, actual.ms.toFixed(2));
    } finally {
      await page.close();
    }
  }
}, 30000);
