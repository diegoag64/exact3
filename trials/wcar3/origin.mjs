import { createPrivateKey, createPublicKey, sign, createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { brotli, out } from './module.mjs';

export const trialRoute = (name, mode) => `/${name === 'home' ? 'caltrain' : name}/${mode}`;

const encoder = new TextEncoder();
const csp = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'; "
  + "worker-src blob:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'";

async function bundle(file) {
  const build = await Bun.build({
    entrypoints: [new URL(file, import.meta.url).pathname],
    target: 'browser', minify: true, format: 'esm',
  });
  if (!build.success || build.outputs.length !== 1) throw Error(build.logs.join('\n'));
  return new Uint8Array(await build.outputs[0].arrayBuffer());
}

export async function origin() {
  const files = new Map();
  function put(name, extension, media, content, dependencies = []) {
    const bytes = typeof content === 'string' ? encoder.encode(content) : content;
    const digest = createHash('sha256').update(bytes).digest();
    const path = '/objects/' + name + '-' + digest.toString('hex') + extension;
    files.set(path, { bytes, compressed: brotli(bytes), media });
    return { path, media, integrity: 'sha256-' + digest.toString('base64'), dependencies };
  }
  // A public seed makes the trial artifacts reproducible. Verification uses
  // the browser's actual Ed25519 implementation.
  const privateKey = createPrivateKey({
    key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.alloc(32, 23)]),
    format: 'der', type: 'pkcs8',
  });
  const publicKey = createPublicKey(privateKey);
  const key = Buffer.from(publicKey.export({ format: 'jwk' }).x, 'base64url').toString('base64');
  const [proxyBytes, workerBytes] = await Promise.all([bundle('./page.mjs'), bundle('./worker.mjs')]);
  const proxy = put('page', '.js', 'text/javascript', proxyBytes);
  const worker = put('worker', '.js', 'text/javascript', workerBytes, ['wasm']);
  const documents = new Map();
  const rows = {};
  for (const [name, module] of [['full', 'full'], ['size', 'size'], ['home', 'home'],
    ['probes', 'probes'], ['next', 'probes']]) {
    const wasm = put(name, '.wasm', 'application/wasm', readFileSync(out + module + '.wasm'));
    for (const mode of ['main', 'worker']) {
      const generation = name === 'next' ? 2 : 1;
      const bytes = Buffer.from(JSON.stringify({ generation, interface: 1, wasm,
        ...(mode === 'worker' ? { worker } : {}) }));
      const signature = sign(null, bytes, privateKey);
      const manifest = put('manifest', '.json', 'application/json', JSON.stringify({
        bytes: bytes.toString('base64'), signature: signature.toString('base64'),
      }));
      const html = '<!doctype html><html lang=en><meta charset=utf-8>'
        + '<meta name=viewport content="width=device-width,initial-scale=1"><title>Caltrain worker trial</title>'
        + `<main data-manifest="${manifest.path}" data-key="${key}" data-generation="${generation}">`
        + '<label>Search <input></label><output id=echo></output><output id=result></output></main>'
        + `<script type=module src="${proxy.path}" integrity="${proxy.integrity}"></script>`;
      const path = trialRoute(name, mode);
      documents.set(path, { bytes: encoder.encode(html), compressed: brotli(html), media: 'text/html' });
      const paths = { proxy: proxy.path, manifest: manifest.path, wasm: wasm.path,
        ...(mode === 'worker' ? { worker: worker.path } : {}) };
      rows[path] = { paths, bytes: Object.fromEntries([
        ['document', documents.get(path)],
        ...Object.entries(paths).map(([label, path]) => [label, files.get(path)]),
      ].map(([label, file]) => [label, { raw: file.bytes.length, brotli: file.compressed.length }])) };
    }
  }
  documents.set('/away', { bytes: encoder.encode('<title>Away</title><p>Away</p>'), media: 'text/html' });
  const server = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch(request) {
      const url = new URL(request.url);
      const blocked = url.pathname.endsWith('/blocked');
      const path = blocked ? url.pathname.slice(0, -8) : url.pathname;
      const file = files.get(path) ?? documents.get(path);
      if (!file) return new Response('Missing content', { status: 404 });
      const compressed = file.compressed && request.headers.get('accept-encoding')?.includes('br');
      const headers = {
        'Content-Type': file.media,
        'Content-Security-Policy': blocked ? csp.replace('worker-src blob:', "worker-src 'none'") : csp,
        'Cache-Control': files.has(path) ? 'public, max-age=31536000, immutable' : 'no-cache',
        'X-Content-Type-Options': 'nosniff', Vary: 'Accept-Encoding',
      };
      if (compressed) headers['Content-Encoding'] = 'br';
      return new Response(compressed ? file.compressed : file.bytes, { headers });
    },
  });
  return { server, rows, files, address: server.url.origin };
}
