import { assertBunVersion } from '../bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
const { NIGHTLY } = await import('../build.mjs');
const { games } = await import('../pages.mjs');

/**
 * The SHA-256 of every file a page's build writes, for each game and each of its builds (the
 * pinned nightly, stable, development; each with `--check`, each naming its toolchain so the
 * environment cannot relabel a row). `record <table> <game>...` writes the table;
 * `compare <table> [<game> or "<game> <build>"]...` builds every row (or those named) again and
 * refuses any file that differs, is missing or is new. Run from the repository's root; each
 * build takes minutes.
 */
export const BUILDS = { nightly: ['--toolchain', NIGHTLY, '--check'], stable: ['--toolchain', 'stable', '--check'], development: ['--development', '--check'] };

async function files(root, at = '') {
  const out = {};
  for (const entry of await readdir(join(root, at), { withFileTypes: true })) {
    const rel = at ? `${at}/${entry.name}` : entry.name;
    if (entry.isDirectory()) Object.assign(out, await files(root, rel));
    else out[rel] = createHash('sha256').update(await readFile(join(root, rel))).digest('hex');
  }
  return out;
}

/** Builds one page into a directory of its own and returns its files' digests. */
export async function digests(game, build) {
  const dist = await mkdtemp(join(tmpdir(), 'exact-game-identity-'));
  try {
    const child = Bun.spawn([process.execPath, 'game/web/build.mjs', '--game', game, ...BUILDS[build]], { stdout: 'ignore', stderr: 'inherit', env: { ...process.env, GAME_WEB_DIST: dist } });
    assert.equal(await child.exited, 0, `${game} ${build} build failed`);
    return Object.fromEntries(Object.entries(await files(dist)).sort(([a], [b]) => (a < b ? -1 : 1)));
  } finally { await rm(dist, { recursive: true, force: true }); }
}

/** The files of `now` that differ from `then`, by name: changed, missing and new. */
export function differences(then, now) {
  return [...new Set([...Object.keys(then), ...Object.keys(now)])].sort().filter(f => then[f] !== now[f])
    .map(f => `${f}: ${!(f in now) ? 'missing' : !(f in then) ? 'new' : 'changed'}`);
}

/** The rows a comparison builds: every row, or those of each game or `<game> <build>` named; refused when the table is empty or a name selects no row. */
export function selectRows(rows, names) {
  const keys = Object.keys(rows), selects = (name, key) => key === name || key.split(' ')[0] === name;
  assert(keys.length, 'the table holds no row; fix: record one with record <table> <game>...');
  const unmatched = names.filter(name => !keys.some(key => selects(name, key)));
  assert(!unmatched.length, `${unmatched.join(', ')} selects no row of the table; fix: name one of ${[...new Set(keys.map(key => key.split(' ')[0]))].join(', ')}, or a row as "${keys[0]}"`);
  return Object.entries(rows).filter(([key]) => !names.length || names.some(name => selects(name, key)));
}

const USAGE = 'usage: bun game/web/tests/identity.mjs record <table> <game>... | compare <table> [<game> or "<game> <build>"]...';
/** The command: everything it is given is refused before a page is built or the table written; `digest` builds one row. */
export async function main([mode, table, ...names], digest = digests) {
  assert(['record', 'compare'].includes(mode) && table, USAGE);
  if (mode === 'record') {
    assert(names.length, `record names no game; fix: name each game to record, as record ${table} ${Object.keys(games).join(' ')}`);
    const unknown = names.filter(name => !Object.hasOwn(games, name));
    assert(!unknown.length, `no game ${unknown.join(', ')}; fix: name one of ${Object.keys(games).join(', ')}`);
    const rows = {};
    for (const game of names) for (const build of Object.keys(BUILDS)) { rows[`${game} ${build}`] = await digest(game, build); console.error(`recorded ${game} ${build}`); }
    await writeFile(table, JSON.stringify(rows, null, 2) + '\n');
    return rows;
  }
  const found = {};
  for (const [key, then] of selectRows(JSON.parse(await readFile(table, 'utf8')), names)) {
    const [game, build] = key.split(' ');
    found[key] = differences(then, await digest(game, build));
    console.error(`${key}: ${Object.keys(then).length} files, ${found[key].length} differ`);
  }
  console.log(JSON.stringify(found));
  assert(Object.values(found).every(d => !d.length), `a page's files differ: ${JSON.stringify(found)}`);
  return found;
}

if (import.meta.main) await main(process.argv.slice(2));
