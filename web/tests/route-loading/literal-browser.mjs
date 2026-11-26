import assert from 'node:assert/strict';
import {mkdirSync, readFileSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {documentFor} from '../routes-publication.mjs';

const root = resolve(import.meta.dir, '../../..');
const manifest = readFileSync(join(import.meta.dir, 'app.json'));

export async function publicationCLI() {
  const configured = process.env.EXACT_ROUTE_LOADING_CLI;
  if (configured) return resolve(configured);
  const build = Bun.spawn(['cargo', 'build', '-p', 'exact-cli', '--bin', 'exact', '--message-format=json'], {
    cwd: root, env: {...process.env, CARGO_INCREMENTAL: '0'}, stdout: 'pipe', stderr: 'inherit',
  });
  const messages = (await new Response(build.stdout).text()).trim().split('\n').map(line => JSON.parse(line));
  assert.equal(await build.exited, 0);
  const executable = messages.find(message => message.target?.name === 'exact' && message.executable)?.executable;
  assert.ok(executable, 'Cargo built the publication CLI');
  return executable;
}

export function publishLiteral(work, name, source, cli, dev = false) {
  const app = join(work, name);
  mkdirSync(app);
  writeFileSync(join(app, 'app.contract'), source);
  writeFileSync(join(app, 'app.json'), manifest);
  const out = join(app, 'site');
  const run = Bun.spawnSync([cli, '--static-web', 'build', app, '--out', out, '--json',
    ...(dev ? ['--dev'] : [])], {cwd: root});
  assert.ok(run.stdout.length, run.stderr.toString());
  const result = JSON.parse(run.stdout.toString());
  if (result.exit_code !== 0) return {ok: false, findings: result.findings.map(finding => finding.message.replaceAll(app, '.'))};
  return {ok: true, out, regions: result.result.regions, findings: result.findings,
    routes: JSON.parse(readFileSync(join(out, 'routes.json')))};
}

export async function inBrowser(browser, site, mode, run, {csp, coarse, init, transfer, document} = {}) {
  assert.equal(site.ok, true, JSON.stringify(site.findings));
  const documents = [], transfers = [];
  const server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch(request) {
    const url = new URL(request.url);
    if (url.pathname === '/favicon.ico') return new Response(null, {status: 204});
    if (url.pathname.startsWith('/regions/') && !site.routes.some(row => row.pattern === url.pathname)) {
      transfers.push(url.pathname);
      const response = transfer?.(url.pathname, request);
      if (response) return response;
      return new Response(Bun.file(join(site.out, url.pathname)), {headers: {'content-type': 'text/javascript'}});
    }
    const row = documentFor(site.routes, url.pathname + url.search);
    documents.push(url.pathname + url.search);
    return new Response(Bun.file(join(site.out, document?.(url.pathname) ?? row.document)), {status: row.status ?? 200,
      headers: {'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store',
        ...(csp ? {'content-security-policy': csp === true ? "script-src 'self' 'unsafe-inline'" : csp} : {})}});
  }});
  const context = await browser.newContext({hasTouch: !!coarse, colorScheme: 'light'});
  try {
    const page = await context.newPage();
    page.setDefaultTimeout(1800);
    const errors = [];
    page.on('pageerror', error => errors.push(error.message.replaceAll(server.url.origin, 'ORIGIN')));
    if (mode === 'without-navigation') await page.addInitScript(() => { delete window.navigation; });
    if (mode === 'native') await page.addInitScript(() => {
      NavigateEvent.prototype.intercept = function() {};
    });
    if (mode === 'without-precommit') await page.addInitScript(() => {
      delete window.NavigationPrecommitController;
      const intercept = NavigateEvent.prototype.intercept;
      NavigateEvent.prototype.intercept = function({precommitHandler, ...options}) {
        return intercept.call(this, options);
      };
    });
    if (init) await page.addInitScript(init);
    const open = (path = '/') => page.goto(new URL(path, server.url).href);
    return await run({page, open, errors, documents, transfers});
  } finally {
    await context.close();
    server.stop(true);
  }
}

export async function clickRoute(page, id, destination) {
  await page.getByTestId(id).click();
  await page.getByTestId(destination).waitFor();
}
