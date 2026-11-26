import assert from 'node:assert/strict';
import { spawn, execFile } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { rm as removeTree } from 'node:fs';
import { access, mkdir, realpath, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, relative, resolve } from 'node:path';
import { chromium } from 'playwright-core';

/** An inspection owns its helper through exit, including its timeout kill. */
function tool(command, args, state, milliseconds = 1500) {
  return state.toolDone = new Promise(resolveTool => {
    state.tool = execFile(command, args, { timeout: milliseconds, killSignal: 'SIGKILL', maxBuffer: 4 * 1024 * 1024 },
      (error, stdout) => { state.tool = undefined; resolveTool({ error, stdout }); });
  });
}
const forceRemove = path => new Promise((resolveRemove, reject) => {
  removeTree(path, { recursive: true, force: true }, error => error ? reject(error) : resolveRemove());
});
const removed = async path => {
  try { await access(path); return { status: 'still there', path }; }
  catch (error) { return error.code === 'ENOENT' ? { status: 'gone', path } : { status: 'unknown', path, reason: error.message }; }
};
const signingRoot = () => resolve(tmpdir(), '../X/com.google.Chrome.code_sign_clone');
/** Absence needs a successful process listing with names; an empty or failed inspection is unknown. */
export async function signingCopyOf(pid, root = signingRoot(), inspect = (pid, state) => tool('lsof', ['-Fn', '-p', String(pid)], state, 5000), state = {}, milliseconds = 6000) {
  let timer, expired = false;
  const unknown = { status: 'unknown', reason: 'process inspection failed or returned no ownership evidence' };
  const reading = (async () => {
    let canonical;
    try { canonical = await realpath(root); } catch { canonical = root; }
    if (expired) return unknown;
    const { error, stdout } = await inspect(pid, state);
    const lines = stdout?.split('\n') ?? [];
    if (error || !lines.includes(`p${pid}`) || !lines.some(line => line.startsWith('n'))) return unknown;
    const path = lines.filter(line => line.startsWith('n')).map(line => line.slice(1)).find(path => path.startsWith(canonical + '/code_sign_clone.'));
    return path ? { status: 'still there', path: join(root, relative(canonical, path).split('/')[0]) } : { status: 'gone' };
  })().catch(() => unknown);
  try {
    return await Promise.race([reading, new Promise(resolveRead => {
      timer = setTimeout(() => { expired = true; state.tool?.kill('SIGKILL'); resolveRead(unknown); }, milliseconds);
    })]);
  } finally { clearTimeout(timer); }
}
export function ownedDirectory(owner, prefix = join(tmpdir(), 'game-check-'), remove = rm) {
  const path = prefix + randomUUID(), state = {};
  return owner.acquire({ name: `directory ${path}`, phase: 3, state,
    begin: async () => { state.created = mkdir(path, { recursive: true }); await state.created; return path; },
    release: () => remove(path, { recursive: true, force: true }),
    force: async () => {
      await state.created;
      await forceRemove(path);
      assert.equal((await removed(path)).status, 'gone', `directory ${path}: removal is unverified`);
    },
  });
}
function startProcess(args, options = {}) {
  const child = spawn(args[0], args.slice(1), { detached: true, stdio: 'inherit', ...options });
  child.exited = new Promise((resolveExit, reject) => { child.once('exit', (code, signal) => resolveExit(code ?? (signal ? 1 : 0))); child.once('error', reject); });
  child.exited.catch(() => {});
  return child;
}
const alive = child => child?.pid && child.exitCode === null && child.signalCode === null;
function kill(child, signal) {
  if (!child?.pid) return;
  try { process.kill(-child.pid, signal); } catch (error) {
    if (error.code === 'EPERM') { if (alive(child)) child.kill(signal); }
    else if (error.code !== 'ESRCH') throw error;
  }
}
async function reaped(child) {
  await child?.exited;
  kill(child, 'SIGKILL');
  // A group kill may report EPERM while its members are exiting. Completion needs absence.
  while (child?.pid) {
    try { process.kill(-child.pid, 0); } catch (error) { if (error.code === 'ESRCH') return; if (error.code !== 'EPERM') throw error; }
    await new Promise(resolveWait => setTimeout(resolveWait, 10));
  }
}
const destroy = child => { for (const stream of child?.stdio ?? []) stream?.destroy(); };
export function ownedProcess(owner, args, options = {}) {
  const state = {};
  return owner.acquire({ name: `process ${args[0]}`, state,
    begin: () => state.value = startProcess(args, options),
    release: async child => { if (alive(child)) kill(child, 'SIGTERM'); await reaped(child); destroy(child); },
    force: async (_, state) => { kill(state.value, 'SIGKILL'); destroy(state.value); await reaped(state.value); },
  });
}
export async function runCommand(owner, args, env = {}) {
  const entry = ownedProcess(owner, args, { env: { ...process.env, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0', ...env } });
  const child = await entry.ready;
  assert.equal(await child.exited, 0, args.join(' '));
  await owner.release(entry);
}
export function ownedServer(owner, create, listen) {
  const state = {};
  const close = force => {
    state.closing = true;
    const server = state.value;
    if (server.stop) return server.stop(true);
    if (force) server.closeAllConnections();
    return new Promise((resolveClose, reject) => server.close(error => {
      if (error && error.code !== 'ERR_SERVER_NOT_RUNNING') reject(error); else resolveClose();
    }));
  };
  return owner.acquire({ name: 'HTTP server', phase: 2, state,
    begin: async () => {
      const server = state.value = create();
      if (server.listen) {
        const start = server.listen.bind(server);
        server.listen = (...args) => { if (state.closing) throw Error('server cleanup has begun'); return start(...args); };
      }
      if (listen) await listen(server);
      return server;
    },
    release: () => close(false), force: () => close(true),
  });
}

// The debugging pipes belong to the spawn itself. Browser.close can be queued before
// Chromium is ready; neither shutdown nor ownership depends on a later connection.
export async function rawBrowser(owner, executable, { args = [], temporary = tmpdir(), name = 'browser', acquired = () => {}, remove = rm } = {}) {
  const entries = [];
  const directory = ownedDirectory(owner, join(temporary, 'game-check-browser-'), remove);
  entries.push(directory);
  const profile = await directory.ready;
  acquired({ profile });
  const state = { ownership: { status: 'unknown', reason: 'browser has not answered' }, pending: new Map(), sequence: 1000000 };
  const send = (method, params = {}, sessionId) => new Promise((resolveReply, reject) => {
    if ((owner.closing || state.closing) && !['Browser.close', 'Browser.getVersion'].includes(method)) throw Error(`${name}: cleanup has begun`);
    const id = ++state.sequence;
    state.pending.set(id, { resolve: resolveReply, reject });
    state.child.stdio[3].write(JSON.stringify({ id, method, params, sessionId }) + '\0', error => {
      if (error) { state.pending.delete(id); reject(error); }
    });
  });
  const reap = async forced => {
    state.closing = true;
    const child = state.child;
    console.error(JSON.stringify({ step: `${name}.closing`, forced, pid: child?.pid }));
    // A browser stopped before it answered has not been inspected: look once, bounded, while it still holds its copy.
    if (!state.ownership.path && state.ownership.status !== 'gone' && process.platform === 'darwin' && alive(child)) {
      const seen = await signingCopyOf(child.pid, undefined, undefined, state, 2000);
      if (seen.status !== 'unknown') state.ownership = seen;
    }
    if (forced) { kill(child, 'SIGKILL'); state.tool?.kill('SIGKILL'); }
    else if (alive(child)) send('Browser.close').catch(() => {});
    await reaped(child);
    await state.toolDone;
    destroy(child);
    for (const waiter of state.pending.values()) waiter.reject(Error(`${name}: browser closed`));
    state.pending.clear();
    if (state.ownership.path) {
      if (forced) await forceRemove(state.ownership.path);
      else await rm(state.ownership.path, { recursive: true, force: true });
      state.ownership = await removed(state.ownership.path);
    }
    console.error(JSON.stringify({ step: `${name}.released`, pid: child?.pid, profile, signing: state.ownership }));
    assert.equal(state.ownership.status, 'gone', `${name}: signing copy ${state.ownership.status}; fix: inspect this browser's owned copy`);
  };
  const entry = owner.acquire({ name: `${name} process and signing copy`, state, limits: { release: 15000, force: 5000 },
    begin: async () => {
      const child = state.child = startProcess([executable, '--headless', '--no-first-run', '--remote-debugging-pipe', `--user-data-dir=${profile}`, ...args], { stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'] });
      state.value = state;
      let buffer = '';
      state.transport = { send: message => child.stdio[3].write(JSON.stringify(message) + '\0'), close: () => destroy(child) };
      child.stdio[3].on('error', () => {});
      child.stdio[4].on('data', data => {
        buffer += data;
        for (;;) {
          const at = buffer.indexOf('\0');
          if (at < 0) break;
          const message = JSON.parse(buffer.slice(0, at)); buffer = buffer.slice(at + 1);
          const waiter = state.pending.get(message.id);
          if (waiter) {
            state.pending.delete(message.id);
            if (message.error) waiter.reject(Error(JSON.stringify(message.error))); else waiter.resolve(message.result);
          } else state.transport.onmessage?.(message);
        }
      });
      child.stdio[4].on('close', () => state.transport.onclose?.());
      acquired({ profile, child });
      console.error(JSON.stringify({ step: `${name}.process`, pid: child.pid, profile }));
      await send('Browser.getVersion');
      if (state.closing) throw Error(`${name}: startup was canceled`);
      state.ownership = process.platform === 'darwin' ? await signingCopyOf(child.pid, undefined, undefined, state) : { status: 'gone' };
      console.error(JSON.stringify({ step: `${name}.ownership`, pid: child.pid, profile, signing: state.ownership }));
      assert.notEqual(state.ownership.status, 'unknown', `${name}: signing ownership unknown; fix: provide a successful bounded process inspection`);
      return state;
    },
    release: () => reap(false),
    force: () => reap(true),
  });
  entries.push(entry);
  try {
    await entry.ready;
    return { child: state.child, profile, send, transport: state.transport, state, entries,
      close: () => owner.releaseAll(entries) };
  } catch (error) { await owner.releaseAll(entries); throw error; }
}
export async function connectedBrowser(owner, executable, options = {}) {
  const raw = await rawBrowser(owner, executable, { ...options, args: ['--enable-automation', ...(options.args ?? [])] });
  const connection = owner.acquire({ name: `${options.name ?? 'browser'} connection`, phase: 1,
    limits: { acquire: options.connectLimit ?? 15000 },
    begin: () => {
      console.error(JSON.stringify({ step: `${options.name ?? 'browser'}.connection`, pid: raw.child.pid }));
      return options.connect ? options.connect(raw.transport) : chromium.connectOverCDP(raw.transport, { timeout: 15000 });
    },
    release: browser => browser.close(),
    force: () => raw.transport.close(),
  });
  raw.entries.push(connection);
  try {
    const browser = await connection.ready, create = browser.newPage.bind(browser);
    const newPage = async (options, context) => {
      let close;
      const pageEntry = owner.acquire({ name: 'browser page', phase: 1,
        begin: async () => { const page = await (context ? context.newPage() : create(options)); close = page.close.bind(page); return page; },
        release: () => close(), force: () => raw.transport.close(),
      });
      raw.entries.push(pageEntry);
      const page = await pageEntry.ready;
      page.close = async () => { const result = await owner.release(pageEntry); assert(!result.unreleased, JSON.stringify(result)); };
      return page;
    };
    browser.newPage = options => newPage(options);
    return { ...raw, browser, newPage };
  }
  catch (error) { await raw.close(); throw error; }
}
export function reportCleanup(result) {
  if (result.error) console.error(JSON.stringify({ status: result.status === 2 ? 'NOT RUN' : 'FAIL', reason: String(result.error) }));
  console.log(JSON.stringify({ status: result.status ? 'FAIL' : 'PASS', cleanup: result.unreleased.length ? 'FAIL' : 'PASS', unreleased: result.unreleased }));
}
