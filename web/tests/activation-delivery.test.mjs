import { expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';
import { cdpBrowser } from '../../tools/browser/launch.mjs';
import { tool } from '../../tools/browser/paths.mjs';

const root = resolve(import.meta.dir, '../..');
const startup = join(root, 'apps/web-fixture/turn-startup/64');
const modes = ['inline', 'blocking', 'defer'];
const hint = '//# allFunctionsCalledOnLoad\n';
const rounds = 11;
const profile = Bun.TOML.parse(readFileSync(join(root, 'apps/web-fixture/bar.toml'), 'utf8')).profiles.mobile_lab;

function edit(source, anchor, replacement) {
  const pieces = source.split(anchor);
  expect(pieces.length, `unique fixture anchor ${anchor}`).toBe(2);
  return pieces.join(replacement);
}

function build(publisher, dir, out) {
  const result = Bun.spawnSync([publisher, '--static-web', 'build', dir, '--out', out], {cwd: root});
  expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
  return readFileSync(join(out, 'index.html'), 'utf8');
}

function fixture(publisher, dir, rows, routed) {
  const source = readFileSync(join(startup, 'app.contract'), 'utf8');
  const rowStart = '              column\n                button press=increment testId="activation-0"';
  expect(source.split(rowStart)).toHaveLength(2);
  const actions = Array.from({length: rows}, (_, i) => `  action row${i}\n    count = count + 1\n`).join('');
  const view = Array.from({length: rows}, (_, i) => [
    '              column',
    `                button press=row${i} testId="activation-${i}"`,
    '                  text `${count}`',
  ].join('\n')).join('\n');
  let program = edit(source.split(rowStart)[0], '  action refuse\n', actions + '  action refuse\n') + view + '\n';
  if (routed) {
    program = edit(program, '  tab search "/search"', '  tab search "/catalog/search"\n    results "/catalog/results/:term"');
    program = edit(program, '    if e.name == "search"', '    if e.name == "search" or e.name == "results"');
    const main = '  view\n    main navigationKey=`${top(nav).id}`';
    program = edit(program, main, '  action follow(url: string)\n    nav = go(nav, url)\n' + main + ' navigate=follow');
  }
  writeFileSync(join(dir, 'app.contract'), program);
  const manifest = JSON.parse(readFileSync(join(startup, 'app.json'), 'utf8'));
  writeFileSync(join(dir, 'app.json'), JSON.stringify({...manifest, web_activation: 'inline'}));
  const out = join(dir, 'publication');
  const html = build(publisher, dir, out);
  const match = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].at(-1);
  expect(match).toBeDefined();
  const body = match[1];
  const previous = process.env.EXACT_WEB_DEFER_PUBLISHER;
  let deferred;
  if (previous) {
    const out = join(dir, 'previous');
    writeFileSync(join(dir, 'app.json'), JSON.stringify(manifest));
    const html = build(previous, dir, out);
    const tag = /<script defer src="\/([^"]+)" integrity="([^"]+)"[\s\S]*?<\/script>/.exec(html);
    expect(!!tag, routed ? 'the routed control was excluded by its navigation handler' :
      'the startup control used the published deferred form').toBe(!routed);
    if (tag) deferred = {html, tag: tag[0], path: '/' + tag[1], integrity: tag[2],
      script: readFileSync(join(out, tag[1]), 'utf8')};
  }
  return {html, tag: match[0], body, deferred, bytes: Buffer.byteLength(body), rows};
}

const compress = body => brotliCompressSync(body, {params: {
  [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_LGWIN]: 22,
}});

function serve({html: document, tag, body, deferred}) {
  const publish = script => ({
    path: '/activation-' + createHash('sha256').update(script).digest('hex') + '.js',
    integrity: 'sha256-' + createHash('sha256').update(script).digest('base64'),
    body: compress(script),
  });
  const mark = '\n;performance.mark("activated");';
  const hinted = publish(hint + body + mark), unhinted = publish(body + mark);
  const defer = deferred ? publish(deferred.script + mark) : hinted;
  const assets = {inline: null, blocking: hinted, defer, unhinted};
  const documents = new Map();
  for (const mode of [...modes, 'unhinted']) {
    const asset = assets[mode];
    const attrs = asset ? `integrity="${asset.integrity}" crossorigin="anonymous"` : '';
    const source = mode === 'defer' && deferred ? deferred : {html: document, tag};
    const replacement = source === deferred
      ? edit(edit(source.tag, `src="${source.path}"`, `src="${asset.path}"`),
        `integrity="${source.integrity}"`, `integrity="${asset.integrity}"`)
      : mode === 'inline' ? `<script>${body}${mark}</script>` :
        `<script${mode === 'defer' ? ' defer' : ''} src="${asset.path}" ${attrs}></script>`;
    let html = edit(source.html, source.tag, replacement);
    if (mode === 'blocking' || mode === 'unhinted')
      html = edit(html, '</head>', `<link rel="preload" as="script" href="${asset.path}" ${attrs}></head>`);
    documents.set(mode, compress(html));
  }
  const htmlHeaders = {'content-type': 'text/html; charset=utf-8', 'content-encoding': 'br', 'cache-control': 'no-store'};
  const jsHeaders = {'content-type': 'text/javascript; charset=utf-8', 'content-encoding': 'br',
    'cache-control': 'public, max-age=31536000, immutable'};
  return Bun.serve({hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/') {
      const document = documents.get(request.headers.get('x-delivery-mode'));
      return document ? new Response(document, {headers: htmlHeaders}) : new Response(null, {status: 400});
    }
    const asset = Object.values(assets).find(asset => asset?.path === path);
    return asset ? new Response(asset.body, {headers: jsHeaders}) : new Response(null, {status: 404});
  }});
}

function observe() {
  const reading = {errors: [], tasks: []};
  globalThis.deliveryReading = reading;
  addEventListener('error', event => reading.errors.push(event.message ?? event.target.src), true);
  // Adoption can replace the baked element before either one has painted.
  const firstRow = new MutationObserver(() => {
    const row = document.querySelector('[data-testid="activation-0"] > div');
    if (row && !row.hasAttribute('elementtiming')) row.setAttribute('elementtiming', 'first-row');
  });
  firstRow.observe(document, {childList: true, subtree: true});
  for (const [type, record] of [
    ['paint', entry => { if (entry.name === 'first-contentful-paint') reading.fcp = entry.startTime; }],
    ['element', entry => { if (entry.identifier === 'first-row') reading.firstRow ??= entry.startTime; }],
    ['longtask', entry => reading.tasks.push([entry.startTime, entry.duration])],
  ]) new PerformanceObserver(list => list.getEntries().forEach(record)).observe({type, buffered: true});
  addEventListener('load', () => requestAnimationFrame(() => requestAnimationFrame(() => {
    firstRow.disconnect();
    reading.activation = performance.getEntriesByName('activated')[0]?.startTime;
    reading.live = [...document.querySelectorAll('[data-testid^="activation-"]')].filter(n => n.onclick).length;
    reading.scripts = performance.getEntriesByType('resource').filter(entry => entry.name.endsWith('.js'))
      .map(({name, transferSize}) => ({name, transferSize}));
  })), {once: true});
}

async function sample(chrome, url, mode, fixture, trace) {
  const {targetId, sessionId} = await chrome.page();
  const call = (method, args = {}) => chrome.cdp.send(method, args, sessionId);
  const events = [];
  let tracing = false, finishTrace;
  const complete = new Promise(resolve => { finishTrace = resolve; });
  const listen = event => {
    if (event.method === 'Tracing.dataCollected') events.push(...event.params.value);
    if (event.method === 'Tracing.tracingComplete') finishTrace();
  };
  if (trace) chrome.cdp.listeners.push(listen);
  try {
    await call('Page.enable');
    await call('Network.enable');
    await call('Performance.enable');
    await call('Network.setExtraHTTPHeaders', {headers: {'X-Delivery-Mode': mode}});
    await call('Emulation.setCPUThrottlingRate', {rate: profile.cpu_slowdown});
    await call('Emulation.setDeviceMetricsOverride', {width: profile.viewport[0], height: profile.viewport[1], deviceScaleFactor: 1, mobile: true});
    await call('Network.emulateNetworkConditions', {offline: false, latency: profile.rtt_ms,
      downloadThroughput: profile.down_kbps * 1000 / 8, uploadThroughput: profile.up_kbps * 1000 / 8, connectionType: 'cellular3g'});
    await call('Page.addScriptToEvaluateOnNewDocument', {source: `(${observe})()`});
    if (trace) {
      await chrome.cdp.send('Tracing.start', {categories: 'devtools.timeline,v8,disabled-by-default-v8.compile,disabled-by-default-devtools.timeline', transferMode: 'ReportEvents'});
      tracing = true;
    }
    expect((await call('Page.navigate', {url})).errorText).toBeUndefined();
    const deadline = Date.now() + 10000;
    let reading;
    do {
      const {result} = await call('Runtime.evaluate', {
        expression: 'globalThis.deliveryReading', returnByValue: true,
      });
      reading = result.value;
      if (reading?.live != null && reading.fcp != null && reading.firstRow != null) break;
      await Bun.sleep(20);
    } while (Date.now() < deadline);
    const where = reading?.firstRow != null ? url : JSON.stringify((await call('Runtime.evaluate', {
      expression: '({url:location.href, state:document.readyState, reading:globalThis.deliveryReading})', returnByValue: true,
    })).result.value);
    expect(reading?.live, where).toBe(fixture.rows);
    expect(reading.errors, where).toEqual([]);
    for (const metric of ['activation', 'fcp', 'firstRow'])
      expect(Number.isFinite(reading[metric]), `${metric} ${where}`).toBe(true);
    expect(reading.scripts.length, url).toBe(mode === 'inline' ? 0 : 1);
    const {metrics} = await call('Performance.getMetrics');
    reading.foreground = metrics.find(metric => metric.name === 'ScriptDuration').value * 1000;
    reading.tasks = reading.tasks.filter(([start]) => start <= Math.max(reading.activation, reading.firstRow));
    return {reading, events};
  } finally {
    if (tracing) {
      await chrome.cdp.send('Tracing.end');
      await complete;
    }
    if (trace) chrome.cdp.listeners.splice(chrome.cdp.listeners.indexOf(listen), 1);
    await chrome.cdp.send('Target.closeTarget', {targetId});
  }
}

function compilation(events, url) {
  const slice = event => event.ph === 'X' && event.args?.data?.url === url;
  const evaluation = events.find(event => event.name === 'EvaluateScript' && slice(event));
  expect(evaluation, `evaluation of ${url}`).toBeDefined();
  const stream = events.find(event => event.name === 'v8.parseOnBackground' && slice(event));
  const inside = (outer, inner) => outer && inner.ph === 'X' && inner.pid === outer.pid &&
    inner.tid === outer.tid && inner.ts >= outer.ts && inner.ts + inner.dur <= outer.ts + outer.dur;
  return {
    streams: Number(!!stream),
    workerCompiles: events.filter(event => event.name === 'V8.CompileIgnition' && inside(stream, event)).length,
    foregroundLazyParses: events.filter(event => event.name === 'V8.ParseFunction' && inside(evaluation, event)).length,
  };
}

const median = a => [...a].sort((a,b) => a-b)[Math.floor(a.length / 2)];

test('interleaved activation delivery under the mobile loading profile', async () => {
  const publisher = (process.env.EXACT_TEST_TOOLS === undefined && process.env.EXACT_WEB_STARTUP_PUBLISHER) ||
    tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
  const temp = mkdtempSync(join(tmpdir(), 'exact-delivery-'));
  const report = {};
  mkdirSync(join(root, 'target'), {recursive: true});
  try {
    for (const [name, rows, routed] of [['startup-129', 129, false], ['routed-320', 320, true]]) {
      const publication = fixture(publisher, mkdtempSync(join(temp, 'app-')), rows, routed);
      const server = serve(publication);
      try {
        const groups = Object.fromEntries(modes.map(mode => [mode, {cold: [], repeat: [], compile: []}]));
        for (let round = 0; round < rounds; round++) {
          for (let offset = 0; offset < modes.length; offset++) {
            const mode = modes[(round + offset) % modes.length];
            const chrome = await cdpBrowser({needs: ['perf']});
            try {
              const url = server.url.href;
              const cold = await sample(chrome, url, mode, publication, false);
              const repeat = await sample(chrome, url, mode, publication, false);
              groups[mode].cold.push(cold.reading);
              groups[mode].repeat.push(repeat.reading);
              expect(repeat.reading.scripts.every(script => script.transferSize === 0)).toBe(true);
            } finally { await chrome.close(); }
          }
        }
        for (const mode of [...modes, 'unhinted']) {
          const chrome = await cdpBrowser({needs: ['perf']});
          try {
            const version = await chrome.cdp.send('Browser.getVersion');
            const trace = await sample(chrome, server.url.href, mode, publication, true);
            writeFileSync(join(root, 'target', `delivery-${name}-${mode}-trace.json`), JSON.stringify(trace.events));
            (groups[mode] ??= {}).compile = compilation(trace.events, trace.reading.scripts[0]?.name ?? server.url.href);
            report.browser = version.product;
          } finally { await chrome.close(); }
        }
        const summary = {};
        for (const mode of ['blocking', 'defer', 'unhinted'])
          expect(groups[mode].compile.streams, `${name} ${mode} script stream`).toBe(1);
        for (const mode of modes) {
          summary[mode] = {};
          for (const visit of ['cold', 'repeat']) {
            const samples = groups[mode][visit];
            const timing = Object.fromEntries(['foreground', 'activation', 'fcp', 'firstRow']
              .map(metric => [metric, +median(samples.map(sample => sample[metric])).toFixed(1)]));
            summary[mode][visit] = {...timing, tasks: samples.flatMap(sample => sample.tasks.map(([, ms]) => ms))};
          }
        }
        const compile = groups.blocking.compile, unhinted = groups.unhinted.compile;
        const decision = {hint: compile.workerCompiles > unhinted.workerCompiles &&
          compile.foregroundLazyParses < unhinted.foregroundLazyParses};
        for (const visit of ['cold', 'repeat']) {
          decision[visit] = {
            foreground: summary.blocking[visit].foreground <= 1.2 * summary.defer[visit].foreground,
            firstRow: summary.blocking[visit].firstRow - summary.inline[visit].firstRow <= 1000 / 60,
          };
        }
        report[name] = {bytes: publication.bytes, publishedDefer: !!publication.deferred, summary, decision, samples: groups};
      } finally { server.stop(true); }
    }
    writeFileSync(join(root, 'target/activation-delivery-reading.json'), JSON.stringify(report, null, 2));
    console.info(JSON.stringify(Object.fromEntries(Object.entries(report).map(([name, result]) =>
      [name, result.summary ? {bytes: result.bytes, publishedDefer: result.publishedDefer, summary: result.summary, decision: result.decision,
        compile: Object.fromEntries(Object.entries(result.samples).map(([mode, group]) => [mode, group.compile]))} : result]
    )), null, 2));
  } finally { rmSync(temp, {recursive: true, force: true}); }
}, 360000);
