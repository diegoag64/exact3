// A page's recorded bytes are those of the bundler the root package.json pins. Where the root
// packages are not installed, Bun resolves `rolldown` from its cache at the newest version it
// holds, and a page then reads other bytes than its record. The page build takes its bundler
// from this module, whose evaluation refuses any other version before anything is bundled.
import { readFileSync } from 'node:fs';
process.env.NAPI_RS_ENFORCE_VERSION_CHECK = '1'; // the package then refuses a native binding of another version than its own
const { VERSION, rolldown } = await import('rolldown');
const PACKAGE = new URL('../../package.json', import.meta.url);
export function assertBundlerVersion(running = VERSION, pinned = JSON.parse(readFileSync(PACKAGE, 'utf8')).devDependencies?.rolldown) {
  if (!/^\d+\.\d+\.\d+$/.test(pinned ?? '')) throw Error(`devDependencies.rolldown ${JSON.stringify(pinned)} is not one version; fix: write <major>.<minor>.<patch> in package.json`);
  if (running !== pinned) throw Error(`rolldown ${running} is not the pinned rolldown ${pinned}; fix: run bun install --frozen-lockfile at the repository root, then run this command again`);
}
assertBundlerVersion();
export { rolldown };
