import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';
import { contract, fixtures, modes } from '../routed-turn-differential/generate.mjs';
import { runner } from '../routed-turn-differential/run.mjs';
import { once } from '../support/differential.mjs';
import { fixtureReady } from '../support/browser.mjs';
import { documentFor } from '../routes-publication.mjs';

const entry = '/detail/a/more';
const marker = '[inert]{visibility:hidden}';
const baselineFile = new URL('./covering-main.json', import.meta.url);
const digest = value => createHash('sha256').update(value).digest('hex');
const node = id => `document.querySelector('[data-testid="${id}"]')`;
const panes = `[...document.querySelectorAll('[data-testid^="visit-"]')].filter(n=>!n.matches('[data-testid="visit-label"],[data-testid="visit-field"]'))`;
const visible = `${panes}.filter(n=>getComputedStyle(n).visibility==='visible'&&getComputedStyle(n).display!=='none').map(n=>n.dataset.testid)`;
const paneStyles = `${panes}.map(n=>{
  const css=getComputedStyle(n);
  return [n.dataset.testid,Array.from(css,name=>[name,css.getPropertyValue(name)])];
})`;
const flags = `${panes}.map(n=>[n.dataset.testid,!!n.inert,n.hasAttribute('inert')])`;
const rules = `[...document.head.querySelectorAll('style')].filter(n=>n.textContent.includes(${JSON.stringify(marker)})).length`;
const scriptCount = 'document.scripts.length';
const settle = 'new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))';
const measure = value => [Buffer.byteLength(value), brotliCompressSync(value, { params: {
  [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_LGWIN]: 22,
} }).length];
const bytes = html => measure([...html.matchAll(/<script(?: [^>]*)?>([\s\S]*?)<\/script>/g)].map(([, code]) => code).join(''));

function stackFixture(f) {
  return once(contract(f, 'https://covering.invalid'), '      text total testId="state-cart-label"',
    `      text "${marker}" id="covering-marker" testId="covering-marker"
      text total testId="state-cart-label"`);
}

function pair({navigate = false, split = false, scalar = false} = {}) {
  return [
    'routes nav', `  ${split ? 'tab ' : ''}home "/" render=build`,
    `    detail "/detail" render=${navigate ? 'request' : 'build'}`,
    ...(split ? ['  tab other "/other" render=request'] : []),
    'component App',
    ...(split && !scalar ? ['  state spare = 0'] : []),
    ...(scalar ? ['  state count = 0', '  action add', '    count = 1 - count'] : []),
    ...(navigate ? ['  action follow(url: string)', '    nav = go(nav, url)'] : []),
    '  view',
    '    main navigationKey=`${top(nav).id}`' + (navigate ? ' navigate=follow' : ''),
    '      link href="/" testId="home-link"',
    '        text "Home"',
    '      link href="/detail" testId="detail-link"',
    '        text "Detail"',
    ...(split ? ['      link href="/other" testId="other-link"', '        text "Other"'] : []),
    '      column navigationKey="0" testId="visit-home"' +
      (navigate && !split ? ' display=(top(nav).name == "home" ? "flex" : "none")' : ''),
    '        input aria-label="Home control" testId="home-control"',
    '      column navigationKey=(top(nav).name == "detail" ? `${top(nav).id}` : "detail") testId="visit-detail"' +
      (navigate && !split ? ' display=(top(nav).name == "detail" ? "flex" : "none")' : ''),
    '        text "Detail pane"',
    ...(scalar ? [
      '      button press=add testId="add"', '        text "Add"', '      text `${count}` testId="count"',
    ] : []),
  ].join('\n') + '\n';
}

function assertSeed(check, message) {
  return assert.rejects(check, error => error.code === 'ERR_ASSERTION' && error.message.startsWith(message));
}

export function coveringTests({ test, tab, afterAll }) {
  let root, ready;
  const recorded = {};
  const recording = process.env.EXACT_COVERING_MAIN;
  const baseline = recording ? {} : JSON.parse(readFileSync(baselineFile));
  async function publish() {
    root = await mkdtemp(join(tmpdir(), 'exact-covering-'));
    const bases = (await fixtures()).filter(f => [0, 2].includes(f.tabs) && f.rows === 8 && !f.retired);
    assert.equal(bases.length, 2);
    const sources = bases.map(f => ({...f,id:'stack-'+f.tabs,source:stackFixture(f)}));
    const html = sources[0].source;
    const anchor = '        column navigationKey=`${entry.id}` testId=`visit-${entry.name}`';
    const parts = html.split(anchor);
    assert.equal(parts.length, 2);
    const end = parts[1].indexOf('\n\ncomponent Visit');
    assert.ok(end > 0);
    const body = parts[1].slice(0,end).replaceAll('\n','\n  ');
    const svg = parts[0] + '        if entry.name == "home"\n' +
      '          svg navigationKey=`${entry.id}` testId="visit-home" width=32 height=32\n' +
      '            rect width=32 height=32 fill="blue"\n' +
      '        else\n  ' + anchor + body + parts[1].slice(end);
    sources.push({...sources[0],id:'svg',source:svg});
    const tabs = sources[1];
    const loop = '        for entry in t.stack key=entry.id';
    const [beforePanel, bodyWithComponent, ...extra] = tabs.source.split(loop);
    assert.equal(extra.length,0);
    const endOfPanes = bodyWithComponent.indexOf('\n\ncomponent Visit');
    assert.ok(endOfPanes > 0);
    const bodyInPanel = bodyWithComponent.slice(0,endOfPanes).replaceAll('\n','\n  ');
    const tabButtons = '      button press=pick("home")';
    const [beforeTabs, buttons, ...more] = beforePanel.split(tabButtons);
    assert.equal(more.length,0);
    const linked = ['home','other'].reduce((html,name)=>once(html,`testId="tab-${name}"`,
      `aria-controls="panel-${name}" testId="tab-${name}"`),tabButtons+buttons.split('      for t in nav.tabs key=t.name')[0]);
    const prefix = beforeTabs + '      row role="tablist"\n' + linked.trimEnd().split('\n')
      .map(line=>'  '+line).join('\n') + '\n      for t in nav.tabs key=t.name\n';
    const panels = prefix + '        column role="tabpanel" id=`panel-${t.name}` height=64 background-color="#345678" testId=`panel-${t.name}`\n  '
      + loop + bodyInPanel + bodyWithComponent.slice(endOfPanes);
    const preview = '              Visit(name=entry.name, param=entry.params.id)';
    sources.push({...tabs,id:'awaited',source:once(panels,preview,`${preview}
              if entry.name == "homeMore"
                column inert=true testId="authored-inert"
                  text "Preview"`)});
    for (const [id, options] of [
      ['literal',{}], ['navigate',{navigate:true}],
      ['empty',{navigate:true,split:true}], ['scalar',{navigate:true,split:true,scalar:true}],
    ]) sources.push({id,source:pair(options),entries:['/','/detail',...(options.split?['/other']:[])]});
    await runner(root,sources);
  }
  afterAll(async () => {
    if (recording) await writeFile(recording,JSON.stringify(recorded,null,2)+'\n');
    if (root) await rm(root,{recursive:true,force:true});
  });

  function location(dir, path) {
    const table = join(dir,'routes.json');
    if (existsSync(table)) return documentFor(JSON.parse(readFileSync(table)),path);
    const name = path.split(/[?#]/)[0];
    const document = name === '/' ? 'index.html' : name.slice(1)+'/index.html';
    return existsSync(join(dir,document)) ? {document} : {document:'404.html',status:404};
  }
  async function observe(fixture, mode, path, {cold, mutate, check, prepare, beforeScript} = {}) {
    await (ready ??= publish());
    const dir = join(root,'sites',fixture,mode);
    const permit = Promise.withResolvers();
    let inlineScript;
    const server = Bun.serve({hostname:'127.0.0.1',port:0,async fetch(request) {
      const url = new URL(request.url);
      if (url.pathname === '/favicon.ico') return new Response(null,{status:204});
      if (url.pathname.startsWith('/regions/')) return new Response(readFileSync(join(dir,url.pathname)));
      if (url.pathname === '/__activate') {
        assert.ok(inlineScript,'the document supplies its activation script');
        await permit.promise;
        return new Response(inlineScript,{headers:{'content-type':'text/javascript'}});
      }
      const row = location(dir,url.pathname+url.search);
      if (row.redirect) return Response.redirect(new URL(row.redirect,url),row.status);
      let html = readFileSync(join(dir,row.document),'utf8');
      if (mutate) html = mutate(html);
      if (beforeScript) {
        const scripts = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)];
        assert.equal(scripts.length,1,'the delayed fixture publishes one script');
        const [[element, source]] = scripts;
        inlineScript = source;
        html = once(html,element,'<script src="/__activate"></script>');
      }
      return new Response(html,{status:row.status??200,headers:{
        'content-type':'text/html', 'cache-control':'no-store',
        ...(cold ? {'content-security-policy':"script-src 'none'"} : {}),
      }});
    }});
    const page = await tab();
    try {
      await prepare?.(page);
      const loaded = page.navigate(server.url.origin+path);
      if (beforeScript) {
        try {
          await fixtureReady(page,'the blocked script and its preceding markup',
            `!!${node('visit-homeMore')}&&!!document.querySelector('script[src="/__activate"]')`);
          await beforeScript(page);
        } finally {
          permit.resolve();
          await loaded;
        }
      } else {
        await loaded;
      }
      await page.evaluate(settle);
      assert.deepEqual(page.errors(),[]);
      const result = await check?.(page);
      assert.deepEqual(page.errors(),[]);
      return result;
    } finally {
      await page.close();
      server.stop(true);
    }
  }
  function compare(fixture, mode, path, current, expected) {
    const key = [fixture,mode,path].join(' ');
    if (recording) recorded[key] = current;
    else expected(current, baseline[key], key);
  }
  function sameDocument(fixture, mode, path, mutate = html => html) {
    const dir = join(root,'sites',fixture,mode);
    const html = readFileSync(join(dir,location(dir,path).document),'utf8');
    compare(fixture,mode,path,digest(mutate(html)),(actual,main,key)=>assert.equal(actual,main,key+' document bytes'));
  }
  async function shown(page, selected, all, label) {
    assert.deepEqual(await page.evaluate(visible),[selected],label+' visible pane');
    assert.deepEqual(await page.evaluate(flags),all.map(id=>[id,id!==selected,id!==selected]),label+' inert pane');
  }
  async function clickControl(page, id) {
    const button = `${node(id)}.querySelector('[data-testid="touch"]')`;
    const state = `${node(id)}.querySelector('[data-testid="state-own"]').textContent`;
    const before = await page.evaluate(state);
    assert.equal(await page.evaluate(`(${button}.focus(),document.activeElement===${button})`),true,id+' takes focus');
    const point = await page.evaluate(`(()=>{const n=${button};n.scrollIntoView({block:'center'});const r=n.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()`);
    for (const type of ['mousePressed','mouseReleased'])
      await page.call('Input.dispatchMouseEvent',{type,...point,button:'left',clickCount:1});
    const value = before==='0'?'1':'0';
    await fixtureReady(page,id+' accepts a click',`${state}===${JSON.stringify(value)}`);
  }

  for (const mode of modes) for (const tabs of [0,2]) {
    const fixture = 'stack-'+tabs;
    const all = ['visit-home','visit-homeDetail','visit-homeMore',...(tabs?['visit-other']:[])];
    test(`document covers panes before activation (${tabs} tabs, ${mode})`, async () => {
      const check = async page => {
        assert.equal(await page.evaluate(node('covering-marker')+'.textContent'),marker);
        await shown(page,'visit-homeMore',all,'cold');
        assert.equal(await page.evaluate(rules),1);
      };
      const activated = await observe(fixture,mode,entry,{check:async page=>{
        await shown(page,'visit-homeMore',all,'activated');
        assert.equal(await page.evaluate(rules),1);
        return digest(JSON.stringify(await page.evaluate(paneStyles)));
      }});
      const dir = join(root,'sites',fixture,mode);
      const deep = readFileSync(join(dir,location(dir,entry).document),'utf8');
      compare(fixture,mode,entry,{style:activated,script:bytes(deep)},(current,main,key)=>{
        assert.equal(current.style,main?.style,key+' activated style digest');
        assert.ok(current.script.every((n,i)=>n<=main.script[i]),key+' script bytes');
        console.info('COVERING_BYTES',JSON.stringify({key,main:main.script,script:current.script}));
      });
      if (recording) {
        if (!tabs) sameDocument(fixture,mode,'/');
        return;
      }
      await observe(fixture,mode,entry,{cold:true,check});
      await observe(fixture,mode,entry+'#covering-marker',{cold:true,check:async page=>{
        await check(page);
        assert.equal(await page.evaluate('location.hash'),'#covering-marker');
      }});
      const shell = '/detail/unlisted/more';
      assert.match(location(dir,shell).document,/^routes\/\d+\.html$/);
      await observe(fixture,mode,shell,{cold:true,check});
      await observe(fixture,mode,entry,{beforeScript:check,check:async page=>{
        await shown(page,'visit-homeMore',all,'after releasing the script');
        for (const [path,id] of [['/detail/a',all[1]],['/',all[0]]]) {
          await page.evaluate(node('back')+'.click()');
          await fixtureReady(page,'cold entry Back '+path,`location.pathname===${JSON.stringify(path)}`);
          const mounted = all.filter(name=>name!==all[2] && (path!=='/' || name!==all[1]));
          await shown(page,id,mounted,'cold entry Back '+path);
          await clickControl(page,id);
        }
      }});
      if (!tabs) {
        sameDocument(fixture,mode,'/');
        assert.throws(()=>sameDocument(fixture,mode,'/',html=>html+' '),
          error=>error.code==='ERR_ASSERTION' && error.message.startsWith(fixture+' '+mode+' / document bytes'));
      }
      const reverse = html => {
        let changed = 0;
        const result = html.replace(/<[^<>]*data-testid="visit-(?:home(?:Detail|More)?|other)"[^<>]*>/g,tag=>{
          changed++;
          return tag.includes('data-testid="visit-home"') ? tag.replace(' inert','')
            : tag.includes(' inert') ? tag : tag.slice(0,-1)+' inert>';
        });
        assert.equal(changed,all.length,'each seeded pane occurs once');
        return result;
      };
      await assertSeed(()=>observe(fixture,mode,entry,{cold:true,check,mutate:reverse}),'cold visible pane');
    },180_000);

    test(`covering lifts and returns on traversal (${tabs} tabs, ${mode})`,async()=>{
      const walk = async page => {
        const press = async id => {
          await page.evaluate(node(id)+'.click()');
          await page.evaluate(settle);
        };
        if (!tabs) assert.equal(await page.evaluate(rules),1,'uncovered start installs the fallback');
        await press('open');
        await press('open');
        assert.equal(await page.evaluate('location.pathname'),entry);
        await shown(page,all[2],all,'before Back');
        for (const [path,id] of [['/detail/a',all[1]],['/',all[0]]]) {
          await page.evaluate('navigation.back().finished');
          await fixtureReady(page,'Back '+path,`location.pathname===${JSON.stringify(path)}`);
          await page.evaluate(settle);
          const mounted = all.filter(name=>name!==all[2] && (path!=='/' || name!==all[1]));
          await shown(page,id,mounted,'Back '+path);
          await clickControl(page,id);
        }
        for (const [path,id] of [['/detail/a',all[1]],[entry,all[2]]]) {
          await page.evaluate('navigation.forward().finished');
          await fixtureReady(page,'Forward '+path,`location.pathname===${JSON.stringify(path)}`);
          await page.evaluate(settle);
          await shown(page,id,path===entry?all:all.filter(n=>n!==all[2]),'Forward '+path);
        }
      };
      await observe(fixture,mode,'/',{check:walk});
      const noLift = html => once(html,'node.inert=!!row.inert;','if(row.inert||!node.inert)node.inert=!!row.inert;');
      await assertSeed(()=>observe(fixture,mode,'/',{check:walk,mutate:noLift}),'Back /detail/a visible pane');
    },180_000);
  }

  for (const mode of modes) for (const fixture of ['literal','navigate','empty','scalar']) {
    test(`covering preserves ${fixture} documents (${mode})`,async()=>{
      const split = ['empty','scalar'].includes(fixture);
      const joined = split && mode==='development';
      const cold = async page => {
        assert.equal(await page.evaluate(rules),0,'cold document has no covering rule');
        assert.deepEqual(await page.evaluate(flags),[['visit-home',false,false],['visit-detail',false,false]]);
        assert.deepEqual(await page.evaluate(visible),fixture==='navigate'?['visit-detail']:['visit-home','visit-detail']);
      };
      if (recording) {
        await (ready ??= publish());
        if (!joined) sameDocument(fixture,mode,'/detail');
        if (fixture==='literal') sameDocument(fixture,mode,'/missing');
        return;
      }
      const prepare = split && mode==='release' ? page=>page.call('Page.addScriptToEvaluateOnNewDocument',{
        source:"history.replaceState(null,'','/');history.pushState(null,'','/detail');",
      }) : undefined;
      await observe(fixture,mode,'/detail',{prepare,check:async page=>{
        if (fixture==='literal' && mode==='release') assert.equal(await page.evaluate(scriptCount),0);
        if (fixture==='scalar') {
          await page.evaluate(node('add')+'.click()');
          assert.equal(await page.evaluate(node('count')+'.textContent'),'1');
        }
        if (split && mode==='release') {
          assert.equal(await page.evaluate('!!navigation.currentEntry.getState()?.router'),false,'cold split has no joined session');
          if (fixture==='empty') assert.equal(await page.evaluate(scriptCount),0);
          await page.evaluate("navigation.back().finished");
          assert.equal(await page.evaluate('location.pathname'),'/');
          assert.ok((await page.evaluate(visible)).includes('visit-home'),'browser Back leaves Home visible in the split shell');
          assert.equal(await page.evaluate(node('visit-home')+".hasAttribute('inert')"),false);

        }
        if (fixture==='navigate') {
          await page.evaluate(node('home-link')+'.click()');
          await fixtureReady(page,'Home selected','location.pathname==="/"');
          assert.deepEqual(await page.evaluate(visible),['visit-home'],'home becomes visible');
          assert.equal(await page.evaluate(node('visit-home')+".hasAttribute('inert')"),false);
          assert.equal(await page.evaluate(`(${node('home-control')}.focus(),document.activeElement===${node('home-control')})`),true);
        }
      }});
      if (!joined) {
        await observe(fixture,mode,'/detail',{cold:true,check:cold});
        sameDocument(fixture,mode,'/detail');
        const mark = html=>once(html,'</head>',`<style>${marker}</style></head>`);
        await assertSeed(()=>observe(fixture,mode,'/detail',{cold:true,check:cold,mutate:mark}),'cold document has no covering rule');
      }
      if (fixture==='literal') {
        await observe(fixture,mode,'/missing',{cold:true,check:async page=>{
          assert.equal(await page.evaluate('document.title'),'Not found');
          assert.equal(await page.evaluate(rules),0);
        }});
        sameDocument(fixture,mode,'/missing');
      }
    },180_000);
  }

  for (const mode of modes) test(`covering installs one stylesheet across region activation (${mode})`, async()=>{
    const check = (link, path) => async page => {
      const before = await page.evaluate(rules);
      await page.evaluate(node(link)+'.click()');
      await fixtureReady(page,'joined region activated',
        `location.pathname===${JSON.stringify(path)}&&!!navigation.currentEntry.getState()?.router`);
      await page.evaluate(settle);
      assert.deepEqual([before,await page.evaluate(rules)],mode==='development'?[1,1]:[0,1],
        'one covering rule across activation');
    };
    await observe('scalar',mode,'/detail',{check:check('home-link','/')});
    await observe('scalar',mode,'/',{check:check('detail-link','/detail')});
    const duplicate = html=>once(html,'</head>',`<style>${marker}</style></head>`);
    await assertSeed(()=>observe('scalar',mode,'/detail',{check:check('home-link','/'),mutate:duplicate}),
      'one covering rule across activation');
  },180_000);

  for (const mode of modes) {
    test(`covering preserves a retained SVG pane (${mode})`, async()=>{
      await observe('svg',mode,entry,{cold:true,check:async page=>{
        const svg = node('visit-home');
        assert.equal(await page.evaluate(svg+'.namespaceURI'),'http://www.w3.org/2000/svg');
        assert.equal(await page.evaluate(svg+".hasAttribute('inert')"),false,'cold SVG has no literal inert attribute');
        assert.equal(await page.evaluate('getComputedStyle('+svg+').visibility'),'visible','cold SVG keeps its exposure');
      }});
      const back = async page => {
        const svg = node('visit-home');
        await page.evaluate('self.retained='+svg);
        for (const path of ['/detail/a','/']) {
          await page.evaluate(node('back')+'.click()');
          await fixtureReady(page,'SVG Back '+path,`location.pathname===${JSON.stringify(path)}`);
        }
        assert.equal(await page.evaluate(svg+'===self.retained'),true,'same SVG survives Back');
        assert.equal(await page.evaluate(svg+".hasAttribute('inert')"),false,'Back clears SVG inert');
        assert.equal(await page.evaluate('getComputedStyle('+svg+').visibility'),'visible');
      };
      await observe('svg',mode,entry,{check:back});
      const markSvg = html=>once(html,'data-testid="visit-home"','data-testid="visit-home" inert');
      await assertSeed(()=>observe('svg',mode,entry,{check:back,mutate:markSvg}),'Back clears SVG inert');
    },180_000);
  }

  for (const mode of modes) test(`covering awaited author and tab panel paint (${mode})`,async()=>{
    const check = page=>page.evaluate(`(()=>{
      const preview=${node('authored-inert')},panel=${node('panel-other')},style=getComputedStyle(panel);
      return {preview:[preview.inert,getComputedStyle(preview).visibility],
        panel:[style.backgroundColor,panel.getBoundingClientRect().height,style.visibility]};
    })()`);
    const cold = await observe('awaited',mode,entry,{cold:true,check});
    const active = await observe('awaited',mode,entry,{check});
    if (recording) {
      compare('awaited',mode,entry,{cold,active});
      return;
    }
    const main = baseline[['awaited',mode,entry].join(' ')];
    assert.deepEqual(active,main.active,'activation preserves the baseline author and panel styles');
    assert.deepEqual(cold.panel,main.cold.panel,'the unselected tab panel paints as on main before activation');
    const panelReason = 'awaiting a cold projection of the tab panel itself';
    assert.throws(()=>assert.deepEqual(cold.panel,main.active.panel,panelReason),
      error=>error.code==='ERR_ASSERTION' && error.message.startsWith(panelReason));
    const previewReason = 'awaiting a pane-specific covering selector for authored inert content';
    assert.deepEqual(cold.preview,[true,'hidden'],previewReason);
    assert.throws(()=>assert.deepEqual(cold.preview,main.cold.preview,previewReason),
      error=>error.code==='ERR_ASSERTION' && error.message.startsWith(previewReason));
  },180_000);
}
