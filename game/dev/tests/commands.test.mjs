import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { Session } from '../session.mjs';
import { tune } from '../serve.mjs';
import { readFile } from 'node:fs/promises';
import { loader, page, under } from './standin.mjs';

async function unchanged(Kind = Session) {
  const sent = [];
  const session = new Kind({ checker: { ask: async () => ({ ok: true, topic: 'exact.dev/fixture', payload: '0000000009000000' }) } });
  session.refresh = async () => {};
  session.dispatch = async message => { sent.push(message); return { ok: true, tick: '4' }; };
  const before = [session.revision, session.last, [...session.text], session.changes];
  const answer = await session.command('fixture/Set', '{ hour: 9 }');
  assert.deepEqual(answer, { ok: true, tick: '4', revision: 0 });
  assert.equal(sent.length, 1);
  assert.deepEqual([session.revision, session.last, [...session.text], session.changes], before);
  session.checker.ask = async () => ({ ok: false, refused: 'extent', message: 'hour is outside 0..=23; choose an hour within it' });
  assert.equal((await session.command('fixture/Set', '{ hour: 24 }')).refused, 'extent');
  assert.equal(sent.length, 1);
}
test('a command answers the page admission without changing look state', () => unchanged());
test('a command that changes a revision is refused by the isolation check', async () => {
  class Changed extends Session {
    async command(...args) {
      const answer = await super.command(...args);
      this.revision++;
      return answer;
    }
  }
  await assert.rejects(unchanged(Changed), /deep-equal/);
});

test('only the same callers that may edit may send a command', async () => {
  let sent = 0;
  const handle = tune({ command: async () => { sent++; return { ok: true }; } }, { origin: 'http://127.0.0.1:8000', token: 'secret' });
  const ask = headers => handle(new Request('http://127.0.0.1:8000/tune/command', { method: 'POST', headers, body: '{}' }));
  assert.equal((await ask({})).status, 403);
  assert.equal((await ask({ 'X-Tune-Token': 'secret', Origin: 'https://example.com' })).status, 403);
  assert.equal(sent, 0);
  assert.equal((await ask({ 'X-Tune-Token': 'secret' })).status, 200);
  assert.equal(sent, 1);
});

async function buttons(source) {
  const dom = page(), sent = [];
  const commands = [{ name: 'Shift', path: 'Fixture/Shift', form: 'named', fields: [{ name: 'amount', value: null, type: 'u8', unit: '', shape: { kind: 'u8' }, hints: { extent: [0, 8], step: 1, group: 'picture' } }] }];
  const view = loader(source)(dom.document, { hash: '#token' }, { addEventListener() {} }, async (url, request) => {
    const body = JSON.parse(request.body);
    if (url.endsWith('/command')) sent.push(body);
    return { json: async () => url.endsWith('/command') ? { ok: true, tick: '7', revision: 0 } : { ok: true, revision: 0, types: {}, commands, diagnostics: [], conflicts: [] } };
  }, { timeout() {} }, () => 0, () => {});
  const settle = async () => { for (let i = 0; i < 40; i++) await null; };
  await settle();
  const button = dom.buttons().find(b => b.textContent === 'Shift');
  assert(button, 'a declared command generates its button');
  const slider = under(dom.roots, n => n.type === 'range')[0];
  assert(slider && slider.min === 0 && slider.max === 8 && slider.step === 1, 'the command field keeps its hinted control');
  slider.value = '7'; slider.fire('input'); button.fire('click');
  await settle();
  assert.deepEqual(sent, [{ path: 'Fixture/Shift', value: '{ amount: 7 }' }]);
  assert.equal(view().revision, 0);
  assert.equal(view().fields.size, 0);
  assert(under(dom.roots, n => n.textContent === 'Admitted at tick 7').length, 'the button shows the admission tick');
}
test('described commands generate hinted controls and report admission without a revision', async () => {
  await buttons(await readFile(new URL('../panel.mjs', import.meta.url), 'utf8'));
});
test('the generated-button check refuses a panel that drops commands', async () => {
  const source = await readFile(new URL('../panel.mjs', import.meta.url), 'utf8');
  const broken = source.replace('buildCommands(answer.commands ?? []);', 'buildCommands([]);');
  assert.notEqual(source, broken);
  await assert.rejects(buttons(broken), /generates its button/);
});

async function lostAnswer(source) {
  const dom = page(), sent = [];
  const commands = [{ name: 'Grow', path: 'Fixture/Grow', form: 'unit', fields: [] }];
  loader(source)(dom.document, { hash: '#token' }, { addEventListener() {} }, async (url, request) => {
    if (url.endsWith('/command')) {
      sent.push(JSON.parse(request.body));
      if (sent.length === 1) throw new TypeError('connection lost after admission');
    }
    return { json: async () => url.endsWith('/command') ? { ok: true, tick: '7', revision: 0 } : { ok: true, revision: 0, types: {}, commands, diagnostics: [], conflicts: [] } };
  }, { timeout() {} }, () => 0, () => {});
  const settle = async () => { for (let i = 0; i < 40; i++) await null; };
  await settle();
  const button = dom.buttons().find(b => b.textContent === 'Grow');
  button.fire('click'); await settle();
  assert(under(dom.roots, n => /may already be queued/.test(n.textContent)).length, 'the lost answer names uncertain admission');
  dom.byId('again').fire('click'); await settle();
  assert.equal(button.disabled, false, 'the same description leaves the command usable');
  assert.equal(sent.length, 1, 'asking again sends no command');
  button.fire('click'); await settle();
  assert.equal(sent.length, 2, 'only a later explicit press sends again');
}
test('a lost command answer clears busy and never resends by itself', async () => {
  await lostAnswer(await readFile(new URL('../panel.mjs', import.meta.url), 'utf8'));
});
test('the lost-answer check refuses a button left busy', async () => {
  const source = await readFile(new URL('../panel.mjs', import.meta.url), 'utf8');
  const broken = source.replace('    entry.busy = entry.button.disabled = false;', '    entry.busy = entry.button.disabled = true;');
  assert.notEqual(source, broken);
  await assert.rejects(lostAnswer(broken), /leaves the command usable/);
});
