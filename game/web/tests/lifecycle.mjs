import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { limits } from './steps.mjs';

// A separate browser has no automation focus override. Its native tab visibility
// drives the same page and worker as the other acceptance checks.
export async function lifecycle(executable, origin, steps) {
  const directory = await mkdtemp(`${tmpdir()}/web-lifecycle-`);
  const child = Bun.spawn([executable, '--headless', '--enable-unsafe-webgpu', '--no-first-run', '--remote-debugging-port=0', `--user-data-dir=${directory}`], { stdout: 'ignore', stderr: 'ignore' });
  let socket, socketClosed, cleaning;
  const pending = new Map(); let sequence = 0;
  const cleanup = () => cleaning ??= (async () => {
    for (const entry of pending.values()) entry.reject(Error('lifecycle browser closed'));
    pending.clear();
    if (child.exitCode === null) child.kill('SIGKILL');
    try {
      await steps.step('lifecycle.reap', 'owned Chromium child exit', limits.cleanup, () => child.exited, true);
      if (socket) await steps.step('lifecycle.socket-close', 'debugger WebSocket close event', limits.close, async () => { socket.close(); await socketClosed; }, true);
    } finally {
      await steps.step('lifecycle.files', 'profile removal', limits.cleanup, () => rm(directory, { recursive: true, force: true }), true);
    }
  })();
  steps.lifecycleCleanup = cleanup;
  try {
    const endpoint = await steps.step('lifecycle.launch', 'Chromium debugger endpoint', limits.launch, async () => {
      let endpoint;
      for (let n = 0; n < 100; n++) {
        try { const [port, path] = (await readFile(`${directory}/DevToolsActivePort`, 'utf8')).trim().split('\n'); endpoint = `ws://127.0.0.1:${port}${path}`; break; }
        catch { await Bun.sleep(50); }
      }
      assert(endpoint, 'browser debugger starts'); return endpoint;
    });
    socket = new WebSocket(endpoint);
    socketClosed = new Promise(resolve => socket.addEventListener('close', resolve, { once: true }));
    await steps.step('lifecycle.connect', 'debugger WebSocket open', limits.launch, () => new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; }));
    socket.onmessage = ({ data }) => {
      const message = JSON.parse(data), entry = pending.get(message.id); if (!entry) return;
      pending.delete(message.id);
      if (message.error) entry.reject(Error(JSON.stringify(message.error))); else entry.resolve(message.result);
    };
    const send = (method, params = {}, sessionId) => steps.step(`lifecycle.${method}`, params.expression ?? params.url ?? 'debugger reply', method === 'Browser.close' ? limits.close : limits.page, () => new Promise((resolve, reject) => {
      const id = ++sequence; pending.set(id, { resolve, reject }); socket.send(JSON.stringify({ id, method, params, sessionId }));
    }));
    socket.onclose = () => { for (const entry of pending.values()) entry.reject(Error('lifecycle debugger disconnected')); pending.clear(); };
    const { targetId } = await send('Target.createTarget', { url: `${origin}/check/index.html?held` });
    const { sessionId } = await send('Target.attachToTarget', { targetId, flatten: true });
    const evaluate = async expression => {
      const result = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, sessionId);
      assert(!result.exceptionDetails, JSON.stringify(result.exceptionDetails)); return result.result.value;
    };
    for (let n = 0; n < 100 && !await evaluate('!!window.game'); n++) await Bun.sleep(50);
    await evaluate('window.game');
    await evaluate('(async()=>{const game=await window.game; await game.clock("live"); await new Promise(r=>requestAnimationFrame(r)); await game.barrier(); return game.state();})()');
    await evaluate('(async()=>await (await window.game).armResume())()');
    const other = await send('Target.createTarget', { url: 'about:blank' });
    await send('Target.activateTarget', { targetId: other.targetId });
    for (let n = 0; n < 100 && !await evaluate('document.hidden'); n++) await Bun.sleep(20);
    assert.equal(await evaluate('document.hidden'), true, 'page really hidden');
    await evaluate('(async()=>{await (await window.game).barrier()})()');
    const hidden = await evaluate('(async()=>await (await window.game).state())()');
    await Bun.sleep(3000);
    assert.equal((await evaluate('(async()=>await (await window.game).state())()')).tick, hidden.tick, 'hidden world does not tick');
    await send('Target.activateTarget', { targetId });
    const resumed = await evaluate('(async()=>{const game=await window.game; await game.firstResumed(); await game.barrier(); return game.state();})()');
    assert.equal(await evaluate('document.hidden'), false, 'page really resumed');
    assert(resumed.tick - hidden.tick <= resumed.cap, 'no backlog after first resumed callback');
    await send('Browser.close');
    await steps.step('lifecycle.close', 'Chromium child exit', limits.close, () => child.exited);
    return { hidden: true, milliseconds: 3000, ticks: resumed.tick - hidden.tick };
  } finally {
    await cleanup(); steps.lifecycleCleanup = undefined;
  }
}
