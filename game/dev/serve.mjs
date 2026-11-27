// `bun game/dev/serve.mjs --game NAME [--looks DIR] [--description FILE] [--port N]`: the
// development build served as `build.mjs --development --serve` serves it, with a tuning
// session of the game's look files answered under `/tune/` (LLP 1183.012 V6 to V8):
// `describe`, `set` (`{ path, value, revision }`), `changed`, `revert` (`{ path }` or
// nothing) and `save`, each a JSON object in and out. Ending it says what was unsaved.
import { mkdtemp } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { extname, join, resolve } from 'node:path';
import { checkerBinary, resident } from './checker.mjs';
import { ending, Session } from './session.mjs';

/** The answer of a request under `/tune/`, or null for any other path. */
export function tune(session) {
  return async request => {
    const { pathname } = new URL(request.url);
    if (!pathname.startsWith('/tune/')) return null;
    const body = request.method === 'POST' ? await request.json().catch(() => null) : {};
    if (body === null || typeof body !== 'object') return Response.json({ ok: false, refused: 'request', message: 'a request to /tune/ is a JSON object' });
    const op = pathname.slice('/tune/'.length);
    const ops = {
      describe: () => session.describe(),
      set: () => session.set(body.path, body.value, body.revision),
      changed: () => session.changed(),
      revert: () => session.revert(body.path ?? undefined),
      save: () => session.save(),
    };
    const refused = { ok: false, refused: 'request', message: `/tune/${op} is not a request: ask ${Object.keys(ops).join(', ')}` };
    return Response.json(ops[op] ? await ops[op]() : refused);
  };
}

/** A file of the built page, as the development build serves it. */
async function served(dist, pathname) {
  const { servedFile } = await import('../web/build.mjs');
  const file = servedFile(dist, pathname);
  if (!file) return new Response('Forbidden', { status: 403 });
  const body = Bun.file(file);
  if (!(await body.exists())) return new Response('Not found', { status: 404 });
  const type = { '.mjs': 'text/javascript', '.wasm': 'application/wasm', '.html': 'text/html' }[extname(file)];
  return new Response(body, { headers: { 'Content-Type': type ?? 'application/octet-stream' } });
}

/** The authoring description the game's `description` example writes. */
async function described(game) {
  const path = join(await mkdtemp(join(tmpdir(), 'tune-')), `${game.name}.description`);
  const run = ['cargo', 'run', '--manifest-path', 'game/Cargo.toml', '-p', game.package, '--example', 'description', '--quiet', '--', path];
  const child = Bun.spawn(run, { stdout: 'inherit', stderr: 'inherit', env: { ...process.env, CARGO_BUILD_JOBS: '4' } });
  if (await child.exited !== 0) throw new Error(`${run.join(' ')} failed; fix: give the game a \`description\` example, or pass --description <file>`);
  return path;
}

if (import.meta.main) {
  const { assertBunVersion } = await import('../web/bun-pin.mjs');
  assertBunVersion();
  const argv = process.argv, flag = name => (argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined);
  const { build } = await import('../web/build.mjs');
  const { game, dist } = await build([...argv.filter(a => a !== '--serve'), '--development']);
  const description = resolve(flag('--description') ?? (await described(game)));
  const checker = resident(await checkerBinary());
  const session = await new Session({ checker, description, dir: resolve(flag('--looks') ?? join(game.dir, 'content')) }).open();
  const answer = tune(session), root = resolve(dist);
  const server = Bun.serve({ port: Number(flag('--port') ?? 8000), hostname: '127.0.0.1', fetch: async request => (await answer(request)) ?? served(root, decodeURIComponent(new URL(request.url).pathname)) });
  console.log(`${game.title}: http://127.0.0.1:${server.port}, its look files tuned at /tune/ (${session.dir})`);
  const end = async () => {
    console.log(ending(session.unsaved()));
    server.stop(true);
    await checker.close();
    process.exit(0);
  };
  process.on('SIGINT', end);
  process.on('SIGTERM', end);
}
