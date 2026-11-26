import assert from 'node:assert/strict';
import { checkPage } from '../../../web/tests/page.mjs';

async function check(browser, origin) {
  const page = await browser.newPage();
  await page.addInitScript(() => {
    window.holdAck = new URLSearchParams(location.search).has('holdAck'); window.acks = []; window.packets = []; window.ackCount = 0;
    const Base = window.Worker;
    window.Worker = class extends Base {
      constructor(...args) { super(...args); window.bridgeWorker = this; this.addEventListener('message', e => { if (e.data.type === 'published') window.packets.push(e.data); }); }
      postMessage(message, ...args) {
        if (message.type === 'publishedAck') window.ackCount++;
        if (message.type === 'publishedAck' && window.holdAck) { window.acks.push([message, args]); return; }
        if (message.type === 'input' && message.kind.name === 'Message' && window.corruptNext) { window.corruptNext = false; message = { ...message, kind: { name: 'Message', 0: { ...message.kind[0], payload: [] } } }; }
        super.postMessage(message, ...args);
      }
      acknowledge() { window.holdAck = false; for (const [message, args] of window.acks.splice(0)) super.postMessage(message, ...args); }
    };
  });
  await page.route('**/*', async route => {
    if (route.request().resourceType() !== 'document') return route.continue();
    const response = await route.fetch(), body = (await response.text()).replace("window.game = open", "window.published = []; window.messages = []; window.game = open").replace('onPublish(name, value) {', 'onPublish(name, value) { if (window.throwPublish) throw Error("publication callback failed"); window.published.push([name, value]);').replace('onMessage(topic, value) {', 'onMessage(topic, value) { window.messages.push([topic, value]);').replace('onError(error) {', 'onError(error) { if (window.throwError) throw Error("error callback failed");');
    await route.fulfill({ response, body });
  });
  const open = async names => { await page.goto(`${origin}/?held&automatic&names=${names}`); await page.evaluate(() => window.game); };
  const call = (method, ...args) => page.evaluate(async ({ method, args }) => (await window.game)[method](...args), { method, args });
  try {
    await page.goto(`${origin}/?held&paused&names=1`); await page.evaluate(() => window.game);
    await page.evaluate(async () => { const game = await window.game; for (let n = 0; n < 64; n++) await game.send('add', { amount: 1 }); for (let n = 0; n < 10; n++) await game.advance(1); });
    const full = await page.evaluate(async () => { try { (await window.game).send('add', { amount: 1 }); return 'accepted'; } catch (e) { return e.message; } });
    assert.match(full, /64 messages/, 'a paused worker retains all 64 reservations');
    await page.evaluate(() => new Promise(resolve => {
      const worker = window.bridgeWorker, id = 100000;
      const reply = e => { if (e.data.type === 'reply' && e.data.id === id) { worker.removeEventListener('message', reply); resolve(); } };
      worker.addEventListener('message', reply);
      worker.postMessage({ type: 'input', id, kind: { name: 'Arguments', 0: [1, 0, 0, 0] } });
    }));
    await call('advance', 1); await call('send', 'add', { amount: 1 }); await call('advance', 1); await call('draw', 1);
    assert.equal(await page.locator('#count').textContent(), 'Count: 65', 'unpaused consumption returns the credits');
    await page.goto(`${origin}/?held&large&names=1`); await page.evaluate(() => window.game);
    const payload = () => page.evaluate(() => window.published.find(([name]) => name === 'payload')?.[1]);
    assert.deepEqual(await payload(), { items: Array(257).fill(7), text: 'x'.repeat(5000) });
    const large = await call('save');
    await page.evaluate(() => window.published = []); await call('load', large);
    assert.deepEqual(await payload(), { items: Array(257).fill(7), text: 'x'.repeat(5000) }, 'restored publications retain their own capacities');
    await open(1);
    const acks = await page.evaluate(() => window.ackCount);
    await page.evaluate(async () => {
      window.throwPublish = window.throwError = true;
      const game = await window.game;
      await game.send('add', { amount: 1 }); await game.advance(1); await game.draw(1).catch(() => {});
      await game.barrier();
      window.throwPublish = window.throwError = false;
    });
    assert.equal(await page.evaluate(() => window.ackCount), acks + 1, 'throwing callbacks still acknowledge their packet');
    await call('send', 'add', { amount: 1 }); await call('advance', 1); await call('draw', 1);
    assert.equal(await page.locator('#count').textContent(), 'Count: 2', 'bridge delivery continues after both callbacks throw');
    for (const names of [1, 32]) {
      await open(names);
      assert.equal(await page.evaluate(() => window.published.length), names, 'every current value at attach');
      for (let tick = 0; tick < 600; tick++) { await call('advance', 1); await call('draw', 1); }
      assert.equal(await page.evaluate(() => window.published.length), 6 * names, 'five changes and one attach per name');
    }
    await open(1);
    const save = await call('save');
    await call('load', save);
    assert.equal(await page.evaluate(() => window.published.length), 2, 'equal-byte load must restate');
    const bad = await page.evaluate(async () => { try { (await window.game).send('add', { amount: 'wrong' }); } catch (e) { return e.message; } return 'accepted'; });
    assert.match(bad, /add:.*fix:/, 'wrong shape refused with topic before worker');
    await page.click('#add'); await call('barrier'); await call('advance', 1); await call('draw', 1);
    assert.equal(await page.locator('#count').textContent(), 'Count: 7');
    assert.deepEqual(await page.evaluate(() => window.messages), [['added', { amount: 7 }]]);
    await call('load', save);
    assert.equal(await page.locator('#count').textContent(), 'Count: 0', 'load publishes before another tick');
    const keySave = await call('save');
    await page.focus('canvas'); await page.keyboard.down('KeyD'); await call('barrier'); await call('advance', 10); await page.keyboard.up('KeyD'); await call('barrier'); await call('advance', 1);
    const keyHash = (await call('state')).hash;
    await call('load', keySave); await call('press', 'move'); await call('advance', 10); await call('release', 'move'); await call('advance', 1);
    assert.equal((await call('state')).hash, keyHash, 'page action is keyboard input');
    await call('load', save); await page.focus('canvas'); await page.keyboard.down('KeyD'); await call('barrier'); await call('advance', 2);
    await page.click('#add'); await call('barrier'); await call('advance', 3); await call('draw', 1);
    assert.equal(await page.evaluate(() => window.published.at(-1)[1].moves), 5, 'held key survives HUD focus');
    await page.keyboard.up('KeyD'); await call('barrier');
    await page.reload(); await page.evaluate(() => window.game); await call('load', save);
    assert.equal(await page.locator('#count').textContent(), 'Count: 0', 'new page is right on load');
    const moves = () => page.evaluate(() => window.published.filter(([name, value]) => name === 'count' && value !== null).at(-1)[1].moves);
    for (const device of ['button', 'key']) {
      await open(1); await page.focus('canvas');
      if (device === 'button') await call('press', 'move'); else { await page.keyboard.down('KeyD'); await call('barrier'); }
      await call('advance', 1); const held = await call('save');
      if (device === 'button') await call('release', 'move'); else { await page.keyboard.up('KeyD'); await call('barrier'); }
      await call('advance', 1); await call('load', held); await call('advance', 2); await call('draw', 1);
      assert.equal(await moves(), 1, `${device}: a released hold stays released after load`);
    }
    await open(1); const empty = await call('save'); await call('press', 'move'); await call('advance', 1);
    await call('load', empty); await call('advance', 2); await call('draw', 1);
    assert.equal(await moves(), 2, 'a current button hold is reapplied to an unheld save'); await call('release', 'move');
    for (const tag of ['input', 'textarea', 'div']) {
      await open(1);
      await page.evaluate(tag => { const e = document.createElement(tag); e.id = 'editor'; if (tag === 'div') e.contentEditable = 'true'; document.querySelector('main').append(e); e.focus(); }, tag);
      await page.keyboard.type('d'); await call('barrier'); await call('advance', 1); await call('draw', 1);
      assert.equal(await moves(), 0, `${tag}: typing does not press an action`);
      assert.equal(await page.locator('#editor').evaluate(e => e.value ?? e.textContent), 'd');
      await page.focus('canvas'); await page.keyboard.down('KeyD'); await call('barrier'); await call('advance', 1);
      await page.focus('#editor'); await page.keyboard.up('KeyD'); await call('barrier'); await call('advance', 1); await call('draw', 1);
      assert.equal(await moves(), 1, `${tag}: release still reaches the game`);
    }
    await open(1); await call('press', 'button-only'); await call('advance', 1); await call('release', 'button-only'); await call('advance', 1); await call('draw', 1);
    assert.equal(await moves(), 1, 'an action needs no physical binding');
    await open(1); const visible = await call('save');
    await call('send', 'add', { amount: -1 }); await call('advance', 1); await call('draw', 1);
    assert.equal(await page.locator('#count').textContent(), ''); const hidden = await call('save');
    await call('send', 'add', { amount: 1 }); await call('advance', 1); await call('draw', 1);
    assert.equal(await page.locator('#count').textContent(), 'Count: 0', 'equal bytes return after a withdrawal');
    await call('load', hidden); assert.equal(await page.locator('#count').textContent(), '', 'load withdraws an absent name');
    await call('load', visible);
    const malformed = await page.evaluate(async () => { window.corruptNext = true; try { await (await window.game).send('add', { amount: 7 }); } catch (e) { return e.message; } });
    assert.match(malformed, /add:.*fix:/); assert.match(await page.locator('#error').textContent(), /add:.*fix:/);
    await call('send', 'add', { amount: 7 }); await call('advance', 1); await call('draw', 1);
    assert.equal(await page.locator('#count').textContent(), 'Count: 7', 'malformed raw input does not poison the worker');
    await page.goto(`${origin}/?held&names=1&holdAck`); await page.evaluate(() => window.game);
    await page.evaluate(async () => { const game = await window.game; for (let n = 0; n < 1000; n++) { await game.send('add', { amount: 1 }); await game.advance(1); await game.draw(1); } });
    assert.equal(await page.evaluate(() => window.packets.length), 1, 'a busy page holds one outstanding packet');
    await page.evaluate(() => window.bridgeWorker.acknowledge()); await call('barrier');
    assert.equal(await page.evaluate(() => window.packets.length), 2, 'one packet catches up after acknowledgement');
    assert.equal(await page.locator('#count').textContent(), 'Count: 1000');
    assert.match(await page.locator('#error').textContent(), /lost.*message deliveries/);
    return { callbacks: [6, 192], ticks: 600, changesWhileUnacknowledged: 1000, wrongShape: 'refused', heldAcrossHud: 5 };

  } finally { await page.close(); }
}
await checkPage('host-count', { check, summary: results => ({ results }) });
