import { afterAll, beforeAll, expect, test, setDefaultTimeout } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady, fixtureDeadlineMs} from './support/browser.mjs';

setDefaultTimeout(fixtureDeadlineMs * 3);
const root = resolve(import.meta.dir, '../..');
let server, serverExit, browser, cdp, site, fixtureTemp, fixtureExecutable;

// The browser comparison cannot begin until this public build path admits pages.
// Run explicitly while the location and publication prerequisites are unresolved.
test.skipIf(!process.env.EXACT_WEB_PAGES_ACCEPTANCE)('pages publication prerequisite for browser comparison', async () => {
  const temp = mkdtempSync(resolve(tmpdir(), 'exact-pages-acceptance-'));
  try {
    const child = Bun.spawn(['cargo', 'run', '-q', '-p', 'exact-cli', '--bin', 'exact', '--', '--static-web', 'build',
      'apps/web-fixture/pages', '--out', resolve(temp, 'site'), '--json'],
      {cwd: root, stdout: 'pipe', stderr: 'inherit'});
    const envelope = await new Response(child.stdout).json();
    expect(await child.exited, JSON.stringify(envelope.findings)).toBe(0);
  } finally { rmSync(temp, {recursive: true, force: true}); }
}, 30000);

async function fixtureBinary(){
  if(process.env.EXACT_WEB_TEST_BINARY)return process.env.EXACT_WEB_TEST_BINARY;
  const build=Bun.spawn(['cargo','test','-p','exact-static-web','--test','browser_fixture','--no-run','--message-format=json'],{cwd:root,stdout:'pipe',stderr:'inherit'});
  const output=await new Response(build.stdout).text();
  expect(await build.exited,output).toBe(0);
  const artifact=output.trim().split('\n').map(line=>JSON.parse(line)).find(row=>row.reason==='compiler-artifact'&&row.target.name==='browser_fixture'&&row.executable);
  if(!artifact)throw Error('browser_fixture build supplied no executable');
  return artifact.executable;
}

async function fixtureAddress(file,child) {
  let timer,active=true;
  const reading=(async()=>{
    while(active){
      try{return (await Bun.file(file).text()).trim();}
      catch(error){if(error.code!=='ENOENT')throw error;}
      if(child.exitCode!==null)throw Error(`browser_fixture exited before readiness: ${child.exitCode}`);
      await new Promise(resolve=>setTimeout(resolve,10));
    }
  })();
  try{return await Promise.race([reading,new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error(`browser_fixture did not become ready within ${fixtureDeadlineMs} ms`)),fixtureDeadlineMs)})]);}
  finally{active=false;clearTimeout(timer);}
}

test('a client hangs up mid-response and the next request is answered',async()=>{
  const seed=Bun.spawn([fixtureExecutable,'--exact','seeded_client_hangup_keeps_the_next_request_alive','--nocapture'],{cwd:root,stdout:'pipe',stderr:'inherit'});
  const output=await new Response(seed.stdout).text();expect(await seed.exited,output).toBe(0);expect(output).toContain('1 passed');
});

test('fixture stdout stays owned after readiness and garbage collection',async()=>{
  Bun.gc(true);
  expect(await(await fetch(`${site}/__stdout`)).text()).toBe('Output remains open');
  expect((await fetch(site)).status).toBe(200);
});

class DevTools {
  constructor(browser) {
    this.browser = browser;
    this.listeners = new Set();
    this.receive = message => { for (const listener of this.listeners) listener(message); };
    browser.cdp.listeners.push(this.receive);
  }
  call(method, params = {}, sessionId) {
    return this.browser.cdp.send(method, params, sessionId, fixtureDeadlineMs);
  }
  event(method, sessionId) {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { this.listeners.delete(listener); reject(new Error(`${method} deadline`)); }, fixtureDeadlineMs);
      const listener = message => {
        if (message.method !== method || message.sessionId !== sessionId) return;
        clearTimeout(timer); this.listeners.delete(listener); resolve(message.params);
      };
      this.listeners.add(listener);
    });
  }
}

beforeAll(async () => {
  fixtureTemp=mkdtempSync(resolve(tmpdir(),'exact-fixture-ready-'));
  const ready=resolve(fixtureTemp,'address');
  fixtureExecutable=await fixtureBinary();
  server = Bun.spawn([fixtureExecutable, 'std_site', '--ignored', '--nocapture'],
    { cwd: root, env:{...process.env,EXACT_WEB_READY:ready}, stdout:'inherit', stderr:'inherit' });
  serverExit = server.exited;
  site = await fixtureAddress(ready,server);
  browser = await cdpBrowser();
  cdp = new DevTools(browser);
}, fixtureDeadlineMs * 3);

afterAll(async () => {
  try {
    if (browser) {
      if (cdp) browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(cdp.receive), 1);
      await browser.close();
    }
  } finally {
    if (site) await fetch(`${site}/__stop`,{signal:AbortSignal.timeout(5000)}).then(response=>response.body?.cancel()).catch(()=>{});
    if (server) {
      let timer;
      try {
        const code=await Promise.race([serverExit,new Promise((_,reject)=>{
          timer=setTimeout(()=>{server.kill('SIGKILL');reject(Error('browser_fixture did not exit after its stop request'));},5000);
        })]);
        expect(code).toBe(0);
      }finally{clearTimeout(timer);if(fixtureTemp)rmSync(fixtureTemp,{recursive:true,force:true});}
    }
  }
});

async function tab(width = 1200, height = 800, browserContextId) {
  const {targetId, sessionId} = browserContextId ? await (async () => {
    const {targetId} = await cdp.call('Target.createTarget', {url:'about:blank', browserContextId});
    const {sessionId} = await cdp.call('Target.attachToTarget', {targetId, flatten:true});
    return {targetId, sessionId};
  })() : await browser.page();
  const call = (method, params) => cdp.call(method, params, sessionId);
  await call('Page.enable');
  await call('Runtime.enable');
  await call('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
  return {
    sessionId, call,
    navigate: async url => { const loaded = cdp.event('Page.loadEventFired', sessionId); await call('Page.navigate', { url }); await loaded; },
    evaluate: async expression => {
      const result = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
      return result.result.value;
    },
    close: () => cdp.call('Target.closeTarget', { targetId }),
  };
}

test('the page requests only its document, executes no script, and has an empty console', async () => {
  const page = await tab();
  const requests = [], scripts = [], console = [];
  const listener = message => {
    if (message.sessionId !== page.sessionId) return;
    if (message.method === 'Network.requestWillBeSent') requests.push(message.params.request.url);
    if (message.method === 'Debugger.scriptParsed') scripts.push(message.params.url);
    if (['Runtime.consoleAPICalled', 'Runtime.exceptionThrown', 'Log.entryAdded'].includes(message.method)) console.push(message);
  };
  try {
    await page.call('Network.enable'); await page.call('Debugger.enable'); await page.call('Log.enable');
    cdp.listeners.add(listener);
    await page.navigate(`${site}/`);
    expect(requests).toEqual([`${site}/`]);
    expect(scripts).toEqual([]);
    expect(console).toEqual([]);
    const structure = await page.evaluate(`({scripts:document.scripts.length, preloads:document.querySelectorAll('[rel="modulepreload"]').length, handlers:[...document.querySelectorAll('*')].flatMap(n=>[...n.attributes].filter(a=>/^on/i.test(a.name))).length, text:document.body.innerText})`);
    expect(structure).toEqual({ scripts: 0, preloads: 0, handlers: 0, text: 'Hello world' });
  } finally { cdp.listeners.delete(listener); await page.close(); }
});

for (const [width, height, name] of [[390, 844, 'phone'], [1200, 800, 'desktop']]) {
  test(`Hello world is visible and matches the copied kernel at ${name} width within half a pixel`, async () => {
    const page = await tab(width, height);
    try {
      // Native font metrics are measured independently of the emitted document.
      const metrics = await page.evaluate(`(()=>{const e=document.createElement('div');e.style.cssText='font:1rem system-ui,sans-serif;width:max-content';e.textContent='Hello world';document.body.append(e);const b=e.getBoundingClientRect();e.remove();return {advance:b.width,line:b.height}})()`);
      const kernel = await (await fetch(`${site}/__kernel?w=${width}&h=${height}&advance=${metrics.advance}&line=${metrics.line}`)).json();
      await page.navigate(`${site}/`);
      if (process.env.EXACT_WEB_GEOMETRY_SEED === '1') await page.evaluate(`document.body.querySelector('div').style.transform='translateX(1px)'`);
      const actual = await page.evaluate(`(()=>{const e=document.body.querySelector('div');const b=e.getBoundingClientRect();const s=getComputedStyle(e);return {x:b.x,y:b.y,width:b.width,height:b.height,text:e.innerText,visible:s.display!=='none'&&s.visibility==='visible'&&b.height>0}})()`);
      console.info(`${name} geometry: ${JSON.stringify({viewport:[width,height],browser:actual,kernel})}`);
      expect(actual.text).toBe('Hello world'); expect(actual.visible).toBe(true);
      for (const key of ['x', 'y', 'width', 'height']) expect(Math.abs(actual[key] - kernel[key]), `${name} ${key}: browser=${actual[key]}, kernel=${kernel[key]}`).toBeLessThanOrEqual(0.5);
    } finally { await page.close(); }
  });
}

for (const mode of ['release', 'development']) {
  const url = route => `${site}${route}?layout-defaults=${mode}`;
  for (const size of [8, 64]) test(`layout defaults match the kernel on the first keyed mount (${mode}, ${size} retained rows)`, async () => {
    const page = await tab(800, 600);
    const expected = await (await fetch(`${site}/layout-defaults.json`)).json();
    expect(expected.map(boxes => boxes.map(Math.round))).toEqual(Array(2).fill([60, 98, 50, 110, 36, 80]));
    const read = () => page.evaluate(`(() => {
      const element = id => document.querySelector('[data-testid="'+id+'"]');
      const rect = id => element(id).getBoundingClientRect();
      const heading = element('heading'), button = element('bordered');
      if (!heading || !button) return {mounted: [...document.querySelectorAll('h2,button')].length};
      const row = rect('heading-row'), bordered = rect('bordered');
      return {
        tag: heading.localName, title: heading.textContent,
        boxes: [row.height, bordered.width, bordered.height, rect('below').y - row.y,
          rect('spaced-row').height, rect('budgeted').width],
      };
    })()`);
    const labels = ['heading row height', 'button width', 'button height', 'content offset', 'authored margins', 'outer width budget'];
    const check = (actual, boxes) => {
      if (!boxes) return actual.mounted === 0 ? [] : ['elements existed before the first mount'];
      if (!actual.boxes) return ['first keyed row did not mount'];
      return labels.flatMap((name, i) =>
        Math.abs(actual.boxes[i] - boxes[i]) <= 0.1 ? [] : [name]);
    };
    try {
      await page.call('Emulation.setScriptExecutionDisabled', {value:true});
      await page.navigate(url('/'));
      expect(check(await read())).toEqual([]);
      await page.call('Emulation.setScriptExecutionDisabled', {value:false});
      await page.navigate(url('/'));
      const input = `document.querySelector('[data-testid=change]')`;
      await fixtureReady(page, mode, `!!${input}?.oninput`);
      const type = async (target, value) => {
        await page.evaluate(`${target}.focus()`);
        await page.call('Input.insertText', {text:value});
      };
      const resize = `document.querySelector('[data-testid=resize]')`;
      if (size === 64) await type(resize, '64');
      expect(await page.evaluate(`document.querySelectorAll('[data-testid^="kept-"]').length`)).toBe(size);
      expect(check(await read())).toEqual([]);
      await page.evaluate(`{
        const parent = document.querySelector('body');
        parent.append(document.createElement('h2'), document.createElement('button'));
      }`);
      expect(check(await read())).toEqual(['elements existed before the first mount']);
      await page.evaluate(`document.querySelectorAll('h2,button').forEach(node => node.remove())`);
      if (mode === 'development') await page.evaluate(`{
        const set = Element.prototype.setAttribute;
        const get = Element.prototype.getAttribute;
        window.layoutWork = {reads: 0, writes: 0};
        Element.prototype.getAttribute = function(name) {
          if (name === 'data-exact-layout') window.layoutWork.reads++;
          return get.call(this, name);
        };
        Element.prototype.setAttribute = function(name, value) {
          if (name === 'data-exact-layout') window.layoutWork.writes++;
          return set.call(this, name, value);
        };
      }`);
      const started = performance.now();
      await type(input, 'After');
      if (mode === 'development') {
        const elapsed = performance.now() - started;
        const readWork = () => page.evaluate('window.layoutWork');
        const within = ({reads, writes}, newNodes, keptNodes) =>
          reads <= newNodes + keptNodes && writes <= newNodes;
        const mount = await readWork();
        expect(mount.writes).toBe(2);
        expect(within(mount, 2, 0)).toBe(true);
        await page.evaluate(`{
          const marker = document.querySelector('[data-exact-layout]');
          marker.setAttribute('data-exact-layout', marker.dataset.exactLayout);
        }`);
        expect(within(await readWork(), 2, 0)).toBe(false);
        await page.evaluate('window.layoutWork = {reads: 0, writes: 0}');
        await type(resize, size === 8 ? '64' : 'x');
        expect(await page.evaluate(`document.querySelectorAll('[data-testid^="kept-"]').length`)).toBe(size === 8 ? 64 : 8);
        const retained = await readWork();
        expect(within(retained, 0, 2)).toBe(true);
        console.info(`LAYOUT_DEFAULTS_WORK retained=${size} created=2 mount=${JSON.stringify(mount)} kept=${JSON.stringify(retained)} input_ms=${elapsed.toFixed(3)}`);
      }
      const live = await read();
      expect(check(live, expected[0])).toEqual([]);
      expect([live.tag, live.title]).toEqual(['h2', 'After']);
      expect(await page.evaluate(`document.querySelector('[data-testid=spaced]').hasAttribute('data-exact-layout')`)).toBe(false);
      expect(await page.evaluate(`document.querySelector('[data-testid=budgeted]').hasAttribute('data-exact-layout')`)).toBe(false);
      for (const [id, css, error] of [
        ['heading', 'margin-block:0.83em;', 'heading row height'],
        ['bordered', 'box-sizing:border-box;', 'button height'],
      ]) {
        const target = `document.querySelector('[data-testid=${id}]')`;
        const saved = await page.evaluate(`${target}.style.cssText`);
        await page.evaluate(`${target}.style.cssText += ${JSON.stringify(css)}`);
        const errors = check(await read(), expected[0]);
        expect(errors).toContain(error);
        expect(errors).toContain('content offset');
        await page.evaluate(`${target}.style.cssText = ${JSON.stringify(saved)}`);
      }
      await page.call('Emulation.setScriptExecutionDisabled', {value:true});
      await page.navigate(url('/rebuilt'));
      const rebuilt = await read();
      expect(check(rebuilt, expected[1])).toEqual([]);
      expect(rebuilt).toEqual(live);
      await page.call('Emulation.setScriptExecutionDisabled', {value:false});
      await page.navigate(url('/rebuilt'));
      await fixtureReady(page, mode, `!!${input}?.oninput`);
      expect(await read()).toEqual(rebuilt);
      console.info(`LAYOUT_DEFAULTS ${mode} ${JSON.stringify({expected, live, rebuilt})}`);
    } finally { await page.close(); }
  });

  test(`layout defaults yield to the published fragment and embedder styles (${mode})`, async () => {
    const page = await tab();
    const read = () => page.evaluate(`(() => {
      const element = id => document.querySelector('[data-testid="'+id+'"]');
      const css = id => getComputedStyle(element(id));
      return {
        embedMargin: css('embed-heading').marginBlockStart,
        embedBox: css('embed-button').boxSizing,
        embedWidth: element('embed-button').getBoundingClientRect().width,
        authored: [css('spaced').marginBlockStart, css('spaced').marginBlockEnd],
        ordinary: parseFloat(getComputedStyle(document.querySelector('#ordinary')).marginBlockStart),
        displayRows: ['hidden', 'native'].map(id =>
          [...(element(id).getAttribute('style') || '').matchAll(/display:([^;]+);/g)].map(m => m[1])),
      };
    })()`);
    const check = ({embedMargin, embedBox, embedWidth, authored, ordinary, displayRows}) => [
      ...(embedMargin === '12px' ? [] : ['embedding heading margin']),
      ...(embedBox === 'border-box' && embedWidth === 80 ? [] : ['embedding button box']),
      ...(authored.join(',') === '7px,9px' ? [] : ['authored heading margin']),
      ...(ordinary > 0 ? [] : ['ordinary HTML heading margin']),
      ...(JSON.stringify(displayRows) === '[["none"],["flex"]]' ? [] : ['superseded display declaration']),
    ];
    try {
      await page.navigate(url('/embed'));
      expect(check(await read())).toEqual([]);
      for (const [target, mutation, error] of [
        ['[data-testid=embed-heading]', 'node.style.marginBlock="0"', 'embedding heading margin'],
        ['[data-testid=embed-button]', 'node.style.boxSizing="content-box"', 'embedding button box'],
        ['[data-testid=spaced]', 'node.style.marginBlock="0"', 'authored heading margin'],
        ['#ordinary', 'node.style.marginBlock="0"', 'ordinary HTML heading margin'],
        ['[data-testid=hidden]', 'node.setAttribute("style","display:block;"+node.getAttribute("style"))', 'superseded display declaration'],
      ]) {
        await page.evaluate(`{const node=document.querySelector(${JSON.stringify(target)});${mutation}}`);
        expect(check(await read())).toEqual([error]);
        await page.navigate(url('/embed'));
      }
    } finally { await page.close(); }
  });

  test(`layout defaults let the browser close a published popover (${mode})`, async () => {
    const page = await tab();
    const state = () => page.evaluate(`(() => {
      const query = document.getElementById('query');
      return [query.matches(':popover-open'), query.getClientRects().length > 0];
    })()`);
    const closed = reading => reading[0] === false && reading[1] === false;
    try {
      await page.navigate(url('/embed'));
      expect(closed(await state())).toBe(true);
      const point = await page.evaluate(`(() => {
        const r = document.querySelector('[data-testid=invoker]').getBoundingClientRect();
        return {x:r.x + r.width/2,y:r.y + r.height/2};
      })()`);
      for (const type of ['mousePressed', 'mouseReleased']) {
        await page.call('Input.dispatchMouseEvent', {type, ...point, button:'left', clickCount:1});
      }
      expect(await state()).toEqual([true, true]);
      for (const type of ['keyDown', 'keyUp']) {
        await page.call('Input.dispatchKeyEvent', {type, key:'Escape', code:'Escape', windowsVirtualKeyCode:27});
      }
      expect(closed(await state())).toBe(true);
      await page.evaluate(`document.getElementById('query').style.display = 'block'`);
      const seeded = await state();
      expect(seeded).toEqual([false, true]);
      expect(closed(seeded)).toBe(false);
    } finally { await page.close(); }
  });
}

test('two copies stay inside their roots and styles stay inside their scope', async () => {
  const page = await tab();
  try {
    await page.navigate(`${site}/two.html`);
    const result = await page.evaluate(`(()=>{const roots=['left','right'].map(id=>{const e=document.getElementById(id);return {text:e.innerText,count:e.querySelectorAll('div').length,font:getComputedStyle(e.firstElementChild.nextElementSibling).fontFamily,visible:e.getBoundingClientRect().height>0}});return {roots,ids:[...document.querySelectorAll('[id]')].map(e=>e.id),outside:getComputedStyle(document.querySelector('p')).fontFamily}})()`);
    expect(result.ids).toEqual(['left', 'right']);
    for (const instance of result.roots) {
      expect(instance.text).toBe('Hello world'); expect(instance.count).toBe(1); expect(instance.visible).toBe(true);
      expect(instance.font).toContain('system-ui');
    }
    expect(result.outside).not.toContain('system-ui');
  } finally { await page.close(); }
});

test('/nope answers with the emitted 404 document', async () => {
  const response = await fetch(`${site}/nope`);
  expect(response.status).toBe(404);
  expect(await response.text()).toContain('<h1>Not found</h1>');
  const page = await tab();
  try { await page.navigate(`${site}/nope`); expect(await page.evaluate('document.body.innerText')).toBe('Not found'); }
  finally { await page.close(); }
});


async function counterSteps(page, prefix = '', origin = site) {
  const slice = await (await fetch(`${origin}/slice.json`)).json();
  for (const step of slice.step) {
    if (step.open) {
      await page.navigate(`${origin}${step.open}`);
      if(origin===site) await page.evaluate(`self.counterNodes=['counter-heading','counter-value','counter-increment'].map(id=>document.querySelector('[data-testid="'+id+'"]'))`);
    }
    for (const event of step.events ?? []) {
      const selector = `${prefix} [data-testid="${event.press}"]`;
      const box = await page.evaluate(`(()=>{const b=document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();return {x:b.x+b.width/2,y:b.y+b.height/2}})()`);
      await page.call('Input.dispatchMouseEvent', {type:'mousePressed',button:'left',clickCount:1,...box});
      await page.call('Input.dispatchMouseEvent', {type:'mouseReleased',button:'left',clickCount:1,...box});
      await page.evaluate('Promise.resolve(self.exact?.ready).then(()=>null)');
    }
    for (const [id, texts] of Object.entries(step.shows)) {
      const expression = `document.querySelector(${JSON.stringify(`${prefix} [data-testid="${id}"]`)}).textContent`;
      if(origin !== site) {
        await fixtureReady(page, step.name, `(${expression})===${JSON.stringify(texts.join(''))}`);
      }
      expect(await page.evaluate(expression), step.name).toBe(texts.join(''));
    }
    if(origin===site) expect(await page.evaluate(`self.counterNodes.every(n=>n.isConnected && n===document.querySelector('[data-testid="'+n.dataset.testid+'"]'))`)).toBe(true);
  }
}

test('counter steps match the engine definition', async () => {
  const page = await tab();
  const errors=[];
  const listener=message=>{ if(message.sessionId===page.sessionId && message.method==='Runtime.exceptionThrown') errors.push(message.params); };
  cdp.listeners.add(listener);
  try { await counterSteps(page); expect(errors).toEqual([]); expect(await page.evaluate('document.scripts.length')).toBe(1); }
  finally { cdp.listeners.delete(listener); await page.close(); }
});

async function nestedPress(page) {
  const expected = await (await fetch(`${site}/nested-state.json`)).json();
  await page.navigate(`${site}/nested/counter`);
  const box = await page.evaluate(`(()=>{const b=document.querySelector('[data-testid="counter-increment"]').getBoundingClientRect();return {x:b.x+b.width/2,y:b.y+b.height/2}})()`);
  await page.call('Input.dispatchMouseEvent', {type:'mousePressed',button:'left',clickCount:1,...box});
  await page.call('Input.dispatchMouseEvent', {type:'mouseReleased',button:'left',clickCount:1,...box});
  expect(await page.evaluate(`document.querySelector('[data-testid="counter-value"]').textContent`), 'innermost press matches engine').toBe(expected);
}

test('counter nested press runs only the engine handler', async () => {
  const page = await tab();
  try { await nestedPress(page); } finally { await page.close(); }
});

async function variantSteps(page) {
  await counterSteps(page, '', `${site}/variant`);
  expect(await page.evaluate(`[...document.scripts].map(s=>s.textContent).join('\\n')`), 'unreachable action').not.toContain('unused');
}

test('counter uses the changed plan and omits an unreachable action', async () => {
  const page = await tab();
  try { await variantSteps(page); }
  finally { await page.close(); }
});

test('counter first paint survives disabled JavaScript', async () => {
  const page = await tab();
  try {
    await page.call('Emulation.setScriptExecutionDisabled', {value:true});
    await page.navigate(`${site}/counter`);
    expect(await page.evaluate(`document.querySelector('[data-testid="counter-value"]').textContent`)).toBe('0');
  } finally { await page.close(); }
});

async function independent(page) {
  await page.navigate(`${site}/active-two.html`);
  await page.evaluate(`document.querySelector('#left [data-testid="counter-increment"]').click()`);
  expect(await page.evaluate(`['left','right'].map(id=>document.querySelector('#'+id+' [data-testid="counter-value"]').textContent)`)).toEqual(['1','0']);
  await page.evaluate(`document.querySelector('#right [data-testid="counter-increment"]').click()`);
  expect(await page.evaluate(`['left','right'].map(id=>document.querySelector('#'+id+' [data-testid="counter-value"]').textContent)`)).toEqual(['1','1']);
}

test('counter mounts own independent state', async () => {
  const page = await tab();
  try { await independent(page); } finally { await page.close(); }
});

for (const [name, mutate, two, path, accept, failure] of [
  ['seeded_counter_nested_press_bubbles', html=>html.replaceAll('e.stopPropagation();', ''), false, '/nested/counter', nestedPress, 'innermost press matches engine'],
  ['seeded_counter_emitter_prints_every_action', html=>html.replace(/<\/script>(?![\s\S]*<\/script>)/, 'function unused(){focus("unused")}</script>'), false, '/variant/counter', variantSteps, 'unreachable action'],
  ['seeded_counter_handler_adds_two', html=>html.replaceAll('+1)', '+2)'), false],
  ['seeded_counter_binding_targets_another_node', html=>html.replace('.firstChild.data=', `.ownerDocument.querySelector('[data-testid="counter-heading"]').firstChild.data=`), false],
  ['seeded_counter_module_state', html=>html.replace(/let s(\d+)=0;/g, 'window.shared??=0;').replace(/s\d+/g, 'window.shared'), true],
]) {
  test(name, async () => {
    const page = await tab();
    try {
      await page.call('Fetch.enable', {patterns:[{urlPattern:'*',requestStage:'Response'}]});
      const listener = async message => {
        if(message.sessionId!==page.sessionId || message.method!=='Fetch.requestPaused') return;
        const {requestId,request}=message.params;
        if(!request.url.endsWith(path ?? (two ? '/active-two.html' : '/counter'))) return page.call('Fetch.continueRequest',{requestId});
        const response=await page.call('Fetch.getResponseBody',{requestId});
        const original=response.base64Encoded ? Buffer.from(response.body,'base64').toString() : response.body;
        const body=mutate(original);
        expect(body).not.toBe(original);
        await page.call('Fetch.fulfillRequest',{requestId,responseCode:200,responseHeaders:[{name:'Content-Type',value:'text/html'}],body:Buffer.from(body).toString('base64')});
      };
      cdp.listeners.add(listener);
      try { await expect(accept ? accept(page) : two ? independent(page) : counterSteps(page)).rejects.toThrow(failure ?? (two ? 'expect(received)' : 'press once')); }
      finally { cdp.listeners.delete(listener); }
      console.info(`${name}: acceptance refused mutated emitted page`);
    } finally { await page.close(); }
  });
}


async function productsSteps(page, origin = site) {
  const slice = await (await fetch(`${site}/products-slice.json`)).json();
  let url;
  for (const step of slice.step) {
    if (step.open) await page.navigate(`${origin}${step.open}`);
    for (const event of step.events ?? []) {
      if (event.back) await page.evaluate('history.back()');
      else {
        const box = await page.evaluate(`(()=>{const e=document.querySelector('[data-testid="${event.press}"]');if(e.tagName!=='A')throw Error('filter must be an anchor');const b=e.getBoundingClientRect();return {x:b.x+b.width/2,y:b.y+b.height/2}})()`);
        await page.call('Input.dispatchMouseEvent', {type:'mousePressed',button:'left',clickCount:1,...box});
        await page.call('Input.dispatchMouseEvent', {type:'mouseReleased',button:'left',clickCount:1,...box});
      }
    }
    url = step.url ?? url;
    await fixtureReady(page, `${step.name}: engine URL`, `location.pathname+location.search===${JSON.stringify(url)}&&document.readyState==='complete'`);
    const actual = await page.evaluate('location.pathname+location.search');
    expect(actual, `${step.name}: engine URL`).toBe(url);
    if(origin===site) expect(await page.evaluate('document.scripts.length'), 'zero script closure').toBe(0);
    for (const [id,texts] of Object.entries(step.shows ?? {})) {
      const actual = await page.evaluate(`(()=>{const e=document.querySelector('[data-testid="${id}"]');const w=document.createTreeWalker(e,NodeFilter.SHOW_TEXT);const out=[];while(w.nextNode())out.push(w.currentNode.data);return out})()`);
      expect(actual, `${step.name}: engine texts`).toEqual(texts);
    }
  }
}

test('products URL steps match the engine without script', async () => {
  const page = await tab();
  try {
    await page.call('Emulation.setScriptExecutionDisabled',{value:true});
    await productsSteps(page);
  } finally { await page.close(); }
});

for (const [name, mutate, failure] of [
  ['seeded_products_ignore_query', (html, all)=>html.slice(0,html.indexOf('<div data-testid="product-list"'))+all.slice(all.indexOf('<div data-testid="product-list"')), 'engine texts'],
  ['seeded_products_wrong_href', html=>html.replace('href="/products?category=storage"','href="/products?category=light"'), 'engine URL'],
  ['seeded_products_script_element', html=>html.replace('</body>', '<script>0</script></body>'), 'zero script closure'],
]) {
  test(name, async () => {
    const page = await tab();
    const all = await (await fetch(`${site}/products`)).text();
    const listener = async message => {
      if(message.sessionId!==page.sessionId || message.method!=='Fetch.requestPaused') return;
      const {requestId,request} = message.params;
      if(new URL(request.url).pathname!=='/products') return page.call('Fetch.continueRequest',{requestId});
      const response=await page.call('Fetch.getResponseBody',{requestId});
      const original=response.base64Encoded ? Buffer.from(response.body,'base64').toString() : response.body;
      const body=mutate(original,all);
      await page.call('Fetch.fulfillRequest',{requestId,responseCode:200,responseHeaders:[{name:'Content-Type',value:'text/html'}],body:Buffer.from(body).toString('base64')});
    };
    try {
      await page.call('Fetch.enable',{patterns:[{urlPattern:'*',requestStage:'Response'}]});
      cdp.listeners.add(listener);
      await expect(productsSteps(page)).rejects.toThrow(failure);
      console.info(`${name}: shared acceptance refused mutated emitted page`);
    } finally { cdp.listeners.delete(listener); await page.close(); }
  });
}

// The trial supplies only served artifacts; both targets use the existing observations.
test.skipIf(!process.env.EXACT_WEB_TRIAL)('step 2a: three pages pass before bytes are compared', async () => {
  const { readFileSync, writeFileSync } = await import('node:fs');
  const { brotliCompressSync, constants } = await import('node:zlib');
  const base = resolve(process.env.EXACT_WEB_TRIAL);
  const readings = {browser:await cdp.call('Browser.getVersion'), builds:{}};
  for(const name of ['hello','counter','products']) {
    const dir=resolve(base,name), info=JSON.parse(readFileSync(resolve(dir,'trial.json')));
    const server=Bun.serve({port:0,hostname:'127.0.0.1',fetch(request) {
      const url=new URL(request.url), path=url.pathname+url.search;
      if(path==='/slice.json') return fetch(`${site}/slice.json`);
      const file=info.routes[path] ?? url.pathname.slice(1);
      return new Response(Bun.file(resolve(dir,file)),{headers:{'Content-Type':file.endsWith('.js')?'text/javascript':file.endsWith('.css')?'text/css':'text/html'}});
    }});
    try {
      for(const [build,origin] of [['fresh',site],['cut',server.url.origin]]) {
        const accept=async page=>{
          if(name==='counter') await counterSteps(page,'',origin);
          else if(name==='products') await productsSteps(page,origin);
          else {await page.navigate(origin+'/');expect(await page.evaluate('document.body.innerText')).toBe('Hello world');}
        };
        const verify=await tab();
        try {await accept(verify);} finally {await verify.close();}
        const cases=name==='hello'?['/']:name==='counter'?['/counter']:Object.keys(info.routes);
        for(const url of cases) {
          const metrics=[]; let closure;
          for(let i=0;i<20;i++) {
            // A new isolated browser context gives each sample an empty HTTP and module cache.
            const {browserContextId}=await cdp.call('Target.createBrowserContext');
            const page=await tab(1200,800,browserContextId);
            const urls=new Set(), errors=[];
            const listener=m=>{
              if(m.sessionId!==page.sessionId)return;
              if(m.method==='Network.responseReceived' && m.params.response.url.startsWith(origin))urls.add(m.params.response.url);
              if(m.method==='Runtime.exceptionThrown')errors.push(m.params);
            };
            try {
              cdp.listeners.add(listener);await page.call('Network.enable');
              await page.call('Network.setCacheDisabled',{cacheDisabled:true});
              await cdp.call('Tracing.start',{categories:'v8,devtools.timeline,disabled-by-default-v8.compile',transferMode:'ReturnAsStream'});
              await page.navigate(origin+url);
              if(build==='cut' && name==='counter') {
                // Include deferred activation in the cost, without changing app state.
                await page.evaluate("import('/app.js').then(()=>Promise.resolve(self.exact?.ready))");
              }
              const complete=cdp.event('Tracing.tracingComplete');await cdp.call('Tracing.end');
              const {stream}=await complete;let trace='';
              for(;;){const part=await cdp.call('IO.read',{handle:stream});trace+=part.data;if(part.eof)break;}
              await cdp.call('IO.close',{handle:stream});
              const events=JSON.parse(trace).traceEvents.filter(e=>e.ph==='X');
              const scopes=events.filter(e=>['EvaluateScript','v8.compileModule','v8.evaluateModule','FunctionCall','v8.parseOnBackground'].includes(e.name));
              const parse=events.filter(e=>['V8.ParseProgram','V8.ParseFunction','V8.PreParse','v8.parseOnBackgroundParsing'].includes(e.name)&&scopes.some(s=>s.tid===e.tid&&s.ts<=e.ts&&s.ts+s.dur>=e.ts+e.dur));
              let parseUs=0;
              for(const tid of new Set(parse.map(e=>e.tid))) {let end=0;for(const e of parse.filter(e=>e.tid===tid).sort((a,b)=>a.ts-b.ts)){parseUs+=Math.max(0,e.ts+e.dur-Math.max(end,e.ts));end=Math.max(end,e.ts+e.dur);}}
              metrics.push({parse_ms:parseUs/1000,evaluation_ms:events.filter(e=>['EvaluateScript','v8.evaluateModule'].includes(e.name)).reduce((sum,e)=>sum+e.dur,0)/1000});
              expect(errors).toEqual([]);
              closure=await Promise.all([...urls].map(async url=>{const b=Buffer.from(await(await fetch(url)).arrayBuffer());return {file:new URL(url).pathname,raw:b.length,brotli:brotliCompressSync(b,{params:{[constants.BROTLI_PARAM_QUALITY]:11,[constants.BROTLI_PARAM_LGWIN]:22}}).length};}));
            } finally {cdp.listeners.delete(listener);await page.close();await cdp.call('Target.disposeBrowserContext',{browserContextId});}
          }
          const summary=Object.fromEntries(['parse_ms','evaluation_ms'].map(k=>{const v=metrics.map(m=>m[k]).sort((a,b)=>a-b);return [k,{median:(v[9]+v[10])/2,min:v[0],max:v[19]}];}));
          const result={closure,raw:closure.reduce((s,f)=>s+f.raw,0),brotli:closure.reduce((s,f)=>s+f.brotli,0),summary,metrics,cases:name==='hello'?1:name==='counter'?3:8,semantic_lines:build==='cut'?info.semantic_lines:name==='counter'?JSON.parse(readFileSync(resolve(base,'fresh-lines.json'))):0};
          readings.builds[`${name} ${url} ${build}`]=result;
          console.info(`${name} ${url} ${build}: ${JSON.stringify({...result,metrics:undefined,closure:undefined})}`);
        }
      }
    } finally {server.stop(true);}
  }
  writeFileSync(resolve(base,'reading.json'),JSON.stringify(readings,null,2));
},300000);

// Shared committed checkpoints are also run by exact-engine-slice.
async function draftSteps(page, select = () => true) {
  const slice=await(await fetch(`${site}/draft-slice.json`)).json();
  for(const step of slice.step.filter(step => step.open || select(step))) {
    if(step.open) await page.navigate(`${site}/draft`);
    if(step.name==='the same input is a no-op') await page.evaluate(`self.draftValueWrites=0;const n=document.querySelector('[data-testid="draft"]');const d=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value');Object.defineProperty(n,'value',{get(){return d.get.call(this)},set(v){draftValueWrites++;d.set.call(this,v)}});self.draftChanges=[];self.draftObserver=new MutationObserver(x=>self.draftChanges.push(...x));self.draftObserver.observe(document.body,{subtree:true,childList:true,characterData:true,attributes:true})`);
    for(const event of step.events ?? []) {
      if(event.press) await page.evaluate(`document.querySelector('[data-testid="${event.press}"]').click()`);
      else {
        const [id,text]=event.text;
        const selector=JSON.stringify(`[data-testid="${id}"]`);
        if(step.name==='counted action accepts repeated composed text') {
          await page.evaluate(`(()=>{const n=document.querySelector(${selector});n.dispatchEvent(new CompositionEvent('compositionstart',{bubbles:true}));n.value=${JSON.stringify(text)};n.dispatchEvent(new InputEvent('input',{bubbles:true,isComposing:true,data:${JSON.stringify(text)}}));n.dispatchEvent(new CompositionEvent('compositionend',{bubbles:true,data:${JSON.stringify(text)}}));n.dispatchEvent(new InputEvent('input',{bubbles:true,inputType:'insertText',data:${JSON.stringify(text)}}));})()`);
        } else if(step.name.includes('composed')) {
          // Chrome's editor marks the text. An input reader is told the marked text, the field keeps
          // it, and the commit that repeats it tells nothing (LLP 1172.011.000 §4): one turn, as the engine's Text.
          await page.evaluate(`document.querySelector(${selector}).focus()`);
          await page.call('Input.imeSetComposition',{text,selectionStart:text.length,selectionEnd:text.length,replacementStart:0,replacementEnd:100});
          expect(await page.evaluate(`document.querySelector(${selector}).value`),'platform owns marked value').toBe(text);
          for(const [shown,texts] of Object.entries(step.shows)) {
            const heard=await page.evaluate(`(()=>{const n=document.querySelector('[data-testid="${shown}"]');return n.tagName==='INPUT'?null:n.textContent})()`);
            if(heard!==null) expect(heard,'an input reader hears marked text').toBe(texts.join(''));
          }
          await page.call('Input.insertText',{text});
        } else {
          await page.evaluate(`(()=>{const n=document.querySelector(${selector});n.dispatchEvent(new InputEvent('beforeinput',{bubbles:true,inputType:'insertText',data:${JSON.stringify(text)}}));Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(n,${JSON.stringify(text)});n.dispatchEvent(new InputEvent('input',{bubbles:true,inputType:'insertText',data:${JSON.stringify(text)}}));})()`);
        }
      }
    }
    for(const [id,texts] of Object.entries(step.shows)) {
      expect(await page.evaluate(`(()=>{const n=document.querySelector('[data-testid="${id}"]');return n.tagName==='INPUT'?n.value:n.textContent})()`),step.name).toBe(texts.join(''));
    }
    if(step.name==='the same input is a no-op') expect(await page.evaluate('draftObserver.disconnect();draftChanges.length+draftValueWrites'), 'unchanged input has no DOM write').toBe(0);
  }
}
test('draft steps match the hostless engine and preserve composition',async()=>{
  const page=await tab();try{await draftSteps(page);}finally{await page.close();}
});
test('draft constant assignments match the engine with and without composition',async()=>{
  const page=await tab();try{await draftSteps(page,step=>step.name.startsWith('constant'));}finally{await page.close();}
});
test('draft counted actions match the engine with and without composition',async()=>{
  const page=await tab();try{await draftSteps(page,step=>step.name.startsWith('counted'));}finally{await page.close();}
});
for(const [name,mutate,failure] of [
  ['seeded_draft_writes_on_compositionupdate',s=>s.replace("'compositionend'", "'compositionupdate'"),'platform owns marked value'],
  ['seeded_draft_composition_is_not_heard',s=>s.replace('if(n.composing){if(n._heard===p.value)return;n._heard=p.value;}','if(n.composing)return;'),'an input reader hears marked text'],
  ['seeded_draft_double_composition',s=>s.replace('if(n._heard===p.value)return;',''),'counted action accepts composed text'],
  ['seeded_draft_keeps_refused_text',s=>s.replace('finally{n._reading=previous;controlRepair(n);}','finally{n._reading=previous;}'),'constant assignment refuses typed text'],
  ['seeded_draft_wrong_parameter',s=>s.replaceAll('e.target.value','"wrong"'),'type a draft'],
  ['seeded_draft_derive_does_not_update',s=>s.replace(/n\d+\.firstChild\.data=(?!=)/g,'self.discarded='),'type a draft'],
]) test(name,async()=>{
  const page=await tab();
  const listener=async m=>{
    if(m.sessionId!==page.sessionId||m.method!=='Fetch.requestPaused')return;
    const {requestId,request}=m.params;
    if(!request.url.endsWith('/draft'))return page.call('Fetch.continueRequest',{requestId});
    const r=await page.call('Fetch.getResponseBody',{requestId});
    const original=r.base64Encoded?Buffer.from(r.body,'base64').toString():r.body;
    const changed=mutate(original);expect(changed).not.toBe(original);
    await page.call('Fetch.fulfillRequest',{requestId,responseCode:200,responseHeaders:[{name:'Content-Type',value:'text/html'}],body:Buffer.from(changed).toString('base64')});
  };
  try{
    await page.call('Fetch.enable',{patterns:[{urlPattern:'*',requestStage:'Response'}]});cdp.listeners.add(listener);
    await expect(draftSteps(page)).rejects.toThrow(failure);
    console.info(`${name}: unchanged acceptance refuses emitted mutant`);
  }finally{cdp.listeners.delete(listener);await page.close();}
});

const {feedTests}=await import('./feed-browser.mjs');
const compareFeed=feedTests({test,expect,tab,site:()=>site,connection:()=>cdp});
const {savesTests}=await import('./saves-browser.mjs');
savesTests({test,expect,compare:compareFeed,site:()=>site});
const {refusalsTests}=await import('./refusals-browser.mjs');
refusalsTests({test,expect,tab,site:()=>site,connection:()=>cdp});

async function repeatedSteps(mutate=s=>s) {
  const original=await(await fetch(`${site}/repeated`)).text();
  const html=mutate(original);if(mutate.seed)expect(html,mutate.seed).not.toBe(original);
  const expected=await(await fetch(`${site}/repeated.json`)).json();
  const page=await tab();
  const listener=async m=>{
    if(m.sessionId!==page.sessionId||m.method!=='Fetch.requestPaused')return;
    const {requestId,request}=m.params;
    if(request.url.endsWith('/repeated'))await page.call('Fetch.fulfillRequest',{requestId,responseCode:200,responseHeaders:[{name:'Content-Type',value:'text/html'}],body:Buffer.from(html).toString('base64')});
    else await page.call('Fetch.continueRequest',{requestId});
  };
  let index=0;
  async function check(verdict='Accepted') {
    const actual=await page.evaluate(`({verdict:${JSON.stringify(verdict)},selected:document.querySelector('[data-testid="selected"]').textContent,rows:document.querySelector('[data-testid="list"]').textContent})`);
    expect(actual,`repeated checkpoint ${index}`).toEqual(expected[index++]);
  }
  async function reply(ticket,rows) {
    return page.evaluate(`document.body.exact.deliver(document.body.exact.capabilities[${ticket}],{status:200,body:${JSON.stringify(JSON.stringify(rows))}})`);
  }
  try {
    cdp.listeners.add(listener);
    await page.call('Fetch.enable',{patterns:[{urlPattern:'*/repeated',requestStage:'Request'}]});
    await page.call('Page.addScriptToEvaluateOnNewDocument',{source:'self.fetch=()=>new Promise(()=>{});'});
    await page.navigate(`${site}/repeated`);
    expect(await reply(0,[{id:'a',title:'First'},{id:'b',title:'Second'}])).toBe('Accepted');
    await check();
    await page.evaluate(`self.savedRow=document.querySelector('[data-testid="button-a"]');self.savedPress=savedRow._door;self.otherRow=document.querySelector('[data-testid="button-b"]');savedRow.click()`);
    await check();
    await page.evaluate(`document.querySelector('[data-testid="refresh"]').click()`);
    await reply(1,[{id:'b',title:'Second'},{id:'a',title:'Changed'}]);
    await check();
    expect(await page.evaluate(`savedRow===document.querySelector('[data-testid="button-a"]')&&otherRow===document.querySelector('[data-testid="button-b"]')`),'repeated keys preserve row identity').toBe(true);
    await page.evaluate(`document.querySelector('[data-testid="button-b"]').click()`);await check();
    await page.evaluate(`document.querySelector('[data-testid="refresh"]').click()`);
    const verdict=await page.evaluate(`(()=>{document.body.exact.deliver(document.body.exact.capabilities[2],{status:200,body:'[]'});return savedPress({stopPropagation(){}})})()`);
    await check(verdict);
    expect(index).toBe(expected.length);
  } finally {cdp.listeners.delete(listener);await page.close();}
}

test('repeated active rows agree with the engine',()=>repeatedSteps());
test('repeated per-row listeners cost fewer bytes than delegation',async()=>{
  const original=await(await fetch(`${site}/repeated`)).text();
  const delegated=s=>{s=s.replace('node.onclick=row.press?node._door:null;', '');const at=s.lastIndexOf('gates();render();');return s.slice(0,at)+"r.addEventListener('click',e=>{for(let n=e.target;n&&n!==r;n=n.parentElement)if(n._press){n._door(e);break}});"+s.slice(at);};
  const {brotliCompressSync,constants}=await import('node:zlib');
  const measure=s=>{const script=[...s.matchAll(/<script>([\s\S]*?)<\/script>/g)].map(m=>m[1]).join('');return [script.length,brotliCompressSync(script,{params:{[constants.BROTLI_PARAM_QUALITY]:11,[constants.BROTLI_PARAM_LGWIN]:22}}).length]};
  await repeatedSteps();await repeatedSteps(delegated);
  const perRow=measure(original),region=measure(delegated(original));
  expect(perRow[0]).toBeLessThan(region[0]);expect(perRow[1]).toBeLessThan(region[1]);
  console.info(`repeated listener scripts raw/Brotli: per row ${perRow.join('/')}, delegated ${region.join('/')}`);
});
test('seeded repeated row identity and retired press fail the same comparison',async()=>{
  for(const [name,mutate] of [
    ['row identity',s=>s.replace('let node=old.get(row.key);','let node=old.get(row.key);if(node){node.remove();node=null;}')],
    ['retired press',s=>s.replace('r.contains(node)?', 'true?')],
    ['row argument',s=>s.replace('})(v[0]);',"})('wrong');")],
  ]) {
    await repeatedSteps();mutate.seed=name;
    await expect(repeatedSteps(mutate),name).rejects.toThrow();
    console.info(`repeated seed refused: ${name}`);
  }
},30000);

const {emittedTests}=await import('./routes-publication.mjs');
emittedTests({test,tab});
