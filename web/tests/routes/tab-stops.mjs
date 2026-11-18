import assert from 'node:assert/strict';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {siteFor} from '../routes-browser.mjs';
import {publication} from '../routes-publication.mjs';

const node = id => `document.querySelector('[data-testid="${id}"]')`;
const active = p => p.evaluate('document.activeElement.dataset.testid');
const focus = (p, id) => p.evaluate(`${node(id)}.focus()`);
const settle = p => p.evaluate('new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))');
const click = (p, id) => p.evaluate(`${node(id)}.focus({preventScroll:true});${node(id)}.click()`);
const index = (p, id) => p.evaluate(`${node(id)}.getAttribute('tabindex')`);
const selected = p => p.evaluate("document.querySelector('[role=tab][aria-selected=true]')?.dataset.testid");
const codes = {Tab:9, Enter:13, ArrowLeft:37, ArrowUp:38, ArrowRight:39, ArrowDown:40, Home:36, End:35, KeyA:65};

async function key(p, name, expected, modifiers = 0) {
  for (const type of ['keyDown', 'keyUp']) {
    await p.call('Input.dispatchKeyEvent', {
      type, key:name === 'KeyA' ? 'a' : name, code:name, modifiers, windowsVirtualKeyCode:codes[name]
    });
  }
  if (expected !== undefined) {
    assert.equal(await active(p), expected, `focus after ${name} (${modifiers})`);
  }
}

async function walk(p, ...ids) {
  await focus(p, ids[0]);
  assert.equal(await active(p), ids[0], 'start of Tab walk');
  for (const id of ids.slice(1)) await key(p, 'Tab', id);
  for (const id of ids.slice(0,-1).reverse()) await key(p, 'Tab', id, 8);
}

async function canceled(p, name, id, modifiers = 0) {
  await p.evaluate(`self.keyCanceled=new Promise(done=>addEventListener('keydown',
    e=>setTimeout(()=>done(e.defaultPrevented),0),{once:true,capture:true}));void 0`);
  await key(p, name, id, modifiers);
  return p.evaluate('keyCanceled');
}

const first = {
  async 'cold link with scripting disabled'(p, origin) {
    await p.call('Emulation.setScriptExecutionDisabled', {value:true});
    await p.navigate(origin+'/');
    await p.call('Emulation.setScriptExecutionDisabled', {value:false});
    await walk(p, 'before','one','two','after');
    await focus(p, 'two');
    await key(p,'Enter');
    await p.evaluate(`new Promise((done,fail)=>{
      const deadline=performance.now()+2000;
      function check(){if(location.pathname==='/two')done(true);
        else if(performance.now()>deadline)fail(Error('Enter did not open the link'));
        else requestAnimationFrame(check)}
      check();
    })`);
  },

  async 'authored ancestor receives arrow and leaves next tab reachable'(p) {
    await p.evaluate(`${node('tabs')}.addEventListener('keydown',e=>{
      if(e.key==='ArrowRight'){self.authoredKey=e.key;e.stopPropagation()}
    },true)`);
    await focus(p, 'one');
    await key(p, 'ArrowRight', 'one');
    assert.equal(await p.evaluate('authoredKey'), 'ArrowRight');
    await walk(p, 'before','one','two','inner-0');
  },

  async 'closed dialog opens and a hidden selected tab leaves its peer reachable'(p) {
    await p.evaluate(`${node('dialog')}.showModal()`);
    await walk(p, 'close','late-one','late-two');
    await p.evaluate(`${node('dialog')}.close()`);
    await walk(p, 'after','covered-two','inert-two');
  },

  async 'native field selection and select movement'(p) {
    await p.evaluate(`(()=>{
      const field=Object.assign(document.createElement('input'),{value:'abc'});
      field.dataset.testid='field';${node('one')}.append(field);
      field.focus();field.setSelectionRange(0,0);
    })()`);
    assert.equal(await canceled(p,'ArrowRight','field',8),false);
    assert.equal(await p.evaluate(`${node('field')}.selectionEnd`),1);
    assert.equal(await canceled(p,'ArrowRight','field'),false);
    assert.equal(await p.evaluate(`${node('field')}.selectionStart`),1);
    await p.evaluate(`(()=>{
      const field=document.createElement('select');field.dataset.testid='select';
      field.add(new Option('One'));field.add(new Option('Two'));
      ${node('one')}.append(field);${node('tabs')}.ariaOrientation='vertical';field.focus();
    })()`);
    assert.equal(await canceled(p,'ArrowDown','select'),false);
    assert.equal(await p.evaluate(`${node('select')}.selectedIndex`),1);
    await walk(p, 'one','field','select','two');
  },

  async 'moved wrapper and newly authored negative index'(p) {
    await p.evaluate(`(()=>{
      ${node('after')}.before(${node('wrapper')});
      const foreign=document.createElement('button');
      foreign.dataset.testid='foreign';foreign.role='tab';foreign.tabIndex=-1;foreign.ariaSelected='true';
      ${node('tabs')}.prepend(foreign);
    })()`);
    assert.equal(await index(p,'foreign'),'-1');
    assert.equal(await index(p,'two'),null);
    await walk(p, 'inner-7','two','after');
  },

  async 'canceled Tab exposes the native indices inside the event'(p) {
    await p.evaluate(`document.addEventListener('keydown',e=>{
      if(e.key==='Tab'){
        self.entryIndices=[${node('one')}.getAttribute('tabindex'),${node('two')}.getAttribute('tabindex')];
        e.preventDefault();
      }
    },{once:true})`);
    await focus(p,'two');
    await key(p,'Tab','two');
    assert.deepEqual(await p.evaluate('entryIndices'),[null,null]);
    await walk(p, 'before','one','two','inner-0');
  },

  async 'one candidate preserves native overflow scrolling'(p) {
    await overflow(p, false);
    await focus(p,'one');
    for (const name of ['Home','End']) assert.equal(await canceled(p,name,'one'),false);
    assert.equal(await canceled(p,'ArrowRight','one'),false);
    await scrolled(p);
    await walk(p,'before','one','after');
  },

  async 'nested tab order stays independent of arrow lookup'(p) {
    const count = await p.evaluate(`${node('inner')}.children.length`);
    assert.ok(count===8 || count===64, 'nested member count');
    await walk(p, 'one','two', ...Array.from({length:count},(_,i)=>`inner-${i}`), 'after');
    await awaitedArrow(p, 'one', 'ArrowRight', 'two');
  }
};

const second = {
  async 'selection removed, hidden, disabled or made inert and a new tab added'(p) {
    await p.evaluate(`${node('one')}.style.display='none'`);
    await walk(p, 'before','two','inner-0');
    await p.evaluate(`${node('one')}.style.removeProperty('display')`);
    for (const property of ['disabled','inert']) {
      await p.evaluate(`${node('one')}.${property}=true`);
      await walk(p, 'before','two','inner-0');
      await p.evaluate(`${node('one')}.${property}=false`);
    }
    await p.evaluate(`(()=>{
      ${node('one')}.remove();
      const added=document.createElement('button');added.role='tab';added.dataset.testid='added';
      ${node('wrapper')}.prepend(added);
    })()`);
    await walk(p, 'before','added','two','inner-0');
  },

  async 'inert tab and effectively disabled fieldset leave the peer reachable'(p) {
    await walk(p,'covered-two','inert-two');
    await p.evaluate(`(()=>{
      const fieldset=document.createElement('fieldset');fieldset.disabled=true;
      const first=${node('one')};first.replaceWith(fieldset);fieldset.append(first)
    })()`);
    await walk(p, 'before','two','inner-0');
  },

  async 'reparented link, changed role, and later author index'(p) {
    await p.evaluate(`${node('one')}.after(${node('two')});${node('two')}.role='link'`);
    await walk(p, 'before','one','two','inner-0');
    await p.evaluate(`${node('after')}.after(${node('two')});${node('two')}.role='tab';${node('two')}.tabIndex=-3`);
    await walk(p, 'inner-7','after','covered-two');
    assert.equal(await index(p,'two'),'-3');
    await p.evaluate(`${node('two')}.removeAttribute('tabindex')`);
    await walk(p, 'inner-7','after','two','covered-two');
  },

  async 'window or target consumes arrow but Tab still reaches both tabs'(p) {
    for (const handler of ["addEventListener('keydown',e=>e.stopImmediatePropagation(),{capture:true,once:true})",
      `${node('one')}.addEventListener('keydown',e=>e.preventDefault(),{once:true})`]) {
      await p.evaluate(handler);
      await focus(p,'one');
      await key(p,'ArrowRight','one');
      await walk(p, 'before','one','two','inner-0');
    }
  },

  async 'ARIA disabled link stays in Tab order and retains native activation'(p) {
    await p.evaluate(`${node('two')}.ariaDisabled='true'`);
    await walk(p, 'before','one','two','inner-0');
    await focus(p,'one');
    assert.equal(await canceled(p,'ArrowRight','one'),false);
    await p.evaluate(`${node('two')}.addEventListener('click',e=>{self.linkReached=true;e.preventDefault()})`);
    await focus(p,'two');
    await key(p,'Enter','two');
    assert.equal(await p.evaluate('linkReached'),true);
  },

  async 'overflow with a second tab keeps both native Tab stops'(p) {
    await overflow(p, true);
    await focus(p,'one');
    assert.equal(await canceled(p,'ArrowRight','one'),false);
    await scrolled(p);
    await walk(p, 'before','one','two','after');
  },

  async 'generic wrapper does not gain a stop before its link'(p) {
    await p.evaluate(`${node('two')}.removeAttribute('role');${node('wrapper')}.role='tab'`);
    await walk(p, 'before','one','two','inner-0');
    await focus(p,'one');
    assert.equal(await canceled(p,'ArrowRight','one'),false);
    assert.equal(await index(p,'wrapper'),null);
  },

  async 'typing and Tab from a deeply wrapped tab preserve native order'(p) {
    await p.evaluate(`(()=>{
      let parent=${node('wrapper')};
      const link=parent.firstElementChild;
      for(let depth=0;depth<64;depth++)parent=parent.appendChild(document.createElement('div'));
      parent.append(link);
    })()`);
    await focus(p,'one');
    assert.equal(await canceled(p,'KeyA','one'),false);
    await walk(p, 'before','one','two','inner-0');
  }
};

async function overflow(p, two) {
  await p.evaluate(`Object.assign(${node('tabs')}.style,{width:'120px',overflow:'auto',display:'block'});
    Object.assign(${node('one')}.style,{width:'900px'});
    ${node('inner')}.hidden=true;${node('inner')}.style.display='none';
    ${node('wrapper')}.style.display=${two ? "''" : "'none'"};`);
}
async function scrolled(p) {
  assert.ok(await p.evaluate(`new Promise(done=>setTimeout(()=>done(${node('tabs')}.scrollLeft>0),240))`),
    'the overflowing list scrolled');
}

async function awaitedArrow(p, from, name, to) {
  await focus(p,from);
  const selection = await selected(p);
  await assert.rejects(()=>canceled(p,name,to),
    {code:'ERR_ASSERTION',actual:from,expected:to});
  assert.equal(await p.evaluate('keyCanceled'),false);
  assert.equal(await selected(p),selection,'arrow preserves selection');
}

async function directions(p) {
  await awaitedArrow(p,'one','ArrowRight','two');
  await awaitedArrow(p,'one','ArrowLeft','two');
  await p.evaluate(`${node('tabs')}.style.direction='rtl';${node('tabs')}.append(${node('inner')});`);
  // A third outer member distinguishes previous from next.
  await p.evaluate(`(()=>{
    const third=document.createElement('button');third.role='tab';third.dataset.testid='third';
    ${node('tabs')}.append(third);
  })()`);
  await awaitedArrow(p,'one','ArrowRight','third');
  await awaitedArrow(p,'one','ArrowLeft','two');
  await p.evaluate(`${node('tabs')}.ariaOrientation='vertical'`);
  await awaitedArrow(p,'one','ArrowDown','two');
  await awaitedArrow(p,'one','ArrowUp','third');
  await focus(p,'one');
  for (const modifiers of [1,2,4,8]) assert.equal(await canceled(p,'ArrowDown','one',modifiers),false);
  assert.equal(await canceled(p,'ArrowRight','one'),false);
}

async function history(p) {
  const home='role-tab-home', search='role-tab-search';
  async function state(id) {
    assert.equal(await selected(p),id,JSON.stringify(await p.evaluate(
      '({url:location.pathname,entries:navigation.entries().map(e=>e.url)})')));
    assert.equal(await index(p,home),null);
    assert.equal(await index(p,search),null);
    await walk(p,home,search,'load');
  }
  await state(home);
  await click(p,'refuse');
  await settle(p);
  await state(home);
  await click(p,search);
  await settle(p);
  await state(search);
  for (const [verb,id] of [['back',home],['forward',search]]) {
    await p.evaluate(`history.${verb}()`);
    await settle(p);
    await state(id);
  }
  await p.reload();
  await settle(p);
  await state(search);
}

export function tabStopTests({test,tab,afterAll}) {
  let output, built;
  afterAll(()=>{if(output)rmSync(output,{recursive:true,force:true});});
  async function fixtures() {
    output=mkdtempSync(join(tmpdir(),'exact-tab-stops-'));
    const child=Bun.spawn(['cargo','test','-q','-p','exact-web-routes-check','--release','tab_stop_publications','--','--ignored','--nocapture'],
      {env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_TAB_STOPS:output},stdout:'inherit',stderr:'inherit'});
    assert.equal(await child.exited,0,'tab list fixture publication');
  }
  async function serve(kind,mode,run,navigate=true) {
    await (built??=fixtures());
    const site=join(output,kind,mode);
    const handler=kind.startsWith('routed')?publication(site).handler:(_,res)=>{
      res.setHeader('Content-Type','text/html');
      res.end(readFileSync(join(site,'index.html')));
    };
    await siteFor(handler,async origin=>{
      const p=await tab();
      try {
        if (navigate) {await p.navigate(origin+'/');await settle(p);}
        if (kind.startsWith('local-static')) await p.evaluate(`(()=>{
          const button=${node('two')};
          const link=document.createElement('a');
          link.href='/';link.role='tab';link.dataset.testid='two';link.textContent=button.textContent;
          button.replaceWith(link);
        })()`);
        await run(p,origin);
        assert.deepEqual(p.errors(),[]);
      } finally {await p.close();}
    });
  }
  for (const mode of ['release','dev']) {
    for (const [name, run] of Object.entries(first)) {
      const cold = run===first['cold link with scripting disabled'];
      test(`tab lists first reading ${name}/${mode}`,
        ()=>serve(cold?'routed':'local-static',mode,run,!cold),300000);
    }
    for (const [name, run] of Object.entries(second)) {
      test(`tab lists second reading ${name}/${mode}`,()=>serve('local-static',mode,run),300000);
    }
    test(`tab lists awaits one Tab stop/${mode}`,()=>serve('local-static',mode,async p=>{
      await focus(p,'one');
      await assert.rejects(()=>key(p,'Tab','inner-0'),
        {code:'ERR_ASSERTION',actual:'two',expected:'inner-0'});
      await key(p,'Tab','inner-0');
    }),300000);
    test(`tab lists awaits arrow focus and preserves modified keys/${mode}`,()=>serve('local-static',mode,directions),300000);
    test(`tab lists nested members 64/${mode}`,()=>serve('local-static-large',mode,first['nested tab order stays independent of arrow lookup']),300000);
    test(`tab lists history and reload/${mode}`,()=>serve('routed-history',mode,history),300000);
    test(`tab lists authored key and live hiding/${mode}`,()=>serve('local-live',mode,async p=>{
      await focus(p,'key-tab');
      await key(p,'ArrowRight','key-tab');
      assert.equal(await p.evaluate(`${node('last-key')}.textContent`),'ArrowRight');
      await key(p,'Tab','one');
      await walk(p,'one','two','after');
      await click(p,'before');
      await walk(p,'before','key-tab','two','after');
    }),300000);
    test(`tab lists native order seed/${mode}`,()=>serve('local-static',mode,async p=>{
      await walk(p,'before','one','two','inner-0');
      await p.evaluate(`${node('two')}.tabIndex=-1`);
      await assert.rejects(()=>walk(p,'before','one','two','inner-0'),
        {code:'ERR_ASSERTION',actual:'inner-0',expected:'two'});
    }),300000);
    test(`tab lists without a tablist/${mode}`,()=>serve('local-plain',mode,async(p)=>{
      assert.equal(await p.evaluate('document.querySelector("button").textContent'),
        '[role=tablist] [role=tab] ArrowRight tabindex');
      const {result} = await p.call('Runtime.evaluate',{expression:'document'});
      const {listeners} = await p.call('DOMDebugger.getEventListeners',{objectId:result.objectId});
      assert.ok(listeners.every(({type})=>type!=='keydown' && type!=='focusin'));
    }),300000);
  }
}
