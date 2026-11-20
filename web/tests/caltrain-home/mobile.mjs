import { join } from 'node:path';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';
import { drawClock, mobileProfile, serve } from './support.mjs';

const publication = process.env.EXACT_CALTRAIN_SITE;
if (!publication) throw Error('Set EXACT_CALTRAIN_SITE to a Home test publication');
const modes = ['release', 'development'];
const tracing = process.env.EXACT_CALTRAIN_DRAW_TRACE === '1';
const variants = tracing ? ['worker'] : ['control', 'worker', 'page'];
const sites = (tracing ? ['release'] : modes).flatMap(mode => variants.map(variant => ({
  mode,
  variant,
  server: serve(join(publication, variant === 'worker' ? mode : `${variant}-${mode}`), true),
})));
const attempts = 41;
const browser = await suiteBrowser();

function traceDrawing() {
  const trace = globalThis.drawTrace = {frames:[]};
  const mark = (name, at = performance.now()) => { trace[name] ??= at; };
  const now = performance.timeOrigin;
  const raf = requestAnimationFrame;
  globalThis.requestAnimationFrame = callback => raf(at => {
    if (globalThis.firstBoardMs && !globalThis.firstMapMs) trace.frames.push(at);
    callback(at);
  });
  const originalFetch = fetch;
  globalThis.fetch = (input, options) => {
    if (!String(input).endsWith('.wasm')) return originalFetch(input, options);
    mark('moduleStart');
    return originalFetch(input, options).then(response => {
      mark('moduleHeaders');
      return response;
    });
  };
  const compile = WebAssembly.compileStreaming;
  WebAssembly.compileStreaming = input => {
    mark('compileStart');
    return compile(input).then(module => {
      mark('compileDone');
      return module;
    });
  };
  const PlatformBlob = Blob;
  globalThis.Blob = class extends PlatformBlob {
    constructor(parts, options) {
      const probe = `const realFetch = fetch;
fetch = (...args) => {
    postMessage({phase:'moduleStart', at: performance.timeOrigin + performance.now()});
    return realFetch(...args).then(response => {
        postMessage({phase:'moduleHeaders', at: performance.timeOrigin + performance.now()});
        return response;
    });
};
const instantiate = WebAssembly.instantiateStreaming;
WebAssembly.instantiateStreaming = (...args) => {
    postMessage({phase:'compileStart', at: performance.timeOrigin + performance.now()});
    return instantiate(...args).then(result => {
        postMessage({phase:'compileDone', at: performance.timeOrigin + performance.now()});
        return result;
    });
};`;
      super(options?.type === 'text/javascript' ? [probe, ...parts] : parts, options);
    }
  };
  const PlatformWorker = Worker;
  globalThis.Worker = class extends PlatformWorker {
    constructor(...args) {
      super(...args);
      mark('workerStart');
    }
    postMessage(data, options) {
      if (typeof data[0] === 'number') mark('submit');
      super.postMessage(data, options);
    }
    set onmessage(receive) {
      super.onmessage = event => {
        if (event.data?.phase) return mark(event.data.phase, event.data.at - now);
        if (event.data === true) mark('workerReady');
        receive(event);
      };
    }
  };
}

async function read({variant, server}) {
  const page = await browser.newPage({
    viewport: {width: 390, height: 844}, isMobile: true, deviceScaleFactor: 1,
  });
  try {
    await mobileProfile(page);
    await page.addInitScript(drawClock);
    if (tracing) await page.addInitScript(traceDrawing);
    await page.addInitScript(() => {
      const fill = CanvasRenderingContext2D.prototype.fillRect;
      let first = true;
      CanvasRenderingContext2D.prototype.fillRect = function (...args) {
        const result = fill.apply(this,args);
        if (this.canvas.parentElement?.dataset.testid !== 'line-map') return result;
        if (first) {
          first = false;
          if (globalThis.drawTrace) drawTrace.firstFill = performance.now();
          requestAnimationFrame(() => { globalThis.firstMapMs = performance.now(); });
        }
        if (globalThis.tickStart !== undefined && globalThis.tickDrawn === undefined)
          globalThis.tickDrawn = performance.now() - globalThis.tickStart;
        return result;
      };
      function firstBoard() {
        const board = document.querySelector('[data-testid="board-north"]');
        const rect = board?.getBoundingClientRect();
        if (rect?.width && rect.top < innerHeight && getComputedStyle(board).visibility === 'visible' &&
          board.querySelector('[data-testid^="countdown-mv-north"]')) {
          globalThis.firstBoardMs = performance.now();
        } else {
          requestAnimationFrame(firstBoard);
        }
      }
      requestAnimationFrame(firstBoard);
    });
    const response = await page.goto(server.url.href, {waitUntil:'load'});
    if (response.headers()['content-encoding'] !== 'br') throw Error('Expected Brotli HTML');
    const control = variant === 'control';
    await page.waitForFunction(control => globalThis.firstBoardMs > 0 && (control || globalThis.firstMapMs > 0),
      control, {timeout:5000});
    if (tracing) return await page.evaluate(() => ({
      board: firstBoardMs,
      map: firstMapMs,
      ...drawTrace,
      resources: performance.getEntriesByType('resource')
        .filter(entry => new URL(entry.name).pathname.includes('/drawers/'))
        .map(({name, startTime, responseStart, responseEnd}) =>
          ({file:new URL(name).pathname, startTime, responseStart, responseEnd})),
    }));
    if (control) return {board:await page.evaluate(() => firstBoardMs)};

    const turn = await page.evaluate(() => {
      globalThis.tickStart = performance.now();
      return tickDraw(1_680_000);
    });
    await page.waitForFunction(() => Number.isFinite(globalThis.tickDrawn), undefined, {timeout:5000});
    return await page.evaluate(turn => ({
      board:firstBoardMs,
      mapAfterBoard:firstMapMs-firstBoardMs,
      turn,
      firstFillAfterTick:tickDrawn,
    }), turn);
  } finally {
    await page.context().close();
  }
}

const summarize = values => {
  const sorted = values.toSorted((a,b) => a-b);
  return {min:sorted[0], p50:sorted[(sorted.length-1)/2], max:sorted.at(-1)};
};

async function measure() {
  const samples = Object.fromEntries(sites.map(({mode,variant}) => [`${mode}-${variant}`, []]));
  for (const site of sites) await read(site);
  for (let i = 0; i < attempts; i++) {
    const at = i % sites.length;
    const order = [...sites.slice(at),...sites.slice(0,at)];
    for (const site of order) samples[`${site.mode}-${site.variant}`].push(await read(site));
  }
  const summaries = Object.fromEntries(Object.entries(samples).map(([key, readings]) => [
    key, Object.fromEntries(Object.keys(readings[0]).map(metric => [
      metric, summarize(readings.map(reading => reading[metric])),
    ])),
  ]));
  const checks = modes.flatMap(mode => ['worker','page'].map(variant => {
    const control = summaries[`${mode}-control`].board;
    const median = summaries[`${mode}-${variant}`].board.p50;
    const delta = median-control.p50;
    return {mode, variant, delta, passed:Math.abs(delta) <= 3 && median >= control.min && median <= control.max};
  }));
  return {browser:browser.browser.version(), attempts, summaries, checks, samples};
}

try {
  const result = tracing ? await read(sites[0]) : await measure();
  console.log(JSON.stringify(result));
  if (result.checks?.some(check => check.variant === 'worker' && !check.passed)) process.exitCode = 1;
} finally {
  await browser.browser.close();
  for (const {server} of sites) server.stop(true);
}
