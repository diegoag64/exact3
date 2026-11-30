// LLP 1196 D5b: Separated web pointer reachability (`elementsFromPoint`) vs
// independent rendered-pixel occlusion oracle (covering `pointer-events: none`
// opaque overlays and inactive-route paint-through).
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { tool } from '../../tools/browser/paths.mjs';

const root = resolve(import.meta.dir, '../..');

let browser;

beforeAll(async () => {
  browser = await suiteBrowser();
}, 60000);

afterAll(async () => {
  await browser?.close();
});

async function targetSamples(page, testId) {
  return page.evaluate((tid) => {
    const el = document.querySelector(`[data-testid="${tid}"]`);
    const r = el.getBoundingClientRect();
    const pts = [
      [r.left + r.width * 0.5, r.top + r.height * 0.5],
      [r.left + r.width * 0.25, r.top + r.height * 0.25],
      [r.left + r.width * 0.75, r.top + r.height * 0.75],
    ];
    return pts.map(([x, y]) => {
      const stack = document.elementsFromPoint(x, y);
      const top = stack[0];
      return {
        topTestId: top?.closest('[data-testid]')?.getAttribute('data-testid') ?? null,
        reachesTarget: top === el || el.contains(top),
      };
    });
  }, testId);
}

test('interactive sibling occlusion fails web elementsFromPoint pointer reachability', async () => {
  const page = await browser.newPage({ viewport: { width: 320, height: 240 } });
  try {
    await page.setContent(`
      <style>
        body { margin: 0; position: relative; width: 320px; height: 240px; }
        .btn { position: absolute; left: 40px; top: 40px; width: 120px; height: 48px; background: rgb(0, 122, 255); color: white; border: 0; }
        .cover { position: absolute; left: 30px; top: 30px; width: 140px; height: 68px; background: rgba(0, 0, 0, 0.5); }
      </style>
      <button class="btn" data-testid="target">Save</button>
    `);
    const clean = await targetSamples(page, 'target');
    expect(clean.every((s) => s.reachesTarget)).toBe(true);

    // Seed: cover visible button with an interactive sibling.
    await page.evaluate(() => {
      const cover = document.createElement('button');
      cover.className = 'cover';
      cover.setAttribute('data-testid', 'blocking-sibling');
      document.body.appendChild(cover);
    });
    const occluded = await targetSamples(page, 'target');
    expect(occluded.every((s) => !s.reachesTarget && s.topTestId === 'blocking-sibling')).toBe(true);
  } finally {
    await page.close();
  }
});

test('opaque pointer-events:none overlay bypasses elementsFromPoint but fails rendered-pixel oracle', async () => {
  const page = await browser.newPage({ viewport: { width: 320, height: 240 } });
  try {
    await page.setContent(`
      <style>
        body { margin: 0; position: relative; width: 320px; height: 240px; background: white; }
        .btn { position: absolute; left: 40px; top: 40px; width: 120px; height: 48px; background: rgb(0, 122, 255); color: white; border: 0; font: 16px sans-serif; }
        .ghost-cover { position: absolute; left: 36px; top: 36px; width: 128px; height: 56px; background: rgb(220, 38, 38); pointer-events: none; }
      </style>
      <button class="btn" data-testid="target">Action</button>
    `);
    const clip = { x: 40, y: 40, width: 120, height: 48 };
    const unoccludedPng = await page.screenshot({ clip });

    // Seed: place opaque `pointer-events: none` overlay over the button.
    await page.evaluate(() => {
      const ov = document.createElement('div');
      ov.className = 'ghost-cover';
      ov.setAttribute('data-testid', 'ghost-overlay');
      document.body.appendChild(ov);
    });

    // Pointer reachability (`elementsFromPoint`) STILL reaches `target` (demonstrating why it is pointer-only!).
    const pointerCheck = await targetSamples(page, 'target');
    expect(pointerCheck.every((s) => s.reachesTarget)).toBe(true);

    // Independent rendered-pixel oracle catches the opaque `pointer-events: none` occlusion!
    const occludedPng = await page.screenshot({ clip });
    expect(Buffer.compare(unoccludedPng, occludedPng)).not.toBe(0);
  } finally {
    await page.close();
  }
});

test('inactive route paint-through fails rendered-pixel oracle on web', async () => {
  const page = await browser.newPage({ viewport: { width: 320, height: 240 } });
  try {
    await page.setContent(`
      <style>
        body { margin: 0; position: relative; width: 320px; height: 240px; background: white; }
        .route { position: absolute; inset: 0; }
        .inactive { background: rgb(255, 230, 0); color: black; font: bold 24px sans-serif; padding: 24px; }
        .active-opaque { background: rgb(255, 255, 255); padding: 24px; }
        .active-transparent { background: transparent; padding: 24px; }
      </style>
      <div class="route inactive" data-testid="inactive-route">STALE ROUTE CONTENT</div>
      <div class="route active-opaque" data-testid="active-route">Active</div>
    `);
    const cleanPng = await page.screenshot();

    // Seed: leave inactive route visible through transparent active route (paint-through bug).
    await page.evaluate(() => {
      const active = document.querySelector('[data-testid="active-route"]');
      active.className = 'route active-transparent';
    });
    const paintThroughPng = await page.screenshot();
    expect(Buffer.compare(cleanPng, paintThroughPng)).not.toBe(0);
  } finally {
    await page.close();
  }
});

test('real built Contract app verifies elementsFromPoint and rendered-pixel occlusion oracles', async () => {
  const work = mkdtempSync(join(tmpdir(), 'exact-d5b-built-app-'));
  const publisher = tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
  const fs = await import('node:fs');
  const buildAndServe = (slug, contractSrc) => {
    const appDir = join(work, slug + '-app');
    const outDir = join(work, slug + '-out');
    fs.mkdirSync(appDir, { recursive: true });
    writeFileSync(
      join(appDir, 'app.json'),
      JSON.stringify({
        name: 'D5b',
        id: 'com.exact.test.d5b',
        app: { id: 'com.exact.test.d5b', name: 'D5b' },
      }),
    );
    writeFileSync(join(appDir, 'app.contract'), contractSrc);
    const built = Bun.spawnSync([publisher, '--static-web', 'build', appDir, '--out', outDir], {
      cwd: root,
    });
    expect(built.exitCode, built.stdout.toString() + built.stderr.toString()).toBe(0);
    return Bun.serve({
      hostname: '127.0.0.1',
      port: 0,
      async fetch(req) {
        const p = new URL(req.url).pathname;
        const file = Bun.file(join(outDir, p === '/' ? 'index.html' : p.slice(1)));
        return (await file.exists()) ? new Response(file) : new Response(null, { status: 404 });
      },
    });
  };
  let cleanSite, occSite;
  const page = await browser.newPage({ viewport: { width: 320, height: 240 } });
  try {
    const cleanSrc = `component App
  state count = 0
  action bump
    count = count + 1
  view
    column position="relative" width=300 height=200
      button press=bump position="absolute" left=20 top=20 width=120 height=48 background-color="#007aff" color="#ffffff" testId="target"
        text \`Count \${count}\`
`;
    const occSrc = `${cleanSrc}      button press=bump position="absolute" left=10 top=10 width=160 height=72 background-color="#dc2626" color="#ffffff" testId="cover"
        text "Blocking"
`;
    cleanSite = buildAndServe('clean', cleanSrc);
    occSite = buildAndServe('occluded', occSrc);

    // 1. Clean built Contract app: target is pointer-reachable; capture baseline pixels.
    await page.goto(cleanSite.url.href);
    await page.waitForSelector('[data-testid="target"]');
    const clean = await targetSamples(page, 'target');
    expect(clean.every((s) => s.reachesTarget)).toBe(true);
    const clip = { x: 20, y: 20, width: 120, height: 48 };
    const baselinePng = await page.screenshot({ clip });

    // 2. Occluded built Contract app: interactive sibling cover fails elementsFromPoint.
    await page.goto(occSite.url.href);
    await page.waitForSelector('[data-testid="cover"]');
    const blocked = await targetSamples(page, 'target');
    expect(blocked.every((s) => !s.reachesTarget && s.topTestId === 'cover')).toBe(true);

    // 3. Make the cover `pointer-events: none`: elementsFromPoint passes again,
    //    proving pointer-only checks miss opaque overlays, while rendered-pixel oracle catches it!
    await page.evaluate(() => {
      document.querySelector('[data-testid="cover"]').style.pointerEvents = 'none';
    });
    const ghostPointer = await targetSamples(page, 'target');
    expect(ghostPointer.every((s) => s.reachesTarget)).toBe(true);
    const ghostPng = await page.screenshot({ clip });
    expect(Buffer.compare(baselinePng, ghostPng)).not.toBe(0);
  } finally {
    await page.close();
    cleanSite?.stop(true);
    occSite?.stop(true);
    rmSync(work, { recursive: true, force: true });
  }
});
