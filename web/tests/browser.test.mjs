import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';

const root = resolve(import.meta.dir, '../..');
let server, chrome, cdp, site, profile;

async function lineMatch(stream, pattern) {
  const reader = stream.getReader();
  let text = '', timer;
  const reading = (async () => {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) throw new Error(`Process stopped before readiness: ${text}`);
      text += new TextDecoder().decode(value);
      const found = pattern.exec(text);
      if (found) {
        // Continue draining owned output so a child never waits for a full pipe.
        (async () => { while (!(await reader.read()).done) {} })().catch(() => {});
        return found[1];
      }
    }
  })();
  try { return await Promise.race([reading, new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(`Readiness deadline: ${text}`)), 20000);
  })]); } finally { clearTimeout(timer); }
}

class DevTools {
  constructor(socket) {
    this.socket = socket;
    this.serial = 0;
    this.pending = new Map();
    this.listeners = new Set();
    socket.onmessage = ({ data }) => {
      const message = JSON.parse(data);
      if (message.id) {
        const pending = this.pending.get(message.id);
        if (!pending) return;
        this.pending.delete(message.id);
        clearTimeout(pending.timer);
        message.error ? pending.reject(new Error(JSON.stringify(message.error))) : pending.resolve(message.result);
      } else for (const listener of this.listeners) listener(message);
    };
    socket.onclose = () => {
      for (const pending of this.pending.values()) {
        clearTimeout(pending.timer);
        pending.reject(new Error('The owned Chrome connection closed'));
      }
      this.pending.clear();
    };
  }
  call(method, params = {}, sessionId) {
    const id = ++this.serial;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { this.pending.delete(id); reject(new Error(`${method} deadline`)); }, 10000);
      this.pending.set(id, { resolve, reject, timer });
      this.socket.send(JSON.stringify({ id, method, params, sessionId }));
    });
  }
  event(method, sessionId) {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { this.listeners.delete(listener); reject(new Error(`${method} deadline`)); }, 10000);
      const listener = message => {
        if (message.method !== method || message.sessionId !== sessionId) return;
        clearTimeout(timer); this.listeners.delete(listener); resolve(message.params);
      };
      this.listeners.add(listener);
    });
  }
}

beforeAll(async () => {
  // The shared launcher is preferred whenever its moving helper imports resolve.
  let launcher;
  try { launcher = await import('../../tools/browser/launch.mjs'); }
  catch (error) { console.info(`Direct DevTools fallback: ${error.message}`); }
  const executable = process.env.CHROME ?? launcher?.chromium().executable
    ?? (process.platform === 'darwin' ? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome' : Bun.which('google-chrome'));
  if (!executable) throw new Error('Install Chrome or set CHROME to its executable');
  server = Bun.spawn(process.env.EXACT_WEB_TEST_BINARY ? [process.env.EXACT_WEB_TEST_BINARY, 'std_site', '--ignored', '--nocapture'] : ['cargo', 'test', '-p', 'exact-static-web', '--test', 'browser_fixture', 'std_site', '--', '--ignored', '--nocapture'],
    { cwd: root, stdout: 'pipe', stderr: 'inherit' });
  site = await lineMatch(server.stdout, /SITE_URL=(http:\/\/[^\s]+)/);
  profile = mkdtempSync(resolve(tmpdir(), 'exact-static-browser-'));
  chrome = Bun.spawn([executable, '--headless=new', '--remote-debugging-port=0', `--user-data-dir=${profile}`,
    '--no-first-run', '--no-default-browser-check', '--disable-background-networking', '--disable-extensions', 'about:blank'],
    { stdout: 'ignore', stderr: 'pipe' });
  const endpoint = await lineMatch(chrome.stderr, /DevTools listening on (ws:\/\/[^\s]+)/);
  const socket = new WebSocket(endpoint);
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  cdp = new DevTools(socket);
}, 30000);

afterAll(async () => {
  try {
    if (cdp) await cdp.call('Browser.close').catch(() => {});
    if (chrome) {
      const deadline = setTimeout(() => chrome.kill(), 5000);
      try { await chrome.exited; } finally { clearTimeout(deadline); }
    }
  } finally {
    if (profile) rmSync(profile, { recursive: true, force: true });
    if (site) await fetch(`${site}/__stop`).catch(() => {});
    if (server) {
      const deadline = setTimeout(() => server.kill(), 5000);
      try { expect(await server.exited).toBe(0); } finally { clearTimeout(deadline); }
    }
  }
});

async function tab(width = 1200, height = 800) {
  const { targetId } = await cdp.call('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await cdp.call('Target.attachToTarget', { targetId, flatten: true });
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
        const deadline = Date.now()+2000;
        while(await page.evaluate(expression)!==texts.join('') && Date.now()<deadline) await new Promise(resolve=>setTimeout(resolve,10));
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
  ['seeded_counter_emitter_prints_every_action', html=>html.replace('</script>', 'function unused(){focus("unused")}</script>'), false, '/variant/counter', variantSteps, 'unreachable action'],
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


test.skipIf(!process.env.EXACT_WEB_COPY)('counter comparison reading: unchanged copied build and fresh output', async () => {
  const { writeFileSync } = await import('node:fs');
  const { brotliCompressSync, constants } = await import('node:zlib');
  const copy = resolve(process.env.EXACT_WEB_COPY);
  const server = Bun.serve({port:0, hostname:'127.0.0.1', fetch(request) {
    const path = new URL(request.url).pathname;
    if(path==='/slice.json') return fetch(`${site}/slice.json`);
    const name = path === '/counter' ? 'counter/index.html' : path.slice(1);
    const file = Bun.file(resolve(copy, name));
    return new Response(file, {headers:{'Content-Type': name.endsWith('.js') ? 'text/javascript' : name.endsWith('.css') ? 'text/css' : 'text/html'}});
  }});
  const readings = {};
  try {
    for (const [name, origin] of [['fresh',site], ['copy',server.url.origin]]) {
      const samples = [];
      let closure;
      for (let i=0;i<5;i++) {
        const page = await tab();
        const urls = new Set(), errors = [];
        const listener = message => {
          if(message.sessionId !== page.sessionId) return;
          if(message.method==='Network.responseReceived' && message.params.response.url.startsWith(origin)) urls.add(message.params.response.url);
          if(message.method==='Runtime.exceptionThrown') errors.push(message.params);
        };
        try {
          cdp.listeners.add(listener);
          await page.call('Network.enable');
          await page.call('Network.setCacheDisabled',{cacheDisabled:true});
          await cdp.call('Tracing.start',{categories:'v8,devtools.timeline,disabled-by-default-v8.compile,disabled-by-default-v8.runtime_stats',transferMode:'ReturnAsStream'});
          await counterSteps(page, '', origin);
          const complete = cdp.event('Tracing.tracingComplete');
          await cdp.call('Tracing.end');
          const {stream} = await complete;
          let trace = '';
          for (;;) { const part=await cdp.call('IO.read',{handle:stream}); trace+=part.data; if(part.eof) break; }
          await cdp.call('IO.close',{handle:stream});
          const events=JSON.parse(trace).traceEvents;
          writeFileSync(resolve(root,`target/webrt-${name}-trace-${i}.json`),trace);
          samples.push(events);
          expect(errors).toEqual([]);
          closure = await Promise.all([...urls].map(async url=>{
            const body=Buffer.from(await (await fetch(url)).arrayBuffer());
            return {file:new URL(url).pathname,raw:body.length,brotli:brotliCompressSync(body,{params:{[constants.BROTLI_PARAM_QUALITY]:11,[constants.BROTLI_PARAM_LGWIN]:22}}).length};
          }));
        } finally { cdp.listeners.delete(listener); await page.close(); }
      }
      readings[name] = {closure, samples:samples.map(events=>events.filter(e=>e.ph==='X' && /parse|compile|evaluate|FunctionCall/i.test(e.name)))};
    }
    readings.browser=await cdp.call('Browser.getVersion');
    for(const name of ['fresh','copy']) {
      const metrics=readings[name].samples.map(events=>{
        const scopes=events.filter(e=>['EvaluateScript','v8.compileModule','v8.evaluateModule','FunctionCall','v8.parseOnBackground'].includes(e.name));
        const parse=events.filter(e=>['V8.ParseProgram','V8.ParseFunction','V8.PreParse','v8.parseOnBackgroundParsing'].includes(e.name) && scopes.some(s=>s.tid===e.tid && s.ts<=e.ts && s.ts+s.dur>=e.ts+e.dur));
        let parseUs=0;
        for(const tid of new Set(parse.map(e=>e.tid))) {
          let end=0;
          for(const e of parse.filter(e=>e.tid===tid).sort((a,b)=>a.ts-b.ts)) { parseUs+=Math.max(0,e.ts+e.dur-Math.max(end,e.ts)); end=Math.max(end,e.ts+e.dur); }
        }
        return {parse_ms:parseUs/1000,evaluation_ms:events.filter(e=>['EvaluateScript','v8.evaluateModule'].includes(e.name)).reduce((sum,e)=>sum+e.dur,0)/1000};
      });
      readings[name].metrics=metrics;
      readings[name].median=Object.fromEntries(['parse_ms','evaluation_ms'].map(key=>[key,metrics.map(m=>m[key]).sort((a,b)=>a-b)[2]]));
      console.info(`${name}: ${JSON.stringify({closure:readings[name].closure,median:readings[name].median})}`);
    }
    const out=resolve(root,'target/webrt-comparison.json');
    writeFileSync(out,JSON.stringify(readings,null,2));
    console.info(`comparison recorded in target/webrt-comparison.json`);
  } finally { server.stop(true); }
},30000);

async function productsSteps(page) {
  const slice = await (await fetch(`${site}/products-slice.json`)).json();
  let url;
  for (const step of slice.step) {
    if (step.open) await page.navigate(`${site}${step.open}`);
    for (const event of step.events ?? []) {
      if (event.back) await page.evaluate('history.back()');
      else {
        const box = await page.evaluate(`(()=>{const e=document.querySelector('[data-testid="${event.press}"]');if(e.tagName!=='A')throw Error('filter must be an anchor');const b=e.getBoundingClientRect();return {x:b.x+b.width/2,y:b.y+b.height/2}})()`);
        await page.call('Input.dispatchMouseEvent', {type:'mousePressed',button:'left',clickCount:1,...box});
        await page.call('Input.dispatchMouseEvent', {type:'mouseReleased',button:'left',clickCount:1,...box});
      }
    }
    url = step.url ?? url;
    const deadline = Date.now()+2000;
    let actual;
    do {
      try { actual = await page.evaluate('location.pathname+location.search'); } catch {}
      if (actual === url) break;
      await new Promise(resolve=>setTimeout(resolve,10));
    } while (Date.now()<deadline);
    expect(actual, `${step.name}: engine URL`).toBe(url);
    expect(await page.evaluate('document.scripts.length'), 'zero script closure').toBe(0);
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
