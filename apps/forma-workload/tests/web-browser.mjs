// Observe the resident host's Chromium without changing its pipe traffic or publication.
import assert from 'node:assert/strict';
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { chromium } from '../../../tools/browser/launch.mjs';
import { tool } from '../../../tools/browser/paths.mjs';

export const root = resolve(import.meta.dir, '../../..');
const exact = tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
export const now = () => performance.timeOrigin + performance.now();

export function browserEnv(dir) {
  const { executable, unavailable } = chromium();
  assert(!unavailable, unavailable);
  const quote = text => "'" + text.replaceAll("'", "'\\''") + "'";
  const wrapper = join(dir, 'chromium');
  writeFileSync(wrapper, '#!/bin/sh\nexec ' + quote(executable) + ' --remote-debugging-port=0 "$@"\n', { mode: 0o755 });
  return { ...process.env, CHROME: wrapper };
}

export function bakeEnv(env) {
  return { ...env, EXACT_WEB_BAKE: tool(root, 'exact-web-bake', ['--locked', '-p', 'exact-web-bake']) };
}

export async function command(app, env, ...args) {
  const start = now();
  const child = Bun.spawn([exact, ...args, '--json'], { cwd: app, env, stdout: 'pipe', stderr: 'pipe' });
  const [output, stderr, code] = await Promise.all([
    new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited,
  ]);
  const end = now();
  assert(output, `${args.join(' ')} exited ${code}: ${stderr}`);
  const answer = JSON.parse(output);
  assert.equal(code, answer.exit_code, stderr);
  return { start, end, answer };
}

export function passed({ answer }) {
  assert.equal(answer.verdict, 'pass', JSON.stringify(answer.findings));
  return answer.result;
}

export async function connect(app) {
  const dir = join(app, '.exact');
  const web = readdirSync(dir).map(name => join(dir, name, 'web'))
    .filter(path => existsSync(join(path, 'resources.json')));
  assert.equal(web.length, 1, 'one resident web host');
  const { port, profile = 'profile' } = JSON.parse(readFileSync(join(web[0], 'resources.json')));
  const debug = readFileSync(join(web[0], profile, 'DevToolsActivePort'), 'utf8').split('\n')[0];
  const origin = `http://127.0.0.1:${debug}`;
  const get = async path => {
    const response = await fetch(origin + path);
    assert(response.ok, path);
    return response.json();
  };
  const pages = (await get('/json/list')).filter(t => t.type === 'page' && t.url.startsWith(`http://127.0.0.1:${port}/`));
  assert.equal(pages.length, 1, 'one page from the session carrier');
  const browser = (await get('/json/version')).Browser;
  const ws = new WebSocket(pages[0].webSocketDebuggerUrl);
  await new Promise((open, fail) => {
    const timer = setTimeout(() => fail(new Error('Chromium did not open its observation socket')), 5000);
    ws.onopen = () => { clearTimeout(timer); open(); };
    ws.onerror = error => { clearTimeout(timer); fail(error); };
  });
  let seq = 0;
  const pending = new Map(), events = new Set();
  ws.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.id) pending.get(message.id)?.(message);
    else for (const listener of events) listener(message);
  };
  const cdp = (method, params = {}) => new Promise((ok, fail) => {
    const id = ++seq;
    const timer = setTimeout(() => {
      pending.delete(id);
      fail(new Error(`Chromium stalled at ${method}`));
    }, 10000);
    pending.set(id, message => {
      clearTimeout(timer);
      pending.delete(id);
      if (message.error) fail(new Error(`${method}: ${message.error.message}`));
      else ok(message.result);
    });
    ws.send(JSON.stringify({ id, method, params }));
  });
  const page = async (fn, ...args) => {
    const expression = `(${fn})(...${JSON.stringify(args)})`;
    const answer = await cdp('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    assert(!answer.exceptionDetails, JSON.stringify(answer.exceptionDetails));
    return answer.result.value;
  };
  return { browser, cdp, page, events, close: () => ws.close() };
}

export async function profile(cdp, definition) {
  const [width, height] = definition.viewport ?? [1280, 900];
  await cdp('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: Boolean(definition.rtt_ms) });
  await cdp('Emulation.setCPUThrottlingRate', { rate: definition.cpu_slowdown });
  if (definition.rtt_ms) {
    await cdp('Network.emulateNetworkConditions', {
      offline: false, latency: definition.rtt_ms, connectionType: 'cellular3g',
      downloadThroughput: definition.down_kbps * 125, uploadThroughput: definition.up_kbps * 125,
    });
  }
}

export async function trace({ cdp, events }, action) {
  const entries = [];
  let finish;
  const ended = new Promise(resolve => { finish = resolve; });
  const receive = ({ method, params }) => {
    if (method === 'Tracing.dataCollected') entries.push(...params.value);
    if (method === 'Tracing.tracingComplete') finish();
  };
  events.add(receive);
  let timer;
  try {
    await cdp('Tracing.start', { categories: 'devtools.timeline,blink.user_timing,benchmark,cc,viz', transferMode: 'ReportEvents' });
    try {
      return { sample: await action(), entries };
    } finally {
      await cdp('Tracing.end');
      await Promise.race([ended, new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error('Chromium did not finish its trace')), 5000);
      })]);
    }
  } finally {
    clearTimeout(timer);
    events.delete(receive);
  }
}
