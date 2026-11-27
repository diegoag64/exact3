// What the tuning session's tests share: one resident checker built from the tree,
// Lantern Field's description, and a fresh directory of look files for each case.
import { mkdtempSync, rmSync } from 'node:fs';
import { mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { checkerBinary, resident } from '../checker.mjs';
import { Session } from '../session.mjs';

export const TUNING = `// Rows a tuning session's tests change.

table of Tuning
  default { round: 180s, relight: 0.5s, bell_cooldown: 4s, bell_radius: 8.25, sense_radius: 13 }
  storm {
    round: 90s, // shorter
    relight: 1s,
    bell_cooldown: 2s,
    bell_radius: 6.5,
    sense_radius: 9.75,
  }
`;
export const NOTES = '// A look file with no rows yet.\n';

let shared, root;
/** Ends the checker and removes every directory the cases made: each test file's `afterAll`. */
export async function tidy() {
  if (!shared) return;
  const { checker } = await shared;
  shared = undefined;
  await checker.close();
  rmSync(root, { recursive: true, force: true });
}

/** The resident checker and the description every case asks against. */
export async function shared_() {
  shared ??= (async () => {
    root = mkdtempSync(join(tmpdir(), 'tune-test-'));
    const description = join(root, 'lantern.description');
    const run = ['cargo', 'run', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-lantern-field', '--example', 'schema', '--quiet', '--', '--description', description];
    const child = Bun.spawn(run, { stdout: 'ignore', stderr: 'inherit', env: { ...process.env, CARGO_BUILD_JOBS: '4' } });
    if (await child.exited !== 0) throw new Error(`${run.join(' ')} failed`);
    return { description, checker: resident(await checkerBinary()) };
  })();
  return shared;
}

/** A session of `kind` over a new directory holding `files`. */
export async function open(kind = Session, files = { 'tuning.scene': TUNING, 'notes.scene': NOTES }) {
  const { description, checker } = await shared_();
  const dir = await mkdtemp(join(root, 'looks-'));
  for (const [name, text] of Object.entries(files)) await writeFile(join(dir, name), text);
  const session = await new kind({ checker, description, dir }).open();
  const disk = name => readFile(join(dir, name), 'utf8');
  const edit = async (name, from, to) => writeFile(join(dir, name), (await disk(name)).replace(from, to));
  return { session, dir, disk, edit, checker, description };
}

/** The digest the files of `dir` bake to now, asked of the checker as the one-shot bake would. */
export async function bakes(dir, names = ['notes.scene', 'tuning.scene']) {
  const { description, checker } = await shared_();
  const files = await Promise.all(names.map(async n => [n, await readFile(join(dir, n), 'utf8')]));
  return (await checker.ask({ op: 'bake', description, files })).digest;
}

/** Whether `body` passes for the plain session and throws for the seeded one. */
export async function refuses(seeded, body) {
  await body(Session);
  let passed = false;
  try {
    await body(seeded);
    passed = true;
  } catch (e) {
    if (process.env.TUNE_SEEDS) console.log(`${seeded.name} refused: ${String(e.message).split('\n').slice(0, 6).join(' | ')}`);
  }
  if (passed) throw new Error(`the seed ${seeded.name} passes the check`);
}
