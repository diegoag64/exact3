import { decode, encode, plain } from './value.mjs';
import { board, epoch, search, seeds } from './calls.mjs';
import { open } from './wasm.mjs';

const now = () => performance.now();
const input = document.querySelector('input');
const echo = document.querySelector('#echo');
const result = document.querySelector('#result');
const frame = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
const config = document.querySelector('main').dataset;
const b64 = value => Uint8Array.from(atob(value), char => char.charCodeAt(0));
let manifest;
let mode;
let instance;
let searchResult;
let currentSearch = 0;
let generation = 0;
let correlation = 0;
let echoOnly = false;

async function get(path, type, integrity) {
  const url = new URL(path, globalThis.location.href);
  if (url.origin !== globalThis.location.origin) throw Error('Loading requires this origin');
  const response = await fetch(url, { integrity, redirect: 'error' });
  if (!response.ok) throw Error('Missing content ' + response.status);
  if (response.headers.get('content-type')?.split(';')[0] !== type) throw Error('Wrong media type');
  return response;
}

async function profile() {
  const signed = await (await get(config.manifest, 'application/json')).json();
  const key = await crypto.subtle.importKey('raw', b64(config.key), 'Ed25519', false, ['verify']);
  const bytes = b64(signed.bytes);
  if (!await crypto.subtle.verify('Ed25519', key, b64(signed.signature), bytes)) {
    throw Error('Manifest signature refused');
  }
  const rows = JSON.parse(new TextDecoder().decode(bytes));
  if (rows.generation !== +config.generation || rows.interface !== 1 || rows.wasm.dependencies.length !== 0
    || (rows.worker && rows.worker.dependencies.join(',') !== 'wasm')) {
    throw Error('Manifest generation, interface or graph differs');
  }
  return rows;
}

function artifact(row) {
  return get(row.path, row.media, row.integrity).then(response => response.arrayBuffer());
}

async function makeWorker(bytes) {
  const url = URL.createObjectURL(new Blob([bytes], { type: 'text/javascript' }));
  let worker;
  try {
    const created = now();
    worker = new Worker(url, { type: 'module' });
    const pending = new Map();
    const idGeneration = ++generation;
    let retired;
    function retire(reason) {
      if (retired) return;
      retired = reason;
      worker.terminate();
      for (const { reject } of pending.values()) reject(Error(reason));
      pending.clear();
    }
    worker.onerror = event => {
      event.preventDefault();
      retire('Worker start or execution failed: ' + event.message);
    };
    worker.onmessage = ({ data }) => {
      const call = pending.get(data.id);
      if (!call) return;
      if (data.started) {
        call.started(data.started - performance.timeOrigin);
        return;
      }
      if (data.fatal) {
        retire(data.fatal.name + ': ' + data.fatal.message);
        return;
      }
      pending.delete(data.id);
      call.resolve(data);
    };
    function post(op, payload, argument, started) {
      if (retired) return Promise.reject(Error(retired));
      return new Promise((resolve, reject) => {
        const id = ++correlation;
        pending.set(id, { resolve, reject, started });
        worker.postMessage({ id, op, payload, argument }, payload ? [payload] : []);
      });
    }
    return {
      created, generation: idGeneration, post,
      pending: () => pending.size,
      retire: reason => retire(reason),
      releaseUrl: () => URL.revokeObjectURL(url),
    };
  } catch (error) {
    worker?.terminate();
    URL.revokeObjectURL(url);
    throw error;
  }
}

async function start(placement, request = seeds.north) {
  const start = now();
  if (!manifest) manifest = await profile();
  mode = placement;
  const wasm = artifact(manifest.wasm);
  let created;
  if (mode === 'worker') {
    // Both requests have their rejection observed even if the other fails first.
    wasm.catch(() => {});
    instance = await makeWorker(await artifact(manifest.worker));
    created = instance.created;
    try {
      await instance.post('load', await wasm);
    } catch (error) {
      instance.retire('Loading failed');
      throw error;
    } finally {
      instance.releaseUrl();
    }
  } else {
    created = now();
    instance = await open(await wasm);
  }
  const reading = await call(request);
  return { ...reading, total: now() - start, createdToAnswer: now() - created };
}

async function call(request, { op = 'call', count, started } = {}) {
  const start = now();
  const bytes = encode(request);
  const requestBytes = bytes.length;
  const sent = now();
  let reply, work, finished;
  if (mode === 'worker') {
    const message = await instance.post(op, bytes.buffer, count, started);
    reply = new Uint8Array(message.payload);
    work = message.work;
    finished = message.finished - performance.timeOrigin;
  } else {
    if (op === 'long') {
      started?.(now());
      work = instance.exports.burn(count) >>> 0;
    }
    reply = instance.invoke(bytes);
    finished = now();
  }
  const arrived = now();
  const { fields: [ok, value] } = decode(reply);
  const end = now();
  if (!ok) throw Error(value);
  return {
    value: plain(value), work, elapsed: end - start,
    codecIn: sent - start, codecOut: end - arrived, codec: sent - start + end - arrived,
    requestBytes, replyBytes: reply.length, end, finished,
  };
}

async function finite(count) {
  let started;
  const began = new Promise(resolve => { started = resolve; });
  const done = call(seeds.north, { op: 'long', count, started });
  return { began, done };
}

input.addEventListener('keydown', event => {
  window.keyAt = event.timeStamp;
});
input.addEventListener('input', event => {
  if (echoOnly) return;
  const id = ++currentSearch;
  const key = window.keyAt ?? event.timeStamp;
  const handled = now();
  echo.textContent = input.value;
  const work = call(search(input.value)).then(async reply => {
    if (id !== currentSearch) return;
    result.textContent = reply.value.map(row => row[1]).join(', ');
    await frame();
    return {
      ...reply, key, handled, keyToFrame: now() - key,
      trusted: event.isTrusted, shown: result.textContent,
    };
  });
  work.catch(() => {});
  searchResult = work;
});

async function hung() {
  let started;
  const began = new Promise(resolve => { started = resolve; });
  const never = instance.post('spin', undefined, undefined, started);
  const watchdogAt = await began;
  const next = instance.post('call', encode(seeds.south).buffer);
  const before = instance.pending();
  const old = instance.generation;
  const settlement = Promise.allSettled([never, next]);
  echoOnly = true;
  const timer = setTimeout(() => instance.retire('watchdog expired'), 100);
  return {
    watchdogAt, before, old, settle: async () => {
      const outcomes = await settlement;
      clearTimeout(timer);
      const after = instance.pending();
      const retiredAt = now();
      echoOnly = false;
      const replacement = await start('worker');
      return {
        outcomes: outcomes.map(x => [x.status, x.reason?.message]), after,
        replacement, retiredAt, generation: instance.generation,
      };
    },
  };
}

window.trial = {
  start, call, finite, hung, generation: () => instance.generation, search: () => searchResult, frame,
  retire: reason => instance.retire(reason),
  grow: () => instance.post('grow', undefined, 1024),
  trap: () => Promise.allSettled([instance.post('trap'), instance.post('call', encode(seeds.south).buffer)])
    .then(results => results.map(x => [x.status, x.reason?.message])),
  oom: () => instance.post('oom'),
  echoInput: () => {
    input.addEventListener('input', event => {
      const at = window.keyAt ?? event.timeStamp;
      echo.textContent = input.value;
      window.echoFrame = frame().then(() => ({ at, elapsed: now() - at, value: echo.textContent }));
    }, { capture: true, once: true });
  },
  resourceBytes: () => performance.getEntriesByType('resource').map(entry => ({
    file: new URL(entry.name).pathname, transfer: entry.transferSize, body: entry.encodedBodySize,
  })),
  seedTick: () => board('mv', 'north', epoch + 1000),
};
