import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';

const root = resolve(process.argv[2]);
const seed = process.argv[3] === 'seed';
const quality = 11;
const window = 22;

function measure(text) {
  return {
    bytes: Buffer.byteLength(text),
    brotli: brotliCompressSync(text, {
      params: {
        [constants.BROTLI_PARAM_QUALITY]: quality,
        [constants.BROTLI_PARAM_LGWIN]: window,
      },
    }).length,
  };
}

function read(dir, profile) {
  const html = readFileSync(resolve(root, dir, profile, 'first/index.html'), 'utf8');
  const blocks = kind => [...html.matchAll(new RegExp('<' + kind + '\\b[^>]*>([\\s\\S]*?)</' + kind + '>', 'g'))]
    .map(([, text]) => text).join('');
  const script = blocks('script') + (seed && dir === 'price-split' && profile === 'release'
    ? 'globalThis.splitByteSeed=true;' : '');
  return { document: measure(html), script: measure(script), style: measure(blocks('style')) };
}

const record = { path: '/first', compression: { quality, window }, profiles: {} };
for (const [profile, name] of [['dev', 'development'], ['release', 'release']]) {
  const baseline = read('price-unsplit', profile);
  const split = read('price-split', profile);
  const delta = Object.fromEntries(Object.keys(split).map(part => [part, {
    bytes: split[part].bytes - baseline[part].bytes,
    brotli: split[part].brotli - baseline[part].brotli,
  }]));
  record.profiles[name] = { baseline, split, delta, modalFixture: read('', profile) };
}
console.log(JSON.stringify(record, null, 2));
