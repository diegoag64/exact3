import { assertBunVersion } from '../../../web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { resolve } from 'node:path';
import { writeFile } from 'node:fs/promises';
import { loadavg } from 'node:os';
const { chromium } = await import('../../../../tools/browser/launch.mjs');
import { Steps } from '../../../web/tests/steps.mjs';
const option = (key, fallback) => process.argv.includes(key) ? process.argv[process.argv.indexOf(key) + 1] : fallback;
const runs = Number(option('--runs', 5));
const selected = chromium({ needs: ['gpu'] });
assert(!selected.unavailable, selected.unavailable);
const root = resolve('game/trials/compare/browser');
const server = Bun.serve({ port: 0, fetch(request) {
  const path = new URL(request.url).pathname;
  if (path === '/favicon.ico') return new Response(null, { status: 204 });
  return new Response(path === '/' ? '<!doctype html><canvas width="1280" height="720"></canvas>' : Bun.file(root + path),
    { headers: { 'Cross-Origin-Opener-Policy': 'same-origin', 'Cross-Origin-Embedder-Policy': 'require-corp',
      'Content-Type': path.endsWith('.mjs') ? 'text/javascript' : 'text/html' } });
} });
const steps = new Steps(), readings = [];
try {
  for (let run = 0; run < runs; run++) {
    await steps.launch(selected.executable, `upload-${run}`);
    for (const main of run % 2 ? [true, false] : [false, true]) {
      const page = await steps.browser.newPage();
      await page.goto(`http://127.0.0.1:${server.port}/`);
      const load = loadavg()[0];
      const result = await page.evaluate(async ({ main, seed, middle, spritePoses }) => {
        const canvas = document.querySelector('canvas');
        if (main) return (await import('./upload.mjs')).uploads(canvas, { main, seed, middle, spritePoses });
        return new Promise((resolve, reject) => {
          const worker = new Worker('./upload.mjs', { type: 'module' });
          const timer = setTimeout(() => { worker.terminate(); reject(Error('upload watchdog')); }, 60000);
          worker.onmessage = ({ data }) => { clearTimeout(timer); worker.terminate(); data.error ? reject(Error(data.error)) : resolve(data); };
          worker.onerror = event => { clearTimeout(timer); worker.terminate(); reject(Error(event.message)); };
          const offscreen = canvas.transferControlToOffscreen();
          worker.postMessage({ canvas: offscreen, options: { seed, middle, spritePoses } }, [offscreen]);
        });
      }, { main, seed: option('--seed', ''), middle: process.argv.includes('--middle'), spritePoses: process.argv.includes('--sprite-poses') });
      readings.push({ run, main, load, ...result });
      console.log(JSON.stringify({ run, main, load, shared: result.shared, table: result.results.map(({ rows, ...row }) => row) }));
      await page.close();
    }
    await steps.close(`upload-${run}`);
    await writeFile(option('--output', '/tmp/upload-readings.json'), JSON.stringify(readings, null, 2));
  }
} finally { if (steps.child) await steps.close('cleanup'); server.stop(true); }
