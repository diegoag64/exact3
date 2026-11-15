import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';

const root = resolve(import.meta.dir, '../..');
let server, chrome, cdp, site, profile;

async function lineMatch(stream, pattern) {
  const reader = stream.getReader();
  let text = '', timer;
  const reading = (async () => {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) throw new Error(`Process stopped before readiness: ${text}`);
      text += new TextDecoder().decode(value);
      const found = pattern.exec(text);
      if (found) {
        // Continue draining owned output so a child never waits for a full pipe.
        (async () => { while (!(await reader.read()).done) {} })().catch(() => {});
        return found[1];
      }
    }
  })();
  try { return await Promise.race([reading, new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(`Readiness deadline: ${text}`)), 20000);
  })]); } finally { clearTimeout(timer); }
}

class DevTools {
  constructor(socket) {
    this.socket = socket;
    this.serial = 0;
    this.pending = new Map();
    this.listeners = new Set();
    socket.onmessage = ({ data }) => {
      const message = JSON.parse(data);
      if (message.id) {
        const pending = this.pending.get(message.id);
        if (!pending) return;
        this.pending.delete(message.id);
        clearTimeout(pending.timer);
        message.error ? pending.reject(new Error(JSON.stringify(message.error))) : pending.resolve(message.result);
      } else for (const listener of this.listeners) listener(message);
    };
    socket.onclose = () => {
      for (const pending of this.pending.values()) {
        clearTimeout(pending.timer);
        pending.reject(new Error('The owned Chrome connection closed'));
      }
      this.pending.clear();
    };
  }
  call(method, params = {}, sessionId) {
    const id = ++this.serial;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { this.pending.delete(id); reject(new Error(`${method} deadline`)); }, 10000);
      this.pending.set(id, { resolve, reject, timer });
      this.socket.send(JSON.stringify({ id, method, params, sessionId }));
    });
  }
  event(method, sessionId) {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { this.listeners.delete(listener); reject(new Error(`${method} deadline`)); }, 10000);
      const listener = message => {
        if (message.method !== method || message.sessionId !== sessionId) return;
        clearTimeout(timer); this.listeners.delete(listener); resolve(message.params);
      };
      this.listeners.add(listener);
    });
  }
}

beforeAll(async () => {
  // The shared launcher is preferred whenever its moving helper imports resolve.
  let launcher;
  try { launcher = await import('../../tools/browser/launch.mjs'); }
  catch (error) { console.info(`Direct DevTools fallback: ${error.message}`); }
  const executable = process.env.CHROME ?? launcher?.chromium().executable
    ?? (process.platform === 'darwin' ? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome' : Bun.which('google-chrome'));
  if (!executable) throw new Error('Install Chrome or set CHROME to its executable');
  server = Bun.spawn(['cargo', 'test', '-p', 'exact-static-web', '--test', 'browser_fixture', 'std_site', '--', '--ignored', '--nocapture'],
    { cwd: root, stdout: 'pipe', stderr: 'inherit' });
  site = await lineMatch(server.stdout, /SITE_URL=(http:\/\/[^\s]+)/);
  profile = mkdtempSync(resolve(tmpdir(), 'exact-static-browser-'));
  chrome = Bun.spawn([executable, '--headless=new', '--remote-debugging-port=0', `--user-data-dir=${profile}`,
    '--no-first-run', '--no-default-browser-check', '--disable-background-networking', '--disable-extensions', 'about:blank'],
    { stdout: 'ignore', stderr: 'pipe' });
  const endpoint = await lineMatch(chrome.stderr, /DevTools listening on (ws:\/\/[^\s]+)/);
  const socket = new WebSocket(endpoint);
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  cdp = new DevTools(socket);
}, 30000);

afterAll(async () => {
  try {
    if (cdp) await cdp.call('Browser.close').catch(() => {});
    if (chrome) {
      const deadline = setTimeout(() => chrome.kill(), 5000);
      try { await chrome.exited; } finally { clearTimeout(deadline); }
    }
  } finally {
    if (profile) rmSync(profile, { recursive: true, force: true });
    if (site) await fetch(`${site}/__stop`).catch(() => {});
    if (server) {
      const deadline = setTimeout(() => server.kill(), 5000);
      try { expect(await server.exited).toBe(0); } finally { clearTimeout(deadline); }
    }
  }
});

async function tab(width = 1200, height = 800) {
  const { targetId } = await cdp.call('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await cdp.call('Target.attachToTarget', { targetId, flatten: true });
  const call = (method, params) => cdp.call(method, params, sessionId);
  await call('Page.enable');
  await call('Runtime.enable');
  await call('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
  return {
    sessionId, call,
    navigate: async url => { const loaded = cdp.event('Page.loadEventFired', sessionId); await call('Page.navigate', { url }); await loaded; },
    evaluate: async expression => {
      const result = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
      return result.result.value;
    },
    close: () => cdp.call('Target.closeTarget', { targetId }),
  };
}

test('the page requests only its document, executes no script, and has an empty console', async () => {
  const page = await tab();
  const requests = [], scripts = [], console = [];
  const listener = message => {
    if (message.sessionId !== page.sessionId) return;
    if (message.method === 'Network.requestWillBeSent') requests.push(message.params.request.url);
    if (message.method === 'Debugger.scriptParsed') scripts.push(message.params.url);
    if (['Runtime.consoleAPICalled', 'Runtime.exceptionThrown', 'Log.entryAdded'].includes(message.method)) console.push(message);
  };
  try {
    await page.call('Network.enable'); await page.call('Debugger.enable'); await page.call('Log.enable');
    cdp.listeners.add(listener);
    await page.navigate(`${site}/`);
    expect(requests).toEqual([`${site}/`]);
    expect(scripts).toEqual([]);
    expect(console).toEqual([]);
    const structure = await page.evaluate(`({scripts:document.scripts.length, preloads:document.querySelectorAll('[rel="modulepreload"]').length, handlers:[...document.querySelectorAll('*')].flatMap(n=>[...n.attributes].filter(a=>/^on/i.test(a.name))).length, text:document.body.innerText})`);
    expect(structure).toEqual({ scripts: 0, preloads: 0, handlers: 0, text: 'Hello world' });
  } finally { cdp.listeners.delete(listener); await page.close(); }
});

for (const [width, height, name] of [[390, 844, 'phone'], [1200, 800, 'desktop']]) {
  test(`Hello world is visible and matches the copied kernel at ${name} width within half a pixel`, async () => {
    const page = await tab(width, height);
    try {
      // Native font metrics are measured independently of the emitted document.
      const metrics = await page.evaluate(`(()=>{const e=document.createElement('div');e.style.cssText='font:1rem system-ui,sans-serif;width:max-content';e.textContent='Hello world';document.body.append(e);const b=e.getBoundingClientRect();e.remove();return {advance:b.width,line:b.height}})()`);
      const kernel = await (await fetch(`${site}/__kernel?w=${width}&h=${height}&advance=${metrics.advance}&line=${metrics.line}`)).json();
      await page.navigate(`${site}/`);
      if (process.env.EXACT_WEB_GEOMETRY_SEED === '1') await page.evaluate(`document.body.querySelector('div').style.transform='translateX(1px)'`);
      const actual = await page.evaluate(`(()=>{const e=document.body.querySelector('div');const b=e.getBoundingClientRect();const s=getComputedStyle(e);return {x:b.x,y:b.y,width:b.width,height:b.height,text:e.innerText,visible:s.display!=='none'&&s.visibility==='visible'&&b.height>0}})()`);
      console.info(`${name} geometry: ${JSON.stringify({viewport:[width,height],browser:actual,kernel})}`);
      expect(actual.text).toBe('Hello world'); expect(actual.visible).toBe(true);
      for (const key of ['x', 'y', 'width', 'height']) expect(Math.abs(actual[key] - kernel[key]), `${name} ${key}: browser=${actual[key]}, kernel=${kernel[key]}`).toBeLessThanOrEqual(0.5);
    } finally { await page.close(); }
  });
}

test('two copies stay inside their roots and styles stay inside their scope', async () => {
  const page = await tab();
  try {
    await page.navigate(`${site}/two.html`);
    const result = await page.evaluate(`(()=>{const roots=['left','right'].map(id=>{const e=document.getElementById(id);return {text:e.innerText,count:e.querySelectorAll('div').length,font:getComputedStyle(e.firstElementChild.nextElementSibling).fontFamily,visible:e.getBoundingClientRect().height>0}});return {roots,ids:[...document.querySelectorAll('[id]')].map(e=>e.id),outside:getComputedStyle(document.querySelector('p')).fontFamily}})()`);
    expect(result.ids).toEqual(['left', 'right']);
    for (const instance of result.roots) {
      expect(instance.text).toBe('Hello world'); expect(instance.count).toBe(1); expect(instance.visible).toBe(true);
      expect(instance.font).toContain('system-ui');
    }
    expect(result.outside).not.toContain('system-ui');
  } finally { await page.close(); }
});

test('/nope answers with the emitted 404 document', async () => {
  const response = await fetch(`${site}/nope`);
  expect(response.status).toBe(404);
  expect(await response.text()).toContain('<h1>Not found</h1>');
  const page = await tab();
  try { await page.navigate(`${site}/nope`); expect(await page.evaluate('document.body.innerText')).toBe('Not found'); }
  finally { await page.close(); }
});
