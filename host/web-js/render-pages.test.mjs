import { expect, test } from 'bun:test';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { webCompiler } from './module.mjs';
import { buildTreeFile } from '../web/serve.mjs';


const root = resolve(import.meta.dir, '../..');
const contract = (call, extra = '') => `routes nav
  home "/" render=client
    product "/product/:id" render=build pages=${call}
${extra}
component App
  resource product = product(top(nav).params.id) as shape string else empty()
  view
    main
      head title=product
      text product testId="product"
`;

async function builtPages(source, data, check) {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = mkdtempSync(resolve(root, 'target/render-pages-test-')), dist = resolve(dir, 'dist');
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Render Pages', app: { id: 'test.render-pages', name: 'Render Pages', origin: 'https://pages.invalid' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), source);
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'render-pages-test', '--out', dist], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    await check({ status, output: stdout + stderr, dist });
  } finally { rmSync(dir, { recursive: true, force: true }); }
}

// Runs `check` with a fetch against `render.mjs --serve` on `dist`, and stops the server after.
async function renderServer(dist, check) {
  const child = Bun.spawn([process.execPath, 'host/web-js/render.mjs', dist, '--serve', '--port', '0'], {
    cwd: root, stdout: 'pipe', stderr: 'pipe',
  });
  const errors = new Response(child.stderr).text();
  let timer;
  try {
    const ready = (async () => {
      let said = '';
      for await (const bytes of child.stdout) {
        said += new TextDecoder().decode(bytes);
        const origin = said.match(/^http:\/\/127\.0\.0\.1:\d+\/$/m)?.[0];
        if (origin) return origin;
      }
      throw new Error(`render server exited: ${await errors}`);
    })();
    const origin = await Promise.race([ready, new Promise((_, no) => {
      timer = setTimeout(() => no(new Error('render server did not start')), 30000);
    })]);
    clearTimeout(timer);
    await check((path, headers) => fetch(new URL(path, origin), { headers }));
  } finally {
    clearTimeout(timer);
    child.kill();
    await child.exited;
  }
}

test('two live render servers report distinct bound origins', async () => {
  const dist = mkdtempSync(resolve(tmpdir(), 'exact-render-'));
  try {
    writeFileSync(resolve(dist, 'index.html'), '<p>Published</p>');
    await renderServer(dist, first => renderServer(dist, async second => {
      const a = await first('/index.html'), b = await second('/index.html');
      expect(new URL(a.url).origin).not.toBe(new URL(b.url).origin);
      expect(await a.text()).toBe('<p>Published</p>');
      expect(await b.text()).toBe('<p>Published</p>');
    }));
  } finally { rmSync(dist, { recursive: true, force: true }); }
}, 35000);

test('routes declared at the crawler files\' paths keep them, built and served as pages', async () => {
  await builtPages(`routes nav
  home "/" render=build
  robots "/robots.txt" render=build
  sitemap "/sitemap.xml" render=build
  help "/robots.txt/help" render=request

component App
  view
    text \`Authored \${top(nav).name}\`
`, null, async ({ status, output, dist }) => {
    expect(status, output).toBe(0);
    await renderServer(dist, async get => {
      for (const path of ['/robots.txt', '/sitemap.xml']) {
        const html = readFileSync(resolve(dist, '.' + path, 'index.html'), 'utf8');
        expect(html).toContain(`Authored ${path.slice(1, -4)}`);
        // Compressed or not: a dist file is compressed in the server's static lookup, which a directory must not reach.
        for (const encoding of ['identity', 'br']) {
          const response = await get(path, { 'accept-encoding': encoding });
          expect(response.status, `${path} ${encoding}`).toBe(200);
          expect(response.headers.get('content-type')).toContain('text/html');
          expect(await response.text()).toBe(html);
        }
        expect(buildTreeFile(dist, path, 'text/html')?.path).toBe(resolve(dist, '.' + path, 'index.html'));
      }
      expect(await (await get('/robots.txt/help')).text()).toContain('Authored help');
    });
  });
}, 120000);

// Two such spellings would choose one page file; `buildPageFiles` refuses that too (crawl.test.mjs).
test('the build refuses a static location that escapes a character a URL carries as itself', async () => {
  await builtPages(`routes nav
  home "/" render=client
  first "/a" render=build
  second "/%61" render=build

component App
  view
    text top(nav).name
`, null, ({ status, output, dist }) => {
    expect(status, output).not.toBe(0);
    expect(output).toContain('`%61` escapes `a`');
    expect(existsSync(resolve(dist, 'a/index.html'))).toBe(false);
  });
}, 120000);

const failures = [
  ["throw new Error('catalog unavailable')", 'catalog unavailable'],
  ["return Promise.reject(new Error('catalog rejected'))", 'catalog rejected'],
  ["return 'not a list'", 'shape'],
  ['return [1]', 'shape'],
  ...['', '.', '..'].map(value => [`return [${JSON.stringify(value)}]`, 'a path parameter cannot be empty']),
  ['return new Promise(() => {})', "it didn't answer before the deadline"],
];

test('a declared pages source enumerates without booting the app or loading a data module', async () => {
  const seen = [];
  const api = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
    seen.push(new URL(req.url).pathname + new URL(req.url).search);
    return Response.json(['declared page']);
  } });
  try {
    await builtPages(`routes nav
  home "/" render=client
    product "/product/:id" render=build pages=productPages("public")

source productPages(group: string) as shape string[]
  url "http://127.0.0.1:${api.port}/pages?group={group}"

component App
  view
    main
      text top(nav).params.id
`, null, ({ status, output, dist }) => {
      expect(status, output).toBe(0);
      expect(seen).toEqual(['/pages?group=public']);
      expect(readFileSync(resolve(dist, 'product/declared page/index.html'), 'utf8')).toContain('>declared page</');
    });
  } finally { api.stop(true); }
}, 120000);
