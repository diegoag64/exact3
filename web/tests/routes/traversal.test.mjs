import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import vm from 'node:vm';
import { afterAll, beforeAll, test } from 'bun:test';
import { RouteNode } from '../routes-hostless.mjs';
import { documentFor } from '../routes-publication.mjs';
import { runner } from '../routed-turn-differential/run.mjs';
import { mounted, scalar } from './forward-fallback.mjs';

let root;
beforeAll(async () => {
  root = await mkdtemp(join(tmpdir(), 'exact-traversal-'));
  await runner(root, Object.entries({scalar,mounted}).map(([id,source]) => ({id,source,entries:['/']})));
}, 180_000);
afterAll(async () => {
  if (root) await rm(root, {recursive:true, force:true});
});

async function carrier(mode, fixture = 'scalar') {
  const site = join(root, 'sites', fixture, mode);
  const table = JSON.parse(await readFile(join(site, 'routes.json'), 'utf8'));
  const location = new URL('https://routes.invalid/');
  const entries = [{url:'/'}];
  const listeners = new Map();
  let index = 0, serial = 0, body, inspectSaved;
  const entry = i => ({
    index:i, key:String(i), id:String(entries[i].id ?? 0), url:new URL(entries[i].url, location).href,
    getState() {
      const state = structuredClone(entries[i].state);
      return inspectSaved?.(i, state) ?? state;
    },
  });
  const emit = (name, event) => {
    for (const listener of listeners.get(name) ?? []) listener(event);
  };
  const current = i => {
    index = i;
    location.href = new URL(entries[i].url, location).href;
  };
  const jump = async i => {
    const from = entry(index);
    current(i);
    await Promise.resolve();
    emit('currententrychange', {navigationType:'traverse', from});
    await Promise.resolve();
  };
  const navigation = {
    get currentEntry() { return entry(index); },
    entries: () => entries.map((_, i) => entry(i)),
    updateCurrentEntry: ({state}) => { entries[index].state = structuredClone(state); },
    addEventListener(name, listener) {
      if (!listeners.has(name)) listeners.set(name, []);
      listeners.get(name).push(listener);
    },
    traverseTo(key) {
      const committed = jump(Number(key));
      return {committed, finished:committed};
    },
  };
  const history = {
    pushState(_, __, url) {
      entries.length = index + 1;
      entries.push({url,id:++serial});
      current(index + 1);
    },
    replaceState(_, __, url) {
      entries[index].url = url;
      entries[index].id = ++serial;
      current(index);
    },
  };
  async function boot(i) {
    current(i);
    listeners.clear();
    const html = await readFile(join(site, documentFor(table, location.pathname).document), 'utf8');
    const script = html.match(/<script>([\s\S]*?)<\/script>/)?.[1];
    assert.ok(script, 'published route script');
    const document = {
      head:{insertAdjacentHTML(){}}, activeElement:null,
      createElement(tag) { return new RouteNode(tag, this); },
    };
    body = document.body = new RouteNode('body', document);
    body.isConnected = true;
    document.currentScript = {parentElement:body};
    const context = vm.createContext({
      document, location, navigation, history, URL, crypto, console, performance, structuredClone, setTimeout,
      requestAnimationFrame(){}, scrollTo(){}, addEventListener(){},
      getComputedStyle:() => ({visibility:'visible'}),
    });
    context.self = context;
    vm.runInContext(script, context);
  }
  await boot(0);
  return {
    jump, boot, entries,
    inspect(fn) { inspectSaved = fn; },
    async click(...ids) {
      for (const id of ids) {
        body.querySelector(`[data-testid=${id}]`).click();
        await Promise.resolve();
      }
    },
    async link(url) {
      let handler;
      emit('navigate', {
        canIntercept:true, hashChange:false, downloadRequest:null, navigationType:'push',
        destination:{url:new URL(url, location).href},
        intercept(options) { handler = options.handler; },
        preventDefault() { assert.fail('the published link must be accepted'); },
      });
      assert.equal(typeof handler, 'function', 'the published router intercepts the link');
      history.pushState(null, '', url);
      await handler();
    },
    check(stack, position, urls, count = 0) {
      const values = fixture === 'scalar'
        ? {count:Number(body.querySelector('[data-testid=count]').textContent)}
        : {mounted:body.querySelectorAll('[data-testid=mounted]').map(node => node.textContent)};
      assert.deepEqual({
        stack:entries[index].state.router.stack.map(row => row[2]), index,
        urls:entries.map(row => row.url), length:entries.length,
        address:location.pathname, values,
      }, {stack, index:position, urls, length:urls.length, address:urls[position],
        values:fixture === 'scalar' ? {count} : {mounted:stack}});
    },
  };
}

for (const mode of ['release', 'development']) {
  test(`a 64-entry jump retains only the root and destination (${mode})`, async () => {
    const page = await carrier(mode);
    await page.click(...Array(64).fill('more'));
    const urls = ['/', ...Array.from({length:64}, (_, i) => '/item/'+i)];
    page.check(urls, 64, urls);
    for (let repeat = 0; repeat < 100; repeat++) {
      await page.jump(0);
      page.check(['/'], 0, urls);
      await page.jump(64);
      page.check(['/', '/item/63'], 64, urls);
    }
  });

  test(`a jump reads no saved ancestors on a top-ID miss (${mode})`, async () => {
    const page = await carrier(mode);
    await page.click(...Array(48).fill('more'));
    const urls = ['/', ...Array.from({length:48}, (_, i) => '/item/'+i)];
    page.check(urls, 48, urls);
    await page.jump(0);
    const stack = page.entries[48].state.router.stack;
    stack.unshift(...Array(8193 - 48).fill([10000, 'item', '/item/old', 'home', ['old']]));
    let reads = 0, top = 0;
    page.inspect((i, state) => {
      if (i !== 48 || state.router.stack.length !== 8194) return state;
      state.router.stack = new Proxy(state.router.stack, {
        get(target, key) {
          if (key === String(target.length - 1)) top++;
          else if (typeof key === 'string' && /^\d+$/.test(key)) reads++;
          return target[key];
        },
      });
      return state;
    });
    await page.jump(48);
    page.check(['/', '/item/47'], 48, urls);
    assert.ok(top > 0, 'the receipt reads the padded destination stamp');
    assert.equal(reads, 0, 'saved ancestors read by the receipt');
  });

  for (const start of [0, 1]) test(`fresh activation uses a live ancestor or a new ID (${mode}, entry ${start})`, async () => {
    const page = await carrier(mode, 'mounted');
    await page.click('a', 'b', 'a', 'c');
    await page.link('/a');
    const urls = ['/', '/a', '/b', '/a', '/c', '/a'];
    page.check(['/', '/a', '/b', '/a'], 5, urls);
    const { stack, next } = page.entries[5].state.router;
    const adopted = page.entries[start].state.router;
    await page.boot(start);
    await page.jump(3);
    page.check(['/', '/a'], 3, urls);
    const id = page.entries[3].state.router.stack.at(-1)[0];
    assert.equal(id, start === 1 ? stack[1][0] : adopted.next);
    if (start === 0) assert.notEqual(id, next, 'awaited: the recreated visit uses the reserved id');
    await page.jump(4);
    await page.jump(5);
    page.check(['/', '/a'], 5, urls);
    await page.click('back');
    page.check(['/'], 0, urls);
  });
}
