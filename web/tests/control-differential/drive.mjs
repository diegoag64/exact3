import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fixtureReady } from '../support/browser.mjs';
import { isMark, keys } from './generate.mjs';

function attach(source, anchor, substitute, expected) {
  const pattern = typeof anchor === 'string' ? new RegExp(RegExp.escape(anchor), 'g')
    : new RegExp(anchor.source, 'g');
  const count = [...source.matchAll(pattern)].length;
  if (count !== expected) throw new Error(`Expected ${expected} attachments for ${anchor}, found ${count}`);
  return source.replace(pattern, substitute);
}

export const once = (source, anchor, substitute) => attach(source, anchor, substitute, 1);

const observe = 'n._cancelled=false;n._observed=controlRead(n)}const event=';
export const mutations = {
  'final clamp': [['return Math.min(hi,Math.max(lo,tidy));', 'return tidy;']],
  'cancel mark': [
    ['const start=()=>n._cancelled=false;', 'const start=()=>{};'],
    [observe, 'n._observed=controlRead(n)}const event='],
  ],
  'unread repair': [['function controlFlush(){', 'function controlFlush(){return;']],
  'extra reads': [[observe, 'n._cancelled=false;n._observed=controlRead(n);controlRead(n)}const event=']],
  'hexadecimal step': [[
    /const number=\(s,f\)=>\/[^\n]+\/i\.test\(s\)&&Number\.isFinite\(\+s\)\?\+s:f;/,
    'const number=(s,f)=>s&&Number.isFinite(+s)?+s:f;',
  ]],
  'closed select Escape': [['n._cancelled=change&&!!(n._observed||n._activation);', 'n._cancelled=change;']],
  // With count treated as a copied scalar leaf, ordinary reconciliation
  // no longer sees its writes and the attached copy stays at its initial text.
  'copied list count': [
    [/kept\('n0',k,\[((?:hostStyles,)?s0,)s1,(s2,s3)\]/, "kept('n0',k,[$1$2]"],
    [/kept\('n1',k,\[((?:hostStyles,)?s0,)s1,(s2)\]/, "kept('n1',k,[$1$2]"],
  ],
};

export function site(root) {
  const pages = new Map();
  const failures = new Set();
  const server = Bun.serve({port: 0, fetch(request) {
    const url = new URL(request.url);
    const page = pages.get(url.hostname);
    if (!page) return new Response('Unknown fixture', {status: 404});
    const path = url.pathname === '/' || url.pathname === '/away'
      ? join(url.pathname, 'index.html') : url.pathname;
    try {
      const {fixture, mode, mutation, observed, cold} = page;
      let body = readFileSync(join(root, 'sites', fixture.id, mode, path), 'utf8');
      if (path.endsWith('.html')) {
        const home = url.pathname === '/';
        if (cold) {
          body = body.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g, '');
          if (home && fixture.gate === 'fieldset') {
            body = once(body, '</body>', `<script>(${installFieldset})();</script></body>`);
          }
        } else if (home && fixture.gate === 'fieldset') {
          const anchor = '<script>(()=>{';
          // Contract does not admit fieldset. Adopt the real HTML wrapper at
          // the test boundary, then preserve its tag on subsequent patches.
          body = once(body, anchor, `<script>(${installFieldset})();</script>${anchor}`);
          if (fixture.kind !== 'text' || fixture.placement !== 'plain') {
            body = once(body, /tag:'div',key:'n\d+'\+k,attrs:\{'data-testid':"gate",/, match =>
              match.replace("tag:'div'", "tag:'fieldset'").replace("attrs:{", "attrs:{disabled:'',"));
          }
        }
        if (home && mutation) {
          for (const [anchor, replacement] of mutations[mutation]) body = once(body, anchor, replacement);
        }
        if (observed) {
          const flatText = mode === 'release' && fixture.kind === 'text' && fixture.placement === 'plain';
          if (flatText) {
            body = attach(body, /n\d+\.onclick=e=>\{e\.stopPropagation\(\);/, match =>
              match + 'diff.turns++;', 3);
          } else {
            body = once(body, 'function turn(body){', 'function turn(body){diff.turns++;');
          }
          if (home && fixture.reader !== 'none') {
            if (fixture.kind === 'text') {
              body = once(body, 'e.target.value', flatText
                ? '(diff.turns++,diff.reads++,e.target.value)' : '(diff.reads++,e.target.value)');
            } else {
              body = once(body, 'function controlRead(n){', 'function controlRead(n){if(n.dataset.testid==="target")diff.reads++;');
            }
          }
        }
      }
      const type = path.endsWith('html') ? 'text/html' : 'application/json';
      return new Response(body, {headers:{'content-type':type, 'cache-control':'public, max-age=3600'}});
    } catch (error) {
      const message = `${url.hostname}${path}: ${error.message}`;
      failures.add(message);
      return new Response(`<body data-diff-load-error>${message.replaceAll('&','&amp;').replaceAll('<','&lt;')}</body>`,
        {status:500, headers:{'content-type':'text/html'}});
    }
  }});
  return {
    close: () => server.stop(true), failures,
    url(fixture, mode, mutation, observed, cold = false, route = '/') {
      const host = `${fixture.id}.${mode}.${pages.size}.localhost`;
      pages.set(host, {fixture, mode, mutation, observed, cold});
      return `http://${host}:${server.port}${route}`;
    },
  };
}

function installFieldset() {
  const current = document.querySelector('[data-testid=gate]');
  const wrapper = document.createElement('fieldset');
  for (const attr of current.attributes) wrapper.setAttribute(attr.name, attr.value);
  wrapper.disabled = true;
  wrapper.append(...current.childNodes);
  current.replaceWith(wrapper);
}

function capture() {
  globalThis.diff = {events: [], errors: [], signals: [], turns: 0, reads: 0};
  for (const kind of ['pointerdown', 'pointermove', 'pointerup', 'pointercancel',
    'keydown', 'focus', 'blur', 'input', 'change']) {
    addEventListener(kind, e => {
      if (e.target.dataset?.testid === 'target' && e.isTrusted) diff.signals.push(kind);
    }, true);
  }
  addEventListener('error', e => diff.errors.push(e.message));
  addEventListener('unhandledrejection', e => diff.errors.push(String(e.reason)));
  for (const kind of ['input', 'change', 'keydown', 'pointercancel', 'blur', 'click']) {
    addEventListener(kind, e => {
      const n = e.target;
      if (kind === 'click') {
        const id = n.closest?.('[data-testid]')?.dataset.testid;
        if (['write', 'bump', 'refuse', 'toggle', 'away'].includes(id)) diff.events.push({kind:id});
      } else if (n.dataset?.testid === 'target') {
        if (kind === 'input' || kind === 'change') {
          diff.events.push({kind, value:n.value, checked:n.type === 'checkbox' ? n.checked : null});
        } else if (kind === 'blur') diff.events.push({kind});
        else if (kind === 'pointercancel' || (n.localName === 'select' && e.key === 'Escape')) {
          diff.events.push({kind:'abort'});
        }
      }
    }, true);
  }
}

function snapshot(kind, siblings) {
  const get = id => {
    const n = document.querySelector(`[data-testid="${id}"]`);
    return n?.getClientRects().length ? n : null;
  };
  const text = id => get(id)?.textContent ?? null;
  const n = get('target');
  const accepted = text('accepted');
  return {
    'accepted': kind === 'range' ? Number(accepted) :
      ['checkbox','switch'].includes(kind) ? accepted === 'true' : accepted,
    'accepted text': accepted,
    'bound text': text('bound'),
    'count text': text('count'),
    'seen text': text('seen'),
    'constant siblings': Array.from({length:siblings}, (_, i) => get(`constant-${i}`)?.checked)
      .filter(value => value !== undefined),
    'checked': n?.type === 'checkbox' ? n.checked : null,
    'value': n && (kind === 'range' ? Number(n.value) : n.value),
    'route': location.pathname,
    'turns': diff.turns,
    'reads': diff.reads,
  };
}

const target = "document.querySelector('[data-testid=target]')";
const virtualKeys = {Space:32, Enter:13, ArrowLeft:37, ArrowRight:39, ArrowUp:38, ArrowDown:40,
  Home:36, End:35, Escape:27, g:71};

export async function driver(browser) {
  const {targetId, sessionId} = await browser.page();
  const send = (method, args = {}) => browser.cdp.send(method, args, sessionId);
  const evaluate = async expression => {
    const reply = await send('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
    if (reply.exceptionDetails) {
      throw Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
    }
    return reply.result.value;
  };
  await send('Page.enable');
  await send('Page.addScriptToEvaluateOnNewDocument', {source:`(${capture})();`});
  const ready = (url, previous) => fixtureReady({evaluate}, url, `(()=>{
    if(performance.timeOrigin===${JSON.stringify(previous)})return false;
    const error=document.querySelector('[data-diff-load-error]');if(error)throw Error(error.textContent);
    return document.readyState==='complete'&&!!document.querySelector('[data-testid=accepted]');
  })()`);
  const focus = () => evaluate(`${target}?.focus();void 0`);
  let held = false;
  async function pointer(op) {
    const point = await evaluate(`(()=>{const n=${target};if(!n?.getClientRects().length)return null;const b=n.getBoundingClientRect();
      return {x:b.x+b.width*${op === 'down' ? 0.27 : 0.74},y:b.y+b.height/2}})()`);
    if (op === 'down' && !held && point) {
      held = true;
      await send('Input.dispatchTouchEvent', {type:'touchStart',touchPoints:[point]});
    } else if (op === 'move' && held && point) {
      await send('Input.dispatchTouchEvent', {type:'touchMove',touchPoints:[point]});
    } else if ((op === 'up' || op === 'cancel') && held) {
      held = false;
      await send('Input.dispatchTouchEvent', {type:op === 'up' ? 'touchEnd' : 'touchCancel',touchPoints:[]});
    } else if (op === 'cancel') {
      await evaluate(`${target}?.dispatchEvent(new PointerEvent('pointercancel',{bubbles:true}));void 0`);
    }
  }
  async function key(op) {
    const params = {key:op === 'Space' ? ' ' : op, code:op === 'g' ? 'KeyG' : op,
      windowsVirtualKeyCode:virtualKeys[op]};
    await send('Input.dispatchKeyEvent', {type:'keyDown', ...params, ...(op === 'g' ? {text:'g'} : {})});
    await send('Input.dispatchKeyEvent', {type:'keyUp', ...params});
  }
  async function offer(op, f) {
    const value = f.kind === 'select' ? 'c' : f.kind === 'range' ? f.edge[5] : 'Offered';
    // A change without a reader can finish an edit. It cannot supply a second,
    // independent property assignment without an input notification.
    const edit = op === 'input' || f.reader === 'both' || f.reader === 'change';
    await evaluate(`(()=>{const n=${target};if(!n)return;if(${edit}&&!n.matches(':disabled')&&!n.closest('[inert]')){
      ${isMark(f.kind) ? 'n.checked=!n.checked' : `n.value=${JSON.stringify(value)}`};
    }n.dispatchEvent(new Event(${JSON.stringify(op)},{bubbles:true}))})()`);
  }
  async function perform(op, f) {
    if (keys.has(op)) return key(op);
    if (['down','move','up','cancel'].includes(op)) return pointer(op);
    if (op === 'input' || op === 'change') return offer(op, f);
    if (op === 'focus') return focus();
    if (op === 'blur') return evaluate(`${target}?.blur();void 0`);
    if (op === 'back') return evaluate("if(location.pathname==='/away')history.back();void 0");
    return evaluate(`document.querySelector('[data-testid=${op}]')?.click();void 0`);
  }
  return {
    close: () => browser.cdp.send('Target.closeTarget', {targetId}),
    projectRanges: rows => evaluate(`(${JSON.stringify(rows)}).map(([min,max,step,value])=>{
      const input=document.createElement('input');
      input.type='range';input.min=min;input.max=max;input.step=step;input.value=value;
      return input.valueAsNumber;
    })`),
    async trace(f, mode, url, seed, steps, observed) {
      const trace = {fixture:f.id, mode, seed, steps, events:[], actual:[], errors:[], signals:[], elapsed:[]};
      const read = `(${snapshot})(${JSON.stringify(f.kind)},${f.siblings})`;
      let counts = {turns:0, reads:0};
      async function save(initial = false, settle = false, navigation = false) {
        const probe = await evaluate(`(()=>{
          const snapshot=()=>{
          ${initial ? 'diff.turns=diff.reads=0;' : ''}
          const frame=${read};
          diff.turns=diff.reads=0;
          return {frame,events:diff.events.splice(0),errors:diff.errors.splice(0),signals:diff.signals.splice(0)};
          };
          return ${settle ? 'new Promise(done=>setTimeout(()=>done(snapshot()),0))' : 'snapshot()'};
        })()`);
        const current = probe.frame;
        for (const name of ['turns', 'reads']) {
          if (!navigation || name !== 'turns') counts[name] += current[name];
          if (observed) current[name] = counts[name];
          else delete current[name];
        }
        trace.actual.push(current);
        trace.errors.push(...probe.errors);
        trace.signals.push(...probe.signals);
        return probe.events;
      }
      try {
        if (held) await pointer('cancel');
        const previous = await evaluate('performance.timeOrigin');
        const request = await send('Page.navigate', {url});
        if (request.errorText) throw Error(request.errorText);
        await ready(url, previous);
        await focus();
        await save(true);
        for (const op of steps) {
          const started = performance.now();
          const before = trace.actual.at(-1).route;
          const departing = op === 'away' && before === '/' || op === 'back' && before === '/away';
          await perform(op, f);
          if (departing) {
            const next = op === 'back' ? '/' : '/away';
            await fixtureReady({evaluate}, `${f.id} ${op}`,
              `location.pathname===${JSON.stringify(next)}&&document.readyState==='complete'&&!!document.querySelector('[data-testid=accepted]')`);
          }
          // Let cancellation's queued repaint and native updates settle before sampling.
          trace.events.push({op, events:await save(false, !departing, op === 'away' || op === 'back')});
          trace.elapsed.push(Number((performance.now() - started).toFixed(2)));
        }
      } catch (error) {
        trace.errors.push(error.message);
      }
      return trace;
    },
  };
}
