import { afterAll, beforeAll, expect, test } from 'bun:test';
import { createServer } from 'node:http';
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { tool } from '../../tools/browser/paths.mjs';
import { publication } from './routes-publication.mjs';

const root = resolve(import.meta.dir, '../..');
const startup = join(root, 'apps/web-fixture/turn-startup/64');
const draft = join(root, 'apps/web-fixture/draft/app.contract');
const contentType = 'text/html; charset=utf-8';
let publisher, browser, temp, plain, route, routeCounter, newer, reference, small;

function edit(source, anchor, replacement) {
  const parts = source.split(anchor);
  expect(parts.length, `unique fixture anchor ${anchor}`).toBe(2);
  return parts.join(replacement);
}

function build(name, source, forceInline = false) {
  const app = mkdtempSync(join(temp, name));
  const config = JSON.parse(readFileSync(join(startup, 'app.json'), 'utf8'));
  if (forceInline) config.web_activation = 'inline';
  writeFileSync(join(app, 'app.json'), JSON.stringify(config));
  writeFileSync(join(app, 'app.contract'), source);
  const out = join(app, 'release');
  const run = Bun.spawnSync([publisher, '--static-web', 'build', app, '--out', out], {cwd: root});
  const message = run.stdout.toString() + run.stderr.toString();
  return {out, run, message};
}

function publicationFixture(result) {
  expect(result.run.exitCode, result.message).toBe(0);
  const html = readFileSync(join(result.out, 'index.html'), 'utf8');
  const base = readdirSync(result.out).find(name => /^activation(?:-\d+)?\.json$/.test(name));
  const manifest = base ? JSON.parse(readFileSync(join(result.out, base), 'utf8')) : null;
  const name = manifest?.documents['index.html'];
  return {out: result.out, html, manifest, name, base};
}

function large(source, rows, row = i => `      button press=trial${i} testId="site-${i}"\n        text \`\${count}\`\n`, anchor = '  view\n') {
  const actions = Array.from({length: rows}, (_, i) => `  action trial${i}\n    count = count + 1\n`).join('');
  const view = Array.from({length: rows}, (_, i) => row(i)).join('');
  return edit(source, anchor, actions + anchor) + view;
}

beforeAll(async () => {
  publisher = (process.env.EXACT_TEST_TOOLS === undefined && process.env.EXACT_WEB_STARTUP_PUBLISHER) ||
    tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
  temp = mkdtempSync(join(tmpdir(), 'exact-activation-publication-'));
  let base = readFileSync(draft, 'utf8');
  base = edit(base, '      row\n', [
    '      link href="#cart" testId="underlay" position="absolute" top=300 left=0 width=120 height=40',
    '        text "Cart"',
    '      button press=add(2) testId="cover" position="absolute" top=300 left=0 width=120 height=40',
    '        text "Cover"',
    '      button press=add(5) inert=true testId="inert"',
    '        text "Inert"',
    '      row', '',
  ].join('\n'));
  plain = publicationFixture(build('plain-', large(base, 160)));
  reference = publicationFixture(build('inline-', large(base, 160), true));
  newer = publicationFixture(build('changed-', large(edit(base, 'count = count + amount', 'count = count + amount + 1'), 160)));
  const starter = readFileSync(join(startup, 'app.contract'), 'utf8');
  small = publicationFixture(build('small-', starter));
  const rows = starter.split('              column\n                button press=increment testId="activation-0"');
  expect(rows).toHaveLength(2);
  routeCounter = publicationFixture(build('routed-counter-', large(rows[0], 129, i =>
    `              column\n                button press=trial${i} testId="activation-${i}"\n                  text \`\${count}\`\n`,
    '  action refuse\n')));
  const routed = [
    'routes nav',
    '  home "/" render=build',
    '  detail "/catalog/items/:id" render=request',
    '  notfound render=build',
    'component App',
    '  state count = 0',
    '  action follow(url: string)',
    '    nav = go(nav, url)',
    '  view',
    '    main navigationKey=`\${top(nav).id}\` navigate=follow',
    '      text `\${top(nav).name}\` testId="route"',
    '      link href="/catalog/items/sample" testId="detail"',
    '        text "Detail"',
    '      text `\${count}\` testId="count"', '',
  ].join('\n');
  route = publicationFixture(build('routed-', large(routed, 245)));
  browser = await suiteBrowser();
}, 120000);

afterAll(async () => {
  await browser?.close();
  if (temp) rmSync(temp, {recursive: true, force: true});
});

async function browse(visit, fetch) {
  const server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch});
  const page = await browser.newPage({viewport: {width: 600, height: 700}});
  try { return await visit(page, server.url); }
  finally {
    await page.close();
    server.stop(true);
  }
}

function reply(html, headers = {}) {
  return new Response(html, {headers: {'content-type': contentType, ...headers}});
}

function asset(site, request) {
  const path = new URL(request.url).pathname.slice(1);
  const name = path.split('/').at(-1);
  const file = Object.keys(site.manifest?.headers ?? {}).find(key => key.split('/').at(-1) === name);
  if (file) return new Response(readFileSync(join(site.out, file)), {headers: site.manifest.headers[file]});
  return new Response(null, {status: 404});
}

async function click(page, id) {
  const box = await page.getByTestId(id).boundingBox();
  expect(box, `visible ${id}`).not.toBeNull();
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
}

test('authored inert survives successful activation', async () => {
  await browse(async (page, url) => {
    await page.goto(url.href);
    await click(page, 'inert');
    expect(await page.getByTestId('count').textContent()).toBe('0');
    expect(await page.getByTestId('inert').evaluate(node => node.inert)).toBe(true);
  }, request => new URL(request.url).pathname === '/' ? reply(plain.html) : asset(plain, request));
});

test('authored inert stays visibly painted and inert on a joined routed page', async () => {
  const joinedInert = publicationFixture(build('routed-inert-', [
    'routes nav',
    '  tab home "/" render=build',
    '    detail "/detail" render=build',
    '  tab other "/other" render=build',
    '  notfound render=build',
    'component App',
    '  state count = 0',
    '  action add',
    '    count = count + 1',
    '  action follow(url: string)',
    '    nav = go(nav, url)',
    '  action openDetail',
    '    nav = push(nav, "/detail")',
    '  action goBack',
    '    nav = back(nav)',
    '  view',
    '    main navigationKey=`${top(nav).id}` navigate=follow',
    '      for entry in stack(nav) key=entry.id',
    '        column navigationKey=`${entry.id}` testId=`pane-${entry.name}`',
    '          button press=add inert=true testId=`locked-${entry.name}`',
    '            text "Locked"',
    '          button press=openDetail testId=`open-${entry.name}`',
    '            text "Open"',
    '          button press=goBack testId=`back-${entry.name}`',
    '            text "Back"',
    '      text `${count}` testId="count"', '',
  ].join('\n'), true));
  const detailHtml = readFileSync(join(joinedInert.out, 'detail/index.html'), 'utf8');
  await browse(async (page, url) => {
    await page.goto(url.href + 'detail');
    const state = await page.getByTestId('locked-detail').evaluate(node => ({
      inert: node.inert,
      visibility: getComputedStyle(node).visibility,
    }));
    expect(state).toEqual({inert: true, visibility: 'visible'});
    const covered = await page.getByTestId('pane-home').evaluate(node => ({
      inert: node.inert,
      visibility: getComputedStyle(node).visibility,
    }));
    expect(covered).toEqual({inert: true, visibility: 'hidden'});
    await click(page, 'locked-detail');
    expect(await page.getByTestId('count').textContent()).toBe('0');
  }, request => new URL(request.url).pathname === '/detail' ? reply(detailHtml) : asset(joinedInert, request));
});

async function whileHeld(site, drive, {holdInline = false} = {}) {
  let release;
  const held = new Promise(resolve => { release = resolve; });
  const script = /<script(?:\s+[^>]*src=|>)/.exec(site.html);
  const html = site.html;
  try {
    return await browse(async (page, url) => {
      try {
        await page.goto(url.href, {waitUntil: 'commit'});
        await page.getByTestId('committed').waitFor();
        const pending = await page.evaluate(() => document.readyState);
        await drive(page);
        release();
        await page.waitForLoadState();
        return [pending, new URL(page.url()).pathname, await page.getByTestId('edits').textContent(),
          await page.getByTestId('committed').inputValue(), await page.getByTestId('count').textContent()];
      } finally { release(); }
    }, async request => {
      const path = new URL(request.url).pathname;
      if (path === '/' && (holdInline || !site.name)) {
        return reply(new ReadableStream({async start(controller) {
          const encoder = new TextEncoder();
          controller.enqueue(encoder.encode(html.slice(0, script.index)));
          await held;
          controller.enqueue(encoder.encode(html.slice(script.index)));
          controller.close();
        }}));
      }
      if (path === '/') return reply(html);
      await held;
      return asset(site, request);
    });
  } finally { release(); }
}

test('a held activation matches inline keystroke effects', async () => {
  const type = async page => {
    await page.getByTestId('committed').focus();
    await page.keyboard.insertText('a');
    await page.keyboard.insertText('b');
  };
  const expected = await whileHeld(reference, type, {holdInline: true});
  expect(expected).toEqual(['loading', '/', '0', 'ab', '0']);
  expect(await whileHeld(plain, type)).toEqual(expected);
});

test('a press over a link while activation is held matches inline hit testing', async () => {
  const press = async page => {
    const box = await page.getByTestId('cover').boundingBox();
    expect(await page.evaluate(({x, y}) => document.elementFromPoint(x, y)?.closest('[data-testid]')?.dataset.testid,
      {x: box.x + box.width / 2, y: box.y + box.height / 2})).toBe('cover');
    await click(page, 'cover');
    expect(new URL(page.url()).hash).toBe('');
  };
  expect(await whileHeld(plain, press)).toEqual(await whileHeld(reference, press, {holdInline: true}));
});

test('cached HTML activates when the origin has only the next release’s files', async () => {
  await browse(async (page, url) => {
    await page.goto(url.href);
    await click(page, 'add-two');
    expect(await page.getByTestId('count').textContent()).toBe('2');
  }, request => {
    const path = new URL(request.url).pathname;
    return path === '/' ? reply(plain.html) : asset(newer, request);
  });
});

test('a publication mounted at /demo/ activates from its document', async () => {
  await browse(async (page, url) => {
    await page.goto(new URL('demo/', url).href);
    await click(page, 'add-two');
    expect(await page.getByTestId('count').textContent()).toBe('2');
  }, request => {
    const path = new URL(request.url).pathname;
    if (path === '/demo/') return reply(plain.html);
    if (path.startsWith('/demo/')) return asset(plain, request);
    return new Response(null, {status: 404});
  });
});

async function throughRouteHost(site, visit) {
  const serving = publication(site.out);
  const server = createServer(serving.handler);
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const page = await browser.newPage();
  try {
    return await visit(page, `http://127.0.0.1:${server.address().port}`);
  } finally {
    await page.close();
    await new Promise(resolve => server.close(resolve));
  }
}

test('the route host leaves a large entry with a live activation door', async () => {
  await throughRouteHost(routeCounter, async (page, origin) => {
    await page.goto(origin);
    const row = page.getByTestId('activation-0');
    expect(await row.evaluate(node => typeof node.onclick)).toBe('function');
    await click(page, 'activation-0');
    expect(await row.textContent()).toBe('1');
  });
});

test('routed documents activate through route rewrites and the 404 response', async () => {
  await throughRouteHost(route, async (page, origin) => {
    for (const [path, status] of [['/', 200], ['/catalog/items/sample', 200], ['/catalog/items/sample/', 404], ['/other/deep/missing', 404]]) {
      const response = await page.goto(origin + path);
      expect(response.status(), path).toBe(status);
      await click(page, 'site-1');
      expect(await page.getByTestId('count').textContent(), path).toBe('1');
    }
  });
});

test('activation succeeds when the origin redirects script requests across origins', async () => {
  const mirror = Bun.serve({hostname: '127.0.0.1', port: 0, fetch: request => {
    const response = asset(plain, request);
    response.headers.set('access-control-allow-origin', '*');
    return response;
  }});
  try {
    await browse(async (page, url) => {
      await page.goto(url.href);
      await click(page, 'add-two');
      expect(await page.getByTestId('count').textContent()).toBe('2');
    }, request => {
      const path = new URL(request.url).pathname;
      return path === '/' ? reply(plain.html) : Response.redirect(new URL(path, mirror.url));
    });
  } finally { mirror.stop(true); }
});

test('activation succeeds without assets under a policy that forbids inline event attributes', async () => {
  await browse(async (page, url) => {
    await page.goto(url.href);
    await click(page, 'add-two');
    expect(await page.getByTestId('count').textContent()).toBe('2');
    expect(await page.getByRole('alert').count()).toBe(0);
  }, request => new URL(request.url).pathname === '/'
    ? reply(plain.html, {'content-security-policy': "script-src-attr 'none'"})
    : new Response(null, {status: 404}));
});

// An admitted page (LLP 1172.011.000 section 9) replays a press made before its script
// arrives, and its opening recorder sets no inline event attribute.
test('an admitted page replays an early press under a policy that forbids inline event attributes', async () => {
  const source = readFileSync(join(root, 'web/tests/adoption/request.contract'), 'utf8').replaceAll(' render=request', '');
  const built = build('early-', source);
  expect(built.message).not.toContain('early-control-interference');
  const early = publicationFixture(built);
  const gate = Promise.withResolvers();
  const boundary = early.html.lastIndexOf('<script>');
  expect(boundary).toBeGreaterThan(0);
  await browse(async (page, url) => {
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.addInitScript(() => {
      window.violations = [];
      addEventListener('securitypolicyviolation', e => violations.push(e.effectiveDirective));
    });
    try {
      await page.goto(url.href, {waitUntil: 'commit'});
      await page.getByTestId('revise').click();
      expect(await page.getByTestId('presses').textContent()).toBe('0');
      gate.resolve();
      await page.waitForLoadState();
      expect(await page.getByTestId('presses').textContent()).toBe('1');
      await click(page, 'revise');
      expect(await page.getByTestId('presses').textContent()).toBe('2');
      expect(await page.getByRole('alert').count()).toBe(0);
      expect(await page.evaluate(() => violations)).toEqual([]);
      expect(errors).toEqual([]);
    } finally { gate.resolve(); }
  }, request => new URL(request.url).pathname === '/' ? reply(new ReadableStream({
    async start(controller) {
      const bytes = new TextEncoder();
      controller.enqueue(bytes.encode(early.html.slice(0, boundary)));
      await gate.promise;
      controller.enqueue(bytes.encode(early.html.slice(boundary)));
      controller.close();
    }
  }), {'content-security-policy': "script-src-attr 'none'"}) : new Response(null, {status: 404}));
});

test('small and large releases carry inline activation with no activation manifest', () => {
  for (const site of [small, plain, route]) {
    expect(site.base).toBeUndefined();
    expect(site.html).toContain('<script>');
    expect(site.html).not.toContain('data-activating');
  }
  expect(plain.html).toBe(reference.html);
});
