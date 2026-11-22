import assert from 'node:assert/strict';

const fields = [
  ['password', 'draft', ''],
  ['second-writer', 'draft', ''],
  ['code', 'code', 'initial code'],
  ['card', 'card', ''],
  ['replacement', 'replacement', ''],
  ['current', 'current', ''],
  ['private', 'private', ''],
];
const model = (page, id) => page.evaluate(`matrix.text('${id}-model')`);
const inputValue = (page, id) => page.evaluate(`matrix.node('${id}').value`);
const scalarOptions = {fixture:'scalar-password', path:'/items/a'};
const graphOptions = {...scalarOptions, fixture:'visit-write-graph'};
const push = page => page.evaluate("void matrix.node('next').click()");
const click = (page, id) => page.evaluate(`void matrix.node('${id}').click()`);
const display = page => page.evaluate("matrix.text('display')");

async function type(page, field, text) {
  await page.evaluate(`void matrix.node('${field}').select()`);
  await page.call('Input.insertText', {text});
  assert.equal(await inputValue(page, field), text, 'the browser delivers real text input');
}

function historyRecords() {
  return {
    entry: navigation.currentEntry.getState(),
    history: history.state,
    entries: navigation.entries().map(entry => entry.getState()),
    session: {...sessionStorage},
    local: {...localStorage},
  };
}

const contains = async (page, text) =>
  (await page.evaluate(`JSON.stringify((${historyRecords})())`)).includes(text);

async function observeDeparture(page, text) {
  await page.evaluate(`addEventListener('pagehide', () => {
    const stored = JSON.stringify((${historyRecords})()).includes(${JSON.stringify(text)});
    sessionStorage.setItem('test-departure', String(stored));
  }, {once:true})`);
}

async function assertDeparture(page, phase) {
  const stored = await page.evaluate(`(() => {
    const stored = sessionStorage.getItem('test-departure');
    sessionStorage.removeItem('test-departure');
    return stored;
  })()`);
  assert.equal(stored, 'false', phase);
}

function scalar(field, slot, initial) {
  return async ({page, frame, toolbar}) => {
    const value = `typed-${field}-fixture`;
    assert.equal(await model(page, slot), initial, 'the initial model is shown on activation');
    const cold = await page.evaluate(`fetch(location.href).then(r=>r.text()).then(html=>
      new DOMParser().parseFromString(html,'text/html').querySelector('[data-testid="${field}"]').value)`);
    assert.equal(cold, initial, 'cold markup and activation show the same initial input');
    await type(page, field, value);
    assert.equal(await model(page, slot), value, 'the field writes the authored slot');
    assert.equal(await contains(page, value), false, `typing ${field} leaves no value in history`);
    await type(page, 'ordinary', 'first visit');
    await observeDeparture(page, value);
    await page.reload();
    await frame(page);
    await assertDeparture(page, 'pagehide leaves no excluded value in history');
    assert.equal(await inputValue(page, field), initial, 'reload restores the initial value of the excluded input');
    assert.equal(await inputValue(page, 'ordinary'), '', 'reload initializes the ordinary root slot');
    await type(page, field, value);
    await push(page);
    assert.equal(await model(page, slot), value, 'a new visit shares the live root slot');
    assert.equal(await contains(page, value), false, 'push leaves no value in either entry');
    await type(page, 'ordinary', 'second visit');
    await page.reload();
    await frame(page);
    assert.equal(await inputValue(page, 'ordinary'), '', 'reload initializes the ordinary root slot');
    await toolbar(page, -1);
    assert.equal(await inputValue(page, field), initial, 'Back restores the initial value of the excluded input');
    assert.equal(await inputValue(page, 'ordinary'), '', 'Back shares the new document’s root slot');
    assert.equal(await contains(page, value), false, 'Back leaves no value in history');
    await toolbar(page, 1);
    assert.equal(await inputValue(page, 'ordinary'), '', 'Forward shares the new document’s root slot');
    assert.deepEqual(page.errors(), [], 'the browser reports no page errors');
  };
}

async function legacy({page, frame, toolbar}) {
  const legacyValue = 'legacy-password-fixture';
  const inject = () => page.evaluate(`(() => {
    const state = navigation.currentEntry.getState();
    state.visitState = [ ${JSON.stringify(legacyValue)}];
    state.kept = {0: ['old kept row']};
    navigation.updateCurrentEntry({state});
  })()`);
  await type(page, 'ordinary', 'kept alongside legacy value');
  await inject();
  await page.reload();
  await frame(page);
  assert.equal(await model(page, 'draft'), '', 'startup ignores the legacy password slot');
  assert.equal(await contains(page, legacyValue), false, 'startup replaces the legacy current stamp');
  assert.equal(await inputValue(page, 'ordinary'), '', 'the ordinary root slot also starts from its declaration');
  const departing = await page.evaluate('navigation.currentEntry.key');
  await page.evaluate("void matrix.node('ordinary').focus()");
  await inject();
  await push(page);
  const departed = await page.evaluate(`navigation.entries().find(entry=>entry.key===${JSON.stringify(departing)}).getState()`);
  assert.notEqual(await page.evaluate('navigation.currentEntry.key'), departing, 'the push leaves the original entry');
  assert.ok(departed.focus?.length, 'the departed entry recorded focus');
  assert.deepEqual(['visitState', 'kept'].filter(field => field in departed), [],
    'departure capture removes old value fields');
  await toolbar(page, -1);
  assert.equal(await model(page, 'draft'), '', 'traversal ignores the legacy password slot');
  assert.equal(await contains(page, legacyValue), false, 'traversal replaces the legacy current stamp');
}

async function key(page, field, value) {
  await page.evaluate(`void matrix.node('${field}').focus()`);
  await page.call('Input.dispatchKeyEvent', {type:'keyDown', key:value, text:value});
  await page.call('Input.dispatchKeyEvent', {type:'keyUp', key:value});
}

async function writeGraph({page, frame, toolbar}) {
  await key(page, 'password', 'x');
  assert.equal(await model(page, 'typed'), 'key:x', 'the password key handler receives the key');
  assert.equal(await model(page, 'released'), 'keyup:x', 'the password keyup handler receives the key');
  await key(page, 'capture', 'y');
  assert.equal(await model(page, 'captured'), 'capture:y', 'the password capture handler receives the key');
  const keeps = (slot, expected) => contains(page, JSON.stringify(expected))
    .then(found => assert.equal(found, false, `history excludes ${slot}`));
  await keeps('key', 'key:x');
  await keeps('keyup', 'keyup:x');
  await keeps('keycapture', 'capture:y');
  await type(page, 'password', 'private-graph-value');
  await type(page, 'ordinary', 'ordinary-graph-value');
  await type(page, 'computed', 'computed-graph-value');
  assert.equal(await page.evaluate("matrix.node('computed').autocomplete"), 'name');
  await click(page, 'save');
  await keeps('saved', 'private-graph-value');
  await click(page, 'copy');
  assert.equal(await model(page, 'saved'), 'private-graph-value');
  assert.equal(await model(page, 'copied'), 'private-graph-value');
  assert.equal(await model(page, 'error'), 'Error: private-graph-value');
  assert.equal(await model(page, 'confirmed'), 'change:private-graph-value');
  await keeps('change', 'change:private-graph-value');
  await keeps('error', 'Error: private-graph-value');
  assert.equal(await contains(page, 'private-graph-value'), false,
    'sensitive copies stay out of history');
  assert.equal(await contains(page, 'computed-graph-value'), false, 'computed autocomplete opts out before it resolves');
  await push(page);
  await toolbar(page, -1);
  assert.equal(await model(page, 'unrelated'), 'public', 'the document keeps the independent root write across Back');
  await page.reload();
  await frame(page);
  for (const slot of ['saved','copied','error','typed','released','captured','confirmed']) {
    assert.equal(await model(page, slot), '', `history restores the initial ${slot}`);
  }
  assert.equal(await model(page, 'unrelated'), '', 'the independent root slot starts again on reload');
  assert.equal(await model(page, 'draft'), 'initial');
  assert.equal(await inputValue(page, 'computed'), '');
  assert.equal(await display(page), ':7', 'a root slot only read by a derive starts from its declaration');
  assert.deepEqual(page.errors(), []);
}

async function computedType({page, frame}) {
  assert.equal(await page.evaluate("matrix.node('password').type"), 'text');
  await type(page, 'password', 'computed-type-value');
  assert.equal(await model(page, 'draft'), 'computed-type-value');
  assert.equal(await contains(page, 'computed-type-value'), false, 'computed type opts out before it resolves');
  await click(page, 'refuse');
  assert.equal(await page.evaluate("matrix.node('password').type"), 'password');
  await page.reload();
  await frame(page);
  assert.equal(await inputValue(page, 'password'), '');
}

const URL_FIXTURE_VALUE = 'typed-url-value';
function authoredUrl(button, assertion) {
  return async ({page}) => {
    await type(page, 'password', URL_FIXTURE_VALUE);
    await click(page, button);
    const found = await page.evaluate(`({url:location.pathname+location.search, router:navigation.currentEntry.getState().router})`);
    const path = button === 'next' ? '/items/typed-url-value' : '/items/b?q=typed-url-value';
    assert.equal(found.url, path, 'the route action reaches its authored destination');
    if (button !== 'next') assert.equal(await page.evaluate("matrix.text('query')"), URL_FIXTURE_VALUE);
    assert.equal(JSON.stringify(found.router).includes(URL_FIXTURE_VALUE), false, assertion);
  };
}

function keyedPath(record) {
  return async ({page, frame}) => {
    await type(page, 'password', 'row-key-value');
    await page.evaluate("matrix.node('row-open').focus();matrix.node('scroll').scrollTo(0,140)");
    await frame(page);
    assert.equal(await page.evaluate("matrix.node('scroll').scrollTop"), 140, 'the keyed pane reaches its requested offset');
    await click(page, 'row-open');
    assert.equal(await page.evaluate('location.pathname'), '/detail');
    const saved = await page.evaluate(`navigation.entries()[0].getState().${record}`);
    if (record === 'focus') assert.ok(saved.length);
    else assert.ok(saved.nodes.some(row=>row[2]===140), 'the saved keyed pane holds the measured offset');
    assert.equal(JSON.stringify(saved).includes('row-key-value'), false, `sensitive row keys stay out of ${record} paths`);
  };
}

// LLP 1172.007.000 D5: a recorded focus or scroll path stops at a row keyed by a private value.
const rowKeyValue = 'RowKeyProbe-N7q4';
const rowPathAnchor = 'path.unshift(node.dataset.k);}';
const rowPathStop = `{const at=path.findIndex(key=>key.includes(${JSON.stringify(rowKeyValue)}));if(at>=0)path.length=at;}`;
const holding = ({url, state}) => [
  ...Object.entries(state).flatMap(([field, value]) => value && typeof value === 'object' && !Array.isArray(value)
    ? Object.entries(value).map(([inner, held]) => [`${field}.${inner}`, held]) : [[field, value]])
    .filter(([, held]) => JSON.stringify(held).includes(rowKeyValue)).map(([field]) => field),
  ...(url.includes(rowKeyValue) ? ['address'] : []),
];

function privateRow(kind) {
  return async ({page, frame, toolbar, wait}) => {
    const entry = () => page.evaluate(`(entry => ({key:entry.key, url:entry.url, state:entry.getState()}))(navigation.currentEntry)`);
    const departing = (await entry()).key;
    await type(page, 'password', rowKeyValue);
    if (kind === 'change-value') {
      await page.evaluate("matrix.node('password').blur()");
      assert.equal(await wait(page, `matrix.text('carried')===${JSON.stringify(rowKeyValue)}`), true,
        'the ancestor change listener stores the carried value');
    }
    if (kind === 'scroll-key') {
      await frame(page);
      await page.evaluate("matrix.node('source-list').scrollTo(0,170)");
      assert.equal(await wait(page, `matrix.text('carried').startsWith(${JSON.stringify(rowKeyValue+'-')})`), true,
        'the scroll handler stores the first visible row key');
    }
    assert.equal(await wait(page, "!!matrix.node('strip')"), true, 'the keyed row mounts');
    await page.evaluate("matrix.node('strip').scrollTo(70,0);matrix.node('inside').focus()");
    await frame(page);
    assert.deepEqual(await page.evaluate("[matrix.node('strip').scrollLeft,document.activeElement.dataset.testid]"), [70,'inside'],
      'the row scroller is moved and the row button is focused at departure');
    await click(page, 'inside');
    assert.equal(await wait(page, "location.pathname==='/detail' && !!matrix.node('detail')"), true, 'the row button opens Detail');
    const departed = await page.evaluate(`(entry => ({url:entry.url, state:entry.getState()}))(
      navigation.entries().find(entry=>entry.key===${JSON.stringify(departing)}))`);
    assert.ok(departed.state?.router, 'the departing entry holds its application record');
    assert.deepEqual(holding(departed), [],
      'a recorded focus or scroll path stops at a row keyed by a private value; the departing entry holds the typed value');
    await toolbar(page, -1);
    const returned = await entry();
    assert.equal(returned.key, departing, 'Back makes the departing entry current');
    assert.deepEqual(holding(returned), [],
      'a recorded focus or scroll path stops at a row keyed by a private value; the entry holds the typed value after Back');
    assert.deepEqual(page.errors(), [], 'the browser reports no page errors');
  };
}

async function olderEntry({page, frame, server, site, root}) {
  const departure = await page.evaluate('navigation.currentEntry.key');
  const departed = () => page.evaluate(`navigation.entries().find(entry=>entry.key===${JSON.stringify(departure)}).getState()`);
  await type(page, 'password', 'unvisited-legacy-value');
  assert.equal(await contains(page, 'unvisited-legacy-value'), true, 'the legacy entry contains the seeded value');
  await push(page);
  const old = await departed();
  assert.ok(old.visitState?.includes('unvisited-legacy-value'), 'the earlier publication carries the seeded value at departure');
  server.site = site(root);
  server.seed = false;
  await page.reload();
  await frame(page);
  assert.equal(await page.evaluate('location.pathname'), '/items/b');
  assert.deepEqual(await departed(), old, 'an unvisited entry is never rewritten');
}

function releaseSwitch(direction) {
  return async ({page, frame, server, site, root}) => {
    const password = 'release-switch-value';
    const checkEntry = async () => {
      const fields = await page.evaluate('Object.keys(navigation.currentEntry.getState())');
      assert.deepEqual(fields.filter(field => field === 'visitState' || field === 'kept'), [],
        'both releases keep slot values out of the entry');
    };
    await type(page, 'password', password);
    await type(page, 'ordinary', 'before publication switch');
    assert.equal(await display(page), `before publication switch:${password.length}`);
    await checkEntry();
    const main = process.env.EXACT_VISIT_MAIN_CASES;
    assert.ok(main, 'set EXACT_VISIT_MAIN_CASES to the main history matrix');
    server.site = site(direction === 'rollback' ? main : root);
    server.seed = false;
    await page.reload();
    await frame(page);
    assert.equal(await display(page), ':7', 'both releases initialize the root slots on reload');
    assert.equal(await page.evaluate('location.pathname'), '/items/a');
    await checkEntry();
    assert.equal(await inputValue(page, 'password'), 'initial');
    assert.deepEqual(page.errors(), [], 'activation succeeds across releases');
  };
}

async function refusalAndAbort({page, frame, wait}) {
  await push(page);
  await type(page, 'ordinary', 'accepted input');
  await type(page, 'password', 'live-only draft');
  const visits = () => page.evaluate('navigation.entries().map(entry=>entry.getState().kept)');
  const before = await visits();
  await page.evaluate("void matrix.node('refuse').click()");
  assert.equal(await model(page, 'draft'), 'live-only draft', 'a refused turn preserves the draft');
  assert.deepEqual(await visits(), before, 'a refused write leaves the visit records intact');
  await page.evaluate("matrix.holdBack(); void (matrix.abortResult=navigation.back().committed.catch(error=>error.message));");
  assert.equal(await wait(page, 'matrix.held?.started'), true, 'the browser holds a real traversal');
  await page.evaluate("matrix.held.release('aborted privacy traversal')");
  assert.equal(await page.evaluate('matrix.abortResult'), 'aborted privacy traversal');
  await frame(page);
  assert.equal(await inputValue(page, 'ordinary'), 'accepted input');
  assert.equal(await inputValue(page, 'password'), 'live-only draft');
  assert.deepEqual(await visits(), before, 'an aborted traversal leaves the visit records intact');
}

async function requestArgument({page, wait}) {
  assert.equal(await page.evaluate("matrix.text('visit-marker')"), '/*private-visit{*/');
  await page.evaluate(`(() => {
    const fetchNative = window.fetch;
    window.fetch = (url, options) => fetchNative.call(window, new URL(url).pathname, options);
  })()`);
  const value = 'resource-password-fixture';
  await type(page, 'password', value);
  assert.equal(await wait(page, "matrix.text('answer')==='argument-resource-password-fixture'"), true,
    'a real resource response confirms the derived argument was used');
  assert.deepEqual(page.errors(), [], 'the browser reports no page errors');
  return value;
}

async function resource(context) {
  const value = await requestArgument(context);
  assert.equal(await contains(context.page, value), false, 'resource arguments and replies stay outside browser history');
}

async function expanded({page, origin, frame, toolbar, wait}) {
  const value = 'expanded-password-fixture';
  await page.evaluate("void matrix.node('choice').click()");
  assert.equal(await model(page, 'choice'), 'true', 'the native control commits its model');
  await type(page, 'password', value);
  await page.evaluate("matrix.node('scroll').scrollTo(90,140);scrollTo(0,300);");
  await frame(page);
  assert.equal(await contains(page, value), false, 'expanded input leaves no value in history or storage');
  await page.evaluate("void matrix.node('next').click()");
  assert.equal(await page.evaluate('location.pathname'), '/detail');
  const [prior, current] = await page.evaluate('navigation.entries().map(entry=>entry.getState())');
  assert.ok(prior.focus.length, 'the source has a focus opener record');
  assert.deepEqual(prior.scroll.window, [0,300], 'the source has a window record');
  assert.deepEqual(prior.scroll.nodes.map(node=>node.slice(1,3)), [[90,140]], 'the source has an element record');
  assert.equal(current.router.stack.at(-1)[2], '/detail', 'the destination has a router stamp');
  assert.equal(await contains(page, value), false, 'expanded push leaves no value in any entry');
  await toolbar(page, -1);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'), 'password', 'Back restores the focused control');
  assert.deepEqual(await page.evaluate("[matrix.node('scroll').scrollLeft,matrix.node('scroll').scrollTop]"), [90,140], 'Back restores the scroller');
  const token = await page.evaluate("matrix.node('choice').checked=false; matrix.token");
  await observeDeparture(page, value);
  await page.navigate(origin+'/__outside');
  await assertDeparture(page, 'expanded pagehide leaves no value in any browser record');
  await toolbar(page, -1);
  assert.equal(await wait(page, 'matrix.returns.includes(true)'), true, 'the form returns from the back-forward cache');
  assert.equal(await page.evaluate('matrix.token'), token, 'the same form returns');
  assert.deepEqual(await page.evaluate("[matrix.node('choice').checked,matrix.text('choice-model')]"), [false,'true'], 'a kept checkbox retains its live and accepted values');
  assert.equal(await model(page, 'draft'), value, 'the frozen form carried its live draft in memory');
  assert.equal(await contains(page, value), false, 'cache return keeps the live draft out of browser history');
  assert.deepEqual(page.errors(), [], 'the browser reports no page errors');
}

async function coldHandoff({page, frame, wait, server}, derived = false) {
  const value = 'typed-handoff-value';
  assert.equal(await inputValue(page, 'draft'), 'declared private');
  await type(page, 'draft', value);
  if (derived) {
    await click(page, 'copy');
    const records = () => page.evaluate('matrix.records()');
    const before = await records();
    server.hold = true;
    await page.evaluate(`(() => {
      const held = new Promise((_, reject) => {
        matrix.cancelCold = () => reject(new DOMException('aborted cold navigation', 'AbortError'));
      });
      navigation.addEventListener('navigate', event => {
        event.intercept({precommitHandler:()=>held});
      }, {once:true});
      const result = navigation.navigate('/detail');
      result.committed.catch(()=>{});
      matrix.coldAttempt = result.finished.then(()=>'finished', error=>error.name);
    })()`);
    for (let i=0; i<100 && !server.requests.length; i++) await Bun.sleep(10);
    assert.ok(server.requests.length > 0, 'the browser requested the held cold continuation');
    await page.evaluate('void matrix.cancelCold()');
    assert.equal(await page.evaluate('matrix.coldAttempt'), 'AbortError');
    server.release();
    assert.deepEqual(await records(), before, 'an aborted cold handoff preserves each entry record');
    assert.equal(await inputValue(page, 'draft'), value, 'the source edit survives the abort');
  }
  await click(page, 'detail');
  assert.equal(await wait(page, "matrix.text('live')!==null"), true, 'the continuation mounts the detail');
  assert.equal(await page.evaluate('navigation.currentEntry.sameDocument'), true, 'the link stays in the same document');
  assert.equal(await page.evaluate("matrix.text('live')"), value, 'the continuation receives the live edit');
  if (derived) assert.equal(await page.evaluate("matrix.text('copy-model')"), value, 'the continuation receives the derived copy');
  const check = async phase => {
    assert.equal(await contains(page, value), false, `cold handoff excludes the typed value ${phase}`);
    assert.equal(await page.evaluate('Object.hasOwn(navigation.currentEntry.getState(), "kept")'), false,
      `a scalar entry holds no kept values ${phase}`);
  };
  await check('on arrival');
  await click(page, 'update');
  assert.equal(await page.evaluate("matrix.text('ordinary')"), 'updated public');
  await check('on a later stamp');
  await page.reload();
  await frame(page);
  assert.equal(await page.evaluate("matrix.text('live')"), 'declared private');
  if (derived) assert.equal(await page.evaluate("matrix.text('copy-model')"), 'declared copy');
  await check('after reload');
  assert.deepEqual(page.errors(), []);
}

function draftReload(replacement) {
  return async ({page, frame, wait}) => {
    const original = 'first draft';
    const saved = () => page.evaluate('navigation.currentEntry.getState()?.kept');
    await type(page, 'draft', original);
    await click(page, 'detail');
    assert.equal(await wait(page, "location.pathname==='/detail' && Boolean(matrix.node('other'))"), true,
      'the ordinary draft reaches Detail');
    assert.equal(await saved(), undefined, 'Detail records no root values');
    await page.reload();
    await frame(page);
    assert.equal(await saved(), undefined, 'the reloaded entry records no root values');
    if (replacement !== undefined) await type(page, 'draft', replacement);
    await click(page, 'other');
    assert.equal(await wait(page, "location.pathname==='/other' && matrix.text('live')!==null"), true,
      'the reloaded Detail link opens Other');
    const expected = replacement ?? 'declared draft';
    assert.equal(await page.evaluate("matrix.text('live')"), expected,
      replacement === undefined ? 'an untouched reload shows the declared draft' : 'the draft typed since reload survives the handoff');
    assert.equal(await saved(), undefined, 'Other records no root values');
    assert.deepEqual(page.errors(), []);
  };
}

export function visitPrivacyTests(test, run, record, attachProbe, deadline, outcome) {
  for (const kind of ['password','off','off-case','off-padded','off-mixed','off-token','off-last','code','current','new','card','currency','amount','computed-type','computed-autocomplete']) {
    const fixture = 'split-visit-'+kind;
    record(coldHandoff, 'release', {fixture}, `cold handoff excludes ${kind}/release`);
    record(async ({page, wait}) => {
      const value = 'typed-development-input';
      await type(page, 'draft', value);
      assert.equal(await contains(page, value), false, 'the development entry keeps the typed value private');
      await click(page, 'detail');
      assert.equal(await wait(page, "location.pathname==='/detail' && matrix.text('live')!==null"), true);
      assert.equal(await contains(page, value), false, 'the development link keeps the typed value private');
      assert.deepEqual(page.errors(), []);
    }, 'dev', {fixture}, `cold handoff excludes ${kind}/dev`);
  }
  for (const mode of ['dev','release']) {
    record(async ({page, wait}) => {
      const value = 'ordinary-username';
      await type(page, 'draft', value);
      await click(page, 'detail');
      assert.ok(await wait(page, "location.pathname==='/detail' && matrix.text('live')!==null"));
      assert.equal(await page.evaluate("matrix.text('live')"), value);
      assert.equal(await contains(page, value), false, 'ordinary root text also stays out of history');
      assert.deepEqual(page.errors(), []);
    }, mode, {fixture:'split-visit-username'}, `username webauthn keeps ordinary text/${mode}`);
  }
  for (const mode of ['dev','release']) {
    for (const [variant, replacement] of [
      ['untouched',undefined], ['edited','second draft'], ['declaration entered','declared draft'],
    ]) {
      record(draftReload(replacement), mode, {fixture:'entry-visit-reload'}, `reloaded draft ${variant}/${mode}`);
    }
  }
  record(context=>coldHandoff(context, true), 'release', {fixture:'split-visit-derived'},
    'cold handoff excludes a transitive copy/release');
  test('history commits cold handoff rejects a live-value stamp seed', async () => {
    const continuationSeed = {
      name: 'cold handoff live-value stamp seed', anchor: 'writing=true;', code: 'state.kept=read();',
    };
    await assert.rejects(() => run(coldHandoff, 'release', {fixture:'split-visit-password', continuationSeed}), error => {
      const message = error.message.split('\n',1)[0];
      if (error.code !== 'ERR_ASSERTION' || message !== 'cold handoff excludes the typed value on arrival') return false;
      console.info(`${continuationSeed.name} refused: ${message}`);
      return true;
    });
  }, deadline);
  const stamp = (html, code) => attachProbe(html, 'published=nav;}finally',
    `const v=[];${code}navigation.updateCurrentEntry({state:{...current(),visitState:v}});`, true);
  for (const mode of ['dev','release']) {
    for (const [field, slot, initial, index] of fields.map((row, i) => [...row, Math.max(0,i-1)])) {
      const check = scalar(field, slot, initial);
      record(check, mode, scalarOptions, `scalar-${field}-history/${mode}`);
      test(`history commits sensitive stamp seed ${field}/${mode}`, async () => {
        const seed = html => stamp(html, `v[${index}]=read()[${index}];`);
        await assert.rejects(() => run(check, mode, {...scalarOptions, seed}),
          error => error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]===`typing ${field} leaves no value in history`);
      }, deadline);
    }
    test(`history commits legacy sensitive stamp/${mode}`, () => run(legacy, mode, scalarOptions), deadline);
    for (const field of ['visitState', 'kept']) {
      test(`history commits legacy sensitive stamp departure seed ${field}/${mode}`, async () => {
        const seed = html => attachProbe(html, 'writing=true;',
          `if(!fields.router)state.${field}=old.${field};`, true);
        await assert.rejects(() => run(legacy, mode, {...scalarOptions, seed}),
          error => error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]==='departure capture removes old value fields'
            && error.actual?.length===1 && error.actual[0]===field);
      }, deadline);
    }
    test(`history commits sensitive restore seed/${mode}`, async () => {
      const seed = html => attachProbe(html, 'adopt(r,view());',
        'if(start.visitState){const slots=read();slots[0]=start.visitState[0];restore(slots);}', true);
      await assert.rejects(() => run(legacy, mode, {...scalarOptions, seed}),
        error => error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]==='startup ignores the legacy password slot');
    }, deadline);
    test(`history commits sensitive refusal and abort/${mode}`, () => run(refusalAndAbort, mode, scalarOptions), deadline);
    test(`history commits sensitive resource argument/${mode}`, () => run(resource, mode, {...scalarOptions,fixture:'scalar-password-resource'}), deadline);
    test(`history commits expanded-password-records/${mode}`, () => run(expanded, mode, {fixture:'expanded-password',cache:true}), deadline);
    record(writeGraph, mode, graphOptions, `sensitive write graph/${mode}`);
    record(computedType, mode, {...scalarOptions, fixture:'visit-computed-type'}, `sensitive computed type/${mode}`);
    for (const [slot, index, assertion] of [
      ['saved',1,'history excludes saved'],
      ['copied',2,'sensitive copies stay out of history'],
      ['error',3,'history excludes error'],
      ['key',4,'history excludes key'],
      ['keyup',5,'history excludes keyup'],
      ['keycapture',6,'history excludes keycapture'],
      ['change',7,'history excludes change'],
      ['autocomplete',10,'computed autocomplete opts out before it resolves'],
    ]) {
      test(`history commits sensitive write graph seed ${slot}/${mode}`, async () => {
        await assert.rejects(() => run(writeGraph, mode, {...graphOptions, seed:html=>stamp(html, `v[${index}]=read()[${index}];`)}),
          error=>error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]===assertion);
      }, deadline);
    }
    test(`history commits sensitive computed type seed/${mode}`, async () => {
      await assert.rejects(() => run(computedType, mode, {...scalarOptions, fixture:'visit-computed-type',
        seed:html=>stamp(html, 'v[0]=read()[0];')}),
        error=>error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]==='computed type opts out before it resolves');
    }, deadline);
    for (const [button, label] of [['next','path parameter'],['refuse','query parameter']]) {
      record(authoredUrl(button, `sensitive values stay out of the ${label}`), mode,
        {...scalarOptions, fixture:'visit-url-sinks'}, `sensitive authored ${label}/${mode}`);
    }
    record(async context => {
      const value = await requestArgument(context);
      assert.equal(context.server.visitRequests.some(path=>path.includes(value)), false,
        'sensitive values stay out of request URLs');
    }, mode, {fixture:'scalar-password-resource'}, `sensitive authored request URL/${mode}`);
    for (const kind of ['focus','scroll']) {
      record(keyedPath(kind), mode, {fixture:'visit-keyed-records'}, `sensitive keyed ${kind}/${mode}`);
    }
    for (const kind of ['windowed','ordinary','scroll-key','change-value']) {
      const options = {fixture:`private-${kind}-row`}, key = `private row key ${kind}/${mode}`;
      record(privateRow(kind), mode, options, key);
      // The seed stops the capture at the keyed row; it leaves with the awaited rows it proves live.
      test(`history commits private row key stopped-path seed ${kind}/${mode}`, async () => {
        await run(privateRow(kind), mode, {...options, seed:html=>attachProbe(html, rowPathAnchor, rowPathStop)});
        assert.throws(() => outcome(key), {message:key+' passed and must leave the awaited list'});
        console.info('HISTORY_SEED', JSON.stringify({seed:'stopped-path', key, outcome:'unexpected pass'}));
      }, deadline);
    }
    const main = process.env.EXACT_VISIT_MAIN_CASES;
    const legacyStamp = html => {
      const seeded = stamp(html, 'v[0]=read()[0];');
      return main ? seeded : attachProbe(seeded, 'writing=true;',
        'if(!fields.router&&"visitState"in old)state.visitState=old.visitState;', true);
    };
    record(olderEntry, mode, {...scalarOptions, root:main, seed:legacyStamp},
      `sensitive unvisited stamp/${mode}`);
    if (process.env.EXACT_VISIT_MAIN_CASES) {
      test(`history commits sensitive rollback/${mode}`, () => run(releaseSwitch('rollback'), mode, graphOptions), deadline);
      test(`history commits sensitive upgrade/${mode}`, () => run(releaseSwitch('upgrade'), mode, {...graphOptions, root:process.env.EXACT_VISIT_MAIN_CASES}), deadline);
      test(`history commits sensitive value-bearing rollback seed/${mode}`, async () => {
        await assert.rejects(
          () => run(releaseSwitch('rollback'), mode, {...graphOptions, seed:html=>stamp(html, 'v[0]=read()[0];')}),
          error=>error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]==='both releases keep slot values out of the entry');
      }, deadline);
    }
  }
}
