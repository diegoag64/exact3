import { createHash } from 'node:crypto';
import { readFile, readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';

const hash = bytes => createHash('sha256').update(bytes).digest('hex');

async function files(root, directory = '') {
  const names = [];
  for (const entry of await readdir(join(root, directory), {withFileTypes:true})) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) names.push(...await files(root, path));
    else names.push(path);
  }
  return names;
}

async function publications(root, paths, measure) {
  const rows = {};
  for (const path of (paths ?? await files(root)).sort()) {
    const bytes = await readFile(join(root, path));
    rows[path] = measure ? {
      raw:bytes.length,
      brotli:brotliCompressSync(bytes, {params:{[constants.BROTLI_PARAM_QUALITY]:11}}).length,
      sha256:hash(bytes),
    } : hash(bytes);
  }
  return rows;
}

export function measuredPublication(root, fixture, mode) {
  const paths = fixture === 'editor-cold-route' ? ['index.html'] : null;
  return publications(join(root, 'sites', fixture, mode), paths, true);
}

export const unchangedControls = fixtures => fixtures.filter(f => f.kind !== 'text' || f.reader !== 'none');

export async function controlPublications(root, fixtures, mode) {
  const rows = {};
  for (const {id} of unchangedControls(fixtures)) {
    const artifacts = await publications(join(root, 'sites', id, mode));
    rows[id] = [Object.keys(artifacts).length, hash(JSON.stringify(artifacts))];
  }
  return rows;
}
