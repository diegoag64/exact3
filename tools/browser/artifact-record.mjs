import { createHash } from "node:crypto";

/** A refusal: printed as one line, exit 1. Anything else is a bug and keeps its stack. */
export class Refusal extends Error {}

export const refuse = (message) => { throw new Refusal(message); };

// ---------------------------------------------------------------- the signer

/** One JSON value in the signed representation. Write sorted entries
 * directly: rebuilding an object and then calling `JSON.stringify` is not
 * canonical for integer-like keys because JavaScript enumerates those in
 * numeric order regardless of insertion order. */
function requireUnicodeScalars(text) {
  for (let i = 0; i < text.length; i++) {
    const unit = text.charCodeAt(i);
    if (unit >= 0xd800 && unit <= 0xdbff) {
      const low = text.charCodeAt(i + 1);
      if (!(low >= 0xdc00 && low <= 0xdfff)) refuse('the head carries an unpaired UTF-16 surrogate, not a Unicode scalar value');
      i++;
    } else if (unit >= 0xdc00 && unit <= 0xdfff) refuse('the head carries an unpaired UTF-16 surrogate, not a Unicode scalar value');
  }
  return text;
}

export function canonicalJson(value, dropSignature = false) {
  if (value === null) return 'null';
  if (typeof value === 'boolean') return value ? 'true' : 'false';
  if (typeof value === 'string') return JSON.stringify(requireUnicodeScalars(value));
  if (typeof value === 'number') {
    if (!Number.isSafeInteger(value) || Object.is(value, -0)) refuse(`the head carries the unsafe or non-canonical integer ${value}; canonical bytes require exact integers (update/src/envelope.rs)`);
    return String(value);
  }
  if (Array.isArray(value)) return `[${value.map((item) => canonicalJson(item)).join(',')}]`;
  if (!value || typeof value !== 'object') refuse(`the head carries a ${typeof value}; canonical bytes require JSON values`);
  const keys = Object.keys(value).filter((key) => !dropSignature || key !== 'signature').map(requireUnicodeScalars)
    .sort((a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b)));
  return `{${keys.map((key) => `${JSON.stringify(key)}:${canonicalJson(value[key])}`).join(',')}}`;
}

/** The bytes the signature covers: the head without its top-level
 * `signature`, keys sorted by UTF-8 bytes and emitted directly. */
export function canonicalBytes(head) {
  if (!head || typeof head !== 'object' || Array.isArray(head)) refuse('the envelope is not a JSON object');
  return Buffer.from(canonicalJson(head, true), 'utf8');
}

// ------------------------------------------------------- the envelope's files

/** An envelope's bound and its asset index's, in bytes: `update/src/lib.rs`
 * `MAX_ENVELOPE_BYTES` and `MAX_ASSET_INDEX_BYTES`, which every client
 * applies. The asset cards live in the index so that the envelope stays a
 * pointer card whatever the asset count. */
export const ENVELOPE_BYTES = 64 * 1024, ASSET_INDEX_BYTES = 4 * 1024 * 1024;

const kib = (n) => `${(n / 1024).toFixed(1)} KiB`;

/** Named snapshot plans share the asset roster's authenticated cards (LLP
 * 1126 D2): the index's `plans`, by entry kind. */
export function entryPlans(assets) {
  const plans = Object.fromEntries(assets.flatMap(card => {
    const kind = /^plans\/([A-Za-z][A-Za-z0-9_-]*)\.plan$/.exec(card.name)?.[1];
    return kind ? [[kind, card]] : [];
  }));
  return Object.keys(plans).length ? { plans } : {};
}

export function fileCard(object, name) {
  if (!object || typeof object !== 'object' || Array.isArray(object)) throw new Error(`the envelope names no ${name}`);
  if (typeof object.url !== 'string') throw new Error(`${name} has no url`);
  if (typeof object.sha256 !== 'string' || !/^[0-9a-f]{64}$/.test(object.sha256)) throw new Error(`${name}'s sha256 is not 64 lowercase hex digits`);
  if (!Number.isSafeInteger(object.bytes) || object.bytes < 0) throw new Error(`${name} has no exact nonnegative byte count`);
}

/** The envelope's card for its asset index, refused over the index's bound
 * unless `bounded` is false (a web root, which a browser loads at any size). */
export function indexCard(card, bounded = true) {
  fileCard(card, 'assets.json');
  if (!Number.isSafeInteger(card.count) || card.count < 0) refuse('assets.json has no exact nonnegative card count');
  if (bounded && card.bytes > ASSET_INDEX_BYTES) refuse(`the asset index is ${kib(card.bytes)} for ${card.count} assets; the most is ${kib(ASSET_INDEX_BYTES)}`);
}

/** exact-update's `safe_name`: a relative path whose segments use only the
 * POSIX portable filename characters and `@` (`photo@2x.png`), so no
 * filesystem can fold or normalize two names into one file. */
function safeAssetName(name) {
  if (typeof name !== 'string' || !name) throw new Error('an asset has no nonempty name');
  for (const part of name.split('/')) {
    if (!part || part === '.' || part === '..') throw new Error(`the asset name ${name} is not a relative path`);
    if (!/^[A-Za-z0-9._@-]+$/.test(part)) throw new Error(`the asset name ${name} is not portable: segments use A-Z, a-z, 0-9, '.', '_', '-' and '@'`);
  }
}

/** exact-update's `check_asset_names`: a roster stages as distinct files on a
 * case-insensitive filesystem (APFS's default), so no two names differ only
 * by case and none is a file where another needs a directory. The bake and
 * every client refuse the same rosters, and name every refused name at once. */
export function portableAssetNames(names) {
  const files = new Map(), directories = new Map(), problems = [];
  for (const name of names) {
    try { safeAssetName(name); } catch (error) { problems.push(error.message); continue; }
    const folded = name.toLowerCase(), other = files.get(folded); // ASCII after safeAssetName
    if (other !== undefined) { problems.push(other === name ? `the envelope names the asset ${name} twice` : `the assets ${other} and ${name} differ only by case, one file on a case-insensitive filesystem`); continue; }
    if (directories.has(folded)) { problems.push(`the asset ${name} is a file where ${directories.get(folded)} needs a directory`); continue; }
    for (let end = folded.indexOf('/'); end !== -1; end = folded.indexOf('/', end + 1)) {
      const directory = folded.slice(0, end);
      if (files.has(directory)) problems.push(`the asset ${files.get(directory)} is a file where ${name} needs a directory`);
      if (!directories.has(directory)) directories.set(directory, name);
    }
    files.set(folded, name);
  }
  if (problems.length) throw new Error(problems.join('\n'));
}

/** The asset cards of an envelope whose index `card` is these `raw` bytes:
 * refused unless they are its exact bytes and hold `count` cards with
 * portable, distinct names (`update/src/envelope.rs` `read_index`). */
export function readAssetIndex(card, raw, { bounded = true } = {}) {
  indexCard(card, bounded);
  if (!raw || raw.length !== card.bytes || createHash('sha256').update(raw).digest('hex') !== card.sha256) refuse('the asset index is not the bytes its envelope names');
  let index;
  try { index = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(raw)); } catch (error) { refuse(`the asset index is not JSON: ${error.message}`); }
  const assets = index?.assets;
  if (!Array.isArray(assets) || assets.length !== card.count) refuse(`the asset index holds ${Array.isArray(assets) ? assets.length : 'no list of'} assets; its envelope declared ${card.count}`);
  for (const asset of assets) fileCard(asset, typeof asset?.name === 'string' ? asset.name : 'an asset');
  portableAssetNames(assets.map((asset) => asset.name));
  if (index.plans !== undefined && canonicalJson(index.plans) !== canonicalJson(entryPlans(assets).plans ?? {})) refuse("the asset index's plans must index its authenticated plan assets");
  return assets;
}
