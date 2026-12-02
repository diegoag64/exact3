import '../../web/bun-pin.mjs';
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { setTimeout as delay } from 'node:timers/promises';
import { startServer } from './serve.mjs';

export const failure = (code, message, status = 1) => Object.assign(Error(message), { code, status });
export function commands(name, runtime, dry) {
  return async (args, { allowed = [0], timeout = 15000, signal } = {}) => {
    const safe = args.map((arg, i) => args[i - 1] === '-s' ? '<redacted>' : arg.replace(/#.+$/, '#<redacted>'));
    const label = [name, ...safe].join(' ');
    if (dry) { console.log(label); return ''; }
    if (runtime.command) return runtime.command(name, args, { timeout, allowed, signal });
    return new Promise((resolve, reject) => {
      execFile(name, args, { env: runtime.env ?? process.env, timeout, signal, killSignal: 'SIGKILL', maxBuffer: 8 * 1024 * 1024 },
        (error, stdout, stderr) => {
          if (error && (!allowed.includes(error.code) || stderr.trim())) {
            // Command output can include identifiers of devices other than the selector.
            reject(Error(label + ' failed (' + (error.killed ? 'timeout' : error.code) + '); check the cable and device tool'));
          } else resolve(stdout.trim());
        });
    });
  };
}
export function gameURL(address, trees) {
  const url = new URL(address);
  if (trees !== undefined) {
    assert(['10000', '64000'].includes(String(trees)), 'pass --trees 10000 or 64000');
    url.searchParams.set('trees', trees);
  }
  return url.href;
}
export const now = runtime => runtime.now?.() ?? performance.now();
export const sleep = (runtime, ms, signal) => runtime.pause ? runtime.pause(ms, signal) : delay(ms, undefined, { signal });
export async function bounded(promise, ms, runtime, signal, error) {
  const timer = new AbortController();
  const wake = signal ? AbortSignal.any([signal, timer.signal]) : timer.signal;
  try {
    signal?.throwIfAborted();
    return await Promise.race([promise, sleep(runtime, ms, wake).then(() => { throw error; })]);
  } catch (e) { throw signal?.aborted ? signal.reason : e; }
  finally { timer.abort(); }
}
export async function interrupted(work) {
  const controller = new AbortController();
  const stop = () => controller.abort(failure('INTERRUPTED', 'device reading interrupted', 130));
  process.on('SIGINT', stop);
  process.on('SIGTERM', stop);
  try { return await work(controller); }
  finally {
    process.removeListener('SIGINT', stop);
    process.removeListener('SIGTERM', stop);
  }
}
export async function retryCleanup(name, action, outstanding) {
  for (let attempt = 0; attempt < 2; attempt++) {
    try { await action(); return; }
    catch { /* Repeat the action and its verification once. */ }
  }
  outstanding.push(name);
}
export async function leaveTab(server, visit, runtime, posted) {
  const finish = new URL('/finish', server.launchURL);
  finish.hash = server.launchURL.hash;
  const receipt = () => bounded(server.away, 5000, runtime, null, Error('tab departure unconfirmed'));
  if (posted && !server.hasDeparted()) {
    try { await receipt(); } catch { /* Explicitly navigate the same tab if its receipt was lost. */ }
  }
  if (!server.hasDeparted()) { await visit(finish.href); await receipt(); }
}
export async function runPage(opts, device, runtime, controller, { open, close, before, final, extra }) {
  const stop = e => controller.abort(e);
  const server = await startServer({ ...opts, device, deviceRun: true, onFailure: stop });
  let shown = false;
  const outstanding = [];
  try {
    await before();
    controller.signal.throwIfAborted();
    const deadline = now(runtime) + 180000;
    await open(server, controller.signal);
    const ms = deadline - now(runtime);
    const late = failure('READING_DEADLINE', 'no reading arrived by the deadline; inspect the game');
    if (ms <= 0) throw late;
    await bounded(server.shown, ms, runtime, controller.signal, late);
    if (now(runtime) >= deadline) throw late;
    shown = true;
  } catch (error) { stop(error); }
  try {
    server.seal();
    try { await close(server, shown, outstanding); }
    catch (e) { stop(e); }
    if (outstanding.length) stop(Error('outstanding cleanup: ' + outstanding.join(', ')));
    try { await final(); } catch (e) { stop(e); }
    const first = controller.signal.reason;
    try {
      const saved = await server.keep(first && stopped(first, outstanding), extra());
      if (!first) return saved;
    } catch (e) {
      if (!first) throw e;
      first.message += '; could not write the reading';
    }
    if (outstanding.length && !first.message.includes('outstanding cleanup')) first.message += '; outstanding cleanup: ' + outstanding.join(', ');
    throw first;
  } finally { server.stop(true); }
}
export function stopped(reason, outstanding = []) {
  return { state: 'stopped', reason: reason.code ?? reason.message, message: reason.message, status: reason.status ?? 1, outstanding };
}
