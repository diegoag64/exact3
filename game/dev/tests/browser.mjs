// The tuning panel's browser check (LLP 1183.012 V4 to V7 and laws 7, 9, 12 and 13), through the
// tree's own harness: `bun game/dev/tests/browser.mjs` runs every group; `--group NAME` one;
// `--seed NAME` runs the group a seed belongs to with the seed's change made to the file the
// browser is served, and must fail; `--seeds` runs every seed so and reports each refusal;
// `--pictures DIR` keeps the panel's pictures at a desktop's and a phone's width, light and dark.
import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
// Everything else is loaded after the guard: an older Bun does no work.
const { default: assert } = await import('node:assert/strict');
const { join } = await import('node:path');
const { chromium: choose } = await import('../../../tools/browser/launch.mjs');
const { Owner } = await import('../../scripts/check-owner.mjs');
const { ownedDirectory, ownedServer, reportCleanup, runCommand } = await import('../../scripts/check-resources.mjs');
const { Steps } = await import('../../web/tests/steps.mjs');
const { bytesOf } = await import('../page.mjs');
const { start } = await import('../serve.mjs');
const { Session } = await import('../session.mjs');
const { Fixture, VALUES } = await import('./fixture.mjs');
const { open, shared_, tidy } = await import('./harness.mjs');

const argv = process.argv, option = flag => (argv.includes(flag) ? argv[argv.indexOf(flag) + 1] : '');
const sleep = ms => new Promise(r => setTimeout(r, ms));
const RADIUS = 'Tuning/default/bell_radius', SENSE = 'Tuning/default/sense_radius';
const DESK = { width: 1100, height: 900 }, PHONE = { width: 390, height: 844 };

/** Each seed: the group that must refuse it, the change it makes to a file the browser is served, and
 * the assertion whose failure is its refusal. */
export const SEEDS = {
  'hints-ignored': ['shapes', 'panel.mjs', 'const range = h.extent && el(', 'const range = null && el(', 'one control named'],
  'structure-once': ['shapes', 'panel.mjs', 'if (shape !== built) build(types);', "if (built === '') build(types);", 'a gained field\'s control appears'],
  'unnamed-group': ['shapes', 'panel.mjs', "${f.hints.group ? `, ${f.hints.group}` : ''}", '', 'one control named'],
  'not-sent-past-end': ['shapes', 'panel.mjs', "if (from.value === '' || from.validity.badInput) return", "if (from.value === '' || from.validity.badInput || (range && Number(from.value) > Number(range.max))) return", 'every shape changed from the keyboard'],
  'focus-replaced': ['values', 'panel.mjs', '    if (!pending.has(f.path) && !typing) shown(e, answer.revision);', '    if (!pending.has(f.path)) shown(e, answer.revision);', "leaves a focused control's text"],
  'number-keeps-queued': ['values', 'panel.mjs', 'return refuse(unreadable(f.name, from));', 'return;', 'a number box that holds no number cancels its queued change'],
  'list-keeps-queued': ['values', 'panel.mjs', 'if (at >= 0) return refuse(unreadable(`item ${at + 1}`, boxes[at]));', 'if (at >= 0) return;', 'a list box that holds no number cancels its queued change'],
  faint: ['look', 'panel.html', '--dim: #4f5963;', '--dim: #a3abb3;', 'text under its contrast'],
  'faint-dark': ['look', 'panel.html', '--dim: #a9b4be;', '--dim: #5d6873;', 'text under its contrast'],
  wide: ['look', 'panel.html', 'min-width: 6rem;', 'min-width: 26rem;', 'wider than the window'],
  'two-in-flight': ['drag', 'panel.mjs', 'if (busy || gone || !queue.length) return;', 'if (gone || !queue.length) return;', 'one set in flight at a time'],
  'first-wins': ['drag', 'panel.mjs', '  pending.set(e.f.path, text);', '  if (!pending.has(e.f.path)) pending.set(e.f.path, text);', 'the session holds the last value'],
  'late-applied': ['answers', 'panel.mjs', 'if (!(answer.revision >= revision)) return;', '', 'an answer older than what the panel holds changes nothing'],
  'stale-hidden': ['answers', 'panel.mjs', '      e.value = answer.value;\n', '', 'a stale answer shows the newer value'],
  'stale-resent': ['answers', 'panel.mjs', '      noteAt(e, answer.message);', '      noteAt(e, answer.message);\n      enqueue({ op: \'set\', path: body.path, value: body.value });', 'after a stale answer nothing more is sent'],
  'refusal-keeps-typed': ['answers', 'panel.mjs', '      if (!pending.has(path)) shown(e, e.seen);\n', '      pending.set(path, body.value);\n', 'the refused control shows the value the session has'],
  'refusal-silent': ['answers', 'panel.mjs', 'if (!answer.broken) noteAt(e, sentence(answer, e.f), true);', "if (!answer.broken) noteAt(e, '');", 'the checker\'s sentence at the control'],
  'stop-keeps-attempted': ['gone', 'panel.mjs', '  for (const e of fields.values()) e.control.show(e.value);\n', '', 'on a stop the controls show the values last answered'],
  'keeps-sending': ['gone', 'panel.mjs', '  gone = true;\n', '', 'nothing is sent once the serving build has gone'],
  'no-wait': ['gone', 'panel.mjs', 'signal: AbortSignal.timeout(WAIT)', 'signal: undefined', 'a serving build that does not answer'],
  'no-mark': ['saving', 'panel.mjs', 'e.was.replaceChildren(...(changed && !c ?', 'e.was.replaceChildren(...(false ?', 'a change is marked with what it was'],
  'saved-kept': ['saving', 'panel.mjs', 'Object.assign(e, { value: f.value, saved: f.saved, written: f.written });', 'Object.assign(e, { value: f.value, written: f.written });', 'after a save the marks clear'],
  'conflict-hidden': ['saving', 'panel.mjs', '  if (!c) return e.conflict.replaceChildren();', '  if (c || !c) return e.conflict.replaceChildren();', 'a conflict shows both values at its control'],
  'save-in-conflict': ['saving', 'panel.mjs', '|| open > 0 ', '', 'no save while a conflict is open'],
  'kept-still-open': ['saving', 'panel.mjs', '      conflicts.delete(path);\n', '', 'a conflict kept for its author\'s value ends'],
  'save-twice': ['saving', 'panel.mjs', ' || saving !== false;', ';', 'Save is disabled from its press'],
  'save-behind-conflict': ['saving', 'panel.mjs', "if (item.op === 'save' && (conflicts.size || broken)) {", 'if (false) {', 'a save queued behind a description that shows a conflict is not sent'],
  'broken-hidden': ['saving', 'panel.mjs', "  $('broken').replaceChildren(...(broken ?", "  $('broken').replaceChildren(...(false ?", 'a file on disk that does not check is shown'],
  'blocked-unsaid': ['refused', 'panel.mjs', 'const text = broken ? [lead, ', 'const text = broken ? [', 'the refusal is said once at the top'],
  'blocked-open': ['refused', 'panel.mjs', 'part.disabled = broken !== null;', 'part.disabled = false;', 'every control is disabled while the description is refused'],
  'blocked-unmarked': ['refused', 'panel.mjs', 'blocks = blocking().some(p => within(p, f.path));', 'blocks = false;', "a blocking path's control is marked"],
  'blocked-no-all': ['refused', 'panel.mjs', 'const all = paths.length ?', 'const all = false ?', 'one put back for all that block it'],
  'blocked-save-unsaid': ['refused', 'panel.mjs', "$('unsaveable').textContent = broken ?", "$('unsaveable').textContent = false ?", 'Save says why it waits'],
  'repair-unsaid': ['refused', 'panel.mjs', ": ['description', 'refused', 'utf8'].includes(kind) ? BLOCKED.disk", ': false ? BLOCKED.disk', 'the look text on disk needs repair'],
  'six-digits': ['values', 'panel.mjs', 'send(eight ? `#${boxes.map(', 'send(eight ? `#${boxes.slice(0, 3).map(', 'a colour of four channels keeps its alpha'],
  'byte-clamped': ['values', 'panel.mjs', '(eight && byteOf(b.value) === null)', 'false', 'is refused at the control'],
  'left-out-unmarked': ['values', 'panel.mjs', "e.left.textContent = e.written === null ? 'left out: the default' : '';", "e.left.textContent = '';", 'a field left out says it shows its default'],
  'revision-advanced': ['values', 'panel.mjs', 'revision: item.revision ?? fields.get(item.path)?.seen ?? revision', 'revision', 'comes back stale'],
  'nested-hidden': ['shapes', 'panel.mjs', "return shapeOf({ ...g, outside: false }) === 'record' ?", 'return false ?', 'one control named'],
  'through-float': ['values', 'panel.mjs', "BigInt(`0${hex ? 'x' : 'b'}${digits}`)", "Number(`0${hex ? 'x' : 'b'}${digits}`)", 'a number the checker reads is the number shown'],
  'separators-kept': ['values', 'panel.mjs', "digits = (hex ?? binary ?? decimal).replace(/_/g, '')", 'digits = hex ?? binary ?? decimal', 'a number the checker reads is the number shown'],
  'why-untied': ['values', 'panel.mjs', 'const described = [control.why && `${id}-why`, ', 'const described = [', 'its reason describes it'],
  'refusal-cleared': ['values', 'panel.mjs', "      if (!e.refused) noteAt(e, '');", "      noteAt(e, '');", 'the refused channel is marked'],
  'was-untied': ['values', 'panel.mjs', 'el(\'span\', { id: `${idOf(f.path)}-was`, textContent: was })', "el('span', { textContent: was })", "a mark describes its field's controls"],
  storage: ['page', 'panel.mjs', '  built = shape;', '  built = shape;\n  localStorage.setItem(\'tuned\', String(revision));', 'the page receives the same events'],
  'wrong-bytes': ['page', 'page.mjs', 'const bytes = bytesOf(answer.part);', 'const bytes = bytesOf(answer.part.slice(2));', 'the page installs the bytes of the part answered'],
};

/** Waits for `test()` to hold, polling; refuses with `what` after `ms`. */
async function until(test, what, ms = 10000) {
  const end = Date.now() + ms;
  while (!(await test())) {
    if (Date.now() > end) throw new Error(`${what}: not within ${ms} ms`);
    await sleep(25);
  }
}

/** A session whose description states the hints the checker's will (LLP 1183.012 V3). */
class Hinted extends Session {
  static HINTS = {
    round: { group: 'times' }, relight: { group: 'times' }, bell_cooldown: { group: 'times' },
    bell_radius: { extent: [0, 20], step: 0.05, group: 'bell' }, sense_radius: { extent: [0, 30], step: 0.25, group: 'moths' },
  };
  async describe() {
    const answer = await super.describe();
    for (const row of answer.types?.Tuning ?? []) for (const f of row.fields) f.hints = { extent: null, step: null, group: null, kind: null, ...Hinted.HINTS[f.name] };
    return answer;
  }
}

/** Asks the serving build at `origin` as an agent does, with the token. */
const ask = (served, op, body = {}) =>
  fetch(`${served.origin}/tune/${op}`, { method: 'POST', headers: { 'X-Tune-Token': served.token }, body: JSON.stringify(body) }).then(r => r.json());

class Check {
  constructor(owner, steps, executable, seed) {
    Object.assign(this, { owner, steps, executable, seed });
  }

  /** Serves `session` (with the game's page in `dist`) for this check's lifetime. */
  async serve(session, dist = this.dist ?? '/nonexistent') {
    let served;
    await ownedServer(this.owner, () => (served = start({ session, dist, port: 0 })).server).ready;
    return served;
  }

  /** A page of the browser, served a seed's change where the seed names its file. */
  async page(group, options = {}, profile = false) {
    const page = await (profile ? this.browser.newProfilePage(options) : this.browser.newPage(options));
    page.on('pageerror', error => (this.errors ??= []).push(error.message));
    const seed = SEEDS[this.seed];
    if (seed) {
      await page.route(`**/tune/${seed[1] === 'panel.html' ? 'panel' : seed[1]}`, async route => {
        const response = await route.fetch(), text = await response.text();
        assert(text.includes(seed[2]), `the seed ${this.seed} changes nothing in ${seed[1]}`);
        await route.fulfill({ response, body: text.replace(seed[2], seed[3]) });
        if (!this.applied) console.error(JSON.stringify({ seed: this.seed, applied: seed[1] }));
        this.applied = true;
      });
    }
    return page;
  }

  /** The panel of `served`, open and described. */
  async panel(served, group, options = { viewport: DESK }, profile = false) {
    const page = await this.page(group, options, profile);
    await page.goto(served.address);
    await page.locator('.field').first().waitFor();
    return page;
  }

  async group(name, run) {
    this.browser = await this.steps.launch(this.executable, name);
    let reading;
    try {
      reading = await this.steps.group(name, () => run.call(this));
      assert.deepEqual(this.errors ?? [], [], `${name}: the panel threw`);
    } finally {
      await this.steps.close(name);
      this.errors = [];
    }
    return reading;
  }
}

const field = (page, path) => page.locator(`#f-${path.replace(/[^\w-]/g, c => `_${c.charCodeAt(0).toString(16)}_`)}`).locator('xpath=ancestor::div[contains(@class,"field")]');

/** Every V5 shape found by its accessible name, reached by Tab and changed from the keyboard; law 12. */
async function shapes() {
  const fixture = new Fixture(), served = await this.serve(fixture), page = await this.panel(served, 'shapes');
  const role = (r, name) => page.getByRole(r, { name, exact: true });
  const row = 'Daylight clear';
  const controls = [
    role('slider', `sun slider, sun, ${row}`), role('spinbutton', `sun, sun, ${row}`),
    page.getByLabel(`sun_at_noon colour well, sun, ${row}`, { exact: true }), role('spinbutton', `sun_at_noon red, sun, ${row}`),
    role('slider', `fog slider, air, ${row}`), role('spinbutton', `haze, ${row}`), role('switch', `shadows, ${row}`),
    role('combobox', `sky, ${row}`), page.getByLabel(`tint (srgb8) colour well, ${row}`, { exact: true }), role('spinbutton', `tint (srgb8) green, ${row}`),
    role('spinbutton', `weights item 4, ${row}`), role('slider', 'lens (angle) slider, lens, Framing garden'), role('spinbutton', 'fade (ticks), Framing garden'),
    role('spinbutton', `near.x, ${row}`),
  ];
  for (const c of controls) assert.equal(await c.count(), 1, `one control named ${c}`);
  for (const [path, why] of [['Daylight/clear/reach', 'value:'], ['Daylight/clear/steps', 'grows:'], ['Daylight/clear/mode', 'variant:']]) {
    const text = await field(page, path).textContent();
    assert(text.includes(why) && text.includes(fixture.fields.get(path).value), `${path} shows its text and why it is not changed here: ${text}`);
  }
  assert.equal(await page.locator('.field').count(), 6 * 13 + 6 * 4, 'a line a field of a dozen rows, a record\'s fields each a line');
  assert.equal(await page.locator('label').evaluateAll(ls => ls.filter(l => !l.control).length), 0, 'every label names a control');
  // Every control is reached by Tab, in order.
  const ids = await page.locator('input, select, button:not([disabled]):not([hidden])').evaluateAll(es => es.map(e => e.id || e.textContent));
  await page.locator('body').focus();
  const reached = new Set();
  for (let i = 0; i < ids.length + 4; i++) {
    await page.keyboard.press('Tab');
    reached.add(await page.evaluate(() => document.activeElement.id || document.activeElement.textContent));
  }
  assert.deepEqual(ids.filter(id => !reached.has(id)), [], 'every control is reached from the keyboard');
  // Each shape changed from the keyboard.
  const key = async (c, ...keys) => {
    await c.focus();
    for (const k of keys) await page.keyboard.press(k);
  };
  await key(controls[0], 'ArrowRight');
  // A number typed key by key: a description that comes while a box holds a part of one leaves it.
  await key(controls[3], 'ControlOrMeta+a', 'Backspace', '0', '.', '5');
  await key(controls[6], 'Space');
  await key(controls[7], 'o');
  await key(controls[9], 'ArrowUp');
  await key(controls[10], 'ArrowUp');
  await key(controls[12], 'ArrowUp');
  await key(controls[13], 'ArrowUp');
  await key(role('spinbutton', `fog, air, ${row}`), 'ControlOrMeta+a', 'Backspace', '0', '.', '2');
  const want = {
    'Daylight/clear/sun': '3.5', 'Daylight/clear/sun_at_noon': '[0.5, 0.95, 0.9]', 'Daylight/clear/shadows': 'false', 'Daylight/clear/sky': 'Overcast',
    'Daylight/clear/tint': '#ffab00', 'Daylight/clear/weights': '[1, 0.5, 0.25, 1]', 'Framing/garden/fade': '3s', 'Daylight/clear/fog': '0.2',
    'Daylight/clear/near/x': '2',
  };
  const wanted = JSON.stringify(Object.fromEntries(Object.entries(want).sort()));
  const held = async () => Object.fromEntries((await fixture.changed()).changed.map(c => [c.path, c.is]).sort());
  await until(async () => JSON.stringify(await held()) === wanted, 'every shape changed from the keyboard').catch(async e => assert.fail(`${e.message}: ${JSON.stringify(await held())}`));
  assert.equal(JSON.stringify(await held()), wanted, 'each value the session holds, past a slider\'s end too');
  await until(async () => (await page.locator('#count').textContent()) === '9 unsaved changes', 'the count of changes');
  assert.match(await field(page, 'Daylight/clear/sun').textContent(), /was 3\.4/, 'a changed value is marked with what it was');
  await key(page.getByRole('button', { name: `Put back sun, sun, ${row} to 3.4` }), 'Enter');
  await until(async () => (await controls[1].inputValue()) === '3.4' && fixture.fields.get('Daylight/clear/sun').value === '3.4', 'one press puts a value back');
  // Law 12: a fixture gains a hinted field, and its control appears with no change to the panel.
  fixture.gain('Daylight', { name: 'glow', type: 'f32', unit: '', variants: [], value: '0.5', hints: { extent: [0, 1], step: 0.05, group: 'sun', kind: null } });
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await until(async () => (await role('slider', `glow slider, sun, ${row}`).count()) === 1, 'a gained field\'s control appears');
  await key(role('slider', `glow slider, sun, ${row}`), 'ArrowRight');
  await until(() => fixture.fields.get('Daylight/clear/glow').value === '0.55', 'the gained control changes its field');
  return { fields: 6 * 13 + 6 * 4, controls: ids.length, reached: reached.size };
}

/** Contrast in the light and the dark scheme, and no overflow at a phone's width; the pictures. */
async function look() {
  const served = await this.serve(new Fixture()), pictures = option('--pictures');
  for (const scheme of ['light', 'dark']) {
    for (const [width, viewport] of [['desktop', DESK], ['phone', PHONE]]) {
      const page = await this.panel(served, 'look', { viewport, colorScheme: scheme });
      await page.locator('[aria-label^="sun slider, sun, Daylight clear"]').focus();
      await page.keyboard.press('ArrowRight');
      await until(async () => (await page.locator('.field.changed').count()) === 1, 'a marked change to picture');
      const low = await page.evaluate(contrastFaults);
      assert.deepEqual(low, [], `${scheme}, ${width}: text under its contrast`);
      const over = await page.evaluate(() => document.scrollingElement.scrollWidth - window.innerWidth);
      assert(over <= 0, `${scheme}, ${width}: the panel is ${over} px wider than the window`);
      if (pictures && !this.seed) await page.evaluate(() => window.scrollTo(0, 0));
      if (pictures && !this.seed) await page.screenshot({ path: join(pictures, `panel-${width}-${scheme}.png`), fullPage: true });
      await page.close();
    }
  }
}

/** In the page: each text and control whose colour is under 4.5 to 1 against what is behind it (3 to 1 for large text). */
function contrastFaults() {
  const rgb = c => c.match(/[\d.]+/g).map(Number);
  const lum = ([r, g, b]) => [r, g, b].map(v => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i], 0);
  const behind = e => {
    for (let at = e; at; at = at.parentElement) {
      const c = rgb(getComputedStyle(at).backgroundColor);
      if (c.length < 4 || c[3] > 0) return c;
    }
    return rgb(getComputedStyle(document.documentElement).backgroundColor);
  };
  const faults = [];
  for (const e of document.querySelectorAll('h1, h2, h3, legend, label, span, p, button, input:not([type=range]):not([type=color]):not([type=checkbox]), select, .text')) {
    const style = getComputedStyle(e);
    if (!e.getClientRects().length || style.visibility === 'hidden' || !(e.textContent.trim() || e.value)) continue;
    const [a, b] = [lum(rgb(style.color)), lum(behind(e))], ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    const large = parseFloat(style.fontSize) >= 24 || (parseFloat(style.fontSize) >= 18.66 && Number(style.fontWeight) >= 700);
    if (ratio < (large ? 3 : 4.5)) faults.push(`${e.tagName}#${e.id}.${e.className} "${(e.textContent || e.value).trim().slice(0, 30)}" ${ratio.toFixed(2)}`);
  }
  return faults.slice(0, 8);
}

/** A drag of 200 changes with the answers delayed: one set in flight at a time, and the last value wins. */
async function drag() {
  const { session } = await open(Hinted), served = await this.serve(session), page = await this.panel(served, 'drag');
  let flying = 0, most = 0;
  const sent = [];
  await page.route('**/tune/set', async route => {
    most = Math.max(most, ++flying);
    sent.push(JSON.parse(route.request().postData()).value);
    const response = await route.fetch();
    await sleep(20);
    flying -= 1;
    await route.fulfill({ response });
  });
  const slider = page.getByRole('slider', { name: 'bell_radius slider, bell, Tuning default', exact: true });
  await slider.focus();
  const began = Date.now();
  for (let i = 0; i < 200; i++) await page.keyboard.press('ArrowRight').then(() => i % 10 === 9 && sleep(10));
  const pressMs = Date.now() - began, last = await slider.inputValue();
  assert.equal(most, 1, 'one set in flight at a time');
  assert.equal(last, '18.25', 'the slider moved 200 steps');
  const holds = async () => (await session.changed()).changed.find(c => c.path === RADIUS)?.is;
  await until(async () => flying === 0 && (await holds()) === last, `the session holds the last value ${last}`);
  await sleep(200);
  assert.equal(most, 1, 'one set in flight at a time, to the last');
  assert(sent.length >= 2 && sent.length < 200, `the drag's changes were sent latest-first as answers came: ${sent.length} sets`);
  assert.equal(sent.at(-1), last, 'the last set sent is the last value');
  assert.equal(await page.locator('#count').textContent(), '1 unsaved change');
  return { changes: 200, sets: sent.length, pressMs };
}

/** A late answer changes nothing; a stale answer shows the newer value and sends nothing more; a refusal shows the checker's sentence (law 7, law 10). */
async function answers() {
  const { session } = await open(Hinted), served = await this.serve(session);
  const page = await this.page('answers', { viewport: DESK });
  let old = null, replay = false, hold = 0;
  await page.route('**/tune/describe', async route => {
    const response = await route.fetch(), body = await response.text();
    old ??= body;
    await sleep(hold);
    await route.fulfill({ response, body: replay ? old : body });
  });
  const sets = [];
  page.on('request', r => r.url().endsWith('/tune/set') && sets.push(JSON.parse(r.postData())));
  await page.goto(served.address);
  await page.locator('.field').first().waitFor();
  const box = page.getByRole('spinbutton', { name: 'bell_radius, bell, Tuning default', exact: true });
  const slider = page.getByRole('slider', { name: 'bell_radius slider, bell, Tuning default', exact: true });
  await slider.focus();
  await page.keyboard.press('ArrowRight');
  const holds = async path => (await session.changed()).changed.find(c => c.path === path)?.is;
  await until(async () => (await holds(RADIUS)) === '8.3', 'the panel set 8.3');
  // A late answer: the first describe's, older than what the panel holds, arrives again.
  replay = true;
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await sleep(400);
  assert.equal(await box.inputValue(), '8.3', 'an answer older than what the panel holds changes nothing');
  replay = false;
  // A stale answer: another caller changed the path after the revision the panel holds.
  const other = await ask(served, 'set', { path: RADIUS, value: '9', revision: session.revision });
  assert.equal(other.ok, true, JSON.stringify(other));
  const before = sets.length;
  hold = 1800;
  const stale = page.waitForResponse(async r => r.url().endsWith('/tune/set') && (await r.json()).refused === 'stale');
  await slider.focus();
  await page.keyboard.press('ArrowRight');
  await stale;
  await sleep(500);
  assert.equal(sets.length - before, 1, 'after a stale answer nothing more is sent until the control moves again');
  assert.equal(await box.inputValue(), '9', 'a stale answer shows the newer value, before any describe answers');
  assert.match(await field(page, RADIUS).textContent(), /changed after revision/, 'the stale answer says why');
  assert.equal(await holds(RADIUS), '9', 'the other caller\'s value stands');
  hold = 0;
  await sleep(2000);
  await slider.focus();
  await page.keyboard.press('ArrowRight');
  await until(async () => (await holds(RADIUS)) === '9.05', 'moved again, the control sends at the newer revision');
  // A refusal: the checker's sentence at its control, and the control keeps the session's value.
  const relight = page.getByRole('spinbutton', { name: 'relight (ticks), times, Tuning default', exact: true });
  await relight.focus();
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.insertText('99999');
  await until(async () => /does not fit `u16`/.test(await field(page, 'Tuning/default/relight').textContent()), 'the checker\'s sentence at the control');
  assert.equal(await relight.inputValue(), '0.5', 'the refused control shows the value the session has');
  assert.equal(await relight.getAttribute('aria-invalid'), 'true');
  assert.equal(await holds('Tuning/default/relight'), undefined, 'a refused value changes nothing');
}

/** A serving build that does not answer within the wait, and one stopped mid-drag: the panel says so and sends nothing more. */
async function gone() {
  {
    const { session } = await open(Hinted), served = await this.serve(session), page = await this.panel(served, 'gone');
    const held = [];
    await page.route('**/tune/set', route => void held.push(route));
    const slider = page.getByRole('slider', { name: 'sense_radius slider, moths, Tuning default', exact: true });
    await slider.focus();
    await page.keyboard.press('ArrowRight');
    await until(async () => /^Waiting for the serving build/.test(await page.locator('#status').textContent()), 'what the panel shows while it waits', 2000);
    await until(async () => /did not answer within 3 s: nothing more is sent/.test(await page.locator('#status').textContent()), 'a serving build that does not answer', 6000);
    const box = page.getByRole('spinbutton', { name: 'sense_radius, moths, Tuning default', exact: true });
    assert.deepEqual([await slider.inputValue(), await box.inputValue()], ['13', '13'], 'on a stop the controls show the values last answered');
    const n = held.length;
    for (let i = 0; i < 10; i++) await page.keyboard.press('ArrowRight');
    await sleep(300);
    assert.equal(held.length, n, 'nothing is sent once the serving build has gone');
    await Promise.all(held.map(r => r.abort().catch(() => {})));
    await page.unroute('**/tune/set');
    await page.getByRole('button', { name: 'Ask again' }).press('Enter');
    await until(async () => (await slider.inputValue()) === '13', 'asked again, the panel shows what the session holds');
  }
  const { session } = await open(Hinted), served = await this.serve(session), page = await this.panel(served, 'gone');
  let requests = 0;
  page.on('request', r => r.url().includes('/tune/') && (requests += 1));
  const slider = page.getByRole('slider', { name: 'bell_radius slider, bell, Tuning default', exact: true });
  await slider.focus();
  for (let i = 0; i < 20; i++) await page.keyboard.press('ArrowRight');
  served.server.stop(true);
  for (let i = 0; i < 20 && !/nothing more is sent/.test(await page.locator('#status').textContent()); i++) await page.keyboard.press('ArrowRight');
  await until(async () => /cannot be reached|did not answer/.test(await page.locator('#status').textContent()), 'the panel says the serving build has gone', 6000);
  const n = requests;
  for (let i = 0; i < 20; i++) await page.keyboard.press('ArrowRight');
  await sleep(300);
  assert.equal(requests, n, 'stopped mid-drag, the panel sends nothing more');
}

/** Marks, a conflict made on disk settled both ways, no save while one is open, a save, and a file that does not check (law 9). */
async function saving() {
  const { session, disk, edit } = await open(Hinted), served = await this.serve(session), page = await this.panel(served, 'saving');
  const status = () => page.locator('#status').textContent(), save = page.getByRole('button', { name: 'Save', exact: true });
  const press = async (name, ...keys) => {
    await page.getByRole('slider', { name, exact: true }).focus();
    for (const k of keys) await page.keyboard.press(k);
  };
  assert.equal(await save.isDisabled(), true, 'nothing to save');
  await press('bell_radius slider, bell, Tuning default', 'ArrowRight');
  await press('sense_radius slider, moths, Tuning default', 'ArrowRight');
  await until(async () => (await page.locator('#count').textContent()) === '2 unsaved changes', 'two changes counted');
  assert.match(await field(page, RADIUS).textContent(), /was 8\.25/, 'a change is marked with what it was');
  assert.equal(await save.isDisabled(), false);
  // A save pressed while the description that shows a conflict is on its way is not sent.
  let hold = 0, saves = 0;
  page.on('request', r => r.url().endsWith('/tune/save') && (saves += 1));
  await page.route('**/tune/describe', async route => {
    const response = await route.fetch();
    await sleep(hold);
    await route.fulfill({ response });
  });
  await edit('tuning.scene', 'bell_radius: 8.25, sense_radius: 13', 'bell_radius: 7, sense_radius: 12');
  hold = 800;
  const described = page.waitForRequest('**/tune/describe');
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await described;
  await save.click();
  const conflict = path => field(page, path).locator('.conflict');
  await until(async () => /the file holds 7; yours is 8\.3/.test(await conflict(RADIUS).textContent()), 'a conflict shows both values at its control');
  hold = 0;
  await sleep(300);
  assert.equal(saves, 0, 'a save queued behind a description that shows a conflict is not sent');
  assert.match(await status(), /^Not saved: a conflict is open/);
  assert.match(await conflict(SENSE).textContent(), /the file holds 12; yours is 13\.25/);
  assert.equal(await save.isDisabled(), true, 'no save while a conflict is open');
  await page.getByRole('button', { name: 'Keep yours, 13.25, at sense_radius, moths, Tuning default' }).press('Enter');
  await until(async () => (await conflict(SENSE).textContent()) === '', 'a conflict kept for its author\'s value ends');
  assert.equal(await save.isDisabled(), true, 'no save while one conflict is still open');
  await page.getByRole('button', { name: 'Take the file\'s, 7, at bell_radius, bell, Tuning default' }).press('Enter');
  await until(async () => (await page.locator('.conflict:not(:empty)').count()) === 0, 'each conflict settled by its author');
  assert.equal(await page.getByRole('spinbutton', { name: 'bell_radius, bell, Tuning default', exact: true }).inputValue(), '7');
  await until(async () => !(await save.isDisabled()), 'Save once the conflicts are settled');
  const pressed = await page.evaluate(() => {
    const b = document.getElementById('save');
    b.click();
    const first = b.disabled;
    b.click();
    return first;
  });
  assert.equal(pressed, true, 'Save is disabled from its press until its answer');
  await until(async () => /^Saved tuning\.scene/.test(await status()), 'a save says what it wrote');
  assert.equal(saves, 1, 'a second press sends nothing');
  assert.match(await disk('tuning.scene'), /bell_radius: 7, sense_radius: 13\.25 }/, 'the file holds the values chosen');
  await until(async () => (await page.locator('.field.changed').count()) === 0 && (await page.locator('#count').textContent()) === 'No changes', 'after a save the marks clear');
  // A file that does not check: the checker's refusal is shown and nothing is saved.
  await press('bell_radius slider, bell, Tuning default', 'ArrowRight');
  await until(async () => (await page.locator('#count').textContent()) === '1 unsaved change', 'a change before the file breaks');
  await edit('tuning.scene', 'sense_radius: 9.75', 'sense_radius: nine');
  const broken = await disk('tuning.scene');
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await until(async () => /the disk texts do not check/.test(await page.locator('#broken').textContent()), 'a file on disk that does not check is shown');
  assert.match(await page.locator('#broken').textContent(), /^The look text on disk needs repair/);
  assert.match(await page.locator('#broken').textContent(), /K-value-kind/, 'with the checker\'s refusal');
  assert.equal(await save.isDisabled(), true, 'no save over a file that does not check');
  assert.equal(await disk('tuning.scene'), broken, 'nothing was saved');
}

/** Law 13 and the page's subscriber: the game's page is the same with the panel open, and installs each newer part. */
async function gamePage() {
  const { session } = await open(Hinted), served = await this.serve(session, this.dist);
  const run = async withPanel => {
    const game = await this.page('page', { viewport: { width: 800, height: 700 } }, true);
    await game.addInitScript(() => {
      const heard = (window.heard = []), types = new Set();
      for (const target of [window, document]) for (const k in target) if (k.startsWith('on')) types.add(k.slice(2));
      for (const type of types) for (const [target, name] of [[window, 'window'], [document, 'document']]) {
        target.addEventListener(type, e => heard.push(`${name}: ${type} at ${e.target === window ? 'window' : e.target?.nodeName}`), true);
      }
      // The page's seam until it lands (LLP 1183.012 V2): `looks(bytes)` on the handle, recorded.
      let game;
      window.installs = [];
      Object.defineProperty(window, 'game', {
        configurable: true, get: () => game,
        set: p => (game = Promise.resolve(p).then(g => Object.assign(g, { looks: async bytes => void window.installs.push(Array.from(bytes)) }))),
      });
    });
    await game.goto(`${served.origin}/`);
    await game.evaluate(() => window.game);
    await until(() => game.evaluate(() => window.installs.length === 1), 'the page installs the session\'s part when it opens');
    const mark = await game.evaluate(() => window.heard.length);
    let panel = null;
    if (withPanel) {
      panel = await this.panel(served, 'page', { viewport: DESK }, true);
      await panel.getByRole('slider', { name: 'bell_radius slider, bell, Tuning default', exact: true }).focus();
      await panel.keyboard.press('ArrowRight');
    } else {
      assert.equal((await ask(served, 'set', { path: RADIUS, value: '8.3', revision: session.revision })).ok, true);
    }
    await until(() => game.evaluate(() => window.installs.length === 2), 'the page installs the part a change answered');
    await sleep(500);
    const seen = await game.evaluate(() => {
      const c = document.querySelector('canvas');
      return { dom: document.documentElement.outerHTML, canvas: [c.width, c.height, c.clientWidth, c.clientHeight], heard: window.heard, installed: window.installs.at(-1) };
    });
    // The page's own start orders its loads by timing; what it receives once open is held in order.
    Object.assign(seen, { opening: seen.heard.slice(0, mark).sort(), heard: seen.heard.slice(mark) });
    assert.deepEqual(seen.installed, Array.from(bytesOf(session.last.part)), 'the page installs the bytes of the part answered');
    await panel?.close();
    await game.close();
    await ask(served, 'revert', {});
    return { ...seen, installed: undefined };
  };
  const alone = await run(false), beside = await run(true);
  assert.deepEqual(beside.canvas, alone.canvas, 'the canvas is the same size with the panel open');
  assert.deepEqual(beside.opening, alone.opening, 'the page receives the same events as it opens');
  assert.deepEqual(beside.heard, alone.heard, 'the page receives the same events, in order, with the panel open');
  assert.equal(beside.dom, alone.dom, 'the page\'s DOM is the same with the panel open');
  return { opening: alone.opening.length, after: alone.heard.length, canvas: alone.canvas };
}

/** The text the elements `aria-describedby` names hold, of the element `locator` finds. */
const description = locator => locator.evaluate(e => (e.getAttribute('aria-describedby') ?? '').split(/\s+/).map(id => document.getElementById(id)?.textContent ?? '').join(' ').trim());

/** A colour keeps its channels and its form, a box that holds no number cancels its queued change,
 * a description that holds a focused control's value leaves its text, every spelling the checker
 * reads is shown, a list left out shows its default, a change made on an older description comes
 * back stale, and a reason and a mark belong to their field. */
async function values() {
  const fixture = new Fixture(VALUES), served = await this.serve(fixture), page = await this.panel(served, 'values');
  const box = name => page.getByRole('spinbutton', { name: `${name}, Paint wall`, exact: true });
  const holds = name => fixture.fields.get(`Paint/wall/${name}`).value, at = name => field(page, `Paint/wall/${name}`);
  const sets = [];
  page.on('request', r => r.url().endsWith('/tune/set') && sets.push(JSON.parse(r.postData())));
  const key = async (c, ...keys) => {
    await c.focus();
    for (const k of keys) await page.keyboard.press(k);
  };
  const type = async (c, text) => {
    await key(c, 'ControlOrMeta+a');
    await page.keyboard.insertText(text);
  };
  const shown = { count: '16', many: '1000', huge: '18446744073709551615', 'pair item 1': '1000', 'pair item 2': '16', 'wait (ticks)': '1000', 'tint (srgb8) alpha': '68', 'mask (srgb8) alpha': '255', 'glow alpha': '0.75' };
  const read = { 'many slider': await page.getByRole('slider', { name: 'many slider, Paint wall', exact: true }).inputValue() };
  for (const name of Object.keys(shown)) read[name] = await box(name).inputValue();
  assert.deepEqual(read, { 'many slider': '1000', ...shown }, 'a number the checker reads is the number shown');
  // A colour of four channels: one channel changed, the others sent as they are; its answer is held
  // until a channel that holds no byte has been refused.
  await page.route('**/tune/set', async route => {
    const response = await route.fetch();
    await sleep(800);
    await route.fulfill({ response });
  });
  const answered = page.waitForResponse('**/tune/set');
  await key(box('tint (srgb8) red'), 'ArrowUp');
  await until(() => holds('tint') === '#12223344', 'a colour of four channels keeps its alpha');
  const before = sets.length;
  // A number box and a list's box typed `4`, then `4e`, while that answer waits: what they queued is cancelled.
  for (const name of ['count', 'offsets item 1']) {
    await type(box(name), '4');
    await page.keyboard.type('e');
    assert.equal(await box(name).evaluate(b => b.validity.badInput), true, `${name} holds 4e`);
  }
  for (const typed of ['300', '170.5']) {
    await type(box('tint (srgb8) green'), typed);
    await until(async () => (await at('tint').textContent()).includes(`green ${typed} is not a byte`), `a channel of ${typed} is refused at the control`);
    assert.equal(await box('tint (srgb8) green').inputValue(), typed);
  }
  await answered;
  await page.unroute('**/tune/set');
  await sleep(300);
  assert.deepEqual(sets.slice(before).filter(s => s.path === 'Paint/wall/count'), [], 'a number box that holds no number cancels its queued change');
  assert.deepEqual(sets.slice(before).filter(s => s.path === 'Paint/wall/offsets'), [], 'a list box that holds no number cancels its queued change');
  assert.deepEqual(sets.slice(before), [], 'a channel that holds no byte sends nothing');
  assert.match(await at('count').textContent(), /count is not a number: nothing is sent/, 'the box says why');
  assert.equal(await box('tint (srgb8) green').getAttribute('aria-invalid'), 'true', 'the refused channel is marked');
  assert.equal(await box('tint (srgb8) green').inputValue(), '170.5', 'the refused channel keeps what was typed after an earlier change is answered');
  // A description that comes while its author is in the channel, holding its value, leaves its text.
  await box('tint (srgb8) green').focus();
  const describedNow = page.waitForResponse('**/tune/describe');
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await describedNow;
  await sleep(100);
  assert.equal(await box('tint (srgb8) green').inputValue(), '170.5', "a description that holds its value leaves a focused control's text");
  assert.match(await at('tint').textContent(), /green 170\.5 is not a byte/);
  await type(box('tint (srgb8) green'), '3.5e1');
  await key(box('tint (srgb8) alpha'), 'ArrowDown');
  await until(() => holds('tint') === '#12233343', 'alpha changed alone');
  assert.equal(await box('tint (srgb8) green').inputValue(), '3.5e1', 'a byte spelled by its value is shown as typed once answered');
  await until(async () => (await at('tint').textContent()).includes('was #11223344'), 'the change is marked');
  if (option('--pictures') && !this.seed) {
    await page.evaluate(() => window.scrollTo(0, 0));
    await page.screenshot({ path: join(option('--pictures'), 'panel-colour-alpha.png'), fullPage: true });
  }
  assert.match(await description(box('tint (srgb8) alpha')), /was #11223344/, "a mark describes its field's controls");
  assert.match(await description(page.getByRole('group', { name: 'tint (srgb8)', exact: true })), /was #11223344/, 'a mark describes its field');
  const reach = page.getByRole('group', { name: 'reach', exact: true });
  assert.equal(await reach.count(), 1, 'a value that cannot be changed here is a group named for its field');
  assert.match(await description(reach), /^value: this is not one value alone/, 'its reason describes it');
  await key(box('mask (srgb8) blue'), 'ArrowUp');
  await until(() => holds('mask') === '#aabbcdff', 'a colour of four channels written with six digits keeps its alpha of 255');
  await type(box('glow red'), '0.5');
  await until(() => holds('glow') === '[0.5, 0.5, 0.25, 0.75]', 'a colour of four fractions is sent as a list of four');
  // A field left out shows its default, and says so.
  const offsets = () => Promise.all([1, 2, 3].map(i => box(`offsets item ${i}`).inputValue()));
  assert.deepEqual([await box('base (srgb8) red').inputValue(), (await offsets()).join()], ['0', '0.0,0.0,0.0'], 'a field left out shows its default');
  assert.match(await description(box('offsets item 2')), /^left out: the default/, 'a field left out says it shows its default');
  await page.getByLabel('base (srgb8) colour well, Paint wall', { exact: true }).fill('#336699');
  await until(() => holds('base') === '#336699', 'a colour left out is sent as hex');
  // A defaulted list set, then put back to its default.
  for (const i of [1, 2, 3]) await type(box(`offsets item ${i}`), String(i));
  await until(() => holds('offsets') === '[1, 2, 3]', 'a defaulted list is set');
  assert.doesNotMatch(await description(box('offsets item 2')), /left out/, 'a field written is not marked left out');
  await key(page.getByRole('button', { name: 'Put back offsets, Paint wall to [0.0, 0.0, 0.0]' }), 'Enter');
  await until(async () => holds('offsets') === '[0.0, 0.0, 0.0]' && (await offsets()).join() === '0.0,0.0,0.0', 'a list put back shows its default');
  assert.match(await description(box('offsets item 2')), /^left out: the default/, 'a field left out says it shows its default');
  // Another caller changes the colour; the author changes it while the description that shows it is on its way.
  let hold = 0;
  await page.route('**/tune/describe', async route => {
    const response = await route.fetch();
    await sleep(hold);
    await route.fulfill({ response });
  });
  assert.equal((await ask(served, 'set', { path: 'Paint/wall/tint', value: '#12ff3343', revision: fixture.revision })).ok, true);
  hold = 1000;
  const described = page.waitForRequest('**/tune/describe');
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await described;
  await key(box('tint (srgb8) red'), 'ArrowUp');
  await until(async () => /changed after revision/.test(await at('tint').textContent()), 'a change made on an older description comes back stale');
  hold = 0;
  assert.equal(holds('tint'), '#12ff3343', "the other caller's change stands");
  await until(async () => (await box('tint (srgb8) green').inputValue()) === '255', 'the control shows the newer value');
  return { sets: sets.length };
}

/** A refused description: said once at the top in the session's words, every control disabled, each
 * blocking path's control marked with its put back, one put back for all, and Save disabled with
 * why; put back, it is adopted. With no path blocking it, the look text on disk needs repair, and
 * nothing that cannot work is offered. */
async function refused() {
  const fixture = new Fixture(), served = await this.serve(fixture), page = await this.panel(served, 'refused');
  const row = 'Daylight clear', SUN = 'Daylight/clear/sun', top = page.locator('#broken');
  const sun = page.getByRole('spinbutton', { name: `sun, sun, ${row}`, exact: true });
  await page.getByRole('slider', { name: `sun slider, sun, ${row}`, exact: true }).focus();
  await page.keyboard.press('ArrowRight');
  await page.getByRole('spinbutton', { name: `near.x, ${row}`, exact: true }).focus();
  await page.keyboard.press('ArrowUp');
  await until(async () => (await page.locator('#count').textContent()) === '2 unsaved changes', 'two changes');
  const message = 'the new description cannot retain these pending paths: revert them or restore their description before setting or saving';
  fixture.refuse([SUN, 'Daylight/clear/near/x'], message, [{ text: 'error[K-value-kind]: `sun` is u32 now\n  fix  write a whole number' }]);
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await until(async () => (await top.textContent()).includes(message), 'the refusal is said once at the top');
  assert.match(await top.textContent(), /^The new description is refused: 2 unsaved changes cannot be kept under it\./, 'the refusal is said once at the top');
  assert.match(await top.textContent(), /K-value-kind/, 'with the session\'s diagnostics, as text');
  assert.equal(await page.locator('input:not([disabled]), select:not([disabled])').count(), 0, 'every control is disabled while the description is refused');
  assert.equal(await page.locator('.field.blocking').count(), 2, "a blocking path's control is marked");
  assert.match(await field(page, SUN).textContent(), /was 3\.4; it blocks the new description/, "a blocking path's control is marked");
  assert.equal(await page.getByRole('button', { name: `Put back sun, sun, ${row} to 3.4` }).count(), 1, 'each blocking path offers its put back');
  const all = page.getByRole('button', { name: 'Put back all that block the new description', exact: true });
  assert.equal(await all.count(), 1, 'one put back for all that block it');
  assert.equal(await page.getByRole('button', { name: 'Save', exact: true }).isDisabled(), true);
  assert.equal(await page.locator('#unsaveable').textContent(), 'Save waits until what blocks the new description is put back', 'Save says why it waits');
  assert.deepEqual(await page.evaluate(contrastFaults), [], 'refused: text under its contrast');
  const pictures = option('--pictures');
  if (pictures && !this.seed) {
    await page.evaluate(() => window.scrollTo(0, 0));
    await page.screenshot({ path: join(pictures, 'panel-refused-description.png') });
  }
  await all.press('Enter');
  await until(async () => (await top.textContent()) === '' && fixture.broken === null, 'put back, the description is adopted');
  assert.equal(await sun.isDisabled(), false, 'adopted, the controls take changes again');
  assert.equal(await sun.inputValue(), '3.4');
  // Saved text the description refuses: no path blocks it, so nothing that cannot work is offered.
  fixture.refuse([], 'the new description refuses the disk texts: fix them to adopt it before setting or saving; revert remains available');
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await until(async () => /refuses the disk texts/.test(await top.textContent()), 'the refusal with no path blocking it');
  assert.match(await top.textContent(), /^The look text on disk needs repair/, 'the look text on disk needs repair');
  assert.equal(await page.locator('#broken button').count(), 0, 'nothing that cannot work is offered');
  assert.equal(await page.locator('#unsaveable').textContent(), 'Save waits until the look text on disk is repaired', 'Save says why it waits');
  fixture.repair();
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await until(async () => (await top.textContent()) === '' && !(await sun.isDisabled()), 'repaired, the panel takes changes again');
}

const GROUPS = { shapes, look, drag, answers, gone, saving, values, refused, page: gamePage };

/** Runs every seed in a process of its own. A seed is refused only when the browser was served its
 * change and the run failed on the assertion the seed is for; a failure of setup refuses nothing. */
async function seeds(names) {
  const rows = [];
  for (const name of names.length ? names : Object.keys(SEEDS)) {
    const child = Bun.spawn([process.execPath, import.meta.path, '--seed', name], { stdout: 'pipe', stderr: 'pipe' });
    const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
    const lines = `${err}\n${out}`.split('\n').flatMap(line => {
      try {
        return [JSON.parse(line)];
      } catch {
        return [];
      }
    });
    const applied = lines.some(l => l.seed === name && l.applied), reason = lines.find(l => l.status === 'FAIL' && l.reason)?.reason ?? '';
    const refused = code === 1 && applied && reason.includes(SEEDS[name][4]);
    rows.push({ seed: name, group: SEEDS[name][0], refused, applied, reason: reason.slice(0, 600) });
    console.log(JSON.stringify(rows.at(-1)));
  }
  const passed = rows.filter(r => !r.refused);
  console.log(JSON.stringify({ status: passed.length ? 'FAIL' : 'PASS', seeds: rows.length, refused: rows.length - passed.length, notRefused: passed.map(r => r.seed) }));
  process.exit(passed.length ? 1 : 0);
}

if (import.meta.main) {
  if (argv.includes('--seeds')) await seeds(argv.slice(argv.indexOf('--seeds') + 1).filter(a => !a.startsWith('--')));
  const seed = option('--seed'), only = seed ? SEEDS[seed]?.[0] : option('--group');
  assert(!seed || SEEDS[seed], `unknown seed ${seed}; fix: name one of ${Object.keys(SEEDS).join(', ')}`);
  const owner = new Owner(), steps = new Steps('', owner), started = performance.now();
  const result = await owner.run(async () => {
    const selected = choose({ needs: ['gpu'] });
    assert(!selected.unavailable, selected.unavailable);
    const limits = { acquire: 600000, release: 60000, force: 60000 };
    await owner.acquire({ name: 'resident checker', begin: shared_, release: tidy, force: tidy, limits }).ready;
    const check = new Check(owner, steps, selected.executable, seed), readings = {};
    for (const [name, run] of Object.entries(GROUPS).filter(([name]) => !only || name === only)) {
      if (name === 'page') {
        check.dist = await ownedDirectory(owner).ready;
        const args = [process.execPath, 'game/web/build.mjs', '--game', 'drift', '--development'];
        await steps.step(args.join(' '), 'the development page to build', 300000, () => runCommand(owner, args, { GAME_WEB_DIST: check.dist }));
      }
      readings[name] = (await check.group(name, run)) ?? 'passed';
    }
    console.log(JSON.stringify({ status: 'PASS', seed, groups: readings, elapsedMs: Math.round(performance.now() - started) }));
  });
  reportCleanup(result);
  process.exit(result.status);
}
