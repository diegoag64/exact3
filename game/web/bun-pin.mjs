// The Bun the tree pins (`packageManager` in the root package.json) is the oldest that may
// work here: older versions produce other bytes. Each Bun entry calls this before work;
// it imports nothing else first. A bare launcher may choose any Bun, so every file it
// starts is in the census and refuses an older one.
import { existsSync, readFileSync } from 'node:fs';
const PACKAGE = new URL('../../package.json', import.meta.url);
export function assertBunVersion(running = process.versions.bun, packageManager = JSON.parse(readFileSync(PACKAGE, 'utf8')).packageManager, options = {}) {
  const pinned = /^bun@(\d+\.\d+\.\d+)$/.exec(packageManager)?.[1], parts = version => version.split('.').map(Number);
  if (!pinned) throw Error(`packageManager ${JSON.stringify(packageManager)} is not a Bun version; fix: write bun@<major>.<minor>.<patch> in package.json`);
  if (parts(running).reduce((order, n, i) => order || n - parts(pinned)[i], 0) >= 0) return;
  const { home = process.env.HOME, argv = process.argv.slice(1) } = options, executable = `.bun-${pinned}/bin/bun`, quote = value => `'${String(value).replaceAll("'", "'\\''")}'`;
  if (!home || !existsSync(`${home}/${executable}`)) throw Error(`Bun ${running} is older than the pinned Bun ${pinned}; fix: install it from game/GUIDE.md under “Pinned Bun”, then run this command again`);
  const command = `"$HOME/${executable}"${argv.length ? ` ${argv.map(quote).join(' ')}` : ''}`;
  throw Error(`Bun ${running} is older than the pinned Bun ${pinned}; fix: run ${command}`);
}
