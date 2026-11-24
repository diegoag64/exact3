import assert from 'node:assert/strict';

export async function privacyHistoryPage(engine, source) {
  const {suiteBrowser}=await import('../../../tools/browser/launch.mjs');
  const browser=await suiteBrowser(engine);
  const context=await browser.newContext({viewport:{width:375,height:800}});
  const errors=[];
  let page;
  try {
    page=await context.newPage();
    page.on('pageerror',error=>errors.push(error.message));
    await page.addInitScript({content:source});
  } catch(error) {
    await context.close();
    throw error;
  }
  return {
    evaluate:expression=>page.evaluate(expression),
    navigate:url=>page.goto(url), reload:()=>page.reload(), close:()=>context.close(),
    travel:delta=>delta===-1?page.goBack():page.goForward(), errors:()=>errors,
    call(method, params) {
      if(method==='Input.insertText')return page.keyboard.insertText(params.text);
      if(method==='Page.addScriptToEvaluateOnNewDocument')return page.addInitScript({content:params.source});
      throw Error(`Use an input or init script for ${engine}: ${method}`);
    },
  };
}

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
    assert.equal(JSON.stringify(saved).includes('row-key-value'), false, `sensitive row keys stay out of ${record} paths`);
    if (record === 'focus') assert.deepEqual(saved,[],'the entry clears the private focus path');
    else assert.ok(saved.nodes.every(row=>row[2]!==140),'the entry excludes the keyed pane and its offset');
  };
}

// LLP 1172.007.000 D5.
const rowKeyValue = 'RowKeyProbe-N7q4';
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

const rowPosition = "[document.activeElement.dataset.testid,matrix.node('strip').scrollLeft,scrollY]";
async function placeRow(page,frame){
  await page.evaluate("matrix.node('inside').focus({preventScroll:true});matrix.node('strip').scrollLeft=70");
  await frame(page);
  await page.evaluate("scrollTo({left:0,top:260,behavior:'instant'})");
  await frame(page);
}

async function excludesPaths(page, phase) {
  assert.equal(await contains(page,rowKeyValue),false, `recorded paths exclude the typed key ${phase}`);
  assert.equal(await page.evaluate(`location.href.includes(${JSON.stringify(rowKeyValue)})`),false,
    `the address excludes the typed key ${phase}`);
}

async function typedRow({page, frame, wait, server}, kind) {
  if (kind==='fetched') await page.evaluate(`{
    const fetchNative=window.fetch;
    window.fetch=(url, options)=>fetchNative.call(window,new URL(url).pathname,options);
  }`);
  assert.equal(await page.evaluate("matrix.text('path-marker')"),'/*private-paths{*/','activation keeps authored text intact');
  await type(page,'password',rowKeyValue);
  assert.ok(await wait(page, `matrix.node('inside')?.dataset.k.includes(${JSON.stringify(rowKeyValue)})`),
    'the typed row is mounted');
  if (kind==='fetched') assert.equal(server.rowData,1,'one real fetch provides the row key');
  await placeRow(page,frame);
  assert.deepEqual(await page.evaluate(rowPosition),['inside',70,260],'the departing row focus and offset are live');
}

async function recordedPaths(context, kind) {
  const {page, frame, toolbar} = context;
  await typedRow(context,kind);
  if (kind==='clear') {
    await page.evaluate("matrix.node('public').focus({preventScroll:true});matrix.node('strip').scrollLeft=0");
    await click(page,'public');
    assert.ok(await page.evaluate('navigation.entries()[0].getState().focus.length'),'the first departure records public focus');
    await toolbar(page,-1);
    assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'public','Back restores public focus');
    await placeRow(page,frame);
  }
  if (kind==='stack' || kind==='tabs') {
    await page.evaluate("matrix.node('public-scroll').scrollTop=83");
    await frame(page);
  }
  await click(page,'inside');
  assert.equal(await page.evaluate('location.pathname'),'/detail','the row opens Detail');
  if (kind==='clear') assert.equal(await page.evaluate('navigation.entries()[0].getState().focus?.length'),0,
    'a second departure explicitly clears the earlier public focus path');
  await excludesPaths(page,'after departure');
  await toolbar(page,-1);
  const [focus,left,top] = await page.evaluate(rowPosition);
  if (kind!=='scroll') assert.equal(focus,'inside','same-document Back restores row focus');
  if (kind!=='focus') assert.equal(left,70,'same-document Back restores the row scroller');
  assert.equal(top,260,'same-document Back restores the window offset');
  await excludesPaths(page,'after Back');
  await toolbar(page,1);
  await excludesPaths(page,'after Forward');
  await toolbar(page,-1);
  await page.reload();
  await frame(page);
  assert.equal(await page.evaluate("matrix.node('strip').scrollLeft"),0,'reload starts a row scroller at its origin');
  assert.notEqual(await page.evaluate('document.activeElement.dataset.testid'),'inside','reload does not restore row focus');
  assert.equal(await page.evaluate('scrollY'),260,'reload restores the window offset');
  if (kind==='stack' || kind==='tabs') {
    assert.ok(await page.evaluate('navigation.currentEntry.getState().scroll.nodes.some(([path,,top])=>path.length&&top===83)'),
      'the visit scroller path is persisted');
    assert.equal(await page.evaluate("matrix.node('public-scroll').scrollTop"),83,'reload restores the visit scroller');
  }
  await excludesPaths(page,'after reload');
  assert.deepEqual(page.errors(),[]);
}

function observeLegacyPlacement() {
  const left=Object.getOwnPropertyDescriptor(Element.prototype,'scrollLeft');
  Object.defineProperty(Element.prototype,'scrollLeft',{...left,set(value){
    if(this.dataset.testid==='strip') {
      const state=navigation.currentEntry.getState();
      (matrix.legacyPlacements??=[]).push({value,marked:typeof state?.pathMark==='string',focus:JSON.stringify(state?.focus)});
    }
    left.set.call(this,value);
  }});
}

async function stageLegacy(page, marked) {
  const state=await page.evaluate(`(${legacyPresentation})()`);
  assert.ok(state.focus.some(key=>key.includes(rowKeyValue)),'the legacy focus path ends at the keyed row button');
  assert.ok(state.scroll.nodes[0][0].some(key=>key.includes(rowKeyValue)),'the legacy scroller path reaches the keyed row');
  if(marked)state.pathMark='another-publication';
  await page.evaluate(`{
    const state=${JSON.stringify(state)},update=navigation.updateCurrentEntry;
    const save=()=>update.call(navigation,{state});
    save();
    navigation.addEventListener('navigate',save,{once:true});
    addEventListener('pagehide',()=>navigation.removeEventListener('navigate',save),{once:true});
    matrix.legacyPlacements=[];
  }`);
  return state;
}

async function checkLegacyArrival(page, cache=false, marked=false) {
  assert.notEqual(await page.evaluate('document.activeElement.dataset.testid'),'inside','the earlier row focus is ignored');
  const samples=await page.evaluate('matrix.legacyPlacements');
  assert.ok(samples?.length,'the scroller placement ran');
  const [sample]=samples;
  assert.deepEqual([sample.value,sample.marked,Boolean(sample.focus?.includes(rowKeyValue))],
    cache?[0,marked,true]:[0,true,false],'the first scroller placement ignores an earlier record');
  assert.ok(samples.every(({value})=>value!==49),'the legacy scroller offset is never written');
  assert.equal(await page.evaluate("matrix.node('strip').scrollLeft"),0,'the earlier row scroller stays at its origin');
  assert.deepEqual(page.errors(),[]);
}

async function oldRecordedPaths({page, frame, toolbar, origin}, leg='no memory', marked=false) {
  const original=await page.evaluate('matrix.token');
  const earlier=await stageLegacy(page,marked);
  if(leg==='cache') {
    await page.navigate(origin+'/__outside');
    await toolbar(page,-1);
    assert.equal(await page.evaluate('matrix.token=== '+JSON.stringify(original)+' && matrix.returns.includes(true)'),true,
      'the cached document resumes');
    await checkLegacyArrival(page,true,marked);
    await click(page,'public');
    await excludesPaths(page,'on the next write after a cached return');
    return;
  }
  if(leg==='new documents') {
    await page.navigate(origin+'/?q=forward');
    const far=await page.evaluate('matrix.token');
    assert.notEqual(far,original,'Forward opens a new document');
    await stageLegacy(page,marked);
    await toolbar(page,-1);
    assert.notEqual(await page.evaluate('matrix.token'),original,'Back opens a new document');
    await checkLegacyArrival(page);
    await toolbar(page,1);
    assert.notEqual(await page.evaluate('matrix.token'),far,'Forward opens the other document afresh');
    await checkLegacyArrival(page);
    return;
  }
  await click(page,'public');
  assert.equal(await contains(page,rowKeyValue),true,'the earlier departure left an unmarked path');
  if(leg==='reload before Back') {
    const far=await page.evaluate('matrix.token');
    await page.reload();
    await frame(page);
    assert.notEqual(await page.evaluate('matrix.token'),far,'the far entry reload loses the document record');
  }
  await toolbar(page,-1);
  assert.deepEqual(await page.evaluate(`(${legacyPresentation})().focus`),earlier.focus,
    'the saved legacy focus path still resolves to the row button');
  await checkLegacyArrival(page);
}

function legacyPresentation() {
  const path = node => {
    const keys = [];
    for (;node?.dataset.k;node=node.parentElement) keys.unshift(node.dataset.k);
    return keys;
  };
  const state = navigation.currentEntry.getState();
  delete state.pathMark;
  const visit = state.router.stack.at(-1)[0];
  return {...state, focus:path(matrix.node('inside')), focusVisit:visit, focusFrame:null,
    scroll:{visit,window:[0,0],nodes:[[path(matrix.node('strip')),49,0,null]]}};
}

async function legacyRouterRegion({page, frame, toolbar}, back) {
  const value = JSON.stringify(rowKeyValue);
  const legacy = await page.evaluate(`(()=>{
    const state=(${legacyPresentation})();
    const path=state.focus, index=path.findIndex(key=>key.includes('['));
    const key=path[index], at=key.indexOf('['), [[region]]=JSON.parse(key.slice(at));
    if(!Number.isInteger(region))throw Error('the stack has a region id');
    state.focus=[...path.slice(0,index),key.slice(0,at)+JSON.stringify([[region,${value}]])];
    state.scroll.nodes=[[(() => {
      const keys=[];
      for(let n=matrix.node('public-scroll');n?.dataset.k;n=n.parentElement)keys.unshift(n.dataset.k);
      return keys;
    })(),0,83,region]];
    return state;
  })()`);
  if (back) {
    await page.evaluate(`(()=>{
      const update=navigation.updateCurrentEntry, key=navigation.currentEntry.key;
      navigation.updateCurrentEntry=function({state}){
        if(navigation.currentEntry.key===key)state=${JSON.stringify(legacy)};
        return update.call(this,{state});
      };
    })()`);
    await click(page,'public');
    await page.evaluate('delete navigation.updateCurrentEntry');
    assert.equal(await contains(page,rowKeyValue),true,'the departed entry holds the earlier region id and key');
    await toolbar(page,-1);
  } else {
    await page.call('Page.addScriptToEvaluateOnNewDocument',{
      source:`navigation.updateCurrentEntry({state:${JSON.stringify(legacy)}});`,
    });
    await page.reload();
    await frame(page);
  }
  assert.deepEqual([
    await contains(page,rowKeyValue),await page.evaluate("matrix.node('public-scroll').scrollTop"),
  ],[false,0],'an earlier router-numbered path is neither retained nor restored');
  assert.deepEqual(page.errors(),[]);
}

async function legacyColdDeparture({page, wait}, focused, address='/') {
  await type(page,'draft',rowKeyValue);
  assert.equal(await page.evaluate('location.pathname+location.search'),address,'the departure starts at the supplied address');
  await page.evaluate(focused ? `matrix.node('${focused}').focus()` : "matrix.node('draft').blur()");
  assert.equal(await page.evaluate("document.activeElement.dataset.testid ?? 'body'"),focused||'body',
    'the first link starts with the intended focus');
  const key=await page.evaluate('navigation.currentEntry.key');
  await click(page,'detail');
  assert.equal(await wait(page,"matrix.node('update') && location.pathname==='/detail'"),true,
    'the first deferred link commits in the current document');
  const state=await page.evaluate(`navigation.entries().find(entry=>entry.key===${JSON.stringify(key)}).getState()`);
  assert.ok(state?.scope,'the deferred link departs from the earlier record');
  assert.equal(JSON.stringify(state).includes(rowKeyValue),false,'cold departure drops the earlier keyed paths');
  assert.deepEqual(page.errors(),[]);
}

const coldLegacySeed = {
  name:'legacy deferred departure', anchor:'const start=current()', before:true,
  code:`{
    const row=matrix.node('strip'),keys=[];
    for(let node=row;node?.dataset.k;node=node.parentElement)keys.unshift(node.dataset.k);
    if(!keys.some(key=>key.includes(${JSON.stringify(rowKeyValue)})))throw Error('the cold row has the typed key');
    navigation.updateCurrentEntry({state:{scope:scopeKey+'legacy',focus:keys,focusVisit:0,focusFrame:null,
      scroll:{visit:0,window:[0,0],nodes:[[keys,49,0,null]]}}});
  }`,
};

const fullColdLegacySeed = {
  ...coldLegacySeed,
  code:coldLegacySeed.code
    .replace("navigation.updateCurrentEntry", `const visit=[0,'home','/','home',[],''];
      const router={tab:'home',tabs:[['home',[visit]]],next:1,stack:[visit]};
      navigation.updateCurrentEntry`)
    .replace("scope:scopeKey+'legacy',", "scope:scopeKey+'legacy',router,"),
};

function holdStartupDeparture() {
  if (!sessionStorage.legacyStartup) return;
  const held = new Promise((_,reject)=>{
    matrix.abortStartup=()=>reject(new DOMException('staying on the page','AbortError'));
  });
  navigation.addEventListener('navigate',event=>{
    matrix.heldStartup=event.signal;
    matrix.crossDocument=!event.destination.sameDocument;
    event.intercept({precommitHandler:()=>held});
  },{once:true});
  const attempt=navigation.navigate('/__outside');
  attempt.committed.catch(()=>{});
  matrix.startupOutcome=attempt.finished.then(()=>null,error=>error.name);
}

async function legacyHeldStartup({page, frame, wait, server}, leg) {
  if(leg==='ordinary')server.hold=true;
  const legacy=await page.evaluate(`(${legacyPresentation})()`);
  assert.ok(legacy.focus.some(key=>key.includes(rowKeyValue)),'the held startup starts with a real keyed path');
  await page.call('Page.addScriptToEvaluateOnNewDocument',{
    source:`sessionStorage.legacyStartup='1';navigation.updateCurrentEntry({state:${JSON.stringify(legacy)}});`,
  });
  await page.reload();
  assert.equal(await wait(page,"matrix.startupActivated && matrix.crossDocument && !matrix.heldStartup.aborted"),true,
    'a real cross-document departure is held across startup');
  await frame(page);
  if (leg==='placement') assert.equal(await page.evaluate("matrix.node('strip').scrollLeft"),0,
    'held startup never places the earlier scroll offset');
  await page.evaluate('void matrix.abortStartup()');
  assert.equal(await page.evaluate('matrix.startupOutcome'),'AbortError','the person stays after a real abort');
  const key=await page.evaluate('navigation.currentEntry.key');
  if (leg==='ordinary') {
    assert.equal(await contains(page,rowKeyValue),true,'the held departure leaves the entry untouched before the turn');
    await type(page,'password','ordinary turn after abort');
    assert.equal(await page.evaluate('navigation.currentEntry.key'),key,'the ordinary turn keeps the current entry');
    assert.equal(await page.evaluate('location.pathname'),'/','the ordinary turn does not navigate');
  } else {
    await click(page,'public');
    assert.equal(await page.evaluate('location.pathname'),'/detail','the first post-abort action commits');
  }
  const state=await page.evaluate(`navigation.entries().find(entry=>entry.key===${JSON.stringify(key)}).getState()`);
  assert.equal(JSON.stringify(state).includes(rowKeyValue),false,'the first post-abort write drops the earlier paths');
  assert.deepEqual(page.errors(),[]);
}

const pathMarker = page => page.evaluate('navigation.currentEntry.getState().pathMark');

async function foreignMarker({page}) {
  await type(page,'password',rowKeyValue);
  await page.evaluate(`{
    const state=navigation.currentEntry.getState(), legacy=(${legacyPresentation})();
    navigation.updateCurrentEntry({state:{...legacy,scope:'foreign',pathMark:state.pathMark}});
    matrix.firstRouteWrite=undefined;
  }`);
  assert.equal(await contains(page,rowKeyValue),true,'the foreign record starts with a resolvable keyed path');
  const marker=await pathMarker(page);
  assert.equal(typeof marker,'string','the foreign record starts with this publication’s marker value');
  await type(page,'password','first local write');
  const write=await page.evaluate('matrix.firstRouteWrite');
  assert.ok(write,'the ordinary turn writes the entry');
  assert.equal(write.inherited,false,'the first route write does not inherit the foreign marker');
  assert.equal(write.stamped,marker,'the first route write supplies its own marker');
  await excludesPaths(page,'after the first route write');
  assert.deepEqual(page.errors(),[]);
}

async function secondCaptureWriter(context) {
  const {page, toolbar}=context;
  await typedRow(context,'focus');
  await page.evaluate(`{
    const nativeUpdate=navigation.updateCurrentEntry;
    navigation.addEventListener('currententrychange',event=>{
      if(event.navigationType)return;
      const keys=[];
      for(let n=matrix.node('public');n?.dataset.k;n=n.parentElement)keys.unshift(n.dataset.k);
      const state=navigation.currentEntry.getState();
      nativeUpdate.call(navigation,{state:{...state,focus:keys,focusVisit:state.router.stack.at(-1)[0],focusFrame:null}});
      matrix.secondCaptureWrite=true;
    },{once:true});
  }`);
  await click(page,'inside');
  assert.equal(await page.evaluate('matrix.secondCaptureWrite'),true,'the second writer runs inside the capture event');
  assert.equal(await page.evaluate('location.pathname'),'/detail','the authored push commits');
  await toolbar(page,-1);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'public','Back restores the second writer’s public focus');
  assert.deepEqual(page.errors(),[]);
}

async function markedPublicScroll({page, frame, toolbar}) {
  await page.evaluate("matrix.node('public-scroll').scrollTop=83;matrix.node('public').focus({preventScroll:true})");
  await frame(page);
  await click(page,'public');
  await toolbar(page,-1);
  await page.reload();
  await frame(page);
  assert.deepEqual(await page.evaluate(`[
    typeof navigation.currentEntry.getState().pathMark,
    matrix.node('public-scroll').scrollTop,
  ]`),['string',83],'a marked record restores the declared visit scroller');
}

async function scalarLegacyPaths({page, frame}) {
  const legacy=await page.evaluate(`(()=>{
    const state=navigation.currentEntry.getState();
    delete state.pathMark;
    state.focus=[${JSON.stringify(rowKeyValue)}];
    state.focusVisit=0;
    state.focusFrame=null;
    state.scroll={visit:0,window:[0,0],nodes:[]};
    return state;
  })()`);
  await page.call('Page.addScriptToEvaluateOnNewDocument',{
    source:`navigation.updateCurrentEntry({state:${JSON.stringify(legacy)}});`,
  });
  await page.reload();
  await frame(page);
  assert.deepEqual(await page.evaluate(`(()=>{
    const state=navigation.currentEntry.getState();
    return [typeof state.pathMark,...['focus','focusVisit','focusFrame','scroll'].map(key=>Object.hasOwn(state,key))];
  })()`),['string',false,false,false,false],'the scalar entry stamps its marker and drops all earlier paths');
  assert.deepEqual(page.errors(),[]);
}

async function standaloneTabs({page, frame, toolbar}) {
  await page.evaluate("matrix.node('tab-scroll').scrollTop=83;matrix.node('tab-opener').focus({preventScroll:true})");
  await frame(page);
  assert.deepEqual(await page.evaluate("[matrix.node('tab-scroll').scrollTop,document.activeElement.dataset.testid]"),
    [83,'tab-opener'],'the standalone tab scroller and opener are live');
  await click(page,'tab-opener');
  const saved=await page.evaluate(`navigation.entries()[0].getState().focus?.at(-1)===matrix.node('tab-opener').dataset.k`);
  await toolbar(page,-1);
  await page.reload();
  await frame(page);
  assert.deepEqual([saved,await page.evaluate("matrix.node('tab-scroll').scrollTop")],[true,83],
    'standalone router tabs persist the opener and scroller');
  assert.deepEqual(page.errors(),[]);
}

async function externalPresentation({page, toolbar}, replace) {
  await page.evaluate("matrix.node('public').focus({preventScroll:true})");
  await click(page,'public');
  await toolbar(page,-1);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'public',
    'the previous capture restores the original opener');
  await page.evaluate(`(async()=>{
    const entry=navigation.currentEntry,state=entry.getState(),focus=[];
    for(let node=matrix.node('password');node?.dataset.k;node=node.parentElement)focus.unshift(node.dataset.k);
    if(${replace})await navigation.navigate('#other-writer',{history:'replace',state:{...state,focus}}).finished;
    else navigation.updateCurrentEntry({state:{...state,focus}});
    document.activeElement.blur();
  })()`);
  assert.equal(await page.evaluate("document.activeElement===document.body"),true,'the second departure does not capture focus');
  await click(page,'public');
  await toolbar(page,-1);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'password',
    'Back restores the focus another writer saved');
  assert.deepEqual(page.errors(),[]);
}

async function replacementPresentation(context, kind) {
  const {page, frame, toolbar}=context;
  const changesVisit=kind!=='same';
  if(kind==='saved') {
    await page.evaluate("navigation.navigate('/?q=remember').finished.then(()=>true)");
    await click(page,'remember');
    await toolbar(page,-1);
    await page.evaluate("navigation.navigate('/?q=working').finished.then(()=>true)");
    await frame(page);
    await type(page,'password',rowKeyValue);
    await page.evaluate("matrix.node('inside').focus({preventScroll:true})");
  } else {
    await typedRow(context,'stack');
  }
  await click(page,'inside');
  await toolbar(page,-1);
  const entry=()=>page.evaluate(`(()=>{
    const {key}=navigation.currentEntry,{router,focus}=navigation.currentEntry.getState();
    return {key,visit:router.stack.at(-1)[0],focus:focus?.length>0};
  })()`);
  const before=await entry();
  await page.evaluate('document.activeElement.blur()');
  if(kind==='same') await page.evaluate("navigation.navigate('#details',{history:'replace',state:navigation.currentEntry.getState()}).finished.then(()=>true)");
  else if(kind==='link') await page.evaluate("navigation.navigate('/?q=next',{history:'replace'}).finished.then(()=>true)");
  else await click(page,kind==='saved'?'replace-saved':'replace');
  await frame(page);
  const after=await entry();
  assert.deepEqual([after.key,after.visit!==before.visit,await page.evaluate('location.search||location.hash')],
    [before.key,changesVisit,kind==='same'?'#details':'?q=next'],'the replacement keeps the entry and has the intended visit');
  console.info('HISTORY_PATH_REPLACEMENT',JSON.stringify({kind,before,after}));
  await page.evaluate('document.activeElement.blur()');
  await click(page,'public');
  await toolbar(page,-1);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),kind==='same'?'inside':'heading',
    kind==='same'?'a same-visit replacement keeps its recorded opener':'a replacement without paths falls back to the heading');
  assert.deepEqual(page.errors(),[]);
}

const awaitedWriter = 'a writer that does not apply the rule keeps the marker';
const awaitedReplacement = "another writer's replacement of an entry";

async function keptMarker(context, writer, seed=false) {
  const {page, frame, toolbar, server, site, root}=context;
  const original=await page.evaluate('navigation.currentEntry.getState()');
  assert.equal(typeof original.pathMark,'string','the starting publication writes a marker');
  assert.equal(await contains(page,rowKeyValue),false,'the starting entry carries no typed path');
  const earlier=process.env.EXACT_PATH_MAIN_CASES;
  if(writer==='ordinary'||earlier) {
    const sensitive=site(root);
    server.site=writer==='ordinary'?sensitive.replace(/private-paths-stack$/, 'private-paths-ordinary'):site(earlier);
    await page.reload();
    await frame(page);
    assert.deepEqual(await page.evaluate('[(navigation.currentEntry.getState()).scope,matrix.node("password").type]'),
      [original.scope,writer==='ordinary'?'text':'password'],'the earlier publication keeps the exact scope');
    await typedRow(context,'focus');
    await click(page,'inside');
    assert.equal(await page.evaluate('location.pathname'),'/detail','the ordinary writer captures at an authored push');
    await toolbar(page,-1);
    server.site=sensitive;
  } else {
    await typedRow(context,'focus');
    await page.evaluate(`{
      const state=navigation.currentEntry.getState(), capture=(${legacyPresentation})();
      const {focus,focusVisit,focusFrame,scroll}=capture;
      navigation.updateCurrentEntry({state:{...state,focus,focusVisit,focusFrame,scroll}});
    }`);
  }
  assert.equal(await pathMarker(page),original.pathMark,'the earlier writer keeps the marker');
  assert.equal(await contains(page,rowKeyValue),true,'the earlier writer records a real keyed path');
  if(seed)await page.evaluate(`{
    const state=navigation.currentEntry.getState();
    delete state.pathMark;
    navigation.updateCurrentEntry({state});
  }`);
  await page.reload();
  await frame(page);
  assert.equal(await page.evaluate("matrix.node('password').type"),'password','the sensitive publication opens again');
  const kept=await page.evaluate('JSON.stringify(navigation.currentEntry.getState())');
  assert.equal(kept.includes(rowKeyValue),false,awaitedWriter);
  assert.deepEqual(page.errors(),[]);
}

async function replacedCapture(context) {
  const {page, frame, toolbar}=context;
  await typedRow(context,'focus');
  await click(page,'inside');
  await toolbar(page,-1);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'inside','Back restores the first capture');
  const entry=await page.evaluate('navigation.currentEntry.key');
  await page.evaluate(`(async()=>{
    matrix.node('refuse').focus({preventScroll:true});
    matrix.replacing=true;
    try {
      await navigation.navigate('#kept',{history:'replace',state:navigation.currentEntry.getState()}).finished;
    } finally {matrix.replacing=false;}
    document.activeElement.blur();
  })()`);
  assert.deepEqual(await page.evaluate("[navigation.currentEntry.key,location.hash,document.activeElement===document.body]"),
    [entry,'#kept',true],'the replacement keeps the entry and departure starts with body focus');
  await click(page,'public');
  await toolbar(page,-1);
  await frame(page);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'inside',awaitedReplacement);
  assert.deepEqual(page.errors(),[]);
}

async function compactRowPath({page, frame, toolbar}) {
  await type(page,'password',rowKeyValue);
  for(const prefix of ['n12','m12-0','f12','b12','c12']) {
    await page.evaluate(`{
      const button=matrix.node('public');
      button.dataset.k=${JSON.stringify(prefix+'r999:'+rowKeyValue)};
      button.focus({preventScroll:true});
    }`);
    await click(page,'public');
    await excludesPaths(page,'after a compact row path departs '+prefix);
    await toolbar(page,-1);
  }
  await toolbar(page,1);
  await excludesPaths(page,'after compact Forward');
  await page.reload();
  await frame(page);
  await excludesPaths(page,'after compact reload');
}

async function bracketRecordedPath({page}) {
  await type(page,'password',rowKeyValue);
  await page.evaluate(`{
    const edit=(id,text)=>{
      const node=matrix.node(id), at=node.dataset.k.indexOf('['), pairs=JSON.parse(node.dataset.k.slice(at));
      pairs[0][1]+=text;
      node.dataset.k=node.dataset.k.slice(0,at)+JSON.stringify(pairs);
      return pairs;
    };
    const [[router]]=edit('public','[999,'+matrix.node('password').value);
    const strip=edit('strip','['+router+',');
    if(!strip.some(([region])=>region!==router))throw Error('expected a real non-router pair');
    matrix.node('public').focus({preventScroll:true});
  }`);
  await click(page,'public');
  assert.equal(await page.evaluate('location.pathname'),'/detail','the bracket-text departure commits');
  await excludesPaths(page,'after a router key with bracket text departs');
  assert.deepEqual(await page.evaluate('navigation.entries()[0].getState().focus'),[],'pair-shaped text stops the router key');
  assert.deepEqual(page.errors(),[]);
}

async function recapturedPaths(context) {
  const {page, toolbar}=context;
  await typedRow(context,'stack');
  await click(page,'inside');
  await toolbar(page,-1);
  assert.ok((await page.evaluate('matrix.savedPaths()?.focus'))?.some(key=>key.includes(rowKeyValue)),
    'the entry remembers the first private focus');
  await page.evaluate("matrix.node('public').focus({preventScroll:true});matrix.node('public').click()");
  const saved=await page.evaluate('navigation.entries()[0].getState().focus');
  assert.ok(saved.length,'the second departure saves a public path');
  await toolbar(page,-1);
  assert.deepEqual(await page.evaluate('matrix.savedPaths()?.focus'),saved,'a second capture keeps the public path in memory and state');
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'public','Back restores the second focus');
  await excludesPaths(page,'after recapture');
  assert.deepEqual(page.errors(),[]);
}

async function refusedRecordedPaths(context) {
  const {page, frame, toolbar, wait} = context;
  await typedRow(context,'stack');
  await click(page,'refuse');
  assert.equal(await page.evaluate('location.pathname'),'/','the refused action keeps Home current');
  await excludesPaths(page,'after a refused route action');
  await click(page,'inside');
  await toolbar(page,-1);
  assert.deepEqual(await page.evaluate(rowPosition),['inside',70,260],'Back after refusal restores focus and scroll');
  await page.evaluate("matrix.node('strip').scrollLeft=53;scrollTo(0,350);matrix.holdBack();void(matrix.abortPath=navigation.forward().committed.catch(error=>error.message));");
  assert.ok(await wait(page,'matrix.held?.started'),'the browser holds a real traversal');
  await page.evaluate("matrix.held.release('aborted presentation capture')");
  assert.equal(await page.evaluate('matrix.abortPath'),'aborted presentation capture');
  assert.equal(await page.evaluate('location.pathname'),'/','the aborted traversal keeps Home current');
  await excludesPaths(page,'after an aborted traversal');
  await toolbar(page,1);
  await toolbar(page,-1);
  assert.deepEqual(await page.evaluate(rowPosition),['inside',53,350],'Back after abort restores focus and scroll');
  assert.deepEqual(page.errors(),[]);
}

async function cachedRecordedPaths(context) {
  const {page, frame, toolbar, origin, wait} = context;
  await typedRow(context,'stack');
  await click(page,'inside');
  await excludesPaths(page,'before a cached Back');
  await toolbar(page,-1);
  const token=await page.evaluate('matrix.token');
  await placeRow(page,frame);
  await page.navigate(origin+'/__outside');
  await toolbar(page,-1);
  assert.ok(await wait(page,'matrix.returns.includes(true)'),'the same document returns from cache');
  assert.equal(await page.evaluate('matrix.token'),token,'the cached entry retains its document');
  assert.deepEqual(await page.evaluate("[matrix.node('strip').scrollLeft, scrollY]"),[70,260],
    'cache return restores the row scroller and the window');
  await excludesPaths(page,'after a cache return');
  assert.deepEqual(page.errors(),[]);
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

export function visitPrivacyTests(test, run, record, attachProbe, deadline) {
  for(const engine of ['firefox',...(process.platform==='darwin'?['webkit']:[])]) {
    test(`history commits private paths adapter closes its context/${engine}`,async()=>{
      const {suiteBrowser}=await import('../../../tools/browser/launch.mjs');
      const {browser}=await suiteBrowser(engine);
      const before=browser.contexts().length;
      const page=await privacyHistoryPage(engine,'');
      try { assert.equal(browser.contexts().length,before+1); }
      finally { await page.close(); }
      assert.equal(browser.contexts().length,before,'the adapter closes its browser context');
    },deadline);
  }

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
      test(`history commits private row key leak seed ${kind}/${mode}`, async () => {
        const seed=html=>attachProbe(html,'function publicPath(path){','return true;');
        await assert.rejects(()=>run(privateRow(kind),mode,{...options,seed}), error=>{
          const assertion=error.message.split('\n',1)[0];
          if (error.code!=='ERR_ASSERTION'||assertion!=='a recorded focus or scroll path stops at a row keyed by a private value; the departing entry holds the typed value')return false;
          console.info('HISTORY_SEED', JSON.stringify({seed:'leaking-path',key,outcome:'refused',fields:error.actual}));
          return true;
        });
      }, deadline);
    }
    const pathJourneys = [
      ...[
        ['a','focus','stack'], ['b','scroll','stack'], ['c','fetched','fetched'], ['d','reload','windowed'],
        ['e','clear','stack'], ['g','stack','stack'], ['g','tabs','tabs'],
      ].map(([letter,kind,fixture])=>[`${letter} ${kind}`,fixture,context=>recordedPaths(context,kind)]),
      ['f legacy','legacy',oldRecordedPaths,{init:observeLegacyPlacement}],
      ['f legacy different marker','legacy',context=>oldRecordedPaths(context,'no memory',true),{init:observeLegacyPlacement}],
      ['h compact','stack',compactRowPath],
    ];
    const engines = [undefined, 'firefox', ...(process.platform==='darwin'?['webkit']:[])];
    for (const back of [false,true]) record(context=>legacyRouterRegion(context,back),mode,
      {fixture:'private-paths-stack'},`path marker legacy router region ${back?'Back':'reload'}/${mode}`);
    if (mode==='release') for (const focused of [false,true]) record(context=>legacyColdDeparture(context,focused?'detail':false),mode,
      {fixture:'split-private-paths-cold',continuationSeed:coldLegacySeed},`path marker cold ${focused?'link':'body'} focus/${mode}`);
    if (mode==='release') for (const [fixture,focus,path] of [
      ['split-private-paths-focus',false,'/'], ['split-private-paths-cold','row-button','/?undeclared=1'],
    ]) record(context=>legacyColdDeparture(context,focus,path),mode,
      {fixture,path,continuationSeed:fullColdLegacySeed},`path marker untouched entry ${focus?'noncanonical':'body focus'}/${mode}`);
    const foreignProbe=html=>attachProbe(html,'writing=true;',
      'matrix.firstRouteWrite??={inherited:Object.hasOwn(old,"pathMark"),stamped:state.pathMark};',true);
    record(foreignMarker,mode,{fixture:'private-paths-stack',seed:foreignProbe},`path marker foreign read/${mode}`);
    record(secondCaptureWriter,mode,{fixture:'private-paths-stack'},`path marker nested writer/${mode}`);
    if(process.env.EXACT_PATH_MAIN_CASES)
      record(secondCaptureWriter,mode,{fixture:'private-paths-stack',root:process.env.EXACT_PATH_MAIN_CASES},
        `path marker nested writer main/${mode}`);
    for (const leg of ['placement','write','ordinary']) record(context=>legacyHeldStartup(context,leg),mode,
      {fixture:'private-paths-startup',init:()=>{
        const fetchNative=window.fetch;
        window.fetch=(url,options)=>fetchNative.call(window,new URL(url,location.href).pathname,options);
      },seed:html=>attachProbe(attachProbe(html,'!startupBoundary(activate))activate();',
        `queueMicrotask(${holdStartupDeparture});`),'adopt(r,view());adoption=undefined;',
        'matrix.startupActivated=true;')},`path marker held startup ${leg}/${mode}`);
    record(markedPublicScroll,mode,{fixture:'private-paths-stack'},`path marker public scroll reload/${mode}`);
    record(scalarLegacyPaths,mode,scalarOptions,`path marker scalar legacy paths/${mode}`);
    record(standaloneTabs,mode,{fixture:'private-paths-standalone-tabs'},`standalone router tabs presentation/${mode}`);
    test(`history commits standalone router tabs seed/${mode}`,async()=>{
      const seed=html=>attachProbe(html,'function publicPath(path){',
        "if(path.some(key=>key.includes('['+pathMark.split('|')[0]+',')))return false;");
      await assert.rejects(()=>run(standaloneTabs,mode,{fixture:'private-paths-standalone-tabs',seed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='standalone router tabs persist the opener and scroller');
    },deadline);
    if (process.env.EXACT_PATH_MAIN_CASES) record(standaloneTabs,mode,
      {fixture:'private-paths-standalone-tabs',root:process.env.EXACT_PATH_MAIN_CASES},`standalone router tabs main/${mode}`);
    for (const [name,caseOf] of [
      ['external write',context=>externalPresentation(context,false)],
      ['external replace',context=>externalPresentation(context,true)],
      ['same visit',context=>replacementPresentation(context,'same')],
      ['new visit',context=>replacementPresentation(context,'link')],
    ]) {
      const options={fixture:'private-paths-replacement'};
      record(caseOf,mode,options,`presentation record writer ${name}/${mode}`);
      if (process.env.EXACT_PATH_MAIN_CASES) record(caseOf,mode,{...options,root:process.env.EXACT_PATH_MAIN_CASES},
        `presentation record writer ${name}/main/${mode}`);
    }
    for (const [name,journey,code,assertion] of [
      ['external write',context=>externalPresentation(context,false),"if(!navigationType)return;",
        'Back restores the focus another writer saved'],
      ['same visit',context=>replacementPresentation(context,'same'),"if(navigationType==='replace')routePaths.delete(historyEntry().key);",
        'a same-visit replacement keeps its recorded opener'],
    ]) test(`history commits presentation record writer ${name} seed/${mode}`,async()=>{
      const seed=html=>attachProbe(html,"if(!navigationType||navigationType==='replace'){",code);
      await assert.rejects(()=>run(journey,mode,{fixture:'private-paths-replacement',seed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]===assertion);
    },deadline);
    for(const [label,writer] of [['A1','earlier'],['A2','ordinary']]) {
      const options={fixture:'private-paths-stack'};
      record(context=>keptMarker(context,writer),mode,options,`path marker awaited ${label}/${mode}`);
      test(`history commits path marker awaited ${label} seed/${mode}`,
        ()=>run(context=>keptMarker(context,writer,true),mode,options),deadline);
    }
    const replacedOptions={fixture:'private-paths-stack'};
    record(replacedCapture,mode,replacedOptions,`path marker awaited C1/${mode}`);
    test(`history commits path marker awaited C1 seed/${mode}`,()=>run(replacedCapture,mode,{
      ...replacedOptions,
      seed:html=>attachProbe(html,'const node=document.activeElement,focus=routePath(node);','if(matrix.replacing)return;',true),
    }),deadline);
    if(process.env.EXACT_PATH_MAIN_CASES)
      record(replacedCapture,mode,{...replacedOptions,root:process.env.EXACT_PATH_MAIN_CASES},`path marker C1 main/${mode}`);
    const replacedVisit=context=>replacementPresentation(context,'saved');
    const changedVisitOptions={fixture:'private-paths-changed-visit'};
    record(replacedVisit,mode,changedVisitOptions,`authored replacement changes the visit/${mode}`);
    const mainReplacedCases=process.env.EXACT_CHANGED_VISIT_MAIN_CASES;
    if(mainReplacedCases) record(replacedVisit,mode,{...changedVisitOptions,root:mainReplacedCases},
      `authored replacement changes the visit/main/${mode}`);
    for (const [label,fixture,journey,options] of pathJourneys) for (const engine of engines) {
      record(journey,mode,{fixture:`private-paths-${fixture}`,engine,...options},`recorded private paths ${[label,engine,mode].filter(Boolean).join('/')}`);
    }
    const pathsProbe = html => attachProbe(html,'const routePaths=new Map();',
      'matrix.savedPaths=()=>routePaths.get(historyEntry().key);');
    const checkPath=(label,journey,fixture,seed,assertion,options={})=>test(`history commits recorded private paths ${label}/${mode}`,()=>{
      const attempt=()=>run(journey,mode,{fixture:`private-paths-${fixture}`,seed,...options});
      return assertion ? assert.rejects(attempt,error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]===assertion) : attempt();
    },deadline);
    for (const [label, journey, fixture, probe, seed, assertion] of [
      ['bracket text',bracketRecordedPath,'stack',undefined,
        html=>attachProbe(html,'function publicPath(path){',
          String.raw`if(Array.isArray(path))path=path.map(key=>typeof key==='string'?key.replace(/"(?:[^"\\]|\\.)*"/g,'""'):key);`),
        'recorded paths exclude the typed key after a router key with bracket text departs'],
      ['second capture',recapturedPaths,'stack',pathsProbe,
        html=>attachProbe(html,'routePaths.set(key,{...routePaths.get(key),...fields});',
          'if(fields.focus&&publicPath(fields.focus))delete routePaths.get(key).focus;'),
        'a second capture keeps the public path in memory and state'],
    ]) {
      checkPath(`new ${label}`,journey,fixture,probe);
      checkPath(`${label} seed`,journey,fixture,html=>seed(probe?probe(html):html),assertion);
    }
    record(refusedRecordedPaths,mode,{fixture:'private-paths-stack'},`recorded private paths refusal and abort/${mode}`);
    record(cachedRecordedPaths,mode,{fixture:'private-paths-stack',cache:true},`recorded private paths cache/${mode}`);
    checkPath('no memory seed',context=>recordedPaths(context,'focus'),'stack',
      html=>attachProbe(html,'function routePresentation(){','return current();'),'same-document Back restores row focus');
    for(const leg of ['new documents','cache','reload before Back']) for(const marked of [false,true])
      record(context=>oldRecordedPaths(context,leg,marked),mode,
        {fixture:'private-paths-legacy',init:observeLegacyPlacement,cache:leg==='cache'},
        `recorded private paths f legacy ${leg}${marked?' different marker':''}/${mode}`);
    for (const [field,assertion] of [
      ['focus','the earlier row focus is ignored'],
      ['scroll','the legacy scroller offset is never written'],
    ]) {
      const seed=html=>attachProbe(attachProbe(html,'if(local&&state.pathMark===pathMark)return state;',
        `if(local&&state.pathMark!==pathMark&&state.${field})matrix.legacyValue={${field}:state.${field},focusVisit:state.focusVisit,focusFrame:state.focusFrame};`,
        true),'function routePresentation(){','if(matrix.legacyValue)return matrix.legacyValue;');
      checkPath(`legacy ${field} reader seed`,oldRecordedPaths,'legacy',seed,assertion,{init:observeLegacyPlacement});
    }
    const lateCleaning=html=>attachProbe(html,'if(local&&state.pathMark===pathMark)return state;',`
      if(local&&state.pathMark!==pathMark&&state.focus) {
        requestAnimationFrame(()=>requestAnimationFrame(()=>{
          const entry=navigation.currentEntry.getState();
          for(const key of pathFields)delete entry[key];
          navigation.updateCurrentEntry({state:entry});
        }));
        return state;
      }
    `,true);
    checkPath('late cleaning seed',context=>oldRecordedPaths(context,'reload before Back'),'legacy',lateCleaning,
      'the first scroller placement ignores an earlier record',{init:observeLegacyPlacement});
    const barePrefix=html=>{
      const parts=html.split(String.raw`^[\w-]*r`);
      assert.equal(parts.length,2,'one emitted compact path prefix');
      return parts.join('^r');
    };
    checkPath('bare compact prefix seed',compactRowPath,'stack',barePrefix,
      'recorded paths exclude the typed key after a compact row path departs n12');
    const main = process.env.EXACT_VISIT_MAIN_CASES;
    const legacyStamp = html => attachProbe(stamp(html,'v[0]=read()[0];'),'writing=true;',
      'if(!fields.router&&"visitState"in old)state.visitState=old.visitState;',true);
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
