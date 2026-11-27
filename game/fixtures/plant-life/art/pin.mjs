// The pin of Plant Life's art: the SHA-256 of every model and every picture's
// decoded pixels, by name, in name order. The page's build (`../build.mjs`), a window's bake
// (`../scripts/art`) and the generator's check (`art.test.mjs`) hold the
// corpus to it. `bun art/pin.mjs <dir>` writes the art into `dir` and holds it.
import { createHash } from 'node:crypto';
import { readdirSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { decodePng } from '../../../../tools/browser/png.mjs';
import { assertBunVersion } from '../../../web/bun-pin.mjs';

// The corpus pinned: each crop's soil mound its own model, and each stage
// below mature at its rule's fraction of the mature plant, the seedling the
// first stage's plant, smaller; no gold fruit, which is the ripe fruit with
// its skin's metal overridden (`src/look.rs`).
export const PINNED = '98337dd8c8237a9775eab9865e7e215831520fe82992991ae4347b9a9dcb1f37';

/** The files under `out`, in name order. */
export function files(out) {
  return readdirSync(out, { recursive: true }).map(String).filter(f => !f.endsWith('textures')).sort();
}

/** The SHA-256 of each model's bytes and each picture's decoded pixels, with its name, in name order. */
export function digest(out) {
  const h = createHash('sha256');
  for (const f of files(out)) {
    const bytes = readFileSync(join(out, f));
    h.update(f).update('\0');
    if (f.endsWith('.png')) { const picture = decodePng(bytes); h.update(`${picture.width}x${picture.height}\0`).update(picture.data); } else h.update(bytes);
  }
  return h.digest('hex');
}

/** Writes the art into `dir` afresh. Refused: a Bun older than the pin, a generator that fails, and a corpus that is not the pinned one. */
export function make(dir) {
  assertBunVersion();
  rmSync(dir, { recursive: true, force: true });
  const run = Bun.spawnSync([process.execPath, join(import.meta.dir, 'art.mjs'), dir], { stdout: 'inherit', stderr: 'inherit' });
  if (run.exitCode !== 0) throw new Error(`the art's generator exited ${run.exitCode}`);
  const read = digest(dir);
  if (read !== PINNED) throw new Error(`the art written reads ${read}, and its pin is ${PINNED}; fix: if the generator's change is meant, pin what it writes in game/fixtures/plant-life/art/pin.mjs and run \`bun test game/fixtures/plant-life/art\``);
}

if (import.meta.main) make(process.argv[2]);
