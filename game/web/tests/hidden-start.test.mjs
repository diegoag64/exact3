import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { readFile, mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { chromium } from '../../../tools/browser/launch.mjs';

const hostSource = await readFile('game/web/host.mjs', 'utf8');
const worker = `
import { RingDevice } from '/gpu/ring/ring.mjs';
import { encodeFrame } from '/gpu/ring/tests/frame-codec.mjs';
let device, buffers = [];
onmessage = async ({data}) => {
  if (data.type === 'start') {
    const adapter = await navigator.gpu.requestAdapter(), raw = await adapter.requestDevice();
    const create = raw.createBuffer.bind(raw);
    raw.createBuffer = desc => { const buffer = create(desc); buffers.push(buffer); return buffer; };
    device = new RingDevice(raw);
    device.submit_bytes(1n, encodeFrame({commands:[{name:'CreateBuffer',handle:{index:1,generation:1},desc:{size:320000n,usage:2}}],bytes:new Uint8Array()}));
    while(device.pending()) { device.poll(); await new Promise(resolve => setTimeout(resolve, 0)); }
    await fetch('/gate');
  }
  if (data.type === 'suspend') device.hold(data.value);
  if (data.type === 'stop') device.free();
  postMessage({type:'reply',id:data.id,result:{mapped:buffers.filter(b=>b.mapState==='mapped').length}});
};`;

async function hiddenStart(inFlight, seed = false) {
  let reached, release;
  const waiting = new Promise(resolve => { reached = resolve; });
  let host = hostSource.replace('PAGE_KEYS_SETUP', 'const keys = {};');
  if (seed) host = host.replace("if (document.hidden) await request('suspend', { value: true });", '');
  host = 'const SOUND = false, ASSETS = false, MARKS = false, BRIDGE = false;\n' + host;
  const server = Bun.serve({ port: 0, fetch: async request => {
    const path = new URL(request.url).pathname;
    if (path === '/gate') { reached(); return new Promise(resolve => { release = () => resolve(new Response('ready')); }); }
    const body = path === '/' ? '<!doctype html><canvas style="width:32px;height:32px"></canvas>'
      : path === '/host.mjs' ? host : path === '/worker.mjs' ? worker
      : path === '/record.mjs' ? 'export const record = (type, data) => ({ type, ...data });'
      : path.startsWith('/gpu/') ? Bun.file(resolve('.' + path)) : '';
    return new Response(body, { headers: { 'Content-Type': path.endsWith('.mjs') ? 'text/javascript' : 'text/html' } });
  } });
  const profile = await mkdtemp(`${tmpdir()}/hidden-start-`);
  const selected = chromium({ needs: ['gpu'] }); assert(!selected.unavailable, selected.unavailable);
  const child = Bun.spawn([selected.executable, '--headless', '--enable-unsafe-webgpu', '--no-first-run',
    '--remote-debugging-port=0', `--user-data-dir=${profile}`], { stdout: 'ignore', stderr: 'ignore' });
  console.log(JSON.stringify({ browserPid: child.pid }));
  let socket;
  try {
    let address;
    for (let i = 0; i < 2400 && !address; i++) {
      try { const [port, path] = (await readFile(`${profile}/DevToolsActivePort`, 'utf8')).trim().split('\n'); address = `ws://127.0.0.1:${port}${path}`; }
      catch { await Bun.sleep(25); }
    }
    assert(address, 'browser starts');
    socket = new WebSocket(address);
    await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
    const pending = new Map(); let sequence = 0;
    socket.onmessage = ({ data }) => {
      const message = JSON.parse(data), waiter = pending.get(message.id);
      if (!waiter) return;
      pending.delete(message.id);
      if (message.error) waiter.reject(Error(JSON.stringify(message.error))); else waiter.resolve(message.result);
    };
    const send = (method, params = {}, sessionId) => new Promise((resolve, reject) => {
      const id = ++sequence; pending.set(id, { resolve, reject }); socket.send(JSON.stringify({ id, method, params, sessionId }));
    });
    const other = await send('Target.createTarget', { url: 'about:blank' });
    const page = await send('Target.createTarget', { url: 'about:blank', background: true });
    const { sessionId } = await send('Target.attachToTarget', { targetId: page.targetId, flatten: true });
    const evaluate = async expression => {
      const result = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, sessionId);
      assert(!result.exceptionDetails, JSON.stringify(result.exceptionDetails)); return result.result.value;
    };
    await send('Page.navigate', { url: `http://127.0.0.1:${server.port}/` }, sessionId);
    for (let i = 0; i < 2400 && !await evaluate('!!document.querySelector("canvas")'); i++) await Bun.sleep(25);
    await send('Target.activateTarget', { targetId: inFlight ? page.targetId : other.targetId });
    await evaluate('window.opened = import("./host.mjs").then(m => m.open(document.querySelector("canvas"))); void 0');
    await waiting;
    await send('Target.activateTarget', { targetId: other.targetId });
    assert.equal(await evaluate('document.hidden'), true, 'native page visibility is hidden');
    release();
    const state = await evaluate('(async () => (await window.opened).state())()');
    assert.equal(state.mapped, 0, 'hidden start keeps nothing mapped');
    await send('Target.activateTarget', { targetId: page.targetId });
    await evaluate('(async () => { const game = await window.opened; await game.barrier(); await game.close(); })()');
    await send('Browser.close');
    await child.exited;
  } finally {
    release?.(); socket?.close();
    if (child.exitCode === null) child.kill('SIGKILL');
    await child.exited; await rm(profile, { recursive: true, force: true }); server.stop(true);
  }
}
for (const inFlight of [false, true]) test(`page starts hidden, start in flight=${inFlight}`, () => hiddenStart(inFlight), 60000);
test('a listener without its initial state read is refused', async () => {
  await assert.rejects(hiddenStart(false, true), /hidden start keeps nothing mapped/);
}, 60000);
