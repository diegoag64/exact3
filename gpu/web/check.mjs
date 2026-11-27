import { assertBunVersion } from '../../game/web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { readFile, writeFile } from 'node:fs/promises';
import { isAbsolute, relative, resolve, sep } from 'node:path';
import { qualify, adaptersIn } from './tests/qualification.mjs';
import { safariCheck } from './tests/safari.mjs';
import { chromium as chooseChromium, listenOn } from '../../tools/browser/launch.mjs';

import { Owner } from '../../game/scripts/check-owner.mjs';
import { connectedBrowser, ownedServer, runCommand, reportCleanup } from '../../game/scripts/check-resources.mjs';

const fix = process.argv.includes('--fix') ? process.argv[process.argv.indexOf('--fix') + 1] : '';
const seed = process.argv.includes('--seed') ? process.argv[process.argv.indexOf('--seed') + 1] : '';
const seeds = ['wrong-clear', 'worker-clear', 'out-of-order', 'replay', 'reply-truncated', 'stale-handle', 'lost-write', 'no-webgpu', 'whole-buffer', 'early-drop', 'idle-poll', 'recovery-consumed', 'live-recovery', 'detach-ignored', 'resize-ignored', 'lost-attachments'];
assert(!seed || seeds.includes(seed), `unknown seed ${seed}`);
export async function launchBrowser(executable, args, { owner = new Owner(), ...options } = {}) {
  return connectedBrowser(owner, executable, { ...options, args, name: options.name ?? 'browser' });
}
export async function check() {
  const owner = new Owner();
  let server, owned, browser;
  const run = (args, env = {}) => runCommand(owner, args, env);
  const outcome = await owner.run(async () => {
    await run([process.execPath, 'gpu/web/build.mjs']);
    await run([process.execPath, 'gpu/web/build.mjs', '--check']);
    await run(['cargo', 'test', '--manifest-path', 'gpu/Cargo.toml', '-p', 'exact-gpu-web-fixture', '--test', 'record', '--', '--nocapture'], { GPU_WEB_RECORD: resolve('gpu/web/dist') });
    server = await ownedServer(owner, () => createServer(async (req, res) => {
      const path = new URL(req.url, 'http://localhost').pathname;
      const root = resolve('gpu/web/dist'), file = resolve(root, '.' + path), within = relative(root, file);
      if (!within || within === '..' || within.startsWith(`..${sep}`) || isAbsolute(within)) { res.writeHead(403).end(); return; }
      try {
        const body = await readFile(file);
        res.setHeader('Content-Type', file.endsWith('.wasm') ? 'application/wasm' : file.endsWith('.mjs') || file.endsWith('.js') ? 'text/javascript' : file.endsWith('.html') ? 'text/html' : 'application/octet-stream');
        res.end(body);
      } catch { res.writeHead(404).end(); }
    }), server => listenOn(server, 0)).ready;
    await run(['cargo', 'test', '--manifest-path', 'gpu/Cargo.toml', '-p', 'exact-gpu-web', '--test', 'reply_codec'], { GPU_WEB_RECORD: resolve('gpu/web/dist') });
    const port = server.address().port; console.error(JSON.stringify({ step: 'server', port }));
    const origin = `http://127.0.0.1:${port}`;
    const report = { seed, screenshotTolerancePixels: 64, workLaw: 'written bytes = k; retained buffer = 1048576; k = 64, 65536', checks: [] };
    const choice = chooseChromium({ needs: ['gpu'] });
    if (choice.unavailable) throw Object.assign(Error(choice.unavailable), { notRun: true });
    owned = await launchBrowser(choice.executable, ['--enable-unsafe-webgpu'], { owner });
    browser = owned.browser;
    report.chromium = browser.version();
    const page = await browser.newPage({ viewport: { width: 800, height: 600 }, deviceScaleFactor: 1 });
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.exposeFunction('snapshotSurfaces', async (phase, sides) => {
      for (const [index, side] of sides.entries()) {
        const png = await page.locator(`#surface${index + 1}`).screenshot();
        await writeFile(`gpu/web/dist/${phase}-${index + 1}.png`, png);
        const result = await page.evaluate(async data => {
          const image = await createImageBitmap(new Blob([Uint8Array.from(atob(data), c => c.charCodeAt(0))], { type: 'image/png' }));
          const canvas = new OffscreenCanvas(image.width, image.height), ctx = canvas.getContext('2d'); ctx.drawImage(image, 0, 0);
          const bytes = ctx.getImageData(0, 0, image.width, image.height).data, counts = [0, 0, 0, 0];
          for (let i = 0; i < bytes.length; i += 4) {
            const [r,g,b,a] = bytes.subarray(i, i+4);
            counts[a !== 255 || b || (r && g) || ![0,255].includes(r) || ![0,255].includes(g) ? 3 : r ? 1 : g ? 2 : 0]++;
          }
          return { width: image.width, height: image.height, counts };
        }, png.toString('base64'));
        assert.equal(result.width, side); assert.equal(result.height, side); assert.equal(result.counts[3], 0);
        for (const [i, count] of [52736,9600,3200].entries()) assert(Math.abs(result.counts[i] - count * (side/256)**2) <= 64, `${phase} surface ${index+1}: ${result.counts}; allowance 64 pixels`);
        (report.surfaces ??= []).push({ phase, surface: index + 1, ...result });
      }
    });
    await page.goto(origin + '/check.html');
    const supported = await page.evaluate(async () => !!navigator.gpu && !!await navigator.gpu.requestAdapter());
    if (!supported) throw Object.assign(Error('WebGPU adapter unavailable in Chromium'), { notRun: true });
    await page.waitForFunction(() => !!window.runChecks);
    if (fix) {
      await page.waitForFunction(() => !!window.roundChecks);
      report.round = await page.evaluate(({fix,seed}) => window.roundChecks(fix === 'all' ? '' : fix, seed), {fix,seed});
      if (report.round.measurement) report.classification = qualify(adaptersIn(report.round), undefined, process.argv.includes('--allow-software'));
      console.log(JSON.stringify(report, null, 2));
    } else {
    Object.assign(report, await page.evaluate(seed => window.runChecks(seed), seed));
    report.classification = qualify(adaptersIn(report), undefined, process.argv.includes('--allow-software'));
    report.round = await page.evaluate(seed => window.roundChecks('', seed), seed);
    qualify(adaptersIn(report.round), undefined, process.argv.includes('--allow-software'));
    const png = await page.locator('#worker').screenshot();
    await writeFile('gpu/web/dist/worker.png', png);
    const counts = await page.evaluate(async data => {
      const image = await createImageBitmap(new Blob([Uint8Array.from(atob(data), c => c.charCodeAt(0))], { type: 'image/png' }));
      const canvas = new OffscreenCanvas(image.width, image.height), ctx = canvas.getContext('2d');
      ctx.drawImage(image, 0, 0);
      return window.pixelCounts(ctx.getImageData(0, 0, image.width, image.height).data);
    }, png.toString('base64'));
    for (const [i, n] of [52736, 9600, 3200].entries()) assert(Math.abs(counts[i] - n) <= 64, `worker screenshot ${counts}; tolerance 64 pixels per colour`);
    report.screenshot = counts;
    if (!seed) {
      const measurements = {};
      for (const mode of ['page', 'worker']) {
        const samples = [];
        for (let i = 0; i < 30; i++) {
          const sample = await browser.newPage({ viewport: { width: 800, height: 600 }, deviceScaleFactor: 1 });
          try {
            await sample.goto(origin + '/check.html');
            await sample.waitForFunction(() => !!window.measure);
            samples.push(await sample.evaluate(mode => window.measure(mode), mode));
          } finally { await sample.close(); }
        }
        const median = values => {
          assert.equal(values.length, 30);
          assert(values.every(Number.isFinite), 'finite timing samples');
          values.sort((a, b) => a - b); return (values[14] + values[15]) / 2;
        };
        measurements[mode] = { samples: samples.length, navigationToReadbackMs: median(samples.map(s => s.navigation)), acceptanceSubmitMs: median(samples.map(s => s.submitMs)) };
        console.log(JSON.stringify({ measurement: mode, ...measurements[mode] }));
      }
      report.timings = measurements;
    }
    await owned.close(); owned = undefined; browser = undefined;
    owned = await launchBrowser(choice.executable, ['--disable-gpu', '--disable-software-rasterizer'], { owner }); browser = owned.browser;
    const disabled = await browser.newPage();
    await disabled.goto(origin + '/disabled.html');
    await disabled.waitForFunction(() => !!window.checkDisabled);
    report.noWebGPU = await disabled.evaluate(seed => window.checkDisabled(seed), seed);
    report.checks.push('6 no WebGPU');
    assert.deepEqual(errors, [], 'no exceptions escape the module boundary');
    report.safari = seed ? { status: 'not run', reason: 'seed run targets Chromium' } : await safariCheck(origin, owner);
    report.classification = qualify(adaptersIn(report), report.safari, process.argv.includes('--allow-software'));
    await writeFile('gpu/web/dist/results.json', JSON.stringify(report, null, 2));
    console.log(JSON.stringify(report, null, 2));
    }
  });
  reportCleanup(outcome);
  return outcome.status;
}

if (import.meta.main) process.exit(await check());
