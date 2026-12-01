// Browser ownership, notification, and delivery to each side are independent events.
import assert from 'node:assert/strict';
import {test} from 'bun:test';
import {readFile} from 'node:fs/promises';
import {devicePage, element, pointer, route} from './device-harness.mjs';
import {deferred, gameWorker, turns} from './lifecycle-cases.mjs';

const refusalSource = await readFile('game/web/refusal.mjs', 'utf8');

async function flight(word, seed = {}, pointerLock = true) {
  const pending = [], notices = [], requests = [];
  let epoch = 0, locked = false, pendingTravel = 0, turn = 0, loading = false, refusing = false;
  // A control of the page that keeps its pointer events to itself.
  const control = element('button');
  control.addEventListener('pointerup', event => event.stopPropagation());
  const keys = new Set(), buttons = new Set(), ticks = [], contacts = [];
  const page = await devicePage({
    pointerLock, bridge: true, mutate: seed.host,
    connect: (built, receive) => gameWorker(seed.worker?.(built['./worker.mjs']) ?? built['./worker.mjs'], {
      refusalSource, flags: {BRIDGE: true},
      env: {messagesIn: {topic: 'U8'}, decode: () => [], encode: () => [], input: {}, bridgeWire: {}},
      receive(data) {
        if (loading && data.type === 'pointerWanted') notices.push(() => receive(data));
        else receive(data);
      },
      wasm: (memory, out) => ({
        load() {
          epoch++;
          turn = pendingTravel = 0;
          locked = false;
          keys.clear();
          buttons.clear();
          return 0;
        },
        devices_epoch: () => epoch,
        devices_wants: () => 1,
        devices_lock(_, on) { locked = !!on; return 0; },
        devices_key(_, down) {
          const code = new TextDecoder().decode(new Uint8Array(memory.buffer, 8192, 4));
          if (down && refusing) return 1;
          if (down) keys.add(code); else keys.delete(code);
          return 0;
        },
        devices_button(_, button, down) {
          if (down) buttons.add(button); else buttons.delete(button);
          return 0;
        },
        devices_pointer(_, x, y, left, top, phase) { contacts.push(phase); return 0; },
        devices_motion(_, x) {
          if (locked) pendingTravel += x;
          return 0;
        },
        advance() {
          ticks.push([[...keys], [...buttons]]);
          turn += pendingTravel;
          pendingTravel = 0;
          return 0;
        },
        bridge_take() { out(new Uint8Array(4)); return 0; },
      }),
    }),
  });
  const port = page.worker.port.env, handle = port.onmessage;
  port.onmessage = m => {
    if (['Motion','PointerLock'].includes(m.data.event?.name)) pending.push(() => handle(m));
    else handle(m);
  };
  page.canvas.requestPointerLock = () => {
    const done = deferred();
    requests.push(done);
    return done.promise;
  };
  for (const event of word) {
    switch (event) {
      case 'grab': page.game.grabPointer(); break;
      case 'own': page.doc.pointerLockElement = page.canvas; break;
      case 'revoke': page.doc.pointerLockElement = null; break;
      case 'notify': page.doc.dispatch('pointerlockchange'); break;
      case 'fulfill': requests.at(-1)?.resolve(); break;
      case 'move': page.canvas.dispatch('mousemove',{movementX:100,movementY:0}); break;
      case 'load': loading = true; await page.game.load([]); break;
      case 'load and tick': loading = true; await Promise.all([page.game.load([]), page.game.advance(1)]); break;
      case 'release outside': page.win.dispatch('pointerup', pointer(1,0)); break;
      case 'release on a control': route(page.win, control, 'pointerup', pointer(1,0)); break;
      case 'refuse presses': refusing = true; break;
      case 'accept presses': refusing = false; break;
      case 'deliver grant': case 'deliver travel': pending.shift()?.(); break;
      case 'deliver world': notices.shift()?.(); break;
      case 'tick': await page.game.advance(1); break;
      case 'key': page.canvas.dispatch('keydown',{code:'KeyW'}); break;
      case 'up': page.canvas.dispatch('keyup',{code:'KeyW'}); break;
      case 'button': page.canvas.dispatch('pointerdown',pointer(1,1)); break;
      case 'fill': for (let n=0;n<64;n++) await page.game.send('topic',1); break;
      case 'send': await page.game.send('topic',1); break;
    }
    await turns();
  }
  return {requests: requests.length, pendingTravel, turn, ticks, contacts, keys: [...keys], buttons: [...buttons], epoch, notices: notices.length};
}
const flightWord = ['grab','load','own','notify','move','deliver grant','deliver travel','tick','deliver world'];
const lostWord = ['grab','own','revoke','notify','notify','fulfill','grab'];
const heldWord = ['key','button','load and tick'];
const budgetWord = ['fill','load','send'];
const laws = {
  stale: async (seed, word = flightWord) => assert.equal((await flight(word, seed)).turn,0,'stale grant turned the world'),
  retry: async seed => assert.equal((await flight(lostWord, seed)).requests,2,'request stranded after revocation'),
  physical: async seed => {
    for (const lock of [false, true]) await firstTick(lock, seed);
  },
  budget: seed => flight(budgetWord,seed),
};
async function firstTick(lock, seed) {
  const held = await flight(heldWord, seed, lock);
  assert.deepEqual(held.ticks, [[['KeyW'],[0]]], 'first loaded tick lost held controls');
  const released = await flight(['key','up','load and tick'], seed, lock);
  assert.deepEqual(released.ticks, [[[],[]]], 'first loaded tick revived a released key');
  const inFlight = await flight(['key','load','up','tick'], seed, lock);
  assert.deepEqual(inFlight.ticks, [[[],[]]], 'release before the host notice was lost');
}
for (const lock of [false, true]) {
  test(`the first loaded tick reads physical controls with pointer lock ${lock}`, () => firstTick(lock));
}
laws.outside = async seed => {
  const result = await flight(['grab','own','notify','deliver grant','button','load','deliver world',
    'release outside','load','deliver world','tick'], seed);
  assert.deepEqual(result.ticks, [[[],[]]], 'second load revived the released button');
  assert.deepEqual(result.contacts, [], 'the locked press has no absolute contact');
};
test('a release outside the canvas survives another load', () => laws.outside());
laws.swallowed = async seed => {
  const result = await flight(['grab','own','notify','deliver grant','button','load','deliver world',
    'release on a control','load','deliver world','tick'], seed);
  assert.deepEqual(result.ticks, [[[],[]]], 'a control swallowed the release');
};
test('a release on a control that stops propagation still ends the press', () => laws.swallowed());
// The world's press limit can refuse a held key on arrival in a loaded world. The load has happened all the same.
laws.dropped = async seed => {
  for (const lock of [false, true]) {
    const got = await flight(['key','refuse presses','load','accept presses','tick'], seed, lock)
      .catch(error => assert.fail('a refused press failed the load: ' + error.message));
    assert.deepEqual([got.epoch, got.ticks, got.notices], [1, [[[],[]]], +lock], 'a refused press is dropped and the replacement is announced');
  }
};
test('a press the loaded world refuses is dropped and the load stands', () => laws.dropped());
laws.kept = async seed => {
  for (const lock of [false, true]) {
    const got = await flight(['refuse presses','key','accept presses','load and tick'], seed, lock);
    assert.deepEqual(got.ticks, [[['KeyW'],[]]], 'a key the world refused is still down');
  }
};
test('a held key the world once refused is pressed in the next world', () => laws.kept());
test('a grant in flight when a world is replaced cannot turn it', () => laws.stale());
test('revocation before either notification permits the next click', () => laws.retry());
test('ownership can disappear after fulfillment and before both notifications', async () => {
  const order = ['grab', 'own', 'fulfill', 'revoke', 'notify', 'notify', 'grab'];
  assert.equal((await flight(order)).requests, 2, 'the next click must reach the browser');
});
test('a load returns all 64 inbound message slots', () => laws.budget());

// Enumerate the legal orders of a gesture, its two messages, a replacement and its
// notification, and a tick. Each channel is FIFO. Neither channel drains between letters.
const after = {
  grab: [], own: ['grab'], notify: ['own'], move: ['notify'],
  'deliver grant': ['notify'], 'deliver travel': ['move', 'deliver grant'],
  load: [], 'deliver world': ['load'], tick: [],
};
test('all delivery orders across one world replacement', async () => {
  let words = 0, witness = false;
  async function visit(word) {
    if (word.length === Object.keys(after).length) {
      const before = (a, b) => word.indexOf(a) < word.indexOf(b);
      const fresh = before('deliver world', 'grab'), tick = before('deliver travel', 'tick');
      const got = await flight(word);
      assert.deepEqual([got.turn, got.pendingTravel], [fresh && tick ? 100 : 0, fresh && !tick ? 100 : 0], word.join(' → '));
      words++;
      witness ||= word.join() === flightWord.join();
      return;
    }
    for (const [letter, preceding] of Object.entries(after)) {
      if (!word.includes(letter) && preceding.every(prior => word.includes(prior))) await visit([...word, letter]);
    }
  }
  await visit([]);
  assert(witness, 'grant in flight when a world is replaced');
  assert.equal(words, 504);
}, 60000);

for (const [law,side,from,to,refusal] of [
  ['stale','worker','if (event.world !== world) return;', '',/stale grant/],
  ['retry','host',"if (requesting === attempt) settle(owns() ? 'change' : 'refused');",'',/request stranded/],
  ['physical','worker','forwardControl(name, code, true);', "if (name !== 'Key') forwardControl(name, code, true);", /first loaded tick lost held controls/],
  ['physical','worker','forwardControl(name, code, true);', "if (name !== 'Button') forwardControl(name, code, true);", /first loaded tick lost held controls/],
  ['physical','worker','else physical[name].delete(event[0]);', '', /revived a released key/],
  ['outside','host','if (phase === 1 || phase === 2) window.addEventListener(', 'if (false) window.addEventListener(', /revived the released button/],
  ['swallowed','host','capture: true', 'capture: false', /a control swallowed the release/],
  ['dropped','worker','catch (error) { if (wasm.panicked(pointer)) throw error; }', 'catch (error) { throw error; }', /a refused press failed the load/],
  ['kept','worker',"if (!event.touch) { if (event[1]) physical[name].add(event[0]); else physical[name].delete(event[0]); }\n        forwardControl(name, event[0], event[1]);", "forwardControl(name, event[0], event[1]);\n        if (!event.touch) { if (event[1]) physical[name].add(event[0]); else physical[name].delete(event[0]); }", /a key the world refused is still down/],
  ['budget','worker',"['load', 'restore', 'rewind'].includes(name)","['restore', 'rewind'].includes(name)",/64 messages/],
]) test('the delivery model refuses ' + law + ' with ' + from, async () => {
  const mutate = source => {
    assert(source.includes(from));
    return source.replaceAll(from, to);
  };
  await assert.rejects(laws[law]({[side]: mutate}), refusal);
});
