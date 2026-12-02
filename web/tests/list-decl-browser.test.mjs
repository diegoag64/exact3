import { beforeAll, afterAll, test, expect } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';

const root = resolve(import.meta.dir, '../..');
const engine = process.env.EXACT_LIST_DECL_BROWSER || 'chromium';
let browser, server, temp, docs = {}, currentHtml = '', rowCount = 0, noStoreDoc = false;

function replaceOnce(s, a, b) {
  if (s.split(a).length !== 2) throw Error('anchor must match once: ' + a);
  return s.replace(a, b);
}

function makeRows(n) {
  return Array.from({ length: n }, (_, i) => ({
    id: String(i),
    order: i,
    code: 'ROW-' + String(i).padStart(4, '0'),
    title: `Catalog item ${i}`,
    owner: 'Ops',
    category: 'Tools',
    status: 'Ready',
    amount: `$${10 + (i % 90)}.00`,
    tall: i % 4 === 0,
  }));
}

function median(xs) {
  const sorted = [...xs].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

const frames = (page, count = 4) =>
  page.evaluate(
    n => new Promise(res => { const f = k => k <= 0 ? res() : requestAnimationFrame(() => f(k - 1)); f(n); }),
    count
  );

beforeAll(async () => {
  temp = mkdtempSync(resolve(tmpdir(), 'exact-list-decl-'));
  const proc = Bun.spawn(
    [
      'cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'list_decl',
      'export_publications_for_browser_suite', '--', '--exact', '--ignored', '--nocapture',
    ],
    {
      cwd: root,
      env: { ...process.env, CARGO_INCREMENTAL: '0', CARGO_BUILD_JOBS: '8', EXACT_LIST_DECL_OUT: temp },
      stdout: 'inherit',
      stderr: 'inherit',
    }
  );
  expect(await proc.exited).toBe(0);
  for (const name of [
    'long-list-release.html',
    'long-list-dev.html',
    'control-release.html',
    'control-dev.html',
    'wrong-decl-release.html',
  ]) {
    docs[name] = readFileSync(resolve(temp, name), 'utf8');
  }
  let navSeq = 0, rowsSeq = 0;
  server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(req) {
      const url = new URL(req.url);
      if (url.pathname === '/rows') {
        const n = Number(url.searchParams.get('n') ?? rowCount);
        rowsSeq = navSeq;
        return Response.json(makeRows(n), { headers: { 'cache-control': 'no-store' } });
      }
      if (url.pathname === '/hold-load.svg') {
        const target = navSeq;
        const start = Date.now();
        while (rowsSeq < target && Date.now() - start < 2000) {
          await Bun.sleep(15);
        }
        await Bun.sleep(250);
        return new Response('<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>', {
          headers: { 'content-type': 'image/svg+xml', 'cache-control': 'no-store' },
        });
      }
      if (url.pathname.startsWith('/detail/')) {
        return new Response('<!doctype html><html><body><h1 data-testid="detail">Detail</h1></body></html>', {
          headers: { 'content-type': 'text/html' },
        });
      }
      navSeq += 1;
      const headers = { 'content-type': 'text/html' };
      if (noStoreDoc) headers['cache-control'] = 'no-store';
      const body = currentHtml.replace('/hold-load.svg', `/hold-load.svg?n=${navSeq}`);
      return new Response(body, { headers });
    },
  });
  browser = await suiteBrowser(
    engine,
    engine === 'chromium'
      ? { needs: ['bfcache'], ignoreDefaultArgs: ['--disable-back-forward-cache'] }
      : {}
  );
}, 120000);

afterAll(async () => {
  await browser?.close();
  server?.stop(true);
  if (temp) rmSync(temp, { recursive: true, force: true });
});

async function open(html, n, urlAnchor = 'https://long-list.example/rows', initScript = null, opts = {}) {
  rowCount = n;
  noStoreDoc = !!opts.noStore;
  currentHtml = replaceOnce(html, urlAnchor, `${server.url.origin}/rows?n=${n}`);
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  if (initScript) await page.addInitScript(initScript);
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  await page.goto(server.url.href, { waitUntil: 'load' });
  await page.waitForFunction(
    expected => document.querySelectorAll('[data-testid^="row-"]').length === expected,
    n,
    { timeout: 25000 }
  );
  await frames(page, 4);
  return { context, page, errors };
}

for (const mode of ['release', 'dev']) {
  test(`${engine} ${mode}: declared rows carry content-visibility:auto and contain-intrinsic-height:auto 36px while control stays default`, async () => {
    for (const [label, key, expectedCv, expectedCih] of [
      ['declared', `long-list-${mode}.html`, 'auto', 'auto 36px'],
      ['control', `control-${mode}.html`, 'visible', 'none'],
    ]) {
      const { context, page, errors } = await open(docs[key], 1000);
      try {
        const res = await page.evaluate(() => {
          const r0 = getComputedStyle(document.getElementById('row-0'));
          const r950 = getComputedStyle(document.getElementById('row-950'));
          return {
            cv0: r0.contentVisibility,
            cih0: r0.containIntrinsicHeight,
            cv950: r950.contentVisibility,
            cih950: r950.containIntrinsicHeight,
          };
        });
        expect(errors).toEqual([]);
        expect(res.cv0, `${label} row-0 content-visibility`).toBe(expectedCv);
        expect(res.cv950, `${label} row-950 content-visibility`).toBe(expectedCv);
        expect(res.cih0, `${label} row-0 contain-intrinsic-height`).toBe(expectedCih);
        expect(res.cih950, `${label} row-950 contain-intrinsic-height`).toBe(expectedCih);
      } finally {
        await context.close();
      }
    }
  }, 60000);
}

test(`${engine}: 1,000-row Back (bfcache + reload), find-in-page, and accessibility tree match control`, async () => {
  const report = { engine };

  // 1. Accessibility tree row count through the engine's own protocol only.
  // Engines without a protocol reader are reported "accessibility tree not read
  // through the engine" and nothing is asserted about them.
  if (engine === 'chromium') {
    async function countAxRows(html) {
      const { context, page, errors } = await open(html, 1000);
      try {
        const cdp = await context.newCDPSession(page);
        const { nodes } = await cdp.send('Accessibility.getFullAXTree');
        const listLinks = nodes.filter(
          n => n.role?.value === 'link' && !n.ignored && n.name?.value !== 'Jump 950'
        );
        const cdpNamed = listLinks.filter(n => String(n.name?.value || '').includes('Catalog item ')).length;
        // Focusing an off-screen row unlocks its AX subtree name in Chromium.
        await page.evaluate(() => document.getElementById('row-950')?.focus());
        await frames(page, 4);
        const after = await cdp.send('Accessibility.getFullAXTree');
        const row950Named = after.nodes.some(
          n => n.role?.value === 'link' && !n.ignored && String(n.name?.value || '').includes('Catalog item 950')
        );
        await cdp.detach();
        expect(errors).toEqual([]);
        return { rows: listLinks.length, cdpNamedBeforeScroll: cdpNamed, row950NamedOnFocus: row950Named };
      } finally {
        await context.close();
      }
    }
    const controlAx = await countAxRows(docs['control-release.html']);
    const declaredAx = await countAxRows(docs['long-list-release.html']);
    report.axRows = { status: 'read through engine protocol (CDP)', control: controlAx, declared: declaredAx };
    expect(controlAx.rows).toBe(1000);
    expect(declaredAx.rows).toBe(controlAx.rows);
    expect(declaredAx.row950NamedOnFocus).toBe(true);
  } else {
    report.axRows = { status: 'accessibility tree not read through the engine' };
    console.info(`${engine}: accessibility tree not read through the engine`);
  }

  // 2. Find-in-page reaches row 950 where offered; report "not offered" otherwise, never passed.
  async function runFind(html) {
    const { context, page, errors } = await open(html, 1000);
    try {
      const start = await page.evaluate(() => {
        window.scrollTo(0, 0);
        if (typeof window.find !== 'function') return { offered: false };
        const found = window.find('Catalog item 950');
        const anchor = window.getSelection()?.anchorNode;
        const anchorRow = (anchor?.nodeType === 1 ? anchor : anchor?.parentElement)?.closest('[data-testid^="row-"]')?.id || null;
        return { offered: true, found, anchorRow };
      });
      await frames(page, 4);
      const out = await page.evaluate(s => {
        const y = Math.round(window.scrollY);
        window.getSelection()?.removeAllRanges();
        return { ...s, y };
      }, start);
      expect(errors).toEqual([]);
      return out;
    } finally {
      await context.close();
    }
  }
  const findControl = await runFind(docs['control-release.html']);
  const findDeclared = await runFind(docs['long-list-release.html']);
  if (findDeclared.offered) {
    report.find = { status: 'offered', control: findControl, declared: findDeclared };
    expect(findControl.found).toBe(true);
    expect(findControl.anchorRow).toBe('row-950');
    expect(findDeclared.found).toBe(true);
    expect(findDeclared.anchorRow).toBe('row-950');
    expect(findDeclared.y).toBeGreaterThan(10000);
  } else {
    report.find = { status: 'not offered' };
  }

  // 3. Back after following row 800's link, bfcache AND reload, compared against control.
  async function runBack(html, mode) {
    const variantHtml = mode === 'reload'
      ? replaceOnce(
          html,
          '</body>',
          '<img src="/hold-load.svg" width="1" height="1" alt=""><script>addEventListener("unload",()=>{});</script></body>'
        )
      : html;
    const { context, page, errors } = await open(
      variantHtml,
      1000,
      'https://long-list.example/rows',
      () => {
        window.__persisted = null;
        window.addEventListener('pageshow', e => { window.__persisted = e.persisted; });
      },
      { noStore: mode === 'reload' }
    );
    try {
      await page.evaluate(() => {
        const el = document.getElementById('row-800');
        el.scrollIntoView({ block: 'center' });
        el.focus();
      });
      await frames(page, 4);
      const before = await page.evaluate(() => ({
        y: Math.round(window.scrollY),
        active: document.activeElement?.id || document.activeElement?.tagName,
      }));
      await Promise.all([
        page.waitForURL('**/detail/800'),
        page.click('#row-800'),
      ]);
      await page.waitForSelector('[data-testid="detail"]');
      await page.goBack({ waitUntil: mode === 'reload' ? 'load' : 'commit' });
      await page.waitForFunction(
        () => document.querySelectorAll('[data-testid^="row-"]').length === 1000,
        null,
        { timeout: 25000 }
      );
      await frames(page, 8);
      const after = await page.evaluate(() => ({
        y: Math.round(window.scrollY),
        active: document.activeElement?.id || document.activeElement?.tagName,
        persisted: window.__persisted,
      }));
      expect(errors).toEqual([]);
      return { before, after, delta: after.y - before.y };
    } finally {
      await context.close();
    }
  }

  for (const mode of ['bfcache', 'reload']) {
    const control = await runBack(docs['control-release.html'], mode);
    const declared = await runBack(docs['long-list-release.html'], mode);
    const diffPx = declared.after.y - control.after.y;
    if (mode === 'bfcache') {
      if (control.after.persisted === true || declared.after.persisted === true) {
        expect(control.after.persisted, `${engine} back_bfcache: control pageshow.persisted`).toBe(true);
        expect(declared.after.persisted, `${engine} back_bfcache: declared pageshow.persisted`).toBe(true);
        expect(control.after.y, `${engine} back_bfcache: control actually restored scroll`).toBeGreaterThan(20000);
        expect(declared.after.y, `${engine} back_bfcache: declared actually restored scroll`).toBeGreaterThan(20000);
        expect(Math.abs(diffPx), `${engine} back_bfcache: scrollY diff ${diffPx}px (declared=${declared.after.y}, control=${control.after.y})`).toBeLessThanOrEqual(2);
        expect(declared.after.active, `${engine} back_bfcache: activeElement`).toBe(control.after.active);
        report.back_bfcache = { status: 'exercised', control, declared, diffPx };
      } else {
        if (engine === 'chromium') {
          throw new Error(
            `chromium back_bfcache: expected pageshow.persisted === true on both pages, got control=${control.after.persisted}, declared=${declared.after.persisted}`
          );
        }
        report.back_bfcache = { status: 'not exercised', control, declared };
        console.info(
          `${engine} back_bfcache: not exercised (pageshow.persisted: control=${control.after.persisted}, declared=${declared.after.persisted})`
        );
      }
    } else {
      report.back_reload = { status: 'exercised', control, declared, diffPx };
      expect(control.after.persisted, `${engine} back_reload: control bypassed bfcache`).toBe(false);
      expect(declared.after.persisted, `${engine} back_reload: declared bypassed bfcache`).toBe(false);
      expect(control.after.y, `${engine} back_reload: control actually restored scroll`).toBeGreaterThan(20000);
      expect(declared.after.y, `${engine} back_reload: declared actually restored scroll`).toBeGreaterThan(20000);
      expect(Math.abs(diffPx), `${engine} back_reload: scrollY diff ${diffPx}px (declared=${declared.after.y}, control=${control.after.y})`).toBeLessThanOrEqual(2);
      expect(declared.after.active, `${engine} back_reload: activeElement`).toBe(control.after.active);
    }
  }

  console.info('LIST_DECL_MATRIX=' + JSON.stringify(report));
}, 120000);

if (engine === 'chromium') {
  test('chromium: 1,000-row laid-out row count (contentvisibilityautostatechange) and 4x-throttle timing reading', async () => {
    // 1. Assert laid-out row count via `contentvisibilityautostatechange` skipped state
    // (never assert timing on a shared machine).
    async function measureLaidOutRows(html) {
      const { context, page, errors } = await open(
        html,
        1000,
        'https://long-list.example/rows',
        () => {
          window.__cvSkipped = new Map();
          const attach = el => {
            if (el.nodeType === 1 && el.dataset?.testid?.startsWith('row-') && !el.__cvHooked) {
              el.__cvHooked = true;
              el.addEventListener('contentvisibilityautostatechange', e => {
                window.__cvSkipped.set(el.id, e.skipped);
              });
            }
          };
          new MutationObserver(muts => {
            for (const m of muts) {
              for (const n of m.addedNodes) {
                attach(n);
                n.querySelectorAll?.('[data-testid^="row-"]').forEach(attach);
              }
            }
          }).observe(document, { childList: true, subtree: true });
        }
      );
      try {
        await frames(page, 4);
        const before = await page.evaluate(() => {
          const totalRows = document.querySelectorAll('[data-testid^="row-"]').length;
          const skippedRows = [...window.__cvSkipped.values()].filter(Boolean).length;
          return {
            totalRows,
            skippedRows,
            laidOutRows: totalRows - skippedRows,
            row950SkippedBeforeScroll: window.__cvSkipped.get('row-950') === true,
          };
        });
        await page.evaluate(() => document.getElementById('row-950')?.scrollIntoView({ block: 'center' }));
        await frames(page, 4);
        const row950SkippedAfterScroll = await page.evaluate(
          () => window.__cvSkipped.get('row-950') === true
        );
        expect(errors).toEqual([]);
        return { ...before, row950SkippedAfterScroll };
      } finally {
        await context.close();
      }
    }

    const controlRows = await measureLaidOutRows(docs['control-release.html']);
    const declaredRows = await measureLaidOutRows(docs['long-list-release.html']);
    console.info(
      'LIST_DECL_LAYOUT_COUNTS=' +
        JSON.stringify({
          engine: 'chromium',
          counter: 'contentvisibilityautostatechange',
          control: controlRows,
          declared: declaredRows,
        })
    );
    expect(controlRows.totalRows).toBe(1000);
    expect(controlRows.skippedRows).toBe(0);
    expect(controlRows.laidOutRows).toBe(1000);
    expect(declaredRows.totalRows).toBe(1000);
    expect(declaredRows.skippedRows).toBeGreaterThan(0);
    expect(declaredRows.laidOutRows).toBeLessThan(controlRows.laidOutRows);
    expect(declaredRows.row950SkippedBeforeScroll).toBe(true);
    expect(declaredRows.row950SkippedAfterScroll).toBe(false);

    // 2. Timing reading only (median of 7 alternating pairs at 4x CPU throttle; no time assertion).
    const samples = { control: [], declared: [] };

    async function measureOnce(kind) {
      const html = kind === 'control' ? docs['control-release.html'] : docs['long-list-release.html'];
      rowCount = 1000;
      currentHtml = replaceOnce(html, 'https://long-list.example/rows', `${server.url.origin}/rows?n=1000`);
      const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
      const page = await context.newPage();
      const cdp = await context.newCDPSession(page);
      try {
        await cdp.send('Performance.enable');
        await cdp.send('Emulation.setCPUThrottlingRate', { rate: 4 });
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        const t0 = performance.now();
        await page.goto(server.url.href, { waitUntil: 'load' });
        await page.waitForFunction(
          () => document.querySelectorAll('[data-testid^="row-"]').length === 1000,
          null,
          { timeout: 30000 }
        );
        await frames(page, 2);
        const wallMs = performance.now() - t0;
        const { metrics } = await cdp.send('Performance.getMetrics');
        const byName = Object.fromEntries(metrics.map(m => [m.name, m.value]));
        expect(errors).toEqual([]);
        return {
          layoutMs: +(byName.LayoutDuration * 1000).toFixed(2),
          recalcStyleMs: +(byName.RecalcStyleDuration * 1000).toFixed(2),
          layoutPlusStyleMs: +((byName.LayoutDuration + byName.RecalcStyleDuration) * 1000).toFixed(2),
          taskMs: +(byName.TaskDuration * 1000).toFixed(2),
          wallMs: +wallMs.toFixed(2),
          layoutCount: byName.LayoutCount,
        };
      } finally {
        await cdp.detach();
        await context.close();
      }
    }

    // One warmup pair outside the 7 recorded pairs.
    await measureOnce('control');
    await measureOnce('declared');

    for (let i = 0; i < 7; i++) {
      const order = i % 2 === 0 ? ['control', 'declared'] : ['declared', 'control'];
      for (const kind of order) {
        samples[kind].push(await measureOnce(kind));
      }
    }

    const summarize = list => ({
      layoutMs: +median(list.map(x => x.layoutMs)).toFixed(2),
      recalcStyleMs: +median(list.map(x => x.recalcStyleMs)).toFixed(2),
      layoutPlusStyleMs: +median(list.map(x => x.layoutPlusStyleMs)).toFixed(2),
      taskMs: +median(list.map(x => x.taskMs)).toFixed(2),
      wallMs: +median(list.map(x => x.wallMs)).toFixed(2),
      runs: list,
    });
    const timing = {
      engine: 'chromium',
      rows: 1000,
      cpuThrottle: 4,
      pairs: 7,
      control: summarize(samples.control),
      declared: summarize(samples.declared),
    };
    console.info('LIST_DECL_TIMING=' + JSON.stringify(timing));
  }, 180000);
}

test(`${engine}: wrong declaration reading (36px declared, every 4th row 72px), Back after reload`, async () => {
  const wrongHtml = replaceOnce(
    docs['wrong-decl-release.html'],
    '</body>',
    '<img src="/hold-load.svg" width="1" height="1" alt=""><script>addEventListener("unload",()=>{});</script></body>'
  );
  const { context, page, errors } = await open(
    wrongHtml,
    1000,
    'https://wrong-decl.example/rows',
    null,
    { noStore: true }
  );
  try {
    const shBefore = await page.evaluate(() => document.documentElement.scrollHeight);
    await page.evaluate(async () => {
      for (let i = 0; i < 1000; i += 20) {
        document.getElementById('row-' + i)?.scrollIntoView();
        await new Promise(r => requestAnimationFrame(r));
      }
      document.getElementById('row-999')?.scrollIntoView();
      await new Promise(r => requestAnimationFrame(r));
    });
    await frames(page, 3);
    const shAfter = await page.evaluate(() => document.documentElement.scrollHeight);

    await page.evaluate(() => {
      const el = document.getElementById('row-800');
      el.scrollIntoView({ block: 'center' });
      el.focus();
    });
    await frames(page, 4);
    const before = await page.evaluate(() => ({
      y: Math.round(window.scrollY),
      row800Top: Math.round(document.getElementById('row-800').getBoundingClientRect().top),
    }));
    await Promise.all([
      page.waitForURL('**/detail/800'),
      page.click('#row-800'),
    ]);
    await page.waitForSelector('[data-testid="detail"]');
    await page.goBack({ waitUntil: 'load' });
    await page.waitForFunction(
      () => document.querySelectorAll('[data-testid^="row-"]').length === 1000,
      null,
      { timeout: 25000 }
    );
    await frames(page, 8);
    const after = await page.evaluate(() => {
      const r800 = document.getElementById('row-800');
      return {
        y: Math.round(window.scrollY),
        row800Top: Math.round(r800.getBoundingClientRect().top),
        centerRow: document.elementFromPoint(640, 400)?.closest('[data-testid^="row-"]')?.id || null,
      };
    });
    expect(errors).toEqual([]);
    console.info('LIST_DECL_WRONG_DECL=' + JSON.stringify({
      engine,
      scrollHeightBefore: shBefore,
      scrollHeightAfter: shAfter,
      scrollHeightDelta: shAfter - shBefore,
      backReloadBeforeY: before.y,
      backReloadAfterY: after.y,
      backReloadScrollYDeltaPx: after.y - before.y,
      backReloadRow800ShiftPx: before.row800Top - after.row800Top,
      backReloadCenterRow: after.centerRow,
    }));
  } finally {
    await context.close();
  }
}, 90000);
