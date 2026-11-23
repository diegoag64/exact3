import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
const expectations = {
  'encoder-token': /binding surface consumes encoder frames without tokens/,
  'queued-borrow': /queued frame commits after memory growth|queued frame owns commands and arena once/,
  'rest-wake': /first wake callback runs zero ticks/,
  'held-recovery': /held recovery submits nothing/,
  picture: /picture\/report colour/,
  'clock-picture': /held pictures repeat|picture\/report colour|explicit recovery draw preserves fractional phase|held recovery encoded frames match/,
  input: /key reaches next tick/,
  rest: /rest submissions|three seconds really at rest/,
  backlog: /live backlog cap/,
  resize: /view and screenshot dimensions|resize and pixel ratio/,
  loss: /stale generation|missing .*handle/,
  save: /save across reload|Missing expected rejection/,
  panic: /panic reported once|waitForFunction/,
  'encoder-module': /plain functions cannot mint encoder tokens/,
  'encoder-pointer': /caller cannot choose an encoder pointer/,
  'arena-borrow': /arena range|staged frame owns one (arena )?copy/,
  'arena-copy': /immediate frames copy no arena|staged frame owns one copy/,
  rate: /elapsed clock|first wake callback runs zero ticks/,
  wake: /wake waits for the first due tick/,
  'suspended-advance': /Missing expected rejection/,
  'contact-capture': /contact capture cancels once/,
  'contact-blur': /contact blur cancels once/,
  'contact-suspend': /contact suspend cancels once/,
  'atomic-resize': /Missing expected rejection/,
  'typed-refusal': /2D refusal keeps its sentence|E0003: the game stopped/,
  'panic-message': /E0003: the game stopped|E0001: game panicked|fixture panic at tick 3/,
  'one-session': /one session per wasm instance/,
  'rest-callback': /rest callbacks|three seconds really at rest/,
  'eager-table': /no request for the refusal table in a run without a refusal/,
  'table-per-refusal': /one request for the refusal table for two refusals/,
  'table-failure': /a failed fetch shows the code and says so/,
  'table-fault': /a failed fetch shows the code and says so|withoutCode: the page shows the refusal once/,
  'raise-unwritten': /2D refusal keeps its sentence|draw beyond geometry keeps its sentence/,
  'receipt-twice': /failsThenSucceeds: (the page shows the refusal once|every reply says what the page shows)/,
  'drop-barrier-case': /unknown message/,
  'rename-advance-field': /invalid tick count/,

};
const results = [];
for (const [seed, expected] of Object.entries(expectations)) {
  const child = Bun.spawn(['bun', 'game/web/check.mjs', '--seed', seed], { stdout: 'pipe', stderr: 'pipe' });
  const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  const failure = (out + '\n' + err).split('\n').filter(s => s.startsWith('{"status":"FAIL"')).map(s => JSON.parse(s)).at(-1);
  assert.equal(code, 1, `${seed} must fail`);
  assert(failure?.reason && expected.test(failure.reason), `${seed} failed outside its acceptance: ${out}\n${err}`);
  results.push({ seed, status: 'REFUSED', reason: failure.reason.split('\n')[0] });
  console.log(JSON.stringify(results.at(-1)));
}
await writeFile('game/web/seeds.json', JSON.stringify(results, null, 2) + '\n');
