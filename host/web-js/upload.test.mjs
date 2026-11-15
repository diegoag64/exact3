import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';
import { test, expect } from 'bun:test';
import { cpSync, mkdtempSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

// LLP 1016.000 D10, end to end on the web JS target: an app downloads a file
// into its store (`exactBodyTo`), then uploads it as a resource's stream with
// `exactUploadProgress`, against a stand-in that takes the body slowly. The
// resource shows the bytes sent as they rise, is pending (and in
// `state.pending`) while they do, and `clock settle` waits for the reply,
// which ends it as `load`. A second upload sends a `Uint8Array` as its body,
// whose bytes the stand-in sums. A third, with no body and so no progress,
// fails: the stand-in answers 503, on which its mapper throws. An upload is
// asked once for its arguments: a refresh sends neither the finished one nor
// the failed one again.
const SIZE = 8 << 20;


// What the JS target refuses of an upload (ts-fetch.js, ts-stream.js `uploadOf`), in Hermes's
// words and order (js/src/binary.js; js/tests/it/upload.rs has Hermes's): `fetch` itself rejects
// what it can tell alone, and the stream's opening ends the answer with the rest.
test('the JS target refuses an upload where Hermes does, in its words', async () => {
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(tmpdir(), 'exact-ts-upload-'));
  writeFileSync(resolve(dir, 'source.js'), `export const appId = 'test.upload'; export const grants = '';
import { fetch } from './ts-fetch.js';
const url = 'https://example.test/upload', exactStream = e => e.type, post = { method: 'POST', exactStream };
export const bodies = Array.from({ length: 4 }, () => new ReadableStream({ start(c) { c.enqueue(new Uint8Array([1])); c.close(); } }));
export let stringified = false;
for (const body of bodies) body.toString = () => { stringified = true; throw new Error('the stream was stringified'); };
const inits = [
  [url, { ...post, exactUploadProgress: 'yes' }],
  [url, { method: 'POST', exactUploadProgress: true }],
  [url, { exactStream, exactUploadProgress: true }],
  ['wss://example.test/upload', { ...post, exactUploadProgress: true }],
  [url, { exactStream, exactUploadProgress: true, exactLongPoll: { cursor: 'since', from: 'seq' } }],
  [url, { ...post, exactUploadProgress: true, redirect: 'manual' }],
  [url, { ...post, exactTimeout: 30000 }],
  [url, { ...post, exactUploadProgress: true, exactTimeout: 0 }],
  ['exact-native:', { ...post, exactUploadProgress: true }],
  [url, { ...post, body: bodies[0] }],
  [url, { ...post, body: bodies[1], duplex: 'half' }],
  [url, { ...post, body: bodies[2], exactUploadProgress: true }],
  [url, { ...post, body: bodies[3], exactUploadProgress: true, duplex: 'half' }],
];
export function answer(name, args) { return fetch(...inits[args[0]]); }
`);
  writeFileSync(resolve(dir, 'ts-data.js'), readFileSync(resolve(root, 'host/web-js/ts-data.js'), 'utf8')
    .replace('__APP_TS__', pathToFileURL(resolve(dir, 'source.js')).href).replace('__AUTH_IMPORT__', '').replace('__AUTH_INSTALL__', '').replace("'__FETCH_MODULE__'", "'./ts-fetch.js'"));
  writeFileSync(resolve(dir, 'rt.js'), 'export const clock={agent:false,now:0},journal=[],Resources=[],inflight={n:0};export const drive=()=>{},time=()=>{},Origin={now:()=>"app"};export const checkpoint=()=>({kept:null});export const commit=f=>f();export const R=()=>{};export const painted=()=>Promise.resolve();export const canvasCommitted=()=>Promise.resolve();\n');
  writeFileSync(resolve(dir, 'rt-link.js'), "import * as rt from './rt.js'; export { rt };\n");
  writeFileSync(resolve(dir, 'names.js'), 'export const sourceTypes={};\n');
  writeFileSync(resolve(dir, 'admission.js'), readFileSync(resolve(root, 'host/web-js/admission.js'), 'utf8').replaceAll("'../web/grant-admission.js'", "'./grant-admission.js'").replaceAll("'../web/faults.js'", "'./faults.js'").replaceAll("'../web/address-space.js'", "'./address-space.js'"));
  writeFileSync(resolve(dir, 'admission-data.js'), "import {createGrantSet} from './admission.js';export const tsGrantSet=createGrantSet(null);\n");
  for (const name of ['grant-admission.js', 'address-space.js', 'faults.js', 'navigation.js', 'storage-environment.js', 'http-body.js']) writeFileSync(resolve(dir, name), hostFixtureFile(resolve(root, 'host/web', name)));
  for (const name of ['ts-fetch.js', 'ts-stream.js', 'ts-body-from.js', 'shape.js', 'uploads.js']) cpSync(resolve(root, 'host/web-js', name), resolve(dir, name));
  try {
    const ts = await import(pathToFileURL(resolve(dir, 'ts-data.js')).href), data = { q: [] };
    ts.install(data);
    const said = [];
    for (let i = 0; i < 13; i++) {
      try {
        const r = data.answer('upload', [i], new Map());
        said.push(r.stream ? (await r.stream(() => {}, new AbortController())).error : await r.promise.then(() => 'answered', e => e.name + ': ' + e.message));
      } catch (e) { said.push(e.name + ': ' + e.message); }
    }
    expect(said).toEqual([
      'exactUploadProgress is true or false',
      "TypeError: exactUploadProgress reports an upload's progress to its stream: give exactStream too",
      'exactUploadProgress: a GET or HEAD request sends no body',
      'exactUploadProgress: a WebSocket sends no body',
      'exactUploadProgress: a long poll sends no body',
      'exactUploadProgress: an upload follows its redirects',
      'TypeError: exactTimeout: a stream has no timeout',
      'exactTimeout must be an integer number of milliseconds from 1 to 3600000',
      'exactUploadProgress: an upload is an http: or https: request',
      'fetch: ReadableStream request bodies are unavailable; collect the bytes with new Response(body).arrayBuffer() first',
      'fetch: ReadableStream request bodies are unavailable; collect the bytes with new Response(body).arrayBuffer() first',
      'TypeError: fetch: ReadableStream request bodies are unavailable; collect the bytes with new Response(body).arrayBuffer() first',
      'TypeError: fetch: ReadableStream request bodies are unavailable; collect the bytes with new Response(body).arrayBuffer() first',
    ]);
    const source = await import(pathToFileURL(resolve(dir, 'source.js')).href);
    expect(source.stringified).toBe(false);
    expect(source.bodies.map(body => body.locked)).toEqual([false, false, false, false]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

// uploads.js's bound, as the runner's `ANSWERS_KEPT`: of a resource's uploads that ended, the newest 32 keep their
// answers, and an older one's arguments answer that it went out, sending nothing. Its `with` context identifies none.
test('of many uploads, the newest keep their answers and the older answer that they went out', async () => {
  const { uploadAnswer, uploadAt, uploadEnded, uploadSent } = await import('./uploads.js');
  const r = { marks: [], context: 1, ticket: null, settled: undefined, value: undefined, origin: 0 };
  for (let n = 0; n < 40; n++) {
    const t = { ctl: { sent: true } };
    uploadSent(r, [n, 'before'], t);
    uploadEnded(r, t, { v: `took ${n}` });
  }
  const reasons = [];
  const at = n => uploadAnswer(r, uploadAt(r, [n, 'after']), [n, 'after'], {
    take: v => { r.value = v; }, release: () => {}, fails: (a, error, code, reason) => (reasons.push(reason), 'failed'),
  });
  expect([0, 7, 8, 39].map(at)).toEqual(['failed', 'failed', 'took 8', 'took 39']);
  expect(reasons).toEqual(['already-sent', 'already-sent']);
});

// uploads.js's cut-off: an upload whose ticket was let go (rt.js `closeLetGo` closes it once that commit stood) is cut off
// if it reached the network, and forgotten, to be asked again, if it never did.
test('an upload let go is cut off if it went out, and forgotten if it never did', async () => {
  const { uploadAt, uploadSent } = await import('./uploads.js');
  const r = { marks: [], context: 0, ticket: null };
  const out = { ctl: { sent: true } }, never = { ctl: { sent: false } };
  uploadSent(r, [1], out);
  uploadSent(r, [2], never);
  out.closed = never.closed = true;
  expect([uploadAt(r, [1])?.failed?.[2], uploadAt(r, [2])]).toEqual(['interrupted', undefined]);
});

test('an untraced async tool handler keeps its origin for fetches and nested module calls', async () => {
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(tmpdir(), 'exact-tool-origin-'));
  const kept = ['fetch', 'location', 'exact', '__exact_module', '__exact_async_context', '__exact_ordinary'].map(k => [k, Object.getOwnPropertyDescriptor(globalThis, k)]);
  let sent = 0;
  globalThis.fetch = async url => { sent++; return Object.defineProperty(new Response('sent'), 'url', { value: String(url) }); };
  globalThis.location = { hostname: 'public.example' };
  writeFileSync(resolve(dir, 'source.js'), `import {fetch} from './ts-fetch.js';
const ask = () => fetch('https://127.0.0.1/').then(() => 'sent', e => e.message);
export const tools = { async probe() { const before = await ask(); await Promise.resolve(); const after = await ask(); const module = await globalThis.__exact_module({extension:'fixture', source:'ask'}); return {before, after, module}; }, throws() { throw new Error('handler failed'); } };`);
  writeFileSync(resolve(dir, 'ts-data.js'), readFileSync(resolve(root, 'host/web-js/ts-data.js'), 'utf8').replace('__APP_TS__', './source.js').replace('__AUTH_IMPORT__', '').replace('__AUTH_INSTALL__', '').replace("'__FETCH_MODULE__'", "'./ts-fetch.js'"));
  writeFileSync(resolve(dir, 'rt.js'), 'export const clock={agent:false,now:0},journal=[],Resources=[],inflight={n:0};export const drive=()=>{},time=()=>{},Origin={now:()=>"app"};export const checkpoint=()=>({kept:null});export const commit=f=>f();export const R=()=>{};export const painted=()=>Promise.resolve();export const canvasCommitted=()=>Promise.resolve();');
  writeFileSync(resolve(dir, 'rt-link.js'), "import * as rt from './rt.js'; export { rt };\n");
  writeFileSync(resolve(dir, 'names.js'), 'export const sourceTypes={};');
  writeFileSync(resolve(dir, 'admission.js'), readFileSync(resolve(root, 'host/web-js/admission.js'), 'utf8').replace(/'\.\.\/web\/([a-z-]+\.js)'/g, "'./$1'"));
  writeFileSync(resolve(dir, 'grant-admission.js'), `export {isCloudMetadata, isLocalNetwork, socketProtocols, trimGrant, grantWords} from ${JSON.stringify(pathToFileURL(resolve(root, 'host/web/grant-admission.js')).href)};
export const admitsNetwork=()=>true, admitsSecret=()=>false, coversPath=()=>false, createGrantSet=x=>x, grantError=()=>null, hasGrant=()=>false, rawGrantText=()=>'', scopedGrantSet=x=>x, unionGrantSets=x=>x, sameGrantDeclaration=()=>true;`);
  writeFileSync(resolve(dir, 'admission-data.js'), 'export const tsGrantSet={};');
  for (const name of ['address-space.js', 'faults.js']) writeFileSync(resolve(dir, name), hostFixtureFile(resolve(root, 'host/web', name)));
  for (const name of ['ts-fetch.js', 'shape.js', 'uploads.js']) cpSync(resolve(root, 'host/web-js', name), resolve(dir, name));
  cpSync(resolve(dir, 'admission.js'), resolve(dir, 'landing.js'));
  try {
    const ts = await import(pathToFileURL(resolve(dir, 'ts-data.js')).href), tsf = await import(pathToFileURL(resolve(dir, 'ts-fetch.js')).href), data = { q: [] };
    ts.install(data);
    globalThis.exact.extensions = { call: async body => ({ origin: body.origin, synchronousOrigin: tsf.answering.call?.origin,
      fetch: await tsf.fetch('https://127.0.0.1/').then(() => 'sent', e => e.message) }) };
    const result = await data.tool('probe', {}, new Map(), 'tool');
    expect(result).toEqual({ before: 'NotAllowedError: person-required', after: 'NotAllowedError: person-required',
      module: { origin: 'tool', synchronousOrigin: 'tool', fetch: 'NotAllowedError: person-required' } });
    expect(sent).toBe(0); expect(tsf.answering.untraced.size).toBe(0);
    expect(() => data.tool('throws', {}, new Map(), 'tool')).toThrow('handler failed');
    expect(tsf.answering.untraced.size).toBe(0);
    await tsf.fetch('https://127.0.0.1/'); expect(sent).toBe(1);
    const spaces = await import(pathToFileURL(resolve(dir, 'address-space.js')).href);
    // Even a fetch implementation that returns a landing URL must pass the destination gate before its body reader runs.
    let read = false, redirect;
    const native = globalThis.fetch;
    globalThis.fetch = async (_url, init) => { redirect = init.redirect; return Object.defineProperty(new Response('private'), 'url', { value: 'https://127.0.0.1/' }); };
    const checked = await import(pathToFileURL(resolve(dir, 'landing.js')).href);
    await expect(checked.fetchWith({}, 'https://public.example/', {}, null, undefined, () => { read = true; }, 'tool')).rejects.toMatchObject({ kind: 'Refused', message: 'NotAllowedError: person-required' });
    expect(read).toBe(false); expect(redirect).toBe('error');
    spaces.setSpaceState('local', 'granted'); spaces.setSpaceState('loopback', 'granted');
    await checked.fetchWith({}, 'https://public.example/', {}, null, undefined, () => { read = true; }, 'tool');
    expect(read).toBe(true); expect(redirect).toBe('follow');
    globalThis.fetch = native;
  } finally {
    for (const [key, descriptor] of kept) descriptor ? Object.defineProperty(globalThis, key, descriptor) : delete globalThis[key];
    rmSync(dir, { recursive: true, force: true });
  }
});
