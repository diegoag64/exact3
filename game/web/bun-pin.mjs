// The Bun the tree pins (`packageManager` in the root package.json) is the oldest that may
// work here: an older one bundles a page's scripts and deflates a PNG to other bytes, so a
// record or a pin misses with nothing to say why. Each entry that works under Bun calls
// this before its work; it finds the pin from this file's place and imports nothing else.
import { readFileSync } from 'node:fs';

const PACKAGE = new URL('../../package.json', import.meta.url);
export function assertBunVersion(running = process.versions.bun, packageManager = JSON.parse(readFileSync(PACKAGE, 'utf8')).packageManager) {
  const pinned = /^bun@(\d+\.\d+\.\d+)$/.exec(packageManager)?.[1], parts = version => version.split('.').map(Number);
  if (!pinned) throw Error(`packageManager ${JSON.stringify(packageManager)} is not a Bun version; fix: write bun@<major>.<minor>.<patch> in package.json`);
  const order = parts(running).reduce((order, n, i) => order || n - parts(pinned)[i], 0);
  if (order < 0) throw Error(`Bun ${running} is older than the pinned Bun ${pinned}; fix: run $HOME/.bun-${pinned}/bin/bun`);
}
