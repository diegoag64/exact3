import nodePath from "node:path";

/** Whether `file` is `dir` or under it, both absolute and normalized (as
 * `resolve` returns them). On POSIX a prefix test; on Windows
 * `path.relative`'s, which takes either separator and compares names without
 * case, as NTFS does. */
export function within(dir, file, path = nodePath) {
  if (file === dir) return true;
  if (file.startsWith(dir.endsWith(path.sep) ? dir : dir + path.sep)) return true;
  if (path.sep === '/') return false;
  const child = path.relative(dir, file);
  return child === '' || (!path.isAbsolute(child) && child !== '..' && !child.startsWith('..' + path.sep));
}

/** `path.relative(from, to)` with `/` between its names, the form the name
 * rules (`^assets/`, `app.json`'s paths) are written in. */
export const slashRelative = (from, to, path = nodePath) => path.relative(from, to).split(path.sep).join('/');

/** A Cargo binary's file name: `.exe` on Windows. */
export const EXE = process.platform === 'win32' ? '.exe' : '';

import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';

export function tool(root, name, args = ['-p', name, '--bin', name]) {
  const fix = `cargo build ${args.join(' ')}`;
  let path;
  if (process.env.EXACT_TEST_TOOLS !== undefined) {
    path = JSON.parse(process.env.EXACT_TEST_TOOLS)[`CARGO_BIN_EXE_${name}`];
    if (!path) throw Error(`tool ${name} is not declared; add ${fix} to this row's build preparation`);
  } else {
    const output = spawnSync('cargo', ['build', ...args, '--message-format=json'], { cwd: root, encoding: 'utf8', maxBuffer: 1 << 25 });
    if (output.error || output.status !== 0) throw Error(`tool ${name} did not build: ${output.error ?? output.stderr}; run ${fix}`);
    for (const line of output.stdout.split('\n')) {
      let artifact; try { artifact = JSON.parse(line); } catch { continue; }
      if (artifact.reason === 'compiler-artifact' && artifact.target.name === name && !artifact.profile.test && artifact.executable) path = artifact.executable;
    }
  }
  if (!path || !existsSync(path)) throw Error(`tool ${name} is missing; run ${fix}`);
  return path;
}
