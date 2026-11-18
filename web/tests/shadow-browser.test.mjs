import {beforeAll, afterAll, test, expect} from 'bun:test';
import {readFileSync, mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';
let temp, browser, server, html, reference;
function once(source, anchor, replacement) {
  const count = source.split(anchor).length - 1;
  if (count !== 1) throw Error(`shadow hook needs one anchor: ${anchor}, found ${count}`);
  return source.replace(anchor, replacement);
}
beforeAll(async () => {
  temp = mkdtempSync(resolve(tmpdir(), 'exact-shadow-'));
  const child = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'shadow'], {
    env: {...process.env, CARGO_INCREMENTAL:'0', EXACT_SHADOW_OUTPUT:temp}, stdout:'inherit', stderr:'inherit',
  });
  expect(await child.exited).toBe(0);
  reference = JSON.parse(readFileSync(resolve(temp, 'runner.json'), 'utf8'));
  server = Bun.serve({port:0, fetch:() => new Response(html, {headers:{'content-type':'text/html', 'cache-control':'no-store'}})});
  browser = await cdpBrowser();
}, 120000);
afterAll(async () => { await browser?.close(); server?.stop(true); if (temp) rmSync(temp, {recursive:true, force:true}); });
async function page(name, mode, scheme, check, {seed=s=>s, cold=false, probe=false}={}) {
  html = seed(readFileSync(resolve(temp, `${name}-${mode}.html`), 'utf8'));
  const {targetId, sessionId} = await browser.page();
  const send = (method, params={}) => browser.cdp.send(method, params, sessionId);
  const e = async expression => {
    const r = await send('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
    if (r.exceptionDetails) throw Error(JSON.stringify(r.exceptionDetails));
    return r.result.value;
  };
  try {
    await send('Page.enable');
    await send('Emulation.setEmulatedMedia', {features:[{name:'prefers-color-scheme', value:scheme}]});
    await send('Emulation.setScriptExecutionDisabled', {value:cold});
    await send('Page.addScriptToEvaluateOnNewDocument', {source:`globalThis.shadowErrors=[];addEventListener('error',e=>shadowErrors.push(e.message));${probe ? primitiveProbe : ''}`});
    await send('Page.navigate', {url:server.url.href});
    await fixtureReady({evaluate:e}, name, `document.readyState==='complete'`);
    const result = await check(e, send);
    if (!cold) expect(await e('shadowErrors')).toEqual([]);
    return result;
  } finally { await browser.cdp.send('Target.closeTarget', {targetId}); }
}
async function value(e) {
  const css = await e(`getComputedStyle(document.querySelector('[data-testid=shadow]')).boxShadow`);
  if (css === 'none') return {none:true};
  const color = css.match(/rgba?\(([^)]+)\)/);
  if (!color) throw Error('box-shadow colour is missing: '+css);
  const rgba = color[1].split(/[, /]+/).map(Number); if (rgba.length === 3) rgba.push(1);
  const lengths = css.replace(color[0], '').match(/-?\d+(?:\.\d+)?px/g)?.map(parseFloat);
  if (lengths?.length !== 4) throw Error('box-shadow needs four numeric lengths: '+css);
  return {offset:lengths.slice(0,2), blur:lengths[2], spread:lengths[3], color:rgba, inset:css.includes('inset')};
}
function expected(index, scheme) {
  const {colors, ...v} = reference[index], color=colors[scheme==='dark'?1:0];
  return {...v, color:[...color.slice(0,3), color[3]/255]};
}
function compare(actual, expected) {
  for (const field of ['offset','blur','spread','color','inset']) {
    if (JSON.stringify(actual[field]) !== JSON.stringify(expected[field]))
      throw Error(`box-shadow ${field}: expected ${JSON.stringify(expected[field])}, got ${JSON.stringify(actual[field])}`);
  }
}
const click = e => e(`document.querySelector('[data-testid=shadow]').click()`);
function wrongBlur(source) {
  const pattern = /box-shadow:0px 2px 4px/g;
  if (!(source.match(pattern)?.length > 0)) throw Error('wrong-blur seed found no shadow');
  return source.replace(pattern, 'box-shadow:0px 2px 9px');
}
for (const mode of ['release','development']) for (const scheme of ['light','dark']) {
  test(`${mode} ${scheme}: typed shadow, cold, live and rebuilt`, async () => {
    const cold = await page('live', mode, scheme, value, {cold:true});
    compare(cold, expected(0, scheme));
    const live = await page('live', mode, scheme, async e => {
      const initial = await value(e); compare(initial, expected(0,scheme)); expect(initial).toEqual(cold);
      await click(e); const changed=await value(e); compare(changed,expected(1,scheme)); return changed;
    });
    const rebuilt = await page('rebuilt', mode, scheme, value, {cold:true});
    expect(live).toEqual(rebuilt);
    console.info(`SHADOW_VALUE ${mode} ${scheme}: ${JSON.stringify({cold,live,rebuilt})}`);
  });
  test(`${mode} ${scheme}: an authored subtree scheme wins`, async () => {
    for (const forced of ['light','dark']) await page('forced-'+forced,mode,scheme,async e=>compare(await value(e),expected(0,forced)));
  });
  test(`${mode} ${scheme}: constant shadow has native computed values`, async () => {
    await page('constant', mode, scheme, async e => {
      compare(await value(e), expected(0,scheme));
      if (mode==='release') expect(await e('document.scripts.length')).toBe(0);
    });
  });
  test(`${mode} ${scheme}: a refused turn keeps every accepted shadow field`, async () => {
    await page('refused-turn', mode, scheme, async e => {
      const before=await value(e); compare(before,expected(0,scheme));
      await e(`document.querySelector('[data-testid=refuse]').click()`);
      expect(await value(e)).toEqual(before);
      expect(await e(`document.querySelector('[data-testid=amount]').textContent`)).toBe('1');
      await click(e); compare(await value(e),expected(1,scheme));
    });
  });
  test(`${mode} ${scheme}: wrong blur fails for its own reason`, async () => {
    await expect(page('live', mode, scheme, async e => compare(await value(e), expected(0,scheme)), {seed:wrongBlur})).rejects.toThrow('box-shadow blur: expected 4, got 9');
  });
  if (scheme==='dark') test(`${mode} ${scheme}: missing scheme selection fails the dark value`, async () => {
    await expect(page('constant', mode, scheme, async e=>compare(await value(e),expected(0,scheme)), {seed:s=>once(s,'html{color-scheme:light dark}','')})).rejects.toThrow('box-shadow color');
  });
}

// One changed shadow: T=1, B<=1, one native style write. The existing
// binder visits at most N retained direct siblings and patches at most N+3 rows.
const primitiveProbe = `globalThis.shadowWork={turns:0,bindings:0,patchRows:0,rowVisits:0,writes:0};for(const [proto,name]of [[Element.prototype,'setAttribute'],[Node.prototype,'insertBefore'],[Element.prototype,'remove']]){const original=proto[name];proto[name]=function(...args){if(this.isConnected&&document.body?.contains(this))shadowWork.writes++;return original.apply(this,args)}}`;
function instrument(source, excess=false) {
  source=once(source,'function turn(body){','function turn(body){shadowWork.turns++;');
  source=once(source,'function kept(id,key,inputs,compute){','function kept(id,key,inputs,compute){const original=compute;compute=()=>{if(id.startsWith("binding:"))shadowWork.bindings++;return original()};');
  source=once(source,'let cursor=parent.firstElementChild;for(const row of rows){','let cursor=parent.firstElementChild;for(const row of rows){shadowWork.patchRows++;');
  source=once(source,'rows.flatMap(v=>{','rows.flatMap(v=>{shadowWork.rowVisits++;');
  if(excess) source=once(source,'node.setAttribute(name,value);','(()=>{for(let i=0;i<8;i++)node.setAttribute(name,value)})();');
  return source;
}
function bareInstrument(source) {
  source=once(source,'function turn(body){','function turn(body){shadowWork.turns++;');
  source=once(source,'let cursor=parent.firstElementChild;for(const row of rows){','let cursor=parent.firstElementChild;for(const row of rows){shadowWork.patchRows++;');
  return once(source,'(s0?"box-shadow:','((shadowWork.bindings++,s0)?"box-shadow:');
}
function law(r,size) {return r.turns===1 && r.bindings<=1 && r.writes===1 && r.patchRows<=size+3 && r.rowVisits<=size;}
async function cost(mode,size,excess=false) {
  return page('rows-'+size,mode,'dark',async e=>{
    expect(await e(`document.querySelectorAll('[data-testid=retained]').length`)).toBe(size);
    const results=[];
    for(let change=0;change<2;change++) {
      await e(`Object.keys(shadowWork).forEach(k=>shadowWork[k]=0)`);
      const start=performance.now(); await click(e);
      const result={...await e('({...shadowWork})'),ms:performance.now()-start};
      compare(await value(e),expected(change===0?1:0,'dark'));
      results.push(result);
    }
    return results;
  },{probe:true,seed:s=>instrument(s,excess)});
}
for (const mode of ['release','development']) {
  test(`${mode}: shadow update without binding or scope helpers`,async()=>{
    await page('live',mode,'dark',async e=>{
      await e(`Object.keys(shadowWork).forEach(k=>shadowWork[k]=0)`);
      const start=performance.now();await click(e);
      const counts={...await e('({...shadowWork})'),ms:performance.now()-start};
      compare(await value(e),expected(1,'dark'));expect(law(counts,0)).toBe(true);
      console.info(`SHADOW_WORK ${mode} no-cache ${JSON.stringify(counts)}`);
    },{probe:true,seed:bareInstrument});
  });
  test(`${mode}: one shadow change bounds existing retained work`, async()=>{
    for (const size of [8,64]) {const rows=await cost(mode,size);for(const row of rows)expect(law(row,size),JSON.stringify(row)).toBe(true);console.info(`SHADOW_WORK ${mode} N=${size} ${JSON.stringify(rows)}`);}
  });
  test(`${mode}: excess writes fail the same work law`, async()=>{
    for(const size of [8,64])for(const row of await cost(mode,size,true))expect(law(row,size)).toBe(false);
  });
}
test('bare shadow instrumentation refuses missing and duplicate anchors',()=>{
  for(const mode of ['release','development']) {
    const original=readFileSync(resolve(temp,`live-${mode}.html`),'utf8');bareInstrument(original);
    for(const anchor of ['function turn(body){','let cursor=parent.firstElementChild;for(const row of rows){','(s0?"box-shadow:'])
      for(const replacement of ['',anchor+anchor])expect(()=>bareInstrument(once(original,anchor,replacement))).toThrow('shadow hook needs one anchor');
  }
});
test('shadow instrumentation refuses missing and duplicate anchors',()=>{
  for(const mode of ['release','development']) {
    const original=readFileSync(resolve(temp,`rows-8-${mode}.html`),'utf8');instrument(original);
    for(const anchor of ['function turn(body){','function kept(id,key,inputs,compute){','let cursor=parent.firstElementChild;for(const row of rows){','rows.flatMap(v=>{','node.setAttribute(name,value);'])
      for(const replacement of ['',anchor+anchor])expect(()=>instrument(once(original,anchor,replacement),true)).toThrow('shadow hook needs one anchor');
  }
});
