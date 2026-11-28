// The judge keeps values by identity; spelling and checker calls belong to the driver.
import assert from 'node:assert/strict';
import { beforeAll, afterAll, test } from 'bun:test';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { Session } from '../session.mjs';
import { checkerBinary, resident } from '../checker.mjs';
import { seeded, tidySeeds } from './seeded.mjs';
import { loader, page } from './standin.mjs';

const alphabet = ['set-table', 'set-look', 'add-look', 'qualify-table', 'qualify-look', 'unqualify-table', 'unqualify-look', 'description-both', 'description-table', 'description-again', 'save', 'put-back', 'capture-table', 'capture-look', 'deliver-set', 'deliver-back'];
let root, checker, descriptions;
const cache = new Map();
beforeAll(async () => {
  root = await mkdtemp(join(tmpdir(), 'tune-identity-'));
  const child = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', '--test', 'resident_looks', 'export_required_description', '--quiet'], {
    env: { ...process.env, TUNE_SHARED_SPELLING: join(root, 'both'), TUNE_SHARED_TYPE: join(root, 'same') }, stdout: 'ignore', stderr: 'inherit',
  });
  assert.equal(await child.exited, 0);
  descriptions = { both: await readFile(join(root, 'both')), same: await readFile(join(root, 'same')),
    table: Buffer.from((await readFile(join(import.meta.dir, 'fixtures/table-description.hex'), 'utf8')).replace(/\s/g, ''), 'hex') };
  // The scalar default and collapsed fixtures exported by generated_row_descriptions.
  for (const name of ['one', 'two']) descriptions[name] = Buffer.from((await readFile(join(import.meta.dir, `fixtures/default-${name}.hex`), 'utf8')).replace(/\s/g, ''), 'hex');
  checker = resident(await checkerBinary());
}, 600_000);
afterAll(async () => { await checker?.close(); await tidySeeds(); await rm(root, { recursive: true, force: true }); });
const memo = { async ask(request) {
  const key = JSON.stringify(request);
  if (!cache.has(key)) cache.set(key, await checker.ask(request));
  return structuredClone(cache.get(key));
} };
class Files {
  constructor() { this.bytes = new Map(); this.writes = []; }
  async readdir() { return [...this.bytes.keys()]; }
  async readFile(path) { return this.bytes.get(basename(path)); }
  async writeFile(path, bytes) { this.bytes.set(basename(path), Buffer.from(bytes)); }
  async rename(a, b) {
    const value = this.bytes.get(basename(a));
    this.bytes.set(basename(b), value); this.bytes.delete(basename(a)); this.writes.push(value.toString());
  }
}
// No paths enter the judge. An admission says which identities the checked input contains.
class Judge {
  constructor(table) { this.base = new Map([[table, 1]]); this.edits = new Map(); this.admitted = true; this.description = 'table'; }
  refresh(disk, admission, description) {
    this.admitted = admission !== null && [...this.edits.keys()].every(id => admission.has(id));
    if (!this.admitted) return;
    this.description = description;
    for (const [id, value] of this.edits) if (disk.get(id) === value) this.edits.delete(id);
    this.base = new Map([...disk].filter(([id]) => admission.has(id)));
  }
  set(id, value) {
    if (!this.admitted || !this.base.has(id)) return;
    if (this.base.get(id) === value) this.edits.delete(id); else this.edits.set(id, value);
  }
  save(disk) {
    if (!this.admitted) return false;
    for (const [id, value] of this.edits) disk.set(id, value);
    this.base = new Map([...disk].filter(([id]) => this.base.has(id))); this.edits.clear();
    return true;
  }
}
function source(state, disk) {
  return (state.table ? `table of ${state.table}\n  clear { n: ${disk.get('table')} }\n` : '') + (state.look ? `looks of ${state.look}\n  clear { n: ${disk.get('look')} }\n` : '');
}
const snapshot = session => Object.fromEntries(['disk', 'text', 'base', 'view', 'conflicts', 'touched', 'pathTouched', 'revision', 'last', 'broken', 'descriptionBytes'].map(k => [k, session[k] instanceof Map ? new Map(session[k]) : session[k]]));
async function driver(Kind = Session, same = false) {
  const state = { table: 'T', look: null, description: same ? 'same' : 'table' }, disk = new Map([['table', 1], ['look', 1]]), io = new Files();
  const ids = Object.fromEntries(['table', 'look'].map(role => [role, JSON.stringify([role, `resident_looks::${role === 'table' || same ? 'sim' : 'art'}::T`, 'clear', 'n'])]));
  const judge = new Judge(ids.table), captured = [];
  const write = () => { io.bytes.set('description', descriptions[state.description]); io.bytes.set('picture.scene', Buffer.from(source(state, disk))); };
  write();
  const session = await new Kind({ checker: memo, description: 'description', dir: '.', io, readDescription: () => io.readFile('description') }).open();
  async function step(op) {
    if (op === 'add-look') state.look ??= 'T';
    if (op === 'switch-look') { state.table = null; state.look = 'T'; }
    if (op === 'qualify-table') state.table = 'sim::T';
    if (op === 'qualify-look' && state.look) state.look = same ? 'sim::T' : 'art::T';
    if (op === 'unqualify-table') state.table = 'T';
    if (op === 'unqualify-look' && state.look) state.look = 'T';
    if (op === 'description-both' || op === 'description-again') state.description = same ? 'same' : 'both';
    if (op === 'description-table') state.description = 'table';
    write();
    const collision = state.look && state.look === state.table;
    const missing = state.look && state.description === 'table';
    const admission = collision || missing ? null : new Set(['table', 'look'].filter(id => state[id]).map(id => ids[id]));
    const values = new Map([...disk].map(([id, value]) => [ids[id], value]));
    judge.refresh(values, admission, state.description);
    await session.changed();
    const writes = io.writes.length;
    let delivered;
    if (op.startsWith('capture-')) {
      const id = ids[op.slice(8)];
      const value = [...session.view.values()].find(v => JSON.stringify(v.identity) === id);
      if (value) captured[0] = { id, path: value.path, revision: session.revision, value: '5' };
    }
    if (op.startsWith('deliver-') && captured.length) {
      const request = captured[0], before = snapshot(session);
      const answer = op === 'deliver-set'
        ? await session.set(request.path, request.value, request.revision)
        : await session.revert(request.path, request.revision);
      delivered = answer;
      if (answer.ok) {
        assert.equal(JSON.stringify(answer.identity), request.id, 'delivery reaches the captured identity');
        if (op === 'deliver-set') judge.set(request.id, Number(request.value));
        else { judge.edits.delete(request.id); judge.refresh(values, admission, state.description); }
      } else assert.deepEqual(snapshot(session), before, 'a refused delivery changes nothing');
    }
    if (op.startsWith('set-')) {
      const id = op.slice(4), spelling = state[id];
      judge.set(ids[id], id === 'table' ? 3 : 4);
      await session.set(`${spelling}/clear/n`, id === 'table' ? '3' : '4', session.revision);
    }
    if (op === 'put-back') {
      // A spelling refusal retains the edit; a missing identity offers put back.
      if ((!collision || missing) && (judge.admitted || state.description !== judge.description || missing && judge.edits.has(ids.look))) {
        judge.edits.clear(); judge.refresh(values, admission, state.description);
      }
      await session.revert();
    }
    if (op === 'save') {
      const expected = judge.save(values), actual = await session.save();
      for (const role of ['table', 'look']) disk.set(role, values.get(ids[role]));
      assert.equal(actual.ok, expected, `save admission: ${JSON.stringify(actual)}`);
    }
    const held = await session.changed();
    assert.deepEqual(new Map(held.held.map(c => [JSON.stringify(c.identity), Number(c.is)])), judge.edits, 'held identities');
    assert.equal(io.bytes.get('picture.scene').toString(), source(state, disk), 'disk values');
    if (op !== 'save') assert.equal(io.writes.length, writes, 'only save writes');
    for (const text of io.writes.slice(writes)) assert.equal(text, source(state, disk), 'save writes the judged values');
    for (const c of held.held) if (!held.broken) assert.equal(c.path, `${state[c.identity[0]]}/clear/n`, 'placed identity');
    return delivered;
  }
  return { step, state, disk, io, judge, session, captured };
}
async function sequence(ops, Kind = Session, same = false) {
  const d = await driver(Kind, same);
  for (const op of ops) await d.step(op);
  return d;
}
const reader = ['set-table', 'description-both', 'add-look', 'qualify-table', 'save'];
test('identity judge: qualification, repeated description refusal and missing identities', async () => {
  for (const qualifiers of [['qualify-table'], ['qualify-look'], ['qualify-table', 'qualify-look']]) {
    await sequence([...reader.slice(0, 3), 'description-table', 'description-again', ...qualifiers, 'save']);
  }
  const d = await sequence(['description-both', 'add-look', 'qualify-table', 'set-look', 'description-table']);
  assert.equal(d.session.broken.unplaced[0].identity[0], 'look');
  assert.match(d.session.broken.message, /look .*art::T\/clear\/n/);
  await d.step('put-back');
});
test('an unplaced identity is named in the panel and its put back drops only that edit', async () => {
  const d = await sequence(['description-both', 'add-look', 'qualify-table', 'set-look', 'description-table']);
  const held = d.session.broken.unplaced[0], p = page(), requests = [];
  const source = await readFile(join(import.meta.dir, '..', 'panel.mjs'), 'utf8');
  loader(source)(p.document, { hash: '' }, { addEventListener() {} }, async (url, options) => {
    requests.push([url, JSON.parse(options.body)]);
    return { json: () => d.session.describe() };
  }, AbortSignal, setTimeout, clearTimeout);
  while (!p.byId('broken').text().includes(held.message)) await new Promise(resolve => setTimeout(resolve, 0));
  assert(p.byId('broken').text().includes(held.message));
  assert(p.byId('save').disabled);
  const back = p.buttons().find(b => b.textContent === `Put back ${held.identity.join(' / ')}`);
  assert(back);
  back.fire('click');
  assert.deepEqual(requests.at(-1), ['/tune/revert', { path: held.token, revision: d.session.revision }]);
  assert.equal((await d.session.revert(held.token, d.session.revision)).ok, true);
  assert.deepEqual((await d.session.changed()).held, []);
}, 60_000);
test('two paths for the same held identity refuse merging and saving', async () => {
  const d = await sequence(['set-table']);
  const duplicate = 'table of T\n  clear { n: 1 }\ntable of sim::T\n  clear { n: 1 }\n';
  d.io.bytes.set('picture.scene', Buffer.from(duplicate));
  const answer = await d.session.changed();
  assert.equal(answer.held[0].path, null);
  assert.equal(answer.broken.unplaced[0].identity[0], 'table');
  assert.equal((await d.session.save()).ok, false);
  assert.equal(d.io.bytes.get('picture.scene').toString(), duplicate);
});
test('a spelling reassigned to another identity refuses a request that saw its previous owner', async () => {
  const d = await sequence(['description-both', 'add-look', 'qualify-look']);
  const seen = d.session.revision;
  d.state.table = 'sim::T'; d.state.look = 'T';
  d.io.bytes.set('picture.scene', Buffer.from(source(d.state, d.disk)));
  assert.equal((await d.session.set('T/clear/n', '3', seen)).refused, 'stale');
  assert.deepEqual((await d.session.changed()).held, []);
});
async function vacatedSpelling(Kind = Session) {
  const d = await sequence(['description-both', 'add-look', 'qualify-look'], Kind);
  const seen = d.session.revision;
  await d.step('qualify-table');
  const vacant = d.session.revision;
  assert.equal((await d.session.set('T/clear/n', '3', seen)).refused, 'stale', 'a vacated request is stale while its path has no owner');
  await d.step('unqualify-look');
  const acquired = d.session.revision, before = snapshot(d.session);
  const answer = await d.session.set('T/clear/n', '3', seen);
  assert.equal(answer.refused, 'stale', 'the captured set refuses the new owner');
  assert.deepEqual(snapshot(d.session), before, 'a stale set changes nothing');
  assert.equal(vacant, seen + 1, 'vacating the spelling advances its revision');
  assert.equal(acquired, vacant + 1, 'acquiring the spelling advances its revision again');
  assert.equal((await d.session.save()).ok, true);
  assert.equal(d.io.bytes.get('picture.scene').toString(), source(d.state, d.disk));
}
async function outstandingPutBack(Kind = Session) {
  const d = await sequence(['description-both', 'add-look', 'qualify-look', 'set-table', 'set-look'], Kind);
  const seen = d.session.revision;
  d.state.table = 'sim::T'; d.state.look = 'T';
  d.io.bytes.set('picture.scene', Buffer.from(source(d.state, d.disk)));
  const answer = await d.session.revert('T/clear/n', seen);
  assert.equal(answer.refused, 'stale', 'the captured put back refuses the new owner');
  assert.deepEqual((await d.session.changed()).held.map(c => [c.identity[0], c.path, c.is]), [
    ['table', 'sim::T/clear/n', '3'], ['look', 'T/clear/n', '4'],
  ], 'both held edits survive the stale put back');
  assert.equal(d.io.writes.length, 0);
}
test('a captured set is refused after its spelling is vacated and acquired', () => vacatedSpelling());
test('an outstanding put back cannot discard the new spelling owner', () => outstandingPutBack());

async function defaultRequests(ops, Kind = Session) {
  const io = new Files(), id = JSON.stringify(['table', 'Row', 'clear', 'p']);
  const judge = new Judge(id), admission = new Set([id]);
  let description = 'one', changed = 0, captured;
  io.bytes.set('row.scene', Buffer.from('table of Row\n  clear { guard: 0 }\n'));
  const session = await new Kind({ checker: memo, description: 'description', dir: '.', io, readDescription: async () => descriptions[description] }).open();
  const value = () => description === 'one' ? 1 : 2;
  for (const op of ops) {
    if (op.startsWith('default-')) {
      const next = op.slice(8);
      if (description !== next) changed += 1;
      description = next;
    }
    judge.refresh(new Map([[id, value()]]), admission, description);
    await session.changed();
    if (op === 'capture') captured = { changed, revision: session.revision };
    if (op.startsWith('deliver-') && captured) {
      const before = snapshot(session);
      const answer = op === 'deliver-set' ? await session.set('Row/clear/p', '3', captured.revision) : await session.revert('Row/clear/p', captured.revision);
      if (captured.changed !== changed) {
        assert.equal(answer.refused, 'stale', 'a request captured before the new default is stale');
        assert.deepEqual(snapshot(session), before, 'a stale default request changes nothing');
      } else {
        assert.equal(answer.ok, true);
        const before = judge.edits.get(id) ?? judge.base.get(id);
        if (op === 'deliver-set') judge.set(id, 3); else judge.edits.delete(id);
        if (before !== (judge.edits.get(id) ?? judge.base.get(id))) changed += 1;
      }
    }
    assert.deepEqual(new Map((await session.changed()).held.map(c => [JSON.stringify(c.identity), Number(c.is)])), judge.edits);
    assert.equal(io.writes.length, 0);
  }
}
test('a delayed request is stale when an omitted value adopts another default', async () => {
  for (const delivery of ['deliver-set', 'deliver-back']) await defaultRequests(['capture', 'default-two', delivery]);
});
test('seed: reprojecting the old values under the new default admits a stale request', async () => {
  const bad = await seeded('session.mjs', '...difference(placed(this.base, destinations), base), ...difference(placed(this.view, destinations), view)', '...difference(priorView, view)');
  await assert.rejects(defaultRequests(['capture', 'default-two', 'deliver-set'], bad.Session), /before the new default is stale/);
});
const HELD = ['capture', 'deliver-set', 'capture'];
test('a put back captured over a held edit is stale when the default beneath it changes', async () => {
  for (const delivery of ['deliver-set', 'deliver-back']) await defaultRequests([...HELD, 'default-two', delivery]);
});
test('seed: comparing only the reprojected base hides a default changed beneath a held edit', async () => {
  const bad = await seeded('session.mjs', '...difference(placed(this.base, destinations), base), ', '');
  await assert.rejects(defaultRequests([...HELD, 'default-two', 'deliver-back'], bad.Session), /before the new default is stale/);
});
test('the default judge walks description replacement and captured requests', async () => {
  const alphabet = ['default-one', 'default-two', 'capture', 'deliver-set', 'deliver-back'];
  for (const start of [['capture'], HELD]) for (const a of alphabet) for (const b of alphabet) await defaultRequests([...start, a, b]);
  console.log('default walks: depth 2, 50 sequences, 100 prefix comparisons, requests captured at start with and without a held edit');
});
test('seed: a vacant spelling without an owner revision is refused', async () => {
  const bad = await seeded('session.mjs', '.filter(path => {', '.filter(path => {\n      if (!view.has(path)) return false;');
  await assert.rejects(vacatedSpelling(bad.Session), /a vacated request is stale/);
});
test('seed: a put back that ignores its revision is refused', async () => {
  const bad = await seeded('session.mjs', 'revert(path, revision) {', 'revert(path, revision) { revision = undefined;');
  await assert.rejects(outstandingPutBack(bad.Session), /captured put back refuses the new owner/);
});
test('seed: a change answer without its identity is refused by captured deliveries', async () => {
  const bad = await seeded('session.mjs', 'return { ...fields, revision:', 'return { ...fields, identity: undefined, revision:');
  for (const delivery of ['deliver-set', 'deliver-back']) {
    const ops = ['set-table', 'capture-table', delivery];
    await sequence(ops);
    await assert.rejects(sequence(ops, bad.Session), /delivery reaches the captured identity/);
  }
});
test('an optional revision addresses the current owner and both answers name it', async () => {
  const d = await sequence(['description-both', 'add-look', 'qualify-look']);
  for (const op of ['set', 'revert']) {
    const bad = op === 'set' ? await d.session.set('T/clear/n', '3', null) : await d.session.revert('T/clear/n', null);
    assert.equal(bad.refused, 'request');
  }
  const expected = d.session.view.get('T/clear/n').identity;
  for (const value of ['3', '3']) {
    const answer = await d.session.set('T/clear/n', value);
    assert.equal(answer.ok, true);
    assert.deepEqual(answer.identity, expected);
  }
  for (let i = 0; i < 2; i++) {
    const answer = await d.session.revert('T/clear/n');
    assert.equal(answer.ok, true);
    assert.deepEqual(answer.identity, expected);
  }
  await d.step('qualify-table');
  const seen = d.session.revision;
  assert.equal((await d.session.set('T/clear/n', '3', seen - 1)).refused, 'stale');
  assert.equal((await d.session.revert('T/clear/n', seen - 1)).refused, 'stale');
  await d.step('unqualify-look');
  const look = d.session.view.get('T/clear/n').identity;
  assert.deepEqual((await d.session.set('T/clear/n', '4')).identity, look);
  assert.deepEqual((await d.session.revert('T/clear/n')).identity, look);
  await d.step('set-table'); await d.step('set-look');
  assert.deepEqual((await d.session.revert(undefined, d.session.revision)).identities, [expected, look]);
});
async function rowRevisions(Kind = Session) {
  const d = await driver(Kind), seen = d.session.revision;
  assert.equal((await d.session.set('T/clear', '{ n: 3 }', seen)).ok, true);
  assert.equal((await d.session.set('T/clear/n', '4', seen)).refused, 'stale');
}
test('whole-row revisions cover their fields', () => rowRevisions());
test('seed: a revision check that ignores descendant fields is refused', async () => {
  const bad = await seeded('session.mjs', 'history.get(prefix)', 'history.get(path)');
  await assert.rejects(rowRevisions(bad.Session), /stale/);
});
test('an open conflict follows its identity when the other role takes its spelling', async () => {
  const d = await sequence(['description-both', 'add-look', 'qualify-look', 'set-table']);
  d.disk.set('table', 2);
  d.io.bytes.set('picture.scene', Buffer.from(source(d.state, d.disk)));
  const conflict = (await d.session.changed()).conflicts[0];
  assert.deepEqual([conflict.identity[0], conflict.saved, conflict.theirs, conflict.ours], ['table', '1', '2', '3']);
  d.state.table = 'sim::T'; d.state.look = 'T';
  d.io.bytes.set('picture.scene', Buffer.from(source(d.state, d.disk)));
  const moved = (await d.session.changed()).conflicts[0];
  assert.deepEqual(moved, { ...conflict, path: 'sim::T/clear/n' });
  assert.equal((await d.session.save()).refused, 'conflict');
  assert.equal((await d.session.revert(moved.path)).ok, true);
  assert.deepEqual((await d.session.changed()).held, []);
  assert.equal(d.io.bytes.get('picture.scene').toString(), source(d.state, d.disk));
});
test('seed: merging by the old path is refused by the identity judge', async () => {
  const source = await readFile(join(import.meta.dir, '..', 'session.mjs'), 'utf8');
  const remap = source.slice(source.indexOf('const placed ='), source.indexOf('// Descend'));
  const bad = await seeded('session.mjs', source, source.replace(remap, 'const placed = values => values;\n\n')
    .replace('path: destinations.get(identityKey(c.identity)).path', 'path: c.path'));
  await assert.rejects(sequence(reader, bad.Session), /held identities|disk values|save admission/);
});
test('seed: an identity without its role is refused by the same judge', async () => {
  const bad = await seeded('session.mjs', 'identity.slice(0, 3)', 'identity.slice(1, 3)');
  const ops = ['set-table', 'switch-look', 'save'];
  await sequence(ops, Session, true);
  await assert.rejects(sequence(ops, bad.Session, true));
});
async function identityWalks(capturedStarts = true) {
  const depth = Number(process.env.TUNE_IDENTITY_DEPTH ?? 2);
  let prefixes = 0, sequences = 0, d, start;
  const ownerDeliveries = new Set();
  const cpu = process.cpuUsage();
  async function walk(order) {
    if (order.length === depth) { sequences += 1; return; }
    for (const op of alphabet) {
      const captures = [...d.captured];
      const held = snapshot(d.session), state = { ...d.state }, disk = new Map(d.disk), bytes = new Map(d.io.bytes), writes = [...d.io.writes];
      const judge = { base: new Map(d.judge.base), edits: new Map(d.judge.edits), admitted: d.judge.admitted, description: d.judge.description };
      try {
        const answer = await d.step(op);
        if (order.length === 1 && order[0] === `qualify-${start}` && op.startsWith('deliver-')) {
          assert.equal(answer.refused, 'stale', 'the captured walk refuses the changed owner');
          ownerDeliveries.add(`${start}:${op}`);
        }
        prefixes += 1;
        await walk([...order, op]);
      }
      catch (error) { throw new Error(`${[...order, op].join(', ')}: ${error.message}`, { cause: error }); }
      d.captured.splice(0, d.captured.length, ...captures);
      Object.assign(d.session, held); Object.assign(d.state, state); Object.assign(d.judge, judge);
      d.disk.clear(); for (const [id, value] of disk) d.disk.set(id, value);
      d.io.bytes = bytes; d.io.writes = writes;
    }
  }
  for (start of capturedStarts ? ['empty', 'table', 'look'] : ['empty']) {
    const spelling = start === 'look' ? 'qualify-table' : 'qualify-look';
    d = await sequence(['description-both', 'add-look', spelling, 'set-table', 'set-look']);
    if (start !== 'empty') await d.step(`capture-${start}`);
    await walk([]);
  }
  const used = process.cpuUsage(cpu);
  console.log(`identity walks: depth ${depth}, ${sequences} sequences, ${prefixes} prefix comparisons, ${ownerDeliveries.size} captured owner deliveries, CPU ${(used.user + used.system) / 1000} ms`);
  assert.deepEqual([...ownerDeliveries].sort(), ['look:deliver-back', 'look:deliver-set', 'table:deliver-back', 'table:deliver-set'], 'both captured requests of each identity reach an owner change');
}
test('every short identity sequence agrees after each step', () => identityWalks(), 600_000);
test('seed: an empty-start walk misses captured owner changes', async () => {
  await assert.rejects(identityWalks(false), /both captured requests of each identity/);
}, 600_000);
