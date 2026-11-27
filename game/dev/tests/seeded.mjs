// A module of `game/dev` imported with one text changed: a seed made out of band, so nothing
// seeded is in the module itself. Relative imports are read from `game/dev`.
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const DEV = resolve(import.meta.dir, '..'), made = [];

/** Removes every copy `seeded` made: each test file's `afterAll`. */
export const tidySeeds = () => Promise.all(made.splice(0).map(dir => rm(dir, { recursive: true, force: true })));

/** `name` (a file of `game/dev`) with `from` replaced by `to`; refuses a seed that changes nothing. */
export async function seeded(name, from, to) {
  const text = await readFile(join(DEV, name), 'utf8');
  if (!text.includes(from)) throw new Error(`the seed changes nothing in ${name}: ${from}`);
  const changed = text
    .replace(from, to)
    .replace(/(from |import\()'(\.\.?\/[^']+)'/g, (_, head, path) => `${head}'${resolve(DEV, path)}'`)
    .replaceAll('import.meta.dir', JSON.stringify(DEV));
  const dir = await mkdtemp(join(tmpdir(), 'tune-seed-')), file = join(dir, name);
  made.push(dir);
  await writeFile(file, changed);
  return import(file);
}
